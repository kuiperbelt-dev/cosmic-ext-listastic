//! Log lines go to a callback the caller supplies. They hold counts, timings and error codes only.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub(crate) struct Log(pub(crate) LogSink);

impl Log {
    pub(crate) fn line(&self, msg: &str) {
        (self.0)(&format!("{} eds-calendar: {msg}", clock()));
    }
}

thread_local! {
    /// Where the writes of this thread are logged.
    static OF_THREAD: RefCell<Option<Log>> = const { RefCell::new(None) };
}

/// Has [`note`] log to `log` on this thread.
pub(crate) fn keep(log: &Log) {
    OF_THREAD.set(Some(log.clone()));
}

/// Logs `msg` where this thread does, if anywhere.
pub(crate) fn note(msg: &str) {
    OF_THREAD.with_borrow(|log| {
        if let Some(log) = log {
            log.line(msg);
        }
    });
}

/// UTC time of day with milliseconds.
pub fn clock() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs() % 86_400;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60,
        d.subsec_millis()
    )
}

/// A sink that drops every line.
pub fn discard() -> LogSink {
    Arc::new(|_| {})
}
