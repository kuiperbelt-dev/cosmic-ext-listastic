//! One open at a time per source, across every thread of this process.
//!
//! EDS answers a second `Open` of a calendar that is still opening by running the backend's open
//! again, and the local file backend then sets the calendar read-only until its source changes
//! (`e_cal_backend_open_finish` releases the queued open before it marks the backend opened). The
//! worker's reads and its watchers open the same calendars at start-up, so their opens wait here.

use std::collections::HashSet;
use std::sync::{Condvar, LazyLock, Mutex};

/// The sources being opened right now, by UID.
#[derive(Default)]
pub(crate) struct Gate {
    busy: Mutex<HashSet<String>>,
    freed: Condvar,
}

/// Held while one source is being opened; dropping it lets the next open of that source go ahead.
pub(crate) struct Held<'a> {
    gate: &'a Gate,
    uid: String,
}

impl Gate {
    /// Waits until no other thread is opening `uid`, then holds it until the result is dropped.
    pub(crate) fn hold(&self, uid: &str) -> Held<'_> {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        while busy.contains(uid) {
            busy = self.freed.wait(busy).unwrap_or_else(|e| e.into_inner());
        }
        busy.insert(uid.to_string());
        Held {
            gate: self,
            uid: uid.to_string(),
        }
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut busy = self.gate.busy.lock().unwrap_or_else(|e| e.into_inner());
        busy.remove(&self.uid);
        self.gate.freed.notify_all();
    }
}

static OPENS: LazyLock<Gate> = LazyLock::new(Gate::default);

/// The process-wide gate for opening sources.
pub(crate) fn opens() -> &'static Gate {
    &OPENS
}
