//! Feeds the `kept` book: follows the task lists that store no notify time and Listastic's file of kept
//! fields, and says when the next of those reminders is due. Nothing here polls the lists: EDS views and
//! inotify report changes.

use std::collections::HashSet;
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eds_calendar::alerts::EXTRAS_DIR;
use eds_calendar::{Client, Config, Handle, Kind, Reply, Request, Source};
use reminders_core::{Caps, Extras, waiting};

use crate::Spell;
use crate::kept::{self, Book};
use crate::reminder::Reminder;
use cosmic_ext_log::{debug, error, info, warning};

/// How long after a change the lists are read. A program writes its kept fields before the task, so a
/// read at once could see one without the other.
const SETTLE: Duration = Duration::from_secs(3);
/// The limit for listing the sources.
const TIMEOUT: Duration = Duration::from_secs(20);
/// The longest wait a timer is set for; a later alarm is timed again after it.
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);

/// Listastic's file of kept fields, which Calendar writes too: beside the folder of its local lists.
pub fn extras_path(data_home: &Path) -> PathBuf {
    match std::env::var_os("LISTASTIC_DATA_DIR") {
        Some(lists) => PathBuf::from(lists).with_file_name("eds-extras.txt"),
        None => data_home.join(EXTRAS_DIR).join("eds-extras.txt"),
    }
}

/// What the list keeps, when it keeps no notify time; `None` for a list that does, for which EDS has alarms.
fn kept_caps(source: &Source) -> Option<Caps> {
    // The private EDS of the tests has only local lists; those named here stand in for Google's.
    #[cfg(feature = "rig")]
    if std::env::var("COSMIC_EXT_ALERTS_NO_NOTIFY")
        .is_ok_and(|names| names.split(',').any(|n| n == source.name))
    {
        return Some(Caps::DATE_ONLY);
    }
    Some(Caps::for_backend(&source.backend, true)).filter(|c| !c.notify)
}

/// The task lists whose reminders are timed here: enabled and storing no notify time. `[Alarms] IncludeMe`
/// does not count: EDS writes `false` into every Google task list, and a kept notify time is one the user set.
fn kept_lists(client: &Client) -> Result<Vec<Source>, eds_calendar::Error> {
    Ok(eds_calendar::source::list(&client.raw_sources()?)
        .into_iter()
        .filter(|s| s.kind == Kind::TaskList && s.enabled && kept_caps(s).is_some())
        .collect())
}

pub struct Watch {
    extras_path: PathBuf,
    /// What the file held when last read.
    extras: Extras,
    pub book: Book,
    /// Runs while this service alerts.
    worker: Option<Handle>,
    lists: Vec<Source>,
    /// When the lists are to be read again.
    read_due: Option<Instant>,
    /// How many lists asked for have not answered. Nothing fires from before a change meanwhile.
    reading: usize,
    /// The sources could not be listed, or a list not read; tried again at the next recheck.
    failed: bool,
    /// What the log was last told is failing.
    listing_failed: Spell,
    extras_failed: Spell,
    save_failed: Spell,
    follow_failed: Spell,
    /// The lists that could not be read.
    unread: HashSet<String>,
}

/// Where the worker's replies go.
pub type Replies = Arc<dyn Fn(Reply) + Send + Sync>;

impl Watch {
    pub fn new(extras_path: PathBuf, state_home: &Path) -> Watch {
        Watch {
            extras_path,
            extras: Extras::default(),
            book: Book::load(state_home.join("cosmic-ext-alerts/kept")),
            worker: None,
            lists: Vec::new(),
            read_due: None,
            reading: 0,
            failed: false,
            listing_failed: Spell::default(),
            extras_failed: Spell::default(),
            save_failed: Spell::default(),
            follow_failed: Spell::default(),
            unread: HashSet::new(),
        }
    }

    /// Starts or stops following the lists.
    pub fn enable(&mut self, on: bool, replies: &Replies) {
        if !on {
            self.worker = None;
            self.lists.clear();
            self.read_due = None;
            self.reading = 0;
            self.failed = false;
            self.book.keep_lists(&[]);
            return;
        }
        if self.worker.is_some() {
            return;
        }
        let worker = eds_calendar::start(Config {
            log: Arc::new(crate::library_line),
            answer_each: true,
            ..Config::default()
        });
        let answers = worker.replies().clone();
        let replies = replies.clone();
        std::thread::spawn(move || {
            while let Ok(r) = answers.recv_blocking() {
                replies(r);
            }
        });
        self.worker = Some(worker);
        self.list_sources();
    }

    fn list_sources(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        match Client::connect(None, TIMEOUT).and_then(|c| kept_lists(&c)) {
            Ok(lists) => {
                self.failed = false;
                if self.listing_failed.ends() {
                    info!("lists-recovered", "The task lists are listed again");
                }
                // Sources report many changes, as of their status; only another set of lists is news.
                if self
                    .lists
                    .iter()
                    .map(|s| &s.uid)
                    .eq(lists.iter().map(|s| &s.uid))
                {
                    worker.send(Request::Watch(lists.clone()));
                    self.lists = lists;
                    return;
                }
                debug!(
                    "kept-lists",
                    "{} task list(s) store no notify time",
                    lists.len()
                );
                let uids: Vec<&str> = lists.iter().map(|s| s.uid.as_str()).collect();
                self.book.keep_lists(&uids);
                self.lists = lists;
                // Also starts the watch on the sources themselves.
                worker.send(Request::Watch(self.lists.clone()));
                self.read();
            }
            Err(e) => {
                if self.listing_failed.begins() {
                    warning!("lists-failed", "The task lists could not be listed: {e}");
                }
                self.failed = true;
                // Its watch on the sources says when EDS is back.
                worker.send(Request::Watch(Vec::new()));
            }
        }
    }

    fn read(&mut self) {
        self.read_due = None;
        match Extras::load(&self.extras_path) {
            Ok(extras) => {
                if self.extras_failed.ends() {
                    info!(
                        "kept-recovered",
                        "The reminder times kept here are read again"
                    );
                }
                self.extras = extras;
            }
            Err(e) => {
                if self.extras_failed.begins() {
                    warning!(
                        "kept-unreadable",
                        "The reminder times kept here could not be read: {:?}",
                        e.kind()
                    );
                }
            }
        }
        if let Some(worker) = &self.worker
            && !self.lists.is_empty()
        {
            // All of them at once: a request still waiting is replaced by a newer one.
            worker.send(Request::Tasks(self.lists.clone()));
            self.reading = self.lists.len();
        }
    }

    /// Whether this task list is one followed here.
    pub fn follows(&self, uid: &str) -> bool {
        self.lists.iter().any(|s| s.uid == uid)
    }

    /// Something changed: read after it has settled.
    pub fn changed(&mut self) {
        if self.worker.is_some() {
            self.read_due = Some(Instant::now() + SETTLE);
        }
    }

    pub fn reply(&mut self, reply: Reply) {
        match reply {
            Reply::Tasks(lists) => {
                let here = eds_calendar::local_zone();
                let now = chrono::Utc::now().timestamp();
                for (uid, read) in lists {
                    self.reading = self.reading.saturating_sub(1);
                    let Some(caps) = self.lists.iter().find(|s| s.uid == uid).and_then(kept_caps)
                    else {
                        continue;
                    };
                    let read = match read {
                        Ok(read) => {
                            if self.unread.remove(&uid) && self.unread.is_empty() {
                                info!("read-recovered", "All task lists are read again");
                            }
                            read
                        }
                        Err(e) => {
                            let first = self.unread.is_empty();
                            if self.unread.insert(uid.clone()) && first {
                                warning!("read-failed", "A task list could not be read: {e}");
                            }
                            self.failed = true;
                            continue;
                        }
                    };
                    let todos: Vec<(&str, &str)> = read
                        .todos
                        .iter()
                        .map(|t| (t.uid.as_str(), t.ics.as_str()))
                        .collect();
                    if !caps.repeat {
                        self.follow_uids(&uid, &todos, &here);
                    }
                    let items = kept::items(&uid, &todos, &caps, &self.extras, &here);
                    debug!(
                        "tasks-read",
                        "{} task(s) read, {} reminder(s) to time",
                        todos.len(),
                        items.len()
                    );
                    self.book.set_list(&uid, items, now, &here);
                }
                self.save();
            }
            Reply::Changed(uid) if self.follows(&uid) => self.changed(),
            Reply::SourcesChanged => self.list_sources(),
            _ => {}
        }
    }

    /// Moves what is kept for the reminders of `list` that EDS has since saved under their server's UID, as
    /// Listastic does when it reads the list.
    fn follow_uids(&mut self, list: &str, todos: &[(&str, &str)], here: &impl chrono::TimeZone) {
        let tasks: Vec<_> = todos
            .iter()
            .filter_map(|(uid, text)| kept::parse(list, uid, text, here))
            .collect();
        match waiting::follow(&self.extras_path, list, &tasks) {
            Ok(moved) => {
                if self.follow_failed.ends() {
                    info!("follow-recovered", "New task IDs are followed again");
                }
                if !moved.is_empty()
                    && let Ok(extras) = Extras::load(&self.extras_path)
                {
                    self.extras = extras;
                }
            }
            Err(e) => {
                if self.follow_failed.begins() {
                    warning!(
                        "follow-failed",
                        "The reminder times kept here could not follow a new task ID: {:?}",
                        e.kind()
                    );
                }
            }
        }
    }

    /// The moment `tick` is next to be called.
    pub fn due(&self) -> Option<Instant> {
        self.worker.as_ref()?;
        if self.read_due.is_some() {
            return self.read_due;
        }
        // The answers come as events, after which this is asked again.
        if self.reading > 0 {
            return None;
        }
        self.book.next(&eds_calendar::local_zone()).map(|at| {
            let wait = at * 1000 - chrono::Utc::now().timestamp_millis();
            Instant::now() + Duration::from_millis(wait.max(0) as u64).min(LONGEST)
        })
    }

    /// Reads what has settled and returns the reminders due now, each with whether it was snoozed.
    pub fn tick(&mut self) -> Vec<(Reminder, bool)> {
        if self.worker.is_none() {
            return Vec::new();
        }
        if self.read_due.is_some_and(|t| t <= Instant::now()) {
            self.read();
        }
        // A change is waiting to be read: nothing is shown from what was read before it.
        if self.read_due.is_some() || self.reading > 0 {
            return Vec::new();
        }
        let due = self
            .book
            .fire(chrono::Utc::now().timestamp(), &eds_calendar::local_zone());
        self.save();
        due
    }

    /// The periodic check: tries again what failed. The clock may also have jumped, as after a sleep.
    pub fn recheck(&mut self) {
        if self.failed {
            self.failed = false;
            self.list_sources();
        }
    }

    pub fn save(&mut self) {
        match self.book.save() {
            Ok(_) => {
                if self.save_failed.ends() {
                    info!("save-recovered", "The kept reminders are saved again");
                }
            }
            Err(e) => {
                if self.save_failed.begins() {
                    error!(
                        "save-failed",
                        "The kept reminders could not be saved: {:?}",
                        e.kind()
                    );
                }
            }
        }
    }
}

/// Calls `on_change` each time the file at `path` is written, replaced or removed, on a thread that sleeps
/// in between. The folder is made when it is missing.
pub fn watch_file(path: PathBuf, on_change: impl Fn() + Send + 'static) -> std::io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let (dir, name) = (dir.to_path_buf(), name.as_bytes().to_vec());
    std::fs::create_dir_all(&dir)?;
    let inotify = watch_folder(&dir)?;
    std::thread::Builder::new()
        .name("kept-file".into())
        .spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                // SAFETY: reads into a buffer of the length given.
                let n =
                    unsafe { libc::read(inotify.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                let Ok(n) = usize::try_from(n) else {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    warning!(
                        "watch-failed",
                        "Changes to the reminder times kept here are no longer watched"
                    );
                    return;
                };
                if names(&buf[..n]).any(|n| n == name) {
                    on_change();
                }
            }
        })?;
    Ok(())
}

fn watch_folder(dir: &Path) -> std::io::Result<OwnedFd> {
    let path = CString::new(dir.as_os_str().as_bytes())?;
    // SAFETY: a new descriptor, owned from here on.
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` is open and ours alone.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mask = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_MOVED_FROM;
    // SAFETY: a NUL-terminated path.
    if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(fd)
}

/// The file names in what inotify wrote.
fn names(mut events: &[u8]) -> impl Iterator<Item = &[u8]> {
    const HEAD: usize = std::mem::size_of::<libc::inotify_event>();
    std::iter::from_fn(move || {
        let head = events.get(..HEAD)?;
        // The length of the name is the header's last field.
        let len = u32::from_ne_bytes(head[HEAD - 4..].try_into().ok()?) as usize;
        let name = events.get(HEAD..HEAD + len)?;
        events = &events[HEAD + len..];
        Some(name.split(|b| *b == 0).next().unwrap_or_default())
    })
}
