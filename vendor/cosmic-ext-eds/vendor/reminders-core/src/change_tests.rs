use chrono::Utc;
use chrono_tz::America::New_York;

use super::*;

const TEXT: &str = "BEGIN:VTODO\r\nUID:t\r\nDTSTAMP:20270301T080000Z\r\nCREATED:20270301T080000Z\r\n\
SUMMARY:Pay the bill\r\nDESCRIPTION:At the desk\r\nDUE;TZID=America/New_York:20270310T090000\r\n\
RRULE:FREQ=WEEKLY\r\nX-OTHER;X-A=\"b:c\":one\\, two\r\nSTATUS:NEEDS-ACTION\r\n\
BEGIN:VALARM\r\nUID:alarm-1\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:-PT30M\r\nEND:VALARM\r\nEND:VTODO\r\n";
const PLAIN: &str = "BEGIN:VTODO\r\nUID:t\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Pay the bill\r\n\
DUE;VALUE=DATE:20270310\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\n";

fn task(text: &str) -> Task {
    ical::parse_todo_in(text, &New_York).unwrap()
}

fn edit(text: &str, f: impl FnOnce(&mut Task)) -> Change {
    edit_in(text, &Extras::default(), Caps::FULL, f)
}

fn edit_in(text: &str, kept: &Extras, caps: Caps, f: impl FnOnce(&mut Task)) -> Change {
    let mut base = task(text);
    kept.apply(&mut base, &caps);
    let mut wanted = base.clone();
    f(&mut wanted);
    let sent = kept.clone().strip(&wanted, &caps);
    Change::new(&base, &wanted, sent, kept.clone(), caps).unwrap()
}

fn check_off(t: &mut Task) {
    t.complete_in(Utc::now(), &New_York);
}

/// The lines of the text to write that start with one of `names`.
fn lines(m: &Merged, names: &[&str]) -> Vec<String> {
    let text = m.ics.as_ref().expect("there is something to write");
    let text = text.replace("\r\n ", "");
    let own = text
        .lines()
        .filter(|l| names.iter().any(|n| l.starts_with(n)));
    own.map(str::to_string).collect()
}

#[test]
fn a_change_puts_its_own_field_on_the_task_as_it_is_now() {
    let c = edit(TEXT, |t| t.title = "Pay the gas bill".into());
    let now = TEXT
        .replace("At the desk", "By phone")
        .replace("20270310T090000", "20270312T110000")
        .replace("one\\, two", "three\\; four")
        .replace("-PT30M", "-PT1H")
        .replace("END:VTODO", "PRIORITY:3\r\nX-NEW:1\r\nEND:VTODO");
    let m = c.onto(&now, &New_York).unwrap();
    assert!(m.news);
    let names = [
        "SUMMARY", "DESC", "DUE", "RRULE", "X-", "PRIORITY", "UID", "TRIGGER",
    ];
    assert_eq!(
        lines(&m, &names),
        [
            "UID:t",
            "SUMMARY:Pay the gas bill",
            "DESCRIPTION:By phone",
            "DUE;TZID=America/New_York:20270312T110000",
            "PRIORITY:3",
            "RRULE:FREQ=WEEKLY",
            "X-OTHER;X-A=\"b:c\":three\\; four",
            "X-NEW:1",
            "UID:alarm-1",
            "TRIGGER;RELATED=END:-PT1H",
        ]
    );
}

#[test]
fn every_field_is_carried_over_and_refused_when_both_changed_it() {
    type Edit = fn(&mut Task);
    let cases: [(&str, Edit, Edit); 11] = [
        ("title", |t| t.title = "A".into(), |t| t.title = "B".into()),
        ("notes", |t| t.notes = "A".into(), |t| t.notes = "B".into()),
        ("state", check_off, |t| {
            t.status = crate::model::Status::Cancelled
        }),
        (
            "when",
            |t| t.due = t.due.map(|d| Due::Date(d.date())),
            |t| t.due = None,
        ),
        ("alert", |t| t.notify = Some(5), |t| t.notify = Some(10)),
        (
            "priority",
            |t| t.priority = Priority::High,
            |t| t.priority = Priority::Low,
        ),
        (
            "tags",
            |t| t.tags = vec!["a".into()],
            |t| t.tags = vec!["b".into()],
        ),
        (
            "section",
            |t| t.section = Some("A".into()),
            |t| t.section = Some("B".into()),
        ),
        (
            "parent",
            |t| t.parent = Some("a".into()),
            |t| t.parent = Some("b".into()),
        ),
        ("order", |t| t.order = Some(1), |t| t.order = Some(2)),
        ("flag", |t| t.flagged = true, |t| t.flagged = true),
    ];
    // Due at a time, so that a date alone is a change.
    let text = PLAIN.replace("DUE;VALUE=DATE:20270310", "DUE:20270310T090000");
    let of = |f: Edit| {
        let mut t = task(&text);
        f(&mut t);
        ical::write_todo_in(&t, &New_York)
    };
    for (name, mine, theirs) in cases {
        let c = edit(&text, mine);
        let now = if name == "flag" {
            text.clone()
        } else {
            of(theirs)
        };
        if name != "flag" {
            assert_eq!(c.onto(&now, &New_York).unwrap_err(), Refused, "{name}");
        }
        // Beside a change of the notes, or of the title for the notes themselves.
        let other: Edit = match name {
            "notes" => |t| t.title = "Other".into(),
            _ => |t| t.notes = "Other".into(),
        };
        let m = c.onto(&of(other), &New_York).unwrap();
        let written = task(m.ics.as_ref().unwrap());
        let mut both = task(&of(other));
        mine(&mut both);
        for f in FIELDS {
            assert!(f.same(&written, &both), "{name}: {f:?}");
        }
        // Someone did the very same.
        let m = c.onto(&of(mine), &New_York).unwrap();
        assert_eq!(m.ics, None, "{name}");
    }
}

#[test]
fn a_check_off_does_not_skip_a_date_that_someone_else_moved_past() {
    let c = edit(TEXT, check_off);
    // Alone, it moves on by a week.
    let m = c.onto(TEXT, &New_York).unwrap();
    assert_eq!(
        lines(&m, &["DUE"]),
        ["DUE;TZID=America/New_York:20270317T090000"]
    );
    // Another device has done so, and a server wrote its rule in another way.
    let moved = TEXT
        .replace("20270310T090000", "20270317T090000")
        .replace("FREQ=WEEKLY", "INTERVAL=1;FREQ=WEEKLY");
    let m = c.onto(&moved, &New_York).unwrap();
    assert_eq!(m.ics, None);
    assert_eq!(m.task.due, task(&moved).due);
    // Twice, to another day, or finished for good, or with another rule.
    for other in [
        TEXT.replace("20270310T090000", "20270324T090000"),
        TEXT.replace("NEEDS-ACTION", "COMPLETED"),
        TEXT.replace("WEEKLY", "DAILY"),
        TEXT.replace("RRULE:FREQ=WEEKLY\r\n", ""),
    ] {
        assert_eq!(c.onto(&other, &New_York).unwrap_err(), Refused, "{other}");
    }
}

#[test]
fn a_plain_task_that_got_a_repeat_is_not_finished_for_good() {
    let c = edit(PLAIN, check_off);
    let now = PLAIN.replace("STATUS", "RRULE:FREQ=DAILY\r\nSTATUS");
    assert_eq!(c.onto(&now, &New_York).unwrap_err(), Refused);
    // Another day is no reason: it is done.
    let m = c.onto(&PLAIN.replace("20270310", "20270312"), &New_York);
    let m = m.unwrap();
    let names = ["DUE", "STATUS"];
    assert_eq!(
        lines(&m, &names),
        ["STATUS:COMPLETED", "DUE;VALUE=DATE:20270312"]
    );
}

#[test]
fn an_undo_leaves_a_task_that_anyone_changed_since() {
    let before = task(PLAIN);
    let mut left = before.clone();
    check_off(&mut left);
    let undo = Change::new(
        &left,
        &before,
        before.clone(),
        Extras::default(),
        Caps::FULL,
    );
    let undo = undo.unwrap().undoing();
    let now = ical::write_todo_in(&left, &New_York);
    let m = undo.onto(&now, &New_York).unwrap();
    assert_eq!(lines(&m, &["STATUS", "COMPLETED"]), ["STATUS:NEEDS-ACTION"]);
    let renamed = now.replace("the bill", "all bills");
    assert_eq!(undo.onto(&renamed, &New_York).unwrap_err(), Refused);
    let flagged = now.replace("END:VTODO", "X-PINNED:true\r\nEND:VTODO");
    assert_eq!(undo.onto(&flagged, &New_York).unwrap_err(), Refused);
    // Its place in the list, and what no one sees, stay as they are now.
    let sorted = now.replace("END:VTODO", "X-APPLE-SORT-ORDER:7\r\nX-NEW:1\r\nEND:VTODO");
    let m = undo.onto(&sorted, &New_York).unwrap();
    assert_eq!(lines(&m, &["X-"]), ["X-APPLE-SORT-ORDER:7", "X-NEW:1"]);
}

#[test]
fn a_new_task_is_still_the_same_when_its_list_stored_less_of_it() {
    let new = task(&TEXT.replace("STATUS", "PRIORITY:1\r\nCATEGORIES:home\r\nSTATUS"));
    let none = Extras::default();
    let still = |text: &str| is_still(&new, text, &none, &Caps::FULL, &New_York);
    assert!(still(TEXT));
    let less = PLAIN.replace("STATUS", "DESCRIPTION:At the desk\r\nSTATUS");
    assert!(still(&less));
    assert!(!still(&less.replace("20270310", "20270311")));
    assert!(!still(&less.replace("At the desk", "By phone")));
    assert!(!still(&less.replace("STATUS", "PRIORITY:9\r\nSTATUS")));
    assert!(!still(&less.replace("NEEDS-ACTION", "COMPLETED")));
}

/// A Google list stores the date alone; the time of day is kept on this computer.
#[test]
fn a_time_kept_here_is_not_put_on_a_date_that_moved() {
    let caps = Caps::DATE_ONLY;
    let kept = Extras::from_text("task=t\ndue=20270310T090000\nmade=1\n");
    let eleven = |t: &mut Task| {
        let day = t.due.unwrap().date();
        t.due = Some(Due::DateTime(day.and_hms_opt(11, 0, 0).unwrap()));
    };
    let c = edit_in(PLAIN, &kept, caps, eleven);
    // Nothing of it is the server's.
    assert_eq!(c.onto(PLAIN, &New_York).unwrap().ics, None);
    let moved = PLAIN.replace("20270310", "20270312");
    assert_eq!(c.onto(&moved, &New_York).unwrap_err(), Refused);
    // A title goes there alone, without what the list cannot store.
    let c = edit_in(PLAIN, &kept, caps, |t| t.title = "New".into());
    let m = c.onto(PLAIN, &New_York).unwrap();
    assert_eq!(
        lines(&m, &["SUMMARY", "DUE"]),
        ["SUMMARY:New", "DUE;VALUE=DATE:20270310"]
    );
}

#[test]
fn a_repeat_made_here_for_a_google_task_moves_once() {
    let caps = Caps::DATE_ONLY;
    let kept = Extras::from_text("task=t\nrepeat=FREQ=WEEKLY\nmade=1\n");
    let c = edit_in(PLAIN, &kept, caps, check_off);
    let m = c.onto(PLAIN, &New_York).unwrap();
    assert_eq!(lines(&m, &["DUE", "RRULE"]), ["DUE;VALUE=DATE:20270317"]);
    let moved = PLAIN.replace("20270310", "20270317");
    assert_eq!(c.onto(&moved, &New_York).unwrap().ics, None);
}

#[test]
fn a_time_from_a_followed_series_is_not_the_tasks_own() {
    let caps = Caps::DATE_ONLY;
    let kept = Extras::from_text(
        "task=followed-series:seed\ndue=20270310T090000\nrepeat=FREQ=WEEKLY\nnotify=15\n\
         section=Pay the bill\ncollapsed=1\nparent=list\n",
    );
    let mut copy = task(PLAIN);
    copy.list = "list".into();
    let mut all = vec![copy];
    kept.show("list", &mut all, &New_York);
    let base = all.into_iter().find(|t| t.uid == "t").unwrap();
    assert!(base.followed.is_some() && base.notify == Some(15));
    let mut wanted = base.clone();
    wanted.complete_in(Utc::now(), &New_York);
    let sent = kept.clone().strip(&wanted, &caps);
    let c = Change::new(&base, &wanted, sent, kept, caps).unwrap();
    let m = c.onto(PLAIN, &New_York).unwrap();
    let names = ["STATUS", "DUE", "BEGIN:VALARM", "RRULE"];
    assert_eq!(
        lines(&m, &names),
        ["STATUS:COMPLETED", "DUE;VALUE=DATE:20270310"]
    );
    assert!(!m.news);
}
