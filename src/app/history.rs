//! What the person did to reminders, for Undo and Redo: the Edit menu, Ctrl+Z and the toasts.

use super::*;
use crate::worker::{What, each};

/// How many steps are kept.
const LIMIT: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Check,
    Reopen,
    Move,
    Delete,
    Date,
    /// By another app.
    Add,
}

/// A reminder before and after a step; `None` where it did not exist.
pub(super) type Change = (Option<Reminder>, Option<Reminder>);

struct Step {
    id: u64,
    kind: Kind,
    changes: Vec<Change>,
}

#[derive(Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    next: u64,
    /// The last step is a date still being set, which the next change of it belongs to.
    open_date: bool,
}

impl History {
    /// A new step, by the number its toast carries. What had been undone can no longer be redone.
    pub(super) fn record(&mut self, kind: Kind, changes: Vec<Change>) -> u64 {
        self.redo.clear();
        self.open_date = false;
        self.next += 1;
        self.undo.push(Step {
            id: self.next,
            kind,
            changes,
        });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.next
    }

    /// A new date of one reminder. Dates set one after the other while it is selected, as typing one does, are
    /// one step.
    pub(super) fn record_date(&mut self, before: Reminder, after: Reminder) -> u64 {
        if self.open_date
            && let Some(Step { id, changes, .. }) = self.undo.last_mut()
            && let [(_, Some(last))] = changes.as_mut_slice()
            && last.uid == after.uid
        {
            *last = after;
            return *id;
        }
        let step = self.record(Kind::Date, vec![(Some(before), Some(after))]);
        self.open_date = true;
        step
    }

    pub(super) fn seal(&mut self) {
        self.open_date = false;
    }

    /// What Undo would take back.
    pub(super) fn undoes(&self) -> Option<Kind> {
        self.undo.last().map(|s| s.kind)
    }

    /// What Redo would do again.
    pub(super) fn redoes(&self) -> Option<Kind> {
        self.redo.last().map(|s| s.kind)
    }

    /// Follows a reminder to the UID its server gave it.
    pub(super) fn rename(&mut self, r: &reminders_core::Renamed) {
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            for (before, after) in &mut step.changes {
                before.iter_mut().chain(after).for_each(|t| r.apply(t));
            }
        }
    }
}

impl App {
    /// Checks a reminder off or reopens it. One that is finished takes its open subtasks with it.
    pub(super) fn check(&mut self, uid: &str) {
        self.flush();
        let Some(before) = self.task(uid).cloned() else {
            return;
        };
        self.check_off(uid);
        let Some(after) = self.task(uid).filter(|t| **t != before).cloned() else {
            return;
        };
        let mut changes = vec![(Some(before.clone()), Some(after.clone()))];
        if !before.done && after.done {
            let open: Vec<Reminder> = self
                .tasks
                .iter()
                .filter(|t| t.parent.as_deref() == Some(uid) && !t.done)
                .cloned()
                .collect();
            for kid in open {
                self.check_off(&kid.uid);
                let now = self.task(&kid.uid).cloned();
                changes.push((Some(kid), now));
            }
        }
        let kind = match before.done {
            false => history::Kind::Check,
            true => history::Kind::Reopen,
        };
        let gone: Vec<String> = changes
            .iter()
            .filter_map(|(_, after)| after.as_ref())
            .map(|t| t.uid.clone())
            .collect();
        let step = self.history.record(kind, changes);
        if before.done {
            return;
        }
        if after.done {
            self.keep_for_a_moment(gone);
            if !self.offer_repeat(&after, step) {
                self.offer_undo(fl!("reminder-completed", name = after.title), step);
            }
        } else if let Some(due) = after.due
            && before.due != Some(due)
        {
            // One that repeats has moved on.
            let when = crate::fmt::due_text(due, self.now, self.h24);
            self.offer_undo(fl!("repeat-moved", when = when), step);
            self.sync_edit_text();
        }
    }

    /// The person's own change of a date or time, which Undo takes back. Returns the step that does, when
    /// the date changed.
    pub(super) fn change_due(&mut self, uid: &str, due: Option<Due>) -> Option<u64> {
        let before = self.task(uid)?.clone();
        self.edit(uid, |t| t.set_due(due));
        let after = self.task(uid).filter(|t| t.due != before.due)?.clone();
        Some(self.history.record_date(before, after))
    }

    /// The step Ctrl+Z takes back, or with `id` the one a toast belongs to.
    pub(super) fn undo(&mut self, id: Option<u64>) {
        let at = match id {
            Some(id) => self.history.undo.iter().position(|s| s.id == id),
            None => self.history.undo.len().checked_sub(1),
        };
        let Some(at) = at else {
            return;
        };
        if self.put_to(&self.history.undo[at].changes.clone(), true, false) {
            let step = self.history.undo.remove(at);
            self.history.redo.push(step);
        }
    }

    pub(super) fn redo(&mut self) {
        let Some(step) = self.history.redo.last() else {
            return;
        };
        let deletes_again = step.kind == Kind::Delete;
        if self.put_to(&step.changes.clone(), false, deletes_again) {
            let step = self.history.redo.pop().expect("there is one");
            self.history.undo.push(step);
        }
    }

    /// Makes the reminders of a step what they were before it (`back`) or after it. Returns false, having said
    /// why, when a list they are in cannot be changed now. What `deletes_again` takes out goes to Recently deleted.
    fn put_to(&mut self, changes: &[Change], back: bool, deletes_again: bool) -> bool {
        self.flush();
        self.history.seal();
        let locked = changes
            .iter()
            .flat_map(|(before, after)| before.iter().chain(after))
            .any(|t| !self.changeable(&t.list));
        if locked {
            self.deferred_toast(fl!("undo-read-only"));
            return false;
        }
        let mut ids = Vec::new();
        if deletes_again {
            let doomed: Vec<Reminder> = (changes.iter())
                .filter_map(|(before, _)| before.as_ref())
                .map(|t| self.task(&t.uid).unwrap_or(t).clone())
                .collect();
            match self.keep_deleted(&doomed) {
                Some(kept) => ids = kept,
                None => return false,
            }
        }
        let (mut writes, mut deletes, mut moves) = (Vec::new(), Vec::new(), Vec::new());
        for (before, after) in changes {
            let (from, to) = match back {
                true => (after, before),
                false => (before, after),
            };
            match (from, to) {
                (from, Some(to)) => {
                    // A move takes the reminder as it is now to the list and place it had.
                    let moved = from.as_ref().filter(|f| f.list != to.list).map(|f| {
                        let now = self.task(&f.uid).unwrap_or(f).clone();
                        let mut there = now.clone();
                        there.list = to.list.clone();
                        there.section = to.section.clone();
                        there.parent = to.parent.clone();
                        (there, now)
                    });
                    let shown = moved.as_ref().map_or(to, |(there, _)| there).clone();
                    self.known.insert(shown.uid.clone(), shown.clone());
                    match self.tasks.iter_mut().find(|t| t.uid == shown.uid) {
                        Some(slot) => *slot = shown,
                        None => self.tasks.push(shown),
                    }
                    match moved {
                        Some(pair) => moves.push(pair),
                        None => writes.push((to.clone(), from.clone())),
                    }
                }
                (Some(from), None) => {
                    let now = self.task(&from.uid).unwrap_or(from).clone();
                    self.tasks.retain(|t| t.uid != now.uid);
                    if self.selected.as_deref() == Some(&now.uid) {
                        self.selected = None;
                    }
                    deletes.push(now);
                }
                (None, None) => {}
            }
        }
        if !writes.is_empty() {
            self.worker.undo(writes, self.trash.clone());
        }
        if !deletes.is_empty() {
            self.send_delete(&deletes, ids);
        }
        if !moves.is_empty() {
            self.worker.submit(What::Move, move |s| {
                each(&moves, |(there, now)| s.move_task(there, now))
            });
        }
        self.sync_edit_text();
        self.sync_notes();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{HOME, demo};
    use cosmic::Application;

    fn get(app: &App, uid: &str) -> Reminder {
        app.task(uid).unwrap().clone()
    }

    /// A reminder of the demo with open subtasks of its own, and their UIDs.
    fn parent_of_two(app: &mut App) -> [String; 3] {
        let list = app.quick_target().unwrap().id.clone();
        let mut parent = Reminder::new("apples");
        parent.list = list.clone();
        let kids = ["red ones", "green ones"].map(|title| {
            let mut kid = Reminder::new(title);
            kid.list = list.clone();
            kid.parent = Some(parent.uid.clone());
            kid
        });
        let uids = [&parent, &kids[0], &kids[1]].map(|t| t.uid.clone());
        app.tasks.push(parent);
        app.tasks.extend(kids);
        uids
    }

    #[test]
    fn subtasks_are_checked_off_with_their_parent_and_come_back_with_it() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let uids = parent_of_two(&mut app);
        let done = |app: &App| uids.clone().map(|u| get(app, &u).done);
        app.check(&uids[0]);
        assert_eq!(done(&app), [true, true, true]);
        assert_eq!(app.undoes(), Some(Kind::Check));
        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(done(&app), [false, false, false]);
        assert_eq!((app.undoes(), app.redoes()), (None, Some(Kind::Check)));
        let _ = app.update(Message::Menu(MenuAction::Redo));
        assert_eq!(done(&app), [true, true, true]);
    }

    #[test]
    fn a_move_a_delete_and_a_date_are_taken_back_in_turn() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let uids = parent_of_two(&mut app);
        let home = get(&app, &uids[0]).list;
        let other = app.lists.iter().find(|l| l.caps.writable && l.id != home);
        let other = other.unwrap().id.clone();
        let places = |app: &App| uids.clone().map(|u| app.task(&u).map(|t| t.list.clone()));

        app.selected = Some(uids[0].clone());
        let before = get(&app, &uids[0]).due;
        // Two dates one after the other, as typing one gives, are one step.
        let _ = app.update(Message::DatePreset(DatePreset::Today));
        let _ = app.update(Message::DatePreset(DatePreset::Tomorrow));
        app.move_to_list(&uids[0], &other);
        app.delete_uid(&uids[0]);
        assert_eq!(places(&app), [None, None, None]);

        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(places(&app), [0; 3].map(|_| Some(other.clone())));
        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(places(&app), [0; 3].map(|_| Some(home.clone())));
        assert_eq!(
            get(&app, &uids[1]).parent.as_deref(),
            Some(uids[0].as_str())
        );
        let _ = app.update(Message::Menu(MenuAction::Undo));
        assert_eq!(get(&app, &uids[0]).due, before);
        assert_eq!(app.undoes(), None);

        // Something new ends what could be redone.
        app.check(&uids[1]);
        assert_eq!(app.redoes(), None);
    }

    #[test]
    fn a_toast_takes_back_its_own_step_and_not_a_later_one() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let uids = parent_of_two(&mut app);
        app.check(&uids[1]);
        let first = app.history.undo.last().unwrap().id;
        app.check(&uids[2]);
        app.undo(Some(first));
        assert!(!get(&app, &uids[1]).done && get(&app, &uids[2]).done);
    }

    #[test]
    fn a_second_click_does_not_take_the_row_that_moved_up() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let _ = app.update(Message::Nav(Nav::Smart(SmartList::All)));
        let rows: Vec<String> = app
            .view_sections()
            .0
            .iter()
            .flat_map(|s| &s.rows)
            // One that repeats stays where it is when checked off.
            .filter(|r| r.depth == 0 && app.tasks[r.index].repeat.is_none())
            .map(|r| app.tasks[r.index].uid.clone())
            .take(2)
            .collect();
        let _ = app.update(Message::Check(rows[0].clone()));
        // The second click of a double click leaves the check as it is.
        let _ = app.update(Message::Check(rows[0].clone()));
        assert!(get(&app, &rows[0]).done);
        // The row goes, and the one below moves into its place.
        let _ = app.update(Message::Leave(1));
        let _ = app.update(Message::Left(1));
        let _ = app.update(Message::Check(rows[1].clone()));
        assert!(!get(&app, &rows[1]).done);
        // Once the double click time has passed it is a click of its own.
        app.clicked_away.as_mut().unwrap().1 -= std::time::Duration::from_secs(1);
        let _ = app.update(Message::Check(rows[1].clone()));
        assert!(get(&app, &rows[1]).done);
    }
}
