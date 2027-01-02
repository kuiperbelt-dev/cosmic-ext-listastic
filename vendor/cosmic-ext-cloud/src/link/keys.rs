//! The keyring as the sync thread uses it, blocking.

use std::sync::{Mutex, MutexGuard, PoisonError};

use cosmic_ext_log::debug;

use crate::secret::{self, Stored};

pub(super) trait Keys: Send + Sync {
    /// The secret of `account` under any of `names`. With `ask`, a locked keyring asks the
    /// person to unlock it. `Err` is a keyring that did not answer.
    fn load(&self, names: &[&str], account: &str, ask: bool) -> Result<Stored, String>;
    fn store(&self, name: &str, account: &str, label: &str, secret: &str) -> Result<(), String>;
    fn remove(&self, names: &[&str], account: &str) -> Result<(), String>;
}

/// Held while the keyring is written, so that a run cannot put a renewed token back after
/// Disconnect has taken the old one out.
pub(super) fn writes() -> MutexGuard<'static, ()> {
    static WRITES: Mutex<()> = Mutex::new(());
    WRITES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The person's keyring.
pub(super) struct Keyring;

fn wait<T>(f: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(f)
}

impl Keys for Keyring {
    fn load(&self, names: &[&str], account: &str, ask: bool) -> Result<Stored, String> {
        wait(async {
            let mut locked = false;
            for name in names {
                let found = if ask {
                    secret::load(name, account)
                        .await?
                        .map_or(Stored::Missing, Stored::Password)
                } else {
                    secret::load_unlocked(name, account).await?
                };
                match found {
                    Stored::Password(p) => return Ok(Stored::Password(p)),
                    Stored::Locked => locked = true,
                    Stored::Missing => {}
                }
            }
            Ok(if locked {
                Stored::Locked
            } else {
                Stored::Missing
            })
        })
        .inspect_err(|e| debug!("sync-no-keyring", "The keyring did not answer: {e}"))
    }

    fn store(&self, name: &str, account: &str, label: &str, password: &str) -> Result<(), String> {
        wait(secret::store(name, account, label, password))
    }

    fn remove(&self, names: &[&str], account: &str) -> Result<(), String> {
        wait(async {
            for name in names {
                secret::remove(name, account).await?;
            }
            Ok(())
        })
    }
}
