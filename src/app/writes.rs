//! Sending changes to the store, each with the reminder it was made from: another program or device may have changed
//! that one since, and the store puts only what is different on it.

use super::*;
use crate::worker::What;
use reminders_core::store::{CHANGED, CHANGED_DATES, GONE};

/// What each reminder was when the store last told of it or was last sent it, by UID.
pub(super) type Known = HashMap<String, Reminder>;

pub(super) fn known(tasks: &[Reminder]) -> Known {
    tasks.iter().map(|t| (t.uid.clone(), t.clone())).collect()
}

/// The words for a write that failed.
pub(super) fn failed_text(what: What, error: &str) -> String {
    match (what, error) {
        (What::ListDelete, _) => fl!("list-delete-failed"),
        (What::Restore, _) => fl!("restore-failed"),
        (What::Undo, CHANGED | GONE) => fl!("undo-changed"),
        (What::Delete, CHANGED) => fl!("delete-changed"),
        (_, CHANGED) => fl!("save-changed"),
        (_, CHANGED_DATES) => fl!("move-changed-dates"),
        (_, GONE) => fl!("save-gone"),
        _ => fl!("save-failed"),
    }
}

impl App {
    /// Takes over what the store has. A reminder with text not yet sent stays based on what its text was made from.
    pub(super) fn know(&mut self, tasks: &[Reminder]) {
        let based = self
            .unsaved
            .as_ref()
            .and_then(|u| self.known.remove_entry(u));
        self.known = known(tasks);
        if let Some((uid, base)) = based
            && self.known.contains_key(&uid)
        {
            self.known.insert(uid, base);
        }
    }

    /// The reminder as the store has it, as far as the window knows.
    fn known_as(&self, t: &Reminder) -> Reminder {
        self.known.get(&t.uid).unwrap_or(t).clone()
    }

    pub(super) fn save_new(&mut self, tasks: Vec<Reminder>) {
        for t in &tasks {
            self.known.insert(t.uid.clone(), t.clone());
        }
        self.worker.save(tasks);
    }

    /// Sends what one quick-add line made. Returns the job's number.
    pub(super) fn save_added(&mut self, tasks: Vec<Reminder>) -> usize {
        for t in &tasks {
            self.known.insert(t.uid.clone(), t.clone());
        }
        self.worker.add(tasks)
    }

    pub(super) fn save_changed(&mut self, tasks: Vec<Reminder>) {
        let (mut changes, mut new) = (Vec::new(), Vec::new());
        for t in tasks {
            match self.known.insert(t.uid.clone(), t.clone()) {
                Some(was) => changes.push((t, was)),
                None => new.push(t),
            }
        }
        if !changes.is_empty() {
            self.worker.change(changes);
        }
        if !new.is_empty() {
            self.worker.save(new);
        }
    }

    pub(super) fn save(&mut self, uid: &str) {
        if let Some(t) = self.task(uid).cloned() {
            self.save_changed(vec![t]);
        }
    }

    /// Sends deletes whose entries in Recently deleted are `ids`.
    pub(super) fn send_delete(&mut self, tasks: &[Reminder], ids: Vec<String>) {
        let known = tasks.iter().map(|t| self.known_as(t)).collect();
        self.worker.delete(known, self.trash.clone(), ids);
    }

    /// A toast with Undo for the step of the history numbered `step`.
    pub(super) fn offer_undo(&mut self, text: String, step: u64) {
        self.push_toast(
            Toast::new(text)
                .action(fl!("undo"), move |id| Message::Undo(id, step))
                .duration(lists::UNDO_FOR),
        );
    }
}
