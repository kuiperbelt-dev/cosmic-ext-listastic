//! Sync in the window: the section in Settings and the line in the sidebar, both of `cosmic-ext-cloud-view`, and
//! the hold on the library's thread, which signs in and runs [`Exchange`].
//!
//! The window can close at any moment: every file an exchange writes is replaced whole, and an exchange that
//! stopped halfway is made up by the next one.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cosmic::iced::futures::stream;
use cosmic_ext_cloud::link::{Event, Link, State};
use cosmic_ext_cloud_view::{self as cloud_view, Panel};
use reminders_core::extras::Stamp;
use reminders_core::settings::SyncAccount;

use super::*;
use crate::exchange::{self, APP, Exchange};

/// How often the extras file is looked at for a change.
const LOOK: Duration = Duration::from_secs(1);
/// How long closing the window waits for the keyring and a running exchange.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub enum Msg {
    Panel(cloud_view::Message),
    Event(Event),
    /// The lists that take part.
    Lists(BTreeSet<String>),
    /// The extras file was written.
    Changed,
}

pub struct Syncing {
    /// `None` where nothing is synced: the demo and the file lists.
    link: Option<Link>,
    pub panel: Panel,
    /// The lists that take part, by UID.
    lists: BTreeSet<String>,
    /// This computer had exchanged before the window opened.
    exchanged: bool,
    tell: Option<async_channel::Sender<Msg>>,
}

impl Default for Syncing {
    fn default() -> Syncing {
        Syncing {
            link: None,
            panel: Panel::new(None),
            lists: BTreeSet::new(),
            exchanged: false,
            tell: None,
        }
    }
}

/// The words for why an exchange waits.
pub fn paused(reason: &str) -> String {
    match reason {
        "newer" => fl!("sync-update"),
        _ => fl!("sync-unreadable"),
    }
}

impl Syncing {
    /// Whether Settings has the section: a list here needs it, or an account is connected.
    pub fn shown(&self) -> bool {
        self.link.is_some() && (!self.lists.is_empty() || self.panel.account().is_some())
    }

    /// Whether the sidebar has its line. Before an account is taken over, only a computer that has exchanged can
    /// have one whose sign-in the keyring keeps to itself.
    pub fn lined(&self) -> bool {
        self.link.is_some() && (self.panel.account().is_some() || self.exchanged)
    }

    /// Whether what is kept here for the list goes to the other computers.
    pub fn carries(&self, list: &str) -> bool {
        self.panel.account().is_some()
            && *self.panel.state() != State::SignedOut
            && self.lists.contains(list)
    }

    /// Starts the library's thread for the account the settings name, or else the one signed in before they named
    /// any.
    pub(super) fn start(&mut self, settings: &Settings) -> Task<Message> {
        let extras = extras_path();
        let account = settings.sync.as_ref().and_then(exchange::account_of);
        let setup = exchange::setup(&extras, cloud_view::page(&APP));
        let google = setup.google.is_some();
        let (tell, told) = async_channel::unbounded();
        let id = Arc::new(Mutex::new(
            account.as_ref().map(|a| a.id()).unwrap_or_default(),
        ));
        let (current, lists) = (id.clone(), tell.clone());
        let job = Exchange::new(
            extras.clone(),
            move || {
                current
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
            },
            move |found| {
                let _ = lists.try_send(Msg::Lists(found));
            },
        );
        let events = tell.clone();
        let link = Link::open(setup, account.clone(), Box::new(job), move |event| {
            // Set here, before the library runs the job for the new account.
            if let Event::Account(Some(account)) = &event {
                *id.lock().unwrap_or_else(PoisonError::into_inner) = account.id();
            }
            let _ = events.try_send(Msg::Event(event));
        });
        if account.is_none() && google {
            link.adopt(exchange::google_drive());
        }
        self.exchanged = exchange::state_path(&extras).exists();
        self.panel = Panel::new(account);
        self.link = Some(link);
        self.tell = Some(tell.clone());
        self.look();
        // An exchange's own write is seen too: the exchange that follows finds both sides equal and writes
        // nothing.
        std::thread::spawn(move || {
            let mut seen = Stamp::of(&extras);
            loop {
                std::thread::sleep(LOOK);
                let stamp = Stamp::of(&extras);
                if stamp != seen {
                    seen = stamp;
                    if tell.try_send(Msg::Changed).is_err() {
                        return;
                    }
                }
            }
        });
        cosmic::task::stream(stream::unfold(told, |told| async move {
            let msg = told.recv().await.ok()?;
            Some((Message::Sync(msg), told))
        }))
        .map(cosmic::Action::App)
    }

    /// Asks which lists take part, for the section about to be shown: without an account no exchange says.
    pub(super) fn look(&self) {
        let Some(tell) = self.tell.clone() else {
            return;
        };
        std::thread::spawn(move || {
            if let Some(lists) = exchange::taking_part() {
                let _ = tell.try_send(Msg::Lists(lists));
            }
        });
    }

    pub(super) fn focused(&self) {
        if let Some(link) = &self.link {
            link.focused();
        }
    }

    /// Waits for the sign-in to be written, for a window about to close. Returns the account the settings
    /// are to name, when the library said one.
    pub(super) fn finish(&mut self) -> Option<Option<SyncAccount>> {
        let account = self.link.take()?.close(CLOSE_LIMIT)?;
        Some(account.as_ref().and_then(exchange::kept_of))
    }
}

impl App {
    pub(super) fn sync_message(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Panel(message) => {
                if let Some(link) = &self.syncing.link {
                    self.syncing.panel.update(message, link);
                }
            }
            Msg::Lists(lists) => self.syncing.lists = lists,
            Msg::Changed => {
                if let Some(link) = &self.syncing.link {
                    link.changed();
                }
            }
            Msg::Event(event) => {
                self.syncing.panel.event(&event);
                match event {
                    Event::OpenUrl(url) => return self.update_inner(Message::OpenUrl(url)),
                    Event::Account(account) => {
                        self.settings.sync = account.as_ref().and_then(exchange::kept_of);
                        self.save_settings();
                    }
                    Event::State(_) | Event::Refused(_) => {}
                }
            }
        }
        Task::none()
    }
}
