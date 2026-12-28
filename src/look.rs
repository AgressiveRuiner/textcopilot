//! Цвета «Глины» (https://github.com/AgressiveRuiner/winrust-clay): общие для TextCopilot и ClipCopilot.

use windows::{
    Win32::System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
    },
    core::{PCSTR, w},
};

/// Все цвета в виде 0xRRGGBB.
#[derive(Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    pub card: u32,
    pub selected: u32,
    pub edge: u32,
    pub text: u32,
    pub dim: u32,
    pub accent: u32,
    /// Текст поверх `accent`.
    pub on_accent: u32,
    pub good: u32,
    pub error: u32,
}

pub const DARK: Palette = Palette {
    background: 0x191919,
    card: 0x2A2A2A,
    selected: 0x404040,
    edge: 0x303030,
    text: 0xEFEFEF,
    dim: 0x9C9C9C,
    accent: 0xD97757,
    on_accent: 0x191919,
    good: 0x5FCB66,
    error: 0xFF8A80,
};

pub const LIGHT: Palette = Palette {
    background: 0xF5F4EF,
    card: 0xFFFFFF,
    selected: 0xEFE3DB,
    edge: 0xDAD8CF,
    text: 0x1F1E1D,
    dim: 0x66635D,
    accent: 0xB04F2C,
    on_accent: 0xFFFFFF,
    good: 0x1A7A2E,
    error: 0xB3261E,
};

/// Палитра под тему приложений Windows.
pub fn current() -> &'static Palette {
    if is_light() { &LIGHT } else { &DARK }
}

/// Просит Windows рисовать меню у часов тёмным, когда тёмная тема приложений. Вызывать до создания меню.
///
/// Функция `SetPreferredAppMode` есть в Windows с версии 1809, но без имени, только под номером 135.
pub fn follow_dark_menus() {
    const ORDINAL: usize = 135;
    const ALLOW_DARK: i32 = 1;
    if build_number() < 17763 {
        return;
    }
    unsafe {
        let Ok(library) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        if let Some(function) = GetProcAddress(library, PCSTR(ORDINAL as *const u8)) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(function);
            set_mode(ALLOW_DARK);
        }
    }
}

fn build_number() -> u32 {
    let (mut text, mut size) = ([0u16; 16], 32u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if read.is_err() {
        return 0;
    }
    String::from_utf16_lossy(&text).trim_end_matches('\0').parse().unwrap_or(0)
}

fn is_light() -> bool {
    let (mut value, mut size) = (0u32, 4u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && value != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Контраст по WCAG.
    fn contrast(a: u32, b: u32) -> f64 {
        let luminance = |rgb: u32| {
            let part = |shift: u32| {
                let c = f64::from((rgb >> shift) & 0xFF) / 255.0;
                if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn windows_build_is_read() {
        assert!(build_number() > 7000, "{}", build_number());
        follow_dark_menus();
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        for p in [&DARK, &LIGHT] {
            for surface in [p.background, p.card] {
                for ink in [p.text, p.dim, p.accent, p.good, p.error] {
                    assert!(contrast(ink, surface) >= 4.5, "{ink:06X} на {surface:06X}: {}", contrast(ink, surface));
                }
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.text, p.selected) >= 4.5);
        }
    }
}
