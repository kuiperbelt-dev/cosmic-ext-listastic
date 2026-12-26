//! Repeat rules. A `Repeat` keeps its RRULE text, so rules this program cannot build itself survive a save.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Utc, Weekday};

use crate::model::Due;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Freq {
    fn name(self) -> &'static str {
        match self {
            Freq::Daily => "DAILY",
            Freq::Weekly => "WEEKLY",
            Freq::Monthly => "MONTHLY",
            Freq::Yearly => "YEARLY",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repeat {
    rrule: String,
}

const DAY_CODES: [(&str, Weekday); 7] = [
    ("MO", Weekday::Mon),
    ("TU", Weekday::Tue),
    ("WE", Weekday::Wed),
    ("TH", Weekday::Thu),
    ("FR", Weekday::Fri),
    ("SA", Weekday::Sat),
    ("SU", Weekday::Sun),
];

fn day_code(d: Weekday) -> &'static str {
    DAY_CODES.iter().find(|(_, w)| *w == d).expect("all days").0
}

impl Repeat {
    /// From the value of an RRULE property.
    pub fn from_rrule(rrule: &str) -> Repeat {
        Repeat {
            rrule: rrule.trim().to_string(),
        }
    }

    pub fn every(freq: Freq, interval: u32) -> Repeat {
        let interval = interval.max(1);
        let mut s = format!("FREQ={}", freq.name());
        if interval > 1 {
            s.push_str(&format!(";INTERVAL={interval}"));
        }
        Repeat { rrule: s }
    }

    /// Weekly on the given days.
    pub fn on_days(days: &[Weekday]) -> Repeat {
        let codes: Vec<&str> = days.iter().map(|d| day_code(*d)).collect();
        Repeat {
            rrule: format!("FREQ=WEEKLY;BYDAY={}", codes.join(",")),
        }
    }

    pub fn weekdays() -> Repeat {
        Repeat::on_days(&[
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
        ])
    }

    pub fn rrule(&self) -> &str {
        &self.rrule
    }

    fn part(&self, key: &str) -> Option<&str> {
        self.rrule.split(';').find_map(|p| {
            let (k, v) = p.split_once('=')?;
            k.eq_ignore_ascii_case(key).then_some(v)
        })
    }

    pub fn freq(&self) -> Option<Freq> {
        match self.part("FREQ")?.to_ascii_uppercase().as_str() {
            "DAILY" => Some(Freq::Daily),
            "WEEKLY" => Some(Freq::Weekly),
            "MONTHLY" => Some(Freq::Monthly),
            "YEARLY" => Some(Freq::Yearly),
            _ => None,
        }
    }

    pub fn interval(&self) -> u32 {
        self.part("INTERVAL")
            .and_then(|v| v.parse().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(1)
    }

    pub fn by_day(&self) -> Vec<Weekday> {
        let Some(v) = self.part("BYDAY") else {
            return Vec::new();
        };
        v.split(',')
            .filter_map(|c| {
                // A leading number ("1MO") is not supported; the plain day is used.
                let c =
                    c.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '+' || ch == '-');
                DAY_CODES
                    .iter()
                    .find(|(code, _)| code.eq_ignore_ascii_case(c))
                    .map(|(_, w)| *w)
            })
            .collect()
    }

    fn count(&self) -> Option<u32> {
        self.part("COUNT")?.parse().ok()
    }

    /// The last day the rule allows, from UNTIL.
    fn until(&self) -> Option<NaiveDate> {
        NaiveDate::parse_from_str(self.part("UNTIL")?.get(..8)?, "%Y%m%d").ok()
    }

    /// Whether UNTIL lies before the occurrence `due` (as its zone writes it), whose moment is `moment`. An
    /// UNTIL that is only a day, or a due that is, is compared by day in `advance`.
    pub fn ended_by(&self, due: Due, moment: Option<DateTime<Utc>>) -> bool {
        let (Some(until), Due::DateTime(t)) = (self.part("UNTIL"), due) else {
            return false;
        };
        let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S").ok();
        match (until.strip_suffix(['Z', 'z']), moment) {
            (Some(u), Some(m)) => at(u).is_some_and(|u| m.naive_utc() > u),
            (Some(_), None) => false,
            (None, _) => at(until).is_some_and(|u| t > u),
        }
    }

    /// The single BYDAY value of a monthly rule: an optional position (-1 is the last) and a weekday.
    fn nth_day(&self) -> Option<(Option<i32>, Weekday)> {
        let v = self.part("BYDAY")?;
        if v.contains(',') {
            return None;
        }
        let split = v.find(|c: char| c.is_ascii_alphabetic())?;
        let nth = match &v[..split] {
            "" => None,
            n => Some(n.parse::<i32>().ok()?),
        };
        let day = DAY_CODES
            .iter()
            .find(|(code, _)| code.eq_ignore_ascii_case(&v[split..]))?
            .1;
        Some((nth, day))
    }

    /// Whether `advance` understands the rule.
    pub fn is_supported(&self) -> bool {
        let known = [
            "FREQ",
            "INTERVAL",
            "COUNT",
            "UNTIL",
            "WKST",
            "BYDAY",
            "BYMONTHDAY",
        ];
        let keys_known = self.rrule.split(';').all(|p| {
            p.split_once('=')
                .is_some_and(|(k, _)| known.iter().any(|n| n.eq_ignore_ascii_case(k)))
        });
        let (day, month_day) = (self.part("BYDAY"), self.part("BYMONTHDAY"));
        let by_month_day = month_day
            .map(|v| v.parse::<i32>().is_ok_and(|n| n != 0 && n.abs() <= 31))
            .unwrap_or(true);
        keys_known
            && by_month_day
            && match self.freq() {
                Some(Freq::Daily | Freq::Yearly) => day.is_none() && month_day.is_none(),
                Some(Freq::Weekly) => {
                    month_day.is_none()
                        && day.is_none_or(|v| {
                            v.split(',').all(|c| {
                                DAY_CODES
                                    .iter()
                                    .any(|(code, _)| code.eq_ignore_ascii_case(c))
                            })
                        })
                }
                Some(Freq::Monthly) => {
                    (day.is_none() || month_day.is_none())
                        && (day.is_none() || self.nth_day().is_some_and(|(n, _)| n.is_some()))
                }
                None => false,
            }
    }

    /// The next occurrence after `due`, with the time of day kept, and the rule as it reads from there
    /// (COUNT counts the occurrences left, this one included). `None` when the series ends (COUNT used up or
    /// UNTIL passed) or the rule is not one this understands.
    ///
    /// `anchor_day` is the day of the month a monthly or yearly rule had before a short month moved it.
    pub fn advance(&self, due: Due, anchor_day: Option<u32>) -> Option<Step> {
        if !self.is_supported() {
            return None;
        }
        let mut repeat = self.clone();
        if let Some(n) = self.count() {
            if n <= 1 {
                return None;
            }
            repeat = repeat.with_count(n - 1);
        }
        let date = due.date();
        let n = self.interval();
        let mut new_anchor = None;
        let next: NaiveDate = match self.freq()? {
            Freq::Daily => date + Duration::days(n as i64),
            Freq::Weekly => {
                let days = self.by_day();
                if days.is_empty() {
                    date + Duration::days(7 * n as i64)
                } else {
                    let monday = |d: NaiveDate| {
                        d - Duration::days(d.weekday().num_days_from_monday() as i64)
                    };
                    let base = monday(date);
                    (1..=7 * n as i64 + 7)
                        .map(|i| date + Duration::days(i))
                        .find(|d| {
                            let weeks = (monday(*d) - base).num_days() / 7;
                            days.contains(&d.weekday()) && weeks % n as i64 == 0
                        })?
                }
            }
            Freq::Monthly => {
                let (y, m) = month_after(date, n);
                if let Some((Some(nth), day)) = self.nth_day() {
                    nth_weekday(y, m, day, nth)?
                } else if let Some(v) = self.part("BYMONTHDAY") {
                    let want: i32 = v.parse().ok()?;
                    let last = last_day(y, m) as i32;
                    let day = if want > 0 {
                        want.min(last)
                    } else {
                        (last + 1 + want).max(1)
                    };
                    NaiveDate::from_ymd_opt(y, m, day as u32)?
                } else {
                    let want = anchor_day.unwrap_or(date.day());
                    let (next, clamped) = day_in_month(y, m, want)?;
                    new_anchor = clamped.then_some(want);
                    next
                }
            }
            Freq::Yearly => {
                let (y, m) = month_after(date, 12 * n);
                let want = anchor_day.unwrap_or(date.day());
                let (next, clamped) = day_in_month(y, m, want)?;
                new_anchor = clamped.then_some(want);
                next
            }
        };
        // The day of a UTC time can be a day off in the task's zone; `ended_by` compares the moments.
        let slack =
            matches!(due, Due::DateTime(_)) && self.part("UNTIL").is_some_and(|u| u.len() > 8);
        if self
            .until()
            .is_some_and(|u| next > u + Duration::days(i64::from(slack)))
        {
            return None;
        }
        Some(Step {
            due: due.with_date(next),
            repeat,
            anchor_day: new_anchor,
        })
    }

    fn with_count(&self, n: u32) -> Repeat {
        let parts: Vec<String> = self
            .rrule
            .split(';')
            .map(|p| match p.split_once('=') {
                Some((k, _)) if k.eq_ignore_ascii_case("COUNT") => format!("{k}={n}"),
                _ => p.to_string(),
            })
            .collect();
        Repeat {
            rrule: parts.join(";"),
        }
    }
}

/// What `Repeat::advance` returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub due: Due,
    pub repeat: Repeat,
    /// The day of the month to return to when the next month is long enough; set only while a short month
    /// has moved the day.
    pub anchor_day: Option<u32>,
}

/// The year and month `months` after the month of `d`.
fn month_after(d: NaiveDate, months: u32) -> (i32, u32) {
    let total = d.year() * 12 + d.month0() as i32 + months as i32;
    (total.div_euclid(12), total.rem_euclid(12) as u32 + 1)
}

fn last_day(y: i32, m: u32) -> u32 {
    (28..=31)
        .rev()
        .find(|d| NaiveDate::from_ymd_opt(y, m, *d).is_some())
        .unwrap_or(28)
}

/// Day `want` of the month, or its last day when the month is shorter (then `true`).
fn day_in_month(y: i32, m: u32, want: u32) -> Option<(NaiveDate, bool)> {
    let day = want.min(last_day(y, m));
    Some((NaiveDate::from_ymd_opt(y, m, day)?, day < want))
}

/// The `nth` weekday of a month; negative counts from the end.
fn nth_weekday(y: i32, m: u32, day: Weekday, nth: i32) -> Option<NaiveDate> {
    if nth > 0 {
        let first = NaiveDate::from_ymd_opt(y, m, 1)?;
        let skip = (7 + day.num_days_from_monday() as i64
            - first.weekday().num_days_from_monday() as i64)
            % 7;
        let found = first + Duration::days(skip + 7 * (nth as i64 - 1));
        (found.month() == m).then_some(found)
    } else if nth < 0 {
        let last = NaiveDate::from_ymd_opt(y, m, last_day(y, m))?;
        let back = (7 + last.weekday().num_days_from_monday() as i64
            - day.num_days_from_monday() as i64)
            % 7;
        let found = last - Duration::days(back + 7 * (-nth as i64 - 1));
        (found.month() == m).then_some(found)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn rrule_text() {
        assert_eq!(Repeat::every(Freq::Weekly, 1).rrule(), "FREQ=WEEKLY");
        assert_eq!(
            Repeat::every(Freq::Yearly, 2).rrule(),
            "FREQ=YEARLY;INTERVAL=2"
        );
        assert_eq!(
            Repeat::weekdays().rrule(),
            "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"
        );
    }

    #[test]
    fn next_dates() {
        let r = |s: &str, from: NaiveDate| {
            Repeat::from_rrule(s)
                .advance(Due::Date(from), None)
                .unwrap()
                .due
                .date()
        };
        assert_eq!(r("FREQ=DAILY;INTERVAL=2", d(2026, 12, 30)), d(2027, 1, 1));
        assert_eq!(r("FREQ=WEEKLY", d(2026, 12, 21)), d(2026, 12, 28));
        assert_eq!(r("FREQ=MONTHLY", d(2026, 1, 31)), d(2026, 2, 28));
        assert_eq!(
            r("FREQ=MONTHLY;INTERVAL=3", d(2026, 12, 21)),
            d(2027, 3, 21)
        );
        assert_eq!(r("FREQ=YEARLY", d(2028, 2, 29)), d(2029, 2, 28));
        // Friday 2026-12-25 to Monday.
        assert_eq!(
            r("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", d(2026, 12, 25)),
            d(2026, 12, 28)
        );
        assert_eq!(
            r("FREQ=WEEKLY;BYDAY=MO,WE", d(2026, 12, 21)),
            d(2026, 12, 23)
        );
        // Every second week on Monday and Wednesday: Wednesday the 23rd goes to the Monday two weeks on.
        assert_eq!(
            r("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE", d(2026, 12, 23)),
            d(2027, 1, 4)
        );
    }

    #[test]
    fn the_time_of_day_is_kept() {
        let t = d(2026, 12, 21).and_hms_opt(18, 30, 0).unwrap();
        let next = Repeat::every(Freq::Daily, 1)
            .advance(Due::DateTime(t), None)
            .unwrap();
        assert_eq!(
            next.due,
            Due::DateTime(d(2026, 12, 22).and_hms_opt(18, 30, 0).unwrap())
        );
    }

    #[test]
    fn an_unknown_rule_has_no_next() {
        assert_eq!(
            Repeat::from_rrule("FREQ=HOURLY").advance(Due::Date(d(2026, 1, 1)), None),
            None
        );
    }

    fn step(
        rule: &str,
        from: NaiveDate,
        anchor: Option<u32>,
    ) -> Option<(NaiveDate, String, Option<u32>)> {
        Repeat::from_rrule(rule)
            .advance(Due::Date(from), anchor)
            .map(|s| (s.due.date(), s.repeat.rrule().to_string(), s.anchor_day))
    }

    #[test]
    fn count_runs_down_and_ends_the_series() {
        assert_eq!(step("FREQ=WEEKLY;COUNT=1", d(2027, 1, 4), None), None);
        assert_eq!(
            step("FREQ=WEEKLY;COUNT=3", d(2027, 1, 4), None),
            Some((d(2027, 1, 11), "FREQ=WEEKLY;COUNT=2".into(), None))
        );
        assert_eq!(
            step("FREQ=DAILY;COUNT=2;INTERVAL=2", d(2027, 1, 4), None),
            Some((d(2027, 1, 6), "FREQ=DAILY;COUNT=1;INTERVAL=2".into(), None))
        );
    }

    #[test]
    fn until_ends_the_series_after_its_day() {
        let rule = "FREQ=DAILY;UNTIL=20270105T000000Z";
        assert_eq!(
            step(rule, d(2027, 1, 4), None),
            Some((d(2027, 1, 5), rule.into(), None))
        );
        assert_eq!(step(rule, d(2027, 1, 5), None), None);
        assert_eq!(step("FREQ=DAILY;UNTIL=20270105", d(2027, 1, 5), None), None);
    }

    #[test]
    fn a_short_month_does_not_move_the_day_for_good() {
        let first = step("FREQ=MONTHLY", d(2027, 1, 31), None).unwrap();
        assert_eq!(first, (d(2027, 2, 28), "FREQ=MONTHLY".into(), Some(31)));
        let second = step("FREQ=MONTHLY", d(2027, 2, 28), Some(31)).unwrap();
        assert_eq!(second, (d(2027, 3, 31), "FREQ=MONTHLY".into(), None));
        let leap = step("FREQ=YEARLY", d(2028, 2, 29), None).unwrap();
        assert_eq!(leap, (d(2029, 2, 28), "FREQ=YEARLY".into(), Some(29)));
        assert_eq!(
            step("FREQ=YEARLY", d(2031, 2, 28), Some(29)).unwrap().0,
            d(2032, 2, 29)
        );
    }

    #[test]
    fn monthly_rules_by_day_of_month_and_by_weekday_position() {
        // 2027-01-12 is the second Tuesday of January.
        assert_eq!(
            step("FREQ=MONTHLY;BYDAY=2TU", d(2027, 1, 12), None)
                .unwrap()
                .0,
            d(2027, 2, 9)
        );
        // 2027-01-29 is the last Friday of January.
        assert_eq!(
            step("FREQ=MONTHLY;BYDAY=-1FR", d(2027, 1, 29), None)
                .unwrap()
                .0,
            d(2027, 2, 26)
        );
        assert_eq!(
            step("FREQ=MONTHLY;BYMONTHDAY=15", d(2027, 1, 15), None)
                .unwrap()
                .0,
            d(2027, 2, 15)
        );
        assert_eq!(
            step("FREQ=MONTHLY;BYMONTHDAY=-1", d(2027, 1, 31), None)
                .unwrap()
                .0,
            d(2027, 2, 28)
        );
        assert_eq!(
            step("FREQ=MONTHLY;BYMONTHDAY=31", d(2027, 1, 31), None)
                .unwrap()
                .0,
            d(2027, 2, 28)
        );
    }

    #[test]
    fn rules_it_cannot_follow_have_no_next() {
        for rule in [
            "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
            "FREQ=MONTHLY;BYDAY=TU",
            "FREQ=WEEKLY;BYDAY=2MO",
            "FREQ=YEARLY;BYMONTH=3",
        ] {
            let r = Repeat::from_rrule(rule);
            assert!(!r.is_supported(), "{rule}");
            assert_eq!(r.advance(Due::Date(d(2027, 1, 4)), None), None, "{rule}");
        }
    }
}
