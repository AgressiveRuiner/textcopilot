//! Копирование выделенного и вставка с полным восстановлением буфера обмена.

use std::{thread::sleep, time::Duration};

use arboard::SetExtWindows;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW,
                GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
        },
    },
    core::w,
};

use crate::{
    foreground::{self, KEY_C, KEY_V},
    i18n::tr,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ClipboardError {
    #[error(
        "{}",
        tr(
            "буфер обмена занят другой программой, попробуйте ещё раз",
            "another program is using the clipboard, try again",
            "clipboardul este folosit de alt program, încercați din nou"
        )
    )]
    Busy,
    #[error(
        "{}",
        tr(
            "отпустите Ctrl, Alt, Shift и Win после нажатия горячей клавиши",
            "release Ctrl, Alt, Shift and Win after pressing the hotkey",
            "eliberați Ctrl, Alt, Shift și Win după apăsarea combinației"
        )
    )]
    KeysHeld,
    #[error(
        "{}",
        tr(
            "Windows не приняла нажатие клавиш",
            "Windows did not accept the key press",
            "Windows nu a acceptat apăsarea tastelor"
        )
    )]
    Input,
}

/// Окно-владелец для восстановленных данных. Живёт в потоке интерфейса, поэтому
/// отвечает на WM_DESTROYCLIPBOARD, даже когда рабочий поток ждёт модель.
#[derive(Clone, Copy)]
pub struct Owner(isize);

impl Owner {
    pub fn new(window: HWND) -> Self {
        Self(window.0 as isize)
    }

    fn open(self) -> Result<Opened, ClipboardError> {
        for _ in 0..30 {
            if unsafe { OpenClipboard(Some(HWND(self.0 as *mut _))) }.is_ok() {
                return Ok(Opened);
            }
            sleep(Duration::from_millis(10));
        }
        Err(ClipboardError::Busy)
    }
}

struct Opened;

impl Drop for Opened {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// Возвращает прежнее содержимое буфера при выходе из области видимости,
/// если за это время буфер не изменил кто-то ещё.
struct Restore {
    owner: Owner,
    formats: Vec<(u32, Vec<u8>)>,
    /// Номер состояния буфера, которое создали мы. `None`: восстанавливать нечего.
    ours: Option<u32>,
}

impl Restore {
    fn capture(owner: Owner) -> Result<Self, ClipboardError> {
        let _open = owner.open()?;
        let mut formats = Vec::new();
        let mut format = 0;
        loop {
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            if is_memory_format(format)
                && let Some(data) = read(format)
            {
                formats.push((format, data));
            }
        }
        Ok(Self { owner, formats, ours: None })
    }

    fn changed_by_us(&mut self) {
        self.ours = Some(unsafe { GetClipboardSequenceNumber() });
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        let Some(ours) = self.ours else { return };
        let Ok(_open) = self.owner.open() else { return };
        unsafe {
            if GetClipboardSequenceNumber() != ours || EmptyClipboard().is_err() {
                return;
            }
            for (format, data) in &self.formats {
                write(*format, data);
            }
            // Прежнее содержимое уже было в журнале Win+V, второй раз оно там не нужно.
            if !self.formats.is_empty() {
                let format = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
                write(format, &[0]);
            }
        }
    }
}

/// Форматы, данные которых лежат в обычной памяти и копируются побайтно.
/// Картинка сохраняется через CF_DIB/CF_DIBV5: CF_BITMAP Windows восстановит из них сама.
fn is_memory_format(format: u32) -> bool {
    match format {
        // CF_BITMAP, CF_METAFILEPICT, CF_PALETTE, CF_ENHMETAFILE
        2 | 3 | 9 | 14 => false,
        // CF_OWNERDISPLAY, CF_DSP*, личные форматы и GDI-объекты
        0x80..=0x8F | 0x200..=0x3FF => false,
        0xC000.. => {
            let mut name = [0u16; 128];
            let len = unsafe { GetClipboardFormatNameW(format, &mut name) };
            let name = String::from_utf16_lossy(&name[..len.max(0) as usize]);
            // Внутренние указатели OLE: в чужом процессе они бессмысленны.
            !matches!(name.as_str(), "DataObject" | "Ole Private Data")
        }
        _ => true,
    }
}

/// Буфер обмена должен быть открыт.
fn read(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(memory);
        let source = GlobalLock(memory);
        if source.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(source.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(data)
    }
}

/// Буфер обмена должен быть открыт и очищен.
unsafe fn write(format: u32, data: &[u8]) {
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)) else { return };
        let target = GlobalLock(memory);
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), target.cast::<u8>(), data.len());
        let _ = GlobalUnlock(memory);
        // При успехе памятью владеет Windows.
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_err() {
            let _ = GlobalFree(Some(memory));
        }
    }
}

fn retry<T>(mut f: impl FnMut() -> Result<T, arboard::Error>) -> Result<Option<T>, ClipboardError> {
    for _ in 0..10 {
        match f() {
            Ok(value) => return Ok(Some(value)),
            Err(arboard::Error::ContentNotAvailable) => return Ok(None),
            Err(_) => sleep(Duration::from_millis(20)),
        }
    }
    Err(ClipboardError::Busy)
}

/// Копирует выделенный текст. `None`, если ничего не выделено.
pub fn copy_selection(owner: Owner, timeout: Duration) -> Result<Option<String>, ClipboardError> {
    if !foreground::wait_for_modifiers() {
        return Err(ClipboardError::KeysHeld);
    }
    let mut restore = Restore::capture(owner)?;
    let sequence = || unsafe { GetClipboardSequenceNumber() };
    let before = sequence();
    if !foreground::press_ctrl(KEY_C) {
        return Err(ClipboardError::Input);
    }
    if !foreground::wait_until(timeout, || sequence() != before) {
        return Ok(None);
    }
    // Приложение кладёт несколько форматов подряд: ждём, пока номер перестанет расти.
    let mut last = sequence();
    for _ in 0..20 {
        sleep(Duration::from_millis(20));
        let now = sequence();
        if now == last {
            break;
        }
        last = now;
    }
    let text = retry(|| arboard::Clipboard::new()?.get_text());
    restore.changed_by_us();
    Ok(text?.filter(|t| !t.is_empty()))
}

/// Вставляет текст через Ctrl+V и возвращает прежнее содержимое буфера.
pub fn paste(owner: Owner, text: &str, settle: Duration) -> Result<(), ClipboardError> {
    if !foreground::wait_for_modifiers() {
        return Err(ClipboardError::KeysHeld);
    }
    let mut restore = Restore::capture(owner)?;
    let set = retry(|| arboard::Clipboard::new()?.set().exclude_from_monitoring().text(text));
    restore.changed_by_us();
    set?;
    if !foreground::press_ctrl(KEY_V) {
        return Err(ClipboardError::Input);
    }
    sleep(settle);
    Ok(())
}

/// Обычное копирование по просьбе пользователя: остаётся в буфере и в журнале Win+V.
pub fn put(text: &str) -> Result<(), ClipboardError> {
    retry(|| arboard::Clipboard::new()?.set_text(text)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};

    use super::*;

    /// Один тест на всё: буфер обмена общий.
    #[test]
    fn clipboard_is_restored_unless_someone_else_changed_it() {
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .unwrap();
        let owner = Owner::new(window);
        let text = || arboard::Clipboard::new().unwrap().get_text().unwrap();
        let custom = unsafe { RegisterClipboardFormatW(w!("TextCopilotTest")) };
        {
            let _open = owner.open().unwrap();
            unsafe {
                EmptyClipboard().unwrap();
                let wide: Vec<u8> = "прежнее\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
                write(13, &wide);
                write(custom, b"\x01\x02\x03");
            }
        }

        let mut restore = Restore::capture(owner).unwrap();
        put("временное").unwrap();
        restore.changed_by_us();
        assert_eq!(text(), "временное");
        drop(restore);
        assert_eq!(text(), "прежнее");
        {
            let _open = owner.open().unwrap();
            assert_eq!(read(custom).unwrap()[..3], [1, 2, 3]);
        }

        let mut restore = Restore::capture(owner).unwrap();
        put("временное").unwrap();
        restore.changed_by_us();
        put("скопировал пользователь").unwrap();
        drop(restore);
        assert_eq!(text(), "скопировал пользователь");
    }
}
