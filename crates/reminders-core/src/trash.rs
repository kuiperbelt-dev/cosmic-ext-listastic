//! Recently deleted: what the app deleted, with everything needed to bring it back whole, in one file in its data
//! folder. An entry is one reminder with its subtasks, and it stays [`KEPT_DAYS`] days.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::model::{Task, new_uid};
use crate::store::{TaskStore, replace_private};

/// How long an entry is kept.
pub const KEPT_DAYS: i64 = 30;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub deleted: DateTime<Utc>,
    /// The list it was deleted from, and that list's name then.
    pub list: String,
    pub list_name: String,
    /// The reminder first, then its subtasks.
    pub tasks: Vec<Task>,
    /// The single dates of a repeating reminder that were changed by themselves, by UID.
    #[serde(default)]
    pub dates: BTreeMap<String, Vec<String>>,
}

#[derive(Default, PartialEq, Serialize, Deserialize)]
struct File {
    entries: Vec<Entry>,
}

/// One entry for each reminder of `deleted` whose parent is not among them. One with no title and no notes anywhere
/// was never a reminder.
pub fn entries_of(
    deleted: &[Task],
    list_name: impl Fn(&str) -> String,
    now: DateTime<Utc>,
) -> Vec<Entry> {
    let inside = |t: &Task| {
        (t.parent.as_ref()).is_some_and(|p| deleted.iter().any(|d| &d.uid == p && d.list == t.list))
    };
    deleted
        .iter()
        .filter(|t| !inside(t))
        .map(|top| {
            let mut tasks = vec![top.clone()];
            let mut at = 0;
            while at < tasks.len() {
                let parent = tasks[at].uid.clone();
                for kid in deleted {
                    if kid.list == top.list
                        && kid.parent.as_ref() == Some(&parent)
                        && !tasks.iter().any(|t| t.uid == kid.uid)
                    {
                        tasks.push(kid.clone());
                    }
                }
                at += 1;
            }
            Entry {
                id: new_uid(),
                deleted: now,
                list: top.list.clone(),
                list_name: list_name(&top.list),
                tasks,
                dates: BTreeMap::new(),
            }
        })
        .filter(|e| {
            (e.tasks.iter()).any(|t| !t.title.trim().is_empty() || !t.notes.trim().is_empty())
        })
        .collect()
}

/// The file and what it holds. Clones share it, so the window and its store thread see the same.
#[derive(Clone, Default)]
pub struct Trash {
    /// `None` keeps the entries in memory only.
    path: Option<PathBuf>,
    held: Arc<Mutex<Vec<Entry>>>,
}

impl Trash {
    /// Reads the file and drops the entries that are too old. A file that cannot be read now is left as it is.
    pub fn open(path: Option<PathBuf>, now: DateTime<Utc>) -> (Trash, io::Result<()>) {
        let trash = Trash {
            path,
            held: Arc::default(),
        };
        let oldest = now - Duration::days(KEPT_DAYS);
        let read = trash.update(|all| all.retain(|e| e.deleted > oldest));
        (trash, read)
    }

    /// Newest first.
    pub fn entries(&self) -> Vec<Entry> {
        let mut all = self.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        all.reverse();
        all
    }

    /// Applies `change` to what the file holds now and writes the result. On an error nothing changed.
    pub fn update(&self, change: impl FnOnce(&mut Vec<Entry>)) -> io::Result<()> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let Some(path) = &self.path else {
            change(&mut held);
            return Ok(());
        };
        let folder = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)?;
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut all = read(path)?;
        let was = all.entries.clone();
        change(&mut all.entries);
        if all.entries != was {
            let text = serde_json::to_string(&all).map_err(io::Error::other)?;
            replace_private(path, &text)?;
        }
        *held = all.entries;
        Ok(())
    }

    /// Adds `new`, taking the reminders in them out of older entries. Returns the new entries' ids.
    pub fn add(&self, new: Vec<Entry>) -> io::Result<Vec<String>> {
        let ids: Vec<String> = new.iter().map(|e| e.id.clone()).collect();
        if new.is_empty() {
            return Ok(ids);
        }
        self.update(|all| {
            for e in &new {
                let uids: Vec<&str> = e.tasks.iter().map(|t| t.uid.as_str()).collect();
                for old in all.iter_mut().filter(|o| o.list == e.list) {
                    old.tasks.retain(|t| !uids.contains(&t.uid.as_str()));
                }
            }
            all.retain(|e| !e.tasks.is_empty());
            all.extend(new);
        })?;
        Ok(ids)
    }

    /// Takes the reminders `uids` out of the entries `ids`; an entry with none left goes.
    pub fn take(&self, ids: &[String], uids: &[String]) -> io::Result<()> {
        if ids.is_empty() || uids.is_empty() {
            return Ok(());
        }
        self.update(|all| {
            for e in all.iter_mut().filter(|e| ids.contains(&e.id)) {
                e.tasks.retain(|t| !uids.contains(&t.uid));
            }
            all.retain(|e| !e.tasks.is_empty());
        })
    }

    /// The ids of the entries that hold any of `uids`.
    pub fn holding(&self, uids: &[String]) -> Vec<String> {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.iter()
            .filter(|e| e.tasks.iter().any(|t| uids.contains(&t.uid)))
            .map(|e| e.id.clone())
            .collect()
    }

    /// Records the changed dates of `task` in the entries `ids`, as `store` holds them before the delete.
    pub fn keep_dates(&self, ids: &[String], uid: &str, dates: Vec<String>) -> io::Result<()> {
        if dates.is_empty() {
            return Ok(());
        }
        self.update(|all| {
            for e in all.iter_mut().filter(|e| ids.contains(&e.id)) {
                if e.tasks.iter().any(|t| t.uid == uid) {
                    e.dates.insert(uid.to_string(), dates.clone());
                }
            }
        })
    }

    /// Takes out of the entries `ids` those of `uids` that `store` holds in `list`: they were not deleted.
    pub fn not_deleted(
        &self,
        store: &dyn TaskStore,
        ids: &[String],
        list: &str,
        uids: &[String],
    ) -> io::Result<()> {
        let there = store.tasks(list).unwrap_or_default();
        let still: Vec<String> = (uids.iter())
            .filter(|u| there.iter().any(|t| &&t.uid == u))
            .cloned()
            .collect();
        self.take(ids, &still)
    }
}

/// What the file holds; nothing when there is none. One that does not read as this file is moved aside, under a
/// name that is free, and never written over.
fn read(path: &Path) -> io::Result<File> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(File::default()),
        Err(e) => return Err(e),
    };
    if let Ok(file) = serde_json::from_slice(&bytes) {
        return Ok(file);
    }
    let aside = (1..)
        .map(|n| path.with_extension(format!("unreadable-{n}")))
        .find(|p| !p.exists())
        .expect("a free name");
    std::fs::rename(path, aside)?;
    crate::trouble(
        "trash-set-aside",
        "The list of deleted reminders could not be read and was set aside",
    );
    Ok(File::default())
}
