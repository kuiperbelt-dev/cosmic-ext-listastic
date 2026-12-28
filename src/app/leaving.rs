//! A reminder just checked off stays in its place for a moment, so the check can be seen, and then leaves the list.

use super::*;

/// How long a checked reminder stays in view.
const LEAVE_AFTER: Duration = Duration::from_secs(1);

/// The rows still in view though checked off, each with the number of the wait that ends its stay.
#[derive(Default)]
pub struct Leaving {
    rows: HashMap<String, u64>,
    waits: u64,
}

impl App {
    /// Keeps the rows of `uids` in view for a moment.
    pub(super) fn keep_for_a_moment(&mut self, uids: Vec<String>) {
        self.leaving.waits += 1;
        let wait = self.leaving.waits;
        for uid in uids {
            self.leaving.rows.insert(uid, wait);
        }
        self.deferred.push(cosmic::task::future(async move {
            tokio::time::sleep(LEAVE_AFTER).await;
            Message::Leave(wait)
        }));
    }

    /// The stay is over: the rows of this wait go. A click meant for one of them must not hit what moves up.
    pub(super) fn leave(&mut self, wait: u64) {
        let gone = self.leaving.rows.iter().find(|(_, w)| **w == wait);
        if let Some(uid) = gone.map(|(uid, _)| uid.clone()) {
            self.leaving.rows.retain(|_, w| *w != wait);
            self.clicked_away = Some((uid, std::time::Instant::now()));
        }
    }

    pub(super) fn is_leaving(&self, uid: &str) -> bool {
        self.leaving.rows.contains_key(uid)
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
