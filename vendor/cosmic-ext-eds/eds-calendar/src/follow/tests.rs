//! The days a series has after it moved, and the ones its skipped and changed days fall on. March 1 2027 is a
//! Monday; the second Thursdays are Mar 11, Apr 8, May 13, Jun 10 and Jul 8, the first Wednesdays Mar 3, Apr 7,
//! May 5, Jun 2, Jul 7 and Aug 4.

use chrono::{NaiveDateTime, TimeZone, Utc};
use chrono_tz::America::New_York;

use crate::ical::{Event, parse_events};
use crate::series::after_cut;
use crate::split::split;
use crate::steps::after_edit;
use crate::write::{Draft, Edit, Repeat, Scope, patched};

fn at(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

/// A series at 9:00 for an hour, from `start` (`YYYYMMDD`).
fn series(start: &str, rule: &str, extra: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Gym\r\nDTSTART;TZID=America/New_York:{start}T090000\r\n\
         DTEND;TZID=America/New_York:{start}T100000\r\nRRULE:{rule}\r\n{extra}END:VEVENT\r\n"
    )
}

fn skipped(day: &str) -> String {
    format!("EXDATE;TZID=America/New_York:{day}T090000\r\n")
}

/// The day at the place `day`, moved to noon.
fn noon(day: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Gym\r\nRECURRENCE-ID;TZID=America/New_York:{day}T090000\r\n\
         DTSTART;TZID=America/New_York:{day}T120000\r\nDTEND;TZID=America/New_York:{day}T130000\r\n\
         END:VEVENT\r\n"
    )
}

fn shown(stored: &str) -> Vec<Event> {
    let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let to = Utc.with_ymd_and_hms(2027, 9, 1, 0, 0, 0).unwrap();
    let mut all = crate::recur::expand(&parse_events(stored, New_York), from, to);
    all.sort_by_key(|e| e.start);
    all
}

fn starts(stored: &str) -> Vec<String> {
    let one = |e: &Event| e.start.format("%m-%d %H").to_string();
    shown(stored).iter().map(one).collect()
}

/// What is stored once the day shown at `from` was moved to `to`, with another rule when `rule` is one.
fn moved(stored: &str, scope: Scope, from: &str, to: &str, rule: Option<&str>) -> String {
    let occurrence = shown(stored)
        .into_iter()
        .find(|e| e.start == at(from))
        .expect("the day is shown");
    let draft = Draft {
        summary: "Gym".into(),
        location: String::new(),
        description: String::new(),
        all_day: false,
        start: at(to),
        end: at(to) + occurrence.duration,
        zone: New_York,
        repeat: rule.map_or(Repeat::Unchanged, |r| Repeat::Other(r.into())),
        alarms: None,
    };
    if scope == Scope::Following {
        let parts = split(stored, &occurrence, &draft, "new", Utc::now());
        if let Some(parts) = parts.unwrap() {
            let mut all = after_cut(&[stored.to_string()], parts.cut, parts.stays);
            all.push(parts.new_series);
            all.extend(parts.moved);
            return all.concat();
        }
    }
    let edit = Edit {
        occurrence: &occurrence,
        scope,
        draft: &draft,
    };
    let all = [stored.to_string()];
    after_edit(&all, &patched(stored, &edit).unwrap())
        .0
        .concat()
}

fn all(stored: &str, from: &str, to: &str) -> Vec<String> {
    starts(&moved(stored, Scope::All, from, to, None))
}

fn following(stored: &str, from: &str, to: &str) -> Vec<String> {
    starts(&moved(stored, Scope::Following, from, to, None))
}

#[test]
fn an_nth_weekday_is_named_by_the_day_that_was_moved() {
    let stored = series(
        "20270311",
        "FREQ=MONTHLY;BYDAY=2TH;UNTIL=20270720T035959Z",
        &skipped("20270610"),
    ) + &noon("20270708");
    assert_eq!(
        starts(&stored),
        ["03-11 09", "04-08 09", "05-13 09", "07-08 12"]
    );
    // April 7 is a first Wednesday; the skipped and the changed day go to the ones of their months.
    assert_eq!(
        all(&stored, "2027-04-08 09:00", "2027-04-07 09:00"),
        ["03-03 09", "04-07 09", "05-05 09", "07-07 12"]
    );
    assert_eq!(
        following(&stored, "2027-04-08 09:00", "2027-04-07 09:00"),
        ["03-11 09", "04-07 09", "05-05 09", "07-07 12"]
    );
    // From the changed day itself, two hours and a day earlier.
    assert_eq!(
        all(&stored, "2027-07-08 12:00", "2027-07-07 10:00"),
        ["03-03 07", "04-07 07", "05-05 07", "07-07 10"]
    );
    // The hour alone moves no day.
    assert_eq!(
        all(&stored, "2027-04-08 09:00", "2027-04-08 11:00"),
        ["03-11 11", "04-08 11", "05-13 11", "07-08 14"]
    );
}

#[test]
fn a_day_of_the_month_is_the_one_that_was_moved_to() {
    // From the first of March to the last of February.
    let stored = series("20270101", "FREQ=MONTHLY;UNTIL=20270402T130000Z", "");
    assert_eq!(
        all(&stored, "2027-03-01 09:00", "2027-02-28 09:00"),
        ["12-28 09", "01-28 09", "02-28 09", "03-28 09"]
    );
    // The 30th to the 31st: April and June have none, and what was there goes.
    for rule in ["FREQ=MONTHLY", "FREQ=MONTHLY;BYMONTHDAY=30"] {
        let rule = format!("{rule};UNTIL=20270801T130000Z");
        let stored = series("20270430", &rule, "") + &noon("20270630") + &noon("20270730");
        assert_eq!(
            all(&stored, "2027-05-30 09:00", "2027-05-31 09:00"),
            ["05-31 09", "07-31 12"],
            "{rule}"
        );
    }
    // The last day of each month to the day before it.
    let stored = series("20270331", "FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=3", "");
    assert_eq!(
        all(&stored, "2027-04-30 09:00", "2027-04-29 09:00"),
        ["03-30 09", "04-29 09", "05-30 09"]
    );
}

#[test]
fn every_second_week_keeps_its_weeks_when_a_day_crosses_the_weeks_start() {
    let stored =
        series("20270308", "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,SU;COUNT=4", "") + &noon("20270328");
    assert_eq!(
        starts(&stored),
        ["03-08 09", "03-14 09", "03-22 09", "03-28 12"]
    );
    assert_eq!(
        all(&stored, "2027-03-08 09:00", "2027-03-09 09:00"),
        ["03-09 09", "03-15 09", "03-23 09", "03-29 12"]
    );
    assert_eq!(
        all(&stored, "2027-03-22 09:00", "2027-03-21 09:00"),
        ["03-07 09", "03-13 09", "03-21 09", "03-27 12"]
    );
    let stored = stored.replace("COUNT=4", "UNTIL=20270330T130000Z");
    assert_eq!(
        following(&stored, "2027-03-14 09:00", "2027-03-15 09:00"),
        ["03-08 09", "03-15 09", "03-23 09", "03-29 12"]
    );
}
