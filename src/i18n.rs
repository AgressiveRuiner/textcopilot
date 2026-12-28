//! Язык интерфейса: русский, английский или румынский.
//!
//! На языки перевода не влияет: с английского программа всегда переводит только на русский и румынский.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::Deserialize;
use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// Значение `language` в config.toml.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Setting {
    /// Как в Windows.
    #[default]
    Auto,
    Ru,
    En,
    Ro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Ui {
    Ru,
    En,
    Ro,
}

impl Ui {
    /// Язык по коду вида `ru` или `ro-MD`.
    pub fn from_code(code: &str) -> Option<Self> {
        match code.split('-').next()?.trim().to_ascii_lowercase().as_str() {
            "ru" => Some(Ui::Ru),
            "en" => Some(Ui::En),
            "ro" => Some(Ui::Ro),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        self.pick("ru", "en", "ro")
    }

    pub fn pick<T>(self, ru: T, en: T, ro: T) -> T {
        match self {
            Ui::Ru => ru,
            Ui::En => en,
            Ui::Ro => ro,
        }
    }
}

/// До вызова `set` интерфейс русский.
static CURRENT: AtomicU8 = AtomicU8::new(Ui::Ru as u8);

pub fn set(setting: Setting) {
    let ui = match setting {
        Setting::Auto => of_windows(unsafe { GetUserDefaultUILanguage() }),
        Setting::Ru => Ui::Ru,
        Setting::En => Ui::En,
        Setting::Ro => Ui::Ro,
    };
    CURRENT.store(ui as u8, Ordering::Relaxed);
}

pub fn current() -> Ui {
    match CURRENT.load(Ordering::Relaxed) {
        0 => Ui::Ru,
        1 => Ui::En,
        _ => Ui::Ro,
    }
}

/// Строка на языке интерфейса.
pub fn tr<T>(ru: T, en: T, ro: T) -> T {
    current().pick(ru, en, ro)
}

/// То же для строк с подстановками: `trf!("Ошибка: {e}", "Error: {e}", "Eroare: {e}")`.
#[macro_export]
macro_rules! trf {
    ($ru:literal, $en:literal, $ro:literal $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Ui::Ru => format!($ru),
            $crate::i18n::Ui::En => format!($en),
            $crate::i18n::Ui::Ro => format!($ro),
        }
    };
}

/// Младшие 10 бит — язык, остальное — страна.
fn of_windows(id: u16) -> Ui {
    match id & 0x3FF {
        0x19 => Ui::Ru,
        0x18 => Ui::Ro,
        _ => Ui::En,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_language_is_recognized() {
        assert_eq!(of_windows(0x0419), Ui::Ru);
        assert_eq!(of_windows(0x0818), Ui::Ro); // Молдова
        assert_eq!(of_windows(0x0809), Ui::En);
        assert_eq!(of_windows(0x0407), Ui::En); // немецкий
    }

    #[test]
    fn codes_with_a_country_are_accepted() {
        assert_eq!(Ui::from_code("ro-MD"), Some(Ui::Ro));
        assert_eq!(Ui::from_code("de-DE"), None);
    }
}
