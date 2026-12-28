//! Everything the Listastic app does that is not a window: the task model, iCalendar VTODO files, task stores,
//! smart lists and the quick-add parser. No UI, no D-Bus, no threads.

#![cfg_attr(not(test), warn(clippy::print_stderr, clippy::print_stdout))]

#[macro_use]
mod say;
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
pub mod smart;
pub mod store;
pub mod trash;

pub use change::{Change, Merged, Refused};
pub use extras::Extras;
pub use model::{Due, Priority, Task, new_uid};
pub use repeat::{Freq, Repeat};
pub use series::{Followed, Series, as_stored, is_entry, later_dates};
pub use store::{
    Caps, FileStore, LOCAL_ACCOUNT, ListId, MemoryStore, Renamed, StoreError, TaskList, TaskStore,
    stamped,
};

/// UTC time of day with milliseconds, for log lines.
pub fn clock() -> String {
    chrono::Utc::now().format("%H:%M:%S%.3f").to_string()
}
