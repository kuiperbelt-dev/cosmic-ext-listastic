//! A folder in Google Drive as a remote.
//!
//! Drive lets two files in one folder share a name. A listing keeps the name for the one created
//! first (the lowest id on a tie) and renames each other one on Drive to `Name (2).md` and up, so
//! every file has a path of its own and none is left out. Folders that share a name read as one,
//! and new files go into the oldest. A `/` in a name becomes `-`.
//!
//! Each write looks at the file just before it. A save by someone else that lands after that look
//! is found in the file's revisions afterwards and handed back in [`Written::overwritten`].
//!
//! The date of a file goes in the private property `written`, as `<RFC 3339> <md5Checksum of that
//! content>`, and counts while the checksum fits. Drive's `modifiedTime` stays its own.
//!
//! Deleting moves to Drive's trash, so there is no [`App::trash`] folder. Google Docs and
//! shortcuts are passed over.

use std::collections::HashMap;
use std::time::SystemTime;

use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

use crate::app::App;
use crate::remote::{
    Cond, Content, Entry, Error, Listing, Overwritten, Remote, Result, Written, is_synced,
    parse_time, rfc3339,
};
use crate::signin;

mod calls;
mod tree;
use calls::{Client, File};
pub use calls::{Urls, md5_hex};
/// The private property that holds a file's date.
const WRITTEN: &str = "written";

pub struct Drive {
    app: &'static App,
    client: Client,
    /// Ids by path, of the files last seen.
    ids: HashMap<String, String>,
    /// `md5Checksum` and date by id, of the files of the last full listing.
    dates: HashMap<String, (String, Option<SystemTime>)>,
    /// The content last read of each hidden file, with its `md5Checksum`.
    hidden: HashMap<String, (String, Vec<u8>)>,
    /// Folder ids by path, found in this run.
    folders: HashMap<String, Vec<String>>,
    /// Drive said the storage is full: no more content goes up until the next listing.
    full: bool,
}

/// When the content of `f` was last written: what `written` says of this content, else (saved by
/// another program, or without the property) Drive's `modifiedTime`.
fn date(f: &File) -> Option<SystemTime> {
    let ours = f
        .props
        .get(WRITTEN)
        .and_then(Value::as_str)
        .and_then(|w| w.split_once(' '))
        .filter(|(_, md5)| !f.md5.is_empty() && *md5 == f.md5)
        .and_then(|(t, _)| parse_time(t));
    ours.or_else(|| parse_time(&f.modified))
}

/// The properties that say `data` was last written at `modified`.
fn written(modified: SystemTime, data: &[u8]) -> Value {
    json!({ WRITTEN: format!("{} {}", rfc3339(modified), md5_hex(data)) })
}

/// The type a file's content is sent as.
fn mime(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
    match ext.to_ascii_lowercase().as_str() {
        "md" => "text/markdown",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn encode(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

impl Drive {
    /// The folder in My Drive has the app's name; `folder` is its id when it was found before,
    /// as [`Drive::folder_id`] says after a run.
    pub fn new(
        app: &'static App,
        session: signin::Handle,
        urls: Urls,
        folder: Option<String>,
    ) -> Drive {
        Drive {
            app,
            client: Client::new(session, urls, app.mark, app.name, folder),
            ids: HashMap::new(),
            dates: HashMap::new(),
            hidden: HashMap::new(),
            folders: HashMap::new(),
            full: false,
        }
    }

    pub fn folder_id(&self) -> Option<&str> {
        self.client.folder_id()
    }

    /// The ids of the synced files by path. Keep them with [`Drive::folder_id`] and give them back
    /// with [`Drive::set_ids`]: a file a listing leaves out is then still asked about by its id.
    pub fn ids(&self) -> &HashMap<String, String> {
        &self.ids
    }

    pub fn set_ids(&mut self, ids: HashMap<String, String>) {
        self.ids = ids;
    }

    /// Forgets what was found about folders, so that it is looked up anew.
    fn forget_folders(&mut self) {
        self.folders.clear();
        self.client.recheck();
    }

    fn meta(&mut self, id: &str) -> Result<File> {
        self.client.meta(id)
    }

    fn change(&mut self, id: &str, query: &str, what: &Value) -> Result<File> {
        self.client.change(id, query, what)
    }

    fn children(&mut self, parents: &[String], names: &[String]) -> Result<Vec<File>> {
        self.client.children(parents, names)
    }

    /// The ids of the folders at `dir`, oldest first; with `make`, missing ones are made.
    fn folder_ids(&mut self, dir: &str, make: bool) -> Result<Vec<String>> {
        if self.client.take_lost() {
            self.folders.clear();
        }
        let Some(root) = self.client.folder(make)? else {
            return Ok(Vec::new());
        };
        let mut ids = vec![root];
        let mut at = String::new();
        for part in dir.split('/').filter(|p| !p.is_empty()) {
            at = join(&at, part);
            if let Some(known) = self.folders.get(&at) {
                ids = known.clone();
                continue;
            }
            let names = [part.to_string()];
            let mut found = self.children(&ids, &names)?;
            found.retain(|f| f.is_folder() && f.name == part);
            if found.is_empty() {
                if !make {
                    return Ok(Vec::new());
                }
                let parent = ids[0].clone();
                let made = self.client.make_folder(&parent, part)?;
                found = self.children(&ids, &names)?;
                found.retain(|f| f.is_folder() && f.name == part);
                if found.is_empty() {
                    ids = vec![made];
                    self.folders.insert(at.clone(), ids.clone());
                    continue;
                }
            }
            ids = found.into_iter().map(|f| f.id).collect();
            self.folders.insert(at.clone(), ids.clone());
        }
        Ok(ids)
    }

    /// Remembers the date of a file just looked at, so reading it needs no second look.
    fn seen(&mut self, f: &File) {
        self.dates.insert(f.id.clone(), (f.md5.clone(), date(f)));
    }

    /// The files at `path` now, oldest first. A name written in another Unicode form counts when
    /// none matches as written.
    fn lookup(&mut self, path: &str) -> Result<Vec<File>> {
        let (dir, name) = split(path);
        // A file in the trashed sync folder is itself trashed, so the folder needs no look of
        // its own for a file right in it.
        let parents = match self.client.folder_id() {
            Some(id) if dir.is_empty() => vec![id.to_string()],
            _ => self.folder_ids(dir, false)?,
        };
        if let Some(id) = self.ids.get(path).cloned() {
            match self.meta(&id) {
                Ok(f)
                    if !f.trashed
                        && f.is_content()
                        && f.name == name
                        && parents.contains(&f.parent) =>
                {
                    self.seen(&f);
                    return Ok(vec![f]);
                }
                Ok(_) | Err(Error::NotFound) => {
                    self.ids.remove(path);
                }
                Err(e) => return Err(e),
            }
        }
        // Looked for by name, the folders have to be known to be there.
        let parents = self.folder_ids(dir, false)?;
        let mut names = vec![name.to_string()];
        for other in [
            ComposingNormalizerBorrowed::new_nfc()
                .normalize(name)
                .into_owned(),
            DecomposingNormalizerBorrowed::new_nfd()
                .normalize(name)
                .into_owned(),
        ] {
            if !names.contains(&other) {
                names.push(other);
            }
        }
        let mut found = self.children(&parents, &names)?;
        found.retain(|f| f.is_content() && names.contains(&f.name));
        if found.iter().any(|f| f.name == name) {
            found.retain(|f| f.name == name);
        }
        if let Some(f) = found.first() {
            self.ids.insert(path.to_string(), f.id.clone());
            self.seen(f);
        }
        Ok(found)
    }

    /// The file at `path` when it still has the revision `etag`.
    fn unchanged(&mut self, path: &str, etag: &str) -> Result<Option<File>> {
        match self.lookup(path)?.into_iter().next() {
            None => Ok(None),
            Some(f) if f.md5 == etag => Ok(Some(f)),
            Some(_) => Err(Error::Changed),
        }
    }

    fn download(&mut self, id: &str) -> Result<Vec<u8>> {
        self.client.download(id)
    }

    /// Sends `data` as the content of the file `id`, or of a new file `what` describes. `look`
    /// runs once Drive is ready to take the content, as near the write as can be.
    fn upload(
        &mut self,
        id: Option<&str>,
        path: &str,
        what: &Value,
        data: &[u8],
        look: impl FnOnce(&mut Drive) -> Result<()>,
    ) -> Result<File> {
        let upload = self.client.begin_upload(id, what)?;
        look(self)?;
        self.client.finish_upload(upload, mime(path), data)
    }

    fn create(
        &mut self,
        parent: &str,
        path: &str,
        data: &[u8],
        look: bool,
        modified: Option<SystemTime>,
    ) -> Result<File> {
        let name = split(path).1;
        let mut what = json!({ "name": name, "parents": [parent] });
        if mime(path) != "application/octet-stream" {
            what["mimeType"] = json!(mime(path));
        }
        if let Some(t) = modified {
            what["appProperties"] = written(t, data);
        }
        self.upload(None, path, &what, data, |d| {
            if look && !d.lookup(path)?.is_empty() {
                return Err(Error::Changed);
            }
            Ok(())
        })
    }

    /// After writing `ours` over the revision `expected`: content someone saved in between.
    fn overwritten(&mut self, ours: &File, expected: &str) -> Option<Overwritten> {
        // The write is done either way. Content that cannot be read stays in Drive's version
        // history.
        self.client.overwritten(ours, expected).unwrap_or_else(|e| {
            cosmic_ext_log::warning!("sync", "Drive: an overwritten version was not read: {e}");
            None
        })
    }
}

impl Drive {
    /// The write behind `put`.
    fn write(
        &mut self,
        path: &str,
        data: &[u8],
        cond: &Cond,
        modified: Option<SystemTime>,
    ) -> Result<File> {
        Ok(match cond {
            Cond::Absent => {
                // The one look for a file of this name is the one just before the upload.
                let parent = self.folder_ids(split(path).0, true)?.swap_remove(0);
                self.create(&parent, path, data, true, modified)?
            }
            Cond::Match(etag) => {
                let Some(f) = self.unchanged(path, etag)? else {
                    return Err(Error::Changed);
                };
                let what = match modified {
                    Some(t) => json!({ "appProperties": written(t, data) }),
                    None => json!({}),
                };
                self.upload(Some(&f.id), path, &what, data, |d| {
                    match d.unchanged(path, etag)? {
                        Some(now) if now.id == f.id => Ok(()),
                        _ => Err(Error::Changed),
                    }
                })?
            }
        })
    }

    /// The content of `path` and its revision.
    fn content(&mut self, path: &str) -> Result<(Vec<u8>, String)> {
        // The markers are hidden files and are always looked up anew.
        if is_synced(path)
            && let Some(id) = self.ids.get(path).cloned()
        {
            match self.download(&id) {
                Ok(data) => {
                    let etag = md5_hex(&data);
                    return Ok((data, etag));
                }
                Err(Error::NotFound) => {
                    self.ids.remove(path);
                }
                Err(e) => return Err(e),
            }
        }
        let Some(f) = self.lookup(path)?.into_iter().next() else {
            return Err(Error::NotFound);
        };
        if let Some((md5, data)) = self.hidden.get(path)
            && *md5 == f.md5
        {
            return Ok((data.clone(), md5.clone()));
        }
        let data = self.download(&f.id)?;
        let etag = md5_hex(&data);
        if !is_synced(path) {
            self.hidden
                .insert(path.to_string(), (etag.clone(), data.clone()));
        }
        Ok((data, etag))
    }
}

impl Remote for Drive {
    fn look(&mut self, path: &str) -> Result<Option<Entry>> {
        let mut found = self.lookup(path);
        // Nothing there: the remembered folder itself may be gone.
        if matches!(&found, Ok(f) if f.is_empty()) || matches!(found, Err(Error::NotFound)) {
            self.forget_folders();
            found = self.lookup(path);
        }
        Ok(found?.into_iter().next().map(|f| Entry {
            etag: f.md5,
            size: f.size,
        }))
    }

    fn state(&self) -> Option<String> {
        Some(json!({ "folder": self.client.folder_id(), "ids": self.ids }).to_string())
    }

    fn restore(&mut self, state: &str) {
        let v: Value = serde_json::from_str(state).unwrap_or_default();
        if let Some(folder) = v["folder"].as_str() {
            self.client.set_folder_id(folder);
        }
        if let Ok(ids) = serde_json::from_value(v["ids"].clone()) {
            self.ids = ids;
        }
    }

    fn file_state(&self, path: &str) -> Option<String> {
        Some(self.ids.get(path).cloned().unwrap_or_default())
    }

    fn restore_file(&mut self, path: &str, id: &str) {
        if id.is_empty() {
            self.ids.remove(path);
        } else {
            self.ids.insert(path.to_string(), id.to_string());
        }
    }

    fn list(&mut self, token: Option<&str>) -> Result<Option<Listing>> {
        self.full = false;
        if let Some(t) = token {
            match self.client.changed(t) {
                Ok(false) => return Ok(None),
                Ok(true) => {}
                Err(e @ (Error::Offline(_) | Error::Auth)) => return Err(e),
                // A token Drive no longer takes: list in full.
                Err(_) => {}
            }
        }
        // Taken before the listing, so a change made while it runs shows next time.
        let start = self.client.start_token()?;
        self.forget_folders();
        let (files, unlisted) = self.tree()?;
        Ok(Some(Listing {
            files,
            token: start.filter(|_| unlisted.is_empty()),
            unlisted,
        }))
    }

    fn get(&mut self, path: &str) -> Result<Content> {
        let (data, etag) = self.content(path)?;
        // A listing or a look tells the date; for a newer content, the file is asked.
        let date = match self.ids.get(path).cloned() {
            None => None,
            Some(id) => match self.dates.get(&id) {
                Some((md5, date)) if *md5 == etag => *date,
                _ => self
                    .meta(&id)
                    .ok()
                    .filter(|f| f.md5 == etag)
                    .and_then(|f| date(&f)),
            },
        };
        Ok(Content {
            data,
            rev: etag,
            date,
        })
    }

    fn put(
        &mut self,
        path: &str,
        data: &[u8],
        cond: &Cond,
        modified: Option<SystemTime>,
    ) -> Result<Written> {
        if self.full {
            return Err(Error::Full);
        }
        let written = self.write(path, data, cond, modified);
        self.full = matches!(written, Err(Error::Full));
        let written = written?;
        // A file made inside a folder that was trashed meanwhile is in the trash with it.
        if written.trashed {
            self.forget_folders();
            return Err(Error::Changed);
        }
        self.ids.insert(path.to_string(), written.id.clone());
        let overwritten = match cond {
            Cond::Match(etag) if is_synced(path) => self.overwritten(&written, etag),
            _ => None,
        };
        Ok(Written {
            rev: written.md5,
            overwritten,
        })
    }

    fn delete(&mut self, path: &str, cond: &Cond) -> Result<()> {
        let found = match cond {
            Cond::Match(etag) => self.unchanged(path, etag)?,
            Cond::Absent => match self.lookup(path)?.is_empty() {
                true => None,
                false => return Err(Error::Changed),
            },
        };
        let Some(f) = found else {
            return Ok(());
        };
        let trashed = self.change(&f.id, "", &json!({ "trashed": true }))?;
        // Saved between the look and the move: it comes back out of the trash.
        if trashed.md5 != f.md5 {
            self.change(&f.id, "", &json!({ "trashed": false }))?;
            return Err(Error::Changed);
        }
        self.ids.remove(path);
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str, etag: &str) -> Result<String> {
        // Deleted files go to Drive's own trash, through `delete`.
        if to.split('/').next() == Some(self.app.trash().as_str()) {
            return Err(Error::Unsupported);
        }
        let Some(f) = self.unchanged(from, etag)? else {
            return Err(Error::NotFound);
        };
        if !self.lookup(to)?.is_empty() {
            return Err(Error::Changed);
        }
        // A file must not be moved into a folder that was trashed since it was found.
        self.forget_folders();
        let (dir, name) = split(to);
        let parent = self.folder_ids(dir, true)?.swap_remove(0);
        let query = if parent == f.parent {
            String::new()
        } else {
            format!(
                "&addParents={}&removeParents={}",
                encode(&parent),
                encode(&f.parent)
            )
        };
        let moved = self.change(&f.id, &query, &json!({ "name": name }))?;
        self.ids.remove(from);
        self.ids.insert(to.to_string(), f.id);
        Ok(moved.md5)
    }

    /// A caller does this at the start of every run.
    fn check_conditions_first(&mut self, _on: bool) {
        self.forget_folders();
    }

    fn probe_conditions(&mut self) -> Result<bool> {
        Ok(false)
    }

    fn folders(&mut self, dir: &str) -> Result<Vec<String>> {
        let ids = self.folder_ids(dir, false)?;
        let mut names: Vec<String> = self
            .children(&ids, &[])?
            .into_iter()
            .filter(File::is_folder)
            .map(|f| f.name)
            .collect();
        names.sort();
        names.dedup();
        Ok(names)
    }

    fn delete_folder(&mut self, dir: &str) -> Result<()> {
        if dir.is_empty() {
            return Err(Error::Unsupported);
        }
        for id in self.folder_ids(dir, false)? {
            self.change(&id, "", &json!({ "trashed": true }))?;
        }
        Ok(())
    }
}
