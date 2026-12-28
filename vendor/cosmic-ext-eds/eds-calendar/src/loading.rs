//! When the sign that something is still being read is on show: once reading has lasted [`AFTER`], until
//! nothing is left to read. A quick read draws nothing.

use std::time::{Duration, Instant};

pub const AFTER: Duration = Duration::from_millis(300);

#[derive(Debug, Default)]
pub struct Sign {
    since: Option<Instant>,
}

impl Sign {
    /// Takes whether something is being read at `now`. True when that has just begun, so the caller can
    /// draw again after [`AFTER`].
    pub fn set(&mut self, busy: bool, now: Instant) -> bool {
        if !busy {
            self.since = None;
            return false;
        }
        let began = self.since.is_none();
        self.since.get_or_insert(now);
        began
    }

    pub fn shown(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|s| now.saturating_duration_since(s) >= AFTER)
    }
}
