//! Choosing and opening the task store, and the subscription that reports changes to it.

use cosmic_ext_log::{error, warning};
use std::sync::Mutex;

use crate::worker::{SlowStore, Snapshot};
use chrono::NaiveDateTime;
use cosmic::iced::Subscription;
use cosmic::iced::futures::stream;
use reminders_core::{FileStore, TaskStore};

use super::{Flags, Message};
use crate::eds_store::{EdsStore, Kept, load_copy};
use crate::fl;

/// The channel the open store reports changes on; taken by the subscription when it starts.
static CHANGES: Mutex<Option<async_channel::Receiver<()>>> = Mutex::new(None);

/// Where this computer keeps what EDS lists cannot store, next to the folder of local lists.
pub fn extras_path() -> std::path::PathBuf {
    let named = std::env::var_os("LISTASTIC_DATA_DIR").is_some();
    extras_beside(&crate::data_dir(), named)
}

/// Calendar and the alert service of every release read the file in the folder of the earlier ID, so it does not
/// move with the app's. Lists in a folder named by `LISTASTIC_DATA_DIR` have it beside them.
fn extras_beside(lists: &std::path::Path, named: bool) -> std::path::PathBuf {
    let folder = match lists.ancestors().nth(2) {
        Some(data_home) if !named => data_home.join(eds_calendar::alerts::EXTRAS_DIR),
        _ => lists.parent().unwrap_or(lists).to_path_buf(),
    };
    folder.join("eds-extras.txt")
}

/// Where the copy of what the window last showed is kept.
fn copy_dir() -> Option<std::path::PathBuf> {
    eds_calendar::cache::dir(crate::APP_ID)
}

/// What the window shows while the store is being opened: the copy of what it showed last.
pub fn copied() -> Option<(Kept, Snapshot)> {
    let kept = load_copy(&copy_dir()?, eds_calendar::cache::now())?;
    let preview = kept.preview(&extras_path());
    Some((kept, preview))
}

/// Whether the window's lists come from Evolution Data Server, which is opened off the window's thread. The
/// demo and the files are there at once.
pub fn waits_for_eds(flags: &Flags) -> bool {
    !flags.demo && !flags.files
}

/// The window's store: the demo lists, the lists as files (`--files`), or Evolution Data Server, whose lists
/// are read after this returns. When EDS cannot be reached the lists are files, so the window still works.
pub fn open_store(flags: &Flags, now: NaiveDateTime, kept: Option<Kept>) -> Opened {
    match open_with(flags, now, Want::Window(kept)) {
        Ok(opened) => opened,
        Err(e) => {
            error!("store-failed", "The reminders could not be opened: {e}");
            std::process::exit(1);
        }
    }
}

/// Like `open_store`, but a reachable EDS is required: a command line add must not save somewhere the
/// window never shows. `--files` and `--demo` still choose their own stores.
pub fn open_store_strict(flags: &Flags, now: NaiveDateTime) -> Result<Opened, String> {
    open_with(flags, now, Want::Read)
}

enum Want {
    /// EDS, or the files when it cannot be reached; EDS lists are read after.
    Window(Option<Kept>),
    /// EDS with every list read, or an error.
    Read,
}

fn open_with(flags: &Flags, now: NaiveDateTime, want: Want) -> Result<Opened, String> {
    let (store, eds) = open_inner(flags, now, want)?;
    let store: Box<dyn TaskStore + Send> = match (flags.slow_store_ms, flags.fail_store) {
        (None, false) => store,
        (ms, fail) => Box::new(SlowStore {
            inner: store,
            delay: std::time::Duration::from_millis(ms.unwrap_or(0)),
            fail,
        }),
    };
    Ok(Opened { store, eds })
}

pub struct Opened {
    pub store: Box<dyn TaskStore + Send>,
    /// The store is Evolution Data Server.
    pub eds: bool,
}

type Chosen = (Box<dyn TaskStore + Send>, bool);

fn open_inner(flags: &Flags, now: NaiveDateTime, want: Want) -> Result<Chosen, String> {
    if flags.demo {
        return Ok((Box::new(crate::demo::store(now)), false));
    }
    if !flags.files {
        let fall_back = matches!(want, Want::Window(_));
        let opened = match want {
            Want::Window(kept) => EdsStore::open_window(None, &extras_path(), kept, copy_dir()),
            Want::Read => EdsStore::open(&extras_path()),
        };
        match opened {
            Ok(store) => {
                *CHANGES.lock().unwrap_or_else(|e| e.into_inner()) = Some(store.changes());
                return Ok((Box::new(store), true));
            }
            Err(e) if fall_back => warning!(
                "eds-unavailable",
                "Evolution Data Server is not available, the lists are files: {e}"
            ),
            Err(_) => return Err("Evolution Data Server is not available".into()),
        }
    }
    let dir = crate::data_dir();
    let mut store =
        FileStore::open(&dir).map_err(|e| format!("the data folder could not be opened: {e}"))?;
    if store.lists().is_empty() {
        let _ = store.create_list(&fl!("default-list"), Some("#4fc9d8"));
    }
    Ok((Box::new(store), false))
}

/// One `StoreChanged` each time the store's copy changed. Never fires for the other stores.
pub fn changes() -> Subscription<Message> {
    Subscription::run_with(5u8, |_| {
        let rx = CHANGES.lock().unwrap_or_else(|e| e.into_inner()).take();
        stream::unfold(rx, |rx| async move {
            match rx {
                Some(r) => {
                    r.recv().await.ok()?;
                    Some((Message::StoreChanged, Some(r)))
                }
                None => std::future::pending().await,
            }
        })
    })
}

#[cfg(test)]
mod extras_tests {
    #[test]
    fn the_kept_fields_stay_where_every_release_reads_them() {
        let lists = std::path::Path::new("/data/dev.kuiperbelt.Listastic/lists");
        assert_eq!(
            super::extras_beside(lists, false),
            std::path::Path::new(
                "/data/io.github.prestonbrown.cosmic_ext_listastic/eds-extras.txt"
            )
        );
        assert_eq!(
            super::extras_beside(std::path::Path::new("/made-up/lists"), true),
            std::path::Path::new("/made-up/eds-extras.txt")
        );
    }
}
