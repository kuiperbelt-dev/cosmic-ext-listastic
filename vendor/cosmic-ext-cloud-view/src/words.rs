//! Which words and which icon a state gets.

use cosmic_ext_cloud::app::{Account, App, Service};
use cosmic_ext_cloud::link::{State, Why};
use cosmic_ext_cloud::signin::{Page, Words};

use crate::fl::fl;

pub(crate) const ARROWS: &str = "emblem-synchronizing-symbolic";
pub(crate) const DONE: &str = "emblem-ok-symbolic";
pub(crate) const OFFLINE: &str = "network-disconnected-symbolic";
pub(crate) const WARNING: &str = "dialog-warning-symbolic";

pub(crate) fn is_nextcloud(account: &Account) -> bool {
    account.url.contains("/remote.php/")
}

/// What the account is called. A WebDAV server is Nextcloud when its address says so.
pub fn service_name(account: &Account) -> String {
    match account.service {
        Service::WebDav if is_nextcloud(account) => fl!("nextcloud"),
        service => kind_name(service),
    }
}

pub(crate) fn kind_name(service: Service) -> String {
    match service {
        Service::GoogleDrive => fl!("google-drive"),
        Service::OneDrive => fl!("onedrive"),
        Service::Dropbox => fl!("dropbox"),
        Service::WebDav => fl!("webdav"),
    }
}

/// How an account stands, in one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub icon: &'static str,
    pub words: String,
    /// Something is wrong that the person should see.
    pub warns: bool,
    /// Whether the icon turns.
    pub turns: bool,
}

impl Line {
    fn new(icon: &'static str, words: String) -> Line {
        Line {
            icon,
            words,
            warns: icon == WARNING,
            turns: false,
        }
    }
}

/// The sidebar's line, or `None` when there is nothing to say: no account, or a sign-in under way.
/// `paused` gives the app's words for the reason of [`State::Paused`].
pub fn line(
    state: &State,
    account: Option<&Account>,
    paused: &dyn Fn(&'static str) -> String,
) -> Option<Line> {
    // Before there is an account, only the keyring can keep a stored sign-in from being found.
    let Some(account) = account else {
        return matches!(state, State::NoKeyring)
            .then(|| Line::new(WARNING, fl!("keyring-locked")));
    };
    let service = service_name(account);
    Some(match state {
        State::Off | State::SigningIn => return None,
        State::Syncing => Line {
            turns: true,
            ..Line::new(ARROWS, fl!("line-syncing", service = service))
        },
        State::Synced { failed: 0, .. } => Line::new(DONE, fl!("line-synced", service = service)),
        &State::Synced { failed, .. } => Line::new(WARNING, fl!("not-taken", count = failed)),
        &State::Waiting(n) => Line::new(ARROWS, fl!("waiting", count = n)),
        State::Offline => Line::new(OFFLINE, fl!("line-offline", service = service)),
        State::SignedOut => Line::new(WARNING, fl!("line-signed-out", service = service)),
        State::Full => Line::new(WARNING, fl!("full", service = service)),
        State::NoKeyring => Line::new(WARNING, fl!("keyring-locked")),
        State::Paused(reason) => Line::new(WARNING, paused(reason)),
        State::Failed => Line::new(WARNING, fl!("line-failed", service = service)),
    })
}

/// Why a sign-in to `service` did not work.
pub(crate) fn why(why: Why, service: Service) -> String {
    match why {
        Why::Unavailable => fl!("why-unavailable"),
        Why::TimedOut => fl!("why-timed-out"),
        Why::Denied => fl!("why-denied"),
        Why::Offline if service == Service::WebDav => fl!("why-offline-server"),
        Why::Offline => fl!("why-offline", service = kind_name(service)),
        Why::Password => fl!("why-password"),
        Why::Certificate => fl!("why-certificate"),
        Why::Address => fl!("why-address"),
        Why::NotFound => fl!("why-not-found"),
        Why::Keyring => fl!("why-keyring"),
        Why::Other => fl!("why-other"),
    }
}

/// The page the browser shows at the end of a sign-in, for [`Setup::new`](cosmic_ext_cloud::link::Setup::new).
/// Google Drive is the one service that signs in in the browser.
pub fn page(app: &App) -> Page {
    let service = kind_name(Service::GoogleDrive);
    let again = fl!("page-again", app = app.name);
    Page {
        icon: app.icon,
        signed_in: Words {
            title: fl!("page-connected", service = service),
            text: fl!("page-go-back", app = app.name),
        },
        denied: Words {
            title: fl!("why-denied"),
            text: again.clone(),
        },
        failed: Words {
            title: fl!("why-other"),
            text: again,
        },
    }
}
