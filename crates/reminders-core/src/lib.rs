//! Everything the Listastic app does that is not a window: the task model, iCalendar VTODO files, task stores,
//! smart lists and the quick-add parser. No UI, no D-Bus, no threads.

#![cfg_attr(not(test), warn(clippy::print_stderr, clippy::print_stdout))]

pub mod change;
pub mod colors;
pub mod due;
pub mod extras;
pub mod ical;
pub mod meaning;
pub mod migrate;
pub mod model;
pub mod outline;
pub mod plan;
pub mod quick;
pub mod quick_event;
pub mod repeat;
pub mod rhythm;
pub mod series;
pub mod settings;
pub mod shared;
pub mod smart;
pub mod store;
pub mod trash;
pub mod waiting;

pub use change::{Change, Merged, Refused};
pub use extras::Extras;
pub use model::{Due, Priority, Task, new_uid};
pub use repeat::{Freq, Repeat};
pub use series::{Followed, Series, as_stored, is_entry, later_dates};
pub use store::{
    Caps, FileStore, LOCAL_ACCOUNT, ListId, MemoryStore, Renamed, StoreError, TaskList, TaskStore,
    stamped,
};

static TROUBLE: std::sync::OnceLock<fn(&'static str, &'static str)> = std::sync::OnceLock::new();

/// Sets who is told, with a kind and a fixed sentence, of stored files that cannot be read. The program
/// passes it to its log.
pub fn on_trouble(told: fn(&'static str, &'static str)) {
    let _ = TROUBLE.set(told);
}

fn trouble(kind: &'static str, text: &'static str) {
    if let Some(told) = TROUBLE.get() {
        told(kind, text);
    }
}
