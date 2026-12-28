//! Saves of a series with changed days on a server that changes those days by itself when the series is written, as
//! Google Calendar does: the `spread` mode of the made-up server. The calendar must show the same as on any other
//! server, and as before after an Undo. On the private EDS of `tools/test-eds.sh`. Run with `tools/test-eds.sh test`.

mod common;

use chrono::Duration;
use common::gym::{Place, gym, remote};
use common::{draft, utc};
use eds_calendar::{Draft, Event, Repeat, Saved, Scope};

#[derive(Clone, Copy, Debug)]
enum Edit {
    Hour,
    DayLater,
    Title,
    /// An hour later from the 10th on, with another title.
    Following,
}

fn put(at: &Place) {
    let saved = Saved {
        components: gym("gym", ""),
        ..Default::default()
    };
    at.client.restore_event(&at.source, &saved).unwrap();
}

/// The event as it is opened for `edit`, what it reaches, and the draft.
fn opened(at: &Place, edit: Edit) -> (Event, Scope, Draft) {
    let (day, scope) = match edit {
        Edit::Following => (10, Scope::Following),
        _ => (8, Scope::All),
    };
    let e = at.on("gym", day);
    let later = match edit {
        Edit::Hour | Edit::Following => 60,
        Edit::DayLater => 24 * 60,
        Edit::Title => 0,
    };
    let start = e.start + Duration::minutes(later);
    let title = match edit {
        Edit::Title | Edit::Following => "New",
        _ => "Gym",
    };
    let mut d = draft(title, start, start + e.duration);
    d.location = "Hall".into();
    d.description = String::new();
    d.repeat = Repeat::Unchanged;
    (e, scope, d)
}

fn save(at: &Place, edit: Edit) -> Saved {
    let (e, scope, d) = opened(at, edit);
    let saved = at.client.modify_event_saving(&at.source, &e, scope, &d);
    saved
        .unwrap_or_else(|f| panic!("{edit:?}: {f}"))
        .unwrap_or_else(|| panic!("{edit:?}: no way back"))
}

/// Every day of March that the calendar shows but `other`, with its hours and texts.
fn shown(at: &Place) -> Vec<String> {
    let zone = chrono_tz::America::New_York;
    let read = at
        .rig
        .client()
        .read_calendar(&at.source, zone, utc(2027, 3, 1), utc(2027, 4, 1));
    let mut all: Vec<String> = read
        .unwrap()
        .events
        .iter()
        .filter(|e| e.uid != "other")
        .map(|e| {
            let end = e.start + e.duration;
            let texts = [&*e.summary, &*e.location, &*e.description].join("/");
            format!(
                "{}-{} {texts}",
                e.start.format("%d %H:%M"),
                end.format("%H:%M")
            )
        })
        .collect();
    all.sort();
    all
}

/// What EDS shows is what the server holds, and no extra date is left there.
fn settled(at: &Place, what: &str) {
    let held = at.held("gym");
    assert_eq!(held, at.stored("gym"), "{what}");
    assert!(
        !held.iter().any(|t| t.contains("RDATE")),
        "{what}: {held:?}"
    );
}

#[test]
fn saves_one_after_the_other_go_back_one_by_one() {
    let at = remote();
    at.control("spread", Some(""));
    put(&at);
    let mut states = vec![shown(&at)];
    let mut ways = Vec::new();
    for edit in [Edit::Hour, Edit::Title] {
        let e = match edit {
            Edit::Hour => save(&at, edit),
            _ => {
                let mut first = at
                    .client
                    .read_calendar(
                        &at.source,
                        chrono_tz::America::New_York,
                        utc(2027, 3, 8),
                        utc(2027, 3, 9),
                    )
                    .unwrap()
                    .events;
                let e = first.remove(0);
                let mut d = draft("New", e.start, e.start + e.duration);
                d.location = "Hall".into();
                d.repeat = Repeat::Unchanged;
                let saved = at
                    .client
                    .modify_event_saving(&at.source, &e, Scope::All, &d);
                saved.unwrap().unwrap()
            }
        };
        ways.push(e);
        states.push(shown(&at));
    }
    assert!(
        states[2].contains(&"11 16:00-17:00 Eleven/Hall/".to_string()),
        "{states:?}"
    );
    assert!(
        states[2].contains(&"16 16:00-17:00 New/Hall/".to_string()),
        "{states:?}"
    );
    // The versions of an older change are gone, so only the last one goes back.
    at.client.restore_event(&at.source, &ways[1]).unwrap();
    assert_eq!(shown(&at), states[1]);
    settled(&at, "undo of the title");
}

/// How many writes `f` takes.
fn counted<T>(at: &Place, f: impl FnOnce() -> T) -> (T, usize) {
    at.rig.fail_write(1000);
    let done = f();
    let writes = 999 - at.rig.writes_left();
    at.rig.clear_fault();
    (done, writes)
}

/// A write that fails, at each point of a save and of its Undo: the event ends as it was.
#[test]
fn a_save_or_an_undo_that_fails_half_way_leaves_the_event_as_it_was() {
    let at = remote();
    at.control("spread", Some(""));
    for edit in [Edit::Hour, Edit::DayLater, Edit::Title, Edit::Following] {
        put(&at);
        let before = shown(&at);
        let (saved, writes) = counted(&at, || save(&at, edit));
        let restore = |saved: &Saved| at.client.restore_event_saving(&at.source, saved);
        let (done, back) = counted(&at, || restore(&saved));
        done.unwrap();
        assert!(writes > 1 && back > 1, "{edit:?}: {writes}, {back}");
        for nth in 1..=writes {
            let what = format!("{edit:?}, write {nth} of {writes}");
            at.rig.fail_write(nth);
            let (e, scope, d) = opened(&at, edit);
            let failed = at.client.modify_event_saving(&at.source, &e, scope, &d);
            // It takes fewer writes when the server has brought days back before.
            if at.rig.clear_fault() {
                restore(&failed.unwrap().unwrap()).unwrap();
                continue;
            }
            let failed = failed.expect_err(&what);
            assert!(failed.kept.is_none(), "{what}: {failed}");
            assert_eq!(shown(&at), before, "{what}");
            settled(&at, &what);
        }
        for nth in 1..=back {
            let what = format!("undo of {edit:?}, write {nth} of {back}");
            let saved = save(&at, edit);
            at.rig.fail_write(nth);
            restore(&saved).unwrap_or_else(|f| panic!("{what}: {f}"));
            at.rig.clear_fault();
            assert_eq!(shown(&at), before, "{what}");
            settled(&at, &what);
        }
        at.remove("gym");
    }
}

/// The event with these days changed: each at 15:00 with a title and notes of its own.
fn put_days(at: &Place, days: &[u32]) {
    let all = gym("gym", "");
    let mut components = vec![all[0].clone()];
    components.extend(days.iter().map(|day| {
        let text = all[1].replace("20270311T", &format!("202703{day:02}T"));
        text.replace("Eleven", &format!("Own {day}"))
            .replace("X-DAY:11", &format!("DESCRIPTION:Notes {day}"))
    }));
    let saved = Saved {
        components,
        ..Default::default()
    };
    at.client.restore_event(&at.source, &saved).unwrap();
}

/// An hour or a day later from the day `from` on, or for all with the 8th; the days changed in the event.
const MOVES: [(u32, i64, &[u32]); 8] = [
    (8, 1, &[11]),
    (8, 1, &[11, 14]),
    (8, 1, &[11, 12, 16]),
    (8, 24, &[11]),
    (8, 24, &[11, 14]),
    (8, 24, &[11, 12, 16]),
    (13, 1, &[10, 11, 14, 16]),
    (13, 24, &[10, 11, 14, 16]),
];

fn move_from(at: &Place, from: u32, hours: i64) -> Saved {
    let e = at.on("gym", from);
    let start = e.start + Duration::hours(hours);
    let mut d = draft("Gym", start, start + e.duration);
    d.location = "Hall".into();
    d.repeat = Repeat::Unchanged;
    let scope = if from == 8 {
        Scope::All
    } else {
        Scope::Following
    };
    let saved = at.client.modify_event_saving(&at.source, &e, scope, &d);
    saved.unwrap().expect("a way back")
}

#[test]
fn a_move_with_one_or_more_changed_days_goes_through_and_back() {
    let mut ordinary = Vec::new();
    for spread in [None, Some(""), Some("over")] {
        let at = remote();
        if spread.is_some() {
            at.control("spread", spread);
        }
        for (nth, (from, hours, days)) in MOVES.into_iter().enumerate() {
            let what = format!("{hours} hours from the {from}, {days:?}, spread {spread:?}");
            put_days(&at, days);
            let before = shown(&at);
            let saved = move_from(&at, from, hours);
            let now = shown(&at);
            for day in days {
                let to = if *day < from {
                    *day
                } else {
                    day + hours as u32 / 24
                };
                let hour = if *day >= from && hours == 1 { 16 } else { 15 };
                let line = format!(
                    "{to:02} {hour}:00-{}:00 Own {day}/Hall/Notes {day}",
                    hour + 1
                );
                assert!(now.contains(&line), "{what}: {line} in {now:?}");
            }
            match spread {
                None => ordinary.push(now),
                Some(_) => assert_eq!(now, ordinary[nth], "{what}"),
            }
            at.client
                .restore_event(&at.source, &saved)
                .unwrap_or_else(|e| panic!("{what}: undo: {e}"));
            assert_eq!(shown(&at), before, "{what}: undo");
            settled(&at, &what);
            at.remove("gym");
        }
    }
}
