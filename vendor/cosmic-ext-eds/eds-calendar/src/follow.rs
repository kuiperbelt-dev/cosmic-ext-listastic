//! Where the days of a series go when one of them is moved for all of them, or for it and the later ones.
//!
//! Most series move by one distance: every start, skipped day and changed day by as much as the one that was moved.
//! A series with one day a month or a year does not: a day earlier than the second Thursday is the first Wednesday
//! in one month and the second in another. The rule is then named by the day that was moved, and every other day
//! goes to the day the rule has in the same month as before, or as many months later.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use chrono_tz::Tz;

use crate::ical::{Event, wall_time};
use crate::recur::{self, Ruled};
use crate::text::split_line;
use crate::write::{in_zone, retyped_line, shifted_line, when_value};

const CODES: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

/// The key, as written, and the value of a rule part named `name` in any case.
fn part_named<'a>(part: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    part.split_once('=')
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
}

/// The key, as written, and the value of the part `name` of a rule.
fn named<'a>(rule: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    rule.split(';').find_map(|p| part_named(p, name))
}

fn code_at(code: &str) -> Option<i64> {
    let at = CODES.iter().position(|c| c.eq_ignore_ascii_case(code));
    at.map(|i| i as i64)
}

/// `rule` with every weekday of its BYDAY part moved `days` later (earlier when negative). When weeks are skipped and
/// a day moves into another week than the rest, the first day of the week moves along.
pub(crate) fn rotate_byday(rule: &str, days: i64) -> String {
    let moved = |code: &str| match code_at(code) {
        Some(i) => CODES[(i + days).rem_euclid(7) as usize].to_string(),
        None => code.to_string(),
    };
    let crosses = crosses_weeks(rule, days);
    let mut parts: Vec<String> = rule
        .split(';')
        .map(|part| {
            if let (true, Some((key, first))) = (crosses, part_named(part, "WKST")) {
                return format!("{key}={}", moved(first));
            }
            let Some((key, list)) = part_named(part, "BYDAY") else {
                return part.to_string();
            };
            let list: Vec<String> = list
                .split(',')
                .map(|d| {
                    let (n, code) = d.split_at(d.len().saturating_sub(2));
                    format!("{n}{}", moved(code))
                })
                .collect();
            format!("{key}={}", list.join(","))
        })
        .collect();
    if crosses && named(rule, "WKST").is_none() {
        parts.push(format!("WKST={}", moved("MO")));
    }
    parts.join(";")
}

/// True when moving the weekdays of a rule that skips weeks puts some of them into another week than the others.
fn crosses_weeks(rule: &str, days: i64) -> bool {
    let weekly = named(rule, "FREQ").is_some_and(|(_, v)| v.eq_ignore_ascii_case("WEEKLY"));
    let skips = named(rule, "INTERVAL").is_some_and(|(_, v)| v.trim() != "1");
    let first = named(rule, "WKST").map_or(Some(0), |(_, v)| code_at(v));
    let (true, true, Some(first), Some((_, list))) = (weekly, skips, first, named(rule, "BYDAY"))
    else {
        return false;
    };
    let mut weeks: Vec<i64> = list
        .split(',')
        .filter_map(code_at)
        .map(|d| ((d - first).rem_euclid(7) + days).div_euclid(7))
        .collect();
    weeks.dedup();
    weeks.len() > 1
}

/// `rule` for a series whose day `from` moved to `to`: its weekdays move by the same number of days, and a day of the
/// month or month that was that day's moves with it, counted from the month's end when it was. A list of days stays as
/// it is.
pub fn follow_date(rule: &str, from: NaiveDate, to: NaiveDate) -> String {
    if from == to {
        // Naming the same day again can give another rule: a fifth Friday can be the last one.
        return rule.to_string();
    }
    let rotated = match nth_weekday(rule, from, to) {
        Some(rule) => rule,
        None => rotate_byday(rule, (to - from).num_days()),
    };
    let month_end = |d: NaiveDate| i64::from(d.day()) - i64::from(d.num_days_in_month()) - 1;
    let same_month = (from.year(), from.month()) == (to.year(), to.month());
    rotated
        .split(';')
        .map(|part| match part.split_once('=') {
            Some((k, v)) if k.eq_ignore_ascii_case("BYMONTHDAY") => {
                if v == from.day().to_string() {
                    format!("{k}={}", to.day())
                } else if v == month_end(from).to_string() {
                    match same_month {
                        true => format!("{k}={}", month_end(to)),
                        false => format!("{k}={}", to.day()),
                    }
                } else {
                    part.to_string()
                }
            }
            Some((k, v)) if k.eq_ignore_ascii_case("BYMONTH") && v == from.month().to_string() => {
                format!("{k}={}", to.month())
            }
            _ => part.to_string(),
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// `rule` with a single "nth weekday" (`2TU`, `-1FR`, or `TU` with `BYSETPOS=2`) that `from` is, named
/// again for `to`: a fifth one becomes the last, and a fifth one from the end the first. None when the rule has no such
/// part or `from` is another day.
fn nth_weekday(rule: &str, from: NaiveDate, to: NaiveDate) -> Option<String> {
    let (key, old) = named(rule, "BYDAY")?;
    let (prefix, code) = old.split_at_checked(old.len().checked_sub(2)?)?;
    let position = match prefix {
        "" => named(rule, "BYSETPOS"),
        _ => None,
    };
    let n: i64 = position.map_or(prefix, |(_, v)| v).parse().ok()?;
    let code_of = |d: NaiveDate| d.weekday().to_string()[..2].to_uppercase();
    let nth = |d: NaiveDate| i64::from((d.day() - 1) / 7 + 1);
    let from_end = |d: NaiveDate| {
        let days = i64::from(d.num_days_in_month());
        -((days - i64::from(d.day())) / 7 + 1)
    };
    let is_from = code.eq_ignore_ascii_case(&code_of(from))
        && n == if n > 0 { nth(from) } else { from_end(from) };
    if !is_from {
        return None;
    }
    let n = match n > 0 {
        true if nth(to) > 4 => -1,
        true => nth(to),
        false if from_end(to) < -4 => nth(to),
        false => from_end(to),
    };
    let day = format!("{key}={old}");
    Some(match position {
        Some((set, was)) => rule
            .replace(&day, &format!("{key}={}", code_of(to)))
            .replace(&format!("{set}={was}"), &format!("{set}={n}")),
        None => rule.replace(&day, &format!("{key}={n}{}", code_of(to))),
    })
}

/// How a series with one day in each month or year follows.
struct Months {
    /// The rule after the move, and the day of the month it has when it names none.
    rule: String,
    day: u32,
    /// How many months later the days are.
    later: i64,
    /// From one day of the rule to the next.
    step: i64,
}

impl Months {
    fn index(date: NaiveDate) -> i64 {
        i64::from(date.year()) * 12 + i64::from(date.month0())
    }

    /// The new day for the one that was on `date`; `more` periods after it.
    fn day_for(&self, date: NaiveDate, more: i64) -> Option<NaiveDate> {
        let month = Months::index(date) + self.later + more * self.step;
        recur::day_in_month(&self.rule, month, self.day)
    }

    /// The same, or the first one after it when that month has no such day.
    fn from(&self, date: NaiveDate, more: i64) -> Option<NaiveDate> {
        (more..more + 100).find_map(|n| self.day_for(date, n))
    }
}

/// A series that follows one of its days.
pub(crate) struct Follow {
    tz: Tz,
    was_all_day: bool,
    all_day: bool,
    /// The rule before the move.
    old: Ruled,
    /// The start before the move.
    first: NaiveDateTime,
    /// The rule after it, but for its end.
    rule: String,
    shift: Duration,
    /// Whole days, by which dates move when the series changes between all-day and timed.
    days: Duration,
    /// The time of day of an all-day series that gets one.
    time: NaiveTime,
    months: Option<Months>,
}

impl Follow {
    /// `series` after its day at `day` (the wall time in its zone) moved by `shift`. `new` is
    /// the rule the edit gives it, None when it keeps its own.
    pub(crate) fn new(
        series: &Event,
        day: NaiveDateTime,
        shift: Duration,
        all_day: bool,
        new: Option<&str>,
    ) -> Follow {
        let to = day + shift;
        let old = series.rrule.as_deref().unwrap_or_default();
        let followed = match new {
            Some(new) => new.to_string(),
            None => follow_date(old, day.date(), to.date()),
        };
        let steps = recur::once_a_month(old).zip(recur::once_a_month(&followed));
        let months = steps
            .filter(|_| to.date() != day.date())
            .map(|(_, step)| Months {
                rule: followed.clone(),
                day: to.day(),
                later: Months::index(to.date()) - Months::index(day.date()),
                step,
            });
        Follow {
            tz: series.tz,
            was_all_day: series.all_day,
            all_day,
            old: Ruled::new(old, series.start, series.tz, series.all_day),
            first: series.start,
            rule: followed,
            shift,
            days: to.date() - day.date(),
            time: to.time(),
            months,
        }
    }

    /// How far the day at `at` moves; None when the series has no day for it any more.
    pub(crate) fn by(&self, at: NaiveDateTime) -> Option<Duration> {
        let retyped = self.all_day != self.was_all_day;
        // Extra dates are no day of the rule, and move by the one distance.
        match self.months.as_ref().filter(|_| self.old.has(at)) {
            Some(months) => {
                let day = months.day_for(at.date(), 0)?;
                Some(match retyped {
                    true => day - at.date(),
                    false => day.and_time((at + self.shift).time()) - at,
                })
            }
            None if retyped => Some(self.days),
            None => Some(self.shift),
        }
    }

    /// True when the rule can get days between its old ones: the last Friday is there in months without a fifth one.
    pub(crate) fn by_month(&self) -> bool {
        self.months.is_some()
    }

    /// Where the series starts.
    pub(crate) fn start(&self) -> NaiveDateTime {
        let start = self.first + self.shift;
        let months = self.months.as_ref();
        months
            .and_then(|m| m.from(self.first.date(), 0))
            .map_or(start, |day| day.and_time(start.time()))
    }

    /// A date line of the series (EXDATE, RDATE, RECURRENCE-ID) after the move, without the days that have no place any
    /// more; None when none is left.
    pub(crate) fn line(&self, line: &str) -> Option<String> {
        let retyped = self.all_day != self.was_all_day;
        if self.shift.is_zero() && !retyped {
            return Some(line.to_string());
        }
        let (name, params, value) = split_line(line)?;
        let params: String = params.iter().map(|(k, v)| format!(";{k}={v}")).collect();
        let mut whole: Option<String> = None;
        for value in value.split(',').map(str::trim) {
            let one = format!("{name}{params}:{value}");
            let by = split_line(&one)
                .and_then(|(_, params, v)| wall_time(v, &params, self.tz))
                .map_or(Some(self.shift), |at| self.by(at));
            let Some(by) = by else { continue };
            let mut one = shifted_line(&one, by, self.tz);
            if retyped {
                one = retyped_line(&one, self.all_day, self.tz, self.time);
            }
            whole = Some(match whole {
                None => one,
                Some(all) => format!("{all},{}", one.rsplit(':').next().unwrap_or_default()),
            });
        }
        whole
    }

    /// The rule after the move. Its end moves along, so the series keeps its number of days, and is written as a date or
    /// a date-time like the series is.
    pub(crate) fn rule(&self) -> String {
        self.rule
            .split(';')
            .map(|part| match part.split_once('=') {
                Some((k, v)) if k.eq_ignore_ascii_case("UNTIL") => self
                    .until(v)
                    .map_or_else(|| part.to_string(), |v| format!("UNTIL={v}")),
                _ => part.to_string(),
            })
            .collect::<Vec<_>>()
            .join(";")
    }

    fn until(&self, v: &str) -> Option<String> {
        let utc = |wall: NaiveDateTime| when_value(Tz::UTC, in_zone(self.tz, wall, Tz::UTC), false);
        let start = self.start();
        let date_only = v.len() == 8;
        let was = match date_only {
            true => NaiveDate::parse_from_str(v, "%Y%m%d")
                .ok()?
                .and_time(NaiveTime::MIN),
            false => wall_time(v, &[], self.tz)?,
        };
        let moved = match date_only || self.all_day {
            true => was + self.days,
            false => was + self.shift,
        };
        let moved = match self.last_day() {
            Some((last, next)) if moved.date() < last || moved.date() >= next => {
                last.and_time(start.time())
            }
            _ => moved,
        };
        Some(if date_only && self.was_all_day && !self.all_day {
            utc(moved.date().and_time(start.time()))
        } else if date_only || self.all_day {
            moved.format("%Y%m%d").to_string()
        } else if v.ends_with(['Z', 'z']) {
            utc(moved)
        } else {
            when_value(self.tz, moved, false)
        })
    }

    /// The day a monthly or yearly series with an end is to end on, and the one after it, which it is not to have.
    fn last_day(&self) -> Option<(NaiveDate, NaiveDate)> {
        let months = self.months.as_ref()?;
        let was = self.old.last()?.date();
        // Its month can lack the day.
        let last = (0..100).find_map(|n| months.day_for(was, -n))?;
        Some((last, months.from(was, 1)?))
    }
}

#[cfg(test)]
mod tests;
