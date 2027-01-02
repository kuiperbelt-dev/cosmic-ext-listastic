//! The Drive API v3 calls the provider is made of (developers.google.com/workspace/drive).
//!
//! With the `drive.file` access Drive shows only the files made with the same Google registration,
//! which several apps can share. Each app gives its folder a private mark of its own, so none
//! takes another's.
//!
//! Drive knows files by id and lets two in one folder share a name. A file's revision is its
//! `md5Checksum`: it changes with the content and with nothing else. Drive has no conditional
//! write. A checked write therefore is [`Client::begin_upload`], a look at the file by the caller,
//! [`Client::finish_upload`], and [`Client::overwritten`], which hands back content that someone
//! saved between the look and the write.
//!
//! Drive lists the revisions of a file by `modifiedTime`, not by the order of the saves, so that
//! field stays Drive's own and is never sent.

use std::time::Duration;

use md5::{Digest, Md5};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Map, Value, json};
use ureq::http::{Method, Request};

use crate::net;
use crate::remote::{Error, Overwritten, Result, parse_time};
use crate::signin;

const FOLDER: &str = "application/vnd.google-apps.folder";
/// The start of the type of a Google Doc, Sheet, folder, shortcut and the like.
const GOOGLE: &str = "application/vnd.google-apps.";
const FIELDS: &str = "id,name,mimeType,parents,md5Checksum,size,createdTime,modifiedTime,trashed,headRevisionId,appProperties";
/// Tries after the first for a call Drive asks to slow down, or answers with a server error.
const RETRIES: u32 = 4;
/// The longest wait between two tries.
const LONGEST: Duration = Duration::from_secs(64);

/// Where the API is. Tests point it elsewhere.
#[derive(Clone, Debug)]
pub struct Urls {
    pub api: String,
    pub upload: String,
}

impl Default for Urls {
    fn default() -> Urls {
        Urls {
            api: "https://www.googleapis.com/drive/v3".into(),
            upload: "https://www.googleapis.com/upload/drive/v3".into(),
        }
    }
}

/// What Drive says about one file or folder.
#[derive(Clone, Debug, Default)]
pub struct File {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub parent: String,
    /// The revision; empty for a folder or a Google Doc.
    pub md5: String,
    pub size: u64,
    pub created: String,
    /// Drive's `modifiedTime`, as RFC 3339.
    pub modified: String,
    pub trashed: bool,
    /// The id of the newest revision.
    pub head: String,
    /// `appProperties`, which only this Google registration sees.
    pub props: Map<String, Value>,
}

impl File {
    fn read(v: &Value) -> File {
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        File {
            id: s("id"),
            name: s("name"),
            mime: s("mimeType"),
            parent: v["parents"][0].as_str().unwrap_or_default().to_string(),
            md5: s("md5Checksum"),
            size: s("size").parse().unwrap_or(0),
            created: s("createdTime"),
            modified: s("modifiedTime"),
            trashed: v["trashed"].as_bool().unwrap_or(false),
            head: s("headRevisionId"),
            props: v["appProperties"].as_object().cloned().unwrap_or_default(),
        }
    }

    pub fn is_folder(&self) -> bool {
        self.mime == FOLDER
    }

    /// A file with content of its own: no folder, Google Doc or shortcut.
    pub fn is_content(&self) -> bool {
        !self.mime.starts_with(GOOGLE)
    }
}

/// One saved content of a file.
#[derive(Clone, Debug)]
pub struct Revision {
    pub id: String,
    pub md5: String,
    pub modified: String,
}

/// An upload Drive is ready to take the content of.
#[derive(Debug)]
pub struct Upload(String);

/// The order that decides which of two files of one name or mark counts: the one created first,
/// the lowest id on a tie.
pub fn older(a: &File, b: &File) -> std::cmp::Ordering {
    (&a.created, &a.id).cmp(&(&b.created, &b.id))
}

/// The `md5Checksum` Drive gives content `data`.
pub fn md5_hex(data: &[u8]) -> String {
    Md5::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn encode(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

/// A string inside a search query.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// What Drive answered with.
struct Reply {
    /// The `Location` header: where a resumable upload goes.
    location: Option<String>,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.body).map_err(|_| Error::Other("bad Drive reply".into()))
    }
}

/// One account's Drive and the app's folder in it. Calls block.
pub struct Client {
    agent: ureq::Agent,
    urls: Urls,
    session: signin::Handle,
    /// The private mark of the folder, by which it is found under any name.
    mark: (&'static str, &'static str),
    /// The folder's name, used to find or make it when its id is not known.
    name: String,
    folder: Option<String>,
    /// The folder was looked at and was there.
    checked: bool,
    /// A write found something missing since [`Client::take_lost`].
    lost: bool,
    /// The wait before the first new try; each next one is twice as long.
    pub wait: Duration,
}

impl Client {
    /// `mark` is this app's own property and value. `name` is the folder in My Drive, and
    /// `folder` its id when it was found before; keep what [`Client::folder_id`] says.
    pub fn new(
        session: signin::Handle,
        urls: Urls,
        mark: (&'static str, &'static str),
        name: &str,
        folder: Option<String>,
    ) -> Client {
        // Timeouts count while nothing moves, so a large file on a slow line still goes through.
        let agent = net::agent(
            ureq::config::Config::builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .max_redirects_will_error(false)
                .timeout_connect(Some(Duration::from_secs(10)))
                .timeout_per_read(Some(Duration::from_secs(60)))
                .timeout_per_write(Some(Duration::from_secs(60)))
                .tls_config(
                    ureq::tls::TlsConfig::builder()
                        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                        .build(),
                )
                .build(),
        );
        Client {
            agent,
            urls,
            session,
            mark,
            name: name.into(),
            folder,
            checked: false,
            lost: false,
            wait: Duration::from_secs(1),
        }
    }

    pub fn folder_id(&self) -> Option<&str> {
        self.folder.as_deref()
    }

    pub fn set_folder_id(&mut self, id: &str) {
        self.folder = Some(id.to_string());
    }

    /// The next [`Client::folder`] asks Drive whether the folder is still there.
    pub fn recheck(&mut self) {
        self.checked = false;
    }

    /// Whether a write since the last call was answered with "not found". What the caller
    /// remembers about folders may be out of date then.
    pub fn take_lost(&mut self) -> bool {
        std::mem::take(&mut self.lost)
    }

    /// One call. `again` is off for a write of content, where a later try would come too long
    /// after the look at the file.
    fn send(
        &mut self,
        method: Method,
        url: &str,
        content_type: &str,
        body: &[u8],
        again: bool,
    ) -> Result<Reply> {
        let (mut tries, mut renewed) = (0, false);
        loop {
            let token = self.session.access_token().map_err(|e| match e {
                signin::Error::Offline(why) => Error::Offline(why),
                signin::Error::SignInAgain | signin::Error::Denied => Error::Auth,
                other => Error::Other(other.to_string()),
            })?;
            let req = Request::builder()
                .method(method.clone())
                .uri(url)
                .header("Authorization", format!("Bearer {token}"));
            let bad = |_| Error::Other("bad request".into());
            // A `GET` goes without a body, not with an empty one.
            let sent = if method == Method::GET {
                self.agent.run(req.body(()).map_err(bad)?)
            } else {
                let req = req.header("Content-Type", content_type);
                self.agent.run(req.body(body).map_err(bad)?)
            };
            // The text of other errors can hold the address, and with it a file's name.
            let mut resp = sent.map_err(|e| match e {
                ureq::Error::Timeout(_)
                | ureq::Error::Io(_)
                | ureq::Error::HostNotFound
                | ureq::Error::ConnectionFailed => Error::Offline(e.to_string()),
                _ => Error::Other("the request failed".into()),
            })?;
            let status = resp.status().as_u16();
            let header = |name: &str| {
                let v = resp.headers().get(name)?.to_str().ok()?;
                Some(v.to_string())
            };
            let location = header("Location");
            let retry_after = header("Retry-After").and_then(|v| v.parse().ok());
            let body = resp
                .body_mut()
                .with_config()
                .limit(512 * 1024 * 1024)
                .read_to_vec()
                .map_err(|e| Error::Offline(e.to_string()))?;
            if (200..300).contains(&status) {
                return Ok(Reply { location, body });
            }
            let reason = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| {
                    v["error"]["errors"][0]["reason"]
                        .as_str()
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let slow = status == 429
                || (status == 403
                    && matches!(
                        reason.as_str(),
                        "rateLimitExceeded" | "userRateLimitExceeded"
                    ));
            match status {
                401 if !renewed => {
                    renewed = true;
                    self.session.expire();
                }
                401 => return Err(Error::Auth),
                _ if (slow || status >= 500) && again && tries < RETRIES => {
                    let asked = Duration::from_secs(retry_after.unwrap_or(0));
                    std::thread::sleep((self.wait * 2u32.pow(tries)).max(asked).min(LONGEST));
                    tries += 1;
                }
                _ if slow => return Err(Error::Offline("Drive asks to slow down".into())),
                403 if reason == "storageQuotaExceeded" => return Err(Error::Full),
                403 if reason == "dailyLimitExceeded" => {
                    return Err(Error::Offline("Drive's daily limit".into()));
                }
                403 if reason == "domainPolicy" => {
                    return Err(Error::Other(
                        "the organization does not allow this app".into(),
                    ));
                }
                404 => {
                    if method != Method::GET {
                        self.checked = false;
                        self.lost = true;
                    }
                    return Err(Error::NotFound);
                }
                s => return Err(Error::Other(format!("Drive {s} {reason}"))),
            }
        }
    }

    fn get_json(&mut self, url: &str) -> Result<Value> {
        self.send(Method::GET, url, "", &[], true)?.json()
    }

    /// What Drive says about the file `id`.
    pub fn meta(&mut self, id: &str) -> Result<File> {
        let url = format!(
            "{}/files/{}?fields={}",
            self.urls.api,
            encode(id),
            encode(FIELDS)
        );
        Ok(File::read(&self.get_json(&url)?))
    }

    /// Changes a file's name, properties or trash mark, and returns it as it is then. `query`
    /// holds more of the address, `&addParents=…` to move it, else nothing.
    pub fn change(&mut self, id: &str, query: &str, what: &Value) -> Result<File> {
        let url = format!(
            "{}/files/{}?fields={}{query}",
            self.urls.api,
            encode(id),
            encode(FIELDS)
        );
        let body = what.to_string();
        let r = self.send(
            Method::PATCH,
            &url,
            "application/json",
            body.as_bytes(),
            true,
        )?;
        Ok(File::read(&r.json()?))
    }

    /// Every file the search finds, page by page. A search that fails on any page fails whole.
    pub fn search(&mut self, q: &str) -> Result<Vec<File>> {
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut url = format!(
                "{}/files?spaces=drive&pageSize=1000&q={}&fields={}",
                self.urls.api,
                encode(q),
                encode(&format!("nextPageToken,incompleteSearch,files({FIELDS})"))
            );
            if let Some(p) = &page {
                url.push_str(&format!("&pageToken={}", encode(p)));
            }
            let v = self.get_json(&url)?;
            if v["incompleteSearch"].as_bool() == Some(true) {
                return Err(Error::Other("Drive left files out of a search".into()));
            }
            let Some(files) = v["files"].as_array() else {
                return Err(Error::Other("bad Drive reply".into()));
            };
            out.extend(files.iter().map(File::read));
            page = v["nextPageToken"].as_str().map(str::to_string);
            if page.is_none() {
                return Ok(out);
            }
        }
    }

    /// What the folders `parents` hold under any of `names` (all of it when empty), oldest first.
    pub fn children(&mut self, parents: &[String], names: &[String]) -> Result<Vec<File>> {
        if parents.is_empty() {
            return Ok(Vec::new());
        }
        let any = |parts: Vec<String>| format!("({})", parts.join(" or "));
        let mut q = any(parents
            .iter()
            .map(|p| format!("{} in parents", quoted(p)))
            .collect());
        if !names.is_empty() {
            let names = names.iter().map(|n| format!("name = {}", quoted(n)));
            q = format!("{q} and {}", any(names.collect()));
        }
        let mut files = self.search(&format!("{q} and trashed = false"))?;
        files.sort_by(older);
        Ok(files)
    }

    fn create_folder(
        &mut self,
        parent: &str,
        name: &str,
        mark: Option<(&str, &str)>,
    ) -> Result<String> {
        let url = format!("{}/files?fields=id", self.urls.api);
        let mut what = json!({ "name": name, "mimeType": FOLDER, "parents": [parent] });
        if let Some((key, value)) = mark {
            what["appProperties"] = json!({ key: value });
        }
        let body = what.to_string();
        let r = self.send(
            Method::POST,
            &url,
            "application/json",
            body.as_bytes(),
            true,
        )?;
        r.json()?["id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| Error::Other("bad Drive reply".into()))
    }

    /// Makes a folder in the folder `parent` and returns its id.
    pub fn make_folder(&mut self, parent: &str, name: &str) -> Result<String> {
        self.create_folder(parent, name, None)
    }

    /// The app's folder: the remembered one while it is there, else the oldest with the mark,
    /// else the oldest of its name in My Drive (which gets the mark), else a new one when `make`.
    pub fn folder(&mut self, make: bool) -> Result<Option<String>> {
        if let Some(id) = self.folder.clone() {
            if self.checked {
                return Ok(Some(id));
            }
            match self.meta(&id) {
                Ok(f) if f.is_folder() && !f.trashed => {
                    self.checked = true;
                    return Ok(Some(id));
                }
                Ok(_) | Err(Error::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        let (key, value) = self.mark;
        let marked = format!(
            "appProperties has {{ key='{key}' and value='{value}' }} and mimeType = '{FOLDER}' and trashed = false"
        );
        let mut id = self
            .search(&marked)?
            .into_iter()
            .min_by(older)
            .map(|f| f.id);
        if id.is_none() {
            let q = format!(
                "name = {} and mimeType = '{FOLDER}' and 'root' in parents and trashed = false",
                quoted(&self.name)
            );
            let mut found = self.search(&q)?;
            // A folder with a mark of another kind is another app's. One with the own mark can be here although the
            // search for the mark did not have it yet.
            let own = |f: &File| f.props.get(key).and_then(Value::as_str) == Some(value);
            found.retain(|f| f.name == self.name && (f.props.is_empty() || own(f)));
            if let Some(f) = found.into_iter().min_by(older) {
                self.change(&f.id, "", &json!({ "appProperties": { key: value } }))?;
                id = Some(f.id);
            }
        }
        if id.is_none() && make {
            let name = self.name.clone();
            let made = self.create_folder("root", &name, Some(self.mark))?;
            // Another device may have made one at the same time: both take the oldest.
            let found = self.search(&marked)?;
            id = found.into_iter().min_by(older).map(|f| f.id).or(Some(made));
        }
        if id.is_some() {
            self.folder = id.clone();
            self.checked = true;
        }
        Ok(id)
    }

    /// The token of the changes feed as it is now.
    pub fn start_token(&mut self) -> Result<Option<String>> {
        let url = format!("{}/changes/startPageToken", self.urls.api);
        Ok(self.get_json(&url)?["startPageToken"]
            .as_str()
            .map(str::to_string))
    }

    /// Whether anything changed since the changes-feed token `since`.
    pub fn changed(&mut self, since: &str) -> Result<bool> {
        let mut page = since.to_string();
        loop {
            let url = format!(
                "{}/changes?spaces=drive&includeRemoved=true&pageSize=1000&pageToken={}&fields={}",
                self.urls.api,
                encode(&page),
                encode("nextPageToken,newStartPageToken,changes(fileId)")
            );
            let v = self.get_json(&url)?;
            let Some(changes) = v["changes"].as_array() else {
                return Err(Error::Other("bad Drive reply".into()));
            };
            if !changes.is_empty() {
                return Ok(true);
            }
            match v["nextPageToken"].as_str() {
                Some(next) => page = next.to_string(),
                None => return Ok(false),
            }
        }
    }

    fn fetch(&mut self, path: &str) -> Result<Vec<u8>> {
        let url = format!("{}/{path}?alt=media", self.urls.api);
        Ok(self.send(Method::GET, &url, "", &[], true)?.body)
    }

    /// The content of the file `id`.
    pub fn download(&mut self, id: &str) -> Result<Vec<u8>> {
        self.fetch(&format!("files/{}", encode(id)))
    }

    /// Asks Drive to take new content for the file `id`, or for a new file that `what`
    /// describes. Nothing changes until [`Client::finish_upload`].
    pub fn begin_upload(&mut self, id: Option<&str>, what: &Value) -> Result<Upload> {
        let (method, at) = match id {
            Some(id) => (Method::PATCH, format!("/{}", encode(id))),
            None => (Method::POST, String::new()),
        };
        let url = format!(
            "{}/files{at}?uploadType=resumable&fields={}",
            self.urls.upload,
            encode(FIELDS)
        );
        let body = what.to_string();
        let started = self.send(
            method,
            &url,
            "application/json; charset=UTF-8",
            body.as_bytes(),
            true,
        )?;
        started
            .location
            .map(Upload)
            .ok_or_else(|| Error::Other("Drive gave no upload address".into()))
    }

    /// Sends the content. Drive takes it as the file's only once all of it has arrived. A failed
    /// send is not tried again: look at the file anew first.
    pub fn finish_upload(&mut self, upload: Upload, mime: &str, data: &[u8]) -> Result<File> {
        let done = self.send(Method::PUT, &upload.0, mime, data, false)?;
        Ok(File::read(&done.json()?))
    }

    /// The revisions of a file as Drive lists them, oldest date first.
    pub fn revisions(&mut self, id: &str) -> Result<Vec<Revision>> {
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut url = format!(
                "{}/files/{}/revisions?pageSize=1000&fields={}",
                self.urls.api,
                encode(id),
                encode("nextPageToken,revisions(id,md5Checksum,modifiedTime)")
            );
            if let Some(p) = &page {
                url.push_str(&format!("&pageToken={}", encode(p)));
            }
            let v = self.get_json(&url)?;
            for r in v["revisions"].as_array().into_iter().flatten() {
                let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
                out.push(Revision {
                    id: s("id"),
                    md5: s("md5Checksum"),
                    modified: s("modifiedTime"),
                });
            }
            page = v["nextPageToken"].as_str().map(str::to_string);
            if page.is_none() {
                return Ok(out);
            }
        }
    }

    /// After writing `ours` over content with the revision `expected`: when the revision under
    /// ours is another one, someone saved in between, and that content is returned.
    pub fn overwritten(&mut self, ours: &File, expected: &str) -> Result<Option<Overwritten>> {
        let revisions = self.revisions(&ours.id)?;
        let Some(at) = revisions.iter().position(|r| r.id == ours.head) else {
            return Ok(None);
        };
        let Some(under) = at.checked_sub(1).map(|i| &revisions[i]) else {
            return Ok(None);
        };
        if under.md5 == expected || under.md5 == ours.md5 {
            return Ok(None);
        }
        // Drive hands out an older revision only once it is marked to be kept, and keeps a marked
        // one until it is deleted.
        let at = format!("files/{}/revisions/{}", encode(&ours.id), encode(&under.id));
        let body = json!({ "keepForever": true }).to_string();
        self.send(
            Method::PATCH,
            &format!("{}/{at}", self.urls.api),
            "application/json",
            body.as_bytes(),
            true,
        )?;
        Ok(Some(Overwritten {
            data: self.fetch(&at)?,
            date: parse_time(&under.modified),
        }))
    }
}
