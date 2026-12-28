//! Servers and other devices around a save, on the private EDS of `tools/test-eds.sh`: a change from elsewhere right
//! after or during a save, a server whose reads are behind its writes, and one that stores titles its own way.
//! Run with `tools/test-eds.sh test`.

mod common;

use chrono::Duration;
use common::draft;
use common::gym::{Place, gym, plain, remote};
use eds_calendar::{Failed, Repeat, Saved, Scope};

const SINGLE: &str = "BEGIN:VEVENT\r\nUID:gym\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Gym\r\nLOCATION:Hall\r\n\
DTSTART;TZID=America/New_York:20270308T090000\r\nDTEND;TZID=America/New_York:20270308T100000\r\nEND:VEVENT\r\n";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Single,
    Series,
    WithDays,
}
use Kind::{Series, Single, WithDays};

fn stored(kind: Kind) -> Vec<String> {
    match kind {
        Single => vec![SINGLE.to_string()],
        Series => gym("gym", "")[..1].to_vec(),
        WithDays => gym("gym", ""),
    }
}

/// `stored` an hour later. The rule's end is given in UTC.
fn later(kind: Kind) -> Vec<String> {
    let hour = |t: &String| {
        t.replace("T100000", "T110000")
            .replace("T090000", "T100000")
            .replace("T160000", "T170000")
            .replace("T150000", "T160000")
            .replace("T130000Z", "T140000Z")
    };
    stored(kind).iter().map(hour).collect()
}

fn put(at: &Place, components: Vec<String>) {
    let saved = Saved {
        components,
        ..Default::default()
    };
    at.client.restore_event(&at.source, &saved).unwrap();
}

/// Saves the whole event `hours` later, with another title when one is given.
fn save(at: &Place, hours: i64, title: Option<&str>) -> Result<Option<Saved>, Failed> {
    let e = at.on("gym", 8);
    let start = e.start + Duration::hours(hours);
    let mut d = draft(title.unwrap_or(&e.summary), start, start + e.duration);
    d.location = e.location.clone();
    d.repeat = match e.repeats {
        true => Repeat::Unchanged,
        false => Repeat::Never,
    };
    at.client
        .modify_event_saving(&at.source, &e, Scope::All, &d)
}

/// An Undo of `saved` leaves the event as it is. Without an ETag EDS has read the other device's change with its own
/// write, and there is no Undo.
fn no_undo(at: &Place, saved: Option<Saved>, what: &str) {
    assert_eq!(saved.is_some(), what.ends_with("true"), "{what}");
    let before = at.held("gym");
    if let Some(saved) = saved {
        let undone = at.client.restore_event_saving(&at.source, &saved);
        assert_eq!(code(undone), ("changed".into(), false), "{what}");
    }
    assert_eq!(at.held("gym"), before, "{what}");
}

/// Runs `f` for each kind of event on a server with and without ETags; `f` gets how many writes the save takes.
fn each(f: impl Fn(&Place, Kind, &str, usize)) {
    let at = remote();
    for etag in [true, false] {
        if !etag {
            at.control("noetag", Some(""));
        }
        for kind in [Single, Series, WithDays] {
            put(&at, stored(kind));
            let before = at.puts().len();
            let saved = save(&at, 1, None).unwrap().unwrap();
            let writes = at.puts().len() - before;
            at.client.restore_event(&at.source, &saved).unwrap();
            assert_eq!(at.held("gym"), plain(&stored(kind)));
            f(&at, kind, &format!("{kind:?}, ETag {etag}"), writes);
            at.remove("gym");
        }
    }
}

fn code(r: Result<(), Failed>) -> (String, bool) {
    let failed = r.expect_err("a failure");
    (failed.error.0, failed.kept.is_some())
}

#[test]
fn a_new_time_from_another_device_is_never_written_over() {
    each(|at, kind, what, writes| {
        // The first day of the event, or the changed 12th.
        let (old, new) = match kind {
            WithDays => ("20270312T160000", "20270312T163000"),
            _ => ("20270308T100000", "20270308T103000"),
        };
        at.control("after", Some(&format!("{writes}|{old}=>{new}")));
        let done = save(at, 1, None);
        let both: Vec<String> = later(kind).iter().map(|t| t.replace(old, new)).collect();
        assert_eq!(at.held("gym"), plain(&both), "{what}");
        match done {
            Ok(saved) => {
                assert_ne!(kind, WithDays, "{what}");
                no_undo(at, saved, what);
            }
            Err(e) => {
                assert_eq!(kind, WithDays, "{what}");
                assert_eq!(code(Err(e)), ("changed-there".into(), false), "{what}");
            }
        }
        assert_eq!(at.held("gym"), plain(&both), "{what}");
    });
}

/// The same for a Restore pressed later.
#[test]
fn a_change_from_elsewhere_during_an_undo_stays() {
    each(|at, _, what, _| {
        let saved = save(at, 1, None).expect(what).expect(what);
        at.control("before", Some("1|LOCATION:Hall=>LOCATION:Phone"));
        let undone = at.client.restore_event_saving(&at.source, &saved);
        assert_eq!(code(undone), ("changed".into(), false), "{what}");
        assert!(
            at.held("gym").iter().all(|t| t.contains("LOCATION:Phone")),
            "{what}"
        );
        at.client.refresh(&at.source).unwrap();
        common::wait("fetch", || {
            (at.stored("gym") == at.held("gym")).then_some(())
        });
    });
}
