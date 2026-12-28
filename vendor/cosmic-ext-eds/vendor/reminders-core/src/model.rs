//! The task model. Times are floating local time: a due time means the same wall clock wherever the computer is.

use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};

use crate::ical::{self, Component, Prop};
use crate::repeat::{Repeat, Step};
use crate::series::{self, Followed};

/// Present once the person has set Notify to None.
const NOTIFY_OFF: &str = "X-COSMIC-LISTASTIC-NOTIFY-OFF";

/// The [`Task::notify`] of a date with no time that alerts at 9:00 on the day itself.
pub const ON_THE_DAY: i32 = -9 * 60;
/// And the one that alerts at 9:00 the day before.
pub const DAY_BEFORE: i32 = 15 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    Date(NaiveDate),
    DateTime(NaiveDateTime),
}

impl Due {
    pub fn date(self) -> NaiveDate {
        match self {
            Due::Date(d) => d,
            Due::DateTime(t) => t.date(),
        }
    }

    pub fn time(self) -> Option<NaiveTime> {
        match self {
            Due::Date(_) => None,
            Due::DateTime(t) => Some(t.time()),
        }
    }

    /// The same due on another day, with the time of day kept.
    pub fn with_date(self, d: NaiveDate) -> Due {
        match self {
            Due::Date(_) => Due::Date(d),
            Due::DateTime(t) => Due::DateTime(d.and_time(t.time())),
        }
    }

    /// A date counts from its first moment, so sorting puts a date before the times of that day.
    pub fn sort_key(self) -> NaiveDateTime {
        match self {
            Due::Date(d) => d.and_time(NaiveTime::MIN),
            Due::DateTime(t) => t,
        }
    }

    /// Whether the due has passed. A date is overdue only after its day.
    pub fn is_overdue(self, now: NaiveDateTime) -> bool {
        match self {
            Due::Date(d) => d < now.date(),
            Due::DateTime(t) => t < now,
        }
    }
}

/// The STATUS of a task as its file says. `Completed` goes with `Task::done`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    NeedsAction,
    InProcess,
    Completed,
    Cancelled,
}

impl Status {
    pub fn from_ical(s: &str) -> Option<Status> {
        match s.trim().to_ascii_uppercase().as_str() {
            "NEEDS-ACTION" => Some(Status::NeedsAction),
            "IN-PROCESS" => Some(Status::InProcess),
            "COMPLETED" => Some(Status::Completed),
            "CANCELLED" => Some(Status::Cancelled),
            _ => None,
        }
    }

    pub fn to_ical(self) -> &'static str {
        match self {
            Status::NeedsAction => "NEEDS-ACTION",
            Status::InProcess => "IN-PROCESS",
            Status::Completed => "COMPLETED",
            Status::Cancelled => "CANCELLED",
        }
    }
}

/// The zone a due time was written in. The task's `due` is that time converted to local time for display;
/// while `due` still equals `local`, the file gets `value` and `tzid` back unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueZone {
    /// The TZID parameter; "UTC" for a time written with a `Z`.
    pub tzid: String,
    /// The time as written, in that zone.
    pub value: NaiveDateTime,
    /// The same moment in local time, as shown.
    pub local: NaiveDateTime,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    #[default]
    None,
    Low,
    Medium,
    High,
}

impl Priority {
    /// The PRIORITY value written: high 1, medium 5, low 9, none no property.
    pub fn to_ical(self) -> Option<u8> {
        match self {
            Priority::None => None,
            Priority::Low => Some(9),
            Priority::Medium => Some(5),
            Priority::High => Some(1),
        }
    }

    /// RFC 5545: 1 to 4 high, 5 medium, 6 to 9 low, 0 undefined.
    pub fn from_ical(n: u8) -> Priority {
        match n {
            1..=4 => Priority::High,
            5 => Priority::Medium,
            6..=9 => Priority::Low,
            _ => Priority::None,
        }
    }

    /// "!", "!!", "!!!" or empty.
    pub fn marks(self) -> &'static str {
        match self {
            Priority::None => "",
            Priority::Low => "!",
            Priority::Medium => "!!",
            Priority::High => "!!!",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub uid: String,
    /// The list that holds the task. Set by the store; not part of the file.
    pub list: String,
    pub title: String,
    pub notes: String,
    pub done: bool,
    /// The file's STATUS. Only changed by checking the task off or reopening it.
    pub status: Status,
    /// PERCENT-COMPLETE as read; written back while the task is open.
    pub percent: Option<u8>,
    pub completed: Option<DateTime<Utc>>,
    pub due: Option<Due>,
    pub due_zone: Option<DueZone>,
    pub repeat: Option<Repeat>,
    /// Minutes before the due time to notify; 0 is at the due time. A date with no time counts from its
    /// midnight, so there [`ON_THE_DAY`] is a morning after it.
    pub notify: Option<i32>,
    /// The alarm component `notify` was read from, written back with only its trigger changed.
    pub alarm: Option<Component>,
    pub priority: Priority,
    pub flagged: bool,
    pub section: Option<String>,
    /// The UID of the parent task.
    pub parent: Option<String>,
    pub order: Option<i64>,
    pub tags: Vec<String>,
    pub collapsed: bool,
    pub created: Option<DateTime<Utc>>,
    pub modified: Option<DateTime<Utc>>,
    /// Properties and components of the file this program does not use, written back unchanged.
    pub extra_props: Vec<Prop>,
    pub extra_children: Vec<Component>,
    /// DTSTART is the due time, so it is written from it.
    pub starts_at_due: bool,
    /// The PRIORITY number as read, when it is not the one this program writes; it is written back while it
    /// still means `priority`.
    pub priority_read: Option<u8>,
    /// Set while `repeat` comes from a followed series, not from the task itself. Not part of the file.
    pub followed: Option<Followed>,
}

impl Task {
    /// The day the repeat rule is read from, and the zone its days are in: the zone the due time was
    /// written in, else `here`. `None` without a due date.
    pub fn series_start(&self, here: chrono_tz::Tz) -> Option<(NaiveDate, chrono_tz::Tz)> {
        let due = self.due?;
        let written = self
            .due_zone
            .as_ref()
            .filter(|z| due == Due::DateTime(z.local));
        Some(match written {
            Some(z) => (z.value.date(), z.tzid.parse().unwrap_or(here)),
            None => (due.date(), here),
        })
    }

    pub fn new(title: &str) -> Task {
        Task {
            uid: new_uid(),
            list: String::new(),
            title: title.to_string(),
            notes: String::new(),
            done: false,
            status: Status::NeedsAction,
            percent: None,
            completed: None,
            due: None,
            due_zone: None,
            repeat: None,
            notify: None,
            alarm: None,
            priority: Priority::None,
            flagged: false,
            section: None,
            parent: None,
            order: None,
            tags: Vec::new(),
            collapsed: false,
            created: None,
            modified: None,
            extra_props: Vec::new(),
            extra_children: Vec::new(),
            starts_at_due: false,
            priority_read: None,
            followed: None,
        }
    }

    /// Sets the due date. A reminder that gains a time starts notifying at it, unless its alert was turned off
    /// by hand; a list that keeps no notify time has it kept on this computer. One that loses its time stops
    /// notifying "at due time", which would be midnight.
    pub fn set_due(&mut self, due: Option<Due>) {
        let timed = |d: Option<Due>| d.is_some_and(|d| d.time().is_some());
        let (had, has) = (timed(self.due), timed(due));
        if self.due != due {
            // The day of the month a repeat returns to is the new one.
            ical::set_anchor_day(&mut self.extra_props, None);
            if ical::start_misfits(&self.extra_props, due) {
                self.extra_props.retain(|p| p.name != "DTSTART");
                self.starts_at_due = true;
            }
        }
        self.due = due;
        // The two morning alerts of a date become the matching ones of a time.
        if !had && has && self.notify == Some(ON_THE_DAY) {
            self.notify = Some(0);
        } else if !had && has && self.notify == Some(DAY_BEFORE) {
            self.notify = Some(1440);
        } else if !had && has && self.notify.is_none() && !self.notify_turned_off() {
            self.notify = Some(0);
        } else if had && !has && self.notify == Some(0) {
            self.notify = None;
        }
    }

    /// The person's own choice of notify time; `None` stays until they choose another.
    pub fn choose_notify(&mut self, minutes: Option<i32>) {
        self.notify = minutes;
        self.extra_props.retain(|p| p.name != NOTIFY_OFF);
        if minutes.is_none() {
            self.extra_props.push(Prop::new(NOTIFY_OFF, "TRUE"));
        }
    }

    fn notify_turned_off(&self) -> bool {
        self.extra_props.iter().any(|p| p.name == NOTIFY_OFF)
    }

    /// Checks the task off. A repeating task with a due date moves to its next due and stays open. A task
    /// that belongs to a followed series is finished like any other; only the series' own entry moves.
    /// Returns whether it is now done.
    pub fn complete(&mut self, now: DateTime<Utc>) -> bool {
        self.complete_in(now, &Local)
    }

    /// Like `complete`, with the task's times taken to be in the zone `here`. The rule is followed in the zone
    /// the due time was written in, where its days and time of day hold.
    pub fn complete_in<Z: TimeZone>(&mut self, now: DateTime<Utc>, here: &Z) -> bool {
        let copy = self.followed.is_some() && !series::is_entry(&self.uid);
        if !copy && let (Some(r), Some(due)) = (&self.repeat, self.due) {
            let written = ical::written_due(self, due, here);
            let anchor = ical::anchor_day(&self.extra_props);
            if let Some((next, zone, step)) = self.step_after(r, written, anchor, here) {
                let days = (step.due.date() - written.date()).num_days();
                ical::shift_dtstart(&mut self.extra_props, days);
                ical::set_anchor_day(&mut self.extra_props, step.anchor_day);
                self.due = Some(next);
                self.due_zone = zone;
                self.repeat = Some(step.repeat);
                return false;
            }
        }
        self.done = true;
        self.status = Status::Completed;
        self.percent = Some(100);
        self.completed = Some(now);
        true
    }

    /// The occurrence of `rule` after `written`, a due as the task's own zone writes it: the due as shown
    /// here, the zone it is kept in and the step of the rule. `None` when the series ends.
    pub(crate) fn step_after<Z: TimeZone>(
        &self,
        rule: &Repeat,
        written: Due,
        anchor: Option<u32>,
        here: &Z,
    ) -> Option<(Due, Option<DueZone>, Step)> {
        let step = rule.advance(written, anchor)?;
        let (shown, moment, zone) = ical::shown_due(self, step.due, here);
        (!rule.ended_by(step.due, moment)).then_some((shown, zone, step))
    }

    /// Opens a finished task again; progress starts over.
    pub fn reopen(&mut self) {
        self.done = false;
        self.status = Status::NeedsAction;
        self.percent = None;
        self.completed = None;
    }

    /// Whether the task still counts as work to do: not finished and not cancelled.
    pub fn is_open(&self) -> bool {
        !self.done && self.status != Status::Cancelled
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A new unique id for a task: time, process and a counter.
pub fn new_uid() -> String {
    let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "{nanos:x}-{:x}-{n:x}@cosmic-ext-listastic",
        std::process::id()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repeat::Freq;

    fn at(y: i32, m: u32, d: u32, h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, 0, 0)
            .unwrap()
    }

    #[test]
    fn a_dates_morning_alerts_become_those_of_a_time() {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let timed = Due::DateTime(date.and_hms_opt(14, 0, 0).unwrap());
        for (of_date, of_time) in [(ON_THE_DAY, 0), (DAY_BEFORE, 1440)] {
            let mut t = Task::new("x");
            t.set_due(Some(Due::Date(date)));
            t.choose_notify(Some(of_date));
            t.set_due(Some(timed));
            assert_eq!(t.notify, Some(of_time));
        }
    }

    #[test]
    fn priority_ranges() {
        assert_eq!(Priority::from_ical(1), Priority::High);
        assert_eq!(Priority::from_ical(3), Priority::High);
        assert_eq!(Priority::from_ical(4), Priority::High);
        assert_eq!(Priority::from_ical(5), Priority::Medium);
        assert_eq!(Priority::from_ical(6), Priority::Low);
        assert_eq!(Priority::from_ical(7), Priority::Low);
        assert_eq!(Priority::from_ical(9), Priority::Low);
        assert_eq!(Priority::from_ical(0), Priority::None);
        assert_eq!(Priority::High.to_ical(), Some(1));
        assert_eq!(Priority::Medium.to_ical(), Some(5));
        assert_eq!(Priority::Low.to_ical(), Some(9));
        assert_eq!(Priority::None.to_ical(), None);
    }

    #[test]
    fn a_date_is_overdue_only_after_its_day() {
        let now = at(2026, 12, 21, 15);
        assert!(!Due::Date(now.date()).is_overdue(now));
        assert!(Due::Date(now.date().pred_opt().unwrap()).is_overdue(now));
        assert!(Due::DateTime(at(2026, 12, 21, 9)).is_overdue(now));
        assert!(!Due::DateTime(at(2026, 12, 21, 18)).is_overdue(now));
    }

    #[test]
    fn completing_a_repeating_task_moves_its_due() {
        let mut t = Task::new("Water plants");
        t.due = Some(Due::DateTime(at(2026, 12, 21, 14)));
        t.repeat = Some(Repeat::every(Freq::Daily, 2));
        assert!(!t.complete(Utc::now()));
        assert!(!t.done);
        assert_eq!(t.due, Some(Due::DateTime(at(2026, 12, 23, 14))));
    }

    #[test]
    fn completing_moves_dtstart_with_the_due_and_counts_down() {
        let mut t = Task::new("Water plants");
        t.due = Some(Due::DateTime(at(2027, 1, 4, 9)));
        t.repeat = Some(Repeat::from_rrule("FREQ=WEEKLY;COUNT=2"));
        t.extra_props.push(Prop::new("DTSTART", "20270104T090000"));
        assert!(!t.complete(Utc::now()));
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 1, 11, 9))));
        assert_eq!(t.extra_props, vec![Prop::new("DTSTART", "20270111T090000")]);
        assert_eq!(t.repeat.as_ref().unwrap().rrule(), "FREQ=WEEKLY;COUNT=1");
        // The last occurrence finishes the task.
        assert!(t.complete(Utc::now()));
        assert!(t.done);
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 1, 11, 9))));
    }

    #[test]
    fn a_month_end_task_returns_to_the_31st() {
        let mut t = Task::new("Rent");
        t.due = Some(Due::Date(NaiveDate::from_ymd_opt(2027, 1, 31).unwrap()));
        t.repeat = Some(Repeat::every(Freq::Monthly, 1));
        let mut seen = Vec::new();
        for _ in 0..3 {
            assert!(!t.complete(Utc::now()));
            seen.push(t.due.unwrap().date().to_string());
        }
        assert_eq!(seen, ["2027-02-28", "2027-03-31", "2027-04-30"]);
    }

    #[test]
    fn completing_a_plain_task_finishes_it() {
        let mut t = Task::new("Pay rent");
        let now = Utc::now();
        assert!(t.complete(now));
        assert!(t.done);
        assert_eq!(t.completed, Some(now));
        t.reopen();
        assert!(!t.done && t.completed.is_none());
    }

    #[test]
    fn a_repeat_without_a_due_date_finishes_normally() {
        let mut t = Task::new("x");
        t.repeat = Some(Repeat::every(Freq::Daily, 1));
        assert!(t.complete(Utc::now()));
    }

    #[test]
    fn uids_differ() {
        assert_ne!(new_uid(), new_uid());
    }

    fn timed(h: u32) -> Option<Due> {
        Some(Due::DateTime(at(2027, 3, 8, h)))
    }

    fn day() -> Option<Due> {
        Some(Due::Date(NaiveDate::from_ymd_opt(2027, 3, 8).unwrap()))
    }

    #[test]
    fn a_first_time_turns_notify_on_and_a_date_alone_does_not() {
        let mut t = Task::new("a");
        t.set_due(day());
        assert_eq!(t.notify, None);
        t.set_due(timed(9));
        assert_eq!(t.notify, Some(0));
    }

    #[test]
    fn a_chosen_notify_time_is_kept_when_the_time_changes() {
        let mut t = Task::new("a");
        t.set_due(timed(9));
        t.choose_notify(Some(15));
        t.set_due(timed(10));
        assert_eq!(t.notify, Some(15));
    }

    #[test]
    fn notify_turned_off_by_hand_stays_off_through_new_times_and_a_saved_file() {
        let mut t = Task::new("a");
        t.set_due(timed(9));
        t.choose_notify(None);
        t.set_due(timed(10));
        assert_eq!(t.notify, None);
        t.set_due(day());
        let mut again = ical::parse_todo(&ical::write_todo(&t)).unwrap();
        again.set_due(timed(11));
        assert_eq!(again.notify, None);
        // Choosing a time again undoes it.
        again.choose_notify(Some(5));
        again.choose_notify(Some(0));
        again.set_due(day());
        again.set_due(timed(12));
        assert_eq!(again.notify, Some(0));
    }

    const NEW_YORK: chrono_tz::Tz = chrono_tz::America::New_York;

    fn read(lines: &str) -> Task {
        ical::parse_todo_in(
            &format!("BEGIN:VTODO\r\nUID:a\r\n{lines}END:VTODO\r\n"),
            &NEW_YORK,
        )
        .unwrap()
    }

    /// The lines of the written file that start with one of `names`.
    fn lines(t: &Task, names: &[&str]) -> Vec<String> {
        ical::write_todo_in(t, &NEW_YORK)
            .lines()
            .filter(|l| names.iter().any(|n| l.starts_with(n)))
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn a_repeating_task_keeps_its_time_in_its_own_zone_across_a_clock_change() {
        // New York changes its clocks on 2027-03-14, Berlin on 2027-03-28: 09:00 in Berlin is 03:00 in New
        // York on the 10th and 04:00 on the 17th.
        let mut t = read(
            "DTSTART;TZID=Europe/Berlin:20270310T090000\r\nDUE;TZID=Europe/Berlin:20270310T090000\r\n\
             RRULE:FREQ=WEEKLY\r\n",
        );
        assert!(!t.complete_in(Utc::now(), &NEW_YORK));
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 3, 17, 4))));
        assert_eq!(
            lines(&t, &["DTSTART", "DUE"]),
            [
                "DTSTART;TZID=Europe/Berlin:20270317T090000",
                "DUE;TZID=Europe/Berlin:20270317T090000"
            ]
        );
    }

    #[test]
    fn the_days_of_a_repeat_rule_are_days_in_the_tasks_own_zone() {
        // Tuesday 2027-01-05 02:00 in Berlin is Monday 20:00 in New York; the next is Tuesday the 12th there.
        let mut t =
            read("DUE;TZID=Europe/Berlin:20270105T020000\r\nRRULE:FREQ=WEEKLY;BYDAY=TU\r\n");
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 1, 4, 20))));
        assert!(!t.complete_in(Utc::now(), &NEW_YORK));
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 1, 11, 20))));
        assert_eq!(
            lines(&t, &["DUE"]),
            ["DUE;TZID=Europe/Berlin:20270112T020000"]
        );
    }

    #[test]
    fn a_series_ends_at_the_moment_until_names() {
        // UNTIL is the last second of January 5 in New York, as phones write it.
        let mut t = read(
            "DUE;TZID=America/New_York:20270105T090000\r\nRRULE:FREQ=DAILY;UNTIL=20270106T045959Z\r\n",
        );
        assert!(t.complete_in(Utc::now(), &NEW_YORK), "no January 6");
        assert!(t.done);
        // The occurrence at the very moment still belongs to it.
        let mut t = read("DUE:20270105T090000\r\nRRULE:FREQ=DAILY;UNTIL=20270106T140000Z\r\n");
        assert!(!t.complete_in(Utc::now(), &NEW_YORK));
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 1, 6, 9))));
        assert!(t.complete_in(Utc::now(), &NEW_YORK));
    }

    #[test]
    fn the_start_of_a_repeat_follows_a_changed_due() {
        let text = "DTSTART:20270308T090000\r\nDUE:20270308T090000\r\nRRULE:FREQ=DAILY\r\n";
        let mut t = read(text);
        t.set_due(Some(Due::DateTime(at(2027, 3, 8, 8))));
        assert_eq!(
            lines(&t, &["DTSTART", "DUE"]),
            ["DTSTART:20270308T080000", "DUE:20270308T080000"]
        );
        // A date alone: both are dates.
        let mut t = read(text);
        t.set_due(day());
        assert_eq!(
            lines(&t, &["DTSTART", "DUE"]),
            ["DTSTART;VALUE=DATE:20270308", "DUE;VALUE=DATE:20270308"]
        );
    }

    #[test]
    fn a_start_of_its_own_stays_unless_the_due_moves_before_it_or_changes_kind() {
        let text = "DTSTART:20270308T090000\r\nDUE:20270310T170000\r\n";
        let mut t = read(text);
        t.set_due(Some(Due::DateTime(at(2027, 3, 9, 17))));
        assert_eq!(lines(&t, &["DTSTART"]), ["DTSTART:20270308T090000"]);
        t.set_due(Some(Due::DateTime(at(2027, 3, 7, 17))));
        assert_eq!(lines(&t, &["DTSTART"]), ["DTSTART:20270307T170000"]);
        let mut t = read(text);
        let last = NaiveDate::from_ymd_opt(2027, 3, 10).unwrap();
        t.set_due(Some(Due::Date(last)));
        assert_eq!(lines(&t, &["DTSTART"]), ["DTSTART;VALUE=DATE:20270310"]);
    }

    #[test]
    fn a_start_at_the_same_clock_time_in_another_zone_is_kept() {
        let t = read(
            "DTSTART;TZID=Europe/Berlin:20270308T090000\r\nDUE;TZID=America/New_York:20270308T090000\r\n",
        );
        assert_eq!(
            lines(&t, &["DTSTART"]),
            ["DTSTART;TZID=Europe/Berlin:20270308T090000"]
        );
    }

    #[test]
    fn a_new_due_day_is_the_day_a_monthly_task_keeps() {
        let mut t = Task::new("Rent");
        let on = |m, d| Some(Due::Date(NaiveDate::from_ymd_opt(2027, m, d).unwrap()));
        t.set_due(on(1, 31));
        t.repeat = Some(Repeat::every(Freq::Monthly, 1));
        t.complete(Utc::now());
        assert_eq!(t.due, on(2, 28));
        t.set_due(on(2, 15));
        t.complete(Utc::now());
        assert_eq!(t.due, on(3, 15));
    }

    #[test]
    fn a_priority_from_another_app_keeps_its_number_until_it_is_changed() {
        let mut t = read("PRIORITY:3\r\n");
        t.title = "Edited".into();
        assert_eq!(lines(&t, &["PRIORITY"]), ["PRIORITY:3"]);
        t.priority = Priority::Low;
        assert_eq!(lines(&t, &["PRIORITY"]), ["PRIORITY:9"]);
        t.priority = Priority::None;
        assert!(lines(&t, &["PRIORITY"]).is_empty());
    }

    #[test]
    fn a_due_replaces_a_duration() {
        let mut t = read("DTSTART:20270308T090000\r\nDURATION:PT1H\r\n");
        assert_eq!(lines(&t, &["DURATION"]), ["DURATION:PT1H"]);
        t.set_due(Some(Due::DateTime(at(2027, 3, 8, 12))));
        assert_eq!(lines(&t, &["DURATION", "DUE"]), ["DUE:20270308T120000"]);
    }

    #[test]
    fn losing_the_time_drops_an_alert_at_due_time_but_not_one_set_before_it() {
        let mut t = Task::new("a");
        t.set_due(timed(9));
        t.set_due(day());
        assert_eq!(t.notify, None);
        t.set_due(timed(9));
        t.choose_notify(Some(1440));
        t.set_due(day());
        assert_eq!(t.notify, Some(1440));
    }

    #[test]
    fn a_series_is_read_in_the_zone_its_time_was_written_in() {
        let day = |m, d, h| {
            NaiveDate::from_ymd_opt(2027, m, d)
                .unwrap()
                .and_hms_opt(h, 0, 0)
                .unwrap()
        };
        let mut t = Task::new("x");
        assert_eq!(t.series_start(NEW_YORK), None);
        t.due = Some(Due::DateTime(day(1, 4, 20)));
        assert_eq!(
            t.series_start(NEW_YORK),
            Some((day(1, 4, 0).date(), NEW_YORK))
        );
        // Written as Tuesday 2 AM in Berlin, shown as Monday evening.
        t.due_zone = Some(DueZone {
            tzid: "Europe/Berlin".into(),
            value: day(1, 5, 2),
            local: day(1, 4, 20),
        });
        assert_eq!(
            t.series_start(NEW_YORK),
            Some((day(1, 5, 0).date(), chrono_tz::Europe::Berlin))
        );
        // A due moved since is this computer's time again.
        t.due = Some(Due::DateTime(day(1, 6, 20)));
        assert_eq!(
            t.series_start(NEW_YORK),
            Some((day(1, 6, 0).date(), NEW_YORK))
        );
    }
}
