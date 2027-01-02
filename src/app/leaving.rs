//! A reminder just checked off stays in its place for a moment, so the check can be seen, and then folds away.

use super::*;
use cosmic_ext_parts::motion::{self, Done, Fold};
use std::time::Instant;

/// How long a checked reminder stays in view.
const LEAVE_AFTER: Duration = Duration::from_secs(1);

/// The rows still in view though checked off.
#[derive(Default)]
pub struct Leaving {
    rows: HashMap<String, Stay>,
    waits: u64,
}

/// One checked-off row: it is seen with its check, and then folds away.
struct Stay {
    /// The number of the wait that ends its stay.
    wait: u64,
    /// When it was checked off: its check draws itself from then on.
    checked: Instant,
    /// Since when it has been folding away.
    closing: Option<Instant>,
}

impl App {
    /// Keeps the rows of `uids` in view for a moment.
    pub(super) fn keep_for_a_moment(&mut self, uids: Vec<String>) {
        self.leaving.waits += 1;
        let wait = self.leaving.waits;
        let checked = Instant::now();
        for uid in uids {
            let stay = Stay {
                wait,
                checked,
                closing: None,
            };
            self.leaving.rows.insert(uid, stay);
        }
        self.after(LEAVE_AFTER, Message::Leave(wait));
    }

    fn after(&mut self, wait: Duration, message: Message) {
        self.deferred.push(cosmic::task::future(async move {
            tokio::time::sleep(wait).await;
            message
        }));
    }

    /// The time in view is over: the rows of this wait that have another place from now on fold away. One that stays
    /// where it is, as among search results, or that was opened again, is let go as it stands.
    pub(super) fn leave(&mut self, wait: u64) {
        let uids: Vec<String> = (self.leaving.rows.iter())
            .filter(|(_, stay)| stay.wait == wait)
            .map(|(uid, _)| uid.clone())
            .collect();
        if uids.is_empty() {
            return;
        }
        let before = self.visible_uids();
        let stays: Vec<(String, Stay)> = (uids.iter())
            .filter_map(|uid| self.leaving.rows.remove_entry(uid))
            .collect();
        let after = self.visible_uids();
        let place = |rows: &[String], uid: &str| rows.iter().position(|u| u == uid);
        let now = Instant::now();
        let mut folds = false;
        for (uid, mut stay) in stays {
            let done = self.task(&uid).is_some_and(|t| t.done);
            let at = place(&before, &uid);
            if done && at.is_some() && at != place(&after, &uid) {
                stay.closing = Some(now);
                folds = true;
                self.leaving.rows.insert(uid, stay);
            } else if done {
                self.clicked_away = Some((uid, now));
            }
        }
        if folds {
            self.after(motion::FOLD, Message::Left(wait));
        }
    }

    /// The rows of this wait have folded away. A click meant for one of them must not hit what moved up.
    pub(super) fn left(&mut self, wait: u64) {
        let gone = (self.leaving.rows.iter())
            .find(|(uid, stay)| stay.wait == wait && self.task(uid).is_some_and(|t| t.done))
            .map(|(uid, _)| uid.clone());
        self.leaving.rows.retain(|_, stay| stay.wait != wait);
        if let Some(uid) = gone {
            self.clicked_away = Some((uid, Instant::now()));
        }
    }

    pub(super) fn is_leaving(&self, uid: &str) -> bool {
        self.leaving.rows.contains_key(uid)
    }

    /// The check of a reminder's circle: none while it is open.
    pub(crate) fn check_of(&self, t: &Reminder) -> Option<Done> {
        t.done.then(|| match self.leaving.rows.get(&t.uid) {
            Some(stay) => Done::Now(stay.checked),
            None => Done::Long,
        })
    }

    /// How a reminder's row stands. One that is open again, by Undo or a second check, is there whole.
    pub(crate) fn fold_of(&self, t: &Reminder) -> Fold {
        match self.leaving.rows.get(&t.uid).and_then(|stay| stay.closing) {
            Some(since) if t.done => Fold::Closing(since),
            _ => Fold::Open,
        }
    }

    /// The reminders as the rows are chosen from: one that is leaving still counts as open.
    pub(super) fn tasks_in_view(&self) -> std::borrow::Cow<'_, [Reminder]> {
        let mut tasks = std::borrow::Cow::Borrowed(self.tasks.as_slice());
        if self.leaving.rows.is_empty() {
            return tasks;
        }
        for i in 0..self.tasks.len() {
            if self.tasks[i].done && self.is_leaving(&self.tasks[i].uid) {
                tasks.to_mut()[i].reopen();
            }
        }
        tasks
    }
}
