//! What the window does with each answer of the store thread.

use super::*;
use crate::worker::{Done, Output, What};

impl App {
    /// Puts the store's state on screen in place of the window's own copy. A reminder with a text edit not
    /// yet sent keeps the window's version.
    pub(super) fn apply_snapshot(&mut self, snap: Snapshot) {
        for r in &snap.renamed {
            self.rename(r);
        }
        let keep = self.unsaved.as_deref().and_then(|u| self.task(u).cloned());
        self.news += 1;
        self.lists = snap.lists;
        // A list that could not be deleted has nothing to undo.
        self.deleted_lists.retain(|d| !d.is_in(&self.lists));
        self.know(&snap.tasks);
        self.tasks = snap.tasks;
        self.unread = snap.unread;
        self.stale = snap.stale.into_iter().collect();
        self.kept = snap.kept.into_iter().collect();
        self.list_accounts = snap.accounts;
        self.order_lists();
        if let Some(k) = keep
            && let Some(slot) = self.tasks.iter_mut().find(|t| t.uid == k.uid)
        {
            *slot = k;
        }
        if let Nav::List(id) = &self.nav
            && !self.lists.iter().any(|l| &l.id == id)
        {
            self.nav = Nav::Smart(SmartList::Today);
        }
        if self
            .selected
            .as_deref()
            .is_some_and(|u| self.task(u).is_none())
        {
            self.set_selected(None);
        }
        self.sync_notes();
        // A field being typed in, or showing what could not be read, keeps its text.
        if self.typing.iter().all(|t| !t.pending && !t.unreadable) {
            self.sync_date_text();
            self.sync_time_text();
        }
    }

    /// Follows a reminder to the UID its server gave it, so it stays selected and its text stays its own.
    pub(super) fn rename(&mut self, r: &reminders_core::Renamed) {
        let here = self
            .tasks
            .iter()
            .any(|t| t.list == r.list && t.uid == r.from);
        self.tasks.iter_mut().for_each(|t| r.apply(t));
        self.known.values_mut().for_each(|t| r.apply(t));
        self.history.rename(r);
        if let Some(a) = self.repeat_ask.as_mut()
            && a.uid == r.from
        {
            a.uid.clone_from(&r.to);
        }
        if here {
            if let Some(t) = self.known.remove(&r.from) {
                self.known.insert(r.to.clone(), t);
            }
            for uid in [&mut self.selected, &mut self.unsaved, &mut self.editing] {
                if uid.as_ref() == Some(&r.from) {
                    *uid = Some(r.to.clone());
                }
            }
        }
    }

    pub(super) fn stored(&mut self, done: Done) -> Task<Message> {
        let mut task = Task::none();
        if let Err(e) = &done.result {
            cosmic_ext_log::error!("write-failed", "A change was not saved: {e}");
            if !matches!(done.what, What::Migrate | What::Add) {
                task = self.toast(writes::failed_text(done.what, e));
            }
        }
        if let Ok(Output::List(id)) = &done.result {
            match done.what {
                What::ListCreate | What::ListUndo => {
                    if done.what == What::ListCreate && self.new_list_default {
                        self.set_default_list(Some(id.clone()));
                    }
                    self.nav = Nav::List(id.clone());
                }
                _ => {}
            }
            if done.what == What::ListCreate {
                self.new_list_default = false;
            }
        }
        if done.what == What::Restore {
            self.restored(done.job, done.result.is_ok());
        }
        if matches!(
            done.what,
            What::Delete | What::Undo | What::ListDelete | What::ListUndo | What::Restore
        ) {
            self.deleted = self.trash.entries();
        }
        if done.what == What::ListDelete {
            self.list_deleted(done.job, done.result.is_ok());
        }
        if let Ok(Output::Opened { eds }) = done.result {
            task = self.store_opened(eds);
        }
        if done.what == What::Migrate {
            task = self.migrate_done(&done.result);
        }
        if done.what == What::Add {
            task = self.added_answer(done.job, done.result.as_ref().err().map(String::as_str));
            self.scrap_stored(done.job, &done.result);
        }
        let current = self.worker.is_last(&done);
        match done.snapshot {
            Some(snap) if current => self.apply_snapshot(snap),
            // Taken before the last change made here: showing it would undo that on screen, and the next edit
            // would save the old text.
            Some(_) => self.worker.reload_after(&done),
            None => {}
        }
        self.note_progress();
        Task::batch([task, self.look_for_wanted()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{HOME, demo};
    use cosmic::Application;

    #[test]
    fn a_snapshot_older_than_what_was_typed_does_not_undo_it() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let old = Snapshot {
            lists: app.lists.clone(),
            tasks: app.tasks.clone(),
            ..Snapshot::default()
        };
        let uid = app.tasks[0].uid.clone();
        app.set_selected(Some(uid.clone()));
        let _ = app.update(Message::Title("Typed".into()));
        // Not sent yet: the store cannot know it.
        app.apply_snapshot(old.clone());
        assert_eq!(app.task(&uid).unwrap().title, "Typed");
        // Sent since the store answered.
        app.flush();
        let _ = app.stored(Done {
            what: What::Reload,
            result: Ok(Output::Nothing),
            snapshot: Some(old),
            job: 0,
        });
        assert_eq!(app.task(&uid).unwrap().title, "Typed");
    }
}
