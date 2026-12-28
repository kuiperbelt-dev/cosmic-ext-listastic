//! What a server does with a save, and what the calendar holds before a Restore, on the private EDS of
//! `tools/test-eds.sh`: servers that leave out or refuse changed days, events changed since a failed save, and
//! the removal of one changed day. Run with `tools/test-eds.sh test`.

mod common;

use chrono::Duration;
use common::draft;
use common::gym::{Place, gym, local, plain, remote};
use eds_calendar::{Failed, Repeat, Saved, Scope};

fn an_hour_later(at: &Place, uid: &str) -> Result<Option<Saved>, Failed> {
    let e = at.on(uid, 8);
    let hour = Duration::hours(1);
    let mut d = draft(&e.summary, e.start + hour, e.start + e.duration + hour);
    d.location = e.location.clone();
    d.repeat = Repeat::Unchanged;
    at.client
        .modify_event_saving(&at.source, &e, Scope::All, &d)
}

/// Changes the server's copy of `uid`, as another device does, and lets EDS fetch it.
fn elsewhere(at: &Place, uid: &str, change: impl Fn(&str) -> Option<String>) {
    let files = std::fs::read_dir(at.dir()).unwrap();
    let file = files
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ics"))
        .find(|p| {
            let text = std::fs::read_to_string(p).unwrap();
            text.contains(&format!("UID:{uid}\r"))
        })
        .unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    match change(&text) {
        Some(new) => {
            assert_ne!(new, text);
            std::fs::write(&file, new).unwrap();
        }
        None => std::fs::remove_file(&file).unwrap(),
    }
    fetched(at, uid);
}

/// Has EDS fetch the calendar, until it holds what the server does.
fn fetched(at: &Place, uid: &str) {
    at.client.refresh(&at.source).unwrap();
    common::wait("fetch", || (at.stored(uid) == at.held(uid)).then_some(()));
}

/// Leaves `uid` half changed: the server takes two writes and is away until the tries end.
fn half_saved(at: &Place, uid: &str) -> Box<Saved> {
    at.control("allow", Some("2"));
    let failed = an_hour_later(at, uid).unwrap_err();
    at.control("allow", None);
    assert_ne!(at.held(uid), plain(&gym(uid, "")));
    failed.kept.expect("something to put back")
}

fn refused(at: &Place, uid: &str, kept: &Saved) {
    let before = at.held(uid);
    let r = at.client.restore_event_saving(&at.source, kept);
    let failed = r.expect_err(uid);
    assert_eq!((failed.error.0.as_str(), &failed.kept), ("changed", &None));
    assert_eq!(at.held(uid), before);
}

#[test]
fn a_restore_leaves_an_event_that_changed_since() {
    let at = remote();
    // Another title on one day.
    at.add("gym-a", "");
    let kept = half_saved(&at, "gym-a");
    elsewhere(&at, "gym-a", |t| {
        Some(t.replace("SUMMARY:Twelve", "SUMMARY:Phone 555-0100"))
    });
    refused(&at, "gym-a", &kept);
    // One more changed day.
    at.add("gym-b", "");
    let kept = half_saved(&at, "gym-b");
    elsewhere(&at, "gym-b", |t| {
        let day = "BEGIN:VEVENT\r\nUID:gym-b\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Ten\r\n\
RECURRENCE-ID;TZID=America/New_York:20270310T090000\r\nDTSTART;TZID=America/New_York:20270310T120000\r\n\
DTEND;TZID=America/New_York:20270310T130000\r\nEND:VEVENT\r\nEND:VCALENDAR";
        Some(t.replace("END:VCALENDAR", day))
    });
    refused(&at, "gym-b", &kept);
    // One more day skipped.
    at.add("gym-c", "");
    let kept = half_saved(&at, "gym-c");
    elsewhere(&at, "gym-c", |t| {
        let skipped = "EXDATE;TZID=America/New_York:20270315T090000\r\nEXDATE";
        Some(t.replacen("EXDATE", skipped, 1))
    });
    refused(&at, "gym-c", &kept);
    // The whole event deleted.
    at.add("gym-d", "");
    let kept = half_saved(&at, "gym-d");
    elsewhere(&at, "gym-d", |_| None);
    refused(&at, "gym-d", &kept);
    // The change made again, and stored.
    at.add("gym-e", "");
    let kept = half_saved(&at, "gym-e");
    let e = at.on("gym-e", 8);
    let mut d = draft("Second try", e.start, e.start + e.duration);
    d.location = e.location.clone();
    d.repeat = Repeat::Unchanged;
    at.client
        .modify_event(&at.source, &e, Scope::All, &d)
        .unwrap();
    refused(&at, "gym-e", &kept);
}

/// The 11th was called off, and stays in the series as a canceled day.
#[test]
fn a_canceled_day_is_deleted_and_comes_back() {
    let at = local();
    let mut all = gym("gym", "");
    all[1] = all[1].replace("SUMMARY", "STATUS:CANCELLED\r\nSUMMARY");
    let saved = Saved {
        components: all.clone(),
        ..Default::default()
    };
    at.client.restore_event(&at.source, &saved).unwrap();
    let mut events = saved.events().into_iter();
    let day = events.find(|e| e.summary == "Eleven").unwrap();
    let removed = at
        .client
        .remove_event_saving(&at.source, &day, Scope::This)
        .unwrap();
    assert!(!at.stored("gym").iter().any(|t| t.contains("Eleven")));
    let done = at.client.restore_event(&at.source, &removed);
    assert_eq!(done, Ok(()));
    assert_eq!(at.stored("gym"), plain(&all));
}

#[test]
fn a_move_stays_home_when_the_other_server_does_not_keep_every_day() {
    let at = remote();
    let sources = at.client.sources().unwrap();
    let home = common::source(&sources, "Work");
    let saved = Saved {
        components: gym("gym", ""),
        ..Default::default()
    };
    at.client.restore_event(&home, &saved).unwrap();
    let read = at.client.read_calendar(
        &home,
        chrono_tz::America::New_York,
        common::utc(2027, 3, 8),
        common::utc(2027, 3, 9),
    );
    let mut all = read.unwrap().events;
    all.retain(|e| e.uid == "gym");
    let first = all.remove(0);
    let mut d = draft("Gym", first.start, first.start + first.duration);
    d.location = first.location.clone();
    d.repeat = Repeat::Unchanged;
    at.control("forget", Some("X-DAY:12"));
    let failed = at
        .client
        .move_event_saving(&home, &at.source, &first, &d, false)
        .unwrap_err();
    assert_eq!((failed.error.0.as_str(), &failed.kept), ("not-kept", &None));
    let there = at.client.snapshot_event(&home, "gym").unwrap().components;
    assert_eq!(plain(&there), plain(&gym("gym", "")));
    assert_eq!(at.held("gym"), [""; 0]);
}
