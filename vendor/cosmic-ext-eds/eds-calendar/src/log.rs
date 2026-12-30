//! Log lines go to a callback the caller supplies, each with a level and a fixed name for its kind.
//! They hold counts, timings and error codes only.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// How much a line matters, as the system log has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Something the person asked for or counts on did not happen.
    Error,
    /// It went on, but not as it should.
    Warning,
    /// A rare fact that dates a story.
    Info,
    /// Only while looking for a fault.
    Debug,
}

/// Takes a line: its level, its kind and its text.
pub type LogSink = Arc<dyn Fn(Level, &'static str, &str) + Send + Sync>;

#[derive(Clone)]
pub(crate) struct Log(pub(crate) LogSink);

impl Log {
    pub(crate) fn error(&self, kind: &'static str, msg: &str) {
        (self.0)(Level::Error, kind, msg);
    }

    pub(crate) fn warning(&self, kind: &'static str, msg: &str) {
        (self.0)(Level::Warning, kind, msg);
    }

    pub(crate) fn info(&self, kind: &'static str, msg: &str) {
        (self.0)(Level::Info, kind, msg);
    }

    pub(crate) fn debug(&self, kind: &'static str, msg: &str) {
        (self.0)(Level::Debug, kind, msg);
    }
}

/// What is failing now, by source UID (or one empty name for a thing there is only one of), so that a
/// fault that lasts is said when it begins and when it ends. The names are never logged.
#[derive(Default)]
pub(crate) struct Failing(Mutex<HashSet<String>>);

impl Failing {
    /// `error` is why `uid` failed, or `None` when it works. A warning when the first thing starts
    /// to fail, an info line when the last one works again.
    pub(crate) fn note(
        &self,
        log: &Log,
        uid: &str,
        error: Option<&str>,
        (failed, what): (&'static str, &str),
        (back, again): (&'static str, &str),
    ) {
        let mut set = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match error {
            Some(error) => {
                let first = set.is_empty();
                set.insert(uid.to_string());
                let line = format!("{what}: {error}");
                if first {
                    log.warning(failed, &line);
                } else {
                    log.debug(failed, &line);
                }
            }
            None => {
                if set.remove(uid) && set.is_empty() {
                    log.info(back, again);
                }
            }
        }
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

/// Logs `msg` at debug level where this thread does, if anywhere.
pub(crate) fn note(kind: &'static str, msg: &str) {
    OF_THREAD.with_borrow(|log| {
        if let Some(log) = log {
            log.debug(kind, msg);
        }
    });
}

/// The same as a warning.
pub(crate) fn warn(kind: &'static str, msg: &str) {
    OF_THREAD.with_borrow(|log| {
        if let Some(log) = log {
            log.warning(kind, msg);
        }
    });
}

/// A sink that drops every line.
pub fn discard() -> LogSink {
    Arc::new(|_, _, _| {})
}
