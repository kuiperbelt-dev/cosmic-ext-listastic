//! One run: the keyring, the connection, the app's job, a renewed token, and what the log is told.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use cosmic_ext_log::{debug, info, warning};

use super::memo::{Memo, Pause};
use super::{Connection, Done, Job, Once, Renewed, Setup, State, Stop, keys};
use crate::app::Account;
use crate::remote;
use crate::secret::Stored;

/// The connection the job has.
pub(super) struct Held {
    account: Account,
    /// What the keyring holds for it.
    secret: Arc<Mutex<String>>,
    now: Box<dyn Fn() -> String + Send>,
}

pub(super) fn load(setup: &Setup, account: &Account, ask: bool) -> Result<Stored, String> {
    setup.keys.load(setup.app.keyring, &account.id(), ask)
}

pub(super) fn label(setup: &Setup, account: &Account) -> String {
    use crate::app::Service;
    let service = match account.service {
        Service::GoogleDrive => "Google Drive",
        Service::OneDrive => "OneDrive",
        Service::Dropbox => "Dropbox",
        Service::WebDav => "WebDAV",
    };
    format!("{}: {service}", setup.app.name)
}

/// Calls [`Job::forget`] when a Disconnect still owes it.
pub(super) fn forget_owed(setup: &Setup, job: &mut dyn Job) {
    if !Memo::load(&setup.memo).forget {
        return;
    }
    if catch_unwind(AssertUnwindSafe(|| job.forget())).is_err() {
        warning!("sync-failed", "What was synced could not be forgotten");
    }
    Memo::update(&setup.memo, |m| m.forget = false);
}

/// Removes the sign-in of `account`, which stays owed when the keyring did not.
pub(super) fn remove(setup: &Setup, account: &str) {
    let _one = keys::writes();
    match setup.keys.remove(setup.app.keyring, account) {
        Ok(()) => {
            Memo::update(&setup.memo, |m| m.paid(account));
            info!("signed-out", "Disconnected");
        }
        Err(e) => {
            Memo::update(&setup.memo, |m| m.owe(account));
            warning!("sign-out-failed", "The sign-in could not be removed");
            debug!("sign-out-failed", "{e}");
        }
    }
}

/// Tries the removals that are still owed. It never asks to unlock the keyring: what is locked
/// stays owed.
pub(super) fn remove_owed(setup: &Setup) {
    for account in Memo::load(&setup.memo).owed {
        if matches!(
            setup.keys.load(setup.app.keyring, &account, false),
            Ok(Stored::Password(_) | Stored::Missing)
        ) {
            remove(setup, &account);
        }
    }
}

/// One run with the stored sign-in. `ask` lets a locked keyring ask to be unlocked, and is
/// cleared when it did. `stale` says the account was disconnected or replaced meanwhile.
pub(super) fn run(
    setup: &Setup,
    account: &Account,
    job: &mut dyn Job,
    held: &mut Option<Held>,
    ask: &mut bool,
) -> Once {
    let mut found = load(setup, account, false);
    if *ask && found == Ok(Stored::Locked) {
        *ask = false;
        found = load(setup, account, true);
    }
    let secret = match found {
        Ok(Stored::Password(secret)) => secret,
        Ok(Stored::Missing) => return Once::NotConnected,
        Ok(Stored::Locked) | Err(_) => return Once::NoKeyring,
    };
    let ended = catch_unwind(AssertUnwindSafe(|| {
        let same = held
            .as_ref()
            .is_some_and(|h| h.account == *account && *lock(&h.secret) == secret);
        if !same {
            let kept = Arc::new(Mutex::new(secret.clone()));
            let renewed: Renewed = {
                let (setup, account, kept) = (setup.clone(), account.clone(), kept.clone());
                Box::new(move |new| keep_renewed(&setup, &account, &kept, new))
            };
            let Some(Connection {
                remote,
                secret: now,
            }) = (setup.connect)(setup, account, &secret, renewed)
            else {
                return Err(Stop::Local("this service cannot be reached".into()));
            };
            job.connected(remote);
            *held = Some(Held {
                account: account.clone(),
                secret: kept,
                now,
            });
        }
        job.run()
    }))
    .unwrap_or_else(|_| Err(Stop::Local("internal fault".into())));
    // Once more, for a token the keyring did not take when it was new.
    if let Some(held) = held {
        keep_renewed(setup, &held.account, &held.secret, &(held.now)());
    }
    Once::Ran(ended)
}

/// Stores a token the service replaced, only while the one it replaces is still stored: not
/// after Disconnect or a new sign-in.
fn keep_renewed(setup: &Setup, account: &Account, kept: &Mutex<String>, new: &str) {
    let mut kept = lock(kept);
    if new == *kept {
        return;
    }
    let _one = keys::writes();
    if load(setup, account, false) != Ok(Stored::Password(kept.clone())) {
        return;
    }
    let label = label(setup, account);
    match setup
        .keys
        .store(setup.app.keyring[0], &account.id(), &label, new)
    {
        Ok(()) => *kept = new.to_string(),
        Err(e) => {
            warning!("sync-no-keyring", "The new token was not stored");
            debug!("sync-no-keyring", "{e}");
        }
    }
}

fn lock(secret: &Mutex<String>) -> MutexGuard<'_, String> {
    secret.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The state a run leaves behind.
pub(super) fn state_of(setup: &Setup, ran: &Once) -> State {
    use remote::Error;
    match ran {
        Once::NotConnected | Once::Waiting => State::SignedOut,
        Once::NoKeyring => State::NoKeyring,
        Once::Ran(Ok(Done { waiting: 0, failed })) => State::Synced {
            at: (setup.now)()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64),
            failed: *failed,
        },
        Once::Ran(Ok(done)) => State::Waiting(done.waiting),
        Once::Ran(Err(Stop::Remote(Error::Offline(_)))) => State::Offline,
        Once::Ran(Err(Stop::Remote(Error::Auth))) => State::SignedOut,
        Once::Ran(Err(Stop::Remote(Error::Full))) => State::Full,
        Once::Ran(Err(Stop::App(why))) => State::Paused(why),
        Once::Ran(Err(Stop::Remote(_) | Stop::Local(_))) => State::Failed,
    }
}

/// Counts a refused sign-in, and tells the log once what has changed. A locked keyring is
/// normal for a run without a window, which is `unseen`.
pub(super) fn note(setup: &Setup, account: &Account, ran: &Once, unseen: bool) {
    let state = state_of(setup, ran);
    let fault = match (&state, ran) {
        (_, Once::NotConnected | Once::Waiting) => return,
        (State::NoKeyring, _) if unseen => {
            debug!("sync-no-keyring", "The keyring could not be read");
            return;
        }
        // No failure of this program, and it passes.
        (State::Offline, _) => {
            debug!("sync-offline", "The service was not reached");
            return;
        }
        (State::Synced { .. } | State::Waiting(_), _) => "",
        (State::SignedOut, _) => "the sign-in was refused",
        (State::Full, _) => "the storage is full",
        (State::NoKeyring, _) => "the keyring could not be read",
        (State::Paused(_), _) => "it waits for an answer",
        (_, Once::Ran(Err(Stop::Local(_)))) => "something here failed",
        _ => "the service answered with an error",
    };
    Memo::update(&setup.memo, |memo| {
        match state {
            State::SignedOut => memo.refuse(&account.id(), (setup.now)()),
            State::Synced { .. } | State::Waiting(_) | State::Full | State::Paused(_) => {
                memo.end_pause()
            }
            _ => {}
        }
        if memo.said != fault {
            if fault.is_empty() {
                info!("sync-recovered", "Sync works again");
            } else {
                warning!("sync-stopped", "Sync stopped: {fault}");
            }
            memo.said = fault.to_string();
        } else if fault.is_empty() {
            debug!("synced", "Synced");
        } else {
            debug!("sync-stopped", "Still stopped: {fault}");
        }
    });
}

/// One run with no window, as for a service that syncs in the background. It never asks to
/// unlock the keyring, and keeps the pause after a refused sign-in.
pub fn once(setup: &Setup, account: &Account, job: &mut dyn Job) -> Once {
    forget_owed(setup, job);
    remove_owed(setup);
    if Memo::load(&setup.memo).owes(&account.id()) {
        return Once::NotConnected;
    }
    if Memo::load(&setup.memo).pause(&account.id(), (setup.now)()) != Pause::None {
        return Once::Waiting;
    }
    let ran = run(setup, account, job, &mut None, &mut false);
    note(setup, account, &ran, true);
    ran
}
