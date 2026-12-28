#[cfg(not(windows))]
compile_error!("TextCopilot собирается только под Windows");

pub mod app;
pub mod autostart;
pub mod clipboard;
pub mod config;
pub mod engine;
pub mod feedback;
pub mod foreground;
pub mod hotkey;
pub mod i18n;
pub mod lang_detect;
pub mod log;
pub mod look;
pub mod popup;
pub mod style;
pub mod tray;
pub mod typing;
