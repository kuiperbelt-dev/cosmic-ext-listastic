//! A reminder on the clipboard: the VTODO for calendar apps and plain text for the rest.

use std::borrow::Cow;

use chrono::{Datelike, NaiveDateTime};
use cosmic::iced::clipboard::mime::AsMimeTypes;
use reminders_core::{Task, ical};

/// A reminder on the clipboard, in every format offered, the richest first.
pub struct Copied(Vec<(&'static str, Vec<u8>)>);

/// `Call the dentist (Dec 21, 9:00 AM)`, then the notes. The date is written out, with the year when it is not
/// this one, since pasted text is read on another day.
fn text(t: &Task, now: NaiveDateTime, h24: bool) -> String {
    let mut text = t.title.replace(['\r', '\n'], " ").trim().to_string();
    if let Some(due) = t.due {
        let form = if due.date().year() == now.year() {
            "%b %-d"
        } else {
            "%b %-d, %Y"
        };
        let mut when = due.date().format(form).to_string();
        if let Some(time) = due.time() {
            when = format!("{when}, {}", crate::fmt::time_text(time, h24));
        }
        text = format!("{text} ({when})");
    }
    let notes = t.notes.trim();
    if !notes.is_empty() {
        text = format!("{text}\n{notes}");
    }
    text
}

/// A reminder that is on no server has no VTODO to offer.
pub fn copied(t: &Task, now: NaiveDateTime, h24: bool) -> Copied {
    let mut formats = Vec::new();
    let calendar = ical::write_todo(t);
    if !calendar.is_empty() {
        formats.push(("text/calendar", calendar.into_bytes()));
    }
    let text = text(t, now, h24).into_bytes();
    for kind in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] {
        formats.push((kind, text.clone()));
    }
    Copied(formats)
}

impl AsMimeTypes for Copied {
    fn available(&self) -> Cow<'static, [String]> {
        self.0.iter().map(|(kind, _)| kind.to_string()).collect()
    }

    fn as_bytes(&self, mime_type: &str) -> Option<Cow<'static, [u8]>> {
        self.0
            .iter()
            .find(|(kind, _)| *kind == mime_type)
            .map(|(_, bytes)| Cow::Owned(bytes.clone()))
    }
}
