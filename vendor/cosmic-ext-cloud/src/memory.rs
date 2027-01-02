//! A remote folder held in memory, for tests and the two-device simulation. Clones share one folder.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::remote::{Cond, Content, Entry, Error, Listing, Remote, Result, Written};

#[derive(Default)]
struct Inner {
    files: BTreeMap<String, (Vec<u8>, u64)>,
    next: u64,
    /// When each file was last written, for those a sender dated.
    dates: BTreeMap<String, SystemTime>,
    offline: bool,
    signed_out: bool,
    /// Calls that fail as if the network dropped, counted down by every call.
    fail_in: Option<usize>,
    /// Folders the listing cannot read: their files are left out and the folder is named unlisted.
    unreadable: Vec<String>,
    /// Writes to these paths fail with the error.
    refused: BTreeMap<String, Error>,
    /// The token every listing reports, as a server whose folder revision does not follow changes.
    frozen_token: Option<String>,
}

#[derive(Clone, Default)]
pub struct MemoryRemote(Arc<Mutex<Inner>>);

/// The whole folder at one moment, hidden files included, as a backup holds it.
#[derive(Clone, Debug, Default)]
pub struct Snapshot(BTreeMap<String, (Vec<u8>, u64)>);

fn etag(n: u64) -> String {
    format!("\"m{n}\"")
}

impl MemoryRemote {
    pub fn new() -> MemoryRemote {
        MemoryRemote::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> Result<T>) -> Result<T> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if g.offline {
            return Err(Error::Offline("no network".into()));
        }
        if g.signed_out {
            return Err(Error::Auth);
        }
        if let Some(n) = g.fail_in.as_mut() {
            if *n == 0 {
                g.fail_in = None;
                return Err(Error::Offline("dropped".into()));
            }
            *n -= 1;
        }
        f(&mut g)
    }

    pub fn set_offline(&self, offline: bool) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).offline = offline;
    }

    /// Makes every call fail as a refused sign-in, or work again with `false`.
    pub fn set_signed_out(&self, out: bool) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).signed_out = out;
    }

    /// The `n`th call from now fails as if the network dropped.
    pub fn fail_call(&self, n: usize) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).fail_in = Some(n);
    }

    /// Cancels a failure set by `fail_call` that has not happened yet.
    pub fn clear_failure(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).fail_in = None;
    }

    /// Makes the listing of folder `dir` fail, or work again with `false`.
    pub fn set_unreadable(&self, dir: &str, unreadable: bool) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.unreadable.retain(|d| d != dir);
        if unreadable {
            g.unreadable.push(dir.into());
        }
    }

    /// Makes every write to `path` fail with `err`; `None` lets them through again.
    pub fn refuse(&self, path: &str, err: Option<Error>) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match err {
            Some(e) => g.refused.insert(path.into(), e),
            None => g.refused.remove(path),
        };
    }

    /// Makes every listing carry this token whatever changes, or follow changes again with `None`.
    pub fn freeze_token(&self, token: Option<&str>) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .frozen_token = token.map(str::to_string);
    }

    /// Writes a file as another device would.
    pub fn write(&self, path: &str, data: &[u8]) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.next += 1;
        let n = g.next;
        g.files.insert(path.into(), (data.to_vec(), n));
        g.dates.remove(path);
    }

    pub fn remove(&self, path: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .files
            .remove(path);
    }

    pub fn read(&self, path: &str) -> Option<String> {
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.files
            .get(path)
            .map(|(d, _)| String::from_utf8_lossy(d).into_owned())
    }

    /// The synced files: hidden files and folders left out.
    pub fn paths(&self) -> Vec<String> {
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.files
            .keys()
            .filter(|p| crate::remote::is_synced(p))
            .cloned()
            .collect()
    }

    /// Every file, hidden ones included.
    pub fn all_paths(&self) -> Vec<String> {
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.files.keys().cloned().collect()
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot(
            self.0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .files
                .clone(),
        )
    }

    /// Puts the folder back as it was in `s`, revisions included, as a restore from backup does.
    pub fn restore(&self, s: &Snapshot) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).files = s.0.clone();
    }
}

fn check(files: &BTreeMap<String, (Vec<u8>, u64)>, path: &str, cond: &Cond) -> Result<()> {
    match (cond, files.get(path)) {
        (Cond::Match(e), Some((_, n))) if *e == etag(*n) => Ok(()),
        (Cond::Absent, None) => Ok(()),
        _ => Err(Error::Changed),
    }
}

impl Remote for MemoryRemote {
    fn look(&mut self, path: &str) -> Result<Option<Entry>> {
        self.with(|g| {
            Ok(g.files.get(path).map(|(d, n)| Entry {
                etag: etag(*n),
                size: d.len() as u64,
            }))
        })
    }

    fn list(&mut self, token: Option<&str>) -> Result<Option<Listing>> {
        self.with(|g| {
            let now = g
                .frozen_token
                .clone()
                .unwrap_or_else(|| format!("t{}", g.next));
            if token == Some(now.as_str()) {
                return Ok(None);
            }
            let unlisted = g.unreadable.clone();
            Ok(Some(Listing {
                files: g
                    .files
                    .iter()
                    .filter(|(p, _)| !unlisted.iter().any(|d| crate::remote::is_under(p, d)))
                    .map(|(p, (d, n))| {
                        (
                            p.clone(),
                            Entry {
                                etag: etag(*n),
                                size: d.len() as u64,
                            },
                        )
                    })
                    .collect(),
                token: unlisted.is_empty().then_some(now),
                unlisted,
            }))
        })
    }

    fn get(&mut self, path: &str) -> Result<Content> {
        self.with(|g| {
            let (d, n) = g.files.get(path).ok_or(Error::NotFound)?;
            Ok(Content {
                data: d.clone(),
                rev: etag(*n),
                date: g.dates.get(path).copied(),
            })
        })
    }

    fn put(
        &mut self,
        path: &str,
        data: &[u8],
        cond: &Cond,
        date: Option<SystemTime>,
    ) -> Result<Written> {
        self.with(|g| {
            if let Some(e) = g.refused.get(path) {
                return Err(e.clone());
            }
            check(&g.files, path, cond)?;
            g.next += 1;
            let n = g.next;
            g.files.insert(path.into(), (data.to_vec(), n));
            match date {
                Some(t) => g.dates.insert(path.into(), t),
                None => g.dates.remove(path),
            };
            Ok(Written {
                rev: etag(n),
                overwritten: None,
            })
        })
    }

    fn delete(&mut self, path: &str, cond: &Cond) -> Result<()> {
        self.with(|g| {
            if !g.files.contains_key(path) {
                return Ok(());
            }
            check(&g.files, path, cond)?;
            g.next += 1;
            g.files.remove(path);
            Ok(())
        })
    }

    fn rename(&mut self, from: &str, to: &str, etag_now: &str) -> Result<String> {
        self.with(|g| {
            check(&g.files, from, &Cond::Match(etag_now.into()))?;
            check(&g.files, to, &Cond::Absent)?;
            let (d, _) = g.files.remove(from).ok_or(Error::NotFound)?;
            g.next += 1;
            let n = g.next;
            g.files.insert(to.into(), (d, n));
            if let Some(t) = g.dates.remove(from) {
                g.dates.insert(to.into(), t);
            }
            Ok(etag(n))
        })
    }

    fn folders(&mut self, dir: &str) -> Result<Vec<String>> {
        self.with(|g| {
            let prefix = format!("{dir}/");
            let mut out: Vec<String> = g
                .files
                .keys()
                .filter_map(|p| {
                    p.strip_prefix(&prefix)?
                        .split_once('/')
                        .map(|(f, _)| f.to_string())
                })
                .collect();
            out.dedup();
            Ok(out)
        })
    }

    fn delete_folder(&mut self, dir: &str) -> Result<()> {
        self.with(|g| {
            g.next += 1;
            g.files.retain(|p, _| !crate::remote::is_under(p, dir));
            Ok(())
        })
    }
}
