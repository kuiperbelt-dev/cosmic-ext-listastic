//! What a remote service offers: files with a revision each, and writes that say which revision
//! they replace.
//!
//! Paths are relative to the account's folder, with `/` separators. Names starting with a dot
//! are never listed or written.

use std::collections::BTreeMap;
use std::fmt;
use std::time::SystemTime;

/// A remote file as a listing shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The revision: an ETag, rev or similar. It changes whenever the content changes.
    pub etag: String,
    pub size: u64,
}

/// Every remote file, and a token to ask "anything new since?" next time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub files: BTreeMap<String, Entry>,
    pub token: Option<String>,
    /// Folders whose contents could not be listed. Nothing below them counts as missing; a listing
    /// with any has no token.
    pub unlisted: Vec<String>,
}

/// The condition a write carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    /// Only if the file still has this revision (`If-Match`).
    Match(String),
    /// Only if no file is there (`If-None-Match: *`).
    Absent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The service cannot be reached: no network, DNS, refused, timed out.
    Offline(String),
    /// The service refused the credentials.
    Auth,
    /// The condition failed: the file changed or appeared since it was last seen.
    Changed,
    NotFound,
    /// The service does not offer this operation (a `MOVE` refused with 405 or 501).
    Unsupported,
    /// The account's storage is full.
    Full,
    /// Anything else, with the status or reason.
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Offline(why) => write!(f, "offline: {why}"),
            Error::Auth => f.write_str("the server refused the sign-in"),
            Error::Changed => f.write_str("changed on the server"),
            Error::NotFound => f.write_str("not found"),
            Error::Unsupported => f.write_str("not supported by the server"),
            Error::Full => f.write_str("the storage is full"),
            Error::Other(why) => write!(f, "server error: {why}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A file as [`Remote::get`] read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub data: Vec<u8>,
    /// The revision of exactly this data.
    pub rev: String,
    /// When it was last written, where the service tells it.
    pub date: Option<SystemTime>,
}

/// What a write did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The new revision.
    pub rev: String,
    /// Content someone saved between the look before the write and the write itself, where the
    /// service cannot refuse that. It is the caller's to keep.
    pub overwritten: Option<Overwritten>,
}

/// Content that a write went over without having seen it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overwritten {
    pub data: Vec<u8>,
    /// When it was saved.
    pub date: Option<SystemTime>,
}

pub trait Remote {
    /// The file at `path` as it is now, `None` when there is none: one small call.
    fn look(&mut self, path: &str) -> Result<Option<Entry>>;
    /// Every file, or `None` when nothing changed since `token`.
    fn list(&mut self, token: Option<&str>) -> Result<Option<Listing>>;
    /// The content, its revision and its date.
    fn get(&mut self, path: &str) -> Result<Content>;
    /// Writes a file, making its folders. `date` is when the content was last written, which a
    /// service that can keeps.
    fn put(
        &mut self,
        path: &str,
        data: &[u8],
        cond: &Cond,
        date: Option<SystemTime>,
    ) -> Result<Written>;
    /// Deletes a file; `Ok` also when it was already gone.
    fn delete(&mut self, path: &str, cond: &Cond) -> Result<()>;
    /// Moves a file whose revision is still `etag` to a free `to`, and returns its new revision.
    fn rename(&mut self, from: &str, to: &str, etag: &str) -> Result<String>;
    /// Whether the service refuses a write whose condition fails. Services that always do keep the
    /// default.
    fn probe_conditions(&mut self) -> Result<bool> {
        Ok(true)
    }
    /// With `on`, checks each write's condition itself just before the write, for a service that
    /// ignores conditions.
    fn check_conditions_first(&mut self, _on: bool) {}
    /// The names of the folders directly inside the hidden folder `dir`; none when it is not
    /// there. Services without hidden folders keep the default.
    fn folders(&mut self, _dir: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// Deletes the hidden folder `dir` and everything in it.
    fn delete_folder(&mut self, _dir: &str) -> Result<()> {
        Ok(())
    }
    /// What the service remembers between app starts, without secrets. The caller keeps it after
    /// each run and gives it back with [`Remote::restore`].
    fn state(&self) -> Option<String> {
        None
    }
    fn restore(&mut self, _state: &str) {}
    /// What [`Remote::state`] holds about one file, so that the caller can keep it as each file
    /// is synced, before the run ends. Empty when nothing is remembered of the file; `None` for a
    /// service without state.
    fn file_state(&self, _path: &str) -> Option<String> {
        None
    }
    fn restore_file(&mut self, _path: &str, _state: &str) {}
}

/// An ETag reduced to what identifies the revision: without the weak `W/` mark, the quotes, and
/// the `-gzip` or `-br` suffix compressing servers add to a `GET` reply.
pub fn etag_key(etag: &str) -> &str {
    let e = etag.trim();
    let e = e.strip_prefix("W/").unwrap_or(e).trim_matches('"');
    e.strip_suffix("-gzip")
        .or_else(|| e.strip_suffix("-br"))
        .unwrap_or(e)
}

/// Whether two ETags name the same revision.
pub fn same_etag(a: &str, b: &str) -> bool {
    etag_key(a) == etag_key(b)
}

/// Whether a path is synced: no part starts with a dot.
pub fn is_synced(path: &str) -> bool {
    !path.is_empty()
        && path
            .split('/')
            .all(|p| !p.is_empty() && !p.starts_with('.'))
}

impl<T: Remote + ?Sized> Remote for Box<T> {
    fn look(&mut self, path: &str) -> Result<Option<Entry>> {
        (**self).look(path)
    }
    fn list(&mut self, token: Option<&str>) -> Result<Option<Listing>> {
        (**self).list(token)
    }
    fn get(&mut self, path: &str) -> Result<Content> {
        (**self).get(path)
    }
    fn put(
        &mut self,
        path: &str,
        data: &[u8],
        cond: &Cond,
        date: Option<SystemTime>,
    ) -> Result<Written> {
        (**self).put(path, data, cond, date)
    }
    fn delete(&mut self, path: &str, cond: &Cond) -> Result<()> {
        (**self).delete(path, cond)
    }
    fn rename(&mut self, from: &str, to: &str, etag: &str) -> Result<String> {
        (**self).rename(from, to, etag)
    }
    fn probe_conditions(&mut self) -> Result<bool> {
        (**self).probe_conditions()
    }
    fn check_conditions_first(&mut self, on: bool) {
        (**self).check_conditions_first(on)
    }
    fn folders(&mut self, dir: &str) -> Result<Vec<String>> {
        (**self).folders(dir)
    }
    fn delete_folder(&mut self, dir: &str) -> Result<()> {
        (**self).delete_folder(dir)
    }
    fn state(&self) -> Option<String> {
        (**self).state()
    }
    fn restore(&mut self, state: &str) {
        (**self).restore(state)
    }
    fn file_state(&self, path: &str) -> Option<String> {
        (**self).file_state(path)
    }
    fn restore_file(&mut self, path: &str, state: &str) {
        (**self).restore_file(path, state)
    }
}

/// A time as RFC 3339 in UTC.
pub fn rfc3339(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// A time written as RFC 3339 or as an HTTP date.
pub fn parse_time(s: &str) -> Option<SystemTime> {
    chrono::DateTime::parse_from_rfc3339(s)
        .or_else(|_| chrono::DateTime::parse_from_rfc2822(s))
        .ok()
        .map(SystemTime::from)
}

/// Whether `path` is `dir` or below it.
pub fn is_under(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etags_compare_without_weak_marks_quotes_or_compression_suffixes() {
        assert!(same_etag("\"abc\"", "W/\"abc\""));
        assert!(same_etag("\"abc\"", "\"abc-gzip\""));
        assert!(same_etag("\"abc\"", "\"abc-br\""));
        assert!(same_etag("abc", "\"abc\""));
        assert!(!same_etag("\"abc\"", "\"abd\""));
        assert!(!same_etag("\"abc\"", "\"abc-1\""));
    }
}
