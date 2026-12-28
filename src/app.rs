//! Связывает всё вместе: цикл сообщений в главном потоке и рабочий поток,
//! который копирует, спрашивает модель и вставляет.

use std::{
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM},
        System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE},
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                DispatchMessageW, GetMessageW, MSG, PostMessageW, PostQuitMessage, SW_SHOWNORMAL, SetTimer,
                TranslateMessage,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    autostart::{self, State},
    clipboard::{self, Owner},
    config::{self, Config, FixMode, Paths},
    engine::{self, ClaudeEngine, EngineError, Outcome},
    feedback::{self, Insertion, Watcher},
    foreground::{self, KEY_Z, Target},
    hotkey::{Action, Hotkeys},
    i18n::{self, tr},
    lang_detect::{self, Lang},
    log,
    popup::{Choice, Content, Popup, TIMER_CLOSE, TIMER_CONFIG, WM_WAKE},
    style::{Feedback, StyleStore},
    tray::{Command, Status, Tray},
    trf, typing,
};

const MUTEX: PCWSTR = w!("Local\\TextCopilot");

/// События для главного потока.
pub enum UiEvent {
    Hotkey(u32),
    Menu(Command),
    Button(usize),
    ClosePopup,
    Timer(usize),
    Report(Report),
}

/// Сообщения рабочего потока.
pub enum Report {
    Working,
    /// Работа закончена. `Some` — API сейчас недоступен.
    Idle(Option<String>),
    Show(Content),
    Autostart(bool),
}

/// Задания рабочему потоку.
enum Job {
    Configure(Arc<Config>),
    Hotkey(Action, Option<Target>),
    Choice(Choice),
    CheckAutostart,
    ToggleAutostart,
}

static EVENTS: OnceLock<Sender<UiEvent>> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Передаёт событие главному потоку из любого места программы.
pub fn post(event: UiEvent) {
    if let Some(events) = EVENTS.get() {
        let _ = events.send(event);
        let window = HWND(WINDOW.load(Ordering::SeqCst) as *mut _);
        if !window.is_invalid() {
            unsafe {
                let _ = PostMessageW(Some(window), WM_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn is_running() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, MUTEX) }
        .map(|handle| unsafe {
            let _ = CloseHandle(handle);
        })
        .is_ok()
}

/// Запускает программу и возвращается после команды «Выход».
pub fn run(paths: Paths) -> Result<(), String> {
    // Мьютекс живёт до конца процесса.
    let mutex = unsafe { CreateMutexW(None, false, MUTEX) }.map_err(|e| e.to_string())?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }

    let store = StyleStore::new(paths.profile.clone());
    paths.ensure().map_err(|e| e.to_string())?;
    store.ensure_exists().map_err(|e| e.to_string())?;

    let (events, inbox) = mpsc::channel();
    let _ = EVENTS.set(events);
    let popup = Popup::new().map_err(|e| e.to_string())?;
    WINDOW.store(popup.window().0 as isize, Ordering::SeqCst);
    let tray = Tray::new(|command| post(UiEvent::Menu(command)))?;
    let hotkeys = Hotkeys::new(|id| post(UiEvent::Hotkey(id)))?;
    unsafe { SetTimer(Some(popup.window()), TIMER_CONFIG, 2000, None) };

    let busy = Arc::new(AtomicBool::new(false));
    let (jobs, queue) = mpsc::channel();
    let worker = Worker::new(Owner::new(popup.window()), store, busy.clone());
    thread::spawn(move || worker.run(queue));
    typing::start();

    let mut ui = Ui {
        paths,
        popup,
        tray,
        hotkeys,
        jobs,
        busy: busy.clone(),
        config: None,
        config_time: None,
        config_error: None,
        hotkey_error: None,
        api_error: None,
        working: false,
        paused: false,
    };
    ui.reload_config();
    ui.send(Job::CheckAutostart);
    log::event(concat!("запуск ", env!("CARGO_PKG_VERSION")));

    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        while let Ok(event) = inbox.try_recv() {
            ui.handle(event);
        }
    }

    typing::configure(None);
    // Дать рабочему потоку вернуть буфер обмена, если он как раз вставляет.
    ui.popup.hide();
    foreground::wait_until(Duration::from_millis(1500), || !busy.load(Ordering::SeqCst));
    log::event("выход");
    unsafe {
        let _ = CloseHandle(mutex);
    }
    Ok(())
}

struct Ui {
    paths: Paths,
    popup: Popup,
    tray: Tray,
    hotkeys: Hotkeys,
    jobs: Sender<Job>,
    busy: Arc<AtomicBool>,
    config: Option<Arc<Config>>,
    config_time: Option<SystemTime>,
    config_error: Option<String>,
    hotkey_error: Option<String>,
    api_error: Option<String>,
    working: bool,
    paused: bool,
}

impl Ui {
    fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Ставит задание, если рабочий поток свободен.
    fn send_exclusive(&self, job: Job) {
        if !self.busy.swap(true, Ordering::SeqCst) {
            self.send(job);
        }
    }

    fn handle(&mut self, event: UiEvent) {
        match event {
            UiEvent::Hotkey(id) => {
                if let Some(action) = self.hotkeys.action(id) {
                    self.popup.hide();
                    self.send_exclusive(Job::Hotkey(action, Target::current()));
                }
            }
            UiEvent::Button(button) => {
                if let Some(choice) = self.popup.choice(button) {
                    self.popup.hide();
                    if choice != Choice::Close {
                        self.send_exclusive(Job::Choice(choice));
                    }
                }
            }
            UiEvent::ClosePopup | UiEvent::Timer(TIMER_CLOSE) => self.popup.hide(),
            UiEvent::Timer(TIMER_CONFIG) => {
                if self.config_time != modified(&self.paths.config) {
                    self.reload_config();
                }
            }
            UiEvent::Timer(_) => {}
            UiEvent::Menu(command) => self.menu(command),
            UiEvent::Report(report) => match report {
                Report::Working => {
                    self.working = true;
                    self.refresh();
                }
                Report::Idle(api_error) => {
                    self.working = false;
                    self.api_error = api_error;
                    self.refresh();
                }
                Report::Show(content) => self.show(&content),
                Report::Autostart(enabled) => self.tray.set_autostart(enabled),
            },
        }
    }

    fn menu(&mut self, command: Command) {
        match command {
            Command::TogglePause => {
                self.paused = !self.paused;
                self.popup.hide();
                self.apply_hotkeys();
                self.refresh();
            }
            Command::ToggleLayout => self.toggle_layout(),
            Command::ToggleAutostart => self.send(Job::ToggleAutostart),
            Command::OpenConfig => open(&self.paths.config),
            Command::OpenProfile => open(&self.paths.profile),
            Command::Exit => unsafe { PostQuitMessage(0) },
        }
    }

    fn toggle_layout(&mut self) {
        let Some(enabled) = self.config.as_ref().map(|c| c.typing.layout) else { return };
        let path = &self.paths.config;
        let result = std::fs::read_to_string(path).and_then(|text| {
            std::fs::write(path, config::set_value(&text, "typing", "layout", &(!enabled).to_string()))
        });
        if let Err(e) = result {
            log::event(&format!("config.toml: {e}"));
            self.show(&Content::Message {
                text: tr(
                    "Не удалось сохранить настройку",
                    "Could not save the setting",
                    "Setarea nu a putut fi salvată",
                )
                .into(),
                error: true,
            });
        }
        self.reload_config();
        // Меню само переставило галочку: возвращаем ту, что в файле.
        if let Some(config) = &self.config {
            self.tray.set_layout(config.typing.layout);
        }
    }

    fn show(&mut self, content: &Content) {
        let timeout = self.config.as_ref().map_or(60, |c| c.behavior.popup_timeout_secs);
        if let Err(e) = self.popup.show(content, timeout) {
            log::event(&format!("не удалось показать окно: {e}"));
        }
    }

    fn reload_config(&mut self) {
        self.config_time = modified(&self.paths.config);
        match Config::load(&self.paths.config) {
            Ok(config) => {
                i18n::set(config.language);
                self.tray.translate();
                log::configure(self.paths.log.clone(), config.logging.clone());
                let config = Arc::new(config);
                self.config = Some(config.clone());
                self.config_error = None;
                self.tray.set_layout(config.typing.layout);
                self.send(Job::Configure(config));
                self.apply_hotkeys();
            }
            // Прежняя конфигурация продолжает работать.
            Err(e) => {
                let text = e.to_string();
                self.show(&Content::Message { text: text.clone(), error: true });
                self.config_error = Some(text);
            }
        }
        self.refresh();
    }

    fn apply_hotkeys(&mut self) {
        self.hotkey_error = None;
        typing::configure(self.config.clone().filter(|c| c.typing.layout && !self.paused));
        match &self.config {
            Some(config) if !self.paused => {
                if let Err(e) = self.hotkeys.apply(&config.hotkeys) {
                    log::event(&format!("горячие клавиши: {e}"));
                    self.show(&Content::Message {
                        text: trf!("Горячие клавиши: {e}", "Hotkeys: {e}", "Combinații de taste: {e}"),
                        error: true,
                    });
                    self.hotkey_error = Some(e);
                }
            }
            _ => self.hotkeys.release(),
        }
    }

    fn refresh(&self) {
        let error = self.config_error.as_ref().or(self.hotkey_error.as_ref()).or(self.api_error.as_ref());
        match error {
            _ if self.paused => self.tray.set_status(Status::Paused, ""),
            _ if self.working => self.tray.set_status(Status::Working, ""),
            Some(e) => self.tray.set_status(Status::Error, e),
            None => {
                let key = self.config.as_ref().map_or("", |c| c.hotkeys.process.as_str());
                self.tray.set_status(Status::Active, key);
            }
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|m| m.modified()).ok()
}

fn open(path: &Path) {
    let file = HSTRING::from(path.as_os_str());
    let run = |program: PCWSTR, argument: PCWSTR| unsafe {
        ShellExecuteW(None, w!("open"), program, argument, None, SW_SHOWNORMAL).0 as isize
    };
    // Значение до 32 включительно — ошибка: чаще всего для .toml не выбрана программа.
    if run(PCWSTR(file.as_ptr()), PCWSTR::null()) <= 32 {
        let quoted = HSTRING::from(format!("\"{}\"", path.display()));
        run(w!("notepad.exe"), PCWSTR(quoted.as_ptr()));
    }
}

/// Текст, взятый из приложения.
#[derive(Clone)]
struct Selection {
    target: Target,
    /// Точно как в приложении, с пробелами по краям.
    raw: String,
}

impl Selection {
    fn core(&self) -> &str {
        self.raw.trim()
    }

    /// Возвращает результату пробелы по краям и переводы строк исходного текста.
    fn dress(&self, text: &str) -> String {
        let core = self.core();
        let start = self.raw.len() - self.raw.trim_start().len();
        let (lead, tail) = (&self.raw[..start], &self.raw[start + core.len()..]);
        let mut text = text.trim().replace("\r\n", "\n");
        if self.raw.contains("\r\n") {
            text = text.replace('\n', "\r\n");
        }
        format!("{lead}{text}{tail}")
    }
}

/// Результат, который ждёт решения пользователя в окне.
struct Pending {
    selection: Selection,
    outcome: Outcome,
}

struct Last {
    target: Target,
    insertion: Insertion,
    at: Instant,
}

/// Чем закончилась попытка заменить выделенное.
enum Replace {
    Done,
    WindowChanged,
    SelectionChanged,
}

struct Worker {
    owner: Owner,
    store: StyleStore,
    busy: Arc<AtomicBool>,
    config: Option<Arc<Config>>,
    engine: Option<ClaudeEngine>,
    pending: Option<Pending>,
    last: Option<Last>,
    watcher: Watcher,
    api_error: Option<String>,
}

fn report(report: Report) {
    post(UiEvent::Report(report));
}

fn message(text: impl Into<String>, error: bool) {
    report(Report::Show(Content::Message { text: text.into(), error }));
}

impl Worker {
    fn new(owner: Owner, store: StyleStore, busy: Arc<AtomicBool>) -> Self {
        Self {
            owner,
            store,
            busy,
            config: None,
            engine: None,
            pending: None,
            last: None,
            watcher: Watcher::default(),
            api_error: None,
        }
    }

    fn run(mut self, queue: Receiver<Job>) {
        feedback::init_com();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("не удалось создать tokio runtime");
        while let Ok(job) = queue.recv() {
            match job {
                Job::Configure(config) => {
                    self.config = Some(config);
                    self.engine = None;
                    if let Ok(profile) = self.store.load() {
                        typing::set_exceptions(&profile.layout_exceptions);
                    }
                }
                Job::CheckAutostart => self.report_autostart(),
                Job::ToggleAutostart => self.toggle_autostart(),
                Job::Hotkey(action, target) => {
                    if let (Some(config), Some(target)) = (self.config.clone(), target)
                        && allowed(&config, &target)
                    {
                        let result = match action {
                            Action::Process => runtime.block_on(self.process(&config, target)),
                            Action::Undo => self.undo(&config, target),
                            Action::Learn => self.learn(&config, target),
                        };
                        self.finish(result);
                    }
                    self.busy.store(false, Ordering::SeqCst);
                }
                Job::Choice(choice) => {
                    if let (Some(config), Some(pending)) = (self.config.clone(), self.pending.take()) {
                        let result = self.choose(&config, pending, choice);
                        self.finish(result);
                    }
                    self.busy.store(false, Ordering::SeqCst);
                }
            }
        }
    }

    fn finish(&self, result: Result<(), String>) {
        report(Report::Idle(self.api_error.clone()));
        if let Err(e) = result {
            log::event(&format!("ошибка: {e}"));
            message(e, true);
        }
    }

    fn copy(&self, config: &Config) -> Result<Option<String>, String> {
        clipboard::copy_selection(self.owner, Duration::from_millis(config.behavior.copy_timeout_ms))
            .map_err(|e| capitalize(&e.to_string()))
    }

    async fn process(&mut self, config: &Config, target: Target) -> Result<(), String> {
        self.pending = None;
        let Some(raw) = self.copy(config)? else {
            message(tr("Сначала выделите текст", "Select some text first", "Selectați mai întâi un text"), false);
            return Ok(());
        };
        let selection = Selection { target, raw };
        let text = selection.core();
        let length = text.chars().count();
        if length == 0 {
            message(tr("Сначала выделите текст", "Select some text first", "Selectați mai întâi un text"), false);
            return Ok(());
        }
        if length > config.behavior.max_chars {
            let limit = config.behavior.max_chars;
            return Err(trf!(
                "Выделено {length} символов, а предел {limit} (behavior.max_chars)",
                "{length} characters selected, the limit is {limit} (behavior.max_chars)",
                "Sunt selectate {length} caractere, limita este {limit} (behavior.max_chars)"
            ));
        }
        report(Report::Working);
        log::sensitive("выделено", text);

        let local = lang_detect::detect(text);
        let profile = self.store.load().map_err(|e| capitalize(&e.to_string()))?;
        let started = Instant::now();
        let answer = match self.engine(config) {
            Ok(engine) => engine::transform(engine, text, local, &profile).await,
            Err(e) => Err(e),
        };
        let (outcome, raw_answer) = match answer {
            Ok(answer) => {
                self.api_error = None;
                answer
            }
            Err(e) => {
                let text = capitalize(&e.to_string());
                // Отклонённый ответ и отказ — не поломка API: значок остаётся зелёным.
                self.api_error = match e {
                    EngineError::Invalid(_) | EngineError::Refused | EngineError::TooLong => None,
                    _ => Some(text.clone()),
                };
                if e == EngineError::Auth {
                    self.engine = None; // ключ могли поменять
                }
                return Err(text);
            }
        };
        log::event(&format!(
            "обработано: язык {}, символов {length}, {:.1} с",
            match &outcome {
                Outcome::Fixed { lang, .. } => lang.code(),
                Outcome::Translated { .. } => "en",
                Outcome::Unsupported => "other",
            },
            started.elapsed().as_secs_f32()
        ));
        log::sensitive("ответ", &raw_answer);

        match &outcome {
            Outcome::Unsupported => message(
                tr(
                    "Поддерживаются только английский, русский и румынский",
                    "Only English, Russian and Romanian are supported",
                    "Sunt acceptate doar engleza, rusa și româna",
                ),
                false,
            ),
            Outcome::Translated { ru, ro } => {
                report(Report::Show(Content::Translation { ru: ru.clone(), ro: ro.clone() }));
                self.pending = Some(Pending { selection, outcome });
            }
            Outcome::Fixed { lang, text: fixed } => {
                if config.style.learn_frequent_words
                    && let Err(e) = self.store.update(|p| p.count_words(text, fixed))
                {
                    log::event(&format!("частые слова: {e}"));
                }
                if fixed.trim() == text {
                    message(tr("Исправлять нечего", "Nothing to correct", "Nu este nimic de corectat"), false);
                    return Ok(());
                }
                let note = match config.behavior.fix_mode {
                    FixMode::Preview => "",
                    FixMode::Replace => match self.replace(config, &selection, fixed, *lang, true)? {
                        Replace::Done => return Ok(()),
                        Replace::WindowChanged => tr(
                            "Активное окно сменилось, текст не заменён",
                            "The active window changed, the text was not replaced",
                            "Fereastra activă s-a schimbat, textul nu a fost înlocuit",
                        ),
                        Replace::SelectionChanged => tr(
                            "Выделение изменилось, текст не заменён",
                            "The selection changed, the text was not replaced",
                            "Selecția s-a schimbat, textul nu a fost înlocuit",
                        ),
                    },
                };
                report(Report::Show(Content::Fix {
                    original: selection.raw.clone(),
                    fixed: fixed.clone(),
                    note: note.into(),
                }));
                self.pending = Some(Pending { selection, outcome });
            }
        }
        Ok(())
    }

    fn engine(&mut self, config: &Config) -> Result<&ClaudeEngine, EngineError> {
        if self.engine.is_none() {
            self.engine = Some(ClaudeEngine::new(&config.engine)?);
        }
        self.engine.as_ref().ok_or(EngineError::Auth)
    }

    /// Заменяет выделенное, только если в том же окне выделен тот же текст.
    fn replace(
        &mut self,
        config: &Config,
        selection: &Selection,
        text: &str,
        lang: Lang,
        is_fix: bool,
    ) -> Result<Replace, String> {
        if !selection.target.is_foreground() {
            return Ok(Replace::WindowChanged);
        }
        if self.copy(config)?.as_deref() != Some(selection.raw.as_str()) {
            return Ok(Replace::SelectionChanged);
        }
        // Пока копировали, пользователь мог переключиться.
        if !selection.target.is_foreground() {
            return Ok(Replace::WindowChanged);
        }
        self.watcher.stop();
        clipboard::paste(self.owner, &selection.dress(text), Duration::from_millis(config.behavior.paste_settle_ms))
            .map_err(|e| capitalize(&e.to_string()))?;

        let insertion = Insertion {
            pid: selection.target.pid,
            original: is_fix.then(|| selection.core().to_owned()),
            inserted: text.trim().to_owned(),
            lang,
        };
        if config.style.auto_learn {
            self.watcher.watch(insertion.clone(), self.store.clone(), Duration::from_secs(config.style.watch_secs));
        }
        self.last = Some(Last { target: selection.target.clone(), insertion, at: Instant::now() });
        Ok(Replace::Done)
    }

    /// Кнопка в окне.
    fn choose(&mut self, config: &Config, pending: Pending, choice: Choice) -> Result<(), String> {
        let put = |text: &str| clipboard::put(text).map_err(|e| capitalize(&e.to_string()));
        let Pending { selection, outcome } = pending;
        let (text, lang, is_fix) = match (choice, &outcome) {
            (Choice::InsertRu, Outcome::Translated { ru, .. }) => (ru, Lang::Ru, false),
            (Choice::InsertRo, Outcome::Translated { ro, .. }) => (ro, Lang::Ro, false),
            (Choice::Replace, Outcome::Fixed { lang, text }) => (text, *lang, true),
            (Choice::CopyBoth, Outcome::Translated { ru, ro }) => {
                return put(&format!("{}\r\n\r\n{}", ru.trim(), ro.trim()));
            }
            (Choice::Copy, Outcome::Fixed { text, .. }) => return put(text.trim()),
            _ => return Ok(()),
        };
        let replaced = if selection.target.activate() {
            self.replace(config, &selection, text, lang, is_fix)?
        } else {
            Replace::WindowChanged
        };
        if !matches!(replaced, Replace::Done) {
            put(text.trim())?;
            message(
                tr(
                    "Исходный текст больше не выделен. Результат скопирован в буфер обмена",
                    "The original text is no longer selected. The result was copied to the clipboard",
                    "Textul inițial nu mai este selectat. Rezultatul a fost copiat în clipboard",
                ),
                false,
            );
        }
        Ok(())
    }

    fn undo(&mut self, config: &Config, target: Target) -> Result<(), String> {
        if let Some(word) = typing::undo(&target) {
            // Больше не исправлять это слово.
            let words = self.store.update(|p| {
                if !p.layout_exceptions.contains(&word) {
                    p.layout_exceptions.push(word);
                }
                p.layout_exceptions.clone()
            });
            typing::set_exceptions(&words.map_err(|e| capitalize(&e.to_string()))?);
            log::event("раскладка: исправление отменено");
            return Ok(());
        }
        let limit = Duration::from_secs(config.behavior.undo_window_secs);
        let Some(last) = self.last.take_if(|l| l.target == target && l.at.elapsed() < limit) else {
            message(tr("Здесь нечего откатывать", "Nothing to undo here", "Nu este nimic de anulat aici"), false);
            return Ok(());
        };
        self.watcher.discard();
        if !foreground::wait_for_modifiers() || !foreground::press_ctrl(KEY_Z) {
            return Err(tr("Не удалось нажать Ctrl+Z", "Could not press Ctrl+Z", "Nu s-a putut apăsa Ctrl+Z").into());
        }
        if let Some(original) = &last.insertion.original {
            let Insertion { inserted, lang, .. } = &last.insertion;
            let n = self
                .store
                .update(|p| p.learn(inserted, original, *lang, Feedback::Undone))
                .map_err(|e| capitalize(&e.to_string()))?;
            log::event(&format!("откат: предпочтений учтено {n}"));
        }
        Ok(())
    }

    fn learn(&mut self, config: &Config, _target: Target) -> Result<(), String> {
        let Some(Last { insertion, .. }) = &self.last else {
            message(
                tr(
                    "Сначала исправьте или переведите какой-нибудь текст",
                    "Correct or translate some text first",
                    "Corectați sau traduceți mai întâi un text",
                ),
                false,
            );
            return Ok(());
        };
        let Some(preferred) = self.copy(config)? else {
            message(
                tr(
                    "Выделите свой вариант текста и нажмите ещё раз",
                    "Select your version of the text and press again",
                    "Selectați varianta dvs. de text și apăsați din nou",
                ),
                false,
            );
            return Ok(());
        };
        self.watcher.discard(); // эта же правка не должна засчитаться дважды
        let n = self
            .store
            .update(|p| p.learn(&insertion.inserted, &preferred, insertion.lang, Feedback::Edited))
            .map_err(|e| capitalize(&e.to_string()))?;
        message(
            match n {
                0 => tr("Новых предпочтений не нашлось", "No new preferences found", "Nu s-au găsit preferințe noi")
                    .to_owned(),
                n => trf!("Запомнил. Предпочтений: {n}", "Remembered. Preferences: {n}", "Am reținut. Preferințe: {n}"),
            },
            false,
        );
        Ok(())
    }

    fn report_autostart(&self) {
        match autostart::state() {
            Ok(state) => report(Report::Autostart(state == State::Enabled)),
            Err(e) => {
                log::event(&format!("автозапуск: {e}"));
                report(Report::Autostart(false));
            }
        }
    }

    fn toggle_autostart(&self) {
        let result = autostart::state().and_then(|state| match state {
            State::Enabled => autostart::remove(),
            _ => autostart::install(),
        });
        if let Err(e) = result {
            message(trf!("Автозапуск: {e}", "Autostart: {e}", "Pornire automată: {e}"), true);
        }
        self.report_autostart();
    }
}

/// Можно ли работать в этом приложении. Если имя процесса неизвестно, отказываемся.
fn allowed(config: &Config, target: &Target) -> bool {
    let reason = blocked(config, target);
    if let Some(reason) = reason {
        log::event(&format!("пропущено: {reason}"));
    }
    reason.is_none()
}

/// Почему в этом приложении работать нельзя.
pub fn blocked(config: &Config, target: &Target) -> Option<&'static str> {
    match &target.exe {
        None => Some("процесс не определён"),
        Some(exe) if config.is_excluded(exe) => Some("приложение в excluded_processes"),
        _ if config.block_fullscreen && foreground::is_fullscreen_app() => Some("полноэкранное приложение"),
        _ if feedback::focus_is_password() => Some("поле пароля"),
        _ => None,
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_keeps_outer_spaces_and_line_breaks() {
        let selection = |raw: &str| Selection { target: Target::none(), raw: raw.into() };
        assert_eq!(selection("  превет\r\nмир \r\n").dress("привет\nмир"), "  привет\r\nмир \r\n");
        assert_eq!(selection("слово ").dress("Слово"), "Слово ");
        assert_eq!(selection("а").dress(" б\n"), "б");
    }
}
