//! Локальный профиль стиля и обучение на правках пользователя.
//!
//! Файл перечитывается перед каждым использованием, поэтому его можно править руками,
//! не перезапуская программу. Повреждённый файл никогда не перезаписывается.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use similar::{ChangeTag, DiffOp, TextDiff};
use thiserror::Error;

use crate::{
    i18n::tr,
    lang_detect::{self, Lang},
    trf,
};

/// Правило попадает в запросы, когда набирает этот вес.
const ACTIVE_WEIGHT: i32 = 2;
/// Ручная правка — ясный сигнал и действует сразу. Откат относится ко всему тексту,
/// поэтому правило из него включается со второго раза.
const EDIT_WEIGHT: i32 = 2;
const UNDO_WEIGHT: i32 = 1;

const MAX_CORRECTIONS: usize = 300;
const MAX_WORDS: usize = 1000;
const PROMPT_ITEMS: usize = 40;

#[derive(Debug, Error)]
pub enum StyleError {
    #[error("{text}: {0}", text = tr("не удалось прочитать или записать профиль стиля", "could not read or write the style profile", "profilul de stil nu a putut fi citit sau scris"))]
    Io(#[from] io::Error),
    #[error("{}", corrupt(*.line))]
    Corrupt { line: usize },
}

fn corrupt(line: usize) -> String {
    trf!(
        "style_profile.json повреждён (строка {line}). Исправьте или удалите файл",
        "style_profile.json is damaged (line {line}). Fix or delete the file",
        "style_profile.json este deteriorat (linia {line}). Corectați sau ștergeți fișierul"
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleProfile {
    pub version: u32,
    /// Whitelist: термины, которые нельзя менять (коды, названия, команды).
    pub protected_terms: Vec<String>,
    /// Blacklist: слова, которые нельзя использовать в результате.
    pub forbidden_terms: Vec<String>,
    /// Сокращение → что оно значит. Сокращения в тексте не раскрываются.
    pub abbreviations: BTreeMap<String, String>,
    /// Сленг, который надо сохранять, а не заменять литературным вариантом.
    pub slang: Vec<String>,
    /// Правила пунктуации и стиля обычными словами.
    pub punctuation_rules: Vec<String>,
    /// Выученная пунктуация. Положительное число — «да», отрицательное — «нет».
    pub learned_punctuation: LearnedPunctuation,
    /// Выученные замены слов.
    pub corrections: Vec<Correction>,
    /// Частые слова из ru/ro-текстов.
    pub frequent_words: BTreeMap<String, u32>,
    /// Слова, в которых не надо исправлять раскладку, в том виде, как они набраны.
    pub layout_exceptions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LearnedPunctuation {
    pub omit_final_period: i32,
    pub hyphen_instead_of_dash: i32,
    pub straight_quotes: i32,
    pub e_instead_of_yo: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub lang: String,
    /// Что написала модель.
    pub from: String,
    /// На что исправил пользователь.
    pub to: String,
    pub weight: i32,
}

impl Default for StyleProfile {
    fn default() -> Self {
        Self {
            version: 1,
            protected_terms: Vec::new(),
            forbidden_terms: Vec::new(),
            abbreviations: BTreeMap::new(),
            slang: Vec::new(),
            punctuation_rules: Vec::new(),
            learned_punctuation: LearnedPunctuation::default(),
            corrections: Vec::new(),
            frequent_words: BTreeMap::new(),
            layout_exceptions: Vec::new(),
        }
    }
}

/// Откуда взялась правка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feedback {
    /// Пользователь исправил вставленный текст.
    Edited,
    /// Пользователь вернул исходный текст.
    Undone,
}

impl StyleProfile {
    /// Запоминает разницу между текстом программы и вариантом пользователя.
    /// Возвращает число усвоенных предпочтений.
    pub fn learn(&mut self, produced: &str, preferred: &str, lang: Lang, feedback: Feedback) -> usize {
        let (produced, preferred) = (produced.trim(), preferred.trim());
        if produced == preferred || produced.is_empty() || preferred.is_empty() {
            return 0;
        }
        let weight = match feedback {
            Feedback::Edited => EDIT_WEIGHT,
            Feedback::Undone => UNDO_WEIGHT,
        };
        let mut learned = self.learn_punctuation(produced, preferred, weight);

        let (a, b) = (tokens(produced), tokens(preferred));
        let diff = TextDiff::from_slices(&a, &b);
        if diff.ratio() < 0.5 {
            return learned; // текст переписан целиком, пословные выводы были бы случайными
        }
        let mut yo_sign = 0;
        for op in diff.ops() {
            let DiffOp::Replace { .. } = op else { continue };
            let from = a[op.old_range()].concat();
            let to = b[op.new_range()].concat();
            if fold_yo(&from) == fold_yo(&to) {
                let yo = |s: &str| s.chars().filter(|c| matches!(c, 'ё' | 'Ё')).count();
                yo_sign += if yo(&from) > yo(&to) { 1 } else { -1 };
            } else if is_phrase(&from) && is_phrase(&to) {
                // Откат возвращает и опечатки: «привет» → «превет» — не предпочтение.
                if feedback == Feedback::Undone && looks_like_typo(&from, &to) {
                    continue;
                }
                self.add_correction(lang, from.trim(), to.trim(), weight);
                learned += 1;
            }
        }
        if yo_sign != 0 {
            let score = &mut self.learned_punctuation.e_instead_of_yo;
            *score = (*score + i32::signum(yo_sign) * weight).clamp(-10, 10);
            learned += 1;
        }
        learned
    }

    fn learn_punctuation(&mut self, produced: &str, preferred: &str, weight: i32) -> usize {
        let count = |s: &str, set: &[char]| s.chars().filter(|c| set.contains(c)).count() as i32;
        // +1: первых знаков стало меньше, а вторых больше. −1: наоборот.
        let swapped = |from: &[char], to: &[char]| {
            let gone = count(produced, from) - count(preferred, from);
            let came = count(preferred, to) - count(produced, to);
            if gone > 0 && came > 0 {
                1
            } else if gone < 0 && came < 0 {
                -1
            } else {
                0
            }
        };
        let period = if produced.strip_suffix('.') == Some(preferred) {
            1
        } else if preferred.strip_suffix('.') == Some(produced) {
            -1
        } else {
            0
        };
        let p = &mut self.learned_punctuation;
        let mut learned = 0;
        for (score, sign) in [
            (&mut p.omit_final_period, period),
            (&mut p.hyphen_instead_of_dash, swapped(&['—', '–'], &['-'])),
            (&mut p.straight_quotes, swapped(&['«', '»', '“', '”', '„'], &['"'])),
        ] {
            if sign != 0 {
                *score = (*score + sign * weight).clamp(-10, 10);
                learned += 1;
            }
        }
        learned
    }

    fn add_correction(&mut self, lang: Lang, from: &str, to: &str, weight: i32) {
        let lang = lang.code();
        // Обратная замена отменяет прежнее правило.
        for c in &mut self.corrections {
            if c.lang == lang && c.from == to && c.to == from {
                c.weight -= weight;
            }
        }
        self.corrections.retain(|c| c.weight > 0);

        match self.corrections.iter_mut().find(|c| c.lang == lang && c.from == from && c.to == to) {
            Some(c) => c.weight = (c.weight + weight).min(100),
            None => self.corrections.push(Correction { lang: lang.into(), from: from.into(), to: to.into(), weight }),
        }
        if self.corrections.len() > MAX_CORRECTIONS {
            // Последнюю запись не трогаем: она только что выучена.
            let last = self.corrections.len() - 1;
            if let Some((i, _)) = self.corrections[..last].iter().enumerate().min_by_key(|(_, c)| c.weight) {
                self.corrections.remove(i);
            }
        }
    }

    /// Считает слова пользователя, которые остались в исправленном тексте, то есть написаны
    /// без опечаток. Числа, ссылки, почта и коды не учитываются.
    pub fn count_words(&mut self, text: &str, fixed: &str) {
        let correct = lang_detect::words(fixed);
        for word in lang_detect::words(text) {
            if correct.contains(&word) && (4..=24).contains(&word.chars().count()) {
                *self.frequent_words.entry(word).or_default() += 1;
            }
        }
        if self.frequent_words.len() > MAX_WORDS {
            let mut counts: Vec<u32> = self.frequent_words.values().copied().collect();
            counts.sort_unstable_by(|a, b| b.cmp(a));
            let floor = counts[MAX_WORDS / 2];
            self.frequent_words.retain(|_, n| *n > floor);
        }
    }

    /// Предпочтения для запроса к модели, компактным JSON.
    pub fn prompt_fragment(&self) -> String {
        let p = &self.learned_punctuation;
        let mut rules = self.punctuation_rules.clone();
        for (score, yes, no) in [
            (p.omit_final_period, "Не ставить точку в конце всего текста.", "Ставить точку в конце текста."),
            (p.hyphen_instead_of_dash, "Писать дефис «-» вместо длинного тире.", "Использовать длинное тире «—»."),
            (p.straight_quotes, "Использовать прямые кавычки \".", "Использовать типографские кавычки."),
            (p.e_instead_of_yo, "Писать «е» вместо «ё».", "Писать «ё» там, где она нужна."),
        ] {
            if score >= ACTIVE_WEIGHT {
                rules.push(yes.into());
            } else if score <= -ACTIVE_WEIGHT {
                rules.push(no.into());
            }
        }

        let mut corrections: Vec<&Correction> = self.corrections.iter().filter(|c| c.weight >= ACTIVE_WEIGHT).collect();
        corrections.sort_by_key(|c| std::cmp::Reverse(c.weight));
        let corrections: Vec<_> = corrections
            .into_iter()
            .take(PROMPT_ITEMS)
            .map(|c| serde_json::json!({"lang": c.lang, "instead_of": c.from, "write": c.to}))
            .collect();

        let mut frequent: Vec<_> = self.frequent_words.iter().filter(|(_, n)| **n >= 3).collect();
        frequent.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let frequent: Vec<_> = frequent.into_iter().take(PROMPT_ITEMS).map(|(w, _)| w).collect();

        serde_json::json!({
            "protected_terms": self.protected_terms,
            "forbidden_terms": self.forbidden_terms,
            "abbreviations": self.abbreviations,
            "slang": self.slang,
            "punctuation_rules": rules,
            "corrections": corrections,
            "frequent_words": frequent,
        })
        .to_string()
    }

    /// Фрагменты текста, которые обязаны дословно остаться в результате.
    pub fn required_literals(&self, text: &str) -> Vec<String> {
        let mut out: Vec<String> = text
            .split_whitespace()
            .map(|chunk| {
                chunk.trim_matches(|c: char| {
                    matches!(c, '(' | ')' | '«' | '»' | '"' | '“' | '”' | ',' | '.' | ';' | ':' | '!' | '?' | '…')
                })
            })
            .filter(|chunk| is_code_like(chunk))
            .map(str::to_owned)
            .collect();
        out.extend(
            self.protected_terms
                .iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty() && contains_term(text, t))
                .map(str::to_owned),
        );
        out.sort();
        out.dedup();
        out
    }

    /// Запрещённый термин, который появился в результате, но которого не было в исходном тексте.
    pub fn uses_forbidden(&self, source: &str, output: &str) -> bool {
        let (source, output) = (source.to_lowercase(), output.to_lowercase());
        self.forbidden_terms
            .iter()
            .map(|t| t.trim().to_lowercase())
            .any(|t| !t.is_empty() && contains_term(&output, &t) && !contains_term(&source, &t))
    }
}

/// Слова, пробелы и отдельные знаки.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut previous = None;
    for (i, c) in text.char_indices() {
        let class = if c.is_alphanumeric() || c == '\'' || c == '’' {
            1
        } else if c.is_whitespace() {
            2
        } else {
            3
        };
        if previous.is_some_and(|p| p != class || class == 3) {
            out.push(&text[start..i]);
            start = i;
        }
        previous = Some(class);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// От одного до трёх слов без знаков препинания.
fn is_phrase(s: &str) -> bool {
    let words = s.split_whitespace().count();
    (1..=3).contains(&words)
        && s.chars().count() <= 60
        && s.chars().any(char::is_alphabetic)
        && s.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '\'' || c == '’')
}

fn fold_yo(s: &str) -> String {
    s.trim().replace('ё', "е").replace('Ё', "Е")
}

/// Слова отличаются одной-двумя буквами.
fn looks_like_typo(a: &str, b: &str) -> bool {
    let (a, b) = (fold_yo(a).to_lowercase(), fold_yo(b).to_lowercase());
    TextDiff::from_chars(&a, &b).ratio() >= 0.7
}

fn is_code_like(s: &str) -> bool {
    let ascii = s.is_ascii() && s.len() > 1;
    let email = s.contains('@') && s.contains('.');
    let path = s.contains('\\') || s.starts_with(['/', '~']) || s.starts_with("./");
    let snake = s.trim_matches('_').contains('_');
    let flag = s.starts_with("--") && s.len() > 2;
    let quoted = s.len() > 2 && s.starts_with('`') && s.ends_with('`');
    s.contains("://") || quoted || ascii && (email || path || snake || flag || s.contains("::") || is_ticket(s))
}

/// `ABC-123`
fn is_ticket(s: &str) -> bool {
    s.split_once('-').is_some_and(|(a, b)| {
        a.len() >= 2
            && a.chars().all(|c| c.is_ascii_uppercase())
            && !b.is_empty()
            && b.chars().all(|c| c.is_ascii_digit())
    })
}

/// Ищет термин по границам слов, с учётом регистра.
pub fn contains_term(text: &str, term: &str) -> bool {
    text.match_indices(term).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + term.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Кусок diff для превью.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Same(String),
    Removed(String),
    Added(String),
}

pub fn diff(original: &str, fixed: &str) -> Vec<Piece> {
    let (a, b) = (tokens(original), tokens(fixed));
    let mut out: Vec<Piece> = Vec::new();
    for change in TextDiff::from_slices(&a, &b).iter_all_changes() {
        let text = change.value();
        match (change.tag(), out.last_mut()) {
            (ChangeTag::Equal, Some(Piece::Same(s)))
            | (ChangeTag::Delete, Some(Piece::Removed(s)))
            | (ChangeTag::Insert, Some(Piece::Added(s))) => s.push_str(text),
            (ChangeTag::Equal, _) => out.push(Piece::Same(text.into())),
            (ChangeTag::Delete, _) => out.push(Piece::Removed(text.into())),
            (ChangeTag::Insert, _) => out.push(Piece::Added(text.into())),
        }
    }
    out
}

/// Находит, во что превратился вставленный фрагмент, по неизменному тексту вокруг него.
pub fn locate_edit<'a>(before: &str, after: &str, now: &'a str) -> Option<&'a str> {
    now.strip_prefix(before)?.strip_suffix(after)
}

/// Файл профиля.
#[derive(Debug, Clone)]
pub struct StyleStore {
    path: PathBuf,
}

/// Наблюдатель и обработчик живут в разных потоках и оба меняют файл.
static FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl StyleStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<StyleProfile, StyleError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(StyleProfile::default()),
            Err(e) => return Err(e.into()),
        };
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| StyleError::Corrupt { line: e.line() })
    }

    /// Читает, меняет и атомарно записывает профиль.
    pub fn update<T>(&self, change: impl FnOnce(&mut StyleProfile) -> T) -> Result<T, StyleError> {
        let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut profile = self.load()?;
        let result = change(&mut profile);
        self.write(&profile)?;
        Ok(result)
    }

    pub fn ensure_exists(&self) -> Result<(), StyleError> {
        if !self.path.exists() {
            self.write(&StyleProfile::default())?;
        }
        Ok(())
    }

    fn write(&self, profile: &StyleProfile) -> Result<(), StyleError> {
        let json = serde_json::to_string_pretty(profile).map_err(io::Error::other)?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_edit_becomes_a_rule_at_once() {
        let mut p = StyleProfile::default();
        let n = p.learn(
            "Привет, отправь релиз сегодня вечером",
            "Привет, отправь релизик сегодня вечером",
            Lang::Ru,
            Feedback::Edited,
        );
        assert_eq!(n, 1);
        assert_eq!(p.corrections[0].from, "релиз");
        assert_eq!(p.corrections[0].to, "релизик");
        assert!(p.prompt_fragment().contains("релизик"));
    }

    #[test]
    fn undo_becomes_a_rule_on_the_second_time() {
        let mut p = StyleProfile::default();
        let undo = |p: &mut StyleProfile| {
            p.learn("Задеплой сборку на прод", "Задеплой билд на прод", Lang::Ru, Feedback::Undone)
        };
        undo(&mut p);
        assert!(!p.prompt_fragment().contains("билд"));
        undo(&mut p);
        assert!(p.prompt_fragment().contains("билд"));
    }

    #[test]
    fn undo_does_not_teach_typos() {
        let mut p = StyleProfile::default();
        let n = p.learn("Привет, скинь отчёт", "Превет, скинь отчот", Lang::Ru, Feedback::Undone);
        assert_eq!(n, 0);
        assert_eq!(p, StyleProfile::default());
    }

    #[test]
    fn opposite_edit_cancels_a_rule() {
        let mut p = StyleProfile::default();
        p.learn("ну это тест сегодня", "ну это проверка сегодня", Lang::Ru, Feedback::Edited);
        p.learn("ну это проверка сегодня", "ну это тест сегодня", Lang::Ru, Feedback::Edited);
        assert_eq!(p.corrections.len(), 1);
        assert_eq!(p.corrections[0].to, "тест");
    }

    #[test]
    fn punctuation_preferences() {
        let mut p = StyleProfile::default();
        assert_eq!(p.learn("Буду завтра.", "Буду завтра", Lang::Ru, Feedback::Edited), 1);
        assert_eq!(p.learned_punctuation.omit_final_period, 2);
        p.learn("Она — наш лид", "Она - наш лид", Lang::Ru, Feedback::Edited);
        assert_eq!(p.learned_punctuation.hyphen_instead_of_dash, 2);
        p.learn("Ещё раз всё проверь", "Еще раз все проверь", Lang::Ru, Feedback::Edited);
        assert_eq!(p.learned_punctuation.e_instead_of_yo, 2);
        assert!(p.corrections.is_empty(), "ё/е — это пунктуация, а не замена слов");
        assert!(p.prompt_fragment().contains("Не ставить точку"));
    }

    #[test]
    fn full_rewrite_and_appended_text_teach_nothing() {
        let mut p = StyleProfile::default();
        p.learn("Буду завтра в офисе", "Ладно забей потом решим всё", Lang::Ru, Feedback::Edited);
        p.learn("Буду завтра в офисе", "Буду завтра в офисе после обеда", Lang::Ru, Feedback::Edited);
        assert!(p.corrections.is_empty());
    }

    #[test]
    fn literals_that_must_survive() {
        let p = StyleProfile { protected_terms: vec!["Hyper-V".into(), "дейлик".into()], ..Default::default() };
        let text = "Смотри https://a.io/x?b=1, баг ABC-123 в my_func на Hyper-V, флаг --release и C:\\tmp и/или 10th";
        assert_eq!(
            p.required_literals(text),
            ["--release", "ABC-123", "C:\\tmp", "Hyper-V", "https://a.io/x?b=1", "my_func"]
        );
    }

    #[test]
    fn forbidden_terms() {
        let p = StyleProfile { forbidden_terms: vec!["осуществить".into()], ..Default::default() };
        assert!(p.uses_forbidden("надо сделать", "Надо Осуществить это"));
        assert!(!p.uses_forbidden("надо осуществить", "Надо осуществить"));
    }

    #[test]
    fn frequent_words_skip_secrets() {
        let mut p = StyleProfile::default();
        let text = "пароль hunter2 токен my_token_value user@example.com привет превет";
        p.count_words(text, &text.replace("превет", "приветик"));
        let words: Vec<_> = p.frequent_words.keys().map(String::as_str).collect();
        assert_eq!(words, ["пароль", "привет", "токен"]);
    }

    #[test]
    fn locate_edit_needs_unchanged_surroundings() {
        assert_eq!(locate_edit("до ", " после", "до новое после"), Some("новое"));
        assert_eq!(locate_edit("до ", " после", "другое"), None);
        assert_eq!(locate_edit("аа", "аа", "ааа"), None);
    }

    #[test]
    fn diff_pieces() {
        assert_eq!(
            diff("превет мир", "привет мир"),
            [Piece::Removed("превет".into()), Piece::Added("привет".into()), Piece::Same(" мир".into())]
        );
    }

    #[test]
    fn corrupt_profile_is_not_overwritten() {
        let path = std::env::temp_dir().join(format!("textcopilot-test-{}.json", std::process::id()));
        fs::write(&path, "{ broken").unwrap();
        let store = StyleStore::new(path.clone());
        assert!(matches!(store.update(|_| ()), Err(StyleError::Corrupt { .. })));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
        fs::remove_file(&path).unwrap();
        store.update(|p| p.slang.push("прод".into())).unwrap();
        assert_eq!(store.load().unwrap().slang, ["прод"]);
        fs::remove_file(&path).unwrap();
    }
}
