//! The small file behind [`super::Setup::memo`], shared by a window and a run without one.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// The minutes from each refused sign-in in a row to the next try. After the last, none.
const PAUSES: [u64; 4] = [1, 5, 30, 120];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Memo {
    /// The account `refused` counts for.
    account: String,
    refused: usize,
    /// Unix seconds of the last refusal.
    at: u64,
    /// The fault the log was told last; empty while all is well.
    pub said: String,
    /// The account was disconnected and [`super::Job::forget`] has not ended yet.
    pub forget: bool,
    /// The accounts whose sign-in is to be taken out of the keyring and may still be in it.
    pub owed: Vec<String>,
}

/// How long a refused sign-in still has to wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pause {
    None,
    For(Duration),
    /// Only a new sign-in or Sync now tries again.
    Stopped,
}

fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Memo {
    pub fn load(path: &Path) -> Memo {
        let v: Value = std::fs::read(path)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        Memo {
            account: text("account"),
            refused: v["refused"].as_u64().unwrap_or(0) as usize,
            at: v["at"].as_u64().unwrap_or(0),
            said: text("said"),
            forget: v["forget"].as_bool().unwrap_or(false),
            owed: v["owed"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str().map(str::to_string))
                .collect(),
        }
    }

    /// Changes the file, replaced whole, with a lock beside it held so that a window and a run
    /// without one do not drop each other's change.
    pub fn update(path: &Path, change: impl FnOnce(&mut Memo)) {
        let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
        // A folder that cannot be locked is written all the same.
        let _one = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))
            .and_then(|file| file.lock().map(|()| file));
        let old = Memo::load(path);
        let mut new = old.clone();
        change(&mut new);
        if new == old {
            return;
        }
        let text = json!({
            "account": new.account,
            "refused": new.refused,
            "at": new.at,
            "said": new.said,
            "forget": new.forget,
            "owed": new.owed,
        })
        .to_string();
        let part = path.with_extension(format!("part-{}", std::process::id()));
        let written = made
            .and_then(|()| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, path));
        if let Err(e) = written {
            cosmic_ext_log::warning!(
                "sync-memo",
                "The sync state was not written: {:?}",
                e.kind()
            );
        }
    }

    /// Whether the sign-in of `account` is still to be removed. Nothing is taken from the keyring
    /// for it until then.
    pub fn owes(&self, account: &str) -> bool {
        self.owed.iter().any(|a| a == account)
    }

    pub fn owe(&mut self, account: &str) {
        if !self.owes(account) {
            self.owed.push(account.to_string());
        }
    }

    /// The sign-in is out of the keyring, or a new one took its place.
    pub fn paid(&mut self, account: &str) {
        self.owed.retain(|a| a != account);
    }

    pub fn refuse(&mut self, account: &str, now: SystemTime) {
        if self.account != account {
            self.account = account.to_string();
            self.refused = 0;
        }
        self.refused += 1;
        self.at = seconds(now);
    }

    /// The sign-in was accepted, or there is a new one, or the person asks.
    pub fn end_pause(&mut self) {
        (self.account, self.refused, self.at) = (String::new(), 0, 0);
    }

    pub fn pause(&self, account: &str, now: SystemTime) -> Pause {
        if self.refused == 0 || self.account != account {
            return Pause::None;
        }
        let Some(minutes) = PAUSES.get(self.refused - 1) else {
            return Pause::Stopped;
        };
        let wait = minutes * 60;
        match (self.at + wait).checked_sub(seconds(now)) {
            // A clock that was set back does not make the wait longer.
            Some(left) if left > 0 && left <= wait => Pause::For(Duration::from_secs(left)),
            _ => Pause::None,
        }
    }
}
