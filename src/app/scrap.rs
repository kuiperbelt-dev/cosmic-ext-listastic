//! The window's answers about its reminders to other apps (see `crate::scrap`).

use scrap_core::Fault;

use super::*;
use crate::scrap::{self, Answer, Ask, Msg, Question};
use crate::view::drag_out::Load;
use crate::worker::{Output, What, each};

/// A reminder another app added, until the store has answered.
pub(super) struct Adding {
    job: usize,
    question: Question,
}

impl App {
    pub(super) fn scrap_message(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Ask(question) => self.scrap_answer(question),
            Msg::CopySelected => match self.selected.clone() {
                Some(uid) => self.scrap_copy(&uid),
                None => Task::none(),
            },
        }
    }

    fn scrap_answer(&mut self, question: Question) -> Task<Message> {
        let mut task = Task::none();
        let answer = match &question.ask {
            Ask::Card(id) => self.scrap_card(id).map(|card| Answer::Card(Box::new(card))),
            Ask::Check(id, action, on) => self.scrap_check(id, action, *on).map(|()| Answer::Done),
            Ask::Show(id, token) => self.scrap_show(id, token.clone()).map(|t| {
                task = t;
                Answer::Done
            }),
            Ask::List(query) => self.scrap_list(query).map(Answer::Cards),
            Ask::Add(formats) => match self.scrap_add(formats) {
                // Answered once the store has said, see `scrap_stored`.
                Ok(job) => {
                    self.scrap_adding.push(Adding { job, question });
                    return task;
                }
                Err(e) => Err(e),
            },
            Ask::Move(id, action, when) => self.scrap_move(id, action, when).map(|()| Answer::Done),
        };
        question.answer(answer);
        task
    }

    /// The reminder an id means. While lists are still to be read, one not found may be in them.
    fn scrap_find(&self, id: &str) -> Result<&Reminder, Fault> {
        scrap::find(&self.tasks, id).ok_or_else(|| {
            if self.opening || !self.stale.is_empty() || !self.unread.is_empty() {
                Fault::Failed("not all lists have been read".into())
            } else {
                Fault::NotFound(id.into())
            }
        })
    }

    /// The card, saying since when it has been so: what is told again unchanged keeps its moment, so that
    /// those who follow it hear only of changes.
    fn scrap_card(&mut self, id: &str) -> Result<scrap_core::Card, Fault> {
        let t = self.scrap_find(id)?;
        let list = self.list_of(&t.list).map_or("", |l| l.name.as_str());
        let mut card = scrap::card(t, list, self.zone);
        if let Some(told) = self.scrap_told.get(id) {
            card.as_of = told.as_of;
            if *told == card {
                return Ok(card);
            }
        }
        card.as_of = Some(scrap_core::jiff::Timestamp::now());
        self.scrap_told.insert(id.into(), card.clone());
        Ok(card)
    }

    fn scrap_list(&self, query: &scrap_core::Query) -> Result<Vec<scrap_core::Card>, Fault> {
        if self.opening && self.tasks.is_empty() {
            return Err(Fault::Failed("not all lists have been read".into()));
        }
        let names: HashMap<&str, &str> = self
            .lists
            .iter()
            .map(|l| (l.id.as_str(), l.name.as_str()))
            .collect();
        let now = scrap_core::jiff::Timestamp::now();
        Ok(scrap::listed(&self.tasks, query, self.selected.as_deref())
            .into_iter()
            .map(|t| {
                let list = names.get(t.list.as_str()).copied().unwrap_or_default();
                let mut card = scrap::card(t, list, self.zone);
                card.as_of = Some(now);
                card
            })
            .collect())
    }

    /// The reminder an id means, when it and its subtasks can be changed.
    fn scrap_changeable(&self, id: &str) -> Result<&Reminder, Fault> {
        let t = self.scrap_find(id)?;
        let list = &t.list;
        // The window knows a reminder by its UID alone, and takes the first.
        let locked = self.task(id).is_none_or(|first| first.list != *list)
            || self
                .tasks
                .iter()
                .filter(|x| x.uid == id || x.parent.as_deref() == Some(id))
                .any(|x| !self.changeable(&x.list));
        if locked {
            return Err(Fault::Refused(if self.stale.contains(list) {
                fl!("scrap-not-read")
            } else {
                fl!("list-read-only")
            }));
        }
        Ok(t)
    }

    /// Checks off or reopens as a click on the reminder's circle does.
    fn scrap_check(&mut self, id: &str, action: &str, on: bool) -> Result<(), Fault> {
        let t = self.scrap_find(id)?;
        if scrap::action(t) != action {
            return Err(Fault::NotOffered(action.into()));
        }
        if t.done == on {
            return Ok(());
        }
        self.scrap_changeable(id)?;
        self.check(id);
        Ok(())
    }

    /// Moves the due as the date and time boxes do, and says so with Undo.
    fn scrap_move(&mut self, id: &str, action: &str, when: &scrap_core::When) -> Result<(), Fault> {
        // What is being typed is taken first: it may move the reminder itself.
        self.due_flush();
        self.flush();
        let t = self.scrap_find(id)?;
        if scrap::due_action(t) != action {
            return Err(Fault::NotOffered(action.into()));
        }
        let due = scrap::picked(t, when, self.zone)
            .ok_or_else(|| Fault::NotOffered("a time for a day".into()))?;
        if t.due == Some(due) {
            return Ok(());
        }
        self.scrap_changeable(id)?;
        // A step of its own, apart from a date the person is setting.
        self.history.seal();
        let step = self.change_due(id, Some(due));
        self.history.seal();
        if self.selected.as_deref() == Some(id) {
            self.sync_edit_text();
        }
        if let Some(step) = step {
            let when = crate::fmt::due_text(due, self.now, self.h24);
            self.offer_undo(fl!("scrap-moved", when = when), step);
        }
        Ok(())
    }

    /// Puts a new reminder in the default list. Returns the job that stores it.
    fn scrap_add(&mut self, formats: &scrap_core::Formats) -> Result<usize, Fault> {
        if self.opening {
            return Err(Fault::Refused(fl!("scrap-not-read")));
        }
        let mut t = scrap::incoming(formats)?;
        let list = self
            .default_list()
            .ok_or_else(|| Fault::Refused(fl!("no-writable-list")))?;
        t.list = list.id.clone();
        if !self.changeable(&t.list) {
            return Err(Fault::Refused(fl!("scrap-not-read")));
        }
        self.flush();
        self.known.insert(t.uid.clone(), t.clone());
        self.tasks.push(t.clone());
        scrap::poke();
        Ok(self.worker.submit(What::Add, move |s| {
            each(std::slice::from_ref(&t), |t| s.save(t))?;
            // A server may have given it a UID of its own, which its link has to carry.
            let renamed = s
                .renamed()
                .into_iter()
                .find(|r| r.list == t.list && r.from == t.uid);
            Ok(Output::Added {
                list: t.list.clone(),
                uid: t.uid.clone(),
                stored: renamed.map_or_else(|| t.uid.clone(), |r| r.to),
            })
        }))
    }

    /// Gives the app that added a reminder its link, or says that it was not stored.
    pub(super) fn scrap_stored(&mut self, job: usize, result: &Result<Output, String>) {
        let Some(at) = self.scrap_adding.iter().position(|a| a.job == job) else {
            return;
        };
        let Adding { question, .. } = self.scrap_adding.remove(at);
        let answer = match result {
            Ok(Output::Added { list, uid, stored }) => {
                if stored != uid {
                    self.rename(&reminders_core::Renamed {
                        list: list.clone(),
                        from: uid.clone(),
                        to: stored.clone(),
                    });
                }
                if let Some(t) = self.task(stored).cloned() {
                    let title = scrap::title(&t);
                    let step = self
                        .history
                        .record(history::Kind::Add, vec![(None, Some(t))]);
                    self.offer_undo(fl!("scrap-added", title = title), step);
                }
                scrap_core::Link::new(crate::APP_ID, stored)
                    .map(Answer::Link)
                    .map_err(|e| Fault::Failed(e.to_string()))
            }
            _ => {
                self.deferred_toast(fl!("save-failed"));
                Err(Fault::Failed(fl!("save-failed")))
            }
        };
        question.answer(answer);
    }

    /// Selects the reminder in its list and raises the window.
    fn scrap_show(&mut self, id: &str, token: Option<String>) -> Result<Task<Message>, Fault> {
        let t = self.scrap_find(id)?;
        let (uid, list, section, done) = (t.uid.clone(), t.list.clone(), t.section.clone(), t.done);
        let nav = self.update_inner(Message::Nav(Nav::List(list.clone())));
        if done {
            self.completed_shown.insert(list.clone());
        }
        if let Some(section) = section {
            self.settings.folded.remove(&(list, section));
        }
        self.set_selected(Some(uid));
        self.shows += 1;
        let raise = match (token, self.core.main_window_id()) {
            (Some(token), _) => {
                cosmic::task::message(cosmic::Action::Cosmic(cosmic::app::Action::Activate(token)))
            }
            (None, Some(window)) => cosmic::iced::window::minimize(window, false)
                .chain(cosmic::iced::window::gain_focus(window)),
            (None, None) => Task::none(),
        };
        Ok(Task::batch([nav, raise]))
    }

    /// The reminder for another program, in every format it is offered in.
    fn scrap_copied(&self, uid: &str) -> Option<scrap::Copied> {
        let t = self.task(uid)?;
        let list = self.list_of(&t.list).map_or("", |l| l.name.as_str());
        let mut card = scrap::card(t, list, self.zone);
        card.as_of = Some(scrap_core::jiff::Timestamp::now());
        Some(scrap::copied(t, &card, self.h24))
    }

    /// What the reminder being dragged takes along when it leaves the window.
    pub(super) fn drag_load(&self) -> Option<Load> {
        let uid = &self.drag.as_ref()?.uid;
        Some(Load {
            title: self.task(uid)?.title.clone(),
            content: self.scrap_copied(uid)?,
            window: self.core.main_window_id()?,
        })
    }

    pub(super) fn scrap_copy(&mut self, uid: &str) -> Task<Message> {
        let Some(copied) = self.scrap_copied(uid) else {
            return Task::none();
        };
        let write = cosmic::iced::clipboard::write_data(copied);
        Task::batch([write, self.toast(fl!("copied"))])
    }
}
