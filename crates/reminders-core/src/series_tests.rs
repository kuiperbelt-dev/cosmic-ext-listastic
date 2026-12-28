//! Dates are 2027 unless said; 2027-01-04 is a Monday.

use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, Utc};
use chrono_tz::America::New_York;
use chrono_tz::Tz;

use super::*;
use crate::ical::{write_todo, write_todo_in};
use crate::repeat::Freq;
use crate::store::{Caps, FileStore, MemoryStore, TaskStore};

const GOOGLE: Caps = Caps::DATE_ONLY;

fn date(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, d).expect("a real date")
}

fn on(m: u32, d: u32) -> Option<Due> {
    Some(Due::Date(date(m, d)))
}

fn at(m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    date(m, d).and_hms_opt(h, min, 0).unwrap()
}

/// A task as a Google list hands it out.
fn task(uid: &str, title: &str, due: Option<Due>) -> Task {
    let mut t = Task::new(title);
    t.uid = uid.into();
    t.list = "g".into();
    t.due = due;
    t
}

fn done(uid: &str, title: &str, due: Option<Due>) -> Task {
    let mut t = task(uid, title, due);
    t.complete(Utc::now());
    t
}

fn weekly() -> Repeat {
    Repeat::every(Freq::Weekly, 1)
}

/// What the person does in a Repeat dropdown: the choice is set and the task saved.
fn set(ex: &mut Extras, t: &Task, rule: Option<Repeat>) -> Task {
    let mut t = t.clone();
    t.repeat = rule;
    ex.strip_on(&t, &GOOGLE, date(1, 6), &New_York)
}

fn save(ex: &mut Extras, t: &Task) {
    let _ = ex.strip_on(t, &GOOGLE, date(1, 6), &New_York);
}

fn shown(ex: &Extras, tasks: &[Task]) -> Vec<Task> {
    let mut v = tasks.to_vec();
    ex.show("g", &mut v, &New_York);
    v
}

fn entries(tasks: &[Task]) -> Vec<&Task> {
    tasks.iter().filter(|t| is_entry(&t.uid)).collect()
}

/// The entry's due, when one entry shows.
fn entry_due(ex: &Extras, tasks: &[Task]) -> Option<Due> {
    let v = shown(ex, tasks);
    let e = entries(&v);
    assert!(e.len() <= 1, "{e:?}");
    e.first().and_then(|t| t.due)
}

fn only(ex: &Extras) -> &Series {
    assert_eq!(ex.series.len(), 1, "{:?}", ex.series);
    ex.series.values().next().unwrap()
}

/// A weekly series "Bins" whose next date is Monday January 11, set on a task finished on the 4th.
fn bins() -> (Extras, Task) {
    let mut ex = Extras::default();
    let seed = done("seed", "Bins", on(1, 4));
    set(&mut ex, &seed, Some(weekly()));
    (ex, seed)
}

fn entry(ex: &Extras) -> Task {
    let v = shown(ex, &[]);
    assert_eq!(v.len(), 1, "{v:?}");
    v[0].clone()
}

#[test]
fn a_repeat_set_on_an_open_task_makes_a_series_due_with_it_and_sends_nothing() {
    let mut ex = Extras::default();
    let mut t = task("seed", "Bins", Some(Due::DateTime(at(1, 8, 9, 30))));
    t.notify = Some(10);
    let sent = set(&mut ex, &t, Some(weekly()));
    assert_eq!(sent.repeat, None);
    assert_eq!(sent.due, on(1, 8));
    let ics = write_todo(&sent);
    assert!(!ics.contains("RRULE") && !ics.contains("followed"), "{ics}");
    let s = only(&ex);
    assert_eq!((s.list.as_str(), s.title.as_str()), ("g", "Bins"));
    assert_eq!(s.repeat.rrule(), "FREQ=WEEKLY");
    assert_eq!(s.next, Due::DateTime(at(1, 8, 9, 30)));
    assert_eq!(s.notify, Some(10));
    assert!(is_entry(&s.id));
    // The task itself stands for the series, with the mark.
    let v = shown(&ex, &[sent]);
    assert!(entries(&v).is_empty(), "{v:?}");
    assert_eq!(v[0].repeat, Some(weekly()));
}

#[test]
fn a_repeat_set_on_a_finished_task_is_due_on_the_date_after_it() {
    let (ex, seed) = bins();
    assert_eq!(only(&ex).next, Due::Date(date(1, 11)));
    let v = shown(&ex, &[seed]);
    assert_eq!(v.len(), 2);
    assert_eq!(
        v[0].repeat,
        Some(weekly()),
        "the finished copy has the mark"
    );
    let e = entries(&v)[0];
    assert_eq!(
        (e.title.as_str(), e.list.as_str(), e.due),
        ("Bins", "g", on(1, 11))
    );
    assert_eq!(e.repeat, Some(weekly()));
    assert!(e.is_open());
}

#[test]
fn a_task_made_here_keeps_its_own_repeat() {
    let mut ex = Extras::default();
    let mut t = task("mine", "Bins", on(1, 4));
    t.repeat = Some(weekly());
    let sent = ex.strip_new(&t, &GOOGLE);
    assert!(ex.series.is_empty());
    let mut back = sent.clone();
    ex.apply(&mut back, &GOOGLE);
    assert_eq!(back.repeat, Some(weekly()));
    assert_eq!(back.followed, None);
    // Made without a repeat, given one later, also after the file was read again.
    let mut ex = Extras::default();
    let plain = task("later", "Bins", on(1, 4));
    let _ = ex.strip_new(&plain, &GOOGLE);
    let mut ex = Extras::from_text(&ex.to_text());
    set(&mut ex, &plain, Some(weekly()));
    assert!(ex.series.is_empty());
    let mut back = plain.clone();
    ex.apply(&mut back, &GOOGLE);
    assert_eq!(back.repeat, Some(weekly()));
}

#[test]
fn copies_match_by_list_and_by_title_trimmed_and_in_any_case() {
    let (ex, _) = bins();
    assert_eq!(entry_due(&ex, &[task("c", "  bINs ", on(1, 11))]), None);
    assert_eq!(
        entry_due(&ex, &[task("c", "Bins out", on(1, 11))]),
        on(1, 11)
    );
    let mut elsewhere = task("c", "Bins", on(1, 11));
    elsewhere.list = "other".into();
    let f = follow(&ex, "g", &[elsewhere], &New_York);
    assert_eq!((f.entries.len(), f.copies.len()), (1, 0));
}

#[test]
fn a_finished_copy_from_the_next_date_on_moves_the_series_past_it() {
    let (ex, _) = bins();
    let due = |copy| entry_due(&ex, &[copy]);
    assert_eq!(due(done("c", "Bins", on(1, 11))), on(1, 18));
    // Wednesday the 20th is between two dates: the first after it.
    assert_eq!(due(done("c", "Bins", on(1, 20))), on(1, 25));
    // The latest of several counts, in any order.
    let two = [done("c", "Bins", on(1, 25)), done("d", "Bins", on(1, 11))];
    assert_eq!(entry_due(&ex, &two), on(2, 1));
}

#[test]
fn a_finished_copy_before_the_next_date_or_with_no_date_changes_nothing() {
    let (ex, _) = bins();
    for copy in [done("c", "Bins", on(1, 10)), done("c", "Bins", None)] {
        let mut after = ex.clone();
        after.catch_up("g", std::slice::from_ref(&copy), &New_York);
        assert_eq!(after, ex);
        assert_eq!(entry_due(&ex, &[copy]), on(1, 11));
    }
    // Nothing to keep after such a read.
    let mut v = vec![done("c", "Bins", on(1, 10))];
    assert!(!ex.show("g", &mut v, &New_York));
    // An open one with no date does not stand in either, and is left unmarked.
    let v = shown(&ex, &[task("c", "Bins", None)]);
    assert_eq!(entries(&v)[0].due, on(1, 11));
    assert_eq!(v[0].followed, None);
}

#[test]
fn an_open_copy_with_a_date_stands_in_for_the_entry_whatever_the_date() {
    let (ex, _) = bins();
    // Before the next date, on it, and past the one after.
    for (m, d) in [(1, 4), (1, 10), (1, 11), (1, 18), (3, 1)] {
        let v = shown(&ex, &[task("c", "Bins", on(m, d))]);
        assert_eq!(v.len(), 1, "month {m} day {d}: {v:?}");
        assert_eq!(v[0].repeat, Some(weekly()));
    }
    // One cancelled elsewhere does not.
    let mut cancelled = task("c", "Bins", on(1, 11));
    cancelled.status = crate::model::Status::Cancelled;
    assert_eq!(entry_due(&ex, &[cancelled]), on(1, 11));
}

#[test]
fn a_copy_arriving_after_its_entry_was_checked_off_moves_nothing_when_finished() {
    let (mut ex, _) = bins();
    let mut e = entry(&ex);
    e.complete_in(Utc::now(), &New_York);
    save(&mut ex, &e);
    let arrived = task("c", "Bins", on(1, 11));
    let v = shown(&ex, std::slice::from_ref(&arrived));
    assert_eq!(v.len(), 1, "{v:?}");
    let mut copy = v[0].clone();
    assert!(copy.complete(Utc::now()));
    ex.catch_up("g", std::slice::from_ref(&copy), &New_York);
    assert_eq!(only(&ex).next, Due::Date(date(1, 18)));
    assert_eq!(entry_due(&ex, &[copy]), on(1, 18));
}

#[test]
fn checking_the_entry_off_moves_the_series_and_undo_puts_it_back() {
    let (mut ex, _) = bins();
    let before = entry(&ex);
    let mut e = before.clone();
    assert!(!e.complete_in(Utc::now(), &New_York));
    assert_eq!(e.due, on(1, 18));
    save(&mut ex, &e);
    assert_eq!(only(&ex).next, Due::Date(date(1, 18)));
    assert_eq!(
        ex.to_text().matches("task=").count(),
        1,
        "one block, the series"
    );
    // Finishing the same date in Google afterwards moves nothing.
    assert_eq!(entry_due(&ex, &[done("c", "Bins", on(1, 11))]), on(1, 18));
    save(&mut ex, &before);
    assert_eq!(only(&ex).next, Due::Date(date(1, 11)));
}

#[test]
fn a_saved_entry_gives_the_series_its_title_date_rule_and_notify_time() {
    let (mut ex, _) = bins();
    let mut e = entry(&ex);
    e.title = "Recycling".into();
    e.set_due(Some(Due::DateTime(at(1, 12, 7, 0))));
    e.repeat = Some(Repeat::every(Freq::Daily, 3));
    e.choose_notify(Some(30));
    save(&mut ex, &e);
    let s = only(&ex);
    assert_eq!(s.title, "Recycling");
    assert_eq!(s.next, Due::DateTime(at(1, 12, 7, 0)));
    assert_eq!(s.repeat.rrule(), "FREQ=DAILY;INTERVAL=3");
    assert_eq!(s.notify, Some(30));
    // A date taken away leaves the series where it was.
    e.due = None;
    save(&mut ex, &e);
    assert_eq!(only(&ex).next, Due::DateTime(at(1, 12, 7, 0)));
}

#[test]
fn never_on_the_entry_or_on_a_copy_ends_the_series_and_so_does_deleting_the_entry() {
    let (ex, seed) = bins();
    let e = entry(&ex);

    let mut never = ex.clone();
    set(&mut never, &e, None);
    assert!(never.series.is_empty());

    let copy = shown(&ex, std::slice::from_ref(&seed)).remove(0);
    let mut never = ex.clone();
    set(&mut never, &copy, None);
    assert!(never.series.is_empty());
    // A copy with another UID than the one it was set on, still under its old mark after a rename.
    let mut other = shown(&ex, &[task("c", "Bins", on(1, 11))]).remove(0);
    other.title = "Bins and glass".into();
    let mut never = ex.clone();
    set(&mut never, &other, None);
    assert!(never.series.is_empty());
    // A new rule on it leaves one series, under its new title.
    let mut again = ex.clone();
    set(&mut again, &other, Some(Repeat::every(Freq::Daily, 1)));
    assert_eq!(only(&again).title, "Bins and glass");

    let mut deleted = ex.clone();
    deleted.forget(&e.uid);
    assert!(deleted.series.is_empty());
    let mut kept = ex.clone();
    kept.forget("seed");
    assert_eq!(kept.series.len(), 1, "deleting a copy leaves the series");

    // And undoing each brings it back.
    deleted.restore(&e.uid, &ex);
    assert_eq!(deleted.series, ex.series);
    deleted.restore(&e.uid, &Extras::default());
    assert!(deleted.series.is_empty());
}

#[test]
fn a_task_saved_without_having_been_given_a_repeat_ends_nothing() {
    let (mut ex, _) = bins();
    // Just arrived from the server with the same title, saved for another reason before any marking.
    save(&mut ex, &task("c", "Bins", on(1, 11)));
    assert_eq!(ex.series.len(), 1);
}

#[test]
fn a_series_ends_with_its_count_and_an_undo_brings_it_back() {
    let mut ex = Extras::default();
    set(
        &mut ex,
        &done("s", "Bins", on(1, 4)),
        Some(Repeat::from_rrule("FREQ=WEEKLY;COUNT=3")),
    );
    assert_eq!(only(&ex).repeat.rrule(), "FREQ=WEEKLY;COUNT=2");
    let mut e = entry(&ex);
    assert!(!e.complete_in(Utc::now(), &New_York));
    save(&mut ex, &e);
    assert_eq!(only(&ex).repeat.rrule(), "FREQ=WEEKLY;COUNT=1");
    let before = entry(&ex);
    let mut last = before.clone();
    assert!(last.complete_in(Utc::now(), &New_York));
    save(&mut ex, &last);
    assert!(ex.series.is_empty());
    save(&mut ex, &before);
    assert_eq!(only(&ex).next, Due::Date(date(1, 18)));
}

#[test]
fn a_finished_copy_on_or_past_the_last_date_ends_the_series() {
    let mut ex = Extras::default();
    set(
        &mut ex,
        &done("s", "Bins", on(1, 4)),
        Some(Repeat::from_rrule("FREQ=WEEKLY;UNTIL=20270118")),
    );
    let last = done("c", "Bins", on(1, 18));
    assert_eq!(entry_due(&ex, std::slice::from_ref(&last)), None);
    let mut after = ex.clone();
    after.catch_up("g", &[last], &New_York);
    assert!(after.series.is_empty());
    assert_eq!(entry_due(&ex, &[done("c", "Bins", on(1, 11))]), on(1, 18));
    // A rule used up by the task it is set on makes nothing.
    let mut none = Extras::default();
    set(
        &mut none,
        &done("s", "Bins", on(1, 4)),
        Some(Repeat::from_rrule("FREQ=WEEKLY;COUNT=1")),
    );
    assert!(none.series.is_empty());
}

#[test]
fn a_month_end_series_returns_to_the_31st() {
    let mut ex = Extras::default();
    set(
        &mut ex,
        &task("s", "Rent", on(1, 31)),
        Some(Repeat::every(Freq::Monthly, 1)),
    );
    let mut seen = Vec::new();
    for _ in 0..3 {
        let mut e = entry(&ex);
        assert!(!e.complete_in(Utc::now(), &New_York));
        save(&mut ex, &e);
        ex = Extras::from_text(&ex.to_text());
        seen.push(only(&ex).next.date().to_string());
    }
    assert_eq!(seen, ["2027-02-28", "2027-03-31", "2027-04-30"]);
    // The same through finished copies: January 31 finished, then February 28.
    let mut ex = Extras::default();
    set(
        &mut ex,
        &done("s", "Rent", on(1, 31)),
        Some(Repeat::every(Freq::Monthly, 1)),
    );
    ex.catch_up("g", &[done("c", "Rent", on(2, 28))], &New_York);
    assert_eq!(only(&ex).next, Due::Date(date(3, 31)));
}

#[test]
fn a_timed_series_keeps_its_clock_time_across_a_daylight_saving_change() {
    // New York moves its clocks on March 14, when 02:30 does not exist.
    let mut ex = Extras::default();
    let t = task("s", "Pill", Some(Due::DateTime(at(3, 13, 2, 30))));
    // 09:00 on March 15 is 13:00 UTC once the clocks have moved, and was 14:00 UTC before.
    set(&mut ex, &t, Some(Repeat::every(Freq::Daily, 1)));
    let mut seen = Vec::new();
    for _ in 0..2 {
        let mut e = entry(&ex);
        e.complete_in(Utc::now(), &New_York);
        save(&mut ex, &e);
        seen.push(only(&ex).next);
    }
    assert_eq!(
        seen,
        [
            Due::DateTime(at(3, 14, 2, 30)),
            Due::DateTime(at(3, 15, 2, 30))
        ]
    );
    let mut ex = Extras::default();
    let t = task("s", "Pill", Some(Due::DateTime(at(3, 13, 9, 0))));
    set(
        &mut ex,
        &t,
        Some(Repeat::from_rrule("FREQ=DAILY;UNTIL=20270315T130000Z")),
    );
    let mut e = entry_after(&ex, &New_York);
    assert!(!e.complete_in(Utc::now(), &New_York), "March 14");
    assert!(
        !e.complete_in(Utc::now(), &New_York),
        "March 15 is the moment UNTIL names"
    );
    assert_eq!(e.due, Some(Due::DateTime(at(3, 15, 9, 0))));
    assert!(e.complete_in(Utc::now(), &New_York));
}

/// The series' entry with no copy read.
fn entry_after(ex: &Extras, here: &Tz) -> Task {
    let mut v = Vec::new();
    ex.show("g", &mut v, here);
    v.remove(0)
}

#[test]
fn the_entry_reaches_no_list() {
    let (mut ex, _) = bins();
    let e = entry(&ex);
    assert_eq!(write_todo(&e), "");
    assert_eq!(write_todo_in(&e, &New_York), "");
    let sent = ex.strip(&e, &GOOGLE);
    assert_eq!(write_todo(&sent), "");
    let mut memory = MemoryStore::new();
    let list = memory.add_list("G", None, "x", GOOGLE);
    let dir = tempfile::tempdir().unwrap();
    let mut files = FileStore::open(dir.path()).unwrap();
    let file_list = files.create_list("Home", None).unwrap();
    for (store, list) in [
        (&mut memory as &mut dyn TaskStore, list),
        (&mut files, file_list),
    ] {
        let mut e = e.clone();
        e.list.clone_from(&list);
        assert!(store.save(&e).is_err());
        assert!(store.tasks(&list).unwrap().is_empty());
    }
    // Saving it where repeats are stored leaves the series alone.
    let before = ex.clone();
    let mut e = e;
    e.title = "Elsewhere".into();
    let _ = ex.strip(&e, &Caps::FULL);
    assert_eq!(ex, before);
    assert!(!is_entry("seed") && !is_entry("abc@google.com"));
}

#[test]
fn a_series_is_written_with_keys_every_program_keeps() {
    let mut ex = Extras::default();
    let mut t = task("s", "50% off\ncheck", Some(Due::DateTime(at(1, 31, 9, 5))));
    t.notify = Some(15);
    set(&mut ex, &t, Some(Repeat::every(Freq::Monthly, 1)));
    let mut e = entry(&ex);
    e.complete_in(Utc::now(), &New_York);
    save(&mut ex, &e);
    assert_eq!(
        ex.to_text(),
        "task=followed-series:s\ndue=20270228T090500\nrepeat=FREQ=MONTHLY\nnotify=15\n\
         section=50%25 off%0Acheck\norder=31\ncollapsed=1\nparent=g\n\n\
         task=s\ndue=20270131T090500\nnotify=15\n\n"
    );
    assert_eq!(Extras::from_text(&ex.to_text()), ex);
    // A date alone.
    let (ex, _) = bins();
    assert_eq!(
        ex.to_text(),
        "task=followed-series:seed\ndue=20270111T000000\nrepeat=FREQ=WEEKLY\nsection=Bins\nparent=g\n\n"
    );
    assert_eq!(Extras::from_text(&ex.to_text()), ex);
}

fn catch_up(path: &Path, tasks: &[Task]) -> Extras {
    Extras::update(path, |x| x.catch_up("g", tasks, &New_York)).unwrap()
}

#[test]
fn programs_writing_at_once_move_a_series_once_and_keep_each_others() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.txt");
    Extras::update(&path, |x| {
        set(
            x,
            &done("s", "Bins", on(1, 4)),
            Some(Repeat::from_rrule("FREQ=WEEKLY;COUNT=9")),
        );
    })
    .unwrap();
    let read = [done("c", "Bins", on(1, 11))];
    std::thread::scope(|s| {
        for w in 0..4 {
            let (path, read) = (&path, &read);
            s.spawn(move || {
                for n in 0..10 {
                    catch_up(path, read);
                    Extras::update(path, |x| {
                        let t = task(&format!("{w}-{n}"), &format!("t {w} {n}"), on(2, 1));
                        set(x, &t, Some(weekly()));
                    })
                    .unwrap();
                }
            });
        }
    });
    let all = Extras::load(&path).unwrap();
    assert_eq!(all.series.len(), 41);
    let bins = all.series("followed-series:s").unwrap();
    assert_eq!(bins.next, Due::Date(date(1, 18)));
    assert_eq!(bins.repeat.rrule(), "FREQ=WEEKLY;COUNT=7");
}

fn dates(v: &[Due]) -> Vec<String> {
    v.iter().map(|d| d.date().to_string()).collect()
}

#[test]
fn later_dates_count_down_and_keep_the_day_of_a_month_end() {
    let mut t = task("r", "Rent", on(1, 31));
    t.repeat = Some(Repeat::from_rrule("FREQ=MONTHLY;COUNT=4"));
    assert_eq!(
        dates(&later_dates(&t, date(1, 1), date(12, 1), 100, &New_York)),
        ["2027-02-28", "2027-03-31", "2027-04-30"]
    );
    assert_eq!(t.repeat.unwrap().rrule(), "FREQ=MONTHLY;COUNT=4");
}

fn timed(m: u32, d: u32, h: u32, min: u32) -> Option<Due> {
    Some(Due::DateTime(at(m, d, h, min)))
}

/// A weekly series "Bins", next on January 11 at 9:00 with a notify 15 minutes before, and the open copy the
/// server hands out for that date, which has a date alone.
fn reminding() -> (Extras, Task) {
    let (mut ex, _) = bins();
    let mut e = entry(&ex);
    e.due = timed(1, 11, 9, 0);
    e.notify = Some(15);
    save(&mut ex, &e);
    (ex, task("copy", "Bins", on(1, 11)))
}

fn copy_shown(ex: &Extras, copy: &Task) -> Task {
    let v = shown(ex, std::slice::from_ref(copy));
    v.into_iter().find(|t| t.uid == copy.uid).expect("the copy")
}

/// What the next run of a program shows for the copy as the server holds it.
fn again(ex: &Extras, mut copy: Task) -> Task {
    ex.apply(&mut copy, &GOOGLE);
    copy_shown(ex, &copy)
}

#[test]
fn an_open_copy_shows_the_series_time_and_notify_on_its_own_date() {
    let (ex, mut copy) = reminding();
    copy.due = on(1, 13);
    let t = copy_shown(&ex, &copy);
    assert_eq!((t.due, t.notify), (timed(1, 13, 9, 0), Some(15)));
}

#[test]
fn a_new_time_or_notify_on_a_copy_is_the_series_from_then_on() {
    let (mut ex, copy) = reminding();
    let mut t = copy_shown(&ex, &copy);
    t.due = timed(1, 11, 18, 0);
    t.notify = Some(60);
    save(&mut ex, &t);
    assert_eq!(only(&ex).next, Due::DateTime(at(1, 11, 18, 0)));
    assert_eq!(only(&ex).notify, Some(60));
    // Another repeat for the same list and title takes the place of this one.
    let again = Some(Repeat::every(Freq::Monthly, 1));
    set(&mut ex, &task("x", "bins", on(1, 7)), again);
    assert_eq!(only(&ex).repeat.rrule(), "FREQ=MONTHLY");
}

#[test]
fn saving_a_copy_sends_and_keeps_nothing_it_was_given() {
    let (mut ex, copy) = reminding();
    let mut t = copy_shown(&ex, &copy);
    t.title = "Bins".into();
    t.flagged = true;
    let before = only(&ex).clone();
    // A list that stores a time and a notify time is not sent them either.
    let caps = Caps {
        due_time: true,
        notify: true,
        ..GOOGLE
    };
    for caps in [GOOGLE, caps] {
        let sent = ex.strip_on(&t, &caps, date(1, 6), &New_York);
        assert_eq!((sent.due, sent.notify), (on(1, 11), None));
    }
    assert_eq!(*only(&ex), before);
    ex.series.clear();
    let t = again(&ex, copy);
    assert_eq!((t.due, t.notify), (on(1, 11), None));
}
