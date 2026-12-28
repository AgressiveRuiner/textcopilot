//! Конфигурация `%APPDATA%\TextCopilot\config.toml`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

use crate::i18n::{self, tr};

pub const DEFAULT_TOML: &str = include_str!("../config.example.toml");

/// Файл, который создаётся при первом запуске. Языки отличаются только пояснениями.
pub fn default_toml() -> &'static str {
    tr(DEFAULT_TOML, include_str!("../config.example.en.toml"), include_str!("../config.example.ro.toml"))
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{text} {path}: {source}", text = tr("не удалось прочитать", "could not read", "nu s-a putut citi"))]
    Read { path: PathBuf, source: io::Error },
    #[error("{text}: {0}", text = tr("ошибка в config.toml", "error in config.toml", "eroare în config.toml"))]
    Parse(String),
    #[error("config.toml: {0}")]
    Invalid(&'static str),
    #[error(
        "{}",
        tr("не найдена папка %APPDATA%", "the %APPDATA% folder was not found", "folderul %APPDATA% nu a fost găsit")
    )]
    NoAppData,
}

/// Единственные языки перевода. Третий язык нельзя выразить этим типом.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Ru,
    Ro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FixMode {
    Replace,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Язык окон и меню, на перевод не влияет.
    #[serde(default)]
    pub language: i18n::Setting,
    pub targets: Vec<Target>,
    pub strict_two_languages: bool,
    pub excluded_processes: Vec<String>,
    #[serde(default = "yes")]
    pub block_fullscreen: bool,
    #[serde(default)]
    pub hotkeys: Hotkeys,
    #[serde(default)]
    pub behavior: Behavior,
    #[serde(default)]
    pub engine: Engine,
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub typing: Typing,
    #[serde(default)]
    pub logging: Logging,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hotkeys {
    pub process: String,
    pub undo: String,
    pub learn: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Behavior {
    pub fix_mode: FixMode,
    pub max_chars: usize,
    pub copy_timeout_ms: u64,
    pub paste_settle_ms: u64,
    pub popup_timeout_secs: u32,
    pub undo_window_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Engine {
    pub model: String,
    pub effort: Effort,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    pub auto_learn: bool,
    pub watch_secs: u64,
    pub learn_frequent_words: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Typing {
    pub layout: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Logging {
    pub enabled: bool,
    pub log_selected_text: bool,
}

fn yes() -> bool {
    true
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self { process: "Ctrl+Shift+Y".into(), undo: "Ctrl+Alt+Backspace".into(), learn: "Ctrl+Alt+Enter".into() }
    }
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            fix_mode: FixMode::Replace,
            max_chars: 8000,
            copy_timeout_ms: 800,
            paste_settle_ms: 400,
            popup_timeout_secs: 60,
            undo_window_secs: 120,
        }
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self { model: "claude-opus-5-6".into(), effort: Effort::Low, timeout_secs: 45 }
    }
}

impl Default for Style {
    fn default() -> Self {
        Self { auto_learn: true, watch_secs: 45, learn_frequent_words: true }
    }
}

impl Default for Typing {
    fn default() -> Self {
        Self { layout: true }
    }
}

impl Default for Logging {
    fn default() -> Self {
        Self { enabled: true, log_selected_text: false }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        // Блокнот может сохранить файл с BOM.
        let text = text.trim_start_matches('\u{feff}');
        let config: Self = toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Read { path: path.to_owned(), source })?;
        Self::parse(&text)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let has = |t| self.targets.contains(&t);
        if self.targets.len() != 2 || !has(Target::Ru) || !has(Target::Ro) {
            return Err(ConfigError::Invalid(tr(
                "targets должен быть ровно [\"ru\", \"ro\"]",
                "targets must be exactly [\"ru\", \"ro\"]",
                "targets trebuie să fie exact [\"ru\", \"ro\"]",
            )));
        }
        if !self.strict_two_languages {
            return Err(ConfigError::Invalid(tr(
                "strict_two_languages нельзя отключить: третий язык запрещён",
                "strict_two_languages cannot be turned off: a third language is forbidden",
                "strict_two_languages nu poate fi dezactivat: a treia limbă este interzisă",
            )));
        }
        if self.hotkeys.process.trim().is_empty() {
            return Err(ConfigError::Invalid(tr(
                "hotkeys.process не может быть пустой",
                "hotkeys.process cannot be empty",
                "hotkeys.process nu poate fi gol",
            )));
        }
        if self.engine.model.trim().is_empty() {
            return Err(ConfigError::Invalid(tr(
                "engine.model не может быть пустой",
                "engine.model cannot be empty",
                "engine.model nu poate fi gol",
            )));
        }
        if !(1..=50_000).contains(&self.behavior.max_chars) {
            return Err(ConfigError::Invalid(tr(
                "behavior.max_chars: от 1 до 50000",
                "behavior.max_chars: from 1 to 50000",
                "behavior.max_chars: de la 1 la 50000",
            )));
        }
        if !(5..=600).contains(&self.engine.timeout_secs) {
            return Err(ConfigError::Invalid(tr(
                "engine.timeout_secs: от 5 до 600",
                "engine.timeout_secs: from 5 to 600",
                "engine.timeout_secs: de la 5 la 600",
            )));
        }
        if !(50..=10_000).contains(&self.behavior.copy_timeout_ms)
            || !(50..=10_000).contains(&self.behavior.paste_settle_ms)
        {
            return Err(ConfigError::Invalid(tr(
                "behavior.copy_timeout_ms и paste_settle_ms: от 50 до 10000",
                "behavior.copy_timeout_ms and paste_settle_ms: from 50 to 10000",
                "behavior.copy_timeout_ms și paste_settle_ms: de la 50 la 10000",
            )));
        }
        Ok(())
    }

    pub fn is_excluded(&self, exe: &str) -> bool {
        let exe = exe.to_lowercase();
        self.excluded_processes.iter().any(|p| p.trim().to_lowercase() == exe)
    }
}

/// Меняет один параметр, сохраняя остальной текст файла и комментарии.
pub fn set_value(text: &str, section: &str, key: &str, value: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let is_header = |line: &str| line.split('#').next().unwrap_or_default().trim() == header;
    let Some(start) = lines.iter().position(|l| is_header(l)) else {
        lines.extend([String::new(), header, format!("{key} = {value}")]);
        return lines.join(eol) + eol;
    };
    let end =
        lines[start + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |n| start + 1 + n);
    let found = lines[start + 1..end].iter().position(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == key));
    match found {
        Some(n) => {
            let line = &mut lines[start + 1 + n];
            let comment = line.find('#').map(|i| format!("  {}", &line[i..])).unwrap_or_default();
            *line = format!("{key} = {value}{comment}");
        }
        None => lines.insert(start + 1, format!("{key} = {value}")),
    }
    lines.join(eol) + eol
}

/// Пути к файлам программы.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub profile: PathBuf,
    pub log: PathBuf,
}

impl Paths {
    /// `%APPDATA%\TextCopilot`, либо `TEXTCOPILOT_HOME`, если переменная задана.
    pub fn resolve() -> Result<Self, ConfigError> {
        let dir = match std::env::var_os("TEXTCOPILOT_HOME") {
            Some(dir) => PathBuf::from(dir),
            None => PathBuf::from(std::env::var_os("APPDATA").ok_or(ConfigError::NoAppData)?).join("TextCopilot"),
        };
        Ok(Self {
            config: dir.join("config.toml"),
            profile: dir.join("style_profile.json"),
            log: dir.join("textcopilot.log"),
        })
    }

    /// Создаёт папку и файлы по умолчанию. Существующие файлы не трогает.
    pub fn ensure(&self) -> io::Result<()> {
        if let Some(dir) = self.config.parent() {
            fs::create_dir_all(dir)?;
        }
        if !self.config.exists() {
            fs::write(&self.config, default_toml())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_matches_built_in_defaults() {
        let c = Config::parse(DEFAULT_TOML).unwrap();
        assert_eq!(c.targets, [Target::Ru, Target::Ro]);
        assert!(c.strict_two_languages);
        assert_eq!(c.hotkeys, Hotkeys::default());
        assert_eq!(c.behavior, Behavior::default());
        assert_eq!(c.engine, Engine::default());
        assert_eq!(c.style, Style::default());
        assert_eq!(c.logging, Logging::default());
        assert_eq!(c.typing, Typing::default());
        assert!(!c.logging.log_selected_text);
    }

    #[test]
    fn translated_examples_have_the_same_values() {
        let russian = Config::parse(DEFAULT_TOML).unwrap();
        for text in [include_str!("../config.example.en.toml"), include_str!("../config.example.ro.toml")] {
            assert_eq!(Config::parse(text).unwrap(), russian);
        }
    }

    #[test]
    fn interface_language_is_separate_from_targets() {
        assert_eq!(Config::parse(DEFAULT_TOML).unwrap().language, i18n::Setting::Auto);
        let old = DEFAULT_TOML.replace("language = \"auto\"", "");
        assert_eq!(Config::parse(&old).unwrap().language, i18n::Setting::Auto);
        let german = DEFAULT_TOML.replace("language = \"auto\"", "language = \"de\"");
        assert!(Config::parse(&german).is_err());
    }

    #[test]
    fn third_language_is_a_config_error() {
        for bad in [r#"["ru", "ro", "de"]"#, r#"["ru", "uk"]"#, r#"["ru"]"#, r#"["ru", "ru"]"#, "[]"] {
            let text = DEFAULT_TOML.replace(r#"["ru", "ro"]"#, bad);
            assert!(Config::parse(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn strict_mode_cannot_be_disabled() {
        let text = DEFAULT_TOML.replace("strict_two_languages = true", "strict_two_languages = false");
        assert!(matches!(Config::parse(&text), Err(ConfigError::Invalid(_))));
    }

    #[test]
    fn exclusions_ignore_case_and_typos_are_reported() {
        let c = Config::parse(DEFAULT_TOML).unwrap();
        assert!(c.is_excluded("windowsterminal.EXE"));
        assert!(c.is_excluded("code.exe"));
        assert!(!c.is_excluded("notepad.exe"));
        assert!(Config::parse(&DEFAULT_TOML.replace("fix_mode", "fixmode")).is_err());
    }

    #[test]
    fn one_value_is_changed_and_the_rest_is_kept() {
        let off = set_value(DEFAULT_TOML, "typing", "layout", "false");
        assert!(!Config::parse(&off).unwrap().typing.layout);
        assert_eq!(
            set_value(&off, "typing", "layout", "true").replace("\r\n", "\n"),
            DEFAULT_TOML.replace("\r\n", "\n")
        );
        // Файл от прежней версии, где раздела ещё нет.
        let old = DEFAULT_TOML.split("[typing]").next().unwrap();
        assert!(!Config::parse(&set_value(old, "typing", "layout", "false")).unwrap().typing.layout);
        assert_eq!(
            set_value("[a]\r\nx = 1  # да\r\n[b]\r\nx = 2\r\n", "a", "x", "3"),
            "[a]\r\nx = 3  # да\r\n[b]\r\nx = 2\r\n"
        );
    }

    #[test]
    fn bom_is_accepted() {
        assert!(Config::parse(&format!("\u{feff}{DEFAULT_TOML}")).is_ok());
    }
}
