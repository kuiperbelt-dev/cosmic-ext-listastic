//! The date and time fields of the detail pane: what typed text does to the due, and when it is said to be
//! unreadable.

use super::*;

/// How long after the last key the typed text is read.
const READ_AFTER: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueField {
    Date,
    Time,
}

/// What a field holds besides its text.
#[derive(Clone, Copy, Debug, Default)]
pub struct Typing {
    /// Typed and not yet read.
    pub pending: bool,
    /// Read, and no date or time was found.
    pub unreadable: bool,
}

/// What typed text asks of the due.
#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    Set(Option<Due>),
    Keep,
    Unreadable,
}

/// Reads `text` typed into `field` of a reminder due `due`. Only a `finished` entry (Enter, or the field
/// left) takes an empty field to mean no date or no time: it is also what a field being retyped holds.
pub fn read(
    field: DueField,
    text: &str,
    due: Option<Due>,
    now: NaiveDateTime,
    finished: bool,
) -> Read {
    let text = text.trim();
    if text.is_empty() {
        return match (field, due) {
            (DueField::Date, Some(_)) if finished => Read::Set(None),
            (DueField::Time, Some(Due::DateTime(t))) if finished => {
                Read::Set(Some(Due::Date(t.date())))
            }
            _ => Read::Keep,
        };
    }
    let new = match field {
        DueField::Date => quick::date_from_text(text, now).map(|d| match due {
            Some(old) => old.with_date(d),
            None => Due::Date(d),
        }),
        // A time with no date is today's.
        DueField::Time => quick::time_from_text(text, now)
            .map(|t| Due::DateTime(due.map_or(now.date(), |d| d.date()).and_time(t))),
    };
    match new {
        Some(new) if Some(new) == due => Read::Keep,
        Some(new) => Read::Set(Some(new)),
        None => Read::Unreadable,
    }
}

impl App {
    fn typing(&mut self, field: DueField) -> &mut Typing {
        &mut self.typing[field as usize]
    }

    /// Takes the text of a field as it is typed. It is read after a pause, so that a date half typed is
    /// neither saved nor called unreadable.
    pub(super) fn due_input(&mut self, field: DueField, text: String) -> Task<Message> {
        match field {
            DueField::Date => self.date_text = text,
            DueField::Time => self.time_text = text,
        }
        *self.typing(field) = Typing {
            pending: true,
            unreadable: false,
        };
        self.read_seq += 1;
        let seq = self.read_seq;
        cosmic::task::future(async move {
            tokio::time::sleep(READ_AFTER).await;
            Message::DueRead(field, seq)
        })
    }

    /// Reads what was typed into `field`, if anything was.
    pub(super) fn due_read(&mut self, field: DueField, finished: bool) {
        let typing = *self.typing(field);
        // A field emptied is still to be taken at its word when it is left.
        let empty = match field {
            DueField::Date => self.date_text.trim().is_empty(),
            DueField::Time => self.time_text.trim().is_empty(),
        };
        if !(typing.pending || finished && empty) {
            return;
        }
        let Some(uid) = self.selected.clone() else {
            return;
        };
        let due = self.task(&uid).and_then(|t| t.due);
        let text = match field {
            DueField::Date => &self.date_text,
            DueField::Time => &self.time_text,
        };
        let read = read(field, text, due, self.now, finished);
        *self.typing(field) = Typing {
            // An empty field waits for the end of the entry.
            pending: false,
            unreadable: read == Read::Unreadable,
        };
        if let Read::Set(due) = read {
            let notifies = self.notifies(&uid);
            self.edit(&uid, |t| t.set_due(due, notifies));
            // The field being typed in keeps its text; the other follows.
            match field {
                DueField::Date => self.sync_time_text(),
                DueField::Time => self.sync_date_text(),
            }
        }
    }

    /// The field was left: what can be read is taken, and the field shows the reminder's own value again.
    pub(super) fn due_left(&mut self, field: DueField) {
        self.due_read(field, true);
        *self.typing(field) = Typing::default();
        match field {
            DueField::Date => self.sync_date_text(),
            DueField::Time => self.sync_time_text(),
        }
    }

    /// Reads both fields as they stand, before the selection moves or the app ends.
    pub(super) fn due_flush(&mut self) {
        for field in [DueField::Date, DueField::Time] {
            if self.typing(field).pending {
                self.due_read(field, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, d).unwrap()
    }

    fn at(m: u32, d: u32, h: u32, min: u32) -> Due {
        Due::DateTime(day(m, d).and_hms_opt(h, min, 0).unwrap())
    }

    /// Monday 2026-12-21, 8:00.
    fn now() -> NaiveDateTime {
        day(12, 21).and_hms_opt(8, 0, 0).unwrap()
    }

    fn date(text: &str, due: Option<Due>) -> Read {
        read(DueField::Date, text, due, now(), false)
    }

    fn time(text: &str, due: Option<Due>) -> Read {
        read(DueField::Time, text, due, now(), false)
    }

    #[test]
    fn text_with_no_date_or_time_in_it_is_unreadable() {
        let due = Some(at(12, 26, 10, 0));
        for text in ["foo", "25:99", "13/45"] {
            assert_eq!(date(text, due), Read::Unreadable, "{text}");
            assert_eq!(time(text, due), Read::Unreadable, "{text}");
        }
    }

    #[test]
    fn a_date_keeps_the_time_and_a_time_keeps_the_date() {
        let due = Some(at(12, 26, 10, 0));
        assert_eq!(date("dec 31", due), Read::Set(Some(at(12, 31, 10, 0))));
        assert_eq!(time("5:15pm", due), Read::Set(Some(at(12, 26, 17, 15))));
        assert_eq!(
            date("dec 31", None),
            Read::Set(Some(Due::Date(day(12, 31))))
        );
        assert_eq!(time("9pm", None), Read::Set(Some(at(12, 21, 21, 0))));
    }

    #[test]
    fn what_the_fields_show_reads_as_itself() {
        let due = Some(at(12, 26, 10, 0));
        assert_eq!(date(&crate::fmt::detail_date(day(12, 26)), due), Read::Keep);
        assert_eq!(time("10:00 AM", due), Read::Keep);
        assert_eq!(time("10:00", due), Read::Keep);
        // One digit of the shown date edited.
        assert_eq!(
            date("Saturday, Dec 27, 2026", due),
            Read::Set(Some(at(12, 27, 10, 0)))
        );
    }

    #[test]
    fn an_empty_field_means_none_only_when_the_entry_is_finished() {
        let due = Some(at(12, 26, 10, 0));
        assert_eq!(date("", due), Read::Keep);
        assert_eq!(time(" ", due), Read::Keep);
        let done = |field| read(field, "", due, now(), true);
        assert_eq!(done(DueField::Date), Read::Set(None));
        assert_eq!(
            done(DueField::Time),
            Read::Set(Some(Due::Date(day(12, 26))))
        );
    }
}
