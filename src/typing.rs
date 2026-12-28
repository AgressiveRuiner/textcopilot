//! Исправление раскладки по мере набора: «ghbdtn » превращается в «привет ».
//!
//! Нажатия приходят через низкоуровневый перехватчик клавиатуры. В памяти держится только
//! текущее слово и короткие слова перед ним. На диск, в журнал и в сеть набранное не попадает.
//! Решение принимает словарь проверки орфографии Windows, модель для этого не нужна.

use std::{
    cell::RefCell,
    collections::HashSet,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::GetModuleHandleW,
            Threading::GetCurrentThreadId,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardLayoutList, HKL, INPUT, KEYBD_EVENT_FLAGS,
                KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, ToUnicodeEx, VIRTUAL_KEY, VK_BACK, VK_CAPITAL, VK_CONTROL,
                VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT,
                VK_RWIN, VK_SHIFT, VK_SPACE, VkKeyScanExW,
            },
            WindowsAndMessaging::{
                CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HHOOK,
                KBDLLHOOKSTRUCT, KillTimer, LLKHF_EXTENDED, LLKHF_UP, MSG, PM_NOREMOVE, PeekMessageW, PostMessageW,
                PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP,
                WM_INPUTLANGCHANGEREQUEST, WM_KEYDOWN, WM_SYSKEYDOWN, WM_TIMER,
            },
        },
    },
    core::{PCWSTR, w},
};

use crate::{
    app,
    config::Config,
    feedback,
    foreground::{self, MARK, Target, key_input, text_input},
    lang_detect::Lang,
    log,
};

/// Через сколько после последней буквы исправлять слово, не дожидаясь пробела.
const PAUSE: Duration = Duration::from_millis(800);
const POLL_MS: u32 = 15;
/// Пауза между нажатиями при замене слова.
const KEY_GAP: Duration = Duration::from_millis(4);
const MAX_WORD: usize = 40;
const WM_APPLY: u32 = WM_APP + 1;
/// Обработчик клавиатуры вызывается внутри GetMessage, поэтому цикл надо будить самим.
const WM_TYPED: u32 = WM_APP + 2;
/// Метка придержанных нажатий пользователя.
const REPLAY: usize = MARK + 1;

// Словарь Windows считает верной любую одиночную букву и многие пары букв,
// поэтому самые короткие слова перечислены явно.
const RU_SHORT: &[&str] = &[
    "и", "в", "я", "с", "к", "о", "а", "у", "не", "на", "по", "да", "но", "же", "за", "то", "из", "ты", "мы", "вы",
    "он", "от", "до", "бы", "ну", "ок", "им", "их", "ей", "её", "ее", "ли", "ни", "со", "во", "ко", "об",
];
/// Сокращения: набраны по-русски намеренно.
const RU_KEEP: &[&str] = &["шт", "ед", "см", "мм", "кг", "км", "ул", "гб", "мб", "тб", "др", "пр"];
const EN_SHORT: &[&str] = &[
    "a", "i", "to", "of", "in", "is", "it", "on", "at", "an", "as", "be", "by", "do", "go", "he", "hi", "if", "me",
    "my", "no", "ok", "or", "so", "up", "us", "we", "am",
];
const RO_SHORT: &[&str] = &[
    "cu", "sa", "si", "nu", "eu", "ai", "am", "pe", "de", "la", "un", "ce", "te", "ne", "va", "le", "ma", "mi", "tu",
    "el", "ei", "ti", "ii", "al", "ca", "da",
];

static THREAD: AtomicU32 = AtomicU32::new(0);
static ENABLED: Mutex<Option<Arc<Config>>> = Mutex::new(None);
static EXCEPTIONS: RwLock<Option<HashSet<String>>> = RwLock::new(None);
/// Номер поля ввода, про которое известно, что в нём можно работать.
static ALLOWED: AtomicU64 = AtomicU64::new(0);
static CHECKS: OnceLock<Sender<u64>> = OnceLock::new();
static EDITS: OnceLock<Sender<Edit>> = OnceLock::new();
/// Нажатия, пришедшие во время замены: они уйдут в приложение после неё. `None`: замены сейчас нет.
static HELD: Mutex<Option<Hold>> = Mutex::new(None);

struct Hold {
    since: Instant,
    keys: Vec<INPUT>,
}

/// Замена последних `erase` знаков перед курсором.
struct Edit {
    window: isize,
    erase: usize,
    text: String,
    layout: isize,
}
/// Включён ли Caps Lock. Другие потоки сами этого не видят.
static CAPS: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Fix>> = Mutex::new(None);

/// Последнее исправление, пока его ещё можно отменить.
struct Fix {
    window: isize,
    original: String,
    fixed: String,
    layout: isize,
    /// Сочетания с Ctrl, Alt или Win после исправления. Первое — это сама клавиша отмены.
    chords: u32,
}

/// Начинает замену. Её выполняет отдельный поток: обработчик клавиатуры ждать не может.
fn replace(edit: Edit) -> bool {
    let mut held = lock(&HELD);
    let Some(edits) = EDITS.get().filter(|_| held.is_none()) else { return false };
    *held = Some(Hold { since: Instant::now(), keys: Vec::new() });
    edits.send(edit).is_ok()
}

fn perform(edit: &Edit) {
    let layout = HKL(edit.layout as *mut _);
    if unsafe { GetForegroundWindow() }.0 as isize == edit.window {
        if is_down(VK_SHIFT) {
            foreground::send(&[key_input(VK_SHIFT, KEYEVENTF_KEYUP)]);
        }
        // Пробел убирает выделенную подсказку адресной строки, иначе первый Backspace стёр бы только её.
        send_slowly(&press(VK_SPACE));
        for _ in 0..=edit.erase {
            send_slowly(&press(VK_BACK));
        }
        switch_layout(edit.window, layout);
        let switched = foreground::wait_until(Duration::from_millis(200), || layout_of(edit.window) == layout);
        let caps = CAPS.load(Ordering::SeqCst);
        let keys: Option<Vec<Vec<INPUT>>> = edit.text.chars().map(|c| type_char(c, layout, caps)).collect();
        match keys.filter(|_| switched) {
            Some(keys) => keys.iter().for_each(|key| send_slowly(key)),
            // Приложение не сменило раскладку.
            None => {
                for c in edit.text.chars() {
                    match c {
                        '\r' => foreground::send(&press(VK_RETURN)),
                        c => foreground::send(&text_input(&c.to_string())),
                    };
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
    // Отдаём придержанное. Пока отдаём, могут прийти новые нажатия.
    loop {
        let keys = {
            let mut held = lock(&HELD);
            match held.as_mut().map(|h| std::mem::take(&mut h.keys)) {
                Some(keys) if !keys.is_empty() => keys,
                _ => {
                    *held = None;
                    return;
                }
            }
        };
        foreground::send(&keys);
    }
}

/// Отправляет одну клавишу и ждёт. Новый Блокнот теряет буквы, если прислать все нажатия разом.
fn send_slowly(key: &[INPUT]) {
    foreground::send(key);
    thread::sleep(KEY_GAP);
}

fn press(key: VIRTUAL_KEY) -> [INPUT; 2] {
    [key_input(key, KEYBD_EVENT_FLAGS(0)), key_input(key, KEYEVENTF_KEYUP)]
}

/// Клавиша, которая в этой раскладке печатает букву.
fn type_char(c: char, layout: HKL, caps: bool) -> Option<Vec<INPUT>> {
    let mut units = [0; 2];
    let [unit] = *c.encode_utf16(&mut units) else { return None };
    let code = unsafe { VkKeyScanExW(unit, layout) };
    let (key, modifiers) = (VIRTUAL_KEY(code as u16 & 0xFF), code as u16 >> 8);
    if code == -1 || modifiers > 1 {
        return None;
    }
    if (modifiers == 1) != (caps && c.is_alphabetic()) {
        let [down, up] = press(VK_SHIFT);
        let [a, b] = press(key);
        Some(vec![down, a, b, up])
    } else {
        Some(press(key).to_vec())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Запускает потоки. Перехватчик ставится только после [`configure`].
pub fn start() {
    let (checks, inbox) = mpsc::channel();
    let _ = CHECKS.set(checks);
    // UI Automation может отвечать долго, поэтому поле проверяет отдельный поток.
    thread::spawn(move || {
        feedback::init_com();
        while let Ok(mut field) = inbox.recv() {
            while let Ok(newer) = inbox.try_recv() {
                field = newer;
            }
            let config = lock(&ENABLED).clone();
            if let (Some(config), Some(target)) = (config, Target::current())
                && app::blocked(&config, &target).is_none()
            {
                ALLOWED.store(field, Ordering::SeqCst);
            }
        }
    });
    let (edits, queue) = mpsc::channel();
    let _ = EDITS.set(edits);
    thread::spawn(move || {
        while let Ok(edit) = queue.recv() {
            perform(&edit);
        }
    });
    let (ready, started) = mpsc::channel();
    thread::spawn(move || {
        let mut message = MSG::default();
        unsafe {
            // Создаёт очередь сообщений: до этого PostThreadMessage не работает.
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
            THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        }
        let _ = ready.send(());
        run();
    });
    let _ = started.recv();
}

/// Включает или выключает исправление. `None` снимает перехватчик клавиатуры.
pub fn configure(config: Option<Arc<Config>>) {
    *lock(&ENABLED) = config;
    unsafe {
        let _ = PostThreadMessageW(THREAD.load(Ordering::SeqCst), WM_APPLY, WPARAM(0), LPARAM(0));
    }
}

/// Слова, которые пользователь просил не трогать.
pub fn set_exceptions(words: &[String]) {
    let words = words.iter().map(|w| w.to_lowercase()).collect();
    *EXCEPTIONS.write().unwrap_or_else(|e| e.into_inner()) = Some(words);
}

/// Отменяет последнее исправление раскладки, если после него ничего не набрано.
/// Возвращает слово в том виде, в котором его набрали.
pub fn undo(target: &Target) -> Option<String> {
    let fix = lock(&LAST).take_if(|f| f.window == target.id() && f.chords <= 1)?;
    if !foreground::wait_for_modifiers() {
        return None;
    }
    let erase = fix.fixed.chars().count();
    if !replace(Edit { window: fix.window, erase, text: fix.original.clone(), layout: fix.layout }) {
        return None;
    }
    Some(fix.original.trim().to_owned())
}

fn run() {
    feedback::init_com();
    let mut hook: Option<HHOOK> = None;
    let mut timer = 0;
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            WM_APPLY if message.hwnd.is_invalid() => {
                let wanted = lock(&ENABLED).is_some();
                if wanted && hook.is_none() {
                    hook = install();
                } else if !wanted && let Some(hook) = hook.take() {
                    unsafe {
                        let _ = UnhookWindowsHookEx(hook);
                    }
                    STATE.set(None);
                    *lock(&LAST) = None;
                }
            }
            WM_TIMER => STATE.with_borrow_mut(|s| {
                if let Some(s) = s {
                    s.tick();
                }
            }),
            _ => unsafe {
                DispatchMessageW(&message);
            },
        }
        // Таймер нужен, только пока слово не закончено.
        let typing = STATE.with_borrow(|s| s.as_ref().is_some_and(|s| !s.word.is_empty()));
        unsafe {
            if typing && timer == 0 {
                timer = SetTimer(None, 0, POLL_MS, None);
            } else if !typing && timer != 0 {
                let _ = KillTimer(None, timer);
                timer = 0;
            }
        }
    }
}

fn install() -> Option<HHOOK> {
    let speller = match Speller::new() {
        Ok(speller) => speller,
        Err(e) => {
            log::event(&format!("раскладка: словарь Windows недоступен ({:#X})", e.code().0));
            return None;
        }
    };
    if speller.russian.is_none() || speller.english.is_none() {
        log::event("раскладка: в Windows нет русского или английского словаря, исправление выключено");
        return None;
    }
    STATE.set(Some(State::new(speller)));
    let hook = unsafe {
        let module = GetModuleHandleW(None).ok()?;
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0)
    };
    match hook {
        Ok(hook) => {
            log::event("раскладка: исправление включено");
            Some(hook)
        }
        Err(e) => {
            log::event(&format!("раскладка: не удалось следить за клавиатурой ({:#X})", e.code().0));
            STATE.set(None);
            None
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        // Свои нажатия пропускаем до обращения к STATE: их отправляем мы сами.
        if key.dwExtraInfo != MARK {
            if key.dwExtraInfo != REPLAY && hold(key) {
                return LRESULT(1);
            }
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if down && STATE.with(|s| s.try_borrow_mut().is_ok_and(|mut s| s.as_mut().is_some_and(|s| s.key(key)))) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Придерживает нажатие, если как раз идёт замена.
fn hold(key: &KBDLLHOOKSTRUCT) -> bool {
    let mut held = lock(&HELD);
    // Предел на случай, если замена застряла: клавиатура не должна замолчать.
    let Some(hold) = held.as_mut().filter(|h| h.since.elapsed() < Duration::from_secs(1)) else { return false };
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if key.flags.contains(LLKHF_EXTENDED) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if key.flags.contains(LLKHF_UP) {
        flags |= KEYEVENTF_KEYUP;
    }
    hold.keys.push(foreground::input(VIRTUAL_KEY(key.vkCode as u16), key.scanCode as u16, flags, REPLAY));
    true
}

/// Нажатая клавиша. Буква зависит от раскладки, поэтому хранится не она, а сама клавиша.
#[derive(Clone, Copy)]
struct Stroke {
    key: u32,
    scan: u32,
    shift: bool,
    caps: bool,
}

impl Stroke {
    fn char(self, layout: HKL) -> Option<char> {
        let mut state = [0u8; 256];
        state[VK_SHIFT.0 as usize] = if self.shift { 0x80 } else { 0 };
        state[VK_CAPITAL.0 as usize] = self.caps.into();
        let mut buffer = [0u16; 8];
        // 4: не менять состояние клавиатуры, иначе сломаются «мёртвые» клавиши в самом приложении.
        let n = unsafe { ToUnicodeEx(self.key, self.scan, &state, &mut buffer, 4, Some(layout)) };
        (n == 1).then(|| char::from_u32(buffer[0].into())).flatten().filter(|c| !c.is_control())
    }
}

fn read(strokes: &[Stroke], layout: HKL) -> Option<Vec<char>> {
    strokes.iter().map(|s| s.char(layout)).collect()
}

struct State {
    speller: Speller,
    window: isize,
    word: Vec<Stroke>,
    /// Короткие слова перед текущим, каждое с одним пробелом после него.
    before: Vec<Vec<Stroke>>,
    caps: bool,
    typed_at: Instant,
    /// Слово уже исправлено или проверено после паузы.
    settled: bool,
    field: u64,
    new_field: bool,
}

impl State {
    fn new(speller: Speller) -> Self {
        let caps = unsafe { GetKeyState(VK_CAPITAL.0.into()) } & 1 != 0;
        CAPS.store(caps, Ordering::SeqCst);
        Self {
            speller,
            window: 0,
            word: Vec::new(),
            before: Vec::new(),
            caps,
            typed_at: Instant::now(),
            settled: false,
            field: ALLOWED.load(Ordering::SeqCst),
            new_field: true,
        }
    }

    /// Курсор мог уйти в другое место или поле: набранное больше не известно.
    fn reset(&mut self) {
        self.word.clear();
        self.before.clear();
        self.settled = false;
        self.new_field = true;
    }

    /// `true`: нажатие уже отправлено вместе с исправлением, приложению его передавать не надо.
    fn key(&mut self, key: &KBDLLHOOKSTRUCT) -> bool {
        let vk = VIRTUAL_KEY(key.vkCode as u16);
        match vk {
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => return false,
            VK_CAPITAL => {
                self.caps = !self.caps;
                CAPS.store(self.caps, Ordering::SeqCst);
                return false;
            }
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN => {
                self.reset();
                return false;
            }
            _ => {}
        }
        let window = unsafe { GetForegroundWindow() }.0 as isize;
        if clicked() || window != self.window {
            self.reset();
            self.window = window;
            *lock(&LAST) = None;
        }
        if [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(is_down) {
            self.reset();
            if let Some(last) = &mut *lock(&LAST) {
                last.chords += 1;
            }
            return false;
        }
        *lock(&LAST) = None;
        match vk {
            VK_BACK => {
                if self.word.pop().is_none() {
                    self.reset();
                }
                self.typed_at = Instant::now();
                false
            }
            VK_SPACE => {
                let fixed = self.fix(Some(' '));
                let word = std::mem::take(&mut self.word);
                if fixed || self.settled || word.is_empty() || word.len() > 2 {
                    self.before.clear();
                } else {
                    self.before.push(word);
                }
                self.settled = false;
                fixed
            }
            VK_RETURN => {
                let fixed = self.fix(Some('\r'));
                *lock(&LAST) = None; // сообщение могло уйти
                self.reset();
                fixed
            }
            _ => {
                let stroke = Stroke { key: key.vkCode, scan: key.scanCode, shift: is_down(VK_SHIFT), caps: self.caps };
                if self.word.len() >= MAX_WORD || stroke.char(layout_of(window)).is_none() {
                    self.reset();
                    return false;
                }
                if self.new_field {
                    self.new_field = false;
                    self.field += 1;
                    if let Some(checks) = CHECKS.get() {
                        let _ = checks.send(self.field);
                    }
                }
                self.word.push(stroke);
                if self.word.len() == 1 {
                    unsafe {
                        let _ = PostThreadMessageW(GetCurrentThreadId(), WM_TYPED, WPARAM(0), LPARAM(0));
                    }
                }
                self.typed_at = Instant::now();
                false
            }
        }
    }

    fn tick(&mut self) {
        if clicked() {
            self.reset();
            *lock(&LAST) = None;
        } else if !self.settled && !self.word.is_empty() && self.typed_at.elapsed() >= PAUSE {
            if unsafe { GetForegroundWindow() }.0 as isize != self.window {
                self.reset();
                return;
            }
            // После неудачи проверяем снова, только когда добавится буква.
            if self.word.len() >= 3 && self.fix(None) {
                self.settled = true;
                self.before.clear();
            }
            self.typed_at = Instant::now() + Duration::from_secs(3600);
        }
    }

    fn fix(&mut self, trigger: Option<char>) -> bool {
        if self.word.is_empty() || self.settled || ALLOWED.load(Ordering::SeqCst) != self.field {
            return false;
        }
        let from = layout_of(self.window);
        let Some(typed) = read(&self.word, from) else { return false };
        let word: String = typed.iter().collect();
        let excepted = |w: &str| {
            let list = EXCEPTIONS.read().unwrap_or_else(|e| e.into_inner());
            list.as_ref().is_some_and(|l| l.contains(&w.to_lowercase()))
        };
        if excepted(&word) {
            return false;
        }
        let Some(from_lang) = language(from) else { return false };
        for to in layouts() {
            let Some(to_lang) = language(to) else { continue };
            if (from_lang == Lang::Ru) == (to_lang == Lang::Ru) {
                continue;
            }
            let Some(other) = read(&self.word, to) else { continue };
            let known = |lang, word: &str| self.speller.knows(lang, word);
            let Some(n) = choose(&typed, &other, from_lang, to_lang, &known) else { continue };

            let mut original = word.clone();
            let mut fixed: String = other[..n].iter().chain(&typed[n..]).collect();
            for short in self.before.iter().rev() {
                let (Some(a), Some(b)) = (read(short, from), read(short, to)) else { break };
                let (a, b): (String, String) = (a.iter().collect(), b.iter().collect());
                if excepted(&a) || !is_short(to_lang, &b) || is_short(from_lang, &a) {
                    break;
                }
                original.insert_str(0, &format!("{a} "));
                fixed.insert_str(0, &format!("{b} "));
            }

            let erase = original.chars().count();
            fixed.extend(trigger);
            original.extend(trigger);
            if !replace(Edit { window: self.window, erase, text: fixed.clone(), layout: to.0 as isize }) {
                return false;
            }
            *lock(&LAST) = Some(Fix { window: self.window, original, fixed, layout: from.0 as isize, chords: 0 });
            log::event("раскладка: слово исправлено");
            return true;
        }
        false
    }
}

/// Решает, сколько первых клавиш слова надо перечитать в другой раскладке.
/// `typed` и `other` — одни и те же клавиши в двух раскладках.
fn choose(typed: &[char], other: &[char], from: Lang, to: Lang, known: &dyn Fn(Lang, &str) -> bool) -> Option<usize> {
    let all = typed.len();
    // Числа, почта, пути и имена переменных. Последний знак может быть точкой другой раскладки: «ghbdtn/».
    let technical = |c: &char| c.is_ascii_digit() || matches!(c, '@' | '/' | '\\' | '_');
    if all == 0 || typed[..all - 1].iter().any(technical) || typed[all - 1].is_ascii_digit() || typed[all - 1] == '_' {
        return None;
    }
    let own = core(typed);
    let own_is_word = match from {
        Lang::Ru => known(Lang::Ru, &own) || RU_KEEP.contains(&own.as_str()),
        _ => known(Lang::En, &own) || known(Lang::Ro, &own),
    };
    if is_short(from, &own) || own.chars().count() > 2 && own_is_word || RU_KEEP.contains(&own.as_str()) {
        return None;
    }
    // Аббревиатура, а не слово при включённом Caps Lock.
    let letters = typed.iter().filter(|c| c.is_alphabetic()).count();
    if letters <= 4 && letters > 1 && typed.iter().all(|c| !c.is_lowercase()) {
        return None;
    }
    // «ghbdtn,»: запятая в русской раскладке — буква «б», поэтому пробуем и без неё.
    let tail = typed.iter().rev().take_while(|c| matches!(c, ',' | '.' | ';' | ':' | '!' | '?')).count();
    [all, all - tail].into_iter().filter(|&n| n > 0).find(|&n| {
        let word = core(&other[..n]);
        match word.chars().count() {
            0 | 1 => false,
            2 => is_short(to, &word),
            _ => known(to, &word),
        }
    })
}

/// Слово в нижнем регистре без знаков по краям.
fn core(chars: &[char]) -> String {
    let text: String = chars.iter().collect();
    text.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase()
}

fn is_short(lang: Lang, word: &str) -> bool {
    let word = word.to_lowercase();
    match lang {
        Lang::Ru => RU_SHORT.contains(&word.as_str()),
        Lang::En => EN_SHORT.contains(&word.as_str()) || RO_SHORT.contains(&word.as_str()),
        Lang::Ro => RO_SHORT.contains(&word.as_str()) || EN_SHORT.contains(&word.as_str()),
        Lang::Other => false,
    }
}

/// Проверка орфографии, встроенная в Windows.
struct Speller {
    russian: Option<ISpellChecker>,
    english: Option<ISpellChecker>,
    romanian: Option<ISpellChecker>,
}

impl Speller {
    fn new() -> windows::core::Result<Self> {
        let factory: ISpellCheckerFactory =
            unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)? };
        let open = |tag: PCWSTR| unsafe {
            factory.IsSupported(tag).is_ok_and(|b| b.as_bool()).then(|| factory.CreateSpellChecker(tag).ok()).flatten()
        };
        Ok(Self { russian: open(w!("ru-RU")), english: open(w!("en-US")), romanian: open(w!("ro-RO")) })
    }

    fn knows(&self, lang: Lang, word: &str) -> bool {
        let checker = match lang {
            Lang::Ru => &self.russian,
            Lang::En => &self.english,
            Lang::Ro => &self.romanian,
            Lang::Other => &None,
        };
        // Строку со знаками внутри проверка делит на части и считает верной.
        let whole = word.chars().all(|c| c.is_alphabetic() || matches!(c, '-' | '\''));
        let Some(checker) = checker.as_ref().filter(|_| whole) else { return false };
        let correct = |word: &str| unsafe {
            let text = windows::core::HSTRING::from(word);
            let Ok(errors) = checker.Check(&text) else { return false };
            let mut first = None;
            let _ = errors.Next(&mut first);
            first.is_none()
        };
        let mut chars = word.chars();
        let name: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
        correct(word) || correct(&name)
    }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0.into()) < 0 }
}

/// Нажимали ли кнопку мыши с прошлой проверки: после щелчка курсор в другом месте.
fn clicked() -> bool {
    // Без «||»: у каждой кнопки надо сбросить признак нажатия.
    [1, 2, 4].map(|button| unsafe { GetAsyncKeyState(button) } != 0).contains(&true)
}

fn layout_of(window: isize) -> HKL {
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(HWND(window as *mut _), None)) }
}

fn layouts() -> Vec<HKL> {
    let mut list = [HKL::default(); 16];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
    list[..count.clamp(0, 16) as usize].to_vec()
}

fn language(layout: HKL) -> Option<Lang> {
    // Младшие 10 бит — основной язык.
    match layout.0 as usize & 0x3FF {
        0x19 => Some(Lang::Ru),
        0x09 => Some(Lang::En),
        0x18 => Some(Lang::Ro),
        _ => None,
    }
}

fn switch_layout(window: isize, layout: HKL) {
    unsafe {
        let _ =
            PostMessageW(Some(HWND(window as *mut _)), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(layout.0 as isize));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,./ ~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>?&!-";
    const RU: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю. ЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ,?!-";

    fn fake(lang: Lang, word: &str) -> bool {
        match lang {
            Lang::Ru => ["привет", "люблю", "объём", "какой-то", "тон", "хорошо"].contains(&word),
            Lang::En => ["hello", "don't", "git", "world"].contains(&word),
            _ => ["salut", "mâine"].contains(&word),
        }
    }

    fn convert(typed: &str, known: &dyn Fn(Lang, &str) -> bool) -> Option<String> {
        let typed: Vec<char> = typed.chars().collect();
        let russian = typed.iter().any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё'));
        let (a, b, from, to) = if russian { (RU, EN, Lang::Ru, Lang::En) } else { (EN, RU, Lang::En, Lang::Ru) };
        let other: Vec<char> =
            typed.iter().map(|c| a.chars().position(|x| x == *c).map_or(*c, |i| b.chars().nth(i).unwrap())).collect();
        let n = choose(&typed, &other, from, to, known)?;
        Some(other[..n].iter().chain(&typed[n..]).collect())
    }

    #[test]
    fn wrong_layout_is_fixed() {
        for (typed, fixed) in [
            ("ghbdtn", "привет"),
            ("Ghbdtn", "Привет"),
            ("GHBDTN", "ПРИВЕТ"),
            ("ghbdtn!", "привет!"),
            ("ghbdtn,", "привет,"),
            ("ghbdtn/", "привет."),
            ("k.,k.", "люблю"),
            ("j,]`v", "объём"),
            ("rfrjq-nj", "какой-то"),
            ("yt", "не"),
            ("руддщ", "hello"),
        ] {
            assert_eq!(convert(typed, &fake).as_deref(), Some(fixed), "{typed}");
        }
    }

    #[test]
    fn correct_and_unknown_words_are_kept() {
        for typed in [
            "hello",
            "hello,",
            "don't",
            "git",
            "salut",
            "to",
            "to,",
            "nu",
            "b",
            "привет",
            "не",
            "шт",
            "kubectl",
            "ghbd",
            "NJY",
            "ghbdtn1",
            "a/ghbdtn",
            "ghbdtn_",
            "ghbdtn@b",
            "https://ghbdtn",
            "...",
            "",
        ] {
            assert_eq!(convert(typed, &fake), None, "{typed}");
        }
    }

    #[test]
    fn windows_dictionary_agrees() {
        feedback::init_com();
        let speller = Speller::new().unwrap();
        // На серверных сборках русского словаря может не быть.
        if speller.russian.is_none() || speller.english.is_none() {
            return;
        }
        let known = |lang, word: &str| speller.knows(lang, word);
        for (typed, fixed) in [
            ("ghbdtn", Some("привет")),
            ("vjcrdf", Some("москва")),
            ("k.,k.", Some("люблю")),
            ("руддщ", Some("hello")),
            ("hello", None),
            ("git", None),
            ("kubectl", None),
            ("привет", None),
            ("don't", None),
        ] {
            assert_eq!(convert(typed, &known).as_deref(), fixed, "{typed}");
        }
    }
}
