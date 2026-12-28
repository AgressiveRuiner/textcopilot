//! Компактное окно у курсора. Не забирает фокус, поэтому выделение в приложении остаётся на месте.

use std::mem::size_of;

use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Gdi::{
                COLOR_BTNFACE, CreateFontIndirectW, DeleteObject, GetMonitorInfoW, HBRUSH, HFONT, LOGFONTW,
                MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            },
        },
        System::LibraryLoader::{GetModuleHandleW, LoadLibraryW},
        UI::{
            Controls::RichEdit::{
                CFE_BOLD, CFE_EFFECTS, CFE_STRIKEOUT, CFM_BOLD, CFM_COLOR, CFM_STRIKEOUT, CHARFORMATW,
                EM_SETCHARFORMAT, SCF_SELECTION,
            },
            Controls::{EM_POSFROMCHAR, EM_REPLACESEL, EM_SETSEL},
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    app::{UiEvent, post},
    i18n::tr,
    style::{Piece, diff},
};

/// Будит цикл сообщений, когда в очереди появилось событие.
pub const WM_WAKE: u32 = WM_APP + 1;
pub const TIMER_CLOSE: usize = 1;
pub const TIMER_CONFIG: usize = 2;
const FIRST_BUTTON: usize = 100;
const HOTKEY_CLOSE: i32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    InsertRu,
    InsertRo,
    CopyBoth,
    Replace,
    Copy,
    Close,
}

#[derive(Debug, Clone)]
pub enum Content {
    Translation { ru: String, ro: String },
    Fix { original: String, fixed: String, note: String },
    Message { text: String, error: bool },
}

pub struct Popup {
    window: HWND,
    children: Vec<HWND>,
    fonts: Vec<HFONT>,
    choices: Vec<Choice>,
    visible: bool,
}

struct Run {
    text: String,
    color: u32,
    effects: CFE_EFFECTS,
}

const BLACK: u32 = 0x00_1F_1F_1F;
const GREY: u32 = 0x00_70_70_70;
const RED: u32 = 0x00_28_28_C4; // BGR
const GREEN: u32 = 0x00_30_80_1A;

fn run(text: impl Into<String>, color: u32) -> Run {
    Run { text: text.into(), color, effects: CFE_EFFECTS(0) }
}

fn heading(text: &str) -> Run {
    Run { text: text.into(), color: GREY, effects: CFE_BOLD }
}

impl Popup {
    /// Создаёт скрытое окно. Оно же принимает системные сообщения программы.
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            // Регистрирует класс RICHEDIT50W.
            LoadLibraryW(w!("Msftedit.dll"))?;
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW {
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: HBRUSH((COLOR_BTNFACE.0 as usize + 1) as *mut _),
                lpszClassName: w!("TextCopilotPopup"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!("TextCopilot"),
                WS_POPUP | WS_BORDER | WS_CLIPCHILDREN,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            // На Windows 10 атрибута нет, и это не ошибка.
            let corners = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                window,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corners).cast(),
                size_of_val(&corners) as u32,
            );
            Ok(Self { window, children: Vec::new(), fonts: Vec::new(), choices: Vec::new(), visible: false })
        }
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    pub fn choice(&self, button: usize) -> Option<Choice> {
        self.choices.get(button).copied().filter(|_| self.visible)
    }

    pub fn hide(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), TIMER_CLOSE);
            for id in 0..self.choices.len() as i32 {
                let _ = UnregisterHotKey(Some(self.window), id);
            }
            let _ = UnregisterHotKey(Some(self.window), HOTKEY_CLOSE);
            let _ = ShowWindow(self.window, SW_HIDE);
            for child in self.children.drain(..) {
                let _ = DestroyWindow(child);
            }
            for font in self.fonts.drain(..) {
                let _ = DeleteObject(font.into());
            }
        }
        self.choices.clear();
        self.visible = false;
    }

    pub fn show(&mut self, content: &Content, timeout_secs: u32) -> windows::core::Result<()> {
        self.hide();
        let (runs, buttons, hint) = describe(content);
        let seconds = match content {
            Content::Message { .. } => 6,
            _ => timeout_secs,
        };
        unsafe {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dpi, mut dpi_y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            let px = |v: i32| v * dpi as i32 / 96;

            let font = self.font(px(-14));
            let small = self.font(px(-12));
            let (width, pad) = (px(460), px(12));
            let inner = width - 2 * pad;

            let edit = self.child(
                w!("RICHEDIT50W"),
                "",
                WS_VSCROLL | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
                RECT { left: pad, top: pad, right: inner, bottom: px(400) },
                0,
                font,
            )?;
            fill(edit, &runs);
            let text_height = (bottom_of_text(edit) + px(24)).clamp(px(40), px(320));
            SetWindowPos(edit, None, 0, 0, inner, text_height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE)?;

            let mut y = pad + text_height + pad;
            let gap = px(8);
            let count = buttons.len() as i32;
            let button_width = ((inner - gap * (count - 1)) / count).min(px(140));
            for (i, (label, choice)) in buttons.iter().enumerate() {
                let x = pad + (button_width + gap) * i as i32;
                self.child(
                    w!("BUTTON"),
                    label,
                    WINDOW_STYLE(BS_PUSHBUTTON as u32),
                    RECT { left: x, top: y, right: button_width, bottom: px(30) },
                    FIRST_BUTTON + i,
                    font,
                )?;
                self.choices.push(*choice);
            }
            y += px(30) + gap;
            if !hint.is_empty() {
                self.child(
                    w!("STATIC"),
                    hint,
                    WINDOW_STYLE(0),
                    RECT { left: pad, top: y, right: inner, bottom: px(18) },
                    0,
                    small,
                )?;
                y += px(18) + gap;
            }

            // Рядом с курсором, но целиком в пределах монитора.
            let area = info.rcWork;
            let height = y + 2;
            let x = (cursor.x + px(12)).min(area.right - width).max(area.left);
            let mut top = cursor.y + px(16);
            if top + height > area.bottom {
                top = (cursor.y - height - px(8)).max(area.top);
            }
            SetWindowPos(self.window, Some(HWND_TOPMOST), x, top, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
            self.visible = true;

            // Окно без фокуса не получает клавиш, поэтому на время показа регистрируем их глобально.
            for i in 0..self.choices.len().min(9) {
                if self.choices[i] != Choice::Close {
                    let key = b'1' as u32 + i as u32;
                    let _ = RegisterHotKey(Some(self.window), i as i32, MOD_CONTROL | MOD_NOREPEAT, key);
                }
            }
            let _ = RegisterHotKey(Some(self.window), HOTKEY_CLOSE, MOD_NOREPEAT, VK_ESCAPE.0.into());
            if seconds > 0 {
                SetTimer(Some(self.window), TIMER_CLOSE, seconds.saturating_mul(1000), None);
            }
        }
        Ok(())
    }

    fn font(&mut self, height: i32) -> HFONT {
        let mut desc = LOGFONTW { lfHeight: height, lfWeight: 400, ..Default::default() };
        for (slot, unit) in desc.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
            *slot = unit;
        }
        let font = unsafe { CreateFontIndirectW(&desc) };
        self.fonts.push(font);
        font
    }

    /// В `place` поля right и bottom — это ширина и высота.
    fn child(
        &mut self,
        class: PCWSTR,
        text: &str,
        style: WINDOW_STYLE,
        place: RECT,
        id: usize,
        font: HFONT,
    ) -> windows::core::Result<HWND> {
        unsafe {
            let child = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | style,
                place.left,
                place.top,
                place.right,
                place.bottom,
                Some(self.window),
                Some(HMENU(id as *mut _)),
                None,
                None,
            )?;
            SendMessageW(child, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            self.children.push(child);
            Ok(child)
        }
    }
}

fn describe(content: &Content) -> (Vec<Run>, Vec<(&'static str, Choice)>, &'static str) {
    match content {
        Content::Translation { ru, ro } => (
            vec![heading("RU\n"), run(format!("{}\n\n", ru.trim()), BLACK), heading("RO\n"), run(ro.trim(), BLACK)],
            vec![
                (tr("Вставить RU", "Insert RU", "Inserează RU"), Choice::InsertRu),
                (tr("Вставить RO", "Insert RO", "Inserează RO"), Choice::InsertRo),
                (tr("Копировать оба", "Copy both", "Copiază ambele"), Choice::CopyBoth),
            ],
            tr(
                "Ctrl+1: RU    Ctrl+2: RO    Ctrl+3: оба в буфер    Esc: закрыть",
                "Ctrl+1: RU    Ctrl+2: RO    Ctrl+3: copy both    Esc: close",
                "Ctrl+1: RU    Ctrl+2: RO    Ctrl+3: copiază ambele    Esc: închide",
            ),
        ),
        Content::Fix { original, fixed, note } => {
            let mut runs = Vec::new();
            if !note.is_empty() {
                runs.push(heading(&format!("{note}\n")));
            }
            runs.extend(diff(original.trim(), fixed.trim()).into_iter().map(|piece| match piece {
                Piece::Same(s) => run(s, BLACK),
                Piece::Added(s) => run(s, GREEN),
                Piece::Removed(s) => Run { text: s, color: RED, effects: CFE_STRIKEOUT },
            }));
            (
                runs,
                vec![
                    (tr("Заменить", "Replace", "Înlocuiește"), Choice::Replace),
                    (tr("Копировать", "Copy", "Copiază"), Choice::Copy),
                    (tr("Закрыть", "Close", "Închide"), Choice::Close),
                ],
                tr(
                    "Ctrl+1: заменить    Ctrl+2: копировать    Esc: закрыть",
                    "Ctrl+1: replace    Ctrl+2: copy    Esc: close",
                    "Ctrl+1: înlocuiește    Ctrl+2: copiază    Esc: închide",
                ),
            )
        }
        Content::Message { text, error } => (
            vec![run(text.as_str(), if *error { RED } else { BLACK })],
            vec![(tr("Закрыть", "Close", "Închide"), Choice::Close)],
            "",
        ),
    }
}

unsafe fn fill(edit: HWND, runs: &[Run]) {
    for run in runs {
        let format = CHARFORMATW {
            cbSize: size_of::<CHARFORMATW>() as u32,
            dwMask: CFM_COLOR | CFM_BOLD | CFM_STRIKEOUT,
            dwEffects: run.effects,
            crTextColor: COLORREF(run.color),
            ..Default::default()
        };
        let text = HSTRING::from(run.text.replace("\r\n", "\n").as_str());
        unsafe {
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(usize::MAX)), Some(LPARAM(-1)));
            SendMessageW(
                edit,
                EM_SETCHARFORMAT,
                Some(WPARAM(SCF_SELECTION as usize)),
                Some(LPARAM(&raw const format as isize)),
            );
            SendMessageW(edit, EM_REPLACESEL, Some(WPARAM(0)), Some(LPARAM(text.as_ptr() as isize)));
        }
    }
}

/// Координата последней строки. Заодно прокручивает текст к началу.
unsafe fn bottom_of_text(edit: HWND) -> i32 {
    unsafe {
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        SendMessageW(edit, WM_VSCROLL, Some(WPARAM(SB_TOP.0 as usize)), None);
        let length = SendMessageW(edit, WM_GETTEXTLENGTH, None, None).0;
        let mut point = POINT::default();
        SendMessageW(edit, EM_POSFROMCHAR, Some(WPARAM(&raw mut point as usize)), Some(LPARAM(length)));
        point.y
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_COMMAND => {
            // Младшее слово — номер кнопки, старшее — BN_CLICKED (0).
            let id = wparam.0 & 0xFFFF;
            if wparam.0 >> 16 == 0 && id >= FIRST_BUTTON {
                post(UiEvent::Button(id - FIRST_BUTTON));
            }
            return LRESULT(0);
        }
        WM_HOTKEY => {
            post(match wparam.0 as i32 {
                HOTKEY_CLOSE => UiEvent::ClosePopup,
                id => UiEvent::Button(id as usize),
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            post(UiEvent::Timer(wparam.0));
            return LRESULT(0);
        }
        WM_CLOSE => {
            post(UiEvent::ClosePopup);
            return LRESULT(0);
        }
        WM_WAKE => return LRESULT(0),
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
