//! The quick-add line read as a calendar event: the dates, times, repeats and `#name` of [`crate::quick`],
//! and also a time range, a duration and a place.

use std::ops::Range;

use chrono::{Duration, NaiveDateTime, NaiveTime, Timelike};

use crate::model::Due;
use crate::quick::{
    Found, Word, date_at, has_meridian, number, repeat_at, split_words, time_at, time_word,
};
use crate::repeat::Repeat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventPartKind {
    Date,
    /// A time or a time range.
    Time,
    Duration,
    Repeat,
    Place,
    List,
}

/// A recognized piece of the line: its bytes in the input, and what it set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventPart {
    pub range: Range<usize>,
    pub kind: EventPartKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickEvent {
    pub title: String,
    /// A date for an all-day event, a date and time for a timed one; `None` when the line names neither.
    pub start: Option<Due>,
    /// The end of a timed event, when a range or a duration gives one.
    pub end: Option<NaiveDateTime>,
    pub place: Option<String>,
    pub repeat: Option<Repeat>,
    /// The text after `#`, to be matched against calendar names with `quick::match_lists`.
    pub list: Option<String>,
    pub parts: Vec<EventPart>,
}

/// A time of day as typed.
#[derive(Clone, Copy)]
struct Clock {
    time: NaiveTime,
    /// The hour was a bare number.
    bare: bool,
    /// "am" or "pm" was written.
    meridian: bool,
}

/// One time phrase at word `i`, a bare hour included: the words it uses and the time.
fn clock_at(w: &[Word], i: usize) -> Option<(usize, Clock)> {
    let (n, time, bare) = time_at(w, i, true)?;
    let meridian = has_meridian(&w[i + n - 1].lower);
    Some((
        n,
        Clock {
            time,
            bare,
            meridian,
        },
    ))
}

/// Both ends of a range written as one word, like "1-2pm".
fn joined_range(word: &str) -> Option<(Clock, Clock)> {
    let (a, b) = word.split_once(['-', '–'])?;
    let clock = |text: &str| {
        let (time, bare) = time_word(text, true)?;
        Some(Clock {
            time,
            bare,
            meridian: has_meridian(text),
        })
    };
    Some((clock(a)?, clock(b)?))
}

/// A time range at word `i`. Two bare numbers are a range only after a date, "from" or "at".
fn range_at(w: &[Word], i: usize, after_date: bool) -> Option<(usize, Clock, Clock)> {
    let word = |k: usize| w.get(k).map(|x| x.lower.as_str());
    let mut k = i;
    let mut sure = after_date;
    for lead in ["from", "at"] {
        if word(k) == Some(lead) {
            k += 1;
            sure = true;
        }
    }
    if let Some((a, b)) = word(k).and_then(joined_range) {
        return (sure || !a.bare || !b.bare).then_some((k + 1 - i, a, b));
    }
    let (n, a) = clock_at(w, k)?;
    if !matches!(word(k + n), Some("to" | "-" | "–" | "until" | "till")) {
        return None;
    }
    let (m, b) = clock_at(w, k + n + 1)?;
    (sure || !a.bare || !b.bare).then_some((k + n + 1 + m - i, a, b))
}

/// The start of a range as meant and the minutes it lasts. A bare start takes the half of the day that
/// the end names ("9-10pm"), or the evening before a morning end ("11-1am"). A bare end at or before the
/// start is the next such hour ("11pm to 1"); any other is in the afternoon, else on the next day.
fn resolve_range(mut a: Clock, b: Clock) -> (Clock, i64) {
    let minutes = |t: NaiveTime| i64::from(t.hour() * 60 + t.minute());
    let (mut from, mut to) = (minutes(a.time), minutes(b.time));
    const HALF: i64 = 12 * 60;
    if !a.meridian && b.meridian {
        if to >= HALF && from < HALF && from + HALF <= to {
            from += HALF;
        } else if to < HALF && (a.bare || from < HALF + 60) && from >= HALF && from - HALF < to {
            from -= HALF;
        } else if to < HALF && from < HALF && from >= to {
            from += HALF;
        }
        a.time =
            NaiveTime::from_hms_opt((from / 60) as u32, (from % 60) as u32, 0).unwrap_or(a.time);
        a.bare = false;
    }
    if to <= from && b.bare {
        let ahead = (to - from).rem_euclid(HALF);
        to = from + if ahead == 0 { HALF } else { ahead };
    } else if to <= from {
        to += if !b.meridian && to < HALF && to + HALF > from {
            HALF
        } else {
            2 * HALF
        };
    }
    (a, to - from)
}

/// The minutes of "90m", "2h", "1h30" or "1h30m".
fn compact_minutes(word: &str) -> Option<i64> {
    if let Some((h, rest)) = word.split_once('h') {
        let rest = rest.strip_suffix('m').unwrap_or(rest);
        let m = if rest.is_empty() { 0 } else { number(rest)? };
        return Some(i64::from(number(h)?) * 60 + i64::from(m));
    }
    number(word.strip_suffix('m')?).map(i64::from)
}

/// "for …" at word `i`: the words it uses and the minutes.
fn duration_at(w: &[Word], i: usize) -> Option<(usize, i64)> {
    let word = |k: usize| w.get(i + k).map(|x| x.lower.as_str());
    if word(0)? != "for" {
        return None;
    }
    let first = word(1)?;
    if first == "half" {
        return match (word(2)?, word(3)) {
            ("an", Some("hour")) => Some((4, 30)),
            ("hour", _) => Some((3, 30)),
            _ => None,
        };
    }
    let unit = |u: &str| match u {
        "minute" | "minutes" | "min" | "mins" => Some(1.0),
        "hour" | "hours" | "hr" | "hrs" => Some(60.0),
        _ => None,
    };
    let amount = match first {
        "a" | "an" | "one" => Some(1.0),
        n => n.parse::<f64>().ok(),
    };
    let (used, minutes) = match amount {
        Some(n) => (3, (n * unit(word(2)?)?).round()),
        None => (2, compact_minutes(first)? as f64),
    };
    // A week is the longest an event is given this way.
    (1.0..=7.0 * 24.0 * 60.0)
        .contains(&minutes)
        .then_some((used, minutes as i64))
}

/// Whether a phrase with a meaning of its own starts at word `i`, which ends a place.
fn starts_phrase(w: &[Word], i: usize, now: NaiveDateTime) -> bool {
    w[i].lower.starts_with('#')
        || w[i].lower.starts_with('@')
        || date_at(w, i, now).is_some()
        || time_at(w, i, false).is_some()
        || range_at(w, i, false).is_some()
        || duration_at(w, i).is_some()
        || repeat_at(w, i).is_some()
}

pub fn parse_event(text: &str, now: NaiveDateTime) -> QuickEvent {
    let line = text.lines().next().unwrap_or("");
    let w = split_words(line);
    let mut out = QuickEvent::default();
    let mut found = Found::default();
    // Each recognized part with the words it covers.
    let mut taken: Vec<(Range<usize>, EventPartKind)> = Vec::new();
    let mut length: Option<i64> = None;
    let mut duration: Option<i64> = None;
    let mut last_date_end = usize::MAX;
    let mut i = 0;
    while i < w.len() {
        let lower = w[i].lower.as_str();
        let free_time = found.time.is_none() && found.moment.is_none();
        let (n, kind) = if out.list.is_none() && lower.len() > 1 && lower.starts_with('#') {
            out.list = Some(line[w[i].range.start + 1..w[i].range.end].to_string());
            (1, EventPartKind::List)
        } else if out.repeat.is_none()
            && let Some((n, r, start)) = repeat_at(&w, i)
        {
            out.repeat = Some(r);
            found.repeat_start = Some(start);
            (n, EventPartKind::Repeat)
        } else if free_time && let Some((n, a, b)) = range_at(&w, i, i == last_date_end) {
            let (a, minutes) = resolve_range(a, b);
            found.time = Some((a.time, a.bare));
            length = Some(minutes);
            (n, EventPartKind::Time)
        } else if duration.is_none()
            && let Some((n, minutes)) = duration_at(&w, i)
        {
            duration = Some(minutes);
            (n, EventPartKind::Duration)
        } else if found.date.is_none()
            && found.moment.is_none()
            && let Some((n, hit)) = date_at(&w, i, now)
        {
            found.date_hit(hit);
            last_date_end = i + n;
            (n, EventPartKind::Date)
        } else if free_time && let Some((n, t, bare)) = time_at(&w, i, i == last_date_end) {
            found.time = Some((t, bare));
            (n, EventPartKind::Time)
        } else if out.place.is_none()
            && (lower == "at" || lower.len() > 1 && lower.starts_with('@'))
        {
            let mut end = i + 1;
            while end < w.len() && !starts_phrase(&w, end, now) {
                end += 1;
            }
            let from = if lower == "at" {
                w.get(i + 1).filter(|_| end > i + 1).map(|x| x.range.start)
            } else {
                Some(w[i].range.start + 1)
            };
            let Some(from) = from else {
                i += 1;
                continue;
            };
            out.place = Some(line[from..w[end - 1].range.end].to_string());
            (end - i, EventPartKind::Place)
        } else {
            i += 1;
            continue;
        };
        taken.push((i..i + n, kind));
        i += n;
    }

    let timed = found.time.is_some() || found.moment.is_some() || found.default_time.is_some();
    found.on_month_day(&mut out.repeat);
    out.start = found.due(now);
    // A duration counts only for a timed event with no range; otherwise its words are title text.
    if !timed || length.is_some() {
        taken.retain(|(_, k)| *k != EventPartKind::Duration);
        duration = None;
    }
    if let Some(Due::DateTime(start)) = out.start {
        out.end = length.or(duration).map(|m| start + Duration::minutes(m));
    }
    out.title = w
        .iter()
        .enumerate()
        .filter(|(i, _)| !taken.iter().any(|(r, _)| r.contains(i)))
        .map(|(_, x)| &line[x.range.clone()])
        .collect::<Vec<_>>()
        .join(" ");
    out.parts = taken
        .into_iter()
        .map(|(r, kind)| EventPart {
            range: w[r.start].range.start..w[r.end - 1].range.end,
            kind,
        })
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::quick::parse;

    fn at(d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    /// Monday 2026-12-21, 2 PM.
    fn p(s: &str) -> QuickEvent {
        parse_event(s, at(21, 14, 0))
    }

    /// The title, start and end of a timed line on Friday the 25th.
    fn friday(line: &str) -> (String, Option<Due>, Option<NaiveDateTime>) {
        let q = p(line);
        (q.title, q.start, q.end)
    }

    fn timed(
        title: &str,
        from: (u32, u32),
        to: (u32, u32),
    ) -> (String, Option<Due>, Option<NaiveDateTime>) {
        (
            title.to_string(),
            Some(Due::DateTime(at(25, from.0, from.1))),
            Some(at(25, to.0, to.1)),
        )
    }

    #[test]
    fn everything_in_one_line() {
        let q = p("lunch with Ana friday 12:30 to 1:30 at Cafe #work");
        assert_eq!(q.title, "lunch with Ana");
        assert_eq!(q.start, Some(Due::DateTime(at(25, 12, 30))));
        assert_eq!(q.end, Some(at(25, 13, 30)));
        assert_eq!(q.place.as_deref(), Some("Cafe"));
        assert_eq!(q.list.as_deref(), Some("work"));
        let kinds: Vec<_> = q.parts.iter().map(|x| (x.range.clone(), x.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                (15..21, EventPartKind::Date),
                (22..35, EventPartKind::Time),
                (36..43, EventPartKind::Place),
                (44..49, EventPartKind::List),
            ]
        );
    }

    #[test]
    fn ranges() {
        for line in [
            "x friday 1-2pm",
            "x friday 1 to 2",
            "x friday from 1 to 2",
            "x friday at 1 - 2",
            "x friday 1pm until 2pm",
            "x friday 13:00-14:00",
            "x 1 to 2pm friday",
            "x friday from 1pm till 2",
        ] {
            assert_eq!(friday(line), timed("x", (13, 0), (14, 0)), "{line}");
        }
        assert_eq!(friday("x friday 11-1pm"), timed("x", (11, 0), (13, 0)));
        assert_eq!(friday("x friday 9 to 5pm"), timed("x", (9, 0), (17, 0)));
        assert_eq!(friday("x friday 9-10pm"), timed("x", (21, 0), (22, 0)));
        assert_eq!(
            friday("x friday 12:30 to 1:30"),
            timed("x", (12, 30), (13, 30))
        );
        assert_eq!(
            friday("x friday 9:00 - 10:15"),
            timed("x", (9, 0), (10, 15))
        );
    }

    #[test]
    fn a_range_past_midnight_ends_the_next_day() {
        let q = p("x friday 11pm to 1am");
        assert_eq!(q.start, Some(Due::DateTime(at(25, 23, 0))));
        assert_eq!(q.end, Some(at(26, 1, 0)));
    }

    #[test]
    fn a_bare_hour_in_a_range_into_the_night_is_the_near_one() {
        for (line, from, to) in [
            ("x friday 11pm to 1", at(25, 23, 0), at(26, 1, 0)),
            ("x friday 23:00 to 1", at(25, 23, 0), at(26, 1, 0)),
            ("x friday 11pm to 12", at(25, 23, 0), at(26, 0, 0)),
            ("x friday 11-1am", at(25, 23, 0), at(26, 1, 0)),
            ("x 10 to 2am friday", at(25, 22, 0), at(26, 2, 0)),
            ("x friday 10:30 to 1am", at(25, 22, 30), at(26, 1, 0)),
            ("x friday 10 to 12am", at(25, 22, 0), at(26, 0, 0)),
            ("x friday 12 to 1am", at(25, 0, 0), at(25, 1, 0)),
            ("x friday 12:30 to 1am", at(25, 0, 30), at(25, 1, 0)),
            ("x friday 13:00 to 2am", at(25, 13, 0), at(26, 2, 0)),
            ("x friday 9pm to 9", at(25, 21, 0), at(26, 9, 0)),
            ("x friday 5 to 6am", at(25, 5, 0), at(25, 6, 0)),
            ("x friday 9 to 11am", at(25, 9, 0), at(25, 11, 0)),
            ("x friday 9am to 5", at(25, 9, 0), at(25, 17, 0)),
            ("x friday 9 to 5", at(25, 9, 0), at(25, 17, 0)),
        ] {
            let want = ("x".to_string(), Some(Due::DateTime(from)), Some(to));
            assert_eq!(friday(line), want, "{line}");
        }
    }

    #[test]
    fn at_noon_is_all_time() {
        assert_eq!(p("lunch at noon friday").title, "lunch");
        assert_eq!(
            p("lunch at noon friday").start,
            Some(Due::DateTime(at(25, 12, 0)))
        );
        assert_eq!(parse("lunch at noon", at(21, 9, 0)).title, "lunch");
    }

    #[test]
    fn a_range_without_a_day_is_the_next_time_it_starts() {
        let q = p("standup 3pm to 4pm");
        assert_eq!(q.start, Some(Due::DateTime(at(21, 15, 0))));
        assert_eq!(q.end, Some(at(21, 16, 0)));
        let q = p("standup 9 to 10am");
        assert_eq!(q.start, Some(Due::DateTime(at(22, 9, 0))));
        assert_eq!(q.end, Some(at(22, 10, 0)));
    }

    #[test]
    fn bare_numbers_with_no_day_are_title_text() {
        for line in ["read chapters 1-2", "count 1 to 2"] {
            let q = p(line);
            assert_eq!(q.title, line);
            assert_eq!((q.start, q.end), (None, None), "{line}");
        }
    }

    #[test]
    fn durations() {
        for line in [
            "x friday 1pm for 90 minutes",
            "x friday 1pm for 90m",
            "x friday 1pm for 1.5 hours",
            "x friday 1pm for 1h30m",
        ] {
            assert_eq!(friday(line), timed("x", (13, 0), (14, 30)), "{line}");
        }
        assert_eq!(
            friday("x friday 1pm for an hour"),
            timed("x", (13, 0), (14, 0))
        );
        assert_eq!(
            friday("x friday 1pm for half an hour"),
            timed("x", (13, 0), (13, 30))
        );
        assert_eq!(
            friday("x for 2 hours friday 1pm"),
            timed("x", (13, 0), (15, 0))
        );
    }

    #[test]
    fn a_duration_needs_a_start_time() {
        let q = p("fast for 2 hours friday");
        assert_eq!(q.title, "fast for 2 hours");
        assert_eq!(q.start, Some(Due::Date(at(25, 0, 0).date())));
        assert_eq!(q.end, None);
        assert_eq!(p("shop for 5 people friday 1pm").title, "shop for 5 people");
    }

    #[test]
    fn places() {
        let q = p("dinner at Luigi's on Main friday 7pm");
        assert_eq!(q.title, "dinner");
        assert_eq!(q.place.as_deref(), Some("Luigi's on Main"));
        assert_eq!(q.start, Some(Due::DateTime(at(25, 19, 0))));
        let q = p("sync tomorrow 9am @Room4");
        assert_eq!(q.place.as_deref(), Some("Room4"));
        assert_eq!(q.title, "sync");
        let q = p("sync at HQ at 3pm");
        assert_eq!(q.place.as_deref(), Some("HQ"));
        assert_eq!(q.start, Some(Due::DateTime(at(21, 15, 0))));
        // "at" before a time is the time, and a trailing "at" is title text.
        assert_eq!(p("call at 3pm").place, None);
        assert_eq!(p("what to look at").title, "what to look at");
    }

    #[test]
    fn a_date_alone_is_all_day_and_repeats_are_read() {
        let q = p("holiday dec 24");
        assert_eq!(q.start, Some(Due::Date(at(24, 0, 0).date())));
        assert_eq!(q.end, None);
        let q = p("gym every monday 7am for 1 hour");
        assert_eq!(q.title, "gym");
        assert_eq!(q.start, Some(Due::DateTime(at(28, 7, 0))));
        assert_eq!(q.end, Some(at(28, 8, 0)));
        assert_eq!(
            q.repeat.map(|r| r.rrule().to_string()).as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO")
        );
    }

    #[test]
    fn marks_that_only_reminders_have_stay_in_the_title() {
        assert_eq!(p("party !!! *").title, "party !!! *");
    }

    #[test]
    fn a_reminder_reads_the_same_day_and_time_as_an_event() {
        for line in [
            "x tomorrow 9am",
            "x friday",
            "x in 2 hours",
            "x tonight at 9",
            "x 9am",
        ] {
            assert_eq!(parse(line, at(21, 14, 0)).due, p(line).start, "{line}");
        }
    }
}
