//! Following the online accounts: which of the signed-out ones hold lists, and how those lists stand.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cosmic::iced::Subscription;
use cosmic::iced::futures::stream;
use eds_calendar::health;
use eds_calendar::sign_in::{Lists, Notice};
use reminders_core::Task as Reminder;

use super::{App, Message};

/// The channel the watcher reports on; taken by the subscription when it starts.
static REPORTS: Mutex<Option<eds_calendar::Receiver<Vec<health::Account>>>> = Mutex::new(None);

/// Starts following the accounts on the session bus, until the returned watch is dropped.
pub(super) fn watch() -> health::Watch {
    let watch = health::watch(&eds_calendar::Config {
        log: Arc::new(super::library_line),
        ..eds_calendar::Config::default()
    });
    *REPORTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(watch.reports().clone());
    watch
}

/// One `Accounts` for each report of the watcher.
pub(super) fn reports() -> Subscription<Message> {
    Subscription::run_with(7u8, |_| {
        let rx = REPORTS.lock().unwrap_or_else(|e| e.into_inner()).take();
        stream::unfold(rx, |rx| async move {
            match rx {
                Some(r) => {
                    let list = r.recv().await.ok()?;
                    Some((Message::Accounts(list), Some(r)))
                }
                None => std::future::pending().await,
            }
        })
    })
}

/// How the lists of `account` stand, or None when it has none.
fn lists_of(
    account: &str,
    list_accounts: &HashMap<String, String>,
    tasks: &[Reminder],
) -> Option<Lists> {
    let counts = list_accounts
        .iter()
        .filter(|(_, a)| *a == account)
        .map(|(list, _)| tasks.iter().filter(|t| &t.list == list).count());
    Some(Lists::of(counts)).filter(|l| *l != Lists::None)
}

impl App {
    /// The signed-out accounts to show a bar for.
    pub fn sign_in_bars(&self) -> Vec<Notice<Lists>> {
        self.sign_ins
            .bars(|uid| lists_of(uid, &self.list_accounts, &self.tasks))
    }

    /// Asks the store to read every list again.
    pub(super) fn read_again(&self) {
        self.worker.submit(crate::worker::What::Other, |store| {
            store.reread();
            Ok(crate::worker::Output::Nothing)
        });
    }
}
