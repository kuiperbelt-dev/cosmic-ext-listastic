use Weekday::{Fri, Mon, Thu, Tue, Wed};
use chrono::{NaiveDate, Weekday};
use chrono_tz::America::New_York;

use super::*;

fn day(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, month, day).expect("a date")
}

/// A rule of a series starting on Thursday, March 11, 2027: the second Thursday of the month.
fn thursday(rule: &str) -> Meaning {
    read(rule, day(3, 11), New_York)
}

fn forever(shape: Shape) -> Meaning {
    Meaning {
        shape,
        end: End::Never,
    }
}

#[test]
fn rules_that_mean_a_plain_row_select_it() {
    let rows = [
        // Google
        ("FREQ=WEEKLY;BYDAY=TH", Plain::Weekly),
        ("FREQ=WEEKLY;WKST=SU;BYDAY=TH", Plain::Weekly),
        // Outlook
        ("FREQ=WEEKLY;INTERVAL=1;BYDAY=TH;WKST=SU", Plain::Weekly),
        ("FREQ=MONTHLY;BYMONTHDAY=11", Plain::Monthly),
        ("FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=11", Plain::Yearly),
        (
            "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;INTERVAL=1;WKST=SU",
            Plain::Weekdays,
        ),
        // Apple
        ("FREQ=YEARLY;INTERVAL=1", Plain::Yearly),
        ("FREQ=DAILY;INTERVAL=1", Plain::Daily),
        // Nextcloud
        ("FREQ=WEEKLY;BYDAY=FR,TH,WE,TU,MO", Plain::Weekdays),
        ("FREQ=MONTHLY;INTERVAL=1;BYMONTHDAY=11", Plain::Monthly),
        // Evolution
        ("FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR", Plain::Weekdays),
        ("freq=weekly;byday=th", Plain::Weekly),
        ("FREQ=WEEKLY;BYDAY=SU,MO,TU,WE,TH,FR,SA", Plain::Daily),
        ("FREQ=YEARLY;BYMONTH=3", Plain::Yearly),
    ];
    for (rule, row) in rows {
        assert_eq!(thursday(rule).plain(day(3, 11)), Some(row), "{rule}");
    }
}

#[test]
fn other_rules_are_read_by_their_parts() {
    let shapes = [
        ("FREQ=WEEKLY;BYDAY=WE,MO", Shape::Weeks(1, vec![Mon, Wed])),
        ("FREQ=WEEKLY;BYDAY=TU", Shape::Weeks(1, vec![Tue])),
        ("FREQ=WEEKLY;INTERVAL=2", Shape::Weeks(2, vec![Thu])),
        (
            "FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=TH",
            Shape::Weeks(2, vec![Thu]),
        ),
        (
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TU,WE,TH,FR",
            Shape::Weeks(2, vec![Mon, Tue, Wed, Thu, Fri]),
        ),
        ("FREQ=DAILY;INTERVAL=3", Shape::Days(3)),
        ("FREQ=MONTHLY;BYDAY=2TU", Shape::MonthWeekday(1, 2, Tue)),
        (
            "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=2",
            Shape::MonthWeekday(1, 2, Tue),
        ),
        ("FREQ=MONTHLY;BYDAY=+2TU", Shape::MonthWeekday(1, 2, Tue)),
        (
            "FREQ=MONTHLY;BYDAY=-1FR;INTERVAL=3",
            Shape::MonthWeekday(3, -1, Fri),
        ),
        ("FREQ=MONTHLY;BYMONTHDAY=15", Shape::MonthDay(1, 15)),
        ("FREQ=MONTHLY;BYMONTHDAY=-1", Shape::MonthDay(1, -1)),
        ("FREQ=MONTHLY;INTERVAL=2", Shape::Months(2)),
        ("FREQ=YEARLY;INTERVAL=4", Shape::Years(4)),
    ];
    for (rule, shape) in shapes {
        assert_eq!(thursday(rule), forever(shape), "{rule}");
        assert_eq!(thursday(rule).plain(day(3, 11)), None, "{rule}");
    }
}

#[test]
fn what_few_words_cannot_say_is_custom() {
    for rule in [
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        "FREQ=MONTHLY;BYDAY=TH",
        "FREQ=MONTHLY;BYDAY=-2TH",
        "FREQ=MONTHLY;BYMONTHDAY=1,15",
        "FREQ=MONTHLY;BYMONTHDAY=-2",
        "FREQ=YEARLY;BYDAY=2SU;BYMONTH=5",
        "FREQ=YEARLY;BYMONTH=4",
        "FREQ=YEARLY;BYMONTHDAY=11",
        "FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=12",
        "FREQ=WEEKLY;BYHOUR=9",
        "FREQ=HOURLY",
        "FREQ=DAILY;INTERVAL=2;BYDAY=MO",
        "FREQ=DAILY;COUNT=2;UNTIL=20270401",
        "FREQ=DAILY;COUNT=soon",
        "FREQ=DAILY;INTERVAL=0",
        "FREQ=WEEKLY;BYDAY=XX",
    ] {
        assert_eq!(thursday(rule), forever(Shape::Custom), "{rule}");
    }
}

#[test]
fn the_end_is_a_count_or_the_last_day_in_the_events_zone() {
    assert_eq!(thursday("FREQ=DAILY;COUNT=10").end, End::Times(10));
    assert_eq!(thursday("FREQ=DAILY;COUNT=10").plain(day(3, 11)), None);
    // Google writes the end of the last day as UTC: 04:59 on the 8th is still the 7th in New York.
    assert_eq!(
        thursday("FREQ=WEEKLY;UNTIL=20270408T035959Z;BYDAY=TH").end,
        End::Until(day(4, 7))
    );
    assert_eq!(
        thursday("FREQ=WEEKLY;UNTIL=20270407").end,
        End::Until(day(4, 7))
    );
    assert_eq!(
        thursday("FREQ=WEEKLY;UNTIL=20270407T235959").end,
        End::Until(day(4, 7))
    );
}
