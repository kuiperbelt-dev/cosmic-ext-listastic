use chrono::{NaiveDate, TimeZone};
use chrono_tz::America::New_York;
use reminders_core::{Caps, Due, Extras, Task};

use super::*;

fn date(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, d).unwrap()
}

fn day(m: u32, d: u32) -> Due {
    Due::Date(date(m, d))
}

fn at(m: u32, d: u32, h: u32, min: u32) -> Due {
    Due::DateTime(date(m, d).and_hms_opt(h, min, 0).unwrap())
}

/// A moment of March 2027 in New York, where the clocks go forward on the 14th.
fn t(d: u32, h: u32, min: u32) -> i64 {
    New_York
        .with_ymd_and_hms(2027, 3, d, h, min, 0)
        .unwrap()
        .timestamp()
}

fn vtodo(uid: &str, title: &str, rest: &str) -> String {
    format!("BEGIN:VTODO\r\nUID:{uid}\r\nSUMMARY:{title}\r\n{rest}END:VTODO\r\n")
}

fn due_on(uid: &str, d: &str) -> String {
    vtodo(uid, uid, &format!("DUE;VALUE=DATE:{d}\r\n"))
}

/// What Listastic keeps after saving a task with this due and notify time in a Google list.
fn keep(extras: &mut Extras, uid: &str, due: Due, notify: Option<i32>) {
    let mut task = Task::new(uid);
    task.uid = uid.into();
    task.list = "g".into();
    task.due = Some(due);
    task.notify = notify;
    extras.strip_on(&task, &Caps::DATE_ONLY, date(3, 1), &New_York);
}

fn read(todos: &[&str], extras: &Extras) -> Vec<Item> {
    let todos: Vec<(&str, &str)> = todos.iter().map(|x| ("", *x)).collect();
    items("g", &todos, &Caps::DATE_ONLY, extras, &New_York)
}

fn item(uid: &str, due: Due, notify: i32) -> Item {
    Item {
        uid: uid.into(),
        title: uid.into(),
        due,
        notify,
    }
}

#[test]
fn open_tasks_with_a_kept_notify_time_are_timed_at_the_kept_time_or_the_date() {
    let mut x = Extras::default();
    keep(&mut x, "timed", at(3, 10, 17, 30), Some(15));
    keep(&mut x, "dated", day(3, 10), Some(0));
    keep(&mut x, "quiet", at(3, 10, 9, 0), None);
    keep(&mut x, "done", day(3, 10), Some(0));
    keep(&mut x, "dropped", day(3, 10), Some(0));
    keep(&mut x, "alarmed", day(3, 10), Some(0));
    keep(&mut x, "undated", day(3, 10), Some(0));
    keep(&mut x, "moved", at(3, 10, 8, 0), Some(5));
    let got = read(
        &[
            &due_on("timed", "20270310"),
            &due_on("dated", "20270310"),
            &due_on("quiet", "20270310"),
            &vtodo(
                "done",
                "done",
                "DUE;VALUE=DATE:20270310\r\nSTATUS:COMPLETED\r\n",
            ),
            &vtodo(
                "dropped",
                "dropped",
                "DUE;VALUE=DATE:20270310\r\nSTATUS:CANCELLED\r\n",
            ),
            // EDS has an alarm for this one.
            &vtodo(
                "alarmed",
                "alarmed",
                "DUE;VALUE=DATE:20270310\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:PT0S\r\nEND:VALARM\r\n",
            ),
            &vtodo("undated", "undated", ""),
            // Its date was changed elsewhere, so the kept time no longer goes with it.
            &due_on("moved", "20270312"),
            &due_on("stranger", "20270310"),
        ],
        &x,
    );
    assert_eq!(
        got,
        [
            item("timed", at(3, 10, 17, 30), 15),
            item("dated", day(3, 10), 0),
            item("moved", day(3, 12), 5),
        ]
    );
}

#[test]
fn whole_days_before_keep_the_time_of_day_over_a_clock_change() {
    let z = &New_York;
    // Monday 09:00 after the change, one day before: Sunday 09:00, 23 real hours apart the other way.
    assert_eq!(trigger(at(3, 15, 9, 0), 1440, z), Some(t(14, 9, 0)));
    assert_eq!(trigger(at(3, 14, 9, 0), 1440, z), Some(t(13, 9, 0)));
    assert_eq!(t(14, 9, 0) - t(13, 9, 0), 23 * 3600);
    // Hours and minutes are elapsed time.
    assert_eq!(trigger(at(3, 14, 9, 0), 720, z), Some(t(13, 20, 0)));
    assert_eq!(trigger(at(3, 14, 3, 30), 60, z), Some(t(14, 1, 30)));
    // 02:30 does not exist on the 14th: an hour later.
    assert_eq!(trigger(at(3, 14, 2, 30), 0, z), Some(t(14, 3, 30)));
    // A date is due from its first moment.
    assert_eq!(trigger(day(3, 15), 0, z), Some(t(15, 0, 0)));
    assert_eq!(trigger(day(3, 15), 30, z), Some(t(14, 23, 30)));
}

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Folder {
        Folder(tempfile::tempdir().unwrap())
    }

    fn book(&self) -> Book {
        Book::load(self.0.path().join("state/kept"))
    }
}

fn uids(fired: &[(Reminder, bool)]) -> Vec<(&str, bool)> {
    fired.iter().map(|(r, s)| (r.id.uid.as_str(), *s)).collect()
}

fn named(uid: &'static str) -> impl Fn(&str, &str) -> bool {
    move |list, u| list == "g" && u == uid
}

#[test]
fn an_alarm_fires_once_at_its_time_and_reads_as_a_task_card_needs() {
    let dir = Folder::new();
    let mut book = dir.book();
    let z = &New_York;
    let list = vec![item("a", at(3, 10, 9, 0), 15), item("b", day(3, 11), 0)];
    book.set_list("g", list, t(10, 8, 0), z);
    assert_eq!(book.next(z), Some(t(10, 8, 45)));
    assert_eq!(uids(&book.fire(t(10, 8, 44), z)), []);
    let fired = book.fire(t(10, 8, 45), z);
    assert_eq!(uids(&fired), [("a", false)]);
    let r = &fired[0].0;
    assert_eq!(
        (r.trigger, r.occur_start, r.occur_end),
        (t(10, 8, 45), t(10, 9, 0), t(10, 9, 0))
    );
    assert_eq!(
        (r.id.source.as_str(), r.id.alarm.as_str(), r.all_day),
        ("g", ALARM, false)
    );
    assert_eq!(book.next(z), Some(t(11, 0, 0)));
    assert_eq!(uids(&book.fire(t(10, 12, 0), z)), []);
    let fired = book.fire(t(11, 0, 0), z);
    let r = &fired[0].0;
    assert_eq!(
        (r.all_day, r.occur_start, r.occur_end),
        (true, t(11, 0, 0), t(12, 0, 0) - 1)
    );
    assert_eq!(book.next(z), None);
}

#[test]
fn what_was_missed_is_shown_once_and_a_list_seen_first_starts_at_midnight() {
    let dir = Folder::new();
    let z = &New_York;
    let list = || {
        vec![
            item("yesterday", at(3, 9, 9, 0), 0),
            // A date alone is due at midnight itself.
            item("date", day(3, 10), 0),
            item("today", at(3, 10, 7, 0), 0),
            item("tomorrow", at(3, 11, 9, 0), 0),
        ]
    };
    let mut book = dir.book();
    book.set_list("g", list(), t(10, 8, 0), z);
    assert_eq!(
        uids(&book.fire(t(10, 8, 0), z)),
        [("date", false), ("today", false)]
    );
    book.save().unwrap();
    // Off over the next alarm: it comes when the service is back, and what was shown does not.
    let mut book = dir.book();
    book.set_list("g", list(), t(12, 8, 0), z);
    assert_eq!(uids(&book.fire(t(12, 8, 0), z)), [("tomorrow", false)]);
    book.save().unwrap();
    let mut book = dir.book();
    book.set_list("g", list(), t(12, 9, 0), z);
    assert_eq!(uids(&book.fire(t(12, 9, 0), z)), []);
}

#[test]
fn snooze_brings_a_reminder_back_and_dismiss_keeps_it_away_over_restarts() {
    let dir = Folder::new();
    let z = &New_York;
    let list = || {
        vec![
            item("a", at(3, 10, 9, 0), 0),
            item("b%\t", at(3, 10, 9, 0), 0),
        ]
    };
    let mut book = dir.book();
    book.set_list("g", list(), t(10, 8, 0), z);
    assert_eq!(
        book.snooze(named("a"), t(10, 9, 30)),
        0,
        "nothing shown yet"
    );
    assert_eq!(book.fire(t(10, 9, 0), z).len(), 2);
    assert_eq!(book.snooze(named("a"), t(10, 9, 30)), 1);
    assert_eq!(book.dismiss(named("b%\t")), 1);
    assert_eq!(book.dismiss(named("b%\t")), 0);
    book.save().unwrap();
    let mut book = dir.book();
    book.set_list("g", list(), t(10, 9, 10), z);
    assert_eq!(book.next(z), Some(t(10, 9, 30)));
    assert_eq!(uids(&book.fire(t(10, 9, 29), z)), []);
    assert_eq!(uids(&book.fire(t(10, 9, 30), z)), [("a", true)]);
    assert_eq!(book.next(z), None);
    // Shown again and not dealt with: it can still be acted on, and stays quiet after a restart.
    book.save().unwrap();
    let mut book = dir.book();
    book.set_list("g", list(), t(10, 9, 40), z);
    assert_eq!(uids(&book.fire(t(10, 9, 40), z)), []);
    assert_eq!(book.dismiss(named("a")), 1);
}
