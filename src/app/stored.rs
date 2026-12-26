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
        self.list_accounts = snap.accounts;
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
    fn rename(&mut self, r: &reminders_core::Renamed) {
        let here = self
            .tasks
            .iter()
            .any(|t| t.list == r.list && t.uid == r.from);
        self.tasks.iter_mut().for_each(|t| r.apply(t));
        self.known.values_mut().for_each(|t| r.apply(t));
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
            log(&format!("a store write failed: {e}"));
            if done.what != What::Migrate {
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
        if let Ok(Output::Opened { eds }) = done.result {
            task = self.store_opened(eds);
        }
        if done.what == What::Migrate {
            task = self.migrate_done(&done.result);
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
        task
    }
}
