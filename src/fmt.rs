//! Plain-English text for dates and times, and list colors.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use reminders_core::Due;

/// "09:00" on a 24-hour clock, else "9:00 AM".
pub fn time_text(t: NaiveTime, h24: bool) -> String {
    let format = if h24 { "%H:%M" } else { "%-I:%M %p" };
    t.format(format).to_string()
}

/// A time of day as the one-line examples write it.
pub fn example_hour(h24: bool) -> &'static str {
    if h24 { "09:00" } else { "9am" }
}

/// "Today", "Tomorrow", "Yesterday", or "Sat, Dec 26" (with the year when it is not this year).
pub fn day_text(d: NaiveDate, now: NaiveDateTime) -> String {
    let today = now.date();
    if d == today {
        "Today".into()
    } else if d == today + Duration::days(1) {
        "Tomorrow".into()
    } else if d == today - Duration::days(1) {
        "Yesterday".into()
    } else if d.year() == today.year() {
        d.format("%a, %b %-d").to_string()
    } else {
        d.format("%a, %b %-d, %Y").to_string()
    }
}

/// The day and time of a due: "Yesterday, 6:00 PM" (or "Yesterday, 18:00"), "Today".
pub fn due_text(due: Due, now: NaiveDateTime, h24: bool) -> String {
    let day = day_text(due.date(), now);
    match due.time() {
        Some(t) => format!("{day}, {}", time_text(t, h24)),
        None => day,
    }
}

/// "Monday, December 21".
pub fn long_date(d: NaiveDate) -> String {
    d.format("%A, %B %-d").to_string()
}

/// A heading for a day in Scheduled: "Today", "Tomorrow" or "Monday, December 28".
pub fn day_heading(d: NaiveDate, now: NaiveDateTime) -> String {
    let today = now.date();
    if d == today {
        "Today".into()
    } else if d == today + Duration::days(1) {
        "Tomorrow".into()
    } else if d == today - Duration::days(1) {
        "Yesterday".into()
    } else {
        long_date(d)
    }
}

/// "Saturday, Dec 26, 2026".
pub fn detail_date(d: NaiveDate) -> String {
    d.format("%A, %b %-d, %Y").to_string()
}

/// `#rrggbb` as 8-bit channels.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([p(0)?, p(2)?, p(4)?])
}

/// What a list's account cannot hold and so stays here: "Time, repeat and priority stay on this computer".
pub fn kept_here(fields: &[&str]) -> String {
    let joined = match fields {
        [] => return String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    let mut letters = joined.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    let fields = first.unwrap_or_default() + letters.as_str();
    let count = if joined.contains(" and ") { 2 } else { 1 };
    crate::fl!("quick-cannot-store", count = count, fields = fields)
}

/// "1 reminder", "3 reminders".
pub fn count_text(n: usize) -> String {
    if n == 1 {
        "1 reminder".into()
    } else {
        format!("{n} reminders")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 21)
            .unwrap()
            .and_hms_opt(8, 0, 0)
            .unwrap()
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn times() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        for (time, twelve, twenty_four) in [
            (t(9, 0), "9:00 AM", "09:00"),
            (t(0, 5), "12:05 AM", "00:05"),
            (t(12, 30), "12:30 PM", "12:30"),
            (t(20, 0), "8:00 PM", "20:00"),
        ] {
            assert_eq!(time_text(time, false), twelve);
            assert_eq!(time_text(time, true), twenty_four);
        }
    }

    #[test]
    fn days_and_dues() {
        assert_eq!(day_text(date(2026, 12, 21), now()), "Today");
        assert_eq!(day_text(date(2026, 12, 22), now()), "Tomorrow");
        assert_eq!(day_text(date(2026, 12, 20), now()), "Yesterday");
        assert_eq!(day_text(date(2026, 12, 26), now()), "Sat, Dec 26");
        assert_eq!(day_text(date(2027, 1, 2), now()), "Sat, Jan 2, 2027");
        let t = date(2026, 12, 20).and_hms_opt(18, 0, 0).unwrap();
        assert_eq!(
            due_text(Due::DateTime(t), now(), false),
            "Yesterday, 6:00 PM"
        );
        assert_eq!(due_text(Due::DateTime(t), now(), true), "Yesterday, 18:00");
        assert_eq!(
            due_text(Due::Date(date(2026, 12, 21)), now(), true),
            "Today"
        );
    }

    #[test]
    fn headings_and_long_dates() {
        assert_eq!(long_date(date(2026, 12, 21)), "Monday, December 21");
        assert_eq!(
            day_heading(date(2026, 12, 28), now()),
            "Monday, December 28"
        );
        assert_eq!(day_heading(date(2026, 12, 22), now()), "Tomorrow");
        assert_eq!(detail_date(date(2026, 12, 26)), "Saturday, Dec 26, 2026");
    }

    #[test]
    fn colors() {
        assert_eq!(parse_hex("#ff8800"), Some([255, 136, 0]));
        assert_eq!(parse_hex("ff8800"), None);
        assert_eq!(parse_hex("#ff88"), None);
        assert_eq!(parse_hex("#gg8800"), None);
        assert_eq!(parse_hex("#é12345"), None);
    }

    #[test]
    fn what_an_account_cannot_hold_is_named_in_one_line() {
        assert_eq!(kept_here(&["time"]), "Time stays on this computer");
        assert_eq!(
            kept_here(&["time", "priority"]),
            "Time and priority stay on this computer"
        );
        assert_eq!(
            kept_here(&["time", "repeat", "priority"]),
            "Time, repeat and priority stay on this computer"
        );
    }

    #[test]
    fn counts() {
        assert_eq!(count_text(1), "1 reminder");
        assert_eq!(count_text(0), "0 reminders");
    }
}
