//! Moving a repeating event to another calendar together with an edit, on the private EDS of
//! `tools/test-eds.sh`: what goes over, Undo, and moves that fail half way. Run with `tools/test-eds.sh test`.

mod common;

use chrono::Duration;
use common::gym::{Place, gym, local, plain, remote};
use common::{draft, source};
use eds_calendar::{Draft, Failed, Repeat, Saved, Scope, Source};

/// Every second day at 10:00, renamed: the 11th goes, the 12th and the 16th stay.
fn change(d: &mut Draft) {
    d.summary = "Yoga".into();
    d.repeat = Repeat::Other("FREQ=DAILY;INTERVAL=2".into());
}

fn send(at: &Place, from: &Source, to: &Source) -> Result<Option<Saved>, Failed> {
    let e = at.on("gym", 8);
    let mut d = draft(&e.summary, e.start, e.start + Duration::hours(1));
    d.location = e.location.clone();
    change(&mut d);
    at.client.move_event_saving(from, to, &e, &d, true)
}

fn in_calendar(at: &Place, source: &Source) -> Vec<String> {
    let c = at.rig.client();
    plain(&c.snapshot_event(source, "gym").unwrap().components)
}

/// What the edit leaves, by hand.
fn moved() -> Vec<String> {
    let days = gym("gym", "");
    let series = days[0]
        .replace("SUMMARY:Gym", "SUMMARY:Yoga")
        .replace("FREQ=DAILY;UNTIL=20270319T130000Z", "FREQ=DAILY;INTERVAL=2")
        // The 9th is no day of the new rule.
        .replace("EXDATE;TZID=America/New_York:20270309T090000\r\n", "");
    // The 16th had the title of the edited one, the 12th one of its own.
    let last = days[3].replace("SUMMARY:Gym", "SUMMARY:Yoga");
    plain(&[series, days[2].clone(), last])
}

fn personal(at: &Place) -> Source {
    source(&at.client.sources().unwrap(), "Personal")
}

#[test]
fn undo_of_a_move_leaves_an_event_that_changed_since() {
    let at = local();
    let to = personal(&at);
    at.add("gym", "");
    let saved = send(&at, &at.source, &to).unwrap().unwrap();
    let held = at.client.read_calendar(
        &to,
        chrono_tz::America::New_York,
        common::utc(2027, 3, 1),
        common::utc(2027, 3, 9),
    );
    let first = held.unwrap().events.into_iter().find(|e| e.uid == "gym");
    let first = first.unwrap();
    let d = draft("Swim", first.start, first.start + first.duration);
    at.client
        .modify_event(&to, &first, Scope::This, &d)
        .unwrap();
    let there = in_calendar(&at, &to);
    let refused = at.client.restore_event_saving(&at.source, &saved);
    assert_eq!(refused.unwrap_err().error.0, "changed");
    assert_eq!(in_calendar(&at, &to), there);
    assert_eq!(in_calendar(&at, &at.source), [""; 0]);
}

/// Ends a move that failed: with what it kept, if the move could not be taken back at once.
fn settle(at: &Place, from: &Source, to: &Source, failed: &Failed) {
    // The calendar it leaves has every day of it at any time.
    assert_eq!(in_calendar(at, from), plain(&gym("gym", "")), "{failed}");
    if let Some(kept) = &failed.kept {
        at.client.restore_event(from, kept).unwrap();
    }
    assert_eq!(in_calendar(at, from), plain(&gym("gym", "")), "{failed}");
    assert_eq!(in_calendar(at, to), [""; 0], "{failed}");
}

#[test]
fn a_move_to_a_server_that_refuses_leaves_the_event_where_it_was() {
    let at = remote();
    let from = source(&at.client.sources().unwrap(), "Work");
    let place = Place {
        source: from.clone(),
        ..at
    };
    let to = source(&place.client.sources().unwrap(), "Server");
    let allow = place.server.as_ref().unwrap().dir.join("allow");
    let saved = Saved {
        components: gym("gym", ""),
        ..Default::default()
    };
    place.client.restore_event(&from, &saved).unwrap();
    // The series and its two days are three writes.
    for after in 0..3 {
        std::fs::write(&allow, after.to_string()).unwrap();
        let failed = send(&place, &from, &to).unwrap_err();
        std::fs::remove_file(&allow).unwrap();
        println!(
            "ROW | move with a new rule | the new calendar refuses after {after} of 3 | failed, {} | old |",
            if failed.kept.is_some() {
                "Restore"
            } else {
                "put back"
            }
        );
        settle(&place, &from, &to, &failed);
    }
    send(&place, &from, &to).unwrap().unwrap();
    assert_eq!(in_calendar(&place, &to), moved());
}

#[test]
fn a_move_survives_an_eds_that_dies_before_any_write() {
    let at = local();
    let to = personal(&at);
    at.add("gym", "");
    // Three writes there, and the removal here.
    for nth in 1..=4 {
        at.rig.kill_before_write(nth);
        let r = send(&at, &at.source, &to);
        assert!(!at.rig.clear_fault(), "{nth}");
        println!(
            "ROW | move with a new rule | EDS killed before write {nth} of 4 | failed, {} | old |",
            if r.as_ref().unwrap_err().kept.is_some() {
                "Restore"
            } else {
                "put back"
            }
        );
        settle(&at, &at.source, &to, &r.unwrap_err());
    }
    let saved = send(&at, &at.source, &to).unwrap().unwrap();
    at.client.restore_event(&at.source, &saved).unwrap();
    assert_eq!(in_calendar(&at, &at.source), plain(&gym("gym", "")));
    assert_eq!(in_calendar(&at, &to), [""; 0]);
}
