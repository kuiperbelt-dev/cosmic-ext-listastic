use chrono::NaiveDate;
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
fn what_few_words_cannot_say_is_custom() {
    for rule in [
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        "FREQ=MONTHLY;BYDAY=-2TH",
        "FREQ=MONTHLY;BYMONTHDAY=1,15",
        "FREQ=YEARLY;BYDAY=2SU;BYMONTH=5",
        "FREQ=DAILY;INTERVAL=2;BYDAY=MO",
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
