//! The quick-add parser: one typed line becomes a title plus the parts it recognized.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};

use crate::model::{Due, Priority};
use crate::repeat::{Freq, Repeat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    Date,
    Time,
    Repeat,
    Priority,
    List,
    Flag,
}

/// A recognized piece of the first line: its bytes in the input, and what it set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub range: Range<usize>,
    pub kind: PartKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickAdd {
    pub title: String,
    pub due: Option<Due>,
    pub repeat: Option<Repeat>,
    pub priority: Priority,
    /// The text after `#`, to be matched against list names with `match_lists`.
    pub list: Option<String>,
    pub flagged: bool,
    /// Lines after the first that start with `-`.
    pub subtasks: Vec<String>,
    /// Other lines after the first.
    pub notes: String,
    pub parts: Vec<Part>,
    /// A date was typed that no calendar has, such as "feb 30". Its words are in the title.
    pub bad_date: bool,
    /// The line the parts are ranges of.
    line: String,
}

impl QuickAdd {
    /// Makes a `#word` that names no list part of the title again.
    pub(crate) fn list_word_back(&mut self) {
        self.list = None;
        self.parts.retain(|p| p.kind != PartKind::List);
        self.title = title_of(&self.line, &self.parts);
    }
}

/// The words of `line` that no part took.
fn title_of(line: &str, parts: &[Part]) -> String {
    split_words(line)
        .into_iter()
        .filter(|w| !parts.iter().any(|p| p.range.contains(&w.range.start)))
        .map(|w| &line[w.range])
        .collect::<Vec<_>>()
        .join(" ")
}

/// A date typed on its own ("dec 31", "friday", "in 3 days"). `None` when no date is recognized.
pub fn date_from_text(text: &str, now: NaiveDateTime) -> Option<NaiveDate> {
    let q = parse(text, now);
    q.parts
        .iter()
        .any(|p| p.kind == PartKind::Date)
        .then(|| q.due.map(|d| d.date()))?
}

/// A time typed on its own ("9am", "21:30", "noon"; a bare hour needs "at": "at 9").
pub fn time_from_text(text: &str, now: NaiveDateTime) -> Option<NaiveTime> {
    let q = parse(text, now);
    q.parts
        .iter()
        .any(|p| p.kind == PartKind::Time)
        .then(|| q.due.and_then(|d| d.time()))?
}

/// How a date typed as numbers reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateOrder {
    /// 12/31
    #[default]
    MonthDay,
    /// 31/12
    DayMonth,
}

impl DateOrder {
    /// The order in a date format as the C library writes it, such as `%d/%m/%Y`. A format that starts with
    /// the year reads month first.
    pub fn of_format(format: &str) -> DateOrder {
        let first = format
            .chars()
            .find(|c| matches!(c, 'd' | 'e' | 'm' | 'b' | 'B' | 'y' | 'Y' | 'D' | 'F'));
        match first {
            Some('d' | 'e') => DateOrder::DayMonth,
            _ => DateOrder::MonthDay,
        }
    }
}

static DAY_FIRST: AtomicBool = AtomicBool::new(false);

/// Sets the order every later `parse` in this process reads dates in. A program calls it once, at its start.
pub fn use_date_order(order: DateOrder) {
    DAY_FIRST.store(order == DateOrder::DayMonth, Ordering::Relaxed);
}

fn date_order() -> DateOrder {
    if DAY_FIRST.load(Ordering::Relaxed) {
        DateOrder::DayMonth
    } else {
        DateOrder::MonthDay
    }
}

/// Indexes of the names that start with `query`, ignoring case: whole names first, then in order.
pub fn match_lists(query: &str, names: &[String]) -> Vec<usize> {
    let q = query.to_lowercase();
    let mut found: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, n)| n.to_lowercase().starts_with(&q))
        .map(|(i, _)| i)
        .collect();
    found.sort_by_key(|&i| names[i].to_lowercase() != q);
    found
}

pub(crate) struct Word {
    pub(crate) lower: String,
    pub(crate) range: Range<usize>,
}

pub(crate) fn split_words(line: &str) -> Vec<Word> {
    let mut v = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                v.push(Word {
                    lower: line[s..i].to_lowercase(),
                    range: s..i,
                });
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        v.push(Word {
            lower: line[s..].to_lowercase(),
            range: s..line.len(),
        });
    }
    v
}

fn weekday_of(w: &str) -> Option<Weekday> {
    Some(match w {
        "mon" | "monday" => Weekday::Mon,
        "tue" | "tues" | "tuesday" => Weekday::Tue,
        "wed" | "weds" | "wednesday" => Weekday::Wed,
        "thu" | "thur" | "thurs" | "thursday" => Weekday::Thu,
        "fri" | "friday" => Weekday::Fri,
        "sat" | "saturday" => Weekday::Sat,
        "sun" | "sunday" => Weekday::Sun,
        _ => return None,
    })
}

fn month_of(w: &str) -> Option<u32> {
    const NAMES: [(&str, &str); 12] = [
        ("jan", "january"),
        ("feb", "february"),
        ("mar", "march"),
        ("apr", "april"),
        ("may", "may"),
        ("jun", "june"),
        ("jul", "july"),
        ("aug", "august"),
        ("sep", "september"),
        ("oct", "october"),
        ("nov", "november"),
        ("dec", "december"),
    ];
    if w == "sept" {
        return Some(9);
    }
    NAMES
        .iter()
        .position(|(a, b)| w == *a || w == *b)
        .map(|i| i as u32 + 1)
}

pub(crate) fn number(w: &str) -> Option<u32> {
    if w.is_empty() || w.len() > 5 || !w.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    w.parse().ok()
}

/// The next date after `from` that falls on `target`; never `from` itself.
fn next_weekday(from: NaiveDate, target: Weekday) -> NaiveDate {
    let ahead = (target.num_days_from_monday() + 7 - from.weekday().num_days_from_monday()) % 7;
    from + Duration::days(if ahead == 0 { 7 } else { ahead as i64 })
}

pub(crate) enum DateHit {
    Date(NaiveDate),
    /// A date with a default time of day, for "tonight".
    Evening(NaiveDate),
    /// An exact moment, for "in 2 hours".
    Moment(NaiveDateTime),
    /// "on the 15th": the next such day, and its number for a monthly repeat.
    MonthDay(NaiveDate, u32),
}

/// Whether nothing but a time, a mark or a repeat follows from word `i` on.
fn ends_phrase(w: &[Word], i: usize) -> bool {
    let Some(next) = w.get(i) else {
        return true;
    };
    next.lower.starts_with(['#', '@', '!', '*'])
        || time_at(w, i, i + 1 == w.len()).is_some()
        || range_at(w, i).is_some()
        || repeat_at(w, i).is_some()
}

/// "1st", "22nd", "31st": a day of the month.
fn ordinal(w: &str) -> Option<u32> {
    let digits = w.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let n = number(digits).filter(|n| (1..=31).contains(n))?;
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    (&w[digits.len()..] == suffix).then_some(n)
}

/// The next day `n` of a month from `today`; a month without it gives its last day.
fn next_month_day(today: NaiveDate, n: u32) -> Option<NaiveDate> {
    let in_month = |first: NaiveDate| (1..=n).rev().find_map(|d| first.with_day(d));
    let first = today.with_day(1)?;
    let this = in_month(first)?;
    if this >= today {
        Some(this)
    } else {
        in_month(first.checked_add_months(chrono::Months::new(1))?)
    }
}

/// The last `day` of the month `in_it` is in.
fn last_of_month(in_it: NaiveDate, day: Weekday) -> Option<NaiveDate> {
    let next = in_it
        .with_day(1)?
        .checked_add_months(chrono::Months::new(1))?;
    (1..=7)
        .map(|back| next - Duration::days(back))
        .find(|d| d.weekday() == day)
}

/// Day names in a row, also with commas and "and": the words used and the days.
fn days_at(w: &[Word], i: usize) -> Option<(usize, Vec<Weekday>)> {
    let day = |k: usize| {
        w.get(k)
            .and_then(|x| weekday_of(x.lower.trim_end_matches(',')))
    };
    let mut days = vec![day(i)?];
    let mut end = i + 1;
    loop {
        let and = w
            .get(end)
            .is_some_and(|x| matches!(x.lower.as_str(), "and" | "&"));
        let at = end + usize::from(and);
        let Some(d) = day(at) else {
            break;
        };
        if !days.contains(&d) {
            days.push(d);
        }
        end = at + 1;
    }
    Some((end - i, days))
}

/// Day names that repeat without "every": two or more, with "on" or nothing before them.
fn bare_days_at(w: &[Word], i: usize) -> Option<(usize, Vec<Weekday>)> {
    let skip = usize::from(w[i].lower == "on");
    let start = i + skip;
    let (n, days) = days_at(w, start).filter(|(_, days)| days.len() > 1)?;
    // "sat", "sun" and "wed" are words of their own too.
    let all_words = w[start..start + n].iter().all(|x| {
        matches!(
            x.lower.trim_end_matches(','),
            "sat" | "sun" | "wed" | "and" | "&"
        )
    });
    (!all_words || ends_phrase(w, start + n)).then_some((skip + n, days))
}

/// A repeat on `days`, keeping the interval of a weekly one already read. None for any other repeat.
fn weekly_on(days: &[Weekday], before: Option<&Repeat>) -> Option<Repeat> {
    let interval = match before {
        None => 1,
        Some(r) if r.freq() == Some(Freq::Weekly) && r.by_day().is_empty() => r.interval(),
        Some(_) => return None,
    };
    let mut rule = Repeat::on_days(days).rrule().to_string();
    if interval > 1 {
        rule.push_str(&format!(";INTERVAL={interval}"));
    }
    Some(Repeat::from_rrule(&rule))
}

/// "3pm-4pm", "3-4pm", "3pm to 4pm": the words used and the start. A reminder has no end.
fn range_at(w: &[Word], i: usize) -> Option<(usize, NaiveTime)> {
    let word = |k: usize| w.get(i + k).map(|x| x.lower.as_str());
    let skip = usize::from(word(0)? == "from");
    let first = word(skip)?;
    let (n, a, b) = match first.split_once(['-', '\u{2013}']) {
        Some((a, b)) => (1, a, b),
        None if matches!(word(skip + 1), Some("-" | "\u{2013}" | "to")) => {
            (3, first, word(skip + 2)?)
        }
        None => return None,
    };
    Some((skip + n, range_start(a, b)?))
}

/// The start of the range from `a` to `b`. The end says its am or pm, or has minutes, as does the start of
/// a range without either. A bare start takes the end's half of the day unless that is after the end.
fn range_start(a: &str, b: &str) -> Option<NaiveTime> {
    let exact = |s: &str| has_meridian(s) || s.contains(':');
    if !exact(b) {
        return None;
    }
    let (end, _) = time_word(b, false)?;
    if exact(a) {
        return Some(time_word(a, false)?.0);
    }
    let half = if has_meridian(b) {
        if end.hour() >= 12 { "pm" } else { "am" }
    } else {
        return None;
    };
    let (start, _) = time_word(&format!("{a}{half}"), false)?;
    if start <= end {
        Some(start)
    } else {
        let other = if half == "pm" { "am" } else { "pm" };
        Some(time_word(&format!("{a}{other}"), false)?.0)
    }
}

/// Whether the date word or fraction at `i` stands where a date would: after "on" and the like, or with
/// nothing but a time, a mark or a repeat after it. "sun" in "buy sun hat" does not.
fn stands_as_date(w: &[Word], i: usize) -> bool {
    match i.checked_sub(1).map(|p| w[p].lower.as_str()) {
        Some("on" | "by" | "this" | "due" | "until") => return true,
        Some("the" | "a" | "an" | "my") => return false,
        _ => {}
    }
    ends_phrase(w, i + 1)
}

/// Words that can follow a day or an hour in the middle of a sentence. Any other word there is what the day
/// or the number belongs to, as in "Sunday school" and "at 3 stores".
fn carries_on(word: &str) -> bool {
    matches!(
        word,
        "with"
            | "for"
            | "to"
            | "about"
            | "and"
            | "or"
            | "at"
            | "in"
            | "on"
            | "from"
            | "before"
            | "after"
            | "then"
            | "sharp"
            | "please"
            | "afternoon"
            | "night"
            | "lunch"
    )
}

/// Whether the day name at `i`, in the middle of a line, is a word of a name.
fn part_of_a_name(w: &[Word], i: usize) -> bool {
    i > 0
        && weekday_of(&w[i].lower).is_some()
        && !stands_as_date(w, i)
        && !w.get(i + 1).is_some_and(|next| carries_on(&next.lower))
}

/// Whether the number before word `i`, typed after "at" in the middle of a line, counts what follows.
fn counts_something(w: &[Word], i: usize, now: NaiveDateTime, order: DateOrder) -> bool {
    i > 2
        && !ends_phrase(w, i)
        && date_at_in(w, i, now, order).is_none()
        && !w.get(i).is_some_and(|next| carries_on(&next.lower))
}

/// Whether a date written at word `i` is one no calendar has: "feb 30", "2/30", "2027-02-29".
fn impossible_date(w: &[Word], i: usize, today: NaiveDate, order: DateOrder) -> bool {
    let first = w[i].lower.as_str();
    if month_of(first).is_some() {
        let day = w
            .get(i + 1)
            .and_then(|d| number(d.lower.trim_end_matches(',')));
        return day.is_some_and(|d| (29..=31).contains(&d))
            && named_month_at(w, i, today).is_none();
    }
    if let Some((y, m, d)) = iso(first) {
        return NaiveDate::from_ymd_opt(y, m, d).is_none();
    }
    let Some((a, b)) = first.split_once('/') else {
        return false;
    };
    let (Some(a), Some(b)) = (number(a), number(b)) else {
        return false;
    };
    let (m, d) = match order {
        DateOrder::MonthDay => (a, b),
        DateOrder::DayMonth => (b, a),
    };
    (1..=12).contains(&m) && (29..=31).contains(&d) && month_day(today, m, d, None).is_none()
}

/// The year, month and day of a date written "2027-04-15".
fn iso(word: &str) -> Option<(i32, u32, u32)> {
    let mut parts = word.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() > 2 || d.len() > 2 {
        return None;
    }
    Some((number(y)? as i32, number(m)?, number(d)?))
}

/// "one" to "twelve" as numbers.
fn count_word(word: &str) -> Option<i64> {
    const WORDS: [&str; 12] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
        "twelve",
    ];
    WORDS.iter().position(|w| *w == word).map(|i| i as i64 + 1)
}

/// Day `d` of month `m` in the year typed, or the next one from today.
fn month_day(today: NaiveDate, m: u32, d: u32, year: Option<i32>) -> Option<NaiveDate> {
    if let Some(y) = year {
        return NaiveDate::from_ymd_opt(y, m, d);
    }
    let this = NaiveDate::from_ymd_opt(today.year(), m, d)?;
    if this >= today {
        Some(this)
    } else {
        NaiveDate::from_ymd_opt(today.year() + 1, m, d)
    }
}

/// "dec 31", "dec 31 2027" or "Dec 31, 2027" at word `i`.
fn named_month_at(w: &[Word], i: usize, today: NaiveDate) -> Option<(usize, NaiveDate)> {
    let word = |k: usize| w.get(i + k).map(|x| x.lower.as_str());
    let m = month_of(word(0)?)?;
    let d = number(word(1)?.trim_end_matches(','))?;
    let year = word(2)
        .filter(|y| y.len() == 4)
        .and_then(number)
        .map(|y| y as i32)
        .filter(|y| *y >= today.year());
    let used = if year.is_some() { 3 } else { 2 };
    Some((used, month_day(today, m, d, year)?))
}

/// A date phrase at word `i`: the number of words it uses, and what it means.
pub(crate) fn date_at(w: &[Word], i: usize, now: NaiveDateTime) -> Option<(usize, DateHit)> {
    date_at_in(w, i, now, date_order())
}

fn date_at_in(
    w: &[Word],
    i: usize,
    now: NaiveDateTime,
    order: DateOrder,
) -> Option<(usize, DateHit)> {
    let today = now.date();
    let word = |k: usize| w.get(i + k).map(|x| x.lower.as_str());
    let first = word(0)?;
    if matches!(first, "on" | "by")
        && word(1) == Some("the")
        && let Some(n) = word(2).and_then(ordinal)
        && (ends_phrase(w, i + 3) || of_every_month(w, i + 3) || after_every_month(w, i))
    {
        return Some((3, DateHit::MonthDay(next_month_day(today, n)?, n)));
    }
    if first == "by" {
        let (n, hit) = date_at_in(w, i + 1, now, order)?;
        let goes = !matches!(word(1), Some("by" | "in")) && ends_phrase(w, i + 1 + n);
        return goes.then_some((n + 1, hit));
    }
    if first == "on" {
        let (n, hit) = date_at_in(w, i + 1, now, order)?;
        return Some((n + 1, hit));
    }
    match first {
        "today" => return Some((1, DateHit::Date(today))),
        "tonight" => return Some((1, DateHit::Evening(today))),
        "tomorrow" | "tomorow" | "tommorow" | "tommorrow" | "tmrw" | "tmr" => {
            return Some((1, DateHit::Date(today + Duration::days(1))));
        }
        "this" if word(1) == Some("weekend") => {
            let day = match today.weekday() {
                Weekday::Sat | Weekday::Sun => today,
                _ => next_weekday(today, Weekday::Sat),
            };
            return Some((2, DateHit::Date(day)));
        }
        "next" if word(1) == Some("week") => {
            let ahead = 7 - today.weekday().num_days_from_monday() as i64;
            return Some((2, DateHit::Date(today + Duration::days(ahead))));
        }
        "next" if word(1).and_then(weekday_of).is_some() => {
            let wd = weekday_of(word(1)?)?;
            return Some((2, DateHit::Date(next_weekday(today, wd))));
        }
        "in" => {
            let n = match word(1)? {
                "a" | "an" => 1,
                n => count_word(n).or_else(|| number(n).map(i64::from))?,
            };
            let unit = word(2)?;
            let minute = now
                .with_second(0)
                .and_then(|t| t.with_nanosecond(0))
                .unwrap_or(now);
            return match unit.trim_end_matches('s') {
                "minute" | "min" => Some((3, DateHit::Moment(minute + Duration::minutes(n)))),
                "hour" | "hr" => Some((3, DateHit::Moment(minute + Duration::hours(n)))),
                "day" => Some((3, DateHit::Date(today + Duration::days(n)))),
                "week" => Some((3, DateHit::Date(today + Duration::days(7 * n)))),
                _ => None,
            };
        }
        _ => {}
    }
    if let Some(wd) = weekday_of(first.trim_end_matches(',')) {
        // "Saturday, Dec 26" is the date it names.
        if let Some((n, date)) = named_month_at(w, i + 1, today) {
            return Some((n + 1, DateHit::Date(date)));
        }
        let word_too = matches!(first, "sun" | "sat" | "wed");
        if first.ends_with(',') || (word_too && !stands_as_date(w, i)) {
            return None;
        }
        return Some((1, DateHit::Date(next_weekday(today, wd))));
    }
    if let Some((n, date)) = named_month_at(w, i, today) {
        return Some((n, DateHit::Date(date)));
    }
    if let Some((y, m, d)) = iso(first) {
        return Some((1, DateHit::Date(NaiveDate::from_ymd_opt(y, m, d)?)));
    }
    if first.contains('/') {
        let parts: Vec<&str> = first.split('/').collect();
        let (a, b) = (number(parts.first()?)?, number(parts.get(1)?)?);
        let fraction = parts.len() == 2 && a < b && matches!(b, 2 | 3 | 4 | 8);
        if first == "24/7" || (fraction && !stands_as_date(w, i)) {
            return None;
        }
        let year = match parts.get(2) {
            None => None,
            Some(y) if y.len() == 2 => Some(2000 + number(y)? as i32),
            Some(y) if y.len() == 4 => Some(number(y)? as i32),
            Some(_) => return None,
        };
        if parts.len() > 3 {
            return None;
        }
        let (m, d) = match order {
            DateOrder::MonthDay => (a, b),
            DateOrder::DayMonth => (b, a),
        };
        return Some((1, DateHit::Date(month_day(today, m, d, year)?)));
    }
    None
}

/// One time word: `9am`, `9:30`, `9:30pm`, `21:00`, or a bare hour when `bare_ok`.
/// The flag says the hour was bare.
pub(crate) fn time_word(w: &str, bare_ok: bool) -> Option<(NaiveTime, bool)> {
    let (body, ampm) = match split_meridian(w) {
        Some((body, pm)) => (body, Some(pm)),
        None => (w, None),
    };
    let (h, m, colon) = match body.split_once(':') {
        Some((h, m)) if m.len() == 2 => (number(h)?, number(m)?, true),
        Some(_) => return None,
        None => (number(body)?, 0, false),
    };
    if m > 59 {
        return None;
    }
    let hour = match ampm {
        Some(pm) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            h % 12 + if pm { 12 } else { 0 }
        }
        None if colon => {
            if h > 23 {
                return None;
            }
            h
        }
        None => {
            if !bare_ok {
                return None;
            }
            match h {
                7..=11 | 13..=23 => h,
                12 => 12,
                1..=6 => h + 12,
                _ => return None,
            }
        }
    };
    let bare = ampm.is_none() && !colon;
    Some((NaiveTime::from_hms_opt(hour, m, 0)?, bare))
}

/// "am" or "pm" at the end of a word, also written with dots: the word without it, and whether it is "pm".
fn split_meridian(w: &str) -> Option<(&str, bool)> {
    let strip = |ends: [&str; 3]| ends.into_iter().find_map(|e| w.strip_suffix(e));
    strip(["am", "a.m.", "a.m"])
        .map(|b| (b, false))
        .or_else(|| strip(["pm", "p.m.", "p.m"]).map(|b| (b, true)))
}

/// Whether a word ends in "am" or "pm".
pub(crate) fn has_meridian(w: &str) -> bool {
    split_meridian(w).is_some()
}

/// A time phrase at word `i`: words used, the time, and whether the hour was a bare number.
pub(crate) fn time_at(w: &[Word], i: usize, bare_ok: bool) -> Option<(usize, NaiveTime, bool)> {
    let word = |k: usize| w.get(i + k).map(|x| x.lower.as_str());
    let hm = |h, m| NaiveTime::from_hms_opt(h, m, 0);
    let first = word(0)?;
    match first {
        "noon" => return Some((1, hm(12, 0)?, false)),
        "at" if word(1) == Some("noon") => return Some((2, hm(12, 0)?, false)),
        "morning" | "evening" => {
            let evening = first == "evening";
            // "evening at 7" names the time in it.
            let clock = word(1).filter(|n| !matches!(*n, "noon" | "morning" | "evening"));
            if clock.is_some()
                && let Some((n, mut t, bare)) = time_at(w, i + 1, false)
            {
                let written = has_meridian(&w[i + n].lower);
                if evening && !written && t.hour() < 12 {
                    t += Duration::hours(12);
                } else if !evening && bare && t.hour() > 12 {
                    t -= Duration::hours(12);
                }
                return Some((n + 1, t, false));
            }
            return Some((1, hm(if evening { 18 } else { 9 }, 0)?, false));
        }
        _ => {}
    }
    if first == "by" {
        // "by 5" is a count as often as an hour.
        let (n, t, bare) = time_at(w, i + 1, false)?;
        return ends_phrase(w, i + 1 + n).then_some((n + 1, t, bare));
    }
    let (skip, bare_ok) = if first == "at" {
        (1, true)
    } else {
        (0, bare_ok)
    };
    let w0 = word(skip)?;
    if w0.starts_with(|c: char| c.is_ascii_digit())
        && !has_meridian(w0)
        && let Some(("", pm)) = word(skip + 1).and_then(split_meridian)
    {
        let (t, _) = time_word(&format!("{w0}{}", if pm { "pm" } else { "am" }), false)?;
        return Some((skip + 2, t, false));
    }
    // "3p" reads anywhere; "3a" only after "at" or a date, since "apt 3a" is a place.
    let short = w0.strip_suffix('p').map(|b| (b, "pm")).or_else(|| {
        let after = bare_ok;
        w0.strip_suffix('a').filter(|_| after).map(|b| (b, "am"))
    });
    if let Some((body, half)) = short
        && body.starts_with(|c: char| c.is_ascii_digit())
        && let Some((t, _)) = time_word(&format!("{body}{half}"), false)
    {
        return Some((skip + 1, t, false));
    }
    let (t, bare) = time_word(w0, bare_ok)?;
    Some((skip + 1, t, bare))
}

/// "8am and 8pm" at word `i`: two times, which one reminder cannot have. The words they take.
fn two_times_at(w: &[Word], i: usize) -> Option<usize> {
    let (n, ..) = time_at(w, i, false)?;
    let joined = w
        .get(i + n)
        .is_some_and(|x| matches!(x.lower.as_str(), "and" | "&"));
    let (m, ..) = time_at(w, i + n + 1, false).filter(|_| joined)?;
    Some(n + 1 + m)
}

pub(crate) enum RepeatStart {
    Today,
    Days(Vec<Weekday>),
    Weekdays,
    /// The month's last such day.
    LastOfMonth(Weekday),
}

/// Whether "every month" or "monthly" stands right before word `i`.
fn after_every_month(w: &[Word], i: usize) -> bool {
    let back = |k: usize| i.checked_sub(k).map(|p| w[p].lower.as_str());
    back(1) == Some("monthly") || (back(2), back(1)) == (Some("every"), Some("month"))
}

/// "of every month", after a day of the month.
fn of_every_month(w: &[Word], i: usize) -> bool {
    let word = |k: usize| w.get(i + k).map(|x| x.lower.as_str());
    word(0) == Some("of") && matches!(word(1), Some("every" | "each")) && word(2) == Some("month")
}

/// A repeat phrase at word `i`.
pub(crate) fn repeat_at(w: &[Word], i: usize) -> Option<(usize, Repeat, RepeatStart)> {
    let word = |k: usize| w.get(i + k).map(|x| x.lower.as_str());
    let first = word(0)?;
    let every = |f: Freq, n: u32| (Repeat::every(f, n), RepeatStart::Today);
    let (used, (r, start)) = match first {
        "daily" => (1, every(Freq::Daily, 1)),
        "weekly" => (1, every(Freq::Weekly, 1)),
        "monthly" => (1, every(Freq::Monthly, 1)),
        "yearly" | "annually" => (1, every(Freq::Yearly, 1)),
        "weekdays" => (1, (Repeat::weekdays(), RepeatStart::Weekdays)),
        "of" if of_every_month(w, i) && i > 0 && ordinal(&w[i - 1].lower).is_some() => {
            (3, every(Freq::Monthly, 1))
        }
        "every" => {
            let unit = |u: &str| match u.trim_end_matches('s') {
                "day" => Some(Freq::Daily),
                "week" => Some(Freq::Weekly),
                "month" => Some(Freq::Monthly),
                "year" => Some(Freq::Yearly),
                _ => None,
            };
            let (skip, interval) = match word(1)? {
                "other" => (2, 2),
                _ => (1, 1),
            };
            let next = word(skip)?;
            if next == "last"
                && interval == 1
                && let Some(day) = word(skip + 1).and_then(weekday_of)
            {
                let code = &Repeat::on_days(&[day]).rrule().to_string();
                let code = code.rsplit('=').next().unwrap_or_default();
                let rule = format!("FREQ=MONTHLY;BYDAY=-1{code}");
                (
                    skip + 2,
                    (Repeat::from_rrule(&rule), RepeatStart::LastOfMonth(day)),
                )
            } else if let Some(f) = unit(next) {
                (skip + 1, every(f, interval))
            } else if matches!(next, "weekday" | "weekdays") && interval == 1 {
                (2, (Repeat::weekdays(), RepeatStart::Weekdays))
            } else if let Some((n, days)) = days_at(w, i + skip) {
                let mut rule = Repeat::on_days(&days).rrule().to_string();
                if interval > 1 {
                    rule.push_str(";INTERVAL=2");
                }
                (
                    skip + n,
                    (Repeat::from_rrule(&rule), RepeatStart::Days(days)),
                )
            } else {
                let n = number(next).filter(|n| *n > 0 && interval == 1)?;
                (3, every(unit(word(2)?)?, n))
            }
        }
        _ => return None,
    };
    Some((used, r, start))
}

/// The date and time words of a line, before they are made into one due.
#[derive(Default)]
pub(crate) struct Found {
    pub(crate) date: Option<NaiveDate>,
    /// An exact moment, which overrides the date and the time.
    pub(crate) moment: Option<NaiveDateTime>,
    /// The time, and whether its hour was a bare number.
    pub(crate) time: Option<(NaiveTime, bool)>,
    /// The time a date word implies when no time is given.
    pub(crate) default_time: Option<NaiveTime>,
    pub(crate) repeat_start: Option<RepeatStart>,
    /// The day of the month "on the 15th" named.
    pub(crate) month_day: Option<u32>,
}

impl Found {
    pub(crate) fn date_hit(&mut self, hit: DateHit) {
        match hit {
            DateHit::Date(d) => self.date = Some(d),
            DateHit::Evening(d) => {
                self.date = Some(d);
                self.default_time = NaiveTime::from_hms_opt(18, 0, 0);
            }
            DateHit::Moment(m) => self.moment = Some(m),
            DateHit::MonthDay(d, n) => {
                self.date = Some(d);
                self.month_day = Some(n);
            }
        }
    }

    /// Ties a monthly repeat to the day of the month that was named.
    pub(crate) fn on_month_day(&self, repeat: &mut Option<Repeat>) {
        if let (Some(n), Some(r)) = (self.month_day, repeat.as_ref())
            && r.freq() == Some(Freq::Monthly)
        {
            let rule = format!("{};BYMONTHDAY={n}", r.rrule());
            *repeat = Some(Repeat::from_rrule(&rule));
        }
    }

    pub(crate) fn due(self, now: NaiveDateTime) -> Option<Due> {
        let Found {
            mut date,
            moment,
            mut time,
            default_time,
            repeat_start,
            month_day: _,
        } = self;
        let half = Duration::hours(12);
        if let Some((t, bare)) = &mut time {
            if default_time.is_some() {
                // "tonight at 9" is 9 PM; an hour past midnight is the next day's.
                match t.hour() {
                    5..=11 => *t += half,
                    h @ (0..=4 | 12) => {
                        if h == 12 {
                            *t -= half;
                        }
                        date = date.map(|d| d + Duration::days(1));
                    }
                    13..=15 if *bare => {
                        *t -= half;
                        date = date.map(|d| d + Duration::days(1));
                    }
                    _ => {}
                }
            } else if *bare && t.hour() < 12 && date == Some(now.date()) && *t <= now.time() {
                // "today 9" after nine in the morning.
                *t += half;
            }
        }
        // "tonight", typed later than that, is today with no time.
        let default_time = default_time.filter(|t| date != Some(now.date()) || *t > now.time());
        let time = time.map(|(t, _)| t).or(default_time);
        let today = now.date();
        let mut tomorrow_if_passed = false;
        if date.is_none() && moment.is_none() {
            match repeat_start {
                Some(RepeatStart::Days(days)) => {
                    date = days.into_iter().map(|d| next_weekday(today, d)).min()
                }
                Some(RepeatStart::Weekdays) => {
                    let mut d = today + Duration::days(1);
                    while d.weekday().num_days_from_monday() >= 5 {
                        d += Duration::days(1);
                    }
                    date = Some(d);
                }
                Some(RepeatStart::LastOfMonth(day)) => {
                    date = last_of_month(today, day)
                        .filter(|d| *d > today)
                        .or_else(|| {
                            last_of_month(today.checked_add_months(chrono::Months::new(1))?, day)
                        })
                }
                Some(RepeatStart::Today) => {
                    date = Some(today);
                    tomorrow_if_passed = time.is_some();
                }
                None => tomorrow_if_passed = time.is_some(),
            }
            if tomorrow_if_passed {
                date = Some(if time.is_some_and(|t| t > now.time()) {
                    today
                } else {
                    today + Duration::days(1)
                });
            }
        }
        match (moment, date, time) {
            (Some(m), _, _) => Some(Due::DateTime(m)),
            (None, Some(d), Some(t)) => Some(Due::DateTime(d.and_time(t))),
            (None, Some(d), None) => Some(Due::Date(d)),
            (None, None, _) => None,
        }
    }
}

pub fn parse(text: &str, now: NaiveDateTime) -> QuickAdd {
    parse_in(text, now, date_order())
}

/// Like `parse`, with dates such as 3/4 read in the given order.
pub fn parse_in(text: &str, now: NaiveDateTime, order: DateOrder) -> QuickAdd {
    read(text, now, order, &[])
}

/// Like `parse`, leaving each of the `plain` phrases, given in lowercase, as words of the title.
pub fn parse_plain(text: &str, now: NaiveDateTime, plain: &[String]) -> QuickAdd {
    read(text, now, date_order(), plain)
}

/// Makes the words of every `plain` phrase ones that nothing is read from.
fn mask(w: &mut [Word], plain: &[String]) {
    for phrase in plain {
        let phrase: Vec<&str> = phrase.split_whitespace().collect();
        if phrase.is_empty() {
            continue;
        }
        let mut i = 0;
        while i + phrase.len() <= w.len() {
            if w[i..i + phrase.len()]
                .iter()
                .map(|x| x.lower.as_str())
                .eq(phrase.iter().copied())
            {
                for x in &mut w[i..i + phrase.len()] {
                    x.lower.insert(0, '\u{1}');
                }
                i += phrase.len();
            } else {
                i += 1;
            }
        }
    }
}

fn read(text: &str, now: NaiveDateTime, order: DateOrder, plain: &[String]) -> QuickAdd {
    let mut lines = text.split('\n');
    let first = lines.next().unwrap_or("").trim_end_matches('\r');
    let mut w = split_words(first);
    mask(&mut w, plain);
    let mut out = QuickAdd::default();
    let mut found = Found::default();
    let mut last_date_end = usize::MAX;
    let mut priority_set = false;
    let mut i = 0;
    while i < w.len() {
        let text_i = w[i].lower.as_str();
        let take = |n: usize, kind: PartKind, parts: &mut Vec<Part>| {
            parts.push(Part {
                range: w[i].range.start..w[i + n - 1].range.end,
                kind,
            });
        };
        if !priority_set && matches!(text_i, "!" | "!!" | "!!!") {
            out.priority = match text_i.len() {
                1 => Priority::Low,
                2 => Priority::Medium,
                _ => Priority::High,
            };
            priority_set = true;
            take(1, PartKind::Priority, &mut out.parts);
            i += 1;
            continue;
        }
        if !out.flagged && text_i == "*" {
            out.flagged = true;
            take(1, PartKind::Flag, &mut out.parts);
            i += 1;
            continue;
        }
        if out.list.is_none() && text_i.len() > 1 && text_i.starts_with('#') {
            out.list = Some(first[w[i].range.start + 1..w[i].range.end].to_string());
            take(1, PartKind::List, &mut out.parts);
            i += 1;
            continue;
        }
        if let Some((n, days)) = bare_days_at(&w, i) {
            // Beside a repeat of another kind the days stay as typed.
            if let Some(r) = weekly_on(&days, out.repeat.as_ref()) {
                out.repeat = Some(r);
                found.repeat_start = Some(RepeatStart::Days(days));
                take(n, PartKind::Repeat, &mut out.parts);
            }
            i += n;
            continue;
        }
        if out.repeat.is_none()
            && let Some((n, r, start)) = repeat_at(&w, i)
        {
            out.repeat = Some(r);
            found.repeat_start = Some(start);
            take(n, PartKind::Repeat, &mut out.parts);
            i += n;
            continue;
        }
        if found.date.is_none()
            && found.moment.is_none()
            && let Some((n, hit)) = date_at_in(&w, i, now, order)
            && !(n == 1 && part_of_a_name(&w, i))
        {
            found.date_hit(hit);
            take(n, PartKind::Date, &mut out.parts);
            i += n;
            last_date_end = i;
            continue;
        }
        if let Some(n) = two_times_at(&w, i) {
            i += n;
            continue;
        }
        if found.time.is_none()
            && found.moment.is_none()
            && let Some((n, t)) = range_at(&w, i)
        {
            found.time = Some((t, false));
            take(n, PartKind::Time, &mut out.parts);
            i += n;
            continue;
        }
        if found.time.is_none()
            && found.moment.is_none()
            && let Some((n, t, bare)) = time_at(&w, i, i == last_date_end)
            && !(bare
                && text_i == "at"
                && i != last_date_end
                && counts_something(&w, i + n, now, order))
        {
            found.time = Some((t, bare));
            take(n, PartKind::Time, &mut out.parts);
            i += n;
            continue;
        }
        out.bad_date |= found.date.is_none() && impossible_date(&w, i, now.date(), order);
        i += 1;
    }

    found.on_month_day(&mut out.repeat);
    out.due = found.due(now);
    out.title = title_of(first, &out.parts);
    out.line = first.to_string();
    let mut notes: Vec<&str> = Vec::new();
    for line in lines {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix('-') {
            let rest = rest.trim();
            if !rest.is_empty() {
                out.subtasks.push(rest.to_string());
            }
        } else if !line.is_empty() {
            notes.push(line);
        }
    }
    out.notes = notes.join("\n");
    out
}

/// Whether the text is a list of tasks, one per line: several non-empty lines and none after the first
/// starting with `-` (those make a title with subtasks, see `parse`).
fn one_task_per_line(text: &str) -> bool {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    lines.next().is_some()
        && lines.clone().next().is_some()
        && !lines.any(|l| l.trim_start().starts_with('-'))
}

/// What the text will add: one task per line for a pasted list, otherwise the one task `parse` reads
/// (a title with its subtasks and notes).
pub fn parse_batch(text: &str, now: NaiveDateTime) -> Vec<QuickAdd> {
    parse_batch_plain(text, now, &[])
}

/// `parse_batch` with the phrases of `parse_plain`.
pub fn parse_batch_plain(text: &str, now: NaiveDateTime, plain: &[String]) -> Vec<QuickAdd> {
    if one_task_per_line(text) {
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| parse_plain(l, now, plain))
            .collect()
    } else {
        vec![parse_plain(text, now, plain)]
    }
}

/// The recognized parts of each line of the text, with byte ranges inside that line. Lines that are
/// subtasks or notes of the first line have none.
pub fn line_parts(text: &str, now: NaiveDateTime) -> Vec<Vec<Part>> {
    line_parts_plain(text, now, &[])
}

/// `line_parts` with the phrases of `parse_plain`.
pub fn line_parts_plain(text: &str, now: NaiveDateTime, plain: &[String]) -> Vec<Vec<Part>> {
    let per_line = one_task_per_line(text);
    text.split('\n')
        .enumerate()
        .map(|(i, l)| {
            if i == 0 || per_line {
                parse_plain(l, now, plain).parts
            } else {
                Vec::new()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monday 2026-12-21, 2 PM.
    fn now() -> NaiveDateTime {
        at(2026, 12, 21, 14, 0)
    }

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    fn day(y: i32, m: u32, d: u32) -> Due {
        Due::Date(NaiveDate::from_ymd_opt(y, m, d).unwrap())
    }

    fn time(y: i32, m: u32, d: u32, h: u32, min: u32) -> Due {
        Due::DateTime(at(y, m, d, h, min))
    }

    fn p(s: &str) -> QuickAdd {
        parse(s, now())
    }

    #[test]
    fn plain_text_is_the_title() {
        let q = p("call dentist");
        assert_eq!(q.title, "call dentist");
        assert_eq!(q.due, None);
        assert_eq!(q.repeat, None);
        assert_eq!(q.priority, Priority::None);
        assert!(!q.flagged && q.parts.is_empty() && q.list.is_none());
    }

    #[test]
    fn a_date_and_a_time() {
        let q = p("call dentist tomorrow 9am");
        assert_eq!(q.title, "call dentist");
        assert_eq!(q.due, Some(time(2026, 12, 22, 9, 0)));
        assert_eq!(
            q.parts,
            vec![
                Part {
                    range: 13..21,
                    kind: PartKind::Date
                },
                Part {
                    range: 22..25,
                    kind: PartKind::Time
                },
            ]
        );
    }

    #[test]
    fn the_time_may_come_first_and_case_is_ignored() {
        let q = p("9AM Tomorrow call dentist");
        assert_eq!(q.title, "call dentist");
        assert_eq!(q.due, Some(time(2026, 12, 22, 9, 0)));
    }

    #[test]
    fn a_date_alone_has_no_time() {
        assert_eq!(p("tomorrow").title, "");
        assert_eq!(p("tomorrow").due, Some(day(2026, 12, 22)));
        assert_eq!(p("buy milk today").due, Some(day(2026, 12, 21)));
    }

    #[test]
    fn tonight_is_6_pm_unless_a_time_is_given() {
        assert_eq!(
            p("take out trash tonight").due,
            Some(time(2026, 12, 21, 18, 0))
        );
        assert_eq!(p("tonight at 9").due, Some(time(2026, 12, 21, 21, 0)));
    }

    #[test]
    fn weekdays_are_the_next_one_after_today() {
        assert_eq!(p("x friday").due, Some(day(2026, 12, 25)));
        assert_eq!(p("x fri").due, Some(day(2026, 12, 25)));
        assert_eq!(p("x monday").due, Some(day(2026, 12, 28)));
        assert_eq!(p("x tuesday").due, Some(day(2026, 12, 22)));
    }

    #[test]
    fn next_week_is_the_monday_after_this_week() {
        assert_eq!(p("x next week").due, Some(day(2026, 12, 28)));
        let wed = parse("x next week", at(2026, 12, 23, 10, 0));
        assert_eq!(wed.due, Some(day(2026, 12, 28)));
        assert_eq!(wed.title, "x");
    }

    #[test]
    fn calendar_dates() {
        assert_eq!(p("pay rent dec 31").due, Some(day(2026, 12, 31)));
        assert_eq!(p("pay rent December 31").due, Some(day(2026, 12, 31)));
        assert_eq!(p("pay rent 12/31").due, Some(day(2026, 12, 31)));
        assert_eq!(p("renew jan 5").due, Some(day(2027, 1, 5)));
        assert_eq!(p("renew dec 21").due, Some(day(2026, 12, 21)));
        assert_eq!(p("renew dec 20").due, Some(day(2027, 12, 20)));
        assert_eq!(p("renew 1/5/2028").due, Some(day(2028, 1, 5)));
        assert_eq!(p("renew feb 30").due, None);
        assert_eq!(p("renew feb 30").title, "renew feb 30");
    }

    #[test]
    fn a_month_name_without_a_day_is_title() {
        let q = p("may the force be with you");
        assert_eq!(q.title, "may the force be with you");
        assert_eq!(q.due, None);
        assert_eq!(p("meet in march").title, "meet in march");
    }

    #[test]
    fn relative_times() {
        assert_eq!(p("stretch in 2 hours").due, Some(time(2026, 12, 21, 16, 0)));
        assert_eq!(
            p("stretch in 30 minutes").due,
            Some(time(2026, 12, 21, 14, 30))
        );
        assert_eq!(p("stretch in 1 hour").due, Some(time(2026, 12, 21, 15, 0)));
        assert_eq!(p("call in 3 days").due, Some(day(2026, 12, 24)));
        assert_eq!(p("call in 2 weeks").due, Some(day(2027, 1, 4)));
        assert_eq!(p("call in 3 days 9am").due, Some(time(2026, 12, 24, 9, 0)));
        assert_eq!(p("stretch in 2 hours").title, "stretch");
    }

    #[test]
    fn times() {
        assert_eq!(p("x tomorrow 9").due, Some(time(2026, 12, 22, 9, 0)));
        assert_eq!(p("x tomorrow 3").due, Some(time(2026, 12, 22, 15, 0)));
        assert_eq!(p("x tomorrow 12").due, Some(time(2026, 12, 22, 12, 0)));
        assert_eq!(p("x tomorrow at 9").due, Some(time(2026, 12, 22, 9, 0)));
        assert_eq!(p("x tomorrow 9pm").due, Some(time(2026, 12, 22, 21, 0)));
        assert_eq!(p("x tomorrow 12am").due, Some(time(2026, 12, 22, 0, 0)));
        assert_eq!(p("x tomorrow 12pm").due, Some(time(2026, 12, 22, 12, 0)));
        assert_eq!(p("x tomorrow 9:30").due, Some(time(2026, 12, 22, 9, 30)));
        assert_eq!(p("x tomorrow 9:30pm").due, Some(time(2026, 12, 22, 21, 30)));
        assert_eq!(p("x tomorrow 21:00").due, Some(time(2026, 12, 22, 21, 0)));
        assert_eq!(p("x tomorrow 9 pm").due, Some(time(2026, 12, 22, 21, 0)));
        assert_eq!(p("x tomorrow noon").due, Some(time(2026, 12, 22, 12, 0)));
        assert_eq!(p("x tomorrow morning").due, Some(time(2026, 12, 22, 9, 0)));
        assert_eq!(p("x tomorrow evening").due, Some(time(2026, 12, 22, 18, 0)));
        assert_eq!(p("x tomorrow at 9").title, "x");
        assert_eq!(
            p("x tomorrow at 9").parts[1],
            Part {
                range: 11..15,
                kind: PartKind::Time
            }
        );
    }

    #[test]
    fn a_time_typed_on_its_own_reads_on_either_clock() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 21)
            .and_then(|d| d.and_hms_opt(8, 0, 0))
            .unwrap();
        let read = |s| time_from_text(s, now).map(|t| t.format("%H:%M").to_string());
        assert_eq!(read("21:30").as_deref(), Some("21:30"));
        assert_eq!(read("9:30 pm").as_deref(), Some("21:30"));
        assert_eq!(read("9:30pm").as_deref(), Some("21:30"));
        assert_eq!(read("09:30").as_deref(), Some("09:30"));
        assert_eq!(read("00:05").as_deref(), Some("00:05"));
        assert_eq!(read("12:05 am").as_deref(), Some("00:05"));
    }

    #[test]
    fn a_time_without_a_day_is_today_if_it_is_ahead_otherwise_tomorrow() {
        assert_eq!(p("call at 3pm").due, Some(time(2026, 12, 21, 15, 0)));
        assert_eq!(p("call 9am").due, Some(time(2026, 12, 22, 9, 0)));
        assert_eq!(p("lunch noon").due, Some(time(2026, 12, 22, 12, 0)));
        assert_eq!(p("call at 2pm").due, Some(time(2026, 12, 22, 14, 0)));
    }

    #[test]
    fn a_bare_number_is_title_text() {
        let q = p("invite 5 people");
        assert_eq!(q.title, "invite 5 people");
        assert_eq!(q.due, None);
        assert_eq!(p("read chapter 21:99").due, None);
    }

    #[test]
    fn repeats() {
        let r = |s: &str| p(s).repeat.map(|r| r.rrule().to_string());
        assert_eq!(r("water plants every day"), Some("FREQ=DAILY".into()));
        assert_eq!(
            r("water plants every 2 days"),
            Some("FREQ=DAILY;INTERVAL=2".into())
        );
        assert_eq!(r("x every week"), Some("FREQ=WEEKLY".into()));
        assert_eq!(
            r("x every 3 months"),
            Some("FREQ=MONTHLY;INTERVAL=3".into())
        );
        assert_eq!(r("x every year"), Some("FREQ=YEARLY".into()));
        assert_eq!(r("x daily"), Some("FREQ=DAILY".into()));
        assert_eq!(r("x weekly"), Some("FREQ=WEEKLY".into()));
        assert_eq!(r("x monthly"), Some("FREQ=MONTHLY".into()));
        assert_eq!(r("x yearly"), Some("FREQ=YEARLY".into()));
        assert_eq!(
            r("x weekdays"),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".into())
        );
        assert_eq!(r("x every monday"), Some("FREQ=WEEKLY;BYDAY=MO".into()));
        assert_eq!(r("x every other"), None);
        assert_eq!(p("water plants every 2 days").title, "water plants");
        assert_eq!(
            p("x every 2 days").repeat,
            Some(Repeat::every(Freq::Daily, 2))
        );
    }

    #[test]
    fn a_repeat_without_a_date_starts_today_or_on_its_weekday() {
        assert_eq!(p("x every day").due, Some(day(2026, 12, 21)));
        assert_eq!(p("x every monday").due, Some(day(2026, 12, 28)));
        assert_eq!(p("x every friday 8pm").due, Some(time(2026, 12, 25, 20, 0)));
        assert_eq!(p("x every day at 9am").due, Some(time(2026, 12, 22, 9, 0)));
        assert_eq!(p("x every day at 5pm").due, Some(time(2026, 12, 21, 17, 0)));
        assert_eq!(p("x weekdays").due, Some(day(2026, 12, 22)));
    }

    #[test]
    fn a_given_date_wins_over_the_repeats_start() {
        let q = p("x tomorrow every day");
        assert_eq!(q.due, Some(day(2026, 12, 22)));
        assert_eq!(q.repeat, Some(Repeat::every(Freq::Daily, 1)));
        let q = p("x dec 31 every monday");
        assert_eq!(q.due, Some(day(2026, 12, 31)));
        assert_eq!(q.repeat, Some(Repeat::on_days(&[Weekday::Mon])));
    }

    #[test]
    fn priority_flag_and_list() {
        assert_eq!(p("! x").priority, Priority::Low);
        assert_eq!(p("x !!").priority, Priority::Medium);
        assert_eq!(p("x !!!").priority, Priority::High);
        assert_eq!(p("x !!!").title, "x");
        assert!(p("x *").flagged);
        assert_eq!(p("x *").title, "x");
        let q = p("buy screws #home");
        assert_eq!(q.list.as_deref(), Some("home"));
        assert_eq!(q.title, "buy screws");
        assert_eq!(
            q.parts,
            vec![Part {
                range: 11..16,
                kind: PartKind::List
            }]
        );
    }

    #[test]
    fn marks_inside_words_are_title_text() {
        let q = p("wow! 2*3 a#b !!!! c");
        assert_eq!(q.title, "wow! 2*3 a#b !!!! c");
        assert_eq!(q.priority, Priority::None);
        assert!(!q.flagged && q.list.is_none());
        assert_eq!(p("x #").list, None);
    }

    #[test]
    fn each_part_is_taken_once() {
        let q = p("today tomorrow x");
        assert_eq!(q.due, Some(day(2026, 12, 21)));
        assert_eq!(q.title, "tomorrow x");
        let q = p("! x !!!");
        assert_eq!(q.priority, Priority::Low);
        assert_eq!(q.title, "x !!!");
    }

    #[test]
    fn everything_together() {
        let q = p("Call dentist tomorrow 9am every 6 months !! #personal *");
        assert_eq!(q.title, "Call dentist");
        assert_eq!(q.due, Some(time(2026, 12, 22, 9, 0)));
        assert_eq!(q.repeat, Some(Repeat::every(Freq::Monthly, 6)));
        assert_eq!(q.priority, Priority::Medium);
        assert_eq!(q.list.as_deref(), Some("personal"));
        assert!(q.flagged);
        let kinds: Vec<PartKind> = q.parts.iter().map(|x| x.kind).collect();
        assert_eq!(
            kinds,
            vec![
                PartKind::Date,
                PartKind::Time,
                PartKind::Repeat,
                PartKind::Priority,
                PartKind::List,
                PartKind::Flag
            ]
        );
    }

    #[test]
    fn spaces_between_title_words_are_normalized() {
        assert_eq!(p("a   tomorrow   b").title, "a b");
        assert_eq!(p("   ").title, "");
    }

    #[test]
    fn later_lines_are_subtasks_or_notes() {
        let q = p("Pack for trip friday\n- socks\n-  shoes\nbring the red bag\n-\n");
        assert_eq!(q.title, "Pack for trip");
        assert_eq!(q.due, Some(day(2026, 12, 25)));
        assert_eq!(q.subtasks, vec!["socks", "shoes"]);
        assert_eq!(q.notes, "bring the red bag");
        let q = p("- not a subtask\n- x");
        assert_eq!(q.title, "- not a subtask");
        assert_eq!(q.subtasks, vec!["x"]);
    }

    #[test]
    fn a_date_or_time_typed_alone() {
        assert_eq!(
            date_from_text("dec 31", now()),
            NaiveDate::from_ymd_opt(2026, 12, 31)
        );
        assert_eq!(date_from_text("9am", now()), None);
        assert_eq!(date_from_text("hello", now()), None);
        assert_eq!(
            time_from_text("9:30pm", now()),
            NaiveTime::from_hms_opt(21, 30, 0)
        );
        assert_eq!(
            time_from_text("at 9", now()),
            NaiveTime::from_hms_opt(9, 0, 0)
        );
        assert_eq!(time_from_text("dec 31", now()), None);
    }

    fn due_and_title(s: &str) -> (Option<Due>, String) {
        let q = p(s);
        (q.due, q.title)
    }

    #[test]
    fn minutes_with_a_separate_am_or_pm() {
        assert_eq!(
            due_and_title("call tomorrow 9:30 pm"),
            (Some(time(2026, 12, 22, 21, 30)), "call".into())
        );
        assert_eq!(
            p("call tomorrow 12:15 am").due,
            Some(time(2026, 12, 22, 0, 15))
        );
        assert_eq!(
            p("call tomorrow 9 a.m.").due,
            Some(time(2026, 12, 22, 9, 0))
        );
        assert_eq!(
            p("call tomorrow 9:30 P.M.").due,
            Some(time(2026, 12, 22, 21, 30))
        );
        // What the details panel shows can be typed back.
        assert_eq!(
            time_from_text("9:30 PM", now()),
            NaiveTime::from_hms_opt(21, 30, 0)
        );
    }

    #[test]
    fn tonight_is_never_this_morning() {
        assert_eq!(p("x tonight 9:30").due, Some(time(2026, 12, 21, 21, 30)));
        assert_eq!(p("x tonight at 7").due, Some(time(2026, 12, 21, 19, 0)));
        assert_eq!(p("x tonight 23:15").due, Some(time(2026, 12, 21, 23, 15)));
        // Past midnight it is the next day.
        assert_eq!(p("x tonight at 12").due, Some(time(2026, 12, 22, 0, 0)));
        assert_eq!(p("x tonight 12:30am").due, Some(time(2026, 12, 22, 0, 30)));
        assert_eq!(p("x tonight at 1").due, Some(time(2026, 12, 22, 1, 0)));
        assert_eq!(p("x tonight at 5").due, Some(time(2026, 12, 21, 17, 0)));
        let late = parse("x tonight", at(2026, 12, 21, 20, 0));
        assert_eq!(late.due, Some(day(2026, 12, 21)));
    }

    #[test]
    fn a_bare_hour_today_that_has_passed_is_in_the_afternoon() {
        // It is 2 PM.
        assert_eq!(p("x today 9").due, Some(time(2026, 12, 21, 21, 0)));
        assert_eq!(p("x today at 11").due, Some(time(2026, 12, 21, 23, 0)));
        assert_eq!(p("x today 9am").due, Some(time(2026, 12, 21, 9, 0)));
        assert_eq!(p("x today 4").due, Some(time(2026, 12, 21, 16, 0)));
        let morning = parse("x today 9", at(2026, 12, 21, 8, 0));
        assert_eq!(morning.due, Some(time(2026, 12, 21, 9, 0)));
    }

    #[test]
    fn a_part_of_the_day_with_a_time() {
        assert_eq!(
            due_and_title("x tomorrow evening at 7"),
            (Some(time(2026, 12, 22, 19, 0)), "x".into())
        );
        assert_eq!(
            p("x tomorrow morning 8:30").due,
            Some(time(2026, 12, 22, 8, 30))
        );
        assert_eq!(
            p("x tomorrow morning at 6").due,
            Some(time(2026, 12, 22, 6, 0))
        );
        assert_eq!(
            p("x tomorrow evening 8pm").due,
            Some(time(2026, 12, 22, 20, 0))
        );
        assert_eq!(p("x tomorrow evening").due, Some(time(2026, 12, 22, 18, 0)));
        assert_eq!(p("x tomorrow morning 5 eggs").title, "x 5 eggs");
    }

    #[test]
    fn a_month_and_day_with_a_year() {
        assert_eq!(
            due_and_title("renew jan 5 2028"),
            (Some(day(2028, 1, 5)), "renew".into())
        );
        assert_eq!(p("renew Jan 5, 2028 9am").due, Some(time(2028, 1, 5, 9, 0)));
        assert_eq!(p("renew dec 31, 9am").due, Some(time(2026, 12, 31, 9, 0)));
        assert_eq!(p("renew feb 29 2028").due, Some(day(2028, 2, 29)));
        assert_eq!(p("renew feb 29 2027").due, None);
        assert_eq!(
            due_and_title("taxes dec 31 2020"),
            (Some(day(2026, 12, 31)), "taxes 2020".into())
        );
        assert_eq!(p("renew 1/5/28").due, Some(day(2028, 1, 5)));
        assert_eq!(p("renew 1/5/123").due, None);
        // The details panel's own text, edited.
        assert_eq!(
            date_from_text("Saturday, Dec 27, 2027", now()),
            NaiveDate::from_ymd_opt(2027, 12, 27)
        );
    }

    #[test]
    fn on_goes_with_its_date() {
        let q = p("call bob on friday");
        assert_eq!(
            (q.due, q.title.as_str()),
            (Some(day(2026, 12, 25)), "call bob")
        );
        assert_eq!(q.parts[0].range, 9..18);
        assert_eq!(p("rent on dec 31").title, "rent");
        assert_eq!(p("turn on heating friday").title, "turn on heating");
        assert_eq!(p("put lights on").title, "put lights on");
    }

    #[test]
    fn every_other_is_every_second_one() {
        let q = p("trash every other tuesday");
        assert_eq!(
            (q.title.as_str(), q.due),
            ("trash", Some(day(2026, 12, 22)))
        );
        let r = q.repeat.unwrap();
        assert_eq!(
            (r.freq(), r.interval(), r.by_day()),
            (Some(Freq::Weekly), 2, vec![Weekday::Tue])
        );
        let q = p("water plants every other day");
        assert_eq!(q.title, "water plants");
        assert_eq!(q.repeat, Some(Repeat::every(Freq::Daily, 2)));
        assert_eq!(
            p("call every other person").title,
            "call every other person"
        );
    }

    #[test]
    fn next_goes_with_its_weekday() {
        let q = p("report next tuesday 14:00");
        assert_eq!(
            (q.title.as_str(), q.due),
            ("report", Some(time(2026, 12, 22, 14, 0)))
        );
        assert_eq!(p("plan the next step").title, "plan the next step");
    }

    #[test]
    fn in_an_hour_is_in_1_hour() {
        let q = p("call in an hour");
        assert_eq!(q.title, "call");
        assert_eq!(q.due, p("call in 1 hour").due);
        assert!(q.due.is_some());
        assert_eq!(p("check in a day").due, p("check in 1 day").due);
        assert_eq!(p("hand in a form").title, "hand in a form");
    }

    #[test]
    fn a_day_of_the_month() {
        // Today is Monday Dec 21.
        let got = |s: &str| {
            let q = p(s);
            let r = q.repeat.map(|r| r.rrule().to_string());
            (q.title, q.due, r)
        };
        let monthly = |title: &str, due, n: u32| {
            let rule = format!("FREQ=MONTHLY;BYMONTHDAY={n}");
            (title.to_string(), Some(due), Some(rule))
        };
        let once = |title: &str, due| (title.to_string(), Some(due), None);
        let jan1 = day(2027, 1, 1);
        assert_eq!(
            got("pay rent on the 1st every month"),
            monthly("pay rent", jan1, 1)
        );
        assert_eq!(
            got("pay rent every month on the 15th"),
            monthly("pay rent", day(2027, 1, 15), 15)
        );
        assert_eq!(
            got("pay rent monthly on the 21st"),
            monthly("pay rent", day(2026, 12, 21), 21)
        );
        assert_eq!(
            got("pay rent on the 1st of every month"),
            monthly("pay rent", jan1, 1)
        );
        assert_eq!(got("pay rent on the 1st"), once("pay rent", jan1));
        assert_eq!(
            got("pay rent by the 23rd"),
            once("pay rent", day(2026, 12, 23))
        );
        assert_eq!(
            got("pay rent on the 31st"),
            once("pay rent", day(2026, 12, 31))
        );
        let first = got("every month on the 1st pay rent");
        assert_eq!(first, monthly("pay rent", jan1, 1));
        let april = at(2027, 4, 2, 9, 0);
        let q = parse("rent every month on the 31st", april);
        assert_eq!(q.due, Some(day(2027, 4, 30)));
        assert_eq!(q.repeat.unwrap().rrule(), "FREQ=MONTHLY;BYMONTHDAY=31");
    }

    #[test]
    fn by_goes_with_the_date_or_time_that_ends_the_line() {
        let q = p("submit by friday");
        assert_eq!(
            (q.title.as_str(), q.due),
            ("submit", Some(day(2026, 12, 25)))
        );
        let q = p("submit by 5pm");
        assert_eq!(
            (q.title.as_str(), q.due),
            ("submit", Some(time(2026, 12, 21, 17, 0)))
        );
        assert_eq!(p("drop by tomorrow with cake").title, "drop by with cake");
    }

    #[test]
    fn several_day_names_repeat_weekly_on_them() {
        for (text, title, rule) in [
            ("gym mon wed fri", "gym", "FREQ=WEEKLY;BYDAY=MO,WE,FR"),
            (
                "gym every mon, wed and fri",
                "gym",
                "FREQ=WEEKLY;BYDAY=MO,WE,FR",
            ),
            (
                "gym on mon, wed, and fri",
                "gym",
                "FREQ=WEEKLY;BYDAY=MO,WE,FR",
            ),
            (
                "gym every other mon and wed",
                "gym",
                "FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2",
            ),
            (
                "gym every 2 weeks on mon and wed",
                "gym",
                "FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2",
            ),
        ] {
            let q = p(text);
            assert_eq!(q.title, title, "{text}");
            let r = q.repeat.unwrap();
            let want = Repeat::from_rrule(rule);
            assert_eq!(
                (r.freq(), r.interval(), r.by_day()),
                (want.freq(), want.interval(), want.by_day()),
                "{text}"
            );
            // Today is Monday: the first is the Wednesday, or the Monday a week on.
            assert_eq!(q.due, Some(day(2026, 12, 23)), "{text}");
        }
    }

    #[test]
    fn a_time_range_is_due_at_its_start() {
        for text in [
            "meet 3pm-4pm",
            "meet 3-4pm",
            "meet 3pm - 4pm",
            "meet from 3pm to 4pm",
            "meet 15:00-16:00",
        ] {
            let q = p(text);
            assert_eq!(
                (q.title.as_str(), q.due),
                ("meet", Some(time(2026, 12, 21, 15, 0))),
                "{text}"
            );
        }
        assert_eq!(
            p("meet 11-1pm tomorrow").due,
            Some(time(2026, 12, 22, 11, 0))
        );
    }

    #[test]
    fn what_is_not_understood_stays_word_for_word() {
        for text in [
            "read the 1st chapter",
            "meet on the 2nd floor",
            "talk about the 1st of may",
            "buy sun cream",
            "ask Wed about the invoice",
            "cat sat sun hat",
            "rooms 3-4",
            "score was 3 - 4",
            "go from 3 to 4",
            "divide by 5",
            "stand by me",
            "mon-fri cover",
        ] {
            let q = p(text);
            assert_eq!(
                (q.title.as_str(), q.due, q.repeat.is_none()),
                (text, None, true)
            );
        }
    }

    #[test]
    fn words_that_only_look_like_dates_stay_in_the_title() {
        for title in [
            "buy sun hat",
            "find where cat sat yesterday",
            "wed dress fitting",
            "buy 1/2 gallon milk",
            "drill 3/8 hole",
            "monitor 24/7",
            "may 5th avenue",
            "watch the sun set",
            "look at the sun",
        ] {
            let q = p(title);
            assert_eq!(q.due, None, "{title}");
            assert_eq!(q.title, title, "{title}");
        }
        assert_eq!(p("brunch sun").due, Some(day(2026, 12, 27)));
        assert_eq!(p("brunch sun 11am").due, Some(time(2026, 12, 27, 11, 0)));
        assert_eq!(p("brunch sat #home").due, Some(day(2026, 12, 26)));
        assert_eq!(p("on wed call bob").due, Some(day(2026, 12, 23)));
        assert_eq!(p("rent 1/2").due, Some(day(2027, 1, 2)));
        assert_eq!(p("rent 1/2 9am").due, Some(time(2027, 1, 2, 9, 0)));
    }

    #[test]
    fn the_day_can_come_first() {
        let d = |s: &str| parse_in(s, now(), DateOrder::DayMonth).due;
        assert_eq!(d("rent 31/12"), Some(day(2026, 12, 31)));
        assert_eq!(d("rent 3/4"), Some(day(2027, 4, 3)));
        assert_eq!(d("rent 3/4/2028"), Some(day(2028, 4, 3)));
        assert_eq!(d("monitor 24/7"), None);
        assert_eq!(p("rent 3/4").due, Some(day(2027, 3, 4)));
        assert_eq!(p("rent 31/12").due, None);
        assert_eq!(DateOrder::of_format("%d/%m/%Y"), DateOrder::DayMonth);
        assert_eq!(DateOrder::of_format("%d.%m.%y"), DateOrder::DayMonth);
        assert_eq!(DateOrder::of_format("%m/%d/%Y"), DateOrder::MonthDay);
        assert_eq!(DateOrder::of_format("%Y-%m-%d"), DateOrder::MonthDay);
        assert_eq!(DateOrder::of_format("%-d.%-m.%Y"), DateOrder::DayMonth);
        assert_eq!(DateOrder::of_format("%e/%m/%Y"), DateOrder::DayMonth);
        assert_eq!(DateOrder::of_format("%D"), DateOrder::MonthDay);
    }

    #[test]
    fn dates_across_midnight_and_the_end_of_a_month_or_year() {
        let late = at(2027, 1, 31, 23, 59);
        let due = |s: &str| parse(s, late).due;
        assert_eq!(due("x tomorrow 9"), Some(time(2027, 2, 1, 9, 0)));
        assert_eq!(due("x in 2 minutes"), Some(time(2027, 2, 1, 0, 1)));
        assert_eq!(due("x 11pm"), Some(time(2027, 2, 1, 23, 0)));
        assert_eq!(due("x in 4 weeks"), Some(day(2027, 2, 28)));
        // 2027-01-31 is a Sunday.
        assert_eq!(due("x next week"), Some(day(2027, 2, 1)));
        assert_eq!(due("x sunday"), Some(day(2027, 2, 7)));
        let new_year = parse("x tomorrow", at(2026, 12, 31, 0, 1));
        assert_eq!(new_year.due, Some(day(2027, 1, 1)));
    }

    #[test]
    fn list_prefix_matching() {
        let names: Vec<String> = ["Home", "Garden", "Groceries", "Work"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(match_lists("g", &names), vec![1, 2]);
        assert_eq!(match_lists("GRO", &names), vec![2]);
        assert_eq!(match_lists("x", &names), Vec::<usize>::new());
        assert_eq!(match_lists("", &names), vec![0, 1, 2, 3]);
        // A whole name comes before a longer one that starts the same.
        let names: Vec<String> = ["Work trip", "Work"].map(String::from).to_vec();
        assert_eq!(match_lists("work", &names), vec![1, 0]);
    }

    #[test]
    fn a_pasted_list_is_one_task_per_line() {
        let b = parse_batch("milk tomorrow\n\n  eggs !!\nbread", now());
        let titles: Vec<_> = b.iter().map(|q| q.title.as_str()).collect();
        assert_eq!(titles, ["milk", "eggs", "bread"]);
        assert_eq!(b[0].due, Some(day(2026, 12, 22)));
        assert_eq!(b[1].priority, Priority::Medium);
        assert_eq!(b[2].due, None);
    }

    #[test]
    fn dash_lines_keep_it_one_task_with_subtasks() {
        let b = parse_batch("trip friday\n- socks\nbag", now());
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].subtasks, vec!["socks"]);
        assert_eq!(b[0].notes, "bag");
        assert_eq!(parse_batch("one line", now()).len(), 1);
        assert_eq!(parse_batch("one line\n\n", now()).len(), 1);
        assert_eq!(parse_batch("", now()).len(), 1);
    }

    #[test]
    fn line_parts_follow_the_mode() {
        let list = line_parts("a tomorrow\nb !", now());
        assert_eq!(list[0][0].kind, PartKind::Date);
        assert_eq!(list[1][0].kind, PartKind::Priority);
        assert_eq!(list[1][0].range, 2..3);
        let one = line_parts("a tomorrow\n- b !", now());
        assert_eq!(one[0].len(), 1);
        assert!(one[1].is_empty());
    }

    #[test]
    fn a_number_or_a_day_name_inside_a_sentence_stays_a_word() {
        for text in [
            "Buy 2 lbs flour at 3 stores",
            "Call Sunday school teacher",
            "email the friday report to Sam",
        ] {
            let q = p(text);
            assert_eq!((q.title.as_str(), q.due), (text, None));
        }
        // What stands where a date or an hour would is still one. Today is Monday Dec 21.
        let due = |s: &str| p(s).due;
        assert_eq!(due("meet at 3 with Bob"), Some(time(2026, 12, 21, 15, 0)));
        assert_eq!(due("meet Bob at 3"), Some(time(2026, 12, 21, 15, 0)));
        assert_eq!(
            due("tomorrow at 9 call mom"),
            Some(time(2026, 12, 22, 9, 0))
        );
        assert_eq!(
            due("call mom friday about the car"),
            Some(day(2026, 12, 25))
        );
        assert_eq!(due("friday call mom"), Some(day(2026, 12, 25)));
        assert_eq!(due("gym friday night"), Some(day(2026, 12, 25)));
        assert_eq!(
            due("call mom friday at 5pm"),
            Some(time(2026, 12, 25, 17, 0))
        );
    }

    #[test]
    fn typos_short_times_and_the_weekend_are_read() {
        // Today is Monday Dec 21, 2 PM.
        let q = p("Call mom tomorow 9am");
        assert_eq!(
            (q.title.as_str(), q.due),
            ("Call mom", Some(time(2026, 12, 22, 9, 0)))
        );
        assert_eq!(p("x this weekend").due, Some(day(2026, 12, 26)));
        assert_eq!(p("x 3p").due, Some(time(2026, 12, 21, 15, 0)));
        assert_eq!(p("x tomorrow 3a").due, Some(time(2026, 12, 22, 3, 0)));
        let q = p("fix apt 3a");
        assert_eq!((q.title.as_str(), q.due), ("fix apt 3a", None));
    }

    #[test]
    fn every_last_friday_repeats_on_the_months_last_one() {
        let q = p("pay bill every last friday");
        assert_eq!(q.title, "pay bill");
        assert_eq!(q.repeat.unwrap().rrule(), "FREQ=MONTHLY;BYDAY=-1FR");
        assert_eq!(q.due, Some(day(2026, 12, 25)));
        // On the last one itself, the next month's.
        let q = parse("x every last monday", at(2026, 12, 28, 14, 0));
        assert_eq!(q.due, Some(day(2027, 1, 25)));
    }

    #[test]
    fn a_phrase_made_plain_stays_in_the_title() {
        let plain = ["next friday".to_string(), "3".to_string()];
        let q = parse_plain("Watch Next Friday at 3 tomorrow", now(), &plain);
        assert_eq!(q.title, "Watch Next Friday at 3");
        assert_eq!(q.due, Some(day(2026, 12, 22)));
        assert_eq!(q.parts.len(), 1);
    }

    #[test]
    fn two_times_are_left_as_words() {
        let q = p("pills every day at 8am and 8pm");
        assert_eq!(q.title, "pills at 8am and 8pm");
        assert_eq!(q.due, Some(day(2026, 12, 21)));
        assert!(q.repeat.is_some());
    }

    #[test]
    fn counts_in_words_and_year_first_dates_are_read() {
        assert_eq!(p("call in two weeks").due, Some(day(2027, 1, 4)));
        assert_eq!(p("call in three days").due, Some(day(2026, 12, 24)));
        assert_eq!(p("taxes 2027-04-15").due, Some(day(2027, 4, 15)));
        assert_eq!(p("taxes by 2027-04-15").title, "taxes");
    }

    #[test]
    fn a_date_no_calendar_has_is_said_to_be_one() {
        for text in ["dentist feb 30", "rent apr 31", "x 2/30", "x 2027-02-29"] {
            let q = p(text);
            assert!(q.bad_date, "{text}");
            assert_eq!((q.title.as_str(), q.due), (text, None));
        }
        for text in [
            "dentist feb 28",
            "monitor 24/7",
            "may 50 people come",
            "march on",
        ] {
            assert!(!p(text).bad_date, "{text}");
        }
    }
}
