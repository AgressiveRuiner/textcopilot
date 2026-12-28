//! Значок в системном трее и его меню.

use std::{cell::Cell, sync::Arc};

use crate::i18n::tr;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Active,
    Working,
    Paused,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    TogglePause,
    ToggleLayout,
    ToggleAutostart,
    OpenConfig,
    OpenProfile,
    Exit,
}

pub struct Tray {
    icon: TrayIcon,
    pause: MenuItem,
    layout: CheckMenuItem,
    autostart: MenuItem,
    config: MenuItem,
    profile: MenuItem,
    exit: MenuItem,
    /// `None`, пока состояние автозапуска проверяется.
    autostart_enabled: Cell<Option<bool>>,
}

const ITEMS: [(&str, Command); 6] = [
    ("pause", Command::TogglePause),
    ("layout", Command::ToggleLayout),
    ("autostart", Command::ToggleAutostart),
    ("config", Command::OpenConfig),
    ("profile", Command::OpenProfile),
    ("exit", Command::Exit),
];

impl Tray {
    pub fn new(on_command: impl Fn(Command) + Send + Sync + 'static) -> Result<Self, String> {
        crate::look::follow_dark_menus();
        // Тексты ставит `translate`.
        let item = |id: &str, enabled: bool| MenuItem::with_id(id, "", enabled, None);
        let pause = item("pause", true);
        let autostart = item("autostart", false);
        let layout = CheckMenuItem::with_id("layout", "", true, false, None);
        let (config, profile, exit) = (item("config", true), item("profile", true), item("exit", true));
        let menu = Menu::with_items(&[
            &pause,
            &layout,
            &autostart,
            &PredefinedMenuItem::separator(),
            &config,
            &profile,
            &PredefinedMenuItem::separator(),
            &exit,
        ])
        .map_err(|e| e.to_string())?;

        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, command)) = ITEMS.iter().find(|(id, _)| event.id() == id) {
                on_command(*command);
            }
        })));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("TextCopilot")
            .with_icon(draw(Status::Active)?)
            .build()
            .map_err(|e| e.to_string())?;
        let tray = Self { icon, pause, layout, autostart, config, profile, exit, autostart_enabled: Cell::new(None) };
        tray.translate();
        tray.set_status(Status::Active, "");
        Ok(tray)
    }

    /// Пункты меню на текущем языке. Паузу и подсказку обновляет `set_status`.
    pub fn translate(&self) {
        self.layout.set_text(tr(
            "Исправлять раскладку при наборе",
            "Fix the keyboard layout while typing",
            "Corectează aranjamentul tastaturii la tastare",
        ));
        self.config.set_text(tr("Открыть config.toml", "Open config.toml", "Deschide config.toml"));
        self.profile.set_text(tr("Открыть профиль стиля", "Open style profile", "Deschide profilul de stil"));
        self.exit.set_text(tr("Выход", "Exit", "Ieșire"));
        self.autostart.set_text(match self.autostart_enabled.get() {
            None => tr("Автозапуск: проверяю…", "Autostart: checking…", "Pornire automată: se verifică…"),
            Some(true) => tr(
                "Выключить автозапуск (Task Scheduler)",
                "Turn off autostart (Task Scheduler)",
                "Dezactivează pornirea automată (Task Scheduler)",
            ),
            Some(false) => tr(
                "Включить автозапуск (Task Scheduler)",
                "Turn on autostart (Task Scheduler)",
                "Activează pornirea automată (Task Scheduler)",
            ),
        });
    }

    pub fn set_status(&self, status: Status, detail: &str) {
        if let Ok(icon) = draw(status) {
            let _ = self.icon.set_icon(Some(icon));
        }
        let state = match status {
            Status::Active => tr("активен", "active", "activ"),
            Status::Working => tr("обрабатываю текст…", "processing text…", "se prelucrează textul…"),
            Status::Paused => tr("на паузе", "paused", "în pauză"),
            Status::Error => tr("ошибка", "error", "eroare"),
        };
        let mut tip = format!("TextCopilot: {state}");
        if !detail.is_empty() {
            tip.push('\n');
            tip.push_str(detail);
        }
        // Windows показывает не больше 127 символов.
        let tip: String = tip.chars().take(127).collect();
        let _ = self.icon.set_tooltip(Some(tip));
        self.pause.set_text(if status == Status::Paused {
            tr("Возобновить", "Resume", "Reia")
        } else {
            tr("Пауза", "Pause", "Pauză")
        });
    }

    pub fn set_layout(&self, enabled: bool) {
        self.layout.set_checked(enabled);
    }

    pub fn set_autostart(&self, enabled: bool) {
        self.autostart.set_enabled(true);
        self.autostart_enabled.set(Some(enabled));
        self.translate();
    }
}

/// Плитка с буквой «T»: терракотовая, за работой зелёная, на паузе серая. При ошибке жёлтая с «!».
fn draw(status: Status) -> Result<Icon, String> {
    const SIZE: i32 = 32;
    let (tile, ink) = match status {
        Status::Active => ([0xD9, 0x77, 0x57], [0xFF; 3]),
        Status::Working => ([0x2E, 0x9E, 0x36], [0xFF; 3]),
        Status::Paused => ([0x7A, 0x7A, 0x7A], [0xFF; 3]),
        Status::Error => ([0xF2, 0xB8, 0x3B], [0x19; 3]),
    };
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            const RADIUS: f32 = 8.0;
            let outside = |v: i32| (RADIUS - 0.5 - v as f32).max(v as f32 + 0.5 - (SIZE as f32 - RADIUS)).max(0.0);
            let coverage = (RADIUS + 0.5 - outside(x).hypot(outside(y))).clamp(0.0, 1.0);
            let stem = (14..18).contains(&x);
            let sign = if status == Status::Error {
                stem && ((7..19).contains(&y) || (21..25).contains(&y))
            } else {
                stem && (8..25).contains(&y) || (8..12).contains(&y) && (8..24).contains(&x)
            };
            rgba.extend(if sign { ink } else { tile });
            rgba.push((coverage * 255.0) as u8);
        }
    }
    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32).map_err(|e| e.to_string())
}
