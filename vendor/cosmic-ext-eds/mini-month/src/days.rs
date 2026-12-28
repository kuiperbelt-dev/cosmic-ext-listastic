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
