//! The exchange of the kept fields (see `reminders_core::extras`) with a file in the person's Google Drive or on
//! their Nextcloud or other WebDAV server, so that times, repeats, flags and sections are the same on every
//! computer. `reminders_core::shared` merges; this module moves the file and is the app's side of
//! `cosmic-ext-cloud`, which signs in and decides when to run. [`Exchange`] is that: the open window has one, and
//! `--sync-extras` makes one with no window.
//!
//! Beside the extras are the state file (`EXCHANGE_STATE`), with what the last exchange left on both sides, and
//! `eds-extras-shared.lock`, which one exchange at a time holds. No call to the service is made while the extras
//! themselves are locked.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;
use cosmic_ext_cloud::link::{Done, Job, Once, Setup, Stop};
use cosmic_ext_cloud::remote::{self, Cond, Error, Remote};
use cosmic_ext_cloud::signin::Page;
use cosmic_ext_cloud::{Account, App, Pace, Service};
use cosmic_ext_log::{debug, info, warning};
use eds_calendar::alerts::EXCHANGE_STATE;
use eds_calendar::{Kind, Source};
use reminders_core::Extras;
use reminders_core::settings::{Settings, SyncAccount};
use reminders_core::shared::{Lists, Shared, Unreadable, merge};
use reminders_core::store::replace_file;
use serde_json::{Value, json};

const FILE: &str = "listastic-extras.json";
/// Looks at the file in one exchange before it gives way to whoever keeps writing.
const ROUNDS: u32 = 4;

/// What Listastic is to the cloud library. The mark, the keyring name and the folder name find the sign-in and
/// the file that are already there.
pub static APP: App = App {
    name: crate::APP_NAME,
    icon: include_str!("../res/dev.kuiperbelt.Listastic.svg"),
    mark: ("listastic", "root"),
    keyring: &["cosmic-ext-listastic"],
    dav_folder: "Listastic",
    scratch: ".listastic",
    takes: |path| path == FILE,
    pace: Pace {
        after_change: Duration::from_secs(5),
        every: Duration::from_secs(5 * 60),
        on_focus: true,
    },
};

/// The account of a sign-in made before the settings named one.
pub fn google_drive() -> Account {
    Account {
        service: Service::GoogleDrive,
        url: String::new(),
        user: String::new(),
    }
}

/// The account the settings name.
pub fn account_of(kept: &SyncAccount) -> Option<Account> {
    let service = match kept.service.as_str() {
        "google-drive" => Service::GoogleDrive,
        "webdav" => Service::WebDav,
        _ => return None,
    };
    Some(Account {
        service,
        url: kept.url.clone(),
        user: kept.user.clone(),
    })
}

/// What the settings keep of `account`.
pub fn kept_of(account: &Account) -> Option<SyncAccount> {
    let service = match account.service {
        Service::GoogleDrive => "google-drive",
        Service::WebDav => "webdav",
        Service::OneDrive | Service::Dropbox => return None,
    };
    Some(SyncAccount {
        service: service.into(),
        url: account.url.clone(),
        user: account.user.clone(),
    })
}

/// What the library is given, with `page` for the end of a sign-in in the browser.
pub fn setup(extras: &Path, page: Page) -> Setup {
    #[allow(unused_mut)]
    let mut setup = Setup::new(&APP, extras.with_file_name("eds-extras-link.json"), page);
    // Only a debug build can be sent elsewhere, and only to this computer.
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("LISTASTIC_TEST_GOOGLE")
        && base.starts_with("http://127.0.0.1:")
        && let Some((config, urls)) = &mut setup.google
    {
        config.token_url = format!("{base}/token");
        urls.api = format!("{base}/api");
        urls.upload = format!("{base}/upload");
    }
    setup
}

/// Where the state of the exchange is kept. It is there once this computer has exchanged, and the alerts
/// service starts an exchange only where it is.
pub fn state_path(extras: &Path) -> PathBuf {
    extras.with_file_name(EXCHANGE_STATE)
}

/// Held by one exchange at a time, until dropped.
fn lock(extras: &Path) -> io::Result<std::fs::File> {
    std::fs::create_dir_all(extras.parent().unwrap_or(Path::new(".")))?;
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(extras.with_file_name("eds-extras-shared.lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// Forgets what was exchanged, for Disconnect. What is kept here and on the service stays, and a later exchange
/// adds the two together.
pub fn forget(extras: &Path) -> io::Result<()> {
    // An exchange that is running writes the state again when it ends.
    let _one = lock(extras)?;
    match std::fs::remove_file(state_path(extras)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// How an exchange ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No list here is one of Google's or Microsoft's, so nothing was looked at.
    NoLists,
    /// Both sides have the same. `sent` says the file on the service was written, `taken` that something from it
    /// came in here.
    Done { sent: bool, taken: bool },
}

/// The line for the system log after an exchange: at info only when something moved.
fn log_done(sent: bool, taken: bool) {
    match (sent, taken) {
        (true, true) => info!("sync-done", "Exchanged kept fields, both ways"),
        (true, false) => info!("sync-done", "Sent kept fields"),
        (false, true) => info!("sync-done", "Took in kept fields"),
        (false, false) => debug!("sync-done", "Nothing to exchange"),
    }
}

#[derive(Debug)]
pub enum Trouble {
    Remote(Error),
    /// The file on the service is left as it is, and nothing here is changed.
    Unreadable(Unreadable),
    Local(io::Error),
}

impl From<Error> for Trouble {
    fn from(e: Error) -> Trouble {
        Trouble::Remote(e)
    }
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Trouble {
        Trouble::Local(e)
    }
}

impl From<Trouble> for Stop {
    fn from(trouble: Trouble) -> Stop {
        match trouble {
            Trouble::Remote(e) => {
                debug!("sync-failed", "The service: {e}");
                Stop::Remote(e)
            }
            Trouble::Unreadable(why) => {
                debug!("sync-failed", "The synced file was left alone: {why:?}");
                Stop::App(match why {
                    Unreadable::Newer => "newer",
                    Unreadable::Broken => "unreadable",
                })
            }
            Trouble::Local(e) => {
                debug!("sync-failed", "The kept fields: {:?}", e.kind());
                Stop::Local("the kept fields".into())
            }
        }
    }
}

/// The content of the state file.
#[derive(Default)]
struct State {
    /// The account `file`, `rev` and `base` belong to, as [`Account::id`] says.
    account: String,
    /// The folder on Drive.
    folder: Option<String>,
    /// The id of the file on Drive that `base` was left on; on another one the base says nothing. Empty where the
    /// service has no ids.
    file: String,
    /// The content of the file when last seen, and its revision, so that it is downloaded only when it changes.
    text: String,
    rev: String,
    base: Option<Shared>,
    /// Whether the server refuses a write whose condition fails, and when it was asked (Unix seconds).
    probed: Option<(bool, u64)>,
}

/// How long what a server said about write conditions holds.
const PROBE_HOLDS: u64 = 7 * 24 * 60 * 60;

impl State {
    /// A state that is missing or broken counts as none: both sides are then added together. One that names no
    /// account is Google Drive's.
    fn load(path: &Path) -> io::Result<State> {
        let text = match std::fs::read(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(State::default()),
            Err(e) => return Err(e),
        };
        let v: Value = serde_json::from_slice(&text).unwrap_or_default();
        let s = |key: &str| v[key].as_str().unwrap_or_default().to_string();
        Ok(State {
            account: v["account"]
                .as_str()
                .map_or_else(|| google_drive().id(), str::to_string),
            folder: v["folder"].as_str().map(str::to_string),
            file: s("file"),
            text: s("drive"),
            rev: s("rev"),
            base: Shared::parse(&s("base")).ok(),
            probed: v["honored"].as_bool().zip(v["probed"].as_u64()),
        })
    }

    /// Leaves the file alone when it holds this already, as it is watched.
    fn save(&self, path: &Path) -> io::Result<()> {
        let text = json!({
            "account": self.account,
            "folder": self.folder,
            "file": self.file,
            "drive": self.text,
            "rev": self.rev,
            "base": self.base.as_ref().map(Shared::to_text),
            "honored": self.probed.map(|(honored, _)| honored),
            "probed": self.probed.map(|(_, at)| at),
        })
        .to_string();
        if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
            return Ok(());
        }
        replace_file(path, &text)
    }
}

/// What the service remembers about its folder.
fn folder_of(remote: &dyn Remote) -> Option<String> {
    let state: Value = serde_json::from_str(&remote.state()?).ok()?;
    state["folder"].as_str().map(str::to_string)
}

fn parse(data: &[u8]) -> Result<Shared, Unreadable> {
    std::str::from_utf8(data)
        .map_err(|_| Unreadable::Broken)
        .and_then(Shared::parse)
}

/// Merges what the service holds into the extras at `path`, and returns what belongs on the service and in the
/// base.
fn take(
    path: &Path,
    base: Option<&Shared>,
    theirs: Option<&Shared>,
    lists: &Lists,
    dates: &BTreeMap<String, NaiveDate>,
) -> io::Result<(Shared, Shared, bool)> {
    let mut out = None;
    Extras::update(path, |extras| {
        let merged = merge(extras, base, theirs, lists, dates);
        let taken = theirs.is_some() && merged.extras.to_text() != extras.to_text();
        *extras = merged.extras;
        out = Some((merged.drive, merged.base, taken));
    })?;
    out.ok_or_else(|| io::Error::other("the extras were not merged"))
}

/// Writes the file. A server that ignores the condition of a write is found out first, and then looked at just
/// before each one. `probed` holds its answer, asked again after `PROBE_HOLDS`.
fn send(
    remote: &mut dyn Remote,
    probed: &mut Option<(bool, u64)>,
    data: &[u8],
    cond: &Cond,
) -> remote::Result<remote::Written> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let held = probed.filter(|(_, at)| now.checked_sub(*at).is_some_and(|age| age < PROBE_HOLDS));
    let honored = match held {
        Some((honored, _)) => honored,
        None => {
            let honored = remote.probe_conditions()?;
            *probed = Some((honored, now));
            honored
        }
    };
    remote.check_conditions_first(!honored);
    remote.put(FILE, data, cond, None)
}

/// One exchange of the extras at `extras` with `remote`, the account `account`. `lists` are the lists here that
/// have an id at their server, and `dates` the date each of their reminders has now, by UID. Blocks on the
/// network.
pub fn exchange(
    remote: &mut dyn Remote,
    account: &str,
    extras: &Path,
    lists: &Lists,
    dates: &BTreeMap<String, NaiveDate>,
) -> Result<Outcome, Trouble> {
    // Before all lists are known, a base would be left without their series and sections.
    if lists.is_empty() {
        return Ok(Outcome::NoLists);
    }
    let _one = lock(extras)?;
    let path = state_path(extras);
    let mut state = State::load(&path)?;
    if state.account != account {
        state = State {
            account: account.into(),
            ..State::default()
        };
    }
    if folder_of(remote).is_none()
        && let Some(folder) = &state.folder
    {
        remote.restore(&json!({ "folder": folder }).to_string());
    }
    let (mut sent, mut taken) = (false, false);
    for _ in 0..ROUNDS {
        // Drive lets two files share a name, and the oldest one counts: it is asked for by name each time.
        remote.restore_file(FILE, "");
        let found = remote.look(FILE)?;
        let id = remote.file_state(FILE).unwrap_or_default();
        let same = found.is_some() && id == state.file;
        let (text, theirs, rev) = match found {
            Some(entry) => {
                let (data, rev) = if same && entry.etag == state.rev {
                    (state.text.clone().into_bytes(), entry.etag)
                } else {
                    let content = remote.get(FILE)?;
                    (content.data, content.rev)
                };
                let theirs = parse(&data).map_err(Trouble::Unreadable)?;
                let text = String::from_utf8_lossy(&data).into_owned();
                (text, Some(theirs), Some(rev))
            }
            None => (String::new(), None, None),
        };
        let base = state.base.as_ref().filter(|_| same);
        let (merged, left, came) = take(extras, base, theirs.as_ref(), lists, dates)?;
        taken |= came;
        state.folder = folder_of(remote);
        if theirs.as_ref() == Some(&merged) {
            state.file = id;
            state.text = text;
            state.rev = rev.unwrap_or_default();
            state.base = Some(left);
            state.save(&path)?;
            return Ok(Outcome::Done { sent, taken });
        }
        // What the service has is now here too. Kept before the write: should that fail, what arrived is not
        // taken for new again, over a change made to it since.
        if let (Some(theirs), Some(rev)) = (&theirs, &rev) {
            state.file = id;
            state.text = text;
            state.rev = rev.clone();
            state.base = Some(theirs.clone().stamped(&left));
            state.save(&path)?;
        }
        let ours = merged.to_text();
        let cond = rev.map_or(Cond::Absent, Cond::Match);
        // Saved by someone else since the look, and nothing was sent.
        let written = match send(remote, &mut state.probed, ours.as_bytes(), &cond) {
            Err(Error::Changed) => continue,
            written => written?,
        };
        sent = true;
        if let Some(under) = written.overwritten {
            // Someone saved between the look and the write. What both started from is `theirs`.
            let other = match parse(&under.data) {
                Ok(other) => other,
                // A file this program cannot read is put back.
                Err(why) => {
                    send(
                        remote,
                        &mut state.probed,
                        &under.data,
                        &Cond::Match(written.rev),
                    )?;
                    return Err(Trouble::Unreadable(why));
                }
            };
            let ancestor = theirs.map(|t| t.stamped(&left));
            taken |= take(extras, ancestor.as_ref(), Some(&other), lists, dates)?.2;
        }
        // The next look finds both sides equal, or sends what the other save lacks. After a first upload it
        // also finds an older file that another computer made at the same time.
        state.file = remote.file_state(FILE).unwrap_or_default();
        state.text = ours;
        state.rev = written.rev;
        state.base = Some(left);
        state.save(&path)?;
    }
    Err(Error::Offline("the file keeps changing".into()).into())
}

/// What the server calls `source`, when it is an enabled task list that takes part.
fn server_id(source: &Source) -> Option<String> {
    if source.kind != Kind::TaskList || !source.enabled {
        return None;
    }
    // The private EDS of the tests has only local lists: with a pretend Drive or server, those it names as keeping
    // only dates have a made-up id at a made-up server.
    #[cfg(debug_assertions)]
    if std::env::var_os("LISTASTIC_TEST_GOOGLE").is_some()
        && std::env::var("LISTASTIC_DATE_ONLY")
            .is_ok_and(|named| named.split(',').any(|uid| uid == source.uid))
    {
        return Some(format!("rig::{}", source.uid));
    }
    Some(source.server_id.clone()).filter(|id| !id.is_empty())
}

/// The lists among `sources` that take part.
pub fn shared_lists(sources: &[Source]) -> Lists {
    let mut lists = Lists::default();
    for s in sources {
        if let Some(id) = server_id(s) {
            lists.add(&s.uid, &id, &crate::eds_store::caps_of(s, true));
        }
    }
    lists
}

/// The limit for each call to EDS; it answers for a list it has not held before only once all of it has come.
const EDS_TIMEOUT: Duration = Duration::from_secs(3 * 60);

fn eds_sources() -> Result<(eds_calendar::Client, Vec<Source>), eds_calendar::Error> {
    let eds = eds_calendar::Client::connect(None, EDS_TIMEOUT)?;
    let sources = eds.sources()?;
    Ok((eds, sources))
}

fn uids(sources: &[Source]) -> BTreeSet<String> {
    let taking = sources.iter().filter(|s| server_id(s).is_some());
    taking.map(|s| s.uid.clone()).collect()
}

/// The UIDs of the lists here that take part, or `None` when EDS does not answer. Blocks.
pub fn taking_part() -> Option<BTreeSet<String>> {
    eds_sources().ok().map(|(_, sources)| uids(&sources))
}

/// The date each reminder of the lists that take part has, as far as the list can be read.
fn read_dates(eds: &eds_calendar::Client, sources: &[Source]) -> BTreeMap<String, NaiveDate> {
    let mut dates = BTreeMap::new();
    for source in sources.iter().filter(|s| server_id(s).is_some()) {
        let Ok(read) = eds.read_tasks(source) else {
            continue;
        };
        for todo in &read.todos {
            if let Ok(task) = reminders_core::ical::parse_todo(&todo.ics)
                && let Some(due) = task.due
            {
                dates.insert(todo.uid.clone(), due.date());
            }
        }
    }
    dates
}

/// Listastic's side of a run.
pub struct Exchange {
    extras: PathBuf,
    /// The id of the account the library connects to.
    account: Box<dyn Fn() -> String + Send>,
    connected: Option<(String, Box<dyn Remote + Send>)>,
    /// Hears which lists take part, at each run.
    lists: Box<dyn FnMut(BTreeSet<String>) + Send>,
}

impl Exchange {
    pub fn new(
        extras: PathBuf,
        account: impl Fn() -> String + Send + 'static,
        lists: impl FnMut(BTreeSet<String>) + Send + 'static,
    ) -> Exchange {
        Exchange {
            extras,
            account: Box::new(account),
            connected: None,
            lists: Box::new(lists),
        }
    }
}

impl Job for Exchange {
    fn connected(&mut self, remote: Box<dyn Remote + Send>) {
        self.connected = Some(((self.account)(), remote));
    }

    fn run(&mut self) -> Result<Done, Stop> {
        let (eds, sources) = eds_sources().map_err(|e| {
            debug!("sync-failed", "Evolution Data Server did not answer: {e}");
            Stop::Local("Evolution Data Server did not answer".into())
        })?;
        (self.lists)(uids(&sources));
        let Some((account, remote)) = &mut self.connected else {
            return Err(Stop::Local("not connected".into()));
        };
        let dates = read_dates(&eds, &sources);
        let lists = shared_lists(&sources);
        let outcome = exchange(remote.as_mut(), account, &self.extras, &lists, &dates)?;
        if let Outcome::Done { sent, taken } = outcome {
            log_done(sent, taken);
        }
        Ok(Done::default())
    }

    fn forget(&mut self) {
        self.connected = None;
        if let Err(e) = forget(&self.extras) {
            warning!("sign-out-failed", "The kept fields: {:?}", e.kind());
        }
    }
}

/// `--sync-extras`: one exchange, and the exit status. It asks nothing and opens nothing, and says nothing when
/// this computer is not connected, the keyring is locked or the service cannot be reached.
pub fn run() -> i32 {
    let extras = crate::app::extras_path();
    let settings = std::fs::read_to_string(crate::app::settings_path())
        .map(|text| Settings::from_text(&text))
        .unwrap_or_default();
    // With none named, a sign-in to Google Drive may be stored from before the settings named accounts.
    let account = settings
        .sync
        .as_ref()
        .and_then(account_of)
        .unwrap_or_else(google_drive);
    let setup = setup(&extras, Page::default());
    if account.service == Service::GoogleDrive && setup.google.is_none() {
        return 0;
    }
    let id = account.id();
    let mut job = Exchange::new(extras, move || id.clone(), |_| {});
    match cosmic_ext_cloud::link::once(&setup, &account, &mut job) {
        Once::NotConnected | Once::NoKeyring | Once::Waiting => 0,
        Once::Ran(Ok(_) | Err(Stop::Remote(Error::Offline(_)))) => 0,
        Once::Ran(Err(_)) => 1,
    }
}
