//! The words for a repeat rule, and the rows of the repeat dropdown.

use chrono::{Datelike, NaiveDate, Weekday};
use chrono_tz::Tz;
use reminders_core::Repeat;
use reminders_core::meaning::{End, Meaning, Plain, Shape, read};

use crate::app::repeat_choices;
use crate::fl;

/// "Thursday".
fn weekday_long(d: Weekday) -> String {
    // 2024-01-01 is a Monday.
    let day = NaiveDate::from_ymd_opt(2024, 1, 1 + d.num_days_from_monday()).expect("January");
    day.format("%A").to_string()
}

fn weekday_short(d: Weekday) -> String {
    weekday_long(d).chars().take(3).collect()
}

fn plain_name(row: Plain, start: NaiveDate) -> String {
    match row {
        Plain::Daily => fl!("repeat-daily"),
        Plain::Weekdays => fl!("repeat-weekdays"),
        Plain::Weekly => fl!("repeat-weekly", day = weekday_long(start.weekday())),
        Plain::Monthly => fl!("repeat-monthly"),
        Plain::Yearly => fl!("repeat-yearly"),
    }
}

/// What `rule` says of a series starting on `start` in the zone `tz`.
pub fn say(rule: &str, start: NaiveDate, tz: Tz) -> String {
    words(&read(rule, start, tz), start)
}

/// The words for a rule's meaning: a plain row's name where one says it.
pub fn words(meaning: &Meaning, start: NaiveDate) -> String {
    if let Some(row) = meaning.plain(start) {
        return plain_name(row, start);
    }
    let ended = meaning.end != End::Never;
    let what = match &meaning.shape {
        // Before an end, the plain ones go by one word.
        Shape::Weeks(1, days) if ended && days.as_slice() == [start.weekday()] => {
            fl!("repeat-short-weekly")
        }
        Shape::Days(1) => fl!("repeat-daily"),
        Shape::Days(n) => fl!("repeat-every-days", count = n.to_owned()),
        Shape::Weekdays => fl!("repeat-weekdays"),
        Shape::Weeks(1, days) => fl!("repeat-weekly", day = day_names(days)),
        Shape::Weeks(n, days) => {
            fl!(
                "repeat-every-weeks",
                count = n.to_owned(),
                days = day_names(days)
            )
        }
        Shape::Months(1) => fl!("repeat-monthly"),
        Shape::Months(n) => fl!("repeat-every-months", count = n.to_owned()),
        Shape::MonthDay(1, -1) => fl!("repeat-month-last"),
        Shape::MonthDay(n, -1) => fl!("repeat-every-months-last", count = n.to_owned()),
        Shape::MonthDay(1, d) => fl!("repeat-month-day", day = d.to_string()),
        Shape::MonthDay(n, d) => {
            fl!(
                "repeat-every-months-day",
                count = n.to_owned(),
                day = d.to_string()
            )
        }
        Shape::MonthWeekday(1, nth, d) => {
            fl!(
                "repeat-month-nth",
                nth = position(*nth),
                day = weekday_long(*d)
            )
        }
        Shape::MonthWeekday(n, nth, d) => fl!(
            "repeat-every-months-nth",
            count = n.to_owned(),
            nth = position(*nth),
            day = weekday_long(*d)
        ),
        Shape::Years(1) => fl!("repeat-yearly"),
        Shape::Years(n) => fl!("repeat-every-years", count = n.to_owned()),
        Shape::Custom => return fl!("repeat-custom"),
    };
    match meaning.end {
        End::Never => what,
        End::Times(n) => fl!("repeat-times", rule = what, count = n),
        End::Until(last) => {
            let date = last.format("%b %-d, %Y").to_string();
            fl!("repeat-until", rule = what, date = date)
        }
    }
}

/// One day by its full name, more by their short ones.
fn day_names(days: &[Weekday]) -> String {
    match days {
        [one] => weekday_long(*one),
        _ => {
            let names: Vec<String> = days.iter().map(|d| weekday_short(*d)).collect();
            names.join(", ")
        }
    }
}

fn position(nth: i32) -> String {
    match nth {
        1 => fl!("repeat-first"),
        2 => fl!("repeat-second"),
        3 => fl!("repeat-third"),
        4 => fl!("repeat-fourth"),
        5 => fl!("repeat-fifth"),
        _ => fl!("repeat-last"),
    }
}

/// The repeat dropdown: the names of its rows and the one that says `repeat`.
pub struct Rows {
    pub names: Vec<String>,
    pub selected: usize,
}

/// The rows for a series starting on `start`: [`repeat_choices`] by name, then the stored rule's own words
/// when none of them says it.
pub fn rows(repeat: Option<&Repeat>, start: NaiveDate, tz: Tz) -> Rows {
    let meanings: Vec<Option<Plain>> = repeat_choices()
        .iter()
        .map(|c| {
            c.as_ref()
                .and_then(|r| read(r.rrule(), start, tz).plain(start))
        })
        .collect();
    let mut names: Vec<String> = meanings
        .iter()
        .map(|m| m.map_or_else(|| fl!("repeat-never"), |row| plain_name(row, start)))
        .collect();
    let selected = match repeat {
        None => 0,
        Some(r) => {
            let meaning = read(r.rrule(), start, tz);
            let plain = meaning.plain(start);
            match plain.and_then(|p| meanings.iter().position(|m| *m == Some(p))) {
                Some(at) => at,
                None => {
                    names.push(words(&meaning, start));
                    names.len() - 1
                }
            }
        }
    };
    Rows { names, selected }
}

#[cfg(test)]
mod tests {
    use chrono_tz::America::New_York;

    use super::*;

    /// Thursday, March 11, 2027.
    fn start() -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 3, 11).unwrap()
    }

    #[test]
    fn rules_are_named_in_words() {
        for (rule, words) in [
            ("FREQ=DAILY", "Daily"),
            ("FREQ=WEEKLY", "Weekly on Thursday"),
            ("FREQ=WEEKLY;WKST=SU;BYDAY=TH", "Weekly on Thursday"),
            ("FREQ=WEEKLY;BYDAY=WE,MO", "Weekly on Mon, Wed"),
            ("FREQ=WEEKLY;BYDAY=TU", "Weekly on Tuesday"),
            (
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=TH",
                "Every 2 weeks on Thursday",
            ),
            ("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "Weekdays"),
            (
                "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=2",
                "Monthly on the second Tuesday",
            ),
            ("FREQ=MONTHLY;BYDAY=-1FR", "Monthly on the last Friday"),
            ("FREQ=MONTHLY;BYMONTHDAY=15", "Monthly on day 15"),
            ("FREQ=MONTHLY;BYMONTHDAY=11", "Monthly"),
            ("FREQ=MONTHLY;BYMONTHDAY=-1", "Monthly on the last day"),
            ("FREQ=MONTHLY", "Monthly"),
            ("FREQ=MONTHLY;INTERVAL=3", "Every 3 months"),
            ("FREQ=DAILY;INTERVAL=2", "Every 2 days"),
            ("FREQ=WEEKLY;UNTIL=20270207", "Weekly until Feb 7, 2027"),
            ("FREQ=DAILY;COUNT=10", "Daily, 10 times"),
            ("FREQ=MONTHLY;COUNT=1", "Monthly, once"),
            (
                "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4",
                "Weekly on Mon, Wed, 4 times",
            ),
            ("FREQ=DAILY;BYHOUR=9", "Custom"),
        ] {
            assert_eq!(say(rule, start(), New_York), words, "{rule}");
        }
    }

    #[test]
    fn the_dropdown_selects_the_row_that_says_the_rule_or_adds_one() {
        let of = |rule: Option<&str>| {
            let rule = rule.map(Repeat::from_rrule);
            let r = rows(rule.as_ref(), start(), New_York);
            (r.names[r.selected].clone(), r.selected, r.names.len())
        };
        let shown = |name: &str, at, len| (name.to_string(), at, len);
        assert_eq!(of(None), shown("Never", 0, 6));
        assert_eq!(
            of(Some("FREQ=WEEKLY;BYDAY=TH")),
            shown("Weekly on Thursday", 2, 6)
        );
        assert_eq!(
            of(Some("FREQ=MONTHLY;BYMONTHDAY=11")),
            shown("Monthly", 4, 6)
        );
        assert_eq!(
            of(Some("FREQ=DAILY;COUNT=3")),
            shown("Daily, 3 times", 6, 7)
        );
    }
}
