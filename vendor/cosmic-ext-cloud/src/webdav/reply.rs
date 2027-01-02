//! Reading a server's `PROPFIND` replies.

use percent_encoding::percent_decode_str;

use crate::remote::{Error, Result};

/// One `<d:response>` of a multistatus reply.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Prop {
    /// Path below the folder, without a trailing `/`; empty for the folder itself.
    pub(super) rel: String,
    pub(super) dir: bool,
    pub(super) etag: String,
    pub(super) size: u64,
    /// The server gave an ownCloud file id.
    pub(super) oc_id: bool,
    /// The server reported the item in full: its type (or a size, which only files have), and for
    /// a file its ETag. An entry it refused (a 403 or 404 propstat, or a status in place of
    /// properties) is not.
    pub(super) ok: bool,
}

/// One `<d:response>` before it is placed below the folder.
pub(super) struct RawProp {
    /// The decoded path of the href, without a trailing `/`.
    pub(super) path: String,
    pub(super) prop: Prop,
}

/// The `getlastmodified` of the one item in a `207` reply.
pub(super) fn last_modified(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let node = doc
        .descendants()
        .find(|n| n.tag_name().name() == "getlastmodified")?;
    node.text().map(|t| t.trim().to_string())
}

/// Reads a `207 Multi-Status` reply.
pub(super) fn parse_multistatus(xml: &str) -> Result<Vec<RawProp>> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| Error::Other(format!("bad PROPFIND reply: {e}")))?;
    let dav = |n: &roxmltree::Node, name: &str| {
        n.tag_name().name() == name && n.tag_name().namespace() == Some("DAV:")
    };
    let mut out = Vec::new();
    for resp in doc.descendants().filter(|n| dav(n, "response")) {
        let Some(href) = resp
            .descendants()
            .find(|n| dav(n, "href"))
            .and_then(|n| n.text())
        else {
            return Err(Error::Other("a reply entry has no href".into()));
        };
        // Only the properties the server found (status 200) count.
        let ok_props = resp.children().filter(|n| dav(n, "propstat")).filter(|ps| {
            ps.children()
                .find(|n| dav(n, "status"))
                .and_then(|n| n.text())
                .is_none_or(|s| s.contains(" 200"))
        });
        let mut prop = Prop {
            rel: String::new(),
            dir: false,
            etag: String::new(),
            size: 0,
            oc_id: false,
            ok: false,
        };
        let mut typed = false;
        for ps in ok_props {
            for n in ps.descendants() {
                if dav(&n, "resourcetype") {
                    typed = true;
                } else if dav(&n, "getetag") {
                    prop.etag = n.text().unwrap_or("").trim().to_string();
                } else if dav(&n, "getcontentlength") {
                    typed |= n.text().is_some_and(|t| !t.trim().is_empty());
                    prop.size = n.text().unwrap_or("0").trim().parse().unwrap_or(0);
                } else if dav(&n, "collection") {
                    prop.dir = true;
                } else if n.tag_name().name() == "id"
                    && n.tag_name().namespace() == Some("http://owncloud.org/ns")
                    && n.text().is_some_and(|t| !t.trim().is_empty())
                {
                    prop.oc_id = true;
                }
            }
        }
        prop.ok = typed && (prop.dir || !prop.etag.is_empty());
        // An href may be a full URL or a path.
        let path = match href.split_once("://") {
            Some((_, rest)) => rest.find('/').map_or("/", |i| &rest[i..]),
            None => href,
        };
        let path = percent_decode_str(path).decode_utf8_lossy().into_owned();
        out.push(RawProp {
            path: path.trim_end_matches('/').to_string(),
            prop,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_without_its_properties_is_not_ok() {
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:">
 <d:response><d:href>/n/Work/</d:href>
  <d:propstat><d:prop><d:getetag/><d:resourcetype/></d:prop><d:status>HTTP/1.1 403 Forbidden</d:status></d:propstat>
 </d:response>
 <d:response><d:href>/n/Shared/</d:href><d:status>HTTP/1.1 423 Locked</d:status></d:response>
 <d:response><d:href>/n/NoTag.md</d:href>
  <d:propstat><d:prop><d:getetag></d:getetag><d:getcontentlength>4</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response><d:href>/n/Plan.md</d:href>
  <d:propstat><d:prop><d:getetag>"p"</d:getetag><d:getcontentlength>4</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  <d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;
        let ok: Vec<(String, bool)> = parse_multistatus(xml)
            .unwrap()
            .into_iter()
            .map(|r| (r.path, r.prop.ok))
            .collect();
        assert_eq!(
            ok,
            vec![
                ("/n/Work".to_string(), false),
                ("/n/Shared".to_string(), false),
                ("/n/NoTag.md".to_string(), false),
                ("/n/Plan.md".to_string(), true),
            ]
        );
    }
}
