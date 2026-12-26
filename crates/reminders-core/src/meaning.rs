//! What a repeat rule means: how often, on which days and until when, for naming it in an app's own words
//! and for finding the dropdown row that says the same.

use chrono::{Datelike, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;

use crate::repeat::{Freq, Repeat};

/// The rules an app offers as rows of a dropdown. A day or date they do not name is the start's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    Daily,
    Weekdays,
    Weekly,
    Monthly,
    Yearly,
}

/// How often. A day, weekday or month the rule does not name is the start's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Days(u32),
    Weekdays,
    /// The days, Monday first.
    Weeks(u32, Vec<Weekday>),
    /// On the start's day of the month.
    Months(u32),
    /// On another day of the month; -1 is the last.
    MonthDay(u32, i32),
    /// On the first to fifth such weekday of the month; -1 is the last.
    MonthWeekday(u32, i32, Weekday),
    /// On the start's date.
    Years(u32),
    /// What a few words cannot say.
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Never,
    Times(u32),
    /// The last day, in the series' zone.
    Until(NaiveDate),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meaning {
    pub shape: Shape,
    pub end: End,
}

const CUSTOM: Meaning = Meaning {
    shape: Shape::Custom,
    end: End::Never,
};

const PARTS: [&str; 8] = [
    "FREQ",
    "INTERVAL",
    "WKST",
    "COUNT",
    "UNTIL",
    "BYDAY",
    "BYMONTHDAY",
    "BYMONTH",
];

fn weekday(code: &str) -> Option<Weekday> {
    Some(match code.to_ascii_uppercase().as_str() {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

/// The day UNTIL names, as the series' zone sees it.
fn until_day(value: &str, tz: Tz) -> Option<NaiveDate> {
    if let Some(utc) = value.strip_suffix(['Z', 'z']) {
        let at = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?;
        return Some(Utc.from_utc_datetime(&at).with_timezone(&tz).date_naive());
    }
    NaiveDate::parse_from_str(value.get(..8)?, "%Y%m%d").ok()
}

/// Reads `rule` for a series that starts on `start` (the day in its zone `tz`). Parts may come in
/// any order and case.
pub fn read(rule: &str, start: NaiveDate, tz: Tz) -> Meaning {
    meaning(rule, start, tz).unwrap_or(CUSTOM)
}

fn meaning(rule: &str, start: NaiveDate, tz: Tz) -> Option<Meaning> {
    let mut parts: Vec<(String, &str)> = Vec::new();
    for p in rule.trim().split(';').filter(|p| !p.is_empty()) {
        let (k, v) = p.split_once('=')?;
        let k = k.to_ascii_uppercase();
        let known = PARTS.contains(&k.as_str()) || k == "BYSETPOS";
        if !known || parts.iter().any(|(seen, _)| *seen == k) {
            return None;
        }
        parts.push((k, v));
    }
    let part = |key: &str| parts.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
    let number = |key: &str| {
        part(key)
            .map(|v| v.parse::<i32>().ok())
            .map_or(Some(None), |n| n.map(Some))
    };
    let end = match (part("COUNT"), part("UNTIL")) {
        (None, None) => End::Never,
        (Some(n), None) => End::Times(n.parse().ok().filter(|n| *n > 0)?),
        (None, Some(u)) => End::Until(until_day(u, tz)?),
        _ => return None,
    };
    if part("INTERVAL").is_some_and(|v| !v.parse::<u32>().is_ok_and(|n| n > 0)) {
        return None;
    }
    let shared = Repeat::from_rrule(rule);
    let every = shared.interval();
    let set = number("BYSETPOS")?;
    let month_day = number("BYMONTHDAY")?;
    let month = number("BYMONTH")?;
    let days: Vec<&str> = part("BYDAY").map_or_else(Vec::new, |v| v.split(',').collect());
    // Weekdays without a position, which is how daily and weekly rules name them.
    let plain_days = || -> Option<Vec<Weekday>> {
        let mut named: Vec<Weekday> = days.iter().map(|d| weekday(d)).collect::<Option<_>>()?;
        named.sort_by_key(Weekday::num_days_from_monday);
        named.dedup();
        Some(named)
    };
    let working =
        |d: &[Weekday]| d.len() == 5 && !d.contains(&Weekday::Sat) && !d.contains(&Weekday::Sun);
    let weekly = |d: Vec<Weekday>| match () {
        () if every == 1 && working(&d) => Shape::Weekdays,
        () if every == 1 && d.len() == 7 => Shape::Days(1),
        () => Shape::Weeks(every, d),
    };
    let shape = match shared.freq()? {
        Freq::Daily if set.is_none() && month_day.is_none() && month.is_none() => {
            match plain_days()? {
                d if d.is_empty() => Shape::Days(every),
                d if every == 1 => weekly(d),
                _ => return None,
            }
        }
        Freq::Weekly if set.is_none() && month_day.is_none() && month.is_none() => {
            match plain_days()? {
                d if d.is_empty() => Shape::Weeks(every, vec![start.weekday()]),
                d => weekly(d),
            }
        }
        Freq::Monthly if month.is_none() => match (days.as_slice(), month_day, set) {
            ([], None, None) => Shape::Months(every),
            ([], Some(d), None) if d == start.day() as i32 => Shape::Months(every),
            ([], Some(d), None) if d == -1 || (1..=31).contains(&d) => Shape::MonthDay(every, d),
            ([one], None, set) => {
                // "2TU", or "TU" with BYSETPOS=2.
                let split = one.find(|c: char| c.is_ascii_alphabetic())?;
                let (position, code) = one.split_at(split);
                let nth = match (position, set) {
                    ("", Some(n)) => n,
                    (p, None) => p.parse().ok()?,
                    _ => return None,
                };
                if nth != -1 && !(1..=5).contains(&nth) {
                    return None;
                }
                Shape::MonthWeekday(every, nth, weekday(code)?)
            }
            _ => return None,
        },
        Freq::Yearly if set.is_none() && days.is_empty() => {
            let same_month = month.is_none_or(|m| m == start.month() as i32);
            // A day of the month without a month is that day of every month.
            let same_day = month_day.is_none_or(|d| month.is_some() && d == start.day() as i32);
            if !(same_month && same_day) {
                return None;
            }
            Shape::Years(every)
        }
        _ => return None,
    };
    Some(Meaning { shape, end })
}

impl Meaning {
    /// The plain row that says the same for a series starting on `start`.
    pub fn plain(&self, start: NaiveDate) -> Option<Plain> {
        if self.end != End::Never {
            return None;
        }
        Some(match &self.shape {
            Shape::Days(1) => Plain::Daily,
            Shape::Weekdays => Plain::Weekdays,
            Shape::Weeks(1, days) if days.as_slice() == [start.weekday()] => Plain::Weekly,
            Shape::Months(1) => Plain::Monthly,
            Shape::Years(1) => Plain::Yearly,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
