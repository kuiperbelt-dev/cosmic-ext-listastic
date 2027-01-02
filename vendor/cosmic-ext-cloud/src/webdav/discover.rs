//! From the address a person has at hand to the folder to sync: a Nextcloud server's address, the
//! one in the browser's address bar, or the WebDAV address from its settings.

use percent_encoding::{percent_decode_str, utf8_percent_encode};

use super::{SEGMENT, WebDav};
use crate::app::App;
use crate::remote::{Error, Result};

const PRINCIPAL_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:current-user-principal/></d:prop></d:propfind>"#;

/// Where a Nextcloud page's path starts, after the address the server is installed at.
const PAGES: [&str; 6] = ["/index.php", "/apps", "/login", "/settings", "/f/", "/s/"];

/// `address` as typed, with `https://` in front when it names no scheme.
pub fn with_scheme(address: &str) -> String {
    let a = address.trim();
    if a.is_empty() || a.contains("://") {
        a.to_string()
    } else {
        format!("https://{a}")
    }
}

/// Signs in and returns the URL of the folder to sync. A WebDAV folder is taken as it is, except
/// for the top of a Nextcloud account, which holds all of the person's files. There the app's
/// folder is taken, and made when it is missing.
pub fn connect(app: &'static App, address: &str, user: &str, password: &str) -> Result<String> {
    let Some(nextcloud) = Guess::of(address) else {
        // Not a Nextcloud address by its looks; it is one if the server says who signed in.
        let w = WebDav::new(app, address, user, password);
        return match w.check() {
            Ok(()) => Ok(address.to_string()),
            Err(e @ (Error::Auth | Error::Offline(_))) => Err(e),
            // A WebDAV address is never read as a page's.
            Err(e) if address.contains("/remote.php") => Err(e),
            Err(e) => match Guess::page(address).find(app, user, password) {
                Err(Error::Auth) => Err(Error::Auth),
                found => found.map_err(|_| e),
            },
        };
    };
    nextcloud.find(app, user, password)
}

/// A Nextcloud server and the folder of the account to sync.
struct Guess {
    /// Where the server is installed, without a trailing `/`.
    root: String,
    /// Below the account's files, percent-decoded, without `/` at either end.
    folder: String,
}

impl Guess {
    /// For an address that holds Nextcloud's `remote.php` and names no folder to take as it is.
    fn of(address: &str) -> Option<Guess> {
        let (root, rest) = address.split_once("/remote.php")?;
        let rest = rest.trim_matches('/');
        let folder = match rest.split('/').collect::<Vec<_>>().as_slice() {
            // All of an account's files: `USER` below them is no folder yet.
            [""] | ["dav"] | ["dav", "files"] | ["dav", "files", _] => String::new(),
            ["webdav", folder @ ..] => folder.join("/"),
            // A folder below the files, or an address of another kind: taken as it is.
            _ => return None,
        };
        Some(Guess::new(root, &decode(&folder)))
    }

    /// For the server's address, or one copied from the browser.
    fn page(address: &str) -> Guess {
        let (address, query) = address.split_once('?').unwrap_or((address, ""));
        let address = address.split('#').next().unwrap_or(address);
        let host = address.find("://").map_or(0, |i| i + 3);
        let path = address[host..]
            .find('/')
            .map_or(address.len(), |i| host + i);
        let end = PAGES
            .iter()
            .filter_map(|p| address[path..].find(p).map(|i| path + i))
            .min()
            .unwrap_or(address.len());
        // The files app puts the open folder in `dir`.
        let folder = query
            .split('&')
            .find_map(|p| p.strip_prefix("dir="))
            .map(|d| decode(&d.replace('+', " ")))
            .unwrap_or_default();
        Guess::new(&address[..end], &folder)
    }

    fn new(root: &str, folder: &str) -> Guess {
        Guess {
            root: root.trim_end_matches('/').to_string(),
            folder: folder.trim_matches('/').to_string(),
        }
    }

    fn find(&self, app: &'static App, user: &str, password: &str) -> Result<String> {
        let dav = format!("{}/remote.php/dav", self.root);
        let account = account(app, &dav, user, password)?;
        let folder = if self.folder.is_empty() {
            app.dav_folder
        } else {
            &self.folder
        };
        let encoded: Vec<String> = folder
            .split('/')
            .map(|s| utf8_percent_encode(s, SEGMENT).to_string())
            .collect();
        let url = format!("{dav}/files/{account}/{}", encoded.join("/"));
        let w = WebDav::new(app, &url, user, password);
        match w.check() {
            Err(Error::NotFound) if self.folder.is_empty() => {
                let (status, _) = w.send("MKCOL", &w.base, &[], &[])?;
                if !matches!(status, 201 | 405) {
                    return Err(Error::Other(format!("MKCOL {status}")));
                }
                w.check()?;
            }
            checked => checked?,
        }
        Ok(url)
    }
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// The account's id as it appears in paths, which is not always the name signed in with.
fn account(app: &'static App, dav: &str, user: &str, password: &str) -> Result<String> {
    let w = WebDav::new(app, dav, user, password);
    let headers = [
        ("Depth", "0"),
        ("Content-Type", "application/xml; charset=utf-8"),
    ];
    let (status, mut resp) = w.send("PROPFIND", &w.base, &headers, PRINCIPAL_BODY.as_bytes())?;
    if status != 207 {
        return Err(Error::Other(format!("PROPFIND {status}")));
    }
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| Error::Offline(e.to_string()))?;
    let doc = roxmltree::Document::parse(&body)
        .map_err(|e| Error::Other(format!("bad PROPFIND reply: {e}")))?;
    doc.descendants()
        .find(|n| n.tag_name().name() == "current-user-principal")
        .and_then(|n| n.descendants().find(|n| n.tag_name().name() == "href"))
        .and_then(|n| n.text())
        .and_then(|href| href.trim().trim_end_matches('/').rsplit('/').next())
        .map(str::to_string)
        .ok_or_else(|| Error::Other("the server did not say who signed in".into()))
}
