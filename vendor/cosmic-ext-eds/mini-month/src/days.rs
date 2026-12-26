//! The days a small month shows, how the keys move among them, and which are shaded.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};

/// The six weeks drawn for the month of `shown`: from the week that holds its first day.
pub fn weeks(shown: NaiveDate, week_start: Weekday) -> [[NaiveDate; 7]; 6] {
    let first = shown.with_day(1).expect("day 1 exists");
    let back = (7 + first.weekday().num_days_from_monday() - week_start.num_days_from_monday()) % 7;
    let top = first - Duration::days(back.into());
    std::array::from_fn(|w| std::array::from_fn(|d| top + Duration::days((w * 7 + d) as i64)))
}

/// The same day `n` months later (earlier when negative), or the month's last day when it is shorter.
pub fn months_later(day: NaiveDate, n: i32) -> NaiveDate {
    let months = chrono::Months::new(n.unsigned_abs());
    let moved = if n < 0 {
        day.checked_sub_months(months)
    } else {
        day.checked_add_months(months)
    };
    moved.unwrap_or(day)
}

/// What a key asks of the month.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Left,
    Right,
    Up,
    Down,
    PreviousMonth,
    NextMonth,
    Today,
    Choose,
}

impl Action {
    /// The action of a key; None for a key the month leaves to others.
    pub fn of(key: &Key, modifiers: Modifiers) -> Option<Action> {
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        Some(match key.as_ref() {
            Key::Named(Named::ArrowLeft) => Action::Left,
            Key::Named(Named::ArrowRight) => Action::Right,
            Key::Named(Named::ArrowUp) => Action::Up,
            Key::Named(Named::ArrowDown) => Action::Down,
            Key::Named(Named::PageUp) => Action::PreviousMonth,
            Key::Named(Named::PageDown) => Action::NextMonth,
            Key::Named(Named::Home) => Action::Today,
            Key::Named(Named::Enter) => Action::Choose,
            Key::Character(c) if c.eq_ignore_ascii_case("t") => Action::Today,
            _ => return None,
        })
    }

    /// Where the key cursor goes from `day`. `Choose` stays.
    pub fn moved(self, day: NaiveDate, today: NaiveDate) -> NaiveDate {
        match self {
            Action::Left => day - Duration::days(1),
            Action::Right => day + Duration::days(1),
            Action::Up => day - Duration::days(7),
            Action::Down => day + Duration::days(7),
            Action::PreviousMonth => months_later(day, -1),
            Action::NextMonth => months_later(day, 1),
            Action::Today => today,
            Action::Choose => day,
        }
    }
}

/// How a day in the shaded range is drawn: which sides of its shading are rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shade {
    pub round_left: bool,
    pub round_right: bool,
}

/// The shading of `day`, the `column`th of its week (0 to 6). A range of one day is not shaded.
pub fn shade(
    day: NaiveDate,
    column: usize,
    range: Option<(NaiveDate, NaiveDate)>,
) -> Option<Shade> {
    let (first, last) = range?;
    (first < last && first <= day && day <= last).then(|| Shade {
        round_left: day == first || column == 0,
        round_right: day == last || column == 6,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn six_weeks_from_the_week_of_the_first() {
        // 1 March 2027 is a Monday.
        let sunday = weeks(d(2027, 3, 17), Weekday::Sun);
        assert_eq!(sunday[0][0], d(2027, 2, 28));
        assert_eq!(sunday[0][1], d(2027, 3, 1));
        assert_eq!(sunday[5][6], d(2027, 4, 10));
        let monday = weeks(d(2027, 3, 17), Weekday::Mon);
        assert_eq!(
            (monday[0][0], monday[5][6]),
            (d(2027, 3, 1), d(2027, 4, 11))
        );
        let saturday = weeks(d(2027, 3, 1), Weekday::Sat);
        assert_eq!(saturday[0][0], d(2027, 2, 27));
        // A month that fits in four weeks still has six.
        assert_eq!(weeks(d(2027, 2, 1), Weekday::Mon)[5][6], d(2027, 3, 14));
    }

    #[test]
    fn a_month_later_keeps_the_day_or_takes_the_last() {
        assert_eq!(months_later(d(2027, 3, 10), 1), d(2027, 4, 10));
        assert_eq!(months_later(d(2027, 1, 31), 1), d(2027, 2, 28));
        assert_eq!(months_later(d(2027, 3, 31), -1), d(2027, 2, 28));
        assert_eq!(months_later(d(2027, 1, 15), -1), d(2026, 12, 15));
    }

    #[test]
    fn the_keys_move_by_day_week_and_month() {
        let from = d(2027, 3, 10);
        let today = d(2027, 5, 2);
        let at = |named| {
            Action::of(&Key::Named(named), Modifiers::empty()).map(|a| a.moved(from, today))
        };
        assert_eq!(at(Named::ArrowLeft), Some(d(2027, 3, 9)));
        assert_eq!(at(Named::ArrowRight), Some(d(2027, 3, 11)));
        assert_eq!(at(Named::ArrowUp), Some(d(2027, 3, 3)));
        assert_eq!(at(Named::ArrowDown), Some(d(2027, 3, 17)));
        assert_eq!(at(Named::PageUp), Some(d(2027, 2, 10)));
        assert_eq!(at(Named::PageDown), Some(d(2027, 4, 10)));
        assert_eq!(at(Named::Home), Some(today));
        let t = Action::of(&Key::Character("t".into()), Modifiers::empty());
        assert_eq!(t, Some(Action::Today));
        let enter = Action::of(&Key::Named(Named::Enter), Modifiers::empty());
        assert_eq!(enter, Some(Action::Choose));
    }

    #[test]
    fn other_keys_and_chords_are_left_alone() {
        let none = Modifiers::empty();
        assert_eq!(Action::of(&Key::Named(Named::Escape), none), None);
        assert_eq!(Action::of(&Key::Named(Named::Tab), none), None);
        assert_eq!(Action::of(&Key::Character("a".into()), none), None);
        assert_eq!(Action::of(&Key::Named(Named::Enter), Modifiers::CTRL), None);
        assert_eq!(
            Action::of(&Key::Named(Named::ArrowUp), Modifiers::ALT),
            None
        );
    }

    #[test]
    fn a_range_of_days_is_shaded_and_rounded_at_its_ends_and_the_row_edges() {
        let range = Some((d(2027, 3, 30), d(2027, 4, 6)));
        let s = |day, column| shade(day, column, range).map(|s| (s.round_left, s.round_right));
        assert_eq!(s(d(2027, 3, 29), 1), None);
        assert_eq!(s(d(2027, 3, 30), 2), Some((true, false)));
        assert_eq!(s(d(2027, 4, 1), 4), Some((false, false)));
        assert_eq!(s(d(2027, 4, 3), 6), Some((false, true)));
        assert_eq!(s(d(2027, 4, 4), 0), Some((true, false)));
        assert_eq!(s(d(2027, 4, 6), 2), Some((false, true)));
        assert_eq!(s(d(2027, 4, 7), 3), None);
    }

    #[test]
    fn one_day_or_a_backwards_range_is_not_shaded() {
        let day = d(2027, 3, 10);
        assert_eq!(shade(day, 3, Some((day, day))), None);
        assert_eq!(shade(day, 3, Some((d(2027, 3, 11), d(2027, 3, 9)))), None);
        assert_eq!(shade(day, 3, None), None);
    }
}
