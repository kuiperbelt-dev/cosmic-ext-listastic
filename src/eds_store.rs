//! The task lists of Evolution Data Server as a [`TaskStore`].
//!
//! The window reads a copy of every list kept in memory (`Mirror`). A thread fills it from EDS: once at
//! start, again when the registry or a task list changes (by this program or any other), and the window
//! is told on a channel. Writes go to EDS directly and update the copy at once.
//!
//! What a list cannot store (time on Google Tasks, priority on Microsoft To Do, flags and sections on
//! both) is kept in a file on this computer, keyed by the task's UID (`Extras`). Calendar writes the same file.
//!
//! The window does not wait for the lists: each is filled in as it answers, and until then holds what `copy`
//! kept of it.

use cosmic_ext_log::{debug, error, info, warning};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use chrono::Local;
use eds_calendar::{
    Client, Config, Handle, Kind, RawTodo, Reply, Request, Requester, Source, TASK_CHANGED,
    TASK_GONE, TaskRead, cache,
};
use reminders_core::change::{Change, is_still};
use reminders_core::extras::Stamp;
use reminders_core::ical;
use reminders_core::store::{
    CHANGED, CHANGED_DATES, GONE, LOCAL_ACCOUNT, Result, StoreError, check_writable, stamped,
};
use reminders_core::waiting;
use reminders_core::{Caps, Extras, ListId, Renamed, Task, TaskList, TaskStore, is_entry};

mod copy;

pub use copy::{Kept, load_copy};

/// The limit for each write to EDS.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// The limit for each call that reads. EDS answers for a list it has not held before only once all of it has come
/// from the server, a page at a time; its own programs wait as long.
const READ_TIMEOUT: Duration = Duration::from_secs(3 * 60);

/// EDS's code for a new task whose UID the list has already.
const EXISTS: &str = "e_2dcal_2dclient_2derror_2dquark.Code4";

fn error(what: &str, e: eds_calendar::Error) -> StoreError {
    debug!("eds-call-failed", "{what} failed: {e}");
    match e.0.as_str() {
        TASK_CHANGED => return StoreError(CHANGED.into()),
        TASK_GONE => return StoreError(GONE.into()),
        _ => {}
    }
    StoreError(format!("{what}: {e}"))
}

/// Whether this is one date of a repeating task that was changed by itself, not the series.
fn is_changed_date(t: &Task) -> bool {
    t.extra_props.iter().any(|p| p.name == "RECURRENCE-ID")
}

/// The tasks of one list read from EDS, with what this computer kept for them put back. Sorted by UID.
/// Returns the tasks and how many texts could not be read.
fn parse_tasks(
    source: &str,
    todos: &[RawTodo],
    caps: &Caps,
    extras: &Extras,
) -> (Vec<Task>, usize) {
    let mut bad = 0;
    let mut tasks: Vec<Task> = todos
        .iter()
        .filter_map(|r| match ical::parse_todo(&r.ics) {
            // A moved or changed single occurrence of a repeating task belongs to its series: the row is
            // the series, and the occurrence is left as EDS keeps it.
            Ok(t) if is_changed_date(&t) => None,
            Ok(mut t) => {
                t.list = source.to_string();
                if t.uid.is_empty() {
                    t.uid = r.uid.clone();
                }
                extras.apply(&mut t, caps);
                Some(t)
            }
            Err(_) => {
                bad += 1;
                None
            }
        })
        .collect();
    tasks.sort_by(|a, b| a.uid.cmp(&b.uid));
    (tasks, bad)
}

/// What the list keeps. A test names the lists to treat as Google's in `LISTASTIC_DATE_ONLY`, by source UID and
/// separated by commas, as no private server stands in for Google.
pub(crate) fn caps_of(source: &Source, writable: bool) -> Caps {
    let test = std::env::var("LISTASTIC_DATE_ONLY").unwrap_or_default();
    if test.split(',').any(|uid| uid == source.uid) {
        let caps = Caps::DATE_ONLY;
        return if writable { caps } else { caps.read_only() };
    }
    Caps::for_backend(&source.backend, writable)
}

/// Whether a list keeps a single date of a repeating task that differs from its series. Google's keeps no repeat,
/// and Microsoft To Do has no such dates.
fn keeps_dates(source: &Source, caps: &Caps) -> bool {
    caps.repeat && source.backend != "microsoft365"
}

/// Says once that the program could not write what it keeps while reading or following a list.
fn save_failed(e: &std::io::Error) {
    static TOLD: Once = Once::new();
    TOLD.call_once(|| {
        error!(
            "save-failed",
            "The fields kept here could not be saved: {:?}",
            e.kind()
        );
    });
}

/// A list's source UID and what reading it gave.
type ReadList = (String, std::result::Result<TaskRead, eds_calendar::Error>);

#[derive(Default)]
struct Mirror {
    /// The enabled task lists, in sidebar order.
    sources: Vec<Source>,
    lists: Vec<TaskList>,
    tasks: BTreeMap<ListId, Vec<Task>>,
    /// Whether EDS lets each list be changed, by source UID.
    writable: HashMap<String, bool>,
    /// The lists whose last read failed, by source UID; they keep what they showed before.
    failed: BTreeSet<String>,
    /// What the file at `extras_path` held when last read or written.
    extras: Extras,
    extras_path: PathBuf,
    /// Series are shown and how far they got is not written down.
    read_only: bool,
    /// The tasks whose server gave them another UID than the one the window saved them with.
    renamed: Vec<Renamed>,
    /// The lists not read since the program started, by source UID.
    stale: BTreeSet<String>,
    /// When each list's tasks were read from EDS, in seconds since 1970. A list never read has none.
    read_at: HashMap<String, i64>,
    /// When each list was last written to, so a read that began before that is not taken for newer.
    wrote_at: HashMap<String, Instant>,
}

impl Mirror {
    fn list_of(&self, source: &Source) -> TaskList {
        let writable = self.writable.get(&source.uid).copied().unwrap_or(true);
        TaskList {
            id: source.uid.clone(),
            name: source.name.clone(),
            color: source.color.clone(),
            account: if source.account.is_empty() {
                LOCAL_ACCOUNT.to_string()
            } else {
                source.account.clone()
            },
            caps: caps_of(source, writable),
            sections: self.extras.sections(&source.uid),
        }
    }

    fn rebuild_lists(&mut self) -> bool {
        let lists: Vec<TaskList> = self.sources.iter().map(|s| self.list_of(s)).collect();
        let changed = lists != self.lists;
        self.lists = lists;
        changed
    }

    /// Takes the registry's sources. Returns whether the lists the window shows changed.
    fn set_sources(&mut self, all: Vec<Source>) -> bool {
        self.sources = all
            .into_iter()
            .filter(|s| s.kind == Kind::TaskList && s.enabled)
            .collect();
        let known: Vec<&str> = self.sources.iter().map(|s| s.uid.as_str()).collect();
        self.tasks.retain(|id, _| known.contains(&id.as_str()));
        self.stale.retain(|id| known.contains(&id.as_str()));
        self.failed.retain(|id| known.contains(&id.as_str()));
        self.read_at.retain(|id, _| known.contains(&id.as_str()));
        for s in &self.sources {
            if !self.tasks.contains_key(&s.uid) {
                self.tasks.insert(s.uid.clone(), Vec::new());
                self.stale.insert(s.uid.clone());
            }
        }
        self.rebuild_lists()
    }

    /// Takes freshly read lists. Returns whether anything the window shows changed.
    fn set_tasks(&mut self, read: Vec<ReadList>) -> bool {
        let mut changed = false;
        let mut bad = 0;
        for (uid, r) in read {
            let r = match r {
                Ok(r) => {
                    if self.failed.remove(&uid) {
                        changed = true;
                        if self.failed.is_empty() {
                            info!("read-recovered", "All task lists are read again");
                        }
                    }
                    r
                }
                Err(e) => {
                    let first = self.failed.is_empty();
                    if self.failed.insert(uid) {
                        changed = true;
                        if first {
                            warning!("read-failed", "A task list could not be read: {e}");
                        }
                    }
                    continue;
                }
            };
            if self.writable.insert(uid.clone(), r.writable) != Some(r.writable) {
                changed |= self.rebuild_lists();
            }
            let Some(caps) = self.lists.iter().find(|l| l.id == uid).map(|l| l.caps) else {
                continue;
            };
            let (mut tasks, mut b) = parse_tasks(&uid, &r.todos, &caps, &self.extras);
            if !caps.repeat && !self.read_only && self.follow_uids(&uid, &tasks) {
                changed = true;
                (tasks, b) = parse_tasks(&uid, &r.todos, &caps, &self.extras);
            }
            bad += b;
            changed |= self.stale.remove(&uid);
            self.read_at.insert(uid.clone(), cache::now());
            self.follow(&uid, &mut tasks);
            let mut old = self.tasks.get(&uid).cloned().unwrap_or_default();
            old.sort_by(|a, b| a.uid.cmp(&b.uid));
            if old != tasks {
                self.tasks.insert(uid, tasks);
                changed = true;
            }
        }
        static TOLD: Once = Once::new();
        if bad > 0 {
            TOLD.call_once(|| {
                warning!(
                    "task-unreadable",
                    "{bad} tasks could not be read and are left alone"
                );
            });
        }
        changed
    }

    /// Moves what is kept for the reminders of `list` that EDS has since saved under their server's UID.
    /// Returns whether any moved.
    fn follow_uids(&mut self, list: &str, tasks: &[Task]) -> bool {
        match waiting::follow(&self.extras_path, list, tasks) {
            Ok(moved) if moved.is_empty() => false,
            Ok(moved) => {
                for (from, to) in moved {
                    self.renamed.push(Renamed {
                        list: list.to_string(),
                        from,
                        to,
                    });
                }
                self.reload_extras();
                true
            }
            Err(e) => {
                save_failed(&e);
                false
            }
        }
    }

    /// Puts the followed series of `list` on its tasks: the entries and the copies' repeat. Sorts by UID.
    fn follow(&mut self, list: &str, tasks: &mut Vec<Task>) {
        if self.read_only {
            self.extras.show(list, tasks, &Local);
        } else if let Err(e) = self
            .extras
            .follow_in(&self.extras_path, list, tasks, &Local)
        {
            save_failed(&e);
        }
        tasks.sort_by(|a, b| a.uid.cmp(&b.uid));
    }

    /// `follow` on the tasks the copy holds of a list that has been read. Returns whether they changed.
    fn refollow(&mut self, list: &str) -> bool {
        if !self.read_at.contains_key(list) {
            return false;
        }
        let Some(mut tasks) = self.tasks.remove(list) else {
            return false;
        };
        tasks.sort_by(|a, b| a.uid.cmp(&b.uid));
        let before = tasks.clone();
        self.follow(list, &mut tasks);
        let changed = before != tasks;
        self.tasks.insert(list.to_string(), tasks);
        changed
    }

    /// Takes what another program kept since it was last read, and puts it on the tasks of the lists that
    /// have been read. Returns whether anything the window shows changed.
    fn take_kept(&mut self) -> bool {
        let mut changed = self.reload_extras();
        let lists: Vec<ListId> = self.read_at.keys().cloned().collect();
        for list in lists {
            let (Ok(caps), Some(tasks)) = (self.caps(&list), self.tasks.get_mut(&list)) else {
                continue;
            };
            tasks.sort_by(|a, b| a.uid.cmp(&b.uid));
            let before = tasks.clone();
            tasks.iter_mut().for_each(|t| self.extras.reapply(t, &caps));
            self.refollow(&list);
            changed |= self.tasks.get(&list) != Some(&before);
        }
        changed
    }

    /// Changes the kept fields on this computer. Fails when they cannot be saved, so the window says so
    /// instead of losing them at the next start.
    fn change_extras(&mut self, change: impl FnOnce(&mut Extras)) -> Result<()> {
        match Extras::update(&self.extras_path, change) {
            Ok(all) => {
                self.extras = all;
                Ok(())
            }
            Err(e) => {
                error!(
                    "save-failed",
                    "The fields kept here could not be saved: {:?}",
                    e.kind()
                );
                Err(StoreError("the local fields could not be saved".into()))
            }
        }
    }

    /// Reads what another program kept since. Returns whether the lists the window shows changed.
    fn reload_extras(&mut self) -> bool {
        match Extras::load(&self.extras_path) {
            Ok(all) => self.extras = all,
            Err(e) => warning!(
                "kept-unreadable",
                "The fields kept here could not be read: {:?}",
                e.kind()
            ),
        }
        self.rebuild_lists()
    }

    /// The task as the copy has it.
    fn held(&self, task: &Task) -> Option<&Task> {
        let all = self.tasks.get(&task.list)?;
        all.iter().find(|x| x.uid == task.uid)
    }

    /// Takes the text a list turned out to have of a task, or that it has none, ahead of the read that will say so.
    fn take_found(&mut self, task: &Task, text: Option<String>) {
        let Ok(caps) = self.caps(&task.list) else {
            return;
        };
        let found = text.map(|ics| {
            let uid = task.uid.clone();
            parse_tasks(&task.list, &[RawTodo { uid, ics }], &caps, &self.extras).0
        });
        let all = self.tasks.entry(task.list.clone()).or_default();
        all.retain(|x| x.uid != task.uid);
        all.extend(found.unwrap_or_default());
        self.wrote(&task.list);
        self.refollow(&task.list);
    }

    /// Keeps on this computer what the list of `task` cannot store; `was` is the task the person changed, `None`
    /// for one that is being created there. Returns what to send the list, and what was kept before.
    fn keep_fields(
        &mut self,
        task: &Task,
        caps: &Caps,
        was: Option<&Task>,
    ) -> Result<(Task, Extras)> {
        let mut before = Extras::default();
        let mut sent = task.clone();
        self.change_extras(|x| {
            before = x.clone();
            sent = match was {
                Some(was) => x.strip_change(was, task, caps),
                None => x.strip_new(task, caps),
            };
        })?;
        Ok((sent, before))
    }

    /// Puts a task just written into the copy, as a read of it would give it. Returns whether its list has
    /// series, which the window then has to be shown.
    fn put_saved(&mut self, mut t: Task) -> bool {
        let list = t.list.clone();
        let had = t.followed.take().is_some();
        // Only what the list stores, then what is kept: what a series gave the task is neither.
        if let Ok(caps) = self.caps(&list) {
            self.extras.reapply(&mut t, &caps);
        }
        let v = self.tasks.entry(list.clone()).or_default();
        match v.iter_mut().find(|x| x.uid == t.uid) {
            Some(slot) => *slot = t,
            None => v.push(t),
        }
        let followed = had || self.extras.follows(&list);
        // Created offline, it gets another UID later, and the program may end before it reads the list.
        if let Ok(caps) = self.caps(&list)
            && !caps.repeat
            && let Some(tasks) = self.tasks.get(&list)
            && let Err(e) = waiting::note(&self.extras_path, &list, tasks)
        {
            save_failed(&e);
        }
        self.refollow(&list);
        followed
    }

    /// Takes a task out of the copy. `forget` also drops what this computer kept for its UID; a task being
    /// moved keeps it, because the copy in the new list has just recorded it under the same UID.
    fn drop_task(&mut self, task: &Task, forget: bool) -> Result<()> {
        if let Some(v) = self.tasks.get_mut(&task.list) {
            v.retain(|x| x.uid != task.uid);
        }
        if forget {
            self.change_extras(|x| x.forget(&task.uid))?;
        }
        Ok(())
    }

    /// The task under the UID its list stores it with, and with its parent's.
    fn resolved(&self, task: &Task) -> Task {
        let mut t = task.clone();
        for r in &self.renamed {
            r.apply(&mut t);
        }
        t
    }

    /// Records that the server stored a new task as `to`, and files what is kept for it there.
    fn rename(&mut self, list: &str, from: &str, to: &str) -> Result<()> {
        self.renamed.push(Renamed {
            list: list.to_string(),
            from: from.to_string(),
            to: to.to_string(),
        });
        self.change_extras(|x| x.rename(from, to))
    }

    /// Takes the answer to a read. A read of a list that began before the last write to it may lack that write,
    /// so it is dropped and the list is named to be read again. Returns whether anything the window shows
    /// changed, and those lists.
    fn take_read(&mut self, read: Vec<ReadList>) -> (bool, Vec<String>) {
        let (mut newest, mut again) = (Vec::new(), Vec::new());
        for (uid, r) in read {
            let began = r.as_ref().ok().and_then(|r| r.began);
            let wrote = self.wrote_at.get(&uid);
            if began.zip(wrote).is_some_and(|(b, w)| b < *w) {
                again.push(uid);
            } else {
                newest.push((uid, r));
            }
        }
        if newest.is_empty() {
            return (false, again);
        }
        let reloaded = self.reload_extras();
        (self.set_tasks(newest) || reloaded, again)
    }

    /// The sources to read, those named in `only` or all.
    fn ask(&self, only: Option<&[String]>) -> Vec<Source> {
        self.sources
            .iter()
            .filter(|s| only.is_none_or(|o| o.contains(&s.uid)))
            .cloned()
            .collect()
    }

    fn wrote(&mut self, list: &str) {
        self.wrote_at.insert(list.to_string(), Instant::now());
    }

    fn source(&self, list: &str) -> Result<Source> {
        self.sources
            .iter()
            .find(|s| s.uid == list)
            .cloned()
            .ok_or_else(|| StoreError("no such list".into()))
    }

    fn caps(&self, list: &str) -> Result<Caps> {
        self.lists
            .iter()
            .find(|l| l.id == list)
            .map(|l| l.caps)
            .ok_or_else(|| StoreError("no such list".into()))
    }
}

pub struct EdsStore {
    shared: Arc<Mutex<Mirror>>,
    client: Client,
    changes: async_channel::Receiver<()>,
    changed: async_channel::Sender<()>,
    /// The new tasks that could not be stored.
    uncreated: HashSet<String>,
    /// The changed single dates of repeating tasks deleted alone or with their list, by UID, until the task is
    /// created again. Held in memory only.
    deleted_dates: HashMap<String, Vec<String>>,
    /// Keeps the copy for the next start; the window's store has one.
    saver: Option<copy::Saver>,
    /// Its thread ends when the store is dropped.
    handle: Handle,
}

impl EdsStore {
    /// Connects to the session bus, reads every task list once and starts the thread that keeps the mirror
    /// current. Fails when EDS cannot be reached.
    pub fn open(extras_path: &Path) -> Result<EdsStore> {
        EdsStore::open_on(None, extras_path)
    }

    /// The store of a process that answers searches: it returns once the lists are known, reads and follows them as the
    /// window's does, and writes nothing on this computer, neither the kept fields nor a copy.
    pub fn open_to_read(bus: Option<&str>, extras_path: &Path) -> Result<EdsStore> {
        let (client, mut mirror) = connect(bus, extras_path, None)?;
        mirror.read_only = true;
        debug!("eds-read", "eds: {} task lists to read", mirror.lists.len());
        EdsStore::watch(bus, client, mirror, true, None)
    }

    /// Like `open`, on the bus at `bus` (a private one in tests) instead of the session bus.
    pub fn open_on(bus: Option<&str>, extras_path: &Path) -> Result<EdsStore> {
        let (client, mut mirror) = connect(bus, extras_path, None)?;
        let read = eds_calendar::read_all_tasks(&client, &mirror.sources);
        mirror.set_tasks(read);
        debug!(
            "eds-read",
            "eds: {} task lists, {} tasks",
            mirror.lists.len(),
            mirror.tasks.values().map(Vec::len).sum::<usize>()
        );
        EdsStore::watch(bus, client, mirror, false, None)
    }

    /// The store of the window: it returns once the lists are known, with each holding what `kept` has of it,
    /// and each is read after. A copy for the next start is kept in `copy_dir`.
    pub fn open_window(
        bus: Option<&str>,
        extras_path: &Path,
        kept: Option<Kept>,
        copy_dir: Option<PathBuf>,
    ) -> Result<EdsStore> {
        let (client, mirror) = connect(bus, extras_path, kept)?;
        debug!("eds-read", "eds: {} task lists to read", mirror.lists.len());
        EdsStore::watch(bus, client, mirror, true, copy_dir)
    }

    /// Starts the thread that keeps `mirror` current, which first reads every list when `read` is true.
    fn watch(
        bus: Option<&str>,
        client: Client,
        mirror: Mirror,
        read: bool,
        copy_dir: Option<PathBuf>,
    ) -> Result<EdsStore> {
        let watched = mirror.sources.clone();
        let shared = Arc::new(Mutex::new(mirror));
        let handle = eds_calendar::start(Config {
            bus_address: bus.map(str::to_string),
            log: Arc::new(crate::app::library_line),
            answer_each: true,
            call_timeout: READ_TIMEOUT,
        });
        let (tx, changes) = async_channel::bounded(1);
        let saver = copy_dir.map(|dir| copy::Saver::start(&shared, dir));
        handle.send(Request::Watch(watched));
        if read {
            let all = lock(&shared).ask(None);
            handle.send(Request::Tasks(all));
        }
        let mut bridge = Bridge {
            shared: shared.clone(),
            req: handle.requester(),
            changed: tx.clone(),
            ping: saver.as_ref().map(copy::Saver::ping),
            retries: Arc::default(),
        };
        // The lists `open` could not read are asked for again.
        let failed: Vec<String> = lock(&shared).failed.iter().cloned().collect();
        bridge.retry(&failed);
        watch_kept(&shared, &tx, saver.as_ref().map(copy::Saver::ping));
        let replies = handle.replies().clone();
        std::thread::Builder::new()
            .name("listastic-eds".into())
            .spawn(move || bridge.run(replies))
            .map_err(|e| StoreError(e.to_string()))?;
        Ok(EdsStore {
            shared,
            client,
            changes,
            changed: tx,
            uncreated: HashSet::new(),
            deleted_dates: HashMap::new(),
            saver,
            handle,
        })
    }

    /// One message arrives each time the mirror changed. Clone it to wait on it from the window.
    pub fn changes(&self) -> async_channel::Receiver<()> {
        self.changes.clone()
    }

    fn lock(&self) -> MutexGuard<'_, Mirror> {
        lock(&self.shared)
    }

    /// Something this program wrote is to be in the copy.
    fn keep(&self) {
        if let Some(s) = &self.saver {
            s.ping().send();
        }
    }
}

fn lock(shared: &Mutex<Mirror>) -> MutexGuard<'_, Mirror> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// The connection for writes, and the mirror with the registry's lists, none of them read.
fn connect(bus: Option<&str>, extras_path: &Path, kept: Option<Kept>) -> Result<(Client, Mirror)> {
    let client = Client::connect(bus, WRITE_TIMEOUT).map_err(|e| error("connect", e))?;
    let mut mirror = Mirror {
        extras_path: extras_path.to_path_buf(),
        ..Mirror::default()
    };
    mirror.reload_extras();
    let sources = client.sources().map_err(|e| error("sources", e))?;
    if let Some(kept) = kept {
        mirror.restore(kept);
    }
    mirror.set_sources(sources);
    Ok((client, mirror))
}

/// How often the file of kept fields is looked at for what another program wrote.
const KEPT_LOOK: Duration = Duration::from_secs(1);

/// Shows the series another program changed, which no list says anything about. Ends with the store.
fn watch_kept(
    mirror: &Arc<Mutex<Mirror>>,
    changed: &async_channel::Sender<()>,
    ping: Option<copy::Ping>,
) {
    let path = lock(mirror).extras_path.clone();
    let mirror = Arc::downgrade(mirror);
    let changed = changed.clone();
    let mut seen = Stamp::of(&path);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(KEPT_LOOK);
            let Some(mirror) = mirror.upgrade() else {
                break;
            };
            let now = Stamp::of(&path);
            if now == seen {
                continue;
            }
            seen = now;
            if lock(&mirror).take_kept() {
                let _ = changed.try_send(());
                if let Some(p) = &ping {
                    p.send();
                }
            }
        }
    });
}

/// How long to wait before the `attempt`th new try at a list that could not be read: 5 s, doubling to 2 min.
fn retry_pause(attempt: u32) -> Duration {
    Duration::from_secs((5u64 << attempt.min(5)).min(120))
}

/// The thread that takes the worker's replies into the mirror.
struct Bridge {
    shared: Arc<Mutex<Mirror>>,
    req: Requester,
    changed: async_channel::Sender<()>,
    ping: Option<copy::Ping>,
    retries: Arc<Mutex<Retries>>,
}

/// The lists that could not be read: which have a new try waiting, and how many have been made of each.
#[derive(Default)]
struct Retries {
    waiting: BTreeSet<String>,
    made: HashMap<String, u32>,
}

impl Retries {
    /// Takes how `list` stands after a read. The pause before asking again, when a new try is to be set up.
    fn after(&mut self, list: &str, failed: bool) -> Option<Duration> {
        if !failed {
            self.made.remove(list);
            return None;
        }
        if !self.waiting.insert(list.to_string()) {
            return None;
        }
        let made = self.made.entry(list.to_string()).or_default();
        *made += 1;
        Some(retry_pause(*made - 1))
    }
}

impl Bridge {
    /// Asks again, after a pause, for each of `lists` whose last read failed.
    fn retry(&mut self, lists: &[String]) {
        for list in lists {
            let failed = lock(&self.shared).failed.contains(list);
            let pause = self
                .retries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .after(list, failed);
            let Some(pause) = pause else {
                continue;
            };
            let (shared, req, retries, list) = (
                self.shared.clone(),
                self.req.clone(),
                self.retries.clone(),
                list.clone(),
            );
            std::thread::spawn(move || {
                std::thread::sleep(pause);
                retries
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .waiting
                    .remove(&list);
                let sources = lock(&shared).ask(Some(&[list]));
                if !sources.is_empty() {
                    req.send(Request::Tasks(sources));
                }
            });
        }
    }

    fn run(mut self, replies: async_channel::Receiver<Reply>) {
        while let Ok(r) = replies.recv_blocking() {
            let moved = match r {
                Reply::Sources(Ok(list)) => {
                    let mut m = lock(&self.shared);
                    let c = m.set_sources(list);
                    let s = m.ask(None);
                    drop(m);
                    self.req.send(Request::Watch(s.clone()));
                    self.req.send(Request::Tasks(s));
                    c
                }
                Reply::Sources(Err(e)) => {
                    debug!("sources-failed", "the sources could not be read: {e}");
                    false
                }
                Reply::Tasks(read) => {
                    let lists: Vec<String> = read.iter().map(|(uid, _)| uid.clone()).collect();
                    let mut m = lock(&self.shared);
                    let (moved, again) = m.take_read(read);
                    let again = m.ask(Some(&again));
                    drop(m);
                    if !again.is_empty() {
                        self.req.send(Request::Tasks(again));
                    }
                    self.retry(&lists);
                    if let Some(p) = &self.ping {
                        p.send();
                    }
                    moved
                }
                Reply::Changed(uid) => {
                    let one = lock(&self.shared).ask(Some(&[uid]));
                    if !one.is_empty() {
                        self.req.send(Request::Tasks(one));
                    }
                    false
                }
                Reply::SourcesChanged => {
                    self.req.send(Request::Sources);
                    false
                }
                Reply::Events(_) | Reply::Written { .. } | Reply::Preview { .. } => false,
            };
            if moved {
                let n: usize = lock(&self.shared).tasks.values().map(Vec::len).sum();
                debug!("eds-changed", "eds: the lists changed, {n} tasks");
                let _ = self.changed.try_send(());
            }
        }
    }
}

impl TaskStore for EdsStore {
    fn kept_lists(&self) -> Vec<ListId> {
        // When the registry does not say, deleting stays on offer and reports what goes wrong.
        let Ok(removable) = self.client.removable_sources() else {
            return Vec::new();
        };
        let m = self.lock();
        let uids = m.sources.iter().map(|s| &s.uid);
        uids.filter(|u| !removable.contains(*u)).cloned().collect()
    }

    fn accounts(&self) -> Vec<(ListId, String)> {
        let m = self.lock();
        m.sources
            .iter()
            .filter(|s| !s.account_uid.is_empty())
            .map(|s| (s.uid.clone(), s.account_uid.clone()))
            .collect()
    }

    fn reread(&self) {
        // The bridge answers the sources by reading every list of them.
        self.handle.send(Request::Sources);
    }

    fn renamed(&self) -> Vec<Renamed> {
        self.lock().renamed.clone()
    }

    fn unread(&self) -> Vec<ListId> {
        self.lock().failed.iter().cloned().collect()
    }

    fn stale(&self) -> Vec<ListId> {
        self.lock().stale.iter().cloned().collect()
    }

    fn lists(&self) -> Vec<TaskList> {
        self.lock().lists.clone()
    }

    fn tasks(&self, list: &str) -> Result<Vec<Task>> {
        self.lock()
            .tasks
            .get(list)
            .cloned()
            .ok_or_else(|| StoreError("no such list".into()))
    }

    fn save(&mut self, task: &Task) -> Result<()> {
        let held = {
            let m = self.lock();
            m.held(&m.resolved(task)).cloned()
        };
        match held {
            Some(was) => self.write(task, &was, false),
            None => self.create(task),
        }
    }

    fn change(&mut self, task: &Task, was: &Task) -> Result<()> {
        // The text typed since is all there is of a reminder that could not be stored.
        if self.uncreated.contains(&task.uid) {
            return self.create(task);
        }
        self.write(task, was, false)
    }

    fn undo(&mut self, before: &Task, left: Option<&Task>) -> Result<()> {
        if let Some(left) = left {
            return self.write(before, left, true);
        }
        let is_there = {
            let m = self.lock();
            m.held(&m.resolved(before)).is_some()
        };
        if is_there {
            return Err(StoreError(CHANGED.into()));
        }
        self.create(before)
    }

    fn delete(&mut self, task: &Task) -> Result<()> {
        let (kept, uid) = {
            let m = self.lock();
            (m.extras.clone(), m.resolved(task).uid)
        };
        let dates = self.remove(task, true, &kept)?;
        if dates.is_empty() {
            self.deleted_dates.remove(&uid);
        } else {
            self.deleted_dates.insert(uid, dates);
        }
        Ok(())
    }

    fn dates_of(&mut self, task: &Task) -> Result<Vec<String>> {
        if is_entry(&task.uid) {
            return Ok(Vec::new());
        }
        self.changed_dates(task)
    }

    fn bring_dates(&mut self, uid: &str, dates: &[String]) {
        if !dates.is_empty() {
            self.deleted_dates.insert(uid.to_string(), dates.to_vec());
        }
    }

    /// The same task is in both lists for a moment, so what was kept for it stays.
    fn move_task(&mut self, moved: &Task, old: &Task) -> Result<()> {
        check_writable(self, &old.list)?;
        // A series' entry is bound to its list.
        if is_entry(&old.uid) {
            return Err(StoreError("this reminder cannot be moved".into()));
        }
        let before = self.lock().extras.clone();
        // The one in the new list is made from `old`.
        self.check_still(old, &before)?;
        let dates = self.changed_dates(old)?;
        if !dates.is_empty() {
            let (target, caps) = self.writable(&moved.list)?;
            if !keeps_dates(&target, &caps) {
                return Err(StoreError(CHANGED_DATES.into()));
            }
        }
        self.save(moved)?;
        if !dates.is_empty() {
            let copy = self.lock().resolved(moved);
            if let Err(e) = self.put_dates(&copy, &dates) {
                self.take_back(moved, old, &before)?;
                return Err(e);
            }
        }
        let Err(e) = self.remove(old, false, &before) else {
            return Ok(());
        };
        // Still in its list: the copy goes, so it is not in both. When that cannot be told, both stay.
        let source = self.lock().source(&old.list)?;
        let old = self.lock().resolved(old);
        let still_there = self
            .client
            .read_tasks(&source)
            .is_ok_and(|r| r.todos.iter().any(|t| t.uid == old.uid));
        if still_there {
            self.take_back(moved, &old, &before)?;
        }
        Err(e)
    }

    fn create_list(&mut self, name: &str, color: Option<&str>) -> Result<ListId> {
        let uid = self
            .client
            .create_task_list(name, color)
            .map_err(|e| error("create list", e))?;
        let sources = self.client.sources().map_err(|e| error("sources", e))?;
        let mut m = self.lock();
        m.set_sources(sources);
        // A list just made holds nothing to wait for.
        m.stale.remove(&uid);
        drop(m);
        self.keep();
        Ok(uid)
    }

    fn rename_list(&mut self, list: &str, name: &str) -> Result<()> {
        let source = self.lock().source(list)?;
        self.client
            .rename_task_list(&source, name)
            .map_err(|e| error("rename list", e))?;
        self.refresh_sources()
    }

    fn set_list_color(&mut self, list: &str, color: Option<&str>) -> Result<()> {
        let source = self.lock().source(list)?;
        self.client
            .set_task_list_color(&source, color)
            .map_err(|e| error("recolor list", e))?;
        self.refresh_sources()
    }

    fn delete_list(&mut self, list: &str) -> Result<()> {
        let source = self.lock().source(list)?;
        // Read first: without the changed dates the list could not be put back whole.
        let read = self
            .client
            .read_tasks(&source)
            .map_err(|e| error("read changed dates", e))?;
        self.client
            .remove_task_list(&source)
            .map_err(|e| error("delete list", e))?;
        let mut dates: HashMap<String, Vec<String>> = HashMap::new();
        for r in read.todos {
            if ical::parse_todo(&r.ics).is_ok_and(|t| is_changed_date(&t)) {
                dates.entry(r.uid).or_default().push(r.ics);
            }
        }
        self.deleted_dates.extend(dates);
        self.refresh_sources()
    }

    fn set_list_sections(&mut self, list: &str, sections: &[String]) -> Result<()> {
        let mut m = self.lock();
        m.source(list)?;
        let clean: Vec<String> = sections
            .iter()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .fold(Vec::new(), |mut v, s| {
                if !s.is_empty() && !v.contains(&s) {
                    v.push(s);
                }
                v
            });
        m.change_extras(|x| x.set_sections(list, &clean))?;
        m.rebuild_lists();
        Ok(())
    }
}

impl EdsStore {
    /// The source and capabilities of a task's list, which has to take changes.
    fn writable(&self, list: &str) -> Result<(Source, Caps)> {
        let m = self.lock();
        let caps = m.caps(list)?;
        if !caps.writable {
            return Err(StoreError("read-only".into()));
        }
        Ok((m.source(list)?, caps))
    }

    /// Keeps a series' entry, which is on this computer alone: that is all there is to saving it.
    fn keep_entry(&mut self, entry: &Task, caps: &Caps) -> Result<()> {
        let mut m = self.lock();
        // An entry is all kept here, new or changed.
        m.keep_fields(entry, caps, None)?;
        m.refollow(&entry.list);
        drop(m);
        let _ = self.changed.try_send(());
        self.keep();
        Ok(())
    }

    /// Puts back what was kept for a task whose write failed. A failure of this is logged; the write's own error is the
    /// one to report.
    fn put_kept_back(&self, t: &Task, before: &Extras) {
        let _ = self.lock().change_extras(|x| {
            let series = t.followed.as_ref().map(|mark| mark.series.as_str());
            x.put_back(&t.uid, series, before);
        });
    }

    fn create(&mut self, task: &Task) -> Result<()> {
        let mut t = stamped(&self.lock().resolved(task));
        let (source, caps) = self.writable(&t.list)?;
        if is_entry(&t.uid) {
            return self.keep_entry(&t, &caps);
        }
        // The kept fields are saved before EDS is written, so a program told of the change finds them.
        let (sent, before) = self.lock().keep_fields(&t, &caps, None)?;
        let given = match self.client.create_task(&source, &ical::write_todo(&sent)) {
            Ok(uid) => uid,
            Err(e) => {
                self.put_kept_back(&t, &before);
                self.uncreated.insert(task.uid.clone());
                let exists = e.0.ends_with(EXISTS);
                let e = error("save", e);
                return Err(if exists {
                    StoreError(CHANGED.into())
                } else {
                    e
                });
            }
        };
        self.uncreated.remove(&task.uid);
        let sent_uid = t.uid.clone();
        let mut m = self.lock();
        m.wrote(&t.list);
        if given != t.uid {
            m.rename(&t.list, &t.uid, &given)?;
            t.uid = given;
            // The window learns the new UID.
            let _ = self.changed.try_send(());
        }
        // The series may now show other than the window does.
        let created = t.clone();
        if m.put_saved(t) {
            let _ = self.changed.try_send(());
        }
        drop(m);
        self.keep();
        if let Some(dates) = self.deleted_dates.get(&sent_uid).cloned() {
            self.put_dates(&created, &dates)?;
            self.deleted_dates.remove(&sent_uid);
        }
        Ok(())
    }

    /// Puts the change from `was` to `task` on the task as EDS holds it now.
    fn write(&mut self, task: &Task, was: &Task, undo: bool) -> Result<()> {
        let (t, was) = {
            let m = self.lock();
            (stamped(&m.resolved(task)), m.resolved(was))
        };
        let (source, caps) = self.writable(&t.list)?;
        if is_entry(&t.uid) {
            return self.keep_entry(&t, &caps);
        }
        let (sent, before) = self.lock().keep_fields(&t, &caps, Some(&was))?;
        let change = Change::new(&was, &t, sent, before.clone(), caps)
            .ok_or_else(|| StoreError("not a stored task".into()))?;
        let change = if undo { change.undoing() } else { change };
        let (mut merged, mut found) = (None, None);
        let r = self.client.change_task(&source, &t.uid, &mut |now| {
            let Ok(m) = change.onto(now, &Local) else {
                found = Some(now.to_string());
                return Err(eds_calendar::Error(TASK_CHANGED.into()));
            };
            let ics = m.ics.clone();
            merged = Some(m);
            Ok(ics)
        });
        if let Err(e) = r {
            self.put_kept_back(&t, &before);
            return Err(self.refused("save", &t, found, e));
        }
        let mut m = self.lock();
        m.wrote(&t.list);
        if let Some(merged) = merged {
            let mut now = merged.task;
            m.extras.apply(&mut now, &caps);
            now.followed = t.followed;
            // The window has yet to see what someone else changed, or what the series shows now.
            if m.put_saved(now) || merged.news {
                let _ = self.changed.try_send(());
            }
        }
        drop(m);
        self.keep();
        Ok(())
    }

    /// Fails with [`CHANGED`] or [`GONE`] when EDS holds something else than `task` by now.
    fn check_still(&mut self, task: &Task, kept: &Extras) -> Result<()> {
        let t = self.lock().resolved(task);
        let (source, caps) = self.writable(&t.list)?;
        let mut found = None;
        let r = self.client.change_task(&source, &t.uid, &mut |now| {
            if is_still(&t, now, kept, &caps, &Local) {
                return Ok(None);
            }
            found = Some(now.to_string());
            Err(eds_calendar::Error(TASK_CHANGED.into()))
        });
        r.map_err(|e| self.refused("look", &t, found, e))
    }

    /// Reports an error of a write to `t`, and shows what the list was `found` to hold when that is the reason.
    fn refused(
        &self,
        what: &str,
        t: &Task,
        found: Option<String>,
        e: eds_calendar::Error,
    ) -> StoreError {
        if found.is_some() || e.0 == TASK_GONE {
            self.lock().take_found(t, found);
            let _ = self.changed.try_send(());
        }
        error(what, e)
    }

    /// The single dates of a repeating task that were changed by themselves, as its list holds them.
    fn changed_dates(&mut self, task: &Task) -> Result<Vec<String>> {
        let task = self.lock().resolved(task);
        let (source, _) = self.writable(&task.list)?;
        self.client
            .task_dates(&source, &task.uid)
            .map_err(|e| error("read changed dates", e))
    }

    /// Stores `dates` with `task`, which was just created, and fails unless its list then holds all of them.
    fn put_dates(&mut self, task: &Task, dates: &[String]) -> Result<()> {
        let (source, _) = self.writable(&task.list)?;
        let texts: Vec<String> = dates
            .iter()
            .map(|d| ical::restored_date(d, &task.uid, task.parent.as_deref()))
            .collect();
        self.client
            .restore_task_dates(&source, &texts)
            .map_err(|e| error("save changed dates", e))?;
        let held = self
            .client
            .task_dates(&source, &task.uid)
            .map_err(|e| error("read changed dates", e))?;
        if held.len() < dates.len() {
            return Err(StoreError("the changed dates were not stored".into()));
        }
        Ok(())
    }

    /// Removes the copy a move made, and keeps for `old` what was kept `before`.
    fn take_back(&mut self, copy: &Task, old: &Task, before: &Extras) -> Result<()> {
        let kept = self.lock().extras.clone();
        self.remove(copy, true, &kept)?;
        let uid = self.lock().resolved(old).uid;
        self.lock().change_extras(|x| x.restore(&uid, before))
    }

    /// Removes a task from its list, if it is still as `task` says; `kept` is what is kept for it. `forget` also drops
    /// that. Returns the changed dates that went with it; when they cannot be read, nothing is removed.
    fn remove(&mut self, task: &Task, forget: bool, kept: &Extras) -> Result<Vec<String>> {
        let mut dates = Ok(Vec::new());
        let task = self.lock().resolved(task);
        // Removing a series' entry ends the series; no server has heard of it.
        if !is_entry(&task.uid) {
            let (source, caps) = self.writable(&task.list)?;
            let mut found = None;
            let r = self.client.remove_task_if(&source, &task.uid, &mut |now| {
                let still = is_still(&task, now, kept, &caps, &Local);
                found = (!still).then(|| now.to_string());
                if still {
                    dates = self.client.task_dates(&source, &task.uid);
                }
                still && dates.is_ok()
            });
            if let Err(e) = &dates {
                return Err(error("read changed dates", e.clone()));
            }
            r.map_err(|e| self.refused("delete", &task, found, e))?;
        }
        let mut m = self.lock();
        m.wrote(&task.list);
        let followed = m.extras.follows(&task.list);
        m.drop_task(&task, forget)?;
        if followed {
            m.refollow(&task.list);
            let _ = self.changed.try_send(());
        }
        drop(m);
        self.keep();
        Ok(dates.unwrap_or_default())
    }

    /// Reads the registry again after this program changed a list, so the copy shows what EDS stored.
    fn refresh_sources(&self) -> Result<()> {
        let sources = self.client.sources().map_err(|e| error("sources", e))?;
        self.lock().set_sources(sources);
        self.keep();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eds_calendar::todo;
    use reminders_core::Due;

    fn raw(ics: &str) -> RawTodo {
        RawTodo {
            uid: todo::uid_of(ics).unwrap(),
            ics: ics.into(),
        }
    }

    #[test]
    fn a_changed_occurrence_of_a_repeating_task_is_not_a_second_row() {
        let master = raw(
            "BEGIN:VTODO\r\nUID:rec\r\nSUMMARY:Water plants\r\nDUE;VALUE=DATE:20270301\r\nRRULE:FREQ=WEEKLY\r\nEND:VTODO\r\n",
        );
        let detached = raw(
            "BEGIN:VTODO\r\nUID:rec\r\nRECURRENCE-ID;VALUE=DATE:20270308\r\nSUMMARY:Water plants (moved)\r\nDUE;VALUE=DATE:20270309\r\nEND:VTODO\r\n",
        );
        let (tasks, bad) = parse_tasks("L", &[detached, master], &Caps::FULL, &Extras::default());
        assert_eq!(bad, 0);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "Water plants");
    }

    #[test]
    fn a_move_into_a_google_list_keeps_what_that_list_cannot_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Mirror {
            extras_path: dir.path().join("extras.txt"),
            ..Mirror::default()
        };
        let mut t = Task::new("Call");
        t.uid = "g1".into();
        t.list = "local".into();
        t.flagged = true;
        m.tasks.insert("local".into(), vec![t.clone()]);
        let mut moved = t.clone();
        moved.list = "google".into();
        m.change_extras(|x| {
            x.strip(&moved, &Caps::DATE_ONLY);
        })
        .unwrap();
        m.drop_task(&t, false).unwrap();
        assert!(m.extras.holds("g1"));
        assert!(m.tasks["local"].is_empty());
        // A plain delete forgets it.
        m.drop_task(&moved, true).unwrap();
        assert!(!m.extras.holds("g1"));
    }

    #[test]
    fn a_new_google_task_keeps_its_time_under_the_uid_google_gives_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Mirror {
            extras_path: dir.path().join("extras.txt"),
            ..Mirror::default()
        };
        let mut t = Task::new("Call");
        t.uid = "mine".into();
        t.list = "google".into();
        t.due = Some(reminders_core::Due::DateTime(
            chrono::NaiveDate::from_ymd_opt(2027, 3, 5)
                .unwrap()
                .and_hms_opt(9, 30, 0)
                .unwrap(),
        ));
        m.change_extras(|x| {
            x.strip(&t, &Caps::DATE_ONLY);
        })
        .unwrap();
        m.rename("google", "mine", "googles").unwrap();
        let stored = raw("BEGIN:VTODO\r\nUID:googles\r\nDUE;VALUE=DATE:20270305\r\nEND:VTODO\r\n");
        let (back, _) = parse_tasks("google", &[stored], &Caps::DATE_ONLY, &m.extras);
        assert_eq!(back[0].due, t.due);
        // The window still says "mine", for the task and as a parent; the same UID in another list is another task.
        assert_eq!(m.resolved(&t).uid, "googles");
        let mut kid = Task::new("sub");
        kid.list = "google".into();
        kid.parent = Some("mine".into());
        assert_eq!(m.resolved(&kid).parent.as_deref(), Some("googles"));
        t.list = "home".into();
        assert_eq!(m.resolved(&t).uid, "mine");
    }

    fn src(uid: &str) -> Source {
        Source {
            uid: uid.into(),
            name: uid.into(),
            kind: Kind::TaskList,
            color: None,
            enabled: true,
            account: String::new(),
            account_uid: String::new(),
            provider: String::new(),
            status: String::new(),
            needs_sign_in: false,
            backend: "local".into(),
            order: 0,
            server_id: String::new(),
        }
    }

    fn answer(uid: &str, title: &str) -> ReadList {
        let ics = format!("BEGIN:VTODO\r\nUID:{title}\r\nSUMMARY:{title}\r\nEND:VTODO\r\n");
        let read = TaskRead {
            todos: vec![raw(&ics)],
            writable: true,
            began: Some(Instant::now()),
        };
        (uid.to_string(), Ok(read))
    }

    fn titles(m: &Mirror, list: &str) -> Vec<String> {
        m.tasks[list].iter().map(|t| t.title.clone()).collect()
    }

    #[test]
    fn a_read_that_began_before_a_write_to_its_list_is_dropped_and_the_others_are_taken() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Mirror {
            extras_path: dir.path().join("extras.txt"),
            ..Mirror::default()
        };
        m.set_sources(vec![src("a"), src("b")]);
        // Two changes before the write each asked for the list.
        let late = [answer("a", "old"), answer("a", "old")];
        let other = answer("b", "other");
        m.wrote("a");
        for late in late {
            let (changed, again) = m.take_read(vec![late]);
            assert_eq!((changed, again), (false, vec!["a".to_string()]));
            assert!(titles(&m, "a").is_empty());
        }
        // The write was not to b.
        let (changed, again) = m.take_read(vec![other]);
        assert_eq!((changed, again), (true, Vec::new()));
        assert_eq!(titles(&m, "b"), ["other"]);
        let (changed, again) = m.take_read(vec![answer("a", "new")]);
        assert_eq!((changed, again), (true, Vec::new()));
        assert_eq!(titles(&m, "a"), ["new"]);
        assert!(m.stale.is_empty(), "a list that was read takes changes");
        // A read that fails leaves what the list showed, and is tried again.
        let failed = Err(eds_calendar::Error("io".into()));
        m.take_read(vec![("a".into(), failed)]);
        assert_eq!(titles(&m, "a"), ["new"]);
        assert!(m.failed.contains("a"));
        let pause = Retries::default().after("a", true);
        assert_eq!(pause, Some(Duration::from_secs(5)));
    }

    #[test]
    fn a_saved_copy_holds_nothing_its_series_gave_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Mirror {
            extras_path: dir.path().join("extras.txt"),
            ..Mirror::default()
        };
        m.set_sources(vec![Source {
            uid: "g".into(),
            name: "G".into(),
            color: None,
            kind: eds_calendar::Kind::TaskList,
            backend: "gtasks".into(),
            account: String::new(),
            enabled: true,
            needs_sign_in: false,
            account_uid: String::new(),
            provider: String::new(),
            status: String::new(),
            order: 0,
            server_id: String::new(),
        }]);
        m.change_extras(|x| {
            let mut bins = Task::new("Bins");
            bins.uid = "seed".into();
            bins.list = "g".into();
            bins.due = Some(Due::DateTime("2027-03-01T09:00:00".parse().unwrap()));
            bins.notify = Some(15);
            bins.repeat = Some(reminders_core::Repeat::from_rrule("FREQ=WEEKLY"));
            x.strip(&bins, &Caps::DATE_ONLY);
        })
        .unwrap();
        let ics =
            "BEGIN:VTODO\r\nUID:copy\r\nSUMMARY:Bins\r\nDUE;VALUE=DATE:20270308\r\nEND:VTODO\r\n";
        let read = eds_calendar::TaskRead {
            todos: vec![eds_calendar::RawTodo {
                uid: "copy".into(),
                ics: ics.into(),
            }],
            writable: true,
            began: None,
        };
        m.set_tasks(vec![("g".into(), Ok(read))]);
        let shown = m.tasks["g"][0].clone();
        assert_eq!(shown.notify, Some(15));
        let mut done = shown.clone();
        done.complete(chrono::Utc::now());
        let (sent, _) = m
            .keep_fields(&done, &Caps::DATE_ONLY, Some(&shown))
            .unwrap();
        assert_eq!(sent.notify, None);
        m.put_saved(done);
        let after = &m.tasks["g"]
            .iter()
            .find(|t| t.uid == "copy")
            .expect("the copy");
        assert!(after.done);
        assert_eq!(
            (after.due.and_then(|d| d.time()), after.notify),
            (None, None)
        );
    }

    #[test]
    fn what_another_program_keeps_for_a_task_is_shown_and_an_edit_of_something_else_leaves_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Mirror {
            extras_path: dir.path().join("extras.txt"),
            ..Mirror::default()
        };
        let mut google = src("g");
        google.backend = "gtasks".into();
        m.set_sources(vec![google]);
        let other_writes = |kept: &str| {
            std::fs::write(dir.path().join("extras.txt"), kept).unwrap();
        };
        other_writes("task=t1\ndue=20270305T093000\nmade=1\n\n");
        m.reload_extras();
        let todo =
            "BEGIN:VTODO\r\nUID:t1\r\nSUMMARY:Rent\r\nDUE;VALUE=DATE:20270305\r\nEND:VTODO\r\n";
        let read = TaskRead {
            todos: vec![raw(todo)],
            writable: true,
            began: None,
        };
        m.set_tasks(vec![("g".into(), Ok(read))]);
        let stale = m.tasks["g"][0].clone();
        let file = || std::fs::read_to_string(dir.path().join("extras.txt")).unwrap();

        // Checked off before the window has seen the repeat.
        other_writes("task=t1\ndue=20270305T093000\nrepeat=FREQ=WEEKLY\nmade=1\n\n");
        let mut done = stale.clone();
        done.complete(chrono::Utc::now());
        m.keep_fields(&done, &Caps::DATE_ONLY, Some(&stale))
            .unwrap();
        assert!(file().contains("repeat=FREQ=WEEKLY\n"), "{}", file());

        other_writes("task=t1\ndue=20270305T180000\nsection=Bills\nmade=1\n\n");
        assert!(m.take_kept());
        let shown = &m.tasks["g"][0];
        assert_eq!(
            shown.due,
            Some(Due::DateTime("2027-03-05T18:00:00".parse().unwrap()))
        );
        assert_eq!(shown.section.as_deref(), Some("Bills"));

        let mut flagged = stale.clone();
        flagged.flagged = true;
        m.keep_fields(&flagged, &Caps::DATE_ONLY, Some(&stale))
            .unwrap();
        for line in ["due=20270305T180000\n", "section=Bills\n", "flagged=1\n"] {
            assert!(file().contains(line), "{line}: {}", file());
        }
    }
}
