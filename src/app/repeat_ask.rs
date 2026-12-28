//! The notice after checking off a task in a list that stores no repeat (Google Tasks). Google does not say that
//! a task repeats, so the notice with Undo asks, or offers the way to Repeat. A card of its own, since a toast
//! holds one button.

use cosmic::widget;
use reminders_core::rhythm::rhythm_of;

use super::*;

pub struct RepeatAsk {
    /// Tells a late timer or click from the notice now up.
    pub n: u64,
    pub uid: String,
    list: String,
    pub name: String,
    /// The rhythm asked about; `None` offers "Repeat…" instead.
    pub rule: Option<Repeat>,
    /// The step of the history that Undo takes back.
    step: u64,
}

impl App {
    /// Whether a finished task may repeat without this computer knowing it.
    fn may_repeat_unseen(&self, t: &Reminder) -> bool {
        t.done
            && t.due.is_some()
            && t.repeat.is_none()
            && t.followed.is_none()
            && t.parent.is_none()
            && self.changeable(&t.list)
            && self.list_of(&t.list).is_some_and(|l| !l.caps.repeat)
    }

    /// The notice for the task just checked off, with the Undo of `step`. Returns whether it took the place of
    /// the plain one.
    pub(super) fn offer_repeat(&mut self, t: &Reminder, step: u64) -> bool {
        if !self.may_repeat_unseen(t) {
            return false;
        }
        // The one this replaces keeps its Undo, and counts as neither answered nor ignored.
        if let Some(old) = self.repeat_ask.take() {
            self.offer_undo(fl!("reminder-completed", name = old.name), old.step);
        }
        let rule =
            rhythm_of(&self.tasks, t).filter(|_| self.settings.asks_repeat(&t.list, &t.title));
        self.repeat_asks += 1;
        let n = self.repeat_asks;
        self.repeat_ask = Some(RepeatAsk {
            n,
            uid: t.uid.clone(),
            list: t.list.clone(),
            name: t.title.clone(),
            rule,
            step,
        });
        self.deferred.push(cosmic::task::future(async move {
            tokio::time::sleep(lists::UNDO_FOR).await;
            Message::RepeatClose(n)
        }));
        true
    }

    fn take_ask(&mut self, n: u64) -> Option<RepeatAsk> {
        self.repeat_ask.take_if(|a| a.n == n)
    }

    /// Drops the notice once its task is no longer a finished one without a repeat.
    pub(super) fn check_ask(&mut self) {
        let stale = self.repeat_ask.as_ref().is_some_and(|a| {
            !self
                .task(&a.uid)
                .is_some_and(|t| t.done && t.repeat.is_none())
        });
        if stale {
            self.repeat_ask = None;
        }
    }

    /// "Yes": the same as choosing that rule under Repeat.
    pub(super) fn repeat_yes(&mut self, n: u64) {
        let Some(ask) = self.take_ask(n) else {
            return;
        };
        self.settings.repeat_question_answered(&ask.list, &ask.name);
        self.save_settings();
        self.edit(&ask.uid, |t| t.repeat = ask.rule);
    }

    /// "Repeat…": the finished task's details, at the Repeat row.
    pub(super) fn repeat_open(&mut self, n: u64) -> Task<Message> {
        let Some(ask) = self.take_ask(n) else {
            return Task::none();
        };
        self.set_selected(Some(ask.uid));
        widget::text_input::focus(widget::Id::new("detail-repeat"))
    }

    pub(super) fn repeat_undo(&mut self, n: u64) {
        if let Some(ask) = self.take_ask(n) {
            self.undo(Some(ask.step));
        }
    }

    /// Closed by hand or by its time: a question left so was ignored.
    pub(super) fn repeat_close(&mut self, n: u64) {
        let Some(ask) = self.take_ask(n) else {
            return;
        };
        if ask.rule.is_some() {
            self.settings.repeat_question_ignored(&ask.list, &ask.name);
            self.save_settings();
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, Utc};
    use reminders_core::{Caps, Freq};

    use super::*;

    fn weekly() -> Option<Repeat> {
        Some(Repeat::every(Freq::Weekly, 1))
    }

    /// A Google list with "Bins" open on December 21 and, when `before`, finished on the 14th.
    fn google(app: &mut App, before: bool) -> String {
        app.lists[0].caps = Caps::DATE_ONLY;
        let list = app.lists[0].id.clone();
        app.stale.clear();
        let mut add = |uid: &str, day: u32, done: bool| {
            let mut t = Reminder::new("Bins");
            t.uid = uid.into();
            t.list = list.clone();
            t.due = Some(Due::Date(NaiveDate::from_ymd_opt(2026, 12, day).unwrap()));
            if done {
                t.complete(Utc::now());
            }
            app.tasks.push(t);
        };
        if before {
            add("bins-before", 14, true);
        }
        add("bins", 21, false);
        list
    }

    fn asked(app: &App) -> Option<Option<Repeat>> {
        app.repeat_ask.as_ref().map(|a| a.rule.clone())
    }

    #[test]
    fn a_rhythm_is_asked_about_and_yes_sets_the_repeat() {
        let _home = testing::HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_dir, mut app) = testing::demo();
        google(&mut app, true);
        app.check("bins");
        assert_eq!(asked(&app), Some(weekly()));
        let n = app.repeat_ask.as_ref().unwrap().n;
        let _ = app.update_inner(Message::RepeatYes(n));
        assert_eq!(app.task("bins").unwrap().repeat, weekly());
        assert_eq!(asked(&app), None);
    }

    #[test]
    fn undo_takes_the_check_back_and_the_notice_with_it() {
        let _home = testing::HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_dir, mut app) = testing::demo();
        let list = google(&mut app, true);
        app.check("bins");
        let n = app.repeat_ask.as_ref().unwrap().n;
        let _ = app.update(Message::RepeatUndo(n));
        assert!(app.task("bins").unwrap().is_open());
        assert_eq!(asked(&app), None);
        // Undo from the menu or keyboard leaves no notice behind either.
        app.check("bins");
        app.undo(None);
        let _ = app.update(Message::Tick);
        assert_eq!(asked(&app), None);
        assert!(app.settings.asks_repeat(&list, "Bins"));
    }
}
