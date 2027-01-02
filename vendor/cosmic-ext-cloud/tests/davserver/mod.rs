//! A small WebDAV server over a temp folder, on 127.0.0.1, for tests and the screenshot run.
//!
//! It speaks the parts the sync uses: `PROPFIND` (depth 0 and 1), `GET`, `PUT` with
//! `If-Match` and `If-None-Match: *`, `DELETE`, `MOVE` with `Overwrite: F`, `MKCOL`, and Basic sign-in.
//! ETags are content hashes; a folder's ETag covers everything below it, as Nextcloud's does.
//! `offline` makes it drop every connection. `odd` holds switches that make it behave like
//! servers and proxies seen in the wild.

#![allow(dead_code)]

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use base64::Engine as _;
use sha2::{Digest, Sha256};

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub struct DavServer {
    pub port: u16,
    pub root: PathBuf,
    pub offline: Arc<AtomicBool>,
    pub odd: Arc<Odd>,
    auth: Arc<Mutex<String>>,
    /// Every request taken, as method and path.
    pub requests: Arc<Mutex<Vec<String>>>,
}

/// Ways the server can misbehave.
#[derive(Default)]
pub struct Odd {
    /// Carries out writes whatever their `If-Match` or `If-None-Match` say (rclone 1.60 does).
    pub ignore_conditions: AtomicBool,
    /// In the reply that lists this path from its folder, the entry's properties are refused (403).
    pub refuse_entry: Mutex<Option<String>>,
    /// `GET` replies mark the ETag `-gzip`, as Apache with mod_deflate does.
    pub gzip_etag: AtomicBool,
    /// `MOVE` is not allowed (405).
    pub no_move: AtomicBool,
    /// A `MOVE` to a folder that is not there gets 403, as Go's x/net/webdav (rclone) answers.
    pub move_parent_403: AtomicBool,
    /// Apache's `mod_dav`: a folder asked for without its `/` is redirected to it, a file's ETag
    /// is weak for the first second after a write and then fails `If-Match`, and a `MOVE` into a
    /// missing folder gets 500.
    pub apache: AtomicBool,
    /// The next `PUT` longer than this many bytes stops there: the file holds what arrived and
    /// the connection drops without a reply, as rclone 1.60 leaves an interrupted upload.
    pub cut_put: Mutex<Option<usize>>,
    /// Room for one file: a longer `PUT` removes the file it was writing over and gets 405, as
    /// rclone 1.60 does on a full disk.
    pub room: Mutex<Option<usize>>,
    /// Nextcloud's local storage: a file's ETag stays as it is for every write within the same
    /// second.
    pub etag_by_second: AtomicBool,
    /// Serves the folder as Nextcloud does: the account `kit`'s files under
    /// `/remote.php/dav/files/kit/`, who signed in under `/remote.php/dav/`, and web pages that
    /// answer 405 everywhere else.
    pub nextcloud: AtomicBool,
    /// Every `GET` is redirected here.
    pub redirect_get: Mutex<Option<String>>,
}

const PREFIX: &str = "/dav/";
const FILES: &str = "/remote.php/dav/files/kit/";

impl DavServer {
    /// Serves `root` at `http://127.0.0.1:PORT/dav/` for `user` with `password`.
    pub fn start(root: &Path, user: &str, password: &str) -> DavServer {
        DavServer::start_on(root, 0, user, password)
    }

    /// As `start`, on a given port (0 picks a free one).
    pub fn start_on(root: &Path, port: u16, user: &str, password: &str) -> DavServer {
        fs::create_dir_all(root).unwrap();
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let offline = Arc::new(AtomicBool::new(false));
        let odd = Arc::new(Odd::default());
        let auth = Arc::new(Mutex::new(basic(user, password)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let ctx = Arc::new(Ctx {
            requests: requests.clone(),
            root: root.to_path_buf(),
            auth: auth.clone(),
            offline: offline.clone(),
            odd: odd.clone(),
        });
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let ctx = ctx.clone();
                thread::spawn(move || serve(stream, &ctx));
            }
        });
        DavServer {
            port,
            root: root.to_path_buf(),
            offline,
            odd,
            auth,
            requests,
        }
    }

    /// From the next request on, only this sign-in is taken.
    pub fn set_password(&self, user: &str, password: &str) {
        *self.auth.lock().unwrap() = basic(user, password);
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}{PREFIX}", self.port)
    }

    pub fn set_offline(&self, off: bool) {
        self.offline.store(off, Ordering::SeqCst);
    }
}

fn basic(user: &str, password: &str) -> String {
    let both = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
    format!("Basic {both}")
}

struct Ctx {
    requests: Arc<Mutex<Vec<String>>>,
    root: PathBuf,
    auth: Arc<Mutex<String>>,
    offline: Arc<AtomicBool>,
    odd: Arc<Odd>,
}

struct Req {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_req(r: &mut BufReader<TcpStream>) -> Option<Req> {
    let mut line = String::new();
    if r.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).ok()?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let mut body = Vec::new();
    if let Some(n) = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
    {
        body.resize(n, 0);
        r.read_exact(&mut body).ok()?;
    } else if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.contains("chunked"))
    {
        loop {
            let mut size = String::new();
            r.read_line(&mut size).ok()?;
            let n = usize::from_str_radix(size.trim(), 16).ok()?;
            let mut chunk = vec![0; n + 2];
            r.read_exact(&mut chunk).ok()?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
    }
    let path = target
        .split_once("://")
        .map_or(target.as_str(), |(_, rest)| {
            rest.find('/').map_or("/", |i| &rest[i..])
        })
        .to_string();
    Some(Req {
        method,
        path,
        headers,
        body,
    })
}

fn serve(stream: TcpStream, ctx: &Ctx) {
    let mut w = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut r = BufReader::new(stream);
    loop {
        if ctx.offline.load(Ordering::SeqCst) {
            return;
        }
        let Some(req) = read_req(&mut r) else { return };
        if ctx.offline.load(Ordering::SeqCst) {
            return;
        }
        ctx.requests
            .lock()
            .unwrap()
            .push(format!("{} {}", req.method, req.path));
        if req.method == "PUT" {
            let mut cut = ctx.odd.cut_put.lock().unwrap();
            if let Some(n) = cut.filter(|n| req.body.len() > *n) {
                *cut = None;
                let part = Req {
                    body: req.body[..n].to_vec(),
                    ..req
                };
                handle(ctx, &part);
                return;
            }
        }
        let (status, headers, body) = handle(ctx, &req);
        let mut out = format!(
            "HTTP/1.1 {status} {}\r\nContent-Length: {}\r\n",
            reason(status),
            body.len()
        );
        for (k, v) in headers {
            out.push_str(&format!("{k}: {v}\r\n"));
        }
        out.push_str("\r\n");
        if w.write_all(out.as_bytes()).is_err() || w.write_all(&body).is_err() {
            return;
        }
    }
}

fn reason(s: u16) -> &'static str {
    match s {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        207 => "Multi-Status",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        412 => "Precondition Failed",
        _ => "Other",
    }
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

fn encode(rel: &str) -> String {
    rel.split('/')
        .map(|p| {
            percent_encoding::utf8_percent_encode(p, percent_encoding::NON_ALPHANUMERIC).to_string()
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn etag(p: &Path) -> Option<String> {
    let m = fs::metadata(p).ok()?;
    if m.is_dir() {
        let mut parts: Vec<String> = fs::read_dir(p)
            .ok()?
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with(".dav"))
            .filter_map(|e| {
                Some(format!(
                    "{}={}",
                    e.file_name().to_string_lossy(),
                    etag(&e.path())?
                ))
            })
            .collect();
        parts.sort();
        Some(format!("\"d{}\"", &hash(parts.join("/").as_bytes())[..16]))
    } else {
        Some(format!("\"{}\"", &hash(&fs::read(p).ok()?)[..16]))
    }
}

/// A time as HTTP headers and `getlastmodified` write it.
fn http_date(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(t)
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string()
}

fn second_etag(p: &Path) -> Option<String> {
    let m = fs::metadata(p).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let name = hash(p.to_string_lossy().as_bytes());
    Some(format!("\"s{}-{}\"", t.as_secs(), &name[..8]))
}

type Reply = (u16, Vec<(String, String)>, Vec<u8>);

fn plain(status: u16) -> Reply {
    (status, Vec::new(), Vec::new())
}

fn handle(ctx: &Ctx, req: &Req) -> Reply {
    if req.headers.get("authorization") != Some(&*ctx.auth.lock().unwrap()) {
        return (
            401,
            vec![("WWW-Authenticate".into(), "Basic realm=\"test\"".into())],
            Vec::new(),
        );
    }
    if req.method == "GET"
        && let Some(to) = ctx.odd.redirect_get.lock().unwrap().clone()
    {
        return (302, vec![("Location".into(), to)], Vec::new());
    }
    let nextcloud = ctx.odd.nextcloud.load(Ordering::SeqCst);
    let prefix = if nextcloud { FILES } else { PREFIX };
    if nextcloud && decode(&req.path).trim_end_matches('/') == "/remote.php/dav" {
        let xml = "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>/remote.php/dav/</d:href><d:propstat><d:prop><d:current-user-principal><d:href>/remote.php/dav/principals/users/kit/</d:href></d:current-user-principal></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>";
        return (207, Vec::new(), xml.as_bytes().to_vec());
    }
    let Some(rel) = decode(&req.path)
        .strip_prefix(prefix.trim_end_matches('/'))
        .map(|r| r.trim_matches('/').to_string())
    else {
        return plain(if nextcloud { 405 } else { 404 });
    };
    let fs_path = |rel: &str| {
        rel.split('/')
            .filter(|s| !s.is_empty())
            .fold(ctx.root.clone(), |p, s| p.join(s))
    };
    let path = fs_path(&rel);
    let apache = ctx.odd.apache.load(Ordering::SeqCst);
    if apache && !rel.is_empty() && !req.path.ends_with('/') && path.is_dir() {
        let to = format!("{PREFIX}{}/", encode(&rel));
        return (301, vec![("Location".into(), to)], Vec::new());
    }
    let young = |p: &Path| {
        apache
            && fs::metadata(p)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_millis() < 1000))
            && p.is_file()
    };
    let by_second = ctx.odd.etag_by_second.load(Ordering::SeqCst);
    let shown = |p: &Path| {
        if by_second && p.is_file() {
            return second_etag(p);
        }
        etag(p).map(|e| if young(p) { format!("W/{e}") } else { e })
    };
    let current = shown(&path);
    let ignore = ctx.odd.ignore_conditions.load(Ordering::SeqCst);
    let if_match_ok = match req.headers.get("if-match") {
        Some(want) => ignore || (!young(&path) && current.as_deref() == Some(want.as_str())),
        None => true,
    };
    let if_none_ok = match req.headers.get("if-none-match") {
        Some(v) if v == "*" => ignore || current.is_none(),
        _ => true,
    };
    match req.method.as_str() {
        "PROPFIND" => {
            let Ok(m) = fs::metadata(&path) else {
                return plain(404);
            };
            let mut items = vec![(rel.clone(), path.clone())];
            if m.is_dir() && req.headers.get("depth").map(String::as_str) != Some("0") {
                let mut kids: Vec<_> = fs::read_dir(&path).unwrap().flatten().collect();
                kids.sort_by_key(|e| e.file_name());
                for e in kids {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with(".dav") {
                        continue;
                    }
                    let r = if rel.is_empty() {
                        name
                    } else {
                        format!("{rel}/{name}")
                    };
                    items.push((r, e.path()));
                }
            }
            let refused = ctx.odd.refuse_entry.lock().unwrap().clone();
            let mut xml = String::from("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">");
            for (r, p) in items {
                let dir = p.is_dir();
                let href = format!(
                    "{prefix}{}{}",
                    encode(&r),
                    if dir && !r.is_empty() { "/" } else { "" }
                );
                let size = if dir {
                    String::new()
                } else {
                    format!(
                        "<d:getcontentlength>{}</d:getcontentlength>",
                        fs::metadata(&p).map(|m| m.len()).unwrap_or(0)
                    )
                };
                let rt = if dir {
                    "<d:resourcetype><d:collection/></d:resourcetype>"
                } else {
                    "<d:resourcetype/>"
                };
                if refused.as_ref() == Some(&r) && r != rel {
                    xml.push_str(&format!(
                        "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getetag/><d:resourcetype/></d:prop><d:status>HTTP/1.1 403 Forbidden</d:status></d:propstat></d:response>"
                    ));
                    continue;
                }
                let modified = fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .map(http_date)
                    .unwrap_or_default();
                xml.push_str(&format!(
                    "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getetag>{}</d:getetag><d:getlastmodified>{modified}</d:getlastmodified>{size}{rt}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                    shown(&p).unwrap_or_default().replace('"', "&quot;")
                ));
            }
            xml.push_str("</d:multistatus>");
            let mut headers = vec![("Content-Type".into(), "application/xml".into())];
            headers.push(("Date".into(), http_date(std::time::SystemTime::now())));
            (207, headers, xml.into_bytes())
        }
        "GET" => match fs::read(&path) {
            Ok(data) if path.is_file() => {
                let e = current.unwrap_or_default();
                let e = if ctx.odd.gzip_etag.load(Ordering::SeqCst) {
                    format!("{}-gzip\"", e.trim_end_matches('"'))
                } else {
                    e
                };
                let modified = fs::metadata(&path).and_then(|m| m.modified()).unwrap();
                let headers = vec![
                    ("ETag".into(), e),
                    ("Last-Modified".into(), http_date(modified)),
                ];
                (200, headers, data)
            }
            _ => plain(404),
        },
        "PUT" => {
            if !if_match_ok || !if_none_ok {
                return plain(412);
            }
            if !path.parent().is_some_and(Path::is_dir) {
                return plain(409);
            }
            if ctx
                .odd
                .room
                .lock()
                .unwrap()
                .is_some_and(|n| req.body.len() > n)
            {
                let _ = fs::remove_file(&path);
                return plain(405);
            }
            let tmp = path.with_file_name(format!(".dav-{}", std::process::id()));
            fs::write(&tmp, &req.body).unwrap();
            if let Some(s) = req.headers.get("x-oc-mtime") {
                let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(s.parse().unwrap());
                let f = fs::File::options().write(true).open(&tmp).unwrap();
                f.set_modified(t).unwrap();
            }
            fs::rename(&tmp, &path).unwrap();
            let status = if current.is_some() { 204 } else { 201 };
            (
                status,
                vec![("ETag".into(), shown(&path).unwrap())],
                Vec::new(),
            )
        }
        "DELETE" => {
            if current.is_none() {
                return plain(404);
            }
            if !if_match_ok {
                return plain(412);
            }
            if path.is_dir() {
                fs::remove_dir_all(&path).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
            plain(204)
        }
        "MKCOL" => {
            if path.exists() {
                return plain(405);
            }
            if !path.parent().is_some_and(Path::is_dir) {
                return plain(409);
            }
            fs::create_dir(&path).unwrap();
            plain(201)
        }
        "MOVE" => {
            if ctx.odd.no_move.load(Ordering::SeqCst) {
                return plain(405);
            }
            if current.is_none() {
                return plain(404);
            }
            if !if_match_ok {
                return plain(412);
            }
            let Some(dest) = req.headers.get("destination") else {
                return plain(400);
            };
            let dest = dest
                .split_once("://")
                .map_or(dest.as_str(), |(_, r)| r.find('/').map_or("/", |i| &r[i..]));
            let Some(drel) = decode(dest)
                .strip_prefix(PREFIX)
                .map(|r| r.trim_matches('/').to_string())
            else {
                return plain(400);
            };
            let to = fs_path(&drel);
            if to.exists() && req.headers.get("overwrite").map(String::as_str) == Some("F") {
                return plain(412);
            }
            if !to.parent().is_some_and(Path::is_dir) {
                if apache {
                    return plain(500);
                }
                return plain(if ctx.odd.move_parent_403.load(Ordering::SeqCst) {
                    403
                } else {
                    409
                });
            }
            fs::rename(&path, &to).unwrap();
            plain(201)
        }
        _ => plain(405),
    }
}
