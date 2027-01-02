//! A pretend Google Drive on 127.0.0.1: the token address and the few Drive API v3 calls the
//! client makes. Searches understand `in parents`, `name =`, `mimeType =` and `appProperties has`;
//! trashed files are left out of them. An older revision is handed out only when it is marked to
//! be kept.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use cosmic_ext_cloud::drive::Urls;
use cosmic_ext_cloud::signin::Config;
use md5::{Digest, Md5};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};

const FOLDER: &str = "application/vnd.google-apps.folder";

#[derive(Clone)]
struct Node {
    id: String,
    name: String,
    mime: String,
    parent: String,
    trashed: bool,
    created: usize,
    modified: String,
    /// Contents, oldest first.
    revisions: Vec<Vec<u8>>,
    /// The `modifiedTime` of each revision.
    times: Vec<String>,
    /// The revisions marked to be kept, counted from 1.
    kept: Vec<usize>,
    /// `appProperties`.
    props: serde_json::Map<String, Value>,
}

#[derive(Default)]
pub struct State {
    nodes: Vec<Node>,
    next: usize,
    changes: usize,
    uploads: HashMap<String, (Option<String>, Value)>,
    /// Files per page of a search; 0 gives all at once.
    pub page_size: usize,
    /// The next content upload stops halfway and the connection drops.
    pub cut_upload: bool,
    /// Another device's save, `(name, text)`, that lands just before that file's next content upload.
    pub race: Option<(String, String)>,
    /// Access tokens handed out, and how many of the first ones are refused.
    pub tokens: usize,
    pub refused_tokens: usize,
    /// A file of this name that the next full listing leaves out.
    pub left_out: Option<String>,
    /// The sign-in was taken away: no token is renewed.
    pub revoked: bool,
    /// Every call, as method and path.
    pub calls: Vec<String>,
}

impl State {
    fn add(&mut self, name: &str, mime: &str, parent: &str, data: Option<Vec<u8>>) -> String {
        self.next += 1;
        self.changes += 1;
        let id = format!("id{:04}", self.next);
        self.nodes.push(Node {
            id: id.clone(),
            name: name.into(),
            mime: mime.into(),
            parent: parent.into(),
            trashed: false,
            created: self.next,
            modified: now(),
            times: data.iter().map(|_| now()).collect(),
            revisions: data.into_iter().collect(),
            kept: Vec::new(),
            props: Default::default(),
        });
        id
    }

    fn node(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    fn live(&self, name: &str) -> Vec<&Node> {
        self.nodes
            .iter()
            .filter(|n| n.name == name && !n.trashed)
            .collect()
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

impl Node {
    /// The date a request gives the file, or the time of the request, and its properties merged
    /// key by key.
    fn take(&mut self, sent: &Value) {
        self.modified = sent["modifiedTime"]
            .as_str()
            .map_or_else(now, str::to_string);
        if let Some(p) = sent["appProperties"].as_object() {
            self.props.extend(p.clone());
        }
    }

    fn save(&mut self, data: Vec<u8>) {
        self.revisions.push(data);
        self.times.push(self.modified.clone());
    }
}

fn md5(data: &[u8]) -> String {
    Md5::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn meta(n: &Node) -> Value {
    let mut v = json!({
        "id": n.id, "name": n.name, "mimeType": n.mime, "parents": [n.parent],
        "createdTime": format!("{:08}", n.created), "trashed": n.trashed,
        "modifiedTime": n.modified, "appProperties": n.props,
    });
    if let Some(data) = n.revisions.last() {
        v["md5Checksum"] = json!(md5(data));
        v["size"] = json!(data.len().to_string());
        v["headRevisionId"] = json!(format!("r{}", n.revisions.len()));
    }
    v
}

pub struct Stub {
    port: u16,
    pub state: Arc<Mutex<State>>,
}

impl Stub {
    pub fn start() -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = shared.clone();
                thread::spawn(move || serve(stream, &state, port));
            }
        });
        Stub { port, state }
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// A client and addresses that lead here.
    pub fn google(&self) -> (Config, Urls) {
        let base = format!("http://127.0.0.1:{}", self.port);
        let mut config = Config::google("an-id", "a-secret");
        config.token_url = format!("{base}/token");
        let urls = Urls {
            api: format!("{base}/api"),
            upload: format!("{base}/upload"),
        };
        (config, urls)
    }

    /// The `appProperties` of the one file or folder of this name.
    pub fn props(&self, name: &str) -> Value {
        Value::Object(self.state().live(name)[0].props.clone())
    }

    /// How many files and folders of this name are not in the trash.
    pub fn count(&self, name: &str) -> usize {
        self.state().live(name).len()
    }

    /// The content of each file of this name that is not in the trash.
    pub fn read(&self, name: &str) -> Vec<String> {
        self.state()
            .live(name)
            .iter()
            .map(|n| String::from_utf8_lossy(n.revisions.last().unwrap()).into_owned())
            .collect()
    }

    /// Takes every file and folder of this name, and what is in them, off the account for good.
    pub fn delete(&self, name: &str) {
        let mut s = self.state();
        s.changes += 1;
        let gone: Vec<String> = s.live(name).iter().map(|n| n.id.clone()).collect();
        s.nodes
            .retain(|n| !gone.contains(&n.id) && !gone.contains(&n.parent));
    }

    /// A change somewhere on the account, so that the next run lists in full.
    pub fn touch(&self) {
        self.state().changes += 1;
    }

    pub fn rename(&self, name: &str, to: &str) {
        let mut s = self.state();
        s.changes += 1;
        for n in s.nodes.iter_mut().filter(|n| n.name == name) {
            n.name = to.into();
        }
    }

    /// Another file of this name next to the first one, as Drive allows.
    pub fn add_twin(&self, name: &str, text: &str) {
        let mut s = self.state();
        let twin = s.live(name)[0].clone();
        let (mime, parent) = (twin.mime.clone(), twin.parent.clone());
        s.add(name, &mime, &parent, Some(text.into()));
    }

    pub fn trash(&self, name: &str) {
        let mut s = self.state();
        s.changes += 1;
        for n in s.nodes.iter_mut().filter(|n| n.name == name) {
            n.trashed = true;
        }
    }
}

/// The quoted strings of a search, each with what stands before and after it.
fn terms(q: &str) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    let mut before = String::new();
    let mut chars = q.chars();
    while let Some(c) = chars.next() {
        if c != '\'' {
            before.push(c);
            continue;
        }
        let mut text = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => text.extend(chars.next()),
                '\'' => break,
                c => text.push(c),
            }
        }
        let parent = chars.as_str().starts_with(" in parents");
        out.push((std::mem::take(&mut before), text, parent));
    }
    out
}

fn search(s: &State, q: &str) -> Vec<Value> {
    let terms = terms(q);
    let pick = |want: &dyn Fn(&(String, String, bool)) -> bool| -> Vec<&str> {
        terms
            .iter()
            .filter(|t| want(t))
            .map(|t| t.1.as_str())
            .collect()
    };
    let parents = pick(&|t| t.2);
    let names = pick(&|t| t.0.ends_with("name = "));
    let mimes = pick(&|t| t.0.ends_with("mimeType = "));
    // `appProperties has { key='…' and value='…' }`
    let marks: Vec<(&str, &str)> = pick(&|t| t.0.ends_with("key="))
        .into_iter()
        .zip(pick(&|t| t.0.ends_with("value=")))
        .collect();
    let parent_ok = |p: &str| {
        parents.is_empty() || parents.contains(&p) || (parents.contains(&"root") && p == "root")
    };
    s.nodes
        .iter()
        .filter(|n| !n.trashed && parent_ok(&n.parent))
        .filter(|n| {
            marks
                .iter()
                .all(|(k, v)| n.props.get(*k).is_some_and(|p| p == v))
        })
        .filter(|n| names.is_empty() || names.contains(&n.name.as_str()))
        .filter(|n| mimes.is_empty() || mimes.contains(&n.mime.as_str()))
        .map(meta)
        .collect()
}

fn serve(stream: TcpStream, state: &Mutex<State>, port: u16) {
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    if r.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let (mut length, mut bearer) = (0, String::new());
    loop {
        let mut h = String::new();
        r.read_line(&mut h).unwrap();
        if h.trim().is_empty() {
            break;
        }
        let (k, v) = h.split_once(':').unwrap();
        match k.to_ascii_lowercase().as_str() {
            "content-length" => length = v.trim().parse().unwrap(),
            "authorization" => bearer = v.trim().trim_start_matches("Bearer ").to_string(),
            _ => {}
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let query: HashMap<&str, String> = query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k, percent_decode_str(v).decode_utf8_lossy().into_owned()))
        .collect();
    let mut s = state.lock().unwrap();
    s.calls.push(format!("{method} {path}"));
    if method == "PUT" && s.cut_upload {
        s.cut_upload = false;
        let mut half = vec![0; length / 2];
        let _ = r.read_exact(&mut half);
        return;
    }
    let mut body = vec![0; length];
    r.read_exact(&mut body).unwrap();
    let sent: Value = serde_json::from_slice(&body).unwrap_or_default();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let mut location = String::new();
    let refused = parts != ["token"]
        && bearer
            .trim_start_matches('a')
            .parse::<usize>()
            .is_ok_and(|n| n <= s.refused_tokens);
    let (status, reply): (u16, Vec<u8>) = if refused {
        (401, Vec::new())
    } else {
        let ok = |v: Value| (200, v.to_string().into_bytes());
        let missing = (404, Vec::new());
        match (method.as_str(), parts.as_slice()) {
            ("POST", ["token"]) if s.revoked => (400, br#"{"error":"invalid_grant"}"#.to_vec()),
            ("POST", ["token"]) => {
                s.tokens += 1;
                ok(json!({
                    "access_token": format!("a{}", s.tokens),
                    "refresh_token": "refresh",
                    "expires_in": 3600,
                }))
            }
            ("GET", ["api", "changes", "startPageToken"]) => {
                ok(json!({ "startPageToken": s.changes.to_string() }))
            }
            ("GET", ["api", "changes"]) => {
                let since: usize = query["pageToken"].parse().unwrap();
                let changes: Vec<Value> = (since..s.changes).map(|_| json!({})).collect();
                ok(json!({ "changes": changes, "newStartPageToken": s.changes.to_string() }))
            }
            // As Drive does, a search in a folder that is not there is an error.
            ("GET", ["api", "files"])
                if terms(&query["q"])
                    .iter()
                    .any(|t| t.2 && t.1 != "root" && !s.nodes.iter().any(|n| n.id == t.1)) =>
            {
                missing
            }
            ("GET", ["api", "files"]) => {
                let mut all = search(&s, &query["q"]);
                if query["q"] == "trashed = false"
                    && let Some(name) = s.left_out.take()
                {
                    all.retain(|f| f["name"] != name.as_str());
                }
                let from: usize = query.get("pageToken").map_or(0, |p| p.parse().unwrap());
                let size = if s.page_size == 0 {
                    all.len()
                } else {
                    s.page_size
                };
                let to = (from + size).min(all.len());
                let mut v = json!({ "files": all[from..to] });
                if to < all.len() {
                    v["nextPageToken"] = json!(to.to_string());
                }
                ok(v)
            }
            ("POST", ["api", "files"]) => {
                let parent = sent["parents"][0].as_str().unwrap().to_string();
                let id = s.add(sent["name"].as_str().unwrap(), FOLDER, &parent, None);
                s.node(&id).unwrap().take(&sent);
                ok(json!({ "id": id }))
            }
            ("GET", ["api", "files", id]) => match s.node(id) {
                Some(n) if query.contains_key("alt") => (200, n.revisions.last().unwrap().clone()),
                Some(n) => ok(meta(n)),
                None => missing,
            },
            ("GET", ["api", "files", id, "revisions"]) => match s.node(id) {
                Some(n) => {
                    // Drive sorts them by date, not by the order of the saves.
                    let mut order: Vec<usize> = (0..n.revisions.len()).collect();
                    order.sort_by_key(|i| &n.times[*i]);
                    let list: Vec<Value> = order
                        .into_iter()
                        .map(|i| {
                            json!({
                                "id": format!("r{}", i + 1),
                                "md5Checksum": md5(&n.revisions[i]),
                                "modifiedTime": n.times[i],
                            })
                        })
                        .collect();
                    ok(json!({ "revisions": list }))
                }
                None => missing,
            },
            ("GET", ["api", "files", id, "revisions", rev]) => {
                let at: usize = rev.trim_start_matches('r').parse().unwrap();
                let n = s.node(id).unwrap();
                if at == n.revisions.len() || n.kept.contains(&at) {
                    (200, n.revisions[at - 1].clone())
                } else {
                    let why = json!({"error": {"errors": [{"reason": "download_restricted_for_revision"}]}});
                    (403, why.to_string().into_bytes())
                }
            }
            ("PATCH", ["api", "files", id, "revisions", rev]) => {
                let at: usize = rev.trim_start_matches('r').parse().unwrap();
                if sent["keepForever"] == true {
                    s.node(id).unwrap().kept.push(at);
                }
                ok(json!({}))
            }
            ("PATCH", ["api", "files", id]) => {
                s.changes += 1;
                match s.node(id) {
                    Some(n) => {
                        n.take(&sent);
                        if let Some(name) = sent["name"].as_str() {
                            n.name = name.into();
                        }
                        if let Some(t) = sent["trashed"].as_bool() {
                            n.trashed = t;
                        }
                        if let Some(p) = query.get("addParents") {
                            n.parent = p.clone();
                        }
                        ok(meta(n))
                    }
                    None => missing,
                }
            }
            ("POST" | "PATCH", ["upload", "files", rest @ ..]) => {
                s.next += 1;
                let session = format!("s{}", s.next);
                let id = rest.first().map(|i| i.to_string());
                s.uploads.insert(session.clone(), (id, sent.clone()));
                location = format!("http://127.0.0.1:{port}/session/{session}");
                (200, Vec::new())
            }
            ("PUT", ["session", session]) => {
                let into = s.uploads.get(*session).and_then(|u| u.0.clone());
                let raced = s.race.as_ref().and_then(|(name, _)| {
                    let id = s.live(name)[0].id.clone();
                    (into.as_ref() == Some(&id)).then_some(id)
                });
                if let Some(id) = raced
                    && let Some((_, text)) = s.race.take()
                {
                    let n = s.node(&id).unwrap();
                    n.take(&Value::Null);
                    n.save(text.into_bytes());
                    s.changes += 1;
                }
                let (id, what) = s.uploads.remove(*session).unwrap();
                let id = match id {
                    Some(id) => {
                        s.changes += 1;
                        let n = s.node(&id).unwrap();
                        n.take(&what);
                        n.save(body);
                        id
                    }
                    None => {
                        let parent = what["parents"][0].as_str().unwrap().to_string();
                        let name = what["name"].as_str().unwrap();
                        let mime = what["mimeType"]
                            .as_str()
                            .unwrap_or("application/octet-stream");
                        let id = s.add(name, mime, &parent, Some(body));
                        let n = s.node(&id).unwrap();
                        n.take(&what);
                        n.times = vec![n.modified.clone()];
                        id
                    }
                };
                ok(meta(s.node(&id).unwrap()))
            }
            _ => missing,
        }
    };
    drop(s);
    let extra = if location.is_empty() {
        String::new()
    } else {
        format!("Location: {location}\r\n")
    };
    let mut out = r.into_inner();
    let _ = write!(
        out,
        "HTTP/1.1 {status} X\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    let _ = out.write_all(&reply);
}
