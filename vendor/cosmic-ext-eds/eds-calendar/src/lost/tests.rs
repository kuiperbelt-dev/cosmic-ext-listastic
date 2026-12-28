//! Dates are of 2026, where January 7 is a Wednesday.

use chrono::Duration;
use chrono_tz::America::New_York;

use super::*;
use crate::write::Repeat;

fn series(extra: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Gym\r\nDTSTART;TZID=America/New_York:20260107T090000\r\n\
         DTEND;TZID=America/New_York:20260107T100000\r\nRRULE:FREQ=WEEKLY\r\nEND:VEVENT\r\n{extra}"
    )
}

fn changed(day: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Gym\r\nRECURRENCE-ID;TZID=America/New_York:{day}T090000\r\n\
         DTSTART;TZID=America/New_York:{day}T120000\r\nDTEND;TZID=America/New_York:{day}T130000\r\n\
         END:VEVENT\r\n"
    )
}

fn asked(stored: &str, day: NaiveDate, scope: Scope, rule: &str) -> Lost {
    let mut occurrence = parse_events(stored, New_York).remove(0);
    occurrence.start = day.and_hms_opt(9, 0, 0).unwrap();
    occurrence.rrule = None;
    occurrence.repeats = true;
    let draft = Draft {
        summary: "Gym".into(),
        location: String::new(),
        description: String::new(),
        all_day: false,
        start: occurrence.start,
        end: occurrence.start + Duration::hours(1),
        zone: New_York,
        repeat: Repeat::Other(rule.into()),
        alarms: None,
    };
    lost(stored, &occurrence, scope, &draft)
}

fn date(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

#[test]
fn changed_days_the_new_rule_does_not_have_are_counted() {
    let stored = series(&(changed("20260121") + &changed("20260128") + &changed("20260304")));
    // Every second week from January 7 has January 21 and March 4, and not January 28.
    let out = asked(&stored, date(1, 7), Scope::All, "FREQ=WEEKLY;INTERVAL=2");
    assert_eq!(out.changed, 1);
    // Thursdays have none of them.
    let out = asked(&stored, date(1, 7), Scope::All, "FREQ=WEEKLY;BYDAY=TH");
    assert_eq!(out.changed, 3);
    // From January 28 on, the one before stays with the old series.
    let out = asked(
        &stored,
        date(1, 28),
        Scope::Following,
        "FREQ=WEEKLY;BYDAY=WE;COUNT=2",
    );
    assert_eq!(out.changed, 1);
}
