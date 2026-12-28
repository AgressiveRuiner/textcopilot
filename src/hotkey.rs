//! Глобальные горячие клавиши. Объект живёт в потоке с циклом сообщений.

use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};

use crate::{config, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Process,
    Undo,
    Learn,
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    active: Vec<(HotKey, Action)>,
}

impl Hotkeys {
    /// `on_press` получает идентификатор клавиши, см. [`Hotkeys::action`].
    pub fn new(on_press: impl Fn(u32) + Send + Sync + 'static) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                on_press(event.id());
            }
        }));
        Ok(Self { manager, active: Vec::new() })
    }

    /// Регистрирует клавиши из конфигурации вместо прежних.
    /// При ошибке остальные клавиши всё равно работают.
    pub fn apply(&mut self, keys: &config::Hotkeys) -> Result<(), String> {
        self.release();
        let mut problems = Vec::new();
        for (text, action) in
            [(&keys.process, Action::Process), (&keys.undo, Action::Undo), (&keys.learn, Action::Learn)]
        {
            if text.trim().is_empty() {
                continue;
            }
            match parse(text) {
                Ok(key) => match self.manager.register(key) {
                    Ok(()) => self.active.push((key, action)),
                    Err(_) => problems.push(trf!(
                        "{text} уже занята другой программой",
                        "{text} is already used by another program",
                        "{text} este deja folosită de alt program"
                    )),
                },
                Err(e) => problems.push(e),
            }
        }
        if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
    }

    /// Отпускает клавиши, чтобы на паузе ими могли пользоваться другие программы.
    pub fn release(&mut self) {
        for (key, _) in self.active.drain(..) {
            let _ = self.manager.unregister(key);
        }
    }

    pub fn action(&self, id: u32) -> Option<Action> {
        self.active.iter().find(|(key, _)| key.id() == id).map(|(_, action)| *action)
    }
}

fn parse(text: &str) -> Result<HotKey, String> {
    let key: HotKey = text.trim().parse().map_err(|_| {
        trf!("не понимаю клавишу «{text}»", "cannot parse the hotkey “{text}”", "combinația „{text}” nu este validă")
    })?;
    if key.mods.is_empty() {
        return Err(trf!(
            "в клавише «{text}» нужен Ctrl, Alt, Shift или Win",
            "the hotkey “{text}” needs Ctrl, Alt, Shift or Win",
            "combinația „{text}” trebuie să conțină Ctrl, Alt, Shift sau Win"
        ));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_suggested_keys_parse() {
        let d = config::Hotkeys::default();
        for key in [&d.process, &d.undo, &d.learn, "Ctrl+Alt+Space"] {
            assert!(parse(key).is_ok(), "{key}");
        }
    }

    #[test]
    fn keys_without_modifiers_are_rejected() {
        assert!(parse("Y").is_err());
        assert!(parse("Ctrl+Щ").is_err());
    }
}
