//! What an app says about itself, the services there are, and an account on one of them.
//!
//! An [`Account`] is a sign-in on its own: nothing in it belongs to an app. What an app adds is in
//! its [`App`], among it the names its keyring entries are filed under.

use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::signin::Config;

/// What an app brings. Changing `mark`, `keyring`, `dav_folder` or `scratch` of a released app
/// makes people sign in or upload again.
#[derive(Debug)]
pub struct App {
    /// The display name, which is also the name of the folder in the person's cloud.
    pub name: &'static str,
    /// SVG, for the page the browser shows.
    pub icon: &'static str,
    /// Google Drive: the private property and value by which the app's folder is found.
    pub mark: (&'static str, &'static str),
    /// Names the keyring entries are filed under: the first is written, all are read and removed.
    pub keyring: &'static [&'static str],
    /// The folder made and synced on Nextcloud when the address names none.
    pub dav_folder: &'static str,
    /// The start of the hidden names the app's scratch files and trash get on a service, `.notes`.
    pub scratch: &'static str,
    /// Which paths a listing holds.
    pub takes: fn(&str) -> bool,
    pub pace: Pace,
}

impl App {
    /// The hidden folder deleted files are moved to, where a service has no trash of its own.
    pub fn trash(&self) -> String {
        format!("{}-trash", self.scratch)
    }
}

/// How often an app syncs.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// The wait after a change here.
    pub after_change: Duration,
    /// The longest time between two runs.
    pub every: Duration,
    /// Whether the window coming to the front starts a run.
    pub on_focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    GoogleDrive,
    OneDrive,
    Dropbox,
    WebDav,
}

impl Service {
    /// The services an app can offer: those this build has a client for, and WebDAV.
    pub fn offered() -> Vec<Service> {
        let mut out = Vec::new();
        if Config::from_build(Service::GoogleDrive).is_ok() {
            out.push(Service::GoogleDrive);
        }
        out.push(Service::WebDav);
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub service: Service,
    /// The server folder of a WebDAV account; empty otherwise, as `user` is.
    pub url: String,
    pub user: String,
}

impl Account {
    /// A stable id, under which the keyring keeps the sign-in.
    pub fn id(&self) -> String {
        match self.service {
            Service::GoogleDrive => "google-drive".into(),
            Service::OneDrive => "onedrive".into(),
            Service::Dropbox => "dropbox".into(),
            Service::WebDav => {
                let of = format!("{}\n{}", self.url.trim_end_matches('/'), self.user);
                let hex: String = Sha256::digest(of.as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                format!("webdav-{}", &hex[..12])
            }
        }
    }
}
