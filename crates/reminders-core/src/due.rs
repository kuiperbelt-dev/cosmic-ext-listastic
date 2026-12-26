//! What the Due window needs to decide: which reminders it was asked for and when a snooze ends.

use chrono::{DateTime, Duration, NaiveDateTime, NaiveTime, TimeZone, Utc};

use crate::model::Task;
use crate::quick;
use crate::store::{GONE, Result, TaskStore};

/// The (list, UID) pairs after `--show-due`. `None` when there are none or one is missing its partner.
pub fn requested(args: &[String]) -> Option<Vec<(String, String)>> {
    if args.is_empty() || !args.len().is_multiple_of(2) {
        return None;
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for pair in args.chunks(2) {
        let p = (pair[0].clone(), pair[1].clone());
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Some(out)
}

/// The reminders asked for, in the order asked. One that no longer exists is left out.
pub fn pick<'a>(tasks: &'a [Task], wanted: &[(String, String)]) -> Vec<&'a Task> {
    wanted
        .iter()
        .filter_map(|(list, uid)| tasks.iter().find(|t| &t.list == list && &t.uid == uid))
        .collect()
}

/// Completes the reminder as the store holds it now, which can be newer than the one `shown`. One that was
/// deleted, finished or moved to its next date since then is left alone.
pub fn finish(store: &mut dyn TaskStore, shown: &Task, now: DateTime<Utc>) -> Result<()> {
    let Some(mut t) = store
        .tasks(&shown.list)?
        .into_iter()
        .find(|t| t.uid == shown.uid)
    else {
        return Ok(());
    };
    let moved_on =
        shown.repeat.is_some() && t.due.map(|d| d.sort_key()) > shown.due.map(|d| d.sort_key());
    if !t.is_open() || moved_on {
        return Ok(());
    }
    let was = t.clone();
    t.complete(now);
    match store.change(&t, &was) {
        Err(e) if e.0 == GONE => Ok(()),
        r => r,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snooze {
    TenMinutes,
    Hour,
    /// 6 PM today.
    Evening,
    /// 9 AM tomorrow.
    Tomorrow,
    /// A moment the person typed, local time.
    At(NaiveDateTime),
}

const EVENING: u32 = 18;
const MORNING: u32 = 9;

fn hour(h: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, 0, 0).expect("a valid hour")
}

impl Snooze {
    /// The local moment a snooze to a time of day ends; `None` for the ones counted from now.
    fn wall_time(self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        match self {
            Snooze::TenMinutes | Snooze::Hour => None,
            Snooze::Evening => Some(now.date().and_time(hour(EVENING))),
            Snooze::Tomorrow => Some((now.date() + Duration::days(1)).and_time(hour(MORNING))),
            Snooze::At(t) => Some(t),
        }
    }

    /// Whether the choice still lies ahead.
    pub fn offered(self, now: NaiveDateTime) -> bool {
        self.wall_time(now).is_none_or(|t| t > now)
    }

    /// When the reminder returns, in Unix seconds. `now` is the local wall time in `zone` and `now_unix` the
    /// same moment. `None` when the choice is already past.
    pub fn until<Z: TimeZone>(self, now: NaiveDateTime, now_unix: i64, zone: &Z) -> Option<i64> {
        match self {
            Snooze::TenMinutes => Some(now_unix + 10 * 60),
            Snooze::Hour => Some(now_unix + 60 * 60),
            _ => {
                let t = self.wall_time(now).filter(|t| *t > now)?;
                // A time the clocks skip counts as an hour later.
                zone.from_local_datetime(&t)
                    .earliest()
                    .or_else(|| {
                        zone.from_local_datetime(&(t + Duration::hours(1)))
                            .earliest()
                    })
                    .map(|z| z.timestamp())
            }
        }
    }
}

/// What the text typed for "Pick a time" says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    Nothing,
    /// Not a moment, or a moment with something else beside it.
    Unreadable,
    /// A moment that is not ahead.
    Past,
    At(NaiveDateTime),
}

/// Reads "3pm", "friday 9am" or "in 2 hours"; a date alone means 9 AM.
pub fn read_pick(text: &str, now: NaiveDateTime) -> Picked {
    if text.trim().is_empty() {
        return Picked::Nothing;
    }
    let q = quick::parse(text, now);
    let plain = q.title.is_empty()
        && q.repeat.is_none()
        && q.list.is_none()
        && !q.flagged
        && q.priority == crate::model::Priority::None;
    let Some(due) = q.due.filter(|_| plain) else {
        return Picked::Unreadable;
    };
    let t = due
        .date()
        .and_time(due.time().unwrap_or_else(|| hour(MORNING)));
    if t > now { Picked::At(t) } else { Picked::Past }
}

/// The moment the text names, when it is one that can be snoozed to.
pub fn picked_time(text: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    match read_pick(text, now) {
        Picked::At(t) => Some(t),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, NaiveDate};

    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    fn words(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn arguments_come_in_list_and_uid_pairs() {
        assert_eq!(
            requested(&words(&["l1", "a", "l2", "b", "l1", "a"])),
            Some(vec![("l1".into(), "a".into()), ("l2".into(), "b".into())])
        );
        assert_eq!(requested(&words(&[])), None);
        assert_eq!(requested(&words(&["l1"])), None);
        assert_eq!(requested(&words(&["l1", "a", "l2"])), None);
    }

    #[test]
    fn a_reminder_is_picked_by_both_its_list_and_its_uid() {
        let t = |list: &str, uid: &str| {
            let mut t = Task::new(uid);
            t.list = list.into();
            t.uid = uid.into();
            t
        };
        let tasks = [t("l1", "a"), t("l2", "a"), t("l1", "b")];
        let wanted = [
            ("l1".to_string(), "b".to_string()),
            ("l2".to_string(), "a".to_string()),
            ("l2".to_string(), "b".to_string()),
        ];
        let got: Vec<_> = pick(&tasks, &wanted)
            .iter()
            .map(|t| (t.list.as_str(), t.uid.as_str()))
            .collect();
        assert_eq!(got, [("l1", "b"), ("l2", "a")]);
    }

    #[test]
    fn finishing_completes_the_reminder_as_it_is_now() {
        use crate::model::Due;
        use crate::repeat::{Freq, Repeat};
        use crate::store::{Caps, MemoryStore};
        let mut s = MemoryStore::new();
        let list = s.add_list("Home", None, "x", Caps::FULL);
        let mut shown = Task::new("Water plants");
        shown.list = list.clone();
        shown.due = Some(Due::DateTime(at(21, 9, 0)));
        shown.repeat = Some(Repeat::every(Freq::Daily, 1));
        // Its title was changed after the window opened.
        let mut newer = shown.clone();
        newer.title = "Water the ferns".into();
        s.save(&newer).unwrap();
        finish(&mut s, &shown, Utc::now()).unwrap();
        let t = s.tasks(&list).unwrap().remove(0);
        assert_eq!(t.title, "Water the ferns");
        assert_eq!(t.due, Some(Due::DateTime(at(22, 9, 0))));
        // Done elsewhere: a second Done skips no day.
        finish(&mut s, &shown, Utc::now()).unwrap();
        assert_eq!(
            s.tasks(&list).unwrap()[0].due,
            Some(Due::DateTime(at(22, 9, 0)))
        );
        // Finished elsewhere: it keeps the time it was finished at.
        let earlier = Utc::now() - Duration::hours(1);
        let mut once = shown.clone();
        once.uid = "once".into();
        once.repeat = None;
        let mut finished = once.clone();
        finished.complete(earlier);
        s.save(&finished).unwrap();
        finish(&mut s, &once, Utc::now()).unwrap();
        let kept = s
            .tasks(&list)
            .unwrap()
            .into_iter()
            .find(|t| t.uid == "once");
        assert_eq!(kept.unwrap().completed, Some(earlier));
        s.delete(&finished).unwrap();
        // Deleted elsewhere: it does not come back.
        s.delete(&t).unwrap();
        finish(&mut s, &shown, Utc::now()).unwrap();
        assert!(s.tasks(&list).unwrap().is_empty());
    }

    #[test]
    fn each_snooze_ends_when_it_says() {
        // 2026-12-21 08:00 at UTC-5 is 13:00 UTC, Unix 1797858000.
        let zone = FixedOffset::west_opt(5 * 3600).unwrap();
        let (now, unix) = (at(21, 8, 0), 1_797_858_000);
        let until = |s: Snooze| s.until(now, unix, &zone);
        assert_eq!(until(Snooze::TenMinutes), Some(unix + 600));
        assert_eq!(until(Snooze::Hour), Some(unix + 3600));
        // 18:00 the same day is ten hours later; 09:00 the next day is 25 hours later.
        assert_eq!(until(Snooze::Evening), Some(unix + 36_000));
        assert_eq!(until(Snooze::Tomorrow), Some(unix + 90_000));
        assert_eq!(until(Snooze::At(at(21, 8, 30))), Some(unix + 1800));
        assert_eq!(until(Snooze::At(at(21, 7, 0))), None);
    }

    #[test]
    fn this_evening_is_not_offered_once_it_has_passed() {
        assert!(Snooze::Evening.offered(at(21, 17, 59)));
        assert!(!Snooze::Evening.offered(at(21, 18, 0)));
        assert!(Snooze::Tomorrow.offered(at(21, 23, 0)));
        assert!(Snooze::TenMinutes.offered(at(21, 23, 0)));
    }

    #[test]
    fn unreadable_text_and_a_past_time_are_told_apart() {
        let now = at(21, 8, 0);
        assert_eq!(read_pick("  ", now), Picked::Nothing);
        assert_eq!(read_pick("soonish", now), Picked::Unreadable);
        assert_eq!(read_pick("3pm !!!", now), Picked::Unreadable);
        assert_eq!(read_pick("today 7am", now), Picked::Past);
        assert_eq!(read_pick("3pm", now), Picked::At(at(21, 15, 0)));
    }

    #[test]
    fn a_picked_time_is_a_time_and_nothing_else() {
        let now = at(21, 8, 0);
        assert_eq!(picked_time("3pm", now), Some(at(21, 15, 0)));
        assert_eq!(picked_time("tomorrow 9:30am", now), Some(at(22, 9, 30)));
        assert_eq!(picked_time("dec 24", now), Some(at(24, 9, 0)));
        assert_eq!(picked_time("in 2 hours", now), Some(at(21, 10, 0)));
        for bad in ["", "soon", "lunch 3pm", "3pm !!", "today 7am"] {
            assert_eq!(picked_time(bad, now), None, "{bad:?}");
        }
    }
}
