//! The copy on disk of the lists last shown, so a start has something to draw before EDS answers: every list
//! with its open tasks. What is shown from it takes no changes. A copy that cannot be used is as good as
//! none, and alerts never read it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use eds_calendar::{RawTodo, Source, cache};
use reminders_core::{as_stored, ical};
use serde::{Deserialize, Serialize};

use super::{Mirror, lock, parse_tasks};
use crate::app::log;
use crate::worker::Snapshot;

/// Changes with what the file holds; a copy of another number is ignored.
const FORMAT: u32 = 1;
const NAME: &str = "shown.json";
/// How long the lists must have been quiet before the copy is written.
const SETTLE: Duration = Duration::from_millis(500);
/// An unchanged copy is written again after this long, so the lists in it do not age out.
const REWRITE_SECS: i64 = 24 * 60 * 60;

/// What the file holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    format: u32,
    sources: Vec<Source>,
    lists: Vec<KeptList>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct KeptList {
    uid: String,
    writable: bool,
    /// When the tasks were read from EDS, in seconds since 1970.
    read: i64,
    todos: Vec<RawTodo>,
}

/// The copy in `dir`, if there is one of this format. Lists read longer ago than a copy is worth showing are
/// left out of it.
pub fn load_copy(dir: &Path, now: i64) -> Option<Kept> {
    let bytes = fs::read(dir.join(NAME)).ok()?;
    let mut kept: Kept = serde_json::from_slice(&bytes).ok()?;
    if kept.format != FORMAT {
        return None;
    }
    kept.lists.retain(|l| cache::fresh(l.read, now));
    (!kept.lists.is_empty()).then_some(kept)
}

fn save(dir: &Path, kept: &Kept) -> std::io::Result<()> {
    cache::write_private(dir, NAME, &serde_json::to_vec(kept)?)
}

impl Kept {
    /// What the window shows of the copy before the store is open.
    pub fn preview(&self, extras_path: &Path) -> Snapshot {
        let mut m = Mirror {
            extras_path: extras_path.to_path_buf(),
            ..Mirror::default()
        };
        m.reload_extras();
        m.restore(self.clone());
        m.set_sources(self.sources.clone());
        Snapshot {
            tasks: m
                .lists
                .iter()
                .flat_map(|l| m.tasks.get(&l.id).into_iter().flatten().cloned())
                .collect(),
            stale: m.stale.iter().cloned().collect(),
            accounts: m
                .sources
                .iter()
                .filter(|s| !s.account_uid.is_empty())
                .map(|s| (s.uid.clone(), s.account_uid.clone()))
                .collect(),
            lists: m.lists,
            unread: Vec::new(),
            renamed: Vec::new(),
        }
    }
}

impl Mirror {
    /// Fills an empty mirror with the copy. Its lists are stale; the registry's sources, set after, drop the
    /// ones that are gone.
    pub(super) fn restore(&mut self, kept: Kept) {
        for l in kept.lists {
            let Some(source) = kept.sources.iter().find(|s| s.uid == l.uid) else {
                continue;
            };
            self.writable.insert(l.uid.clone(), l.writable);
            let caps = self.list_of(source).caps;
            let (mut tasks, _) = parse_tasks(&l.uid, &l.todos, &caps, &self.extras);
            // The series show with the copy; how far they got is kept only from a read of the list.
            self.extras.show(&l.uid, &mut tasks, &chrono::Local);
            tasks.sort_by(|a, b| a.uid.cmp(&b.uid));
            self.tasks.insert(l.uid.clone(), tasks);
            self.read_at.insert(l.uid.clone(), l.read);
            self.stale.insert(l.uid);
        }
    }

    /// The copy to keep: each list that has ever been read, with its open tasks.
    pub(super) fn kept(&self) -> Kept {
        let lists = self
            .sources
            .iter()
            .filter_map(|s| {
                let read = *self.read_at.get(&s.uid)?;
                let todos = self
                    .tasks
                    .get(&s.uid)?
                    .iter()
                    .filter(|t| !t.done)
                    .filter_map(as_stored)
                    .map(|t| RawTodo {
                        uid: t.uid.clone(),
                        ics: ical::write_todo(&t),
                    })
                    .collect();
                Some(KeptList {
                    uid: s.uid.clone(),
                    writable: self.writable.get(&s.uid).copied().unwrap_or(true),
                    read,
                    todos,
                })
            })
            .collect();
        Kept {
            format: FORMAT,
            sources: self.sources.clone(),
            lists,
        }
    }
}

/// Whether writing `now` over `before` would change nothing worth a write.
fn same(before: &Kept, now: &Kept) -> bool {
    before.sources == now.sources
        && before.lists.len() == now.lists.len()
        && before.lists.iter().zip(&now.lists).all(|(a, b)| {
            a.uid == b.uid
                && a.writable == b.writable
                && a.todos == b.todos
                && b.read - a.read < REWRITE_SECS
        })
}

/// Says that the mirror may have something new to keep.
#[derive(Clone)]
pub(super) struct Ping(mpsc::SyncSender<()>);

impl Ping {
    pub fn send(&self) {
        let _ = self.0.try_send(());
    }
}

/// Writes the copy on a thread of its own, once the mirror has been quiet. It ends with the store.
pub(super) struct Saver(Ping);

impl Saver {
    pub fn start(mirror: &Arc<Mutex<Mirror>>, dir: PathBuf) -> Saver {
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let mirror: Weak<Mutex<Mirror>> = Arc::downgrade(mirror);
        std::thread::spawn(move || {
            let mut written: Option<Kept> = None;
            while rx.recv().is_ok() {
                while rx.recv_timeout(SETTLE).is_ok() {}
                let Some(mirror) = mirror.upgrade() else {
                    break;
                };
                let kept = lock(&mirror).kept();
                drop(mirror);
                if written.as_ref().is_some_and(|w| same(w, &kept)) {
                    continue;
                }
                let started = Instant::now();
                match save(&dir, &kept) {
                    Ok(()) => {
                        let tasks: usize = kept.lists.iter().map(|l| l.todos.len()).sum();
                        log(&format!(
                            "copy saved: {} lists, {tasks} tasks, {} ms",
                            kept.lists.len(),
                            started.elapsed().as_millis()
                        ));
                        written = Some(kept);
                    }
                    Err(e) => log(&format!("copy not saved: {}", e.kind())),
                }
            }
        });
        Saver(Ping(tx))
    }

    pub fn ping(&self) -> Ping {
        self.0.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use eds_calendar::{Kind, TaskRead};

    use super::*;

    fn source(uid: &str) -> Source {
        Source {
            uid: uid.into(),
            name: uid.to_uppercase(),
            kind: Kind::TaskList,
            color: Some("#e66100".into()),
            enabled: true,
            account: "river@example.test".into(),
            account_uid: "acct".into(),
            provider: "google".into(),
            status: String::new(),
            needs_sign_in: false,
            backend: "caldav".into(),
            order: 1,
        }
    }

    fn todo(uid: &str, more: &str) -> RawTodo {
        RawTodo {
            uid: uid.into(),
            ics: format!("BEGIN:VTODO\r\nUID:{uid}\r\nSUMMARY:{uid}\r\n{more}END:VTODO\r\n"),
        }
    }

    fn read(
        uid: &str,
        todos: Vec<RawTodo>,
    ) -> (String, std::result::Result<TaskRead, eds_calendar::Error>) {
        let read = TaskRead {
            todos,
            writable: true,
        };
        (uid.to_string(), Ok(read))
    }

    /// Lists `a`, read with an open and a finished task, `b`, read with one, and `c`, never read.
    fn filled() -> Mirror {
        let mut m = Mirror::default();
        m.set_sources(vec![source("a"), source("b"), source("c")]);
        m.set_tasks(vec![
            read(
                "a",
                vec![
                    todo("milk", "DUE;VALUE=DATE:20270305\r\n"),
                    todo("done", "STATUS:COMPLETED\r\n"),
                ],
            ),
            read("b", vec![todo("post", "")]),
        ]);
        m
    }

    fn shown(s: &Snapshot) -> Vec<(&str, &str)> {
        s.tasks
            .iter()
            .map(|t| (t.list.as_str(), t.title.as_str()))
            .collect()
    }

    #[test]
    fn a_copy_written_and_read_back_shows_every_list_with_its_open_tasks_all_stale() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        save(&cache, &filled().kept()).unwrap();
        let mode = fs::metadata(cache.join("shown.json"))
            .unwrap()
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        let kept = load_copy(&cache, cache::now()).unwrap();
        let s = kept.preview(&dir.path().join("extras.txt"));
        let names: Vec<&str> = s.lists.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
        assert_eq!(shown(&s), [("a", "milk"), ("b", "post")]);
        assert_eq!(s.stale, ["a", "b", "c"]);
        assert_eq!(s.tasks[0].due.unwrap().date().to_string(), "2027-03-05");
        assert!(s.lists[0].caps.writable);
        assert_eq!(s.accounts["a"], "acct");
    }

    #[test]
    fn each_list_replaces_its_copy_as_it_answers_and_a_gone_list_leaves() {
        let mut m = Mirror::default();
        m.restore(filled().kept());
        // The registry no longer has b, and has a new list d.
        m.set_sources(vec![source("a"), source("c"), source("d")]);
        assert!(!m.tasks.contains_key("b"));
        assert_eq!(m.tasks["a"][0].title, "milk");
        assert_eq!(m.stale.iter().collect::<Vec<_>>(), ["a", "c", "d"]);
        m.set_tasks(vec![read("a", vec![todo("bread", "")])]);
        assert_eq!(m.tasks["a"][0].title, "bread");
        assert_eq!(m.tasks["a"].len(), 1);
        assert_eq!(m.stale.iter().collect::<Vec<_>>(), ["c", "d"]);
    }

    #[test]
    fn a_missing_broken_other_format_or_old_copy_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        assert!(load_copy(dir, 0).is_none());
        fs::write(dir.join("shown.json"), b"{\"format\":1,").unwrap();
        assert!(load_copy(dir, 0).is_none());
        let mut kept = filled().kept();
        kept.lists[0].read = 1000;
        kept.lists[1].read = 5000;
        save(dir, &kept).unwrap();
        let lists = |now| load_copy(dir, now).map(|k| k.lists.len());
        assert_eq!(lists(1000 + cache::MAX_AGE_SECS), Some(2));
        assert_eq!(lists(1001 + cache::MAX_AGE_SECS), Some(1), "a is too old");
        assert_eq!(lists(5001 + cache::MAX_AGE_SECS), None);
        kept.format += 1;
        save(dir, &kept).unwrap();
        assert!(load_copy(dir, 1000).is_none());
    }

    #[test]
    fn an_unchanged_copy_is_written_again_only_after_a_day() {
        let kept = filled().kept();
        let later = |secs| {
            let mut k = kept.clone();
            k.lists.iter_mut().for_each(|l| l.read += secs);
            k
        };
        assert!(same(&kept, &later(86_399)));
        assert!(!same(&kept, &later(86_400)));
        let mut changed = kept.clone();
        changed.lists[1].todos.clear();
        assert!(!same(&kept, &changed));
    }

    #[test]
    fn the_copy_holds_no_series_task_and_shows_its_entry_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let extras_path = dir.path().join("extras.txt");
        let mut google = source("g");
        google.backend = "gtasks".into();
        let mut m = Mirror {
            extras_path: extras_path.clone(),
            ..Mirror::default()
        };
        m.set_sources(vec![google]);
        m.change_extras(|x| {
            let mut bins = reminders_core::Task::new("Bins");
            bins.uid = "seed".into();
            bins.list = "g".into();
            bins.repeat = Some(reminders_core::Repeat::from_rrule("FREQ=WEEKLY"));
            x.strip(&bins, &reminders_core::Caps::DATE_ONLY);
        })
        .unwrap();
        // An open copy, which carries the series' repeat while shown.
        m.set_tasks(vec![read(
            "g",
            vec![RawTodo {
                uid: "copy".into(),
                ics: "BEGIN:VTODO\r\nUID:copy\r\nSUMMARY:Bins\r\nDUE;VALUE=DATE:20270301\r\nEND:VTODO\r\n"
                    .into(),
            }],
        )]);
        assert!(m.tasks["g"][0].repeat.is_some());
        let kept = m.kept();
        assert_eq!(kept.lists[0].todos.len(), 1);
        assert!(!kept.lists[0].todos[0].ics.contains("RRULE"));
        // Without the copy the entry shows, and it is not kept either.
        m.set_tasks(vec![read("g", Vec::new())]);
        assert_eq!(m.tasks["g"].len(), 1);
        let kept = m.kept();
        assert!(kept.lists[0].todos.is_empty(), "{:?}", kept.lists[0].todos);
        let s = kept.preview(&extras_path);
        assert_eq!(shown(&s), [("g", "Bins")]);
        assert!(reminders_core::is_entry(&s.tasks[0].uid));
    }
}
