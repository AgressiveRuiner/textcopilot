//! Журнал событий. Выделенный текст пишется только при `log_selected_text = true`.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
};

use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::config::Logging;

const MAX_BYTES: u64 = 1024 * 1024;

struct State {
    path: PathBuf,
    settings: Logging,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub fn configure(path: PathBuf, settings: Logging) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State { path, settings });
}

/// Событие. Сюда нельзя передавать выделенный текст и ответы модели.
pub fn event(message: &str) {
    write(message, false);
}

/// Содержимое текста. По умолчанию ничего не делает.
pub fn sensitive(label: &str, text: &str) {
    write(&format!("{label}: {text:?}"), true);
}

fn write(message: &str, sensitive: bool) {
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(State { path, settings }) = &*state else { return };
    if !settings.enabled || sensitive && !settings.log_selected_text {
        return;
    }
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = fs::rename(path, path.with_extension("old.log"));
    }
    let t = unsafe { GetLocalTime() };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(
            file,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {message}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
    }
}
