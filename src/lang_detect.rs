//! Локальный детектор языка и проверка языка в ответе модели.
//!
//! Детектор смотрит только на сам текст: раскладка клавиатуры и локаль Windows не участвуют.

use std::collections::HashSet;

use serde::Deserialize;
use whatlang::Lang as Wl;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Ru,
    Ro,
    Other,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Ro => "ro",
            Lang::Other => "other",
        }
    }
}

/// Если `confident == false`, решение остаётся за моделью.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Detection {
    pub lang: Lang,
    pub confident: bool,
}

// В списках только слова, которые не путаются с остальными языками:
// «are», «care», «in», «am», «sun», «la», «un», «de» намеренно пропущены.
const EN: &[&str] = &[
    "the", "is", "was", "were", "you", "your", "we", "they", "he", "she", "it", "its", "to", "of", "and", "that",
    "this", "these", "for", "with", "have", "has", "not", "don't", "can", "could", "will", "would", "should", "please",
    "what", "when", "where", "how", "why", "my", "me", "i", "i'm", "it's", "but", "if", "from", "about", "there",
    "their", "hello", "thanks", "thank", "let's", "just", "by", "at", "or", "been", "which", "who", "our", "need",
    "want", "tomorrow", "today", "did", "does", "good", "morning",
];
const RO: &[&str] = &[
    "și",
    "si",
    "sunt",
    "este",
    "nu",
    "cu",
    "din",
    "să",
    "că",
    "mai",
    "vreau",
    "pentru",
    "ce",
    "cum",
    "va",
    "te",
    "mă",
    "îmi",
    "imi",
    "îți",
    "iti",
    "bună",
    "buna",
    "mulțumesc",
    "multumesc",
    "salut",
    "azi",
    "mâine",
    "maine",
    "fost",
    "foarte",
    "dar",
    "sau",
    "când",
    "cand",
    "unde",
    "acum",
    "poate",
    "trebuie",
    "eu",
    "ei",
    "noi",
    "voi",
    "dacă",
    "daca",
    "după",
    "dupa",
    "pe",
    "am",
    "ai",
    "își",
    "lui",
    "acest",
    "această",
    "aceasta",
    "aici",
    "fără",
    "fara",
    "vă",
    "ne",
    "le",
    "rog",
    "ziua",
    "dimineața",
    "dimineata",
];
const FOREIGN: &[&str] = &[
    // de
    "der", "die", "das", "und", "ist", "nicht", "ich", "wir", "sie", "ein", "eine", "mit", "auf", "für", "von", "zu",
    "auch", "aber", "guten", "danke", "bitte", "heute", "morgen", "wie", "geht", "dir", // fr
    "les", "des", "est", "une", "et", "pas", "je", "vous", "nous", "dans", "pour", "qui", "avec", "c'est", "sur",
    "bonjour", "merci", "mais", "être", "du", "au", // es, pt
    "el", "los", "las", "y", "que", "una", "por", "para", "está", "hola", "gracias", "muy", "pero", "não", "você",
    "uma", "com", "obrigado", "como", "estás", "del", "es", // it
    "il", "che", "di", "non", "è", "sono", "per", "ciao", "grazie", "anche", "della", "questo",
    // pl, nl, tr
    "nie", "jest", "się", "dzień", "dobry", "het", "een", "niet", "van", "ik", "bir", "ve", "için",
];
const NOT_RU: &[&str] = &[
    // uk, be, bg, sr: слова без особых букв
    "що",
    "як",
    "це",
    "та",
    "але",
    "або",
    "від",
    "дякую",
    "добрий",
    "ранок",
    "чи",
    "який",
    "треба",
    "дуже",
    "справи",
    "буде",
    "зараз",
    "шта",
    "како",
    "није",
    "хвала",
    "добър",
    "ден",
    "съм",
    "това",
    "какво",
    "които",
    "благодаря",
];

fn is_cyrillic(c: char) -> bool {
    matches!(c, '\u{0400}'..='\u{052F}')
}

fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}') && c.is_alphabetic()
}

fn is_russian(c: char) -> bool {
    matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
}

/// Латинские буквы, которых нет ни в английском, ни в румынском алфавите.
fn is_foreign_latin(c: char) -> bool {
    is_latin(c)
        && !c.is_ascii()
        && !matches!(c, 'ă' | 'â' | 'î' | 'ș' | 'ț' | 'ş' | 'ţ' | 'Ă' | 'Â' | 'Î' | 'Ș' | 'Ț' | 'Ş' | 'Ţ')
}

/// Ссылки, пути, почта и идентификаторы не говорят о языке текста.
fn is_technical(chunk: &str) -> bool {
    chunk.contains("://")
        || chunk.contains(['@', '\\', '_', '`', '{', '}', '='])
        || chunk.chars().any(|c| c.is_ascii_digit())
}

/// Слова в нижнем регистре, без технических фрагментов.
pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter(|chunk| !is_technical(chunk))
        .flat_map(|chunk| chunk.split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '’')))
        .map(|w| w.trim_matches(['\'', '’']).replace('’', "'").to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Определяет язык текста.
pub fn detect(text: &str) -> Detection {
    detect_words(&words(text))
}

fn detect_words(words: &[String]) -> Detection {
    let result = |lang, confident| Detection { lang, confident };
    let letters = |f: fn(char) -> bool| words.iter().flat_map(|w| w.chars()).filter(|&c| f(c)).count();
    let (cyrillic, latin) = (letters(is_cyrillic), letters(is_latin));
    let all = letters(char::is_alphabetic);

    if all == 0 {
        return result(Lang::Other, false);
    }
    if cyrillic + latin < all - (cyrillic + latin) {
        return result(Lang::Other, true); // китайский, арабский, греческий и т. д.
    }

    // В русском тексте часто много английских терминов, поэтому порог ниже половины.
    if cyrillic * 10 >= (cyrillic + latin) * 3 {
        let foreign = words.iter().filter(|w| w.chars().any(|c| is_cyrillic(c) && !is_russian(c))).count();
        let hints = count(words, NOT_RU);
        if foreign >= 2 || foreign * 5 >= words.len() || hints >= 2 && hints * 4 >= words.len() {
            return result(Lang::Other, foreign >= 2 || hints >= 2);
        }
        let clear = foreign == 0 && hints == 0 && cyrillic * 10 >= (cyrillic + latin) * 6;
        // Короткие украинские и болгарские фразы бывают записаны одними русскими буквами.
        return result(Lang::Ru, clear && !statistics_say_other_cyrillic(words));
    }
    if cyrillic * 10 >= cyrillic + latin {
        return result(Lang::En, false); // смешанный текст
    }

    let with = |f: fn(char) -> bool| words.iter().filter(|w| w.chars().any(f)).count();
    let mut en = count(words, EN);
    let mut ro =
        count(words, RO) + 2 * with(|c| matches!(c, 'ă' | 'ș' | 'ț' | 'ţ')) + with(|c| matches!(c, 'â' | 'î' | 'ş'));
    let mut foreign = count(words, FOREIGN) + 2 * with(is_foreign_latin);

    // На длинном тексте статистика по триграммам надёжна, на коротком нет.
    let joined = words.join(" ");
    if joined.chars().count() >= 40
        && let Some(info) = whatlang::detect(&joined)
        && info.is_reliable()
    {
        match info.lang() {
            Wl::Eng => en += 3,
            Wl::Ron => ro += 3,
            _ => foreign += 3,
        }
    }

    let mut scores = [(en, Lang::En), (ro, Lang::Ro), (foreign, Lang::Other)];
    scores.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    let [(best, lang), (second, _), _] = scores;
    if best == 0 || best == second {
        // Нет признаков, например «Kubernetes cluster». Решит модель.
        return result(if en >= ro { Lang::En } else { Lang::Ro }, false);
    }
    // Чтобы отказаться от текста без запроса к модели, нужно больше оснований.
    let needed = if lang == Lang::Other { 3 } else { 2 };
    result(lang, best >= needed && best >= second * 2)
}

fn count(words: &[String], list: &[&str]) -> usize {
    words.iter().filter(|w| list.contains(&w.as_str())).count()
}

fn statistics_say_other_cyrillic(words: &[String]) -> bool {
    let joined = words.join(" ");
    joined.chars().count() >= 20 && whatlang::detect(&joined).is_some_and(|i| i.is_reliable() && i.lang() != Wl::Rus)
}

/// Проверяет, что `output` написан на `expected`, и не содержит вставок на третьем языке.
///
/// Слова, которые были в исходном тексте (имена, термины), не считаются.
pub fn output_is(expected: Lang, output: &str, source: &str, is_translation: bool) -> bool {
    let known: HashSet<String> = words(source).into_iter().collect();
    let new_words = |text: &str| -> Vec<String> { words(text).into_iter().filter(|w| !known.contains(w)).collect() };
    let fresh = new_words(output);

    // Буквы чужих алфавитов в новых словах.
    let foreign_letters = |w: &String| {
        w.chars().any(|c| match expected {
            Lang::Ru => c.is_alphabetic() && !is_russian(c) && !is_latin(c) || is_foreign_latin(c),
            _ => c.is_alphabetic() && !is_latin(c),
        })
    };
    if fresh.iter().any(foreign_letters) {
        return false;
    }
    if expected == Lang::Ro {
        let odd = fresh.iter().filter(|w| w.chars().any(is_foreign_latin)).count();
        if odd >= 2 || odd * 5 >= fresh.len().max(1) && odd > 0 {
            return false;
        }
    }

    // Построчно: вставка на третьем языке не должна спрятаться за длинным правильным переводом.
    for line in output.lines() {
        let line = new_words(line);
        let d = detect_words(&line);
        if line.len() >= 2 && d.confident && d.lang != expected {
            return false;
        }
    }

    if is_translation {
        if fresh.is_empty() {
            // «GitHub» → «GitHub» нормально, целая фраза без изменений — нет.
            return known.len() <= 2;
        }
        let letters: Vec<char> = fresh.iter().flat_map(|w| w.chars()).collect();
        let cyrillic = letters.iter().filter(|&&c| is_cyrillic(c)).count();
        match expected {
            Lang::Ru => cyrillic * 2 >= letters.len(),
            _ => cyrillic == 0,
        }
    } else {
        // Исправление не должно превратиться в перевод.
        let whole = detect(output);
        whole.lang == expected || !whole.confident
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sure(text: &str, lang: Lang) {
        assert_eq!(detect(text), Detection { lang, confident: true }, "{text}");
    }

    #[test]
    fn english() {
        sure("Hello, how are you? I will send the report tomorrow.", Lang::En);
        sure("please fix it when you can", Lang::En);
        assert_eq!(detect("Kubernetes cluster").lang, Lang::En);
        assert_eq!(detect("hello").lang, Lang::En);
    }

    #[test]
    fn russian() {
        sure("Превет, скинь пожалуста отчет до завтра", Lang::Ru);
        sure("ок, понял", Lang::Ru);
        assert_eq!(detect("задеплой build на staging server").lang, Lang::Ru);
        assert_eq!(detect("Смотри https://example.com/the/very/long/english/path").lang, Lang::Ru);
    }

    #[test]
    fn romanian_with_and_without_diacritics() {
        sure("Bună ziua, vă rog să îmi trimiteți factura.", Lang::Ro);
        sure("Buna, nu pot sa vin azi, dar maine sunt acolo", Lang::Ro);
        assert_eq!(detect("multumesc").lang, Lang::Ro);
    }

    #[test]
    fn third_languages_are_other() {
        for text in [
            "Guten Morgen, wie geht es dir? Ich komme heute nicht.",
            "Bonjour, je ne peux pas venir avec vous aujourd'hui, merci.",
            "Hola, gracias por la respuesta, pero no está listo.",
            "Привіт, як справи? Дякую за відповідь, все дуже добре.",
            "Dzień dobry, nie jest jeszcze gotowe, dziękuję.",
            "今日はいい天気ですね",
            "Καλημέρα, τι κάνεις",
        ] {
            sure(text, Lang::Other);
        }
    }

    #[test]
    fn ukrainian_without_special_letters_is_not_confident_russian() {
        let d = detect("Добрий ранок, як справи");
        assert!(d != Detection { lang: Lang::Ru, confident: true });
    }

    #[test]
    fn nothing_to_detect() {
        for text in ["", "   ", "12345 !!!", "https://example.com"] {
            assert_eq!(detect(text), Detection { lang: Lang::Other, confident: false });
        }
    }

    #[test]
    fn output_language_check() {
        let src = "Please send the report to Müller tomorrow.";
        let tr = |lang, out: &str| output_is(lang, out, src, true);
        assert!(tr(Lang::Ru, "Пожалуйста, отправь отчёт Müller завтра."));
        assert!(tr(Lang::Ro, "Te rog să îi trimiți raportul lui Müller mâine."));
        // не тот язык
        assert!(!tr(Lang::Ru, "Будь ласка, надішліть звіт завтра."));
        assert!(!tr(Lang::Ru, "Bitte schicken Sie den Bericht morgen."));
        assert!(!tr(Lang::Ro, "Bitte schicken Sie den Bericht morgen, danke, und nicht heute."));
        assert!(!tr(Lang::Ro, "Пожалуйста, отправь отчёт завтра."));
        assert!(!tr(Lang::Ru, src));
        // третий язык дописан к верному переводу
        assert!(!tr(Lang::Ru, "Пожалуйста, отправь отчёт завтра.\nBitte schicken Sie das und nicht heute, danke."));
    }

    #[test]
    fn fix_may_add_a_latin_term_but_not_translate() {
        assert!(output_is(Lang::Ru, "Залей на GitHub", "Залей на гитхаб", false));
        assert!(!output_is(Lang::Ru, "Te rog să trimiți raportul mâine", "Скинь отчет завтра", false));
    }
}
