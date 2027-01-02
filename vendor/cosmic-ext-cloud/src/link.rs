//! The sync thread: sign-in, keyring, timing and one run at a time around the app's [`Job`].
//!
//! A window holds a [`Link`] and draws what its [`Event`]s say. A run without a window is [`once`].
//! The app keeps the [`Account`]; the secret of it is in the keyring and nowhere else.
//!
//! A sign-in the service refused is tried again 1, 5, 30 and 120 minutes after each refusal in a
//! row, then not until a new sign-in or [`Link::sync_now`]. Sending a refused password again and
//! again gets a computer turned away by its server.

use std::fmt;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use cosmic_ext_log::warning;

use crate::app::{Account, App, Service};
use crate::drive::{Drive, Urls};
use crate::remote::{self, Remote};
use crate::signin::{Config, Handle, Page, Renewed, Session};
use crate::webdav::{self, WebDav};

mod control;
mod keys;
mod memo;
mod run;
#[cfg(test)]
mod tests;

pub use run::once;

/// What Google is asked for: the files the app made, and no others.
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

/// The app's side of a run. All calls come from one thread, never two at a time.
pub trait Job: Send {
    /// A new connection to the account.
    fn connected(&mut self, remote: Box<dyn Remote + Send>);
    /// One sync. Blocks.
    fn run(&mut self) -> Result<Done, Stop>;
    /// Disconnected: forget what was synced. What is here and there stays.
    fn forget(&mut self);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// Changes here that are not there yet.
    pub waiting: usize,
    /// Files that could not be synced.
    pub failed: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Remote(remote::Error),
    /// The app has a question or a reason of its own and shows its own words. The text names it
    /// for the app and holds nothing private.
    App(&'static str),
    /// Something here failed. The text is never logged.
    Local(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    SigningIn,
    Syncing,
    /// Unix seconds of the run.
    Synced {
        at: i64,
        failed: usize,
    },
    Waiting(usize),
    Offline,
    SignedOut,
    Full,
    /// The keyring is locked or did not answer: whether a sign-in is stored is not known.
    NoKeyring,
    Paused(&'static str),
    Failed,
}

/// Why a sign-in did not work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// This build has no client for the service.
    Unavailable,
    TimedOut,
    /// The person said no in the browser.
    Denied,
    Offline,
    /// The server refused the user name or password.
    Password,
    /// The server's certificate is not one this computer trusts.
    Certificate,
    /// The address would send the password unencrypted, or holds a password itself.
    Address,
    /// There is no folder at the address.
    NotFound,
    /// The keyring could not take the sign-in.
    Keyring,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The app opens this in the browser.
    OpenUrl(String),
    /// The account to keep, or `None` to keep none.
    Account(Option<Account>),
    State(State),
    Refused(Why),
}

/// A password or token on its way to the keyring. Its `Debug` text holds nothing of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// How a run without a window ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Once {
    /// No sign-in is stored.
    NotConnected,
    /// The keyring is locked or did not answer.
    NoKeyring,
    /// The sign-in was refused lately and is not to be sent again yet.
    Waiting,
    Ran(Result<Done, Stop>),
}

/// A connection to an account.
struct Connection {
    remote: Box<dyn Remote + Send>,
    /// The secret as it is now; a service can replace it during a run.
    secret: Box<dyn Fn() -> String + Send>,
}

type Connect = dyn Fn(&Setup, &Account, &str, Renewed) -> Option<Connection> + Send + Sync;

/// What [`Link::open`] and [`once`] are given.
#[derive(Clone)]
pub struct Setup {
    pub app: &'static App,
    /// A small file of the library's beside the app's state: when the sign-in was last refused,
    /// which fault the log was told last, and whether [`Job::forget`] is still owed. No secret.
    pub memo: PathBuf,
    /// What the browser shows at the end of a sign-in.
    pub page: Page,
    /// Google's client and addresses, `None` in a build without one.
    pub google: Option<(Config, Urls)>,
    keys: Arc<dyn keys::Keys>,
    connect: Arc<Connect>,
    now: Arc<dyn Fn() -> SystemTime + Send + Sync>,
}

impl Setup {
    pub fn new(app: &'static App, memo: PathBuf, page: Page) -> Setup {
        Setup {
            app,
            memo,
            page,
            google: Config::from_build(Service::GoogleDrive)
                .ok()
                .map(|c| (c, Urls::default())),
            keys: Arc::new(keys::Keyring),
            connect: Arc::new(connect),
            now: Arc::new(SystemTime::now),
        }
    }
}

/// The client of `account`'s service, or `None` when this build cannot reach it.
fn connect(setup: &Setup, account: &Account, secret: &str, renewed: Renewed) -> Option<Connection> {
    match account.service {
        Service::GoogleDrive => {
            let (config, urls) = setup.google.clone()?;
            let mut session = Session::new(config, secret);
            session.on_renewed(renewed);
            let session = Handle::from(session);
            let remote = Drive::new(setup.app, session.clone(), urls, None);
            Some(Connection {
                remote: Box::new(remote),
                secret: Box::new(move || session.refresh_token()),
            })
        }
        Service::WebDav if !unsafe_address(&account.url) => {
            let mut remote = WebDav::new(setup.app, &account.url, &account.user, secret);
            // Nextcloud and ownCloud change a folder's ETag when anything below it changes.
            remote.folder_etags = account.url.contains("/remote.php/");
            let secret = secret.to_string();
            Some(Connection {
                remote: Box::new(remote),
                secret: Box::new(move || secret.clone()),
            })
        }
        Service::WebDav | Service::OneDrive | Service::Dropbox => None,
    }
}

fn unsafe_address(url: &str) -> bool {
    webdav::is_plain_http(url) || webdav::has_userinfo(url)
}

/// A window's hold on the sync thread. None of its calls blocks, except [`Link::close`].
pub struct Link {
    to: Sender<control::Msg>,
    /// What the last [`Event::Account`] said.
    account: Arc<Mutex<Option<Option<Account>>>>,
}

impl Link {
    /// Starts the thread, and a run when there is an account. `tell` is called on that thread
    /// and must not block it.
    pub fn open(
        setup: Setup,
        account: Option<Account>,
        job: Box<dyn Job>,
        tell: impl Fn(Event) + Send + 'static,
    ) -> Link {
        let (to, from) = mpsc::channel();
        let said = Arc::new(Mutex::new(None));
        let last = said.clone();
        let tell = move |event: Event| {
            if let Event::Account(account) = &event {
                *last.lock().unwrap_or_else(PoisonError::into_inner) = Some(account.clone());
            }
            tell(event);
        };
        control::start(setup, account, job, Box::new(tell), to.clone(), from);
        Link { to, account: said }
    }

    fn send(&self, msg: control::Msg) {
        if self.to.send(msg).is_err() {
            warning!("sync-failed", "The sync thread is gone");
        }
    }

    /// Takes `account` as the app's when its sign-in is stored and no account is set, for an app
    /// that has a sign-in from before it kept accounts. [`Event::Account`] says so.
    pub fn adopt(&self, account: Account) {
        self.send(control::Msg::Adopt(account));
    }

    /// Signs in in the browser, also to sign in again.
    pub fn connect(&self, service: Service) {
        self.send(control::Msg::Connect(service));
    }

    /// Signs in to a Nextcloud or other WebDAV server, also with a new password.
    pub fn connect_server(&self, url: String, user: String, password: Secret) {
        self.send(control::Msg::ConnectServer(url, user, password));
    }

    /// Ends the wait for the browser or the server.
    pub fn cancel(&self) {
        self.send(control::Msg::Cancel);
    }

    /// Removes the sign-in at once; [`Job::forget`] follows when no run is going.
    pub fn disconnect(&self) {
        self.send(control::Msg::Disconnect);
    }

    /// A run now, also after a refused sign-in.
    pub fn sync_now(&self) {
        self.send(control::Msg::SyncNow);
    }

    /// Something here changed.
    pub fn changed(&self) {
        self.send(control::Msg::Changed);
    }

    /// The window came to the front.
    pub fn focused(&self) {
        self.send(control::Msg::Focused);
    }

    /// Waits up to `limit` for a keyring write and a running job, for a window about to close.
    /// Returns what the last [`Event::Account`] said, if there was one: the app may not have
    /// handled it, and is to keep that account.
    #[must_use]
    pub fn close(self, limit: Duration) -> Option<Option<Account>> {
        let (done, waited) = mpsc::channel();
        self.send(control::Msg::Close(Some(done)));
        if waited.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
            warning!("sync-unfinished", "Sync had not ended when closing");
        }
        self.account
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.to.send(control::Msg::Close(None));
    }
}
