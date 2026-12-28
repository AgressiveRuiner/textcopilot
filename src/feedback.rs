//! Обучение на правках: после вставки следим за полем через UI Automation и смотрим,
//! что пользователь поменял. На диск попадают только выученные замены слов, но не текст поля.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
        UI::Accessibility::{
            CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationValuePattern,
            UIA_TextPatternId, UIA_ValuePatternId,
        },
    },
    core::Interface,
};

use crate::{
    lang_detect::Lang,
    log,
    style::{Feedback, StyleStore, locate_edit},
};

const POLL: Duration = Duration::from_millis(700);
const MAX_FIELD_CHARS: i32 = 50_000;

/// Что и куда было вставлено.
#[derive(Debug, Clone)]
pub struct Insertion {
    pub pid: u32,
    /// Исходный текст, если его исправляли. `None` для перевода.
    pub original: Option<String>,
    pub inserted: String,
    pub lang: Lang,
}

/// Следит не больше чем за одной вставкой.
#[derive(Default)]
pub struct Watcher {
    /// Номер текущей вставки. Когда он меняется, прежнее наблюдение заканчивается.
    current: Arc<AtomicU64>,
    /// Наблюдения с номером не больше этого ничего не запоминают.
    discarded: Arc<AtomicU64>,
}

impl Watcher {
    /// Заканчивает наблюдение, но запоминает уже увиденную правку.
    pub fn stop(&self) {
        self.current.fetch_add(1, Ordering::SeqCst);
    }

    /// Заканчивает наблюдение и ничего не запоминает.
    pub fn discard(&self) {
        self.discarded.store(self.current.load(Ordering::SeqCst), Ordering::SeqCst);
        self.stop();
    }

    pub fn watch(&self, insertion: Insertion, store: StyleStore, limit: Duration) {
        let mine = self.current.fetch_add(1, Ordering::SeqCst) + 1;
        let (current, discarded) = (self.current.clone(), self.discarded.clone());
        thread::spawn(move || {
            let active = || current.load(Ordering::SeqCst) == mine;
            let Some(preferred) = observe(&insertion, limit, &active) else { return };
            if discarded.load(Ordering::SeqCst) >= mine {
                return;
            }
            let feedback = if insertion.original.as_deref().map(str::trim) == Some(preferred.trim()) {
                Feedback::Undone
            } else {
                Feedback::Edited
            };
            match store.update(|p| p.learn(&insertion.inserted, &preferred, insertion.lang, feedback)) {
                Ok(0) => {}
                Ok(n) => log::event(&format!("обучение: предпочтений усвоено {n} ({feedback:?})")),
                Err(e) => log::event(&format!("обучение: {e}")),
            }
        });
    }
}

/// Инициализирует COM в текущем потоке.
pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn automation() -> windows::core::Result<IUIAutomation2> {
    unsafe {
        let automation: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        // Зависшее приложение не должно подвесить и нас.
        automation.SetConnectionTimeout(1000)?;
        automation.SetTransactionTimeout(1000)?;
        Ok(automation)
    }
}

/// Стоит ли курсор в поле пароля. Если приложение не отвечает на UI Automation, считаем, что нет:
/// стандартные поля пароля и сами не отдают текст по Ctrl+C.
pub fn focus_is_password() -> bool {
    let check = || unsafe { automation()?.GetFocusedElement()?.CurrentIsPassword() };
    check().is_ok_and(|b| b.as_bool())
}

/// Возвращает вариант пользователя, если он отличается от вставленного текста.
fn observe(insertion: &Insertion, limit: Duration, active: &dyn Fn() -> bool) -> Option<String> {
    init_com();
    let automation = automation().ok()?;
    let element = unsafe { automation.GetFocusedElement() }.ok()?;
    if unsafe { element.CurrentProcessId() }.ok()? as u32 != insertion.pid
        || unsafe { element.CurrentIsPassword() }.ok()?.as_bool()
    {
        return None;
    }
    let inserted = normalize(&insertion.inserted);
    // Приложения отдают текст по-разному: берём способ, которым виден вставленный фрагмент.
    let (read, field) = [value as Reader, document as Reader].into_iter().find_map(|read| {
        let field = read(&element)?;
        (field.matches(&inserted).count() == 1).then_some((read, field))
    })?;
    let mut tracker = Tracker::new(&field, &inserted)?;

    let start = Instant::now();
    while start.elapsed() < limit && active() {
        thread::sleep(POLL);
        let same_focus =
            unsafe { automation.GetFocusedElement().and_then(|now| automation.CompareElements(&now, &element)) };
        if !same_focus.is_ok_and(|b| b.as_bool()) {
            break;
        }
        let Some(now) = read(&element) else { break };
        if !tracker.feed(&now) {
            break;
        }
    }
    tracker.finish()
}

/// Отличает законченную правку вставленного фрагмента от остальных изменений поля.
struct Tracker {
    before: String,
    after: String,
    inserted: String,
    previous: String,
    stable: String,
}

impl Tracker {
    fn new(field: &str, inserted: &str) -> Option<Self> {
        let (before, after) = field.split_once(inserted)?;
        Some(Self {
            before: before.into(),
            after: after.into(),
            inserted: inserted.into(),
            previous: inserted.into(),
            stable: inserted.into(),
        })
    }

    /// Принимает очередное содержимое поля. `false`: дальше сравнивать не с чем,
    /// например сообщение отправили и поле очистилось.
    fn feed(&mut self, field: &str) -> bool {
        let Some(edited) = locate_edit(&self.before, &self.after, field) else { return false };
        if edited.trim().is_empty() {
            return false;
        }
        // Учитываем только то, что продержалось два опроса, а не слово на середине набора.
        if edited == self.previous {
            self.stable = edited.to_owned();
        }
        self.previous = edited.to_owned();
        true
    }

    fn finish(self) -> Option<String> {
        (self.stable != self.inserted).then_some(self.stable)
    }
}

type Reader = fn(&IUIAutomationElement) -> Option<String>;

fn value(element: &IUIAutomationElement) -> Option<String> {
    unsafe {
        let pattern: IUIAutomationValuePattern = element.GetCurrentPattern(UIA_ValuePatternId).ok()?.cast().ok()?;
        Some(normalize(&String::from_utf16_lossy(&pattern.CurrentValue().ok()?)))
    }
}

fn document(element: &IUIAutomationElement) -> Option<String> {
    unsafe {
        let pattern: IUIAutomationTextPattern = element.GetCurrentPattern(UIA_TextPatternId).ok()?.cast().ok()?;
        let text = pattern.DocumentRange().ok()?.GetText(MAX_FIELD_CHARS).ok()?;
        Some(normalize(&String::from_utf16_lossy(&text)))
    }
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").replace('\u{a0}', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(field: &str, polls: &[&str]) -> Option<String> {
        let mut tracker = Tracker::new(field, "скинь отчёт")?;
        for poll in polls {
            if !tracker.feed(poll) {
                break;
            }
        }
        tracker.finish()
    }

    #[test]
    fn finished_edit_is_noticed_even_if_the_message_is_sent() {
        let polls = ["Да, ск отчёт!", "Да, кидай отчёт!", "Да, кидай отчёт!", ""];
        assert_eq!(track("Да, скинь отчёт!", &polls).as_deref(), Some("кидай отчёт"));
    }

    #[test]
    fn half_typed_words_and_untouched_text_are_ignored() {
        assert_eq!(track("скинь отчёт", &["ск отчёт", "кид отчёт", ""]), None);
        assert_eq!(track("скинь отчёт", &["скинь отчёт", "скинь отчёт"]), None);
        assert_eq!(track("другой текст", &[]), None);
    }

    #[test]
    fn discarded_watch_is_distinguished_from_a_superseded_one() {
        let w = Watcher::default();
        let mine = w.current.fetch_add(1, Ordering::SeqCst) + 1;
        w.stop();
        assert!(w.discarded.load(Ordering::SeqCst) < mine);
        w.discard();
        assert!(w.discarded.load(Ordering::SeqCst) >= mine);
    }
}
