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
fn keep(extras: &mut Extras, uid: &str, due: Due, notify: Option<u32>) {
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

fn item(uid: &str, due: Due, notify: u32) -> Item {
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

/// A weekly series set on the finished task of March 6.
fn weekly() -> (Extras, String) {
    let mut x = Extras::default();
    let mut done = Task::new("Bins");
    done.uid = "old".into();
    done.list = "g".into();
    done.due = Some(at(3, 6, 18, 0));
    done.done = true;
    done.notify = Some(60);
    done.repeat = Some(reminders_core::Repeat::from_rrule("FREQ=WEEKLY"));
    x.strip_on(&done, &Caps::DATE_ONLY, date(3, 7), &New_York);
    let finished = vtodo(
        "old",
        "Bins",
        "DUE;VALUE=DATE:20270306\r\nSTATUS:COMPLETED\r\n",
    );
    (x, finished)
}

#[test]
fn a_followed_series_is_timed_through_its_entry_or_the_copy_that_stands_in() {
    let (x, finished) = weekly();
    assert_eq!(
        read(&[&finished], &x),
        [Item {
            uid: "followed-series:old".into(),
            title: "Bins".into(),
            due: at(3, 13, 18, 0),
            notify: 60,
        }]
    );
    // An open copy from the server takes the entry's place, with the time and notify of its series.
    let copy = vtodo("new", "bins ", "DUE;VALUE=DATE:20270313\r\n");
    let from_copy = read(&[&finished, &copy], &x);
    assert_eq!(
        from_copy,
        [Item {
            uid: "new".into(),
            title: "bins ".into(),
            due: at(3, 13, 18, 0),
            notify: 60,
        }]
    );
    // A copy that arrives after the entry was shown is not shown again.
    let f = Folder::new();
    let mut b = f.book();
    b.set_list("g", read(&[&finished], &x), t(13, 8, 0), &New_York);
    assert_eq!(b.fire(t(13, 17, 0), &New_York).len(), 1);
    b.set_list("g", from_copy, t(13, 17, 5), &New_York);
    assert!(b.fire(t(13, 18, 0), &New_York).is_empty());
    // Finished there too: the entry is a week on.
    let copy = vtodo(
        "new",
        "Bins",
        "DUE;VALUE=DATE:20270313\r\nSTATUS:COMPLETED\r\n",
    );
    assert_eq!(read(&[&finished, &copy], &x)[0].due, at(3, 20, 18, 0));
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
fn a_changed_task_moves_its_alarm_and_a_finished_one_has_none() {
    let dir = Folder::new();
    let z = &New_York;
    let mut book = dir.book();
    let list = |h| {
        vec![
            item("a", at(3, 10, h, 0), 0),
            item("b", at(3, 10, 12, 0), 0),
        ]
    };
    book.set_list("g", list(9), t(10, 8, 0), z);
    assert_eq!(uids(&book.fire(t(10, 9, 0), z)), [("a", false)]);
    // Moved later: it fires again. "b" is finished before its time.
    book.set_list("g", vec![item("a", at(3, 10, 11, 0), 0)], t(10, 9, 30), z);
    assert_eq!(book.next(z), Some(t(10, 11, 0)));
    assert_eq!(
        book.dismiss(named("a")),
        0,
        "what was shown is no longer this task's"
    );
    assert_eq!(uids(&book.fire(t(10, 13, 0), z)), [("a", false)]);
    // Put back to a time before an alarm that already fired: it stays silent, as for other alarms.
    book.set_list("g", list(10), t(10, 13, 0), z);
    assert_eq!(uids(&book.fire(t(10, 13, 0), z)), [("b", false)]);
    assert_eq!(uids(&book.fire(t(10, 14, 0), z)), []);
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

#[test]
fn a_task_that_leaves_drops_its_snooze() {
    let dir = Folder::new();
    let z = &New_York;
    let mut book = dir.book();
    book.set_list("g", vec![item("a", at(3, 10, 9, 0), 0)], t(10, 8, 0), z);
    book.fire(t(10, 9, 0), z);
    book.snooze(named("a"), t(10, 9, 30));
    book.set_list("g", Vec::new(), t(10, 9, 10), z);
    assert_eq!(book.next(z), None);
    assert_eq!(book.dismiss(named("a")), 0);
}

#[test]
fn a_changed_occurrence_is_not_a_reminder_of_its_own() {
    let mut x = Extras::default();
    keep(&mut x, "r", day(3, 10), Some(0));
    let got = read(
        &[
            &due_on("r", "20270310"),
            &vtodo(
                "r",
                "r",
                "RECURRENCE-ID;VALUE=DATE:20270310\r\nDUE;VALUE=DATE:20270310\r\n",
            ),
        ],
        &x,
    );
    assert_eq!(got, [item("r", day(3, 10), 0)]);
}

#[test]
fn an_id_with_a_tab_or_a_line_break_is_still_held_after_a_restart() {
    let dir = Folder::new();
    let z = &New_York;
    let mut book = dir.book();
    book.set_list("g", vec![item("a%09\tb\n", day(3, 10), 0)], t(10, 8, 0), z);
    assert_eq!(book.fire(t(10, 8, 0), z).len(), 1);
    book.save().unwrap();
    let mut book = dir.book();
    assert_eq!(book.dismiss(named("a%09\tb\n")), 1);
}

/// A reminder EDS has shown for a task of list "l".
fn from_eds(kind: &str, uid: &str, due: &str) -> Reminder {
    let mut r = Reminder::from_component(&format!(
        "BEGIN:{kind}\r\nUID:{uid}\r\nDUE;TZID=America/New_York:{due}\r\nEND:{kind}\r\n"
    ))
    .unwrap();
    r.id.source = "l".into();
    r.id.alarm = "alarm\t1".into();
    r.id.rid = "20270310T090000".into();
    (r.occur_start, r.occur_end) = (-1, t(10, 9, 0));
    r
}

#[test]
fn task_reminders_shown_for_eds_are_remembered_over_restarts_for_thirty_days() {
    let dir = Folder::new();
    let any = |_: &str, _: &str| true;
    let mut book = dir.book();
    let mut own = from_eds("VTODO", "own", "20270310T090000");
    own.id.alarm = ALARM.into();
    let event = from_eds("VEVENT", "event", "20270310T090000");
    let task = from_eds("VTODO", "a\tb", "20270310T090000");
    book.note_shown(&[task, event, own], t(1, 9, 0));
    book.save().unwrap();
    let mut book = dir.book();
    let expected = Shown {
        id: Identity {
            source: "l".into(),
            uid: "a\tb".into(),
            rid: "20270310T090000".into(),
            alarm: "alarm\t1".into(),
        },
        due: "America/New_York:20270310T090000".into(),
        occur_start: -1,
        occur_end: t(10, 9, 0),
    };
    assert_eq!(book.shown(any), [expected]);
    // Shown anew at another due time: that one counts.
    let moved = from_eds("VTODO", "a\tb", "20270312T090000");
    book.note_shown(&[moved], t(2, 9, 0));
    assert_eq!(book.shown(any)[0].due, "America/New_York:20270312T090000");
    assert_eq!(book.shown(|l, u| l == "l" && u == "other"), []);
    book.note_shown(&[], t(2, 9, 0) + 30 * 86_400 - 1);
    assert_eq!(book.shown(any).len(), 1);
    book.note_shown(&[], t(2, 9, 0) + 30 * 86_400);
    assert_eq!(book.shown(any), []);
}

#[test]
fn a_dismissed_reminder_is_no_longer_remembered() {
    let dir = Folder::new();
    let mut book = dir.book();
    let r = |uid| from_eds("VTODO", uid, "20270310T090000");
    book.note_shown(&[r("a"), r("b")], t(1, 9, 0));
    book.save().unwrap();
    let gone = book.forget_shown(|id| id.uid == "a");
    assert_eq!(gone, [("l".to_string(), "a".to_string())]);
    book.save().unwrap();
    let left = dir.book().shown(|_, _| true);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id.uid, "b");
}
