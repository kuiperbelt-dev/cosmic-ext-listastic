//! Whether finished copies of a task show that it repeats, for a list whose service repeats tasks without
//! saying so. Only due dates count: when a copy was finished says nothing about its rhythm.

use chrono::{Datelike, NaiveDate};

use crate::model::Task;
use crate::repeat::{Freq, Repeat};
use crate::series::title_key;

/// How many of the latest dates are looked at: older ones may be from before the task changed.
const LATEST: usize = 4;
/// The most weeks a rhythm of weeks spans.
const MOST_WEEKS: i64 = 8;

/// The rhythm of the finished copies of `done` among `tasks`, itself included: those of its list and title.
pub fn rhythm_of(tasks: &[Task], done: &Task) -> Option<Repeat> {
    let title = title_key(&done.title);
    if title.is_empty() {
        return None;
    }
    let days: Vec<NaiveDate> = tasks
        .iter()
        .filter(|t| t.done && t.list == done.list && title_key(&t.title) == title)
        .filter_map(|t| t.due.map(|d| d.date()))
        .collect();
    rhythm(&days)
}

/// The steady rhythm of `due`, dates in any order: every day, every week or few weeks, every month or every
/// year. A date or two left out keeps the rhythm.
pub fn rhythm(due: &[NaiveDate]) -> Option<Repeat> {
    let mut days = due.to_vec();
    days.sort();
    days.dedup();
    let days = &days[days.len().saturating_sub(LATEST)..];
    if days.len() < 2 {
        return None;
    }
    // Months first: the same day of two months can also be a whole number of weeks apart.
    if let Some((months, longest)) = month_gaps(days) {
        match months {
            1 if longest <= 3 => return Some(Repeat::every(Freq::Monthly, 1)),
            12 if longest == 1 => return Some(Repeat::every(Freq::Yearly, 1)),
            _ => {}
        }
    }
    let gaps = days.windows(2).map(|w| (w[1] - w[0]).num_days());
    let (base, longest) = steps(gaps)?;
    // A gap of three days in a daily rhythm is a weekend as likely as two days left out.
    if base == 1 && longest <= 2 {
        return Some(Repeat::every(Freq::Daily, 1));
    }
    let weeks = base / 7;
    (base % 7 == 0 && weeks <= MOST_WEEKS && longest <= 3)
        .then(|| Repeat::every(Freq::Weekly, u32::try_from(weeks).ok().unwrap_or(1)))
}

/// The smallest of `gaps` and how many of it the largest spans; `None` unless every gap is a whole number of
/// the smallest.
fn steps(gaps: impl Iterator<Item = i64> + Clone) -> Option<(i64, i64)> {
    let base = gaps.clone().min()?;
    let most = gaps.clone().max()?;
    let whole = base > 0 && gaps.into_iter().all(|g| g % base == 0);
    whole.then(|| (base, most / base))
}

/// `steps` in months, for dates that all fall on one day of the month, or on its last day where the month is
/// too short for it.
fn month_gaps(days: &[NaiveDate]) -> Option<(i64, i64)> {
    let anchor = days.iter().map(Datelike::day).max()?;
    let on_it = |d: &NaiveDate| {
        let last = d.succ_opt().is_none_or(|next| next.month() != d.month());
        d.day() == anchor || last
    };
    if !days.iter().all(on_it) {
        return None;
    }
    let month = |d: &NaiveDate| i64::from(d.year()) * 12 + i64::from(d.month0());
    steps(days.windows(2).map(|w| month(&w[1]) - month(&w[0])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn of(days: &[(i32, u32, u32)]) -> Option<Repeat> {
        let days: Vec<NaiveDate> = days.iter().map(|&(y, m, d)| day(y, m, d)).collect();
        rhythm(&days)
    }

    fn every(f: Freq, n: u32) -> Option<Repeat> {
        Some(Repeat::every(f, n))
    }

    #[test]
    fn days_and_weeks() {
        assert_eq!(of(&[(2026, 12, 20), (2026, 12, 21)]), every(Freq::Daily, 1));
        assert_eq!(
            of(&[(2026, 12, 20), (2026, 12, 13)]),
            every(Freq::Weekly, 1)
        );
        assert_eq!(of(&[(2026, 12, 6), (2026, 12, 20)]), every(Freq::Weekly, 2));
        assert_eq!(
            of(&[(2026, 11, 1), (2026, 11, 22), (2026, 12, 13)]),
            every(Freq::Weekly, 3)
        );
    }

    #[test]
    fn uneven_dates_are_no_rhythm() {
        assert_eq!(of(&[(2026, 12, 1), (2026, 12, 8), (2026, 12, 13)]), None);
        assert_eq!(of(&[(2026, 12, 1), (2026, 12, 11)]), None);
        assert_eq!(of(&[(2026, 12, 1), (2026, 12, 3)]), None);
        // A weekend is not a missed day.
        assert_eq!(of(&[(2026, 12, 3), (2026, 12, 4), (2026, 12, 7)]), None);
    }

    #[test]
    fn months_and_their_ends() {
        assert_eq!(of(&[(2026, 11, 5), (2026, 12, 5)]), every(Freq::Monthly, 1));
        assert_eq!(
            of(&[(2026, 11, 30), (2026, 12, 31)]),
            every(Freq::Monthly, 1)
        );
        assert_eq!(
            of(&[(2026, 1, 31), (2026, 2, 28), (2026, 3, 31)]),
            every(Freq::Monthly, 1)
        );
        // Four weeks to the day, in other months on other days of the month.
        assert_eq!(of(&[(2026, 1, 7), (2026, 2, 4)]), every(Freq::Weekly, 4));
        // The 28th of February is not the end of a month that goes to the 30th.
        assert_eq!(of(&[(2026, 2, 28), (2026, 4, 30)]), None);
    }

    #[test]
    fn copies_are_of_one_list_and_title() {
        let copy = |uid: &str, list: &str, title: &str, d: u32, done: bool| {
            let mut t = Task::new(title);
            t.uid = uid.into();
            t.list = list.into();
            t.due = Some(crate::model::Due::Date(day(2026, 12, d)));
            t.done = done;
            t
        };
        let just = copy("c", "l", "Water  the plants", 20, true);
        let weekly = vec![
            copy("b", "l", "water the Plants ", 13, true),
            just.clone(),
            copy("open", "l", "Water the plants", 19, false),
            copy("elsewhere", "m", "Water the plants", 19, true),
            copy("other", "l", "Feed the cat", 19, true),
        ];
        assert_eq!(rhythm_of(&weekly, &just), every(Freq::Weekly, 1));
        assert_eq!(rhythm_of(std::slice::from_ref(&just), &just), None);
    }
}
