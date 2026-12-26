//! The days a series has after it moved, and the ones its skipped and changed days fall on. March 1 2027 is a
//! Monday; the second Thursdays are Mar 11, Apr 8, May 13, Jun 10 and Jul 8, the first Wednesdays Mar 3, Apr 7,
//! May 5, Jun 2, Jul 7 and Aug 4.

use chrono::{Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::America::New_York;

use crate::ical::{Event, parse_events};
use crate::series::after_cut;
use crate::split::{split, truncate};
use crate::steps::after_edit;
use crate::write::{Draft, Edit, Repeat, Scope, follow_date, patched};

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

fn extra(day: &str) -> String {
    format!("RDATE;TZID=America/New_York:{day}T090000\r\n")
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
fn a_monthly_series_keeps_its_last_day_when_months_move_by_different_distances() {
    // March 10 is a second Wednesday, and so is April 14, six days after the last one.
    let stored = series(
        "20270311",
        "FREQ=MONTHLY;BYDAY=2TH;UNTIL=20270408T130000Z",
        "",
    );
    assert_eq!(
        all(&stored, "2027-03-11 09:00", "2027-03-10 09:00"),
        ["03-10 09", "04-14 09"]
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
fn a_day_counted_from_the_months_end_follows_into_the_next_month() {
    let day = |m, d| NaiveDate::from_ymd_opt(2027, m, d).unwrap();
    let last = "FREQ=MONTHLY;BYMONTHDAY=-1";
    assert_eq!(
        follow_date(last, day(3, 31), day(4, 1)),
        "FREQ=MONTHLY;BYMONTHDAY=1"
    );
    // The 30th of March is not the last day: the rule says something else.
    assert_eq!(follow_date(last, day(3, 30), day(3, 29)), last);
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

#[test]
fn the_first_day_of_a_week_is_named_only_where_it_counts() {
    let day = |d| NaiveDate::from_ymd_opt(2027, 3, d).unwrap();
    for (rule, moved) in [
        (
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,SU",
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,MO;WKST=TU",
        ),
        (
            "FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=MO,SA",
            "FREQ=WEEKLY;INTERVAL=2;WKST=MO;BYDAY=TU,SU",
        ),
        // No day crosses into another week.
        (
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE",
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH",
        ),
        ("FREQ=WEEKLY;BYDAY=MO,SU", "FREQ=WEEKLY;BYDAY=TU,MO"),
    ] {
        assert_eq!(follow_date(rule, day(8), day(9)), moved);
    }
}

#[test]
fn a_changed_day_on_an_extra_date_stays_when_time_and_rule_change_together() {
    let stored = series("20270310", "FREQ=WEEKLY", &extra("20270313")) + &noon("20270313");
    let rule = Some("FREQ=WEEKLY;UNTIL=20270320T035959Z");
    let new = moved(
        &stored,
        Scope::All,
        "2027-03-10 09:00",
        "2027-03-10 10:00",
        rule,
    );
    assert_eq!(starts(&new), ["03-10 10", "03-13 13", "03-17 10"]);
}

#[test]
fn this_and_following_from_an_extra_date_keeps_the_rhythm() {
    // Every second Wednesday, and Saturday March 13.
    let rule = "FREQ=WEEKLY;INTERVAL=2;UNTIL=20270408T130000Z";
    let dates = extra("20270313") + &extra("20270403");
    let stored = series("20270303", rule, &dates);
    assert_eq!(
        starts(&stored),
        ["03-03 09", "03-13 09", "03-17 09", "03-31 09", "04-03 09"]
    );
    let new = following(&stored, "2027-03-13 09:00", "2027-03-13 10:00");
    assert_eq!(
        new,
        ["03-03 09", "03-13 10", "03-17 10", "03-31 10", "04-03 10"]
    );
}

#[test]
fn an_extra_date_after_the_end_of_the_rule_brings_no_days_back() {
    let rule = "FREQ=WEEKLY;UNTIL=20270311T140000Z";
    let dates = extra("20270327") + &extra("20270403");
    let stored = series("20270303", rule, &dates) + &noon("20270403");
    assert_eq!(
        starts(&stored),
        ["03-03 09", "03-10 09", "03-27 09", "04-03 12"]
    );
    let day = shown(&stored).remove(2);
    let cut = truncate(&stored, &day).unwrap().unwrap();
    assert_eq!(starts(&cut.old), ["03-03 09", "03-10 09"]);
    assert_eq!(
        following(&stored, "2027-03-27 09:00", "2027-03-27 10:00"),
        ["03-03 09", "03-10 09", "03-27 10", "04-03 13"]
    );
}

#[test]
fn a_cut_that_leaves_no_day_before_it_is_none() {
    let stored = series("20270308", "FREQ=DAILY;COUNT=4", &skipped("20270308"));
    let rule = stored.replace("COUNT=4", "UNTIL=20270311T140000Z");
    let days = shown(&rule);
    assert_eq!(truncate(&rule, &days[0]), Ok(None));
    assert!(truncate(&rule, &days[1]).unwrap().is_some());
    assert_eq!(
        following(&rule, "2027-03-09 09:00", "2027-03-09 10:00"),
        ["03-09 10", "03-10 10", "03-11 10"]
    );
    // A changed day before the cut is one that stays.
    let changed = rule.replace(&skipped("20270308"), "") + &noon("20270308");
    let day = shown(&changed)
        .into_iter()
        .find(|e| e.start == at("2027-03-09 09:00"))
        .unwrap();
    assert!(truncate(&changed, &day).unwrap().is_some());
    // One that was called off is not.
    let off = changed.replace(
        "DTSTART;TZID=America/New_York:20270308T12",
        "STATUS:CANCELLED\r\nDTSTART;TZID=America/New_York:20270308T12",
    );
    assert_ne!(off, changed);
    assert_eq!(truncate(&off, &day), Ok(None));
}

#[test]
fn later_changed_days_follow_the_series_texts_after_a_split() {
    let texts = "LOCATION:Hall\r\nDTSTART;TZID=America/New_York:20270312T12";
    let same = noon("20270312").replace("DTSTART;TZID=America/New_York:20270312T12", texts);
    let own = noon("20270313").replace("Gym", "Dentist");
    let stored = series(
        "20270308",
        "FREQ=DAILY;UNTIL=20270314T130000Z",
        "LOCATION:Hall\r\n",
    ) + &same
        + &own;
    let occurrence = shown(&stored).remove(2);
    let start = occurrence.start + Duration::zero();
    let draft = Draft {
        summary: "Swim".into(),
        location: "Pool".into(),
        description: "Towel".into(),
        all_day: false,
        start,
        end: start + occurrence.duration,
        zone: New_York,
        repeat: Repeat::Unchanged,
        alarms: None,
    };
    let parts = split(&stored, &occurrence, &draft, "new", Utc::now());
    let days = shown(&parts.unwrap().unwrap().moved.concat());
    let texts: Vec<_> = days
        .iter()
        .map(|e| [&*e.summary, &*e.location, &*e.description])
        .collect();
    assert_eq!(texts, [["Swim", "Pool", "Towel"], ["Dentist", "", "Towel"]]);
}

#[test]
fn a_rule_stays_as_it_is_when_its_day_does() {
    // The fifth Fridays of 2027 are Jan 29, Apr 30, Jul 30 and Oct 29.
    let fifth = series(
        "20270129",
        "FREQ=MONTHLY;BYDAY=5FR;UNTIL=20270820T000000Z",
        "",
    );
    let days = ["01-29 10", "04-30 10", "07-30 10"];
    assert_eq!(all(&fifth, "2027-01-29 09:00", "2027-01-29 10:00"), days);
    let days = ["01-29 09", "04-30 10", "07-30 10"];
    let new = following(&fifth, "2027-04-30 09:00", "2027-04-30 10:00");
    assert_eq!(new, days);
}

#[test]
fn the_last_weekday_of_a_month_becomes_the_first_of_the_next() {
    let last = series(
        "20270326",
        "FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20270701T000000Z",
        "",
    );
    let days = ["03-26 09", "04-30 09", "05-28 09", "06-25 09"];
    assert_eq!(starts(&last), days);
    let days = ["04-03 09", "05-01 09", "06-05 09", "07-03 09"];
    assert_eq!(all(&last, "2027-04-30 09:00", "2027-05-01 09:00"), days);
}

#[test]
fn a_new_rule_starts_at_the_chosen_day_when_the_ones_before_are_skipped() {
    let stored = series(
        "20270308",
        "FREQ=WEEKLY;BYDAY=MO;UNTIL=20270501T000000Z",
        &(skipped("20270308") + &extra("20270310") + &skipped("20270310")),
    );
    let new = |rule| {
        let day = "2027-03-15 09:00";
        moved(&stored, Scope::Following, day, day, Some(rule))
    };
    assert_eq!(
        starts(&new("FREQ=DAILY;COUNT=3")),
        ["03-15 09", "03-16 09", "03-17 09"]
    );
    assert_eq!(starts(&new("FREQ=DAILY"))[0], "03-15 09");
    // Fifth Fridays become last Thursdays, which are there in every month.
    let rule = "FREQ=MONTHLY;BYDAY=5FR;UNTIL=20270801T000000Z";
    let stored = series("20270129", rule, &skipped("20270129"));
    assert_eq!(
        following(&stored, "2027-04-30 09:00", "2027-04-29 09:00"),
        ["04-29 09", "05-27 09", "06-24 09", "07-29 09"]
    );
}

#[test]
fn extra_dates_after_the_end_of_the_rule_move_by_one_distance() {
    // Second Mondays until March.
    let rule = "FREQ=MONTHLY;BYDAY=2MO;UNTIL=20270315T000000Z";
    let stored = series("20270111", rule, &(extra("20270420") + &extra("20270518")));
    assert_eq!(
        following(&stored, "2027-04-20 09:00", "2027-04-21 09:00"),
        ["01-11 09", "02-08 09", "03-08 09", "04-21 09", "05-19 09"]
    );
}

#[test]
fn no_extra_date_is_left_before_the_start_of_a_series() {
    // Every fourth Wednesday, with three Saturdays before the second one: one of them at noon, one skipped.
    let rule = "FREQ=WEEKLY;INTERVAL=4;UNTIL=20270601T000000Z";
    let dates = ["20270313", "20270320", "20270327"].map(extra).concat();
    let stored = series("20270303", rule, &(dates + &skipped("20270327"))) + &noon("20270320");
    let new = moved(
        &stored,
        Scope::Following,
        "2027-03-13 09:00",
        "2027-03-13 10:00",
        None,
    );
    let days = [
        "03-03 09", "03-13 10", "03-20 13", "03-31 10", "04-28 10", "05-26 10",
    ];
    assert_eq!(starts(&new), days);
    for one in parse_events(&new, New_York) {
        assert!(one.rdates.iter().all(|at| *at > one.start), "{one:?}");
    }
    let first = "\r\nRECURRENCE-ID;TZID=America/New_York:20270313T090000\r\n";
    assert_eq!(new.matches(first).count(), 1);
}
