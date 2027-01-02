//! Writes: conditional ones, and the ways around a server that ignores conditions.

use std::time::{SystemTime, UNIX_EPOCH};

use ureq::http::Response;

use super::{STRONG_AFTER, WebDav, etag_header};
use crate::remote::{Cond, Error, Remote, Result, same_etag};

impl WebDav {
    /// For a server that ignores conditions: refuses the write when the item no longer meets
    /// `cond`.
    pub(super) fn check_cond(&self, rel: &str, cond: &Cond) -> Result<()> {
        if !self.check_first {
            return Ok(());
        }
        let now = self.current(rel)?;
        let ok = match cond {
            Cond::Match(e) => now.as_deref().is_some_and(|n| same_etag(n, e)),
            Cond::Absent => now.is_none(),
        };
        if ok { Ok(()) } else { Err(Error::Changed) }
    }

    /// Whether a refused `If-Match` for `etag` is only the server not vouching for a revision
    /// this new: the file still has it, marked weak.
    fn too_young(&self, rel: &str, etag: &str) -> Result<bool> {
        Ok(self
            .current(rel)?
            .is_some_and(|now| now.starts_with("W/") && same_etag(&now, etag)))
    }

    /// A request with write conditions. A 412 for a revision too new to match is asked again
    /// once the server can vouch for it.
    pub(super) fn conditional(
        &self,
        method: &str,
        rel: &str,
        cond: &Cond,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Response<ureq::Body>)> {
        let hs = cond_headers(cond);
        let mut all: Vec<(&str, &str)> = hs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        all.extend_from_slice(headers);
        let url = self.url(rel);
        let first = self.send(method, &url, &all, body)?;
        match cond {
            Cond::Match(e) if first.0 == 412 && self.too_young(rel, e)? => {
                std::thread::sleep(STRONG_AFTER);
                self.send(method, &url, &all, body)
            }
            _ => Ok(first),
        }
    }

    /// Uploads under a part name and moves the file into place, so that an upload that stops
    /// halfway, or fails on a full disk, leaves the version there untouched. For a server that
    /// ignores conditions, where a `PUT` gives nothing up by going this way; some of them write
    /// an upload straight into the file. [`Error::Unsupported`] when the server cannot move.
    fn put_aside(
        &self,
        path: &str,
        data: &[u8],
        cond: &Cond,
        headers: &[(&str, &str)],
    ) -> Result<String> {
        // For a new file the move itself refuses to write over another (`Overwrite: F`).
        if matches!(cond, Cond::Match(_)) {
            self.check_cond(path, cond)?;
        }
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let name = format!(
            "{}{}-{:08x}",
            self.part(),
            since.as_secs(),
            since.subsec_nanos() ^ std::process::id().rotate_left(16)
        );
        let part = match path.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{name}"),
            None => name,
        };
        let moved = self.upload_and_move(&part, path, data, cond, headers);
        if moved.is_err() {
            // What is left behind if this fails too is cleared by a later listing.
            let _ = self.send("DELETE", &self.url(&part), &[], &[]);
        }
        moved
    }

    fn upload_and_move(
        &self,
        part: &str,
        path: &str,
        data: &[u8],
        cond: &Cond,
        dated: &[(&str, &str)],
    ) -> Result<String> {
        let url = self.url(part);
        let (mut status, mut resp) = self.send("PUT", &url, dated, data)?;
        if matches!(status, 404 | 409) {
            self.make_parents(part)?;
            (status, resp) = self.send("PUT", &url, dated, data)?;
        }
        if !(200..=299).contains(&status) {
            return Err(Error::Other(format!("PUT {status}")));
        }
        let sent = etag_header(&resp);
        // Again, as near the move as can be.
        if matches!(cond, Cond::Match(_)) {
            self.check_cond(path, cond)?;
        }
        let dest = self.url(path);
        let over = match cond {
            Cond::Match(_) => "T",
            Cond::Absent => "F",
        };
        let headers = [("Destination", dest.as_str()), ("Overwrite", over)];
        let (status, _) = self.send("MOVE", &url, &headers, &[])?;
        match status {
            200..=299 => {}
            412 => return Err(Error::Changed),
            405 | 501 => return Err(Error::Unsupported),
            s => return Err(Error::Other(format!("MOVE {s}"))),
        }
        let now = self.etag_of(path)?;
        if sent.is_some_and(|e| same_etag(&e, &now)) {
            return Ok(now);
        }
        let (there, ..) = self.fetch(path)?;
        Ok(if there == data {
            now
        } else {
            "\"unknown\"".into()
        })
    }

    pub(super) fn put_once(
        &mut self,
        path: &str,
        data: &[u8],
        cond: &Cond,
        modified: Option<SystemTime>,
    ) -> Result<String> {
        // Nextcloud and ownCloud take the file's date from this header, in Unix seconds.
        let seconds = modified
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|t| t.as_secs().to_string());
        let dated: Vec<(&str, &str)> = seconds.iter().map(|s| ("X-OC-Mtime", s.as_str())).collect();
        // `folder_etags` marks a Nextcloud or ownCloud server.
        if self.folder_etags && matches!(cond, Cond::Match(_)) {
            self.wait_out_its_second(path)?;
        }
        if self.check_first {
            match self.put_aside(path, data, cond, &dated) {
                // A server that cannot move takes the upload under its own name.
                Err(Error::Unsupported) => {}
                done => return done,
            }
        }
        self.check_cond(path, cond)?;
        let mut tried_parents = false;
        loop {
            let (status, resp) = self.conditional("PUT", path, cond, &dated, data)?;
            match status {
                200..=299 => {
                    if let Some(e) = etag_header(&resp) {
                        return Ok(e);
                    }
                    // No ETag in the reply: read the file back, so a write by someone else in between
                    // shows up as a change rather than being taken for ours.
                    let there = self.get(path)?;
                    return Ok(if there.data == data {
                        there.rev
                    } else {
                        "\"unknown\"".into()
                    });
                }
                412 => return Err(Error::Changed),
                409 | 404 if !tried_parents => {
                    self.make_parents(path)?;
                    tried_parents = true;
                }
                s => return Err(Error::Other(format!("PUT {s}"))),
            }
        }
    }

    /// Makes every folder above `rel` that is missing, the account's own folder included: it is
    /// gone when someone deleted it on the server. Only for writes, so that a listing of a folder
    /// that is gone stays an error and never reads as "everything was deleted".
    pub(super) fn make_parents(&self, rel: &str) -> Result<()> {
        if matches!(self.propfind_folder("", "0"), Err(Error::NotFound)) {
            let (status, _) = self.send("MKCOL", &self.base, &[], &[])?;
            if !matches!(status, 201 | 405) {
                return Err(Error::Other(format!("MKCOL {status}")));
            }
        }
        let parts: Vec<&str> = rel.split('/').collect();
        for n in 1..parts.len() {
            let url = self.folder_url(&parts[..n].join("/"));
            let (status, _) = self.send("MKCOL", &url, &[], &[])?;
            if !matches!(status, 201 | 405) {
                return Err(Error::Other(format!("MKCOL {status}")));
            }
        }
        Ok(())
    }
}

fn cond_headers(cond: &Cond) -> Vec<(&'static str, String)> {
    match cond {
        // The strong form: a weak one never matches, and a listing may have given it for a file
        // that was only just written.
        Cond::Match(e) => vec![("If-Match", e.strip_prefix("W/").unwrap_or(e).to_string())],
        Cond::Absent => vec![("If-None-Match", "*".to_string())],
    }
}
