//! Listastic's answers to searches from elsewhere on the desktop, in a process without a window. The reminders are
//! Evolution Data Server's, held and kept current as the window's are. It only reads: nothing on this computer or in a
//! list is written, moved over or created, and the alert service is not started.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cosmic_ext_log::{debug, info, warning};
use reminders_core::{Task, TaskList, TaskStore};
use search_provider::{LIMIT, Meta, Source};

use crate::app::{search_hits, words};
use crate::eds_store::EdsStore;
use crate::fl;

pub const BUS_NAME: &str = "dev.kuiperbelt.Listastic.SearchProvider";
pub const OBJECT_PATH: &str = "/dev/kuiperbelt/Listastic/SearchProvider";
/// The process ends after this long without a question.
const IDLE: Duration = Duration::from_secs(180);
/// How long the first question waits for lists that have not answered.
const FIRST_READ: Duration = Duration::from_secs(3);

/// The id of a reminder in results. The list is part of it, as two lists can hold the same UID.
pub fn result_id(list: &str, uid: &str) -> String {
    search_provider::result_id(&[list, uid])
}

/// The store, once a question has needed it. Shared with [`run`], so that it is dropped outside the async runtime: the
/// blocking bus connection it holds cannot be closed inside one.
type Opened = Arc<Mutex<Option<EdsStore>>>;

/// Where a private bus stands in for the session's, for tests.
pub struct Reminders {
    bus: Option<String>,
    extras: std::path::PathBuf,
    store: Opened,
}

impl Reminders {
    pub fn new(bus: Option<String>, extras: std::path::PathBuf) -> Reminders {
        Reminders {
            bus,
            extras,
            store: Arc::default(),
        }
    }

    /// Every list and reminder as they are now. Empty while Evolution Data Server cannot be reached.
    fn read(&mut self) -> (Vec<TaskList>, Vec<Task>) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if store.is_none() {
            // The calls of the opening block, which the runtime's own thread must not do.
            *store = std::thread::scope(|s| {
                s.spawn(|| open(self.bus.as_deref(), &self.extras))
                    .join()
                    .ok()
                    .flatten()
            });
        }
        store
            .as_ref()
            .map_or_else(Default::default, |s| (s.lists(), s.all_tasks()))
    }
}

/// Opens the store and gives the lists a moment to answer.
fn open(bus: Option<&str>, extras: &std::path::Path) -> Option<EdsStore> {
    let started = Instant::now();
    let Ok(store) = EdsStore::open_to_read(bus, extras) else {
        warning!("eds-unavailable", "Evolution Data Server is not available");
        return None;
    };
    let waiting = |s: &EdsStore| {
        let failed = s.unread();
        s.stale().iter().any(|l| !failed.contains(l))
    };
    while waiting(&store) && started.elapsed() < FIRST_READ {
        std::thread::sleep(Duration::from_millis(2));
    }
    info!(
        "search-read",
        "{} reminders read in {} ms",
        store.all_tasks().len(),
        started.elapsed().as_millis()
    );
    Some(store)
}

/// The list's name and, where there is one, the due date.
fn description(t: &Task, lists: &[TaskList]) -> String {
    let list = lists
        .iter()
        .find(|l| l.id == t.list)
        .map_or("", |l| l.name.as_str());
    match t.due {
        Some(due) => {
            let h24 = eds_calendar::clock::from_env();
            let due = crate::fmt::due_text(due, crate::now(), h24);
            fl!("search-description", list = list, due = due)
        }
        None => list.to_string(),
    }
}

impl Source for Reminders {
    fn search(&mut self, terms: &[String]) -> Vec<String> {
        let words = words(&terms.join(" "));
        if words.is_empty() {
            return Vec::new();
        }
        let (_, tasks) = self.read();
        let started = Instant::now();
        // A result list elsewhere cannot show that a reminder is finished or canceled.
        let ids: Vec<String> = search_hits(&tasks, &words)
            .into_iter()
            .filter(|&i| tasks[i].is_open())
            .take(LIMIT)
            .map(|i| result_id(&tasks[i].list, &tasks[i].uid))
            .collect();
        debug!(
            "search",
            "{} results in {} ms",
            ids.len(),
            started.elapsed().as_millis()
        );
        ids
    }

    fn metas(&mut self, ids: &[String]) -> Vec<Meta> {
        let (lists, tasks) = self.read();
        let mut found: Vec<Option<Meta>> = vec![None; ids.len()];
        for t in &tasks {
            let id = result_id(&t.list, &t.uid);
            if let Some(at) = ids.iter().position(|wanted| *wanted == id) {
                found[at] = Some(Meta {
                    id,
                    name: t.title.clone(),
                    description: description(t, &lists),
                    path: None,
                });
            }
        }
        found.into_iter().flatten().collect()
    }

    fn activate(&mut self, id: &str) {
        start_window(&["open-reminder", id]);
    }

    fn launch(&mut self, terms: &[String]) {
        let mut args = vec!["search"];
        args.extend(terms.iter().map(String::as_str));
        start_window(&args);
    }
}

/// A second start of the app: it hands the words to the window that is open, or opens one.
fn start_window(args: &[&str]) {
    let started = std::env::current_exe()
        .and_then(|exe| search_provider::start_app(exe.as_os_str(), args, crate::APP_NAME));
    if started.is_err() {
        warning!("window-not-started", "The window could not be started");
    }
}

/// Answers until it has been idle for a while. Returns the exit code.
pub fn run() -> i32 {
    crate::fl::init();
    let source = Reminders::new(None, crate::app::extras_path());
    let store = source.store.clone();
    let served = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(zbus::Error::from)
        .and_then(|rt| rt.block_on(search_provider::serve(BUS_NAME, OBJECT_PATH, source, IDLE)));
    drop(store);
    match served {
        Ok(()) => 0,
        Err(_) => {
            warning!(
                "search-not-served",
                "Searches cannot be answered on the bus"
            );
            1
        }
    }
}
