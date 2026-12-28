//! The reminders that are snoozed, for apps to show until when. EDS holds those it times; the `kept` book holds
//! the rest. Each side writes its own here, on its own thread.

use std::sync::{Mutex, PoisonError};

/// (source UID, task UID, when it returns in Unix seconds).
pub type Snoozed = (String, String, i64);

pub static IN_EDS: Board = Board::new();
pub static KEPT: Board = Board::new();

pub struct Board(Mutex<Vec<Snoozed>>);

impl Board {
    const fn new() -> Board {
        Board(Mutex::new(Vec::new()))
    }

    pub fn set(&self, snoozed: Vec<Snoozed>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = snoozed;
    }

    fn get(&self) -> Vec<Snoozed> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// What returns after `now`.
pub fn current(now: i64) -> Vec<Snoozed> {
    let all = IN_EDS.get().into_iter().chain(KEPT.get()).collect();
    ahead(all, now)
}

/// One entry for each task that returns after `now`, with the first time it does.
fn ahead(mut all: Vec<Snoozed>, now: i64) -> Vec<Snoozed> {
    all.retain(|(_, _, until)| *until > now);
    all.sort();
    all.dedup_by(|later, first| later.0 == first.0 && later.1 == first.1);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_named_once_with_its_first_return_and_past_ones_not_at_all() {
        let at = |uid: &str, until| ("list".to_string(), uid.to_string(), until);
        let got = ahead(vec![at("a", 300), at("b", 50), at("a", 200)], 100);
        assert_eq!(got, [at("a", 200)]);
    }
}
