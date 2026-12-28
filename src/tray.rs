//! Значок в системном трее и его меню.

use std::sync::Arc;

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
        let pause = MenuItem::with_id("pause", "Пауза", true, None);
        let autostart = MenuItem::with_id("autostart", "Автозапуск: проверяю…", false, None);
        let layout = CheckMenuItem::with_id("layout", "Исправлять раскладку при наборе", true, false, None);
        let menu = Menu::with_items(&[
            &pause,
            &layout,
            &autostart,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("config", "Открыть config.toml", true, None),
            &MenuItem::with_id("profile", "Открыть профиль стиля", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("exit", "Выход", true, None),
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
        Ok(Self { icon, pause, layout, autostart })
    }

    pub fn set_status(&self, status: Status, detail: &str) {
        if let Ok(icon) = draw(status) {
            let _ = self.icon.set_icon(Some(icon));
        }
        let state = match status {
            Status::Active => "активен",
            Status::Working => "обрабатываю текст…",
            Status::Paused => "на паузе",
            Status::Error => "ошибка",
        };
        let mut tip = format!("TextCopilot: {state}");
        if !detail.is_empty() {
            tip.push('\n');
            tip.push_str(detail);
        }
        // Windows показывает не больше 127 символов.
        let tip: String = tip.chars().take(127).collect();
        let _ = self.icon.set_tooltip(Some(tip));
        self.pause.set_text(if status == Status::Paused { "Возобновить" } else { "Пауза" });
    }

    pub fn set_layout(&self, enabled: bool) {
        self.layout.set_checked(enabled);
    }

    pub fn set_autostart(&self, enabled: bool) {
        self.autostart.set_enabled(true);
        self.autostart.set_text(if enabled {
            "Выключить автозапуск (Task Scheduler)"
        } else {
            "Включить автозапуск (Task Scheduler)"
        });
    }
}

/// Цветной круг с буквой «T»: зелёный, синий, серый или красный.
fn draw(status: Status) -> Result<Icon, String> {
    const SIZE: i32 = 32;
    let color = match status {
        Status::Active => [0x2E, 0xA0, 0x43],
        Status::Working => [0x1F, 0x6F, 0xEB],
        Status::Paused => [0x8B, 0x94, 0x9E],
        Status::Error => [0xDA, 0x36, 0x33],
    };
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let coverage = (15.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            let letter = (8..12).contains(&y) && (8..24).contains(&x) || (8..25).contains(&y) && (14..18).contains(&x);
            rgba.extend(if letter { [0xFF; 3] } else { color });
            rgba.push((coverage * 255.0) as u8);
        }
    }
    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32).map_err(|e| e.to_string())
}
