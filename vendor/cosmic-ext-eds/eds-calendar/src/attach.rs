//! Every write to a calendar or task list, without attachments that would send files of this computer.
//!
//! EDS shows an attachment that is stored in an entry as a `file://` link to a copy in the calendar's own folder, and
//! puts the content of the file back in when it sends the entry. It does that with any `file://` link, also one that
//! someone else wrote into a shared entry. So only links to EDS's own copies are left in.
//!
//! EDS sends a series whole, with each changed day as it holds it, whichever part is written. A part with such a link
//! is therefore written without it first. With two of them there is no order that sends neither, and nothing is
//! written.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use zbus::blocking::Proxy;

use crate::client::{Error, code, stored_components};
use crate::held::{etag, with_etag};
use crate::log::warn;
use crate::text::{split_line, unescape, unfold};

/// The error of a write that would send files of this computer. Nothing was written.
pub const LOCAL_FILES: &str = "local-files";

/// What this process has opened and made.
#[derive(Default)]
struct Seen {
    /// The attachment folders of the calendars and task lists.
    folders: HashSet<String>,
    /// The UIDs of entries added here. One that was moved here links to copies in the folder it came from.
    added: HashSet<String>,
}

fn seen<T>(f: impl FnOnce(&mut Seen) -> T) -> T {
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let mut held = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    f(held.get_or_insert_default())
}

/// Remembers the attachment folder of an opened calendar or task list.
pub(crate) fn opened(cal: &Proxy<'_>) {
    if let Ok(folder) = cal.get_property::<String>("CacheDir") {
        seen(|s| s.folders.insert(folder));
    }
}

/// The attachment folder of `cal`; None for one that is only on this computer, from which EDS sends nothing.
fn folder(cal: &Proxy<'_>) -> Result<Option<String>, Error> {
    let can: Vec<String> = cal.get_property("Capabilities").map_err(code)?;
    // EDS says this of every calendar that has a server.
    if !can.is_empty() && !can.iter().any(|c| c == "refresh-supported") {
        return Ok(None);
    }
    cal.get_property("CacheDir").map(Some).map_err(code)
}

/// `CreateObjects` with one component; returns the UIDs EDS answers with.
pub(crate) fn create(cal: &Proxy<'_>, text: String) -> Result<Vec<String>, Error> {
    let uid = uid_of(&text);
    seen(|s| s.added.insert(uid));
    let text = match folder(cal)? {
        Some(folder) => safe(&text, &folder),
        None => text,
    };
    cal.call("CreateObjects", &(vec![text], 0u32)).map_err(code)
}

/// `ModifyObjects` with one component.
pub(crate) fn modify(cal: &Proxy<'_>, text: &str, kind: &str, flags: u32) -> Result<(), Error> {
    let mut text = text.to_string();
    if let Some(folder) = folder(cal)? {
        text = safe(&text, &folder);
        let rid = rid_of(&text);
        if let Some(version) = clear_others(cal, &folder, &uid_of(&text), &rid, flags)? {
            text = with_etag(&text, &version);
        }
    }
    write(cal, text, kind, flags)
}

/// `RemoveObjects` for the entry `uid`, or its day `rid` when that is not empty.
pub(crate) fn remove(
    cal: &Proxy<'_>,
    uid: &str,
    rid: &str,
    kind: &str,
    flags: u32,
) -> Result<(), Error> {
    // Without one day of a series EDS sends the rest of it.
    if !rid.is_empty()
        && let Some(folder) = folder(cal)?
    {
        clear_others(cal, &folder, uid, &Some(rid.to_string()), flags)?;
    }
    let ids = vec![(uid.to_string(), rid.to_string())];
    cal.call_method("RemoveObjects", &(ids, kind, flags))
        .map(drop)
        .map_err(code)
}

fn write(cal: &Proxy<'_>, text: String, kind: &str, flags: u32) -> Result<(), Error> {
    cal.call_method("ModifyObjects", &(vec![text], kind, flags))
        .map(drop)
        .map_err(code)
}

/// Makes the parts of the entry `uid` other than `rid` safe to send, and returns the version the entry has then, when
/// that took a write.
fn clear_others(
    cal: &Proxy<'_>,
    folder: &str,
    uid: &str,
    rid: &Option<String>,
    flags: u32,
) -> Result<Option<String>, Error> {
    let held = stored_components(cal, uid)?.components;
    let unsafe_parts: Vec<&String> = held.iter().filter(|t| foreign(t, folder) > 0).collect();
    match unsafe_parts[..] {
        [] => Ok(None),
        [one] if rid_of(one) == *rid => Ok(None),
        [one] => {
            let kind = if rid_of(one).is_some() { "this" } else { "all" };
            write(cal, safe(one, folder), kind, flags)?;
            Ok(etag(&stored_components(cal, uid)?.components))
        }
        _ => {
            warn(
                "attachments-unsafe",
                &format!(
                    "a write was not made: {} parts link to files here",
                    unsafe_parts.len()
                ),
            );
            Err(Error(LOCAL_FILES.into()))
        }
    }
}

/// Whether EDS would send files of this computer with the entry whose parts are `held`, from the calendar with the
/// attachment folder `folder`.
pub fn sends_files(held: &[String], folder: &str) -> bool {
    held.iter().any(|t| foreign(t, folder) > 0)
}

/// How many attachments of `component` link to a file that is not one of EDS's copies.
fn foreign(component: &str, folder: &str) -> usize {
    split(component, folder).1
}

/// `component` without the attachments that link to a file that is not one of EDS's copies.
fn safe(component: &str, folder: &str) -> String {
    match split(component, folder) {
        (_, 0) => component.to_string(),
        (kept, n) => {
            let line = format!("{n} attachments left out: links to files here");
            warn("attachments-left-out", &line);
            kept
        }
    }
}

fn split(component: &str, folder: &str) -> (String, usize) {
    let uid = uid_of(component);
    let (mut inside, mut kept, mut left_out) = (Vec::new(), String::new(), 0);
    for line in unfold(component) {
        let upper = line.trim().to_ascii_uppercase();
        if let Some(name) = upper.strip_prefix("BEGIN:") {
            inside.push(name.to_string());
        } else if upper.starts_with("END:") {
            inside.pop();
        }
        // EDS sends the sound of an alarm as the link it is.
        let in_alarm = inside.last().is_some_and(|n| n == "VALARM");
        if !in_alarm && is_file_link(&line) && !is_own_copy(&line, folder, &uid) {
            left_out += 1;
        } else if !line.is_empty() {
            kept.push_str(&line);
            kept.push_str("\r\n");
        }
    }
    (kept, left_out)
}

/// True for an ATTACH line with a `file:` link, however it is written. EDS takes backslashes out and skips spaces
/// before it looks at a link.
pub(crate) fn is_file_link(line: &str) -> bool {
    let line: String = line
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && *c != '\\')
        .collect::<String>()
        .to_ascii_lowercase();
    line.strip_prefix("attach")
        .is_some_and(|rest| rest.starts_with([':', ';']) && rest.contains(":file:"))
}

/// Whether an ATTACH line of the entry `uid` links to a copy that EDS made: a file in `folder`, or for an entry added
/// here in the folder of another calendar, under the entry's name. The Exchange backends keep theirs in subfolders of
/// `attachments`.
fn is_own_copy(line: &str, folder: &str, uid: &str) -> bool {
    let Some(path) = split_line(line).and_then(|(_, _, value)| path_of(&unescape(value))) else {
        return false;
    };
    let within = |folder: &str| {
        let name = path.strip_prefix(folder)?.strip_prefix('/')?;
        let plain = name.split('/').all(|n| !matches!(n, "" | "." | ".."));
        // The calendar's database is in the same folder.
        (plain && !name.starts_with("cache.db") && !is_led_out(&path, folder)).then_some(name)
    };
    let from_another = || {
        let folders = seen(|s| match s.added.contains(uid) {
            true => s.folders.clone(),
            false => HashSet::new(),
        });
        let mut names = folders.iter().filter_map(|f| within(f));
        names.any(|name| name.starts_with("attachments/") || is_named_for(name, uid))
    };
    within(folder).is_some() || from_another()
}

/// Whether `path` is no plain file or a symbolic link on its way leads out of `folder`. A copy that is missing does
/// not: EDS then refuses the write, where leaving it out would take it off the server.
fn is_led_out(path: &str, folder: &str) -> bool {
    let Ok(real) = Path::new(path).canonicalize() else {
        return false;
    };
    let below = Path::new(path).strip_prefix(folder);
    let expected = Path::new(folder).canonicalize().ok().zip(below.ok());
    !real.is_file() || expected.is_none_or(|(folder, name)| real != folder.join(name))
}

/// The path of a link as EDS writes it: `file:///`, percent-encoded.
fn path_of(link: &str) -> Option<String> {
    let coded = link.strip_prefix("file://")?.as_bytes();
    let mut path = Vec::with_capacity(coded.len());
    let mut at = 0;
    while at < coded.len() {
        if coded[at] == b'%' {
            let hex = std::str::from_utf8(coded.get(at + 1..at + 3)?).ok()?;
            path.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            path.push(coded[at]);
            at += 1;
        }
    }
    String::from_utf8(path).ok().filter(|p| p.starts_with('/'))
}

/// Whether EDS gave a copy the name `name` for the entry `uid`: the UID, with an underscore for each byte that it does
/// not take, and a dash.
fn is_named_for(name: &str, uid: &str) -> bool {
    let (name, uid) = (name.as_bytes(), uid.as_bytes());
    let plain = |b: u8| b.is_ascii_graphic() && !b"/'\"`&();|<>$%{}!#".contains(&b);
    !uid.is_empty()
        && name.get(uid.len()) == Some(&b'-')
        && uid
            .iter()
            .zip(name)
            .all(|(u, n)| u == n && *u != b'/' || !plain(*u) && *n == b'_')
}

/// The value of the first line `name` of the component itself.
fn value_of(component: &str, name: &str) -> Option<String> {
    let mut depth = 0;
    unfold(component).iter().find_map(|line| {
        let (found, _, value) = split_line(line)?;
        match found.as_str() {
            "BEGIN" => depth += 1,
            "END" => depth -= 1,
            _ if depth == 1 && found == name => return Some(unescape(value.trim())),
            _ => {}
        }
        None
    })
}

fn uid_of(component: &str) -> String {
    value_of(component, "UID").unwrap_or_default()
}

/// The day of a series that the component is, as its RECURRENCE-ID says it.
fn rid_of(component: &str) -> Option<String> {
    value_of(component, "RECURRENCE-ID")
}
