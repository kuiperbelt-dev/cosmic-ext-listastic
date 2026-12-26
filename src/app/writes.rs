//! Sending changes to the store, each with the reminder it was made from: another program or device may have changed
//! that one since, and the store puts only what is different on it.

use super::*;
use crate::worker::What;
use reminders_core::store::{CHANGED, CHANGED_DATES, GONE};

/// What each reminder was when the store last told of it or was last sent it, by UID.
pub(super) type Known = HashMap<String, Reminder>;

/// What Undo puts back: each reminder before the change, and what the change left; `None` for one that was deleted.
pub(super) type Undo = Vec<(Reminder, Option<Reminder>)>;

pub(super) fn known(tasks: &[Reminder]) -> Known {
    tasks.iter().map(|t| (t.uid.clone(), t.clone())).collect()
}

/// The words for a write that failed.
pub(super) fn failed_text(what: What, error: &str) -> String {
    match (what, error) {
        (What::ListDelete, _) => fl!("list-delete-failed"),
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

    pub(super) fn send_delete(&mut self, tasks: &[Reminder]) {
        let known = tasks.iter().map(|t| self.known_as(t)).collect();
        self.worker.delete(known);
    }

    /// A toast with Undo, which puts back what `undo` holds.
    pub(super) fn offer_undo(&mut self, text: String, undo: Undo) {
        let n = self.undos.add(undo);
        let t = self
            .toasts
            .push(
                Toast::new(text)
                    .action(fl!("undo"), move |id| Message::Undo(id, n))
                    .duration(lists::UNDO_FOR),
            )
            .map(cosmic::Action::App);
        self.deferred.push(t);
    }

    /// Puts back what a deletion or completion changed.
    pub(super) fn undo(&mut self, n: u64) {
        let undo = self.undos.take(n).unwrap_or_default();
        for (before, _) in &undo {
            match self.tasks.iter_mut().find(|t| t.uid == before.uid) {
                Some(slot) => *slot = before.clone(),
                None => self.tasks.push(before.clone()),
            }
            self.known.insert(before.uid.clone(), before.clone());
        }
        if !undo.is_empty() {
            self.worker.undo(undo);
        }
        self.sync_edit_text();
        self.sync_notes();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_refused_for_the_changed_dates_says_so() {
        assert_eq!(
            failed_text(What::Move, CHANGED_DATES),
            "Not moved. That list can't keep the dates you changed."
        );
        assert_eq!(failed_text(What::Move, "io"), fl!("save-failed"));
    }
}
