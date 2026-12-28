//! Tests against a private EDS started by `tools/test-eds.sh` (see its header for the fixture).
//! Run them with `tools/test-eds.sh test`; `cargo test` does not build them.
//!
//! The rig has: Work (orange, in the account river@example.test) with a weekday standup that has
//! one skipped day and one moved day, and a meeting with attendees; Family (green); Hidden (disabled);
//! Holidays (blue, a read-only file); Chores (a task list); and the built-in Personal calendar.

mod common;

use std::time::Duration;

use chrono::{NaiveDate, NaiveDateTime};
use chrono_tz::America::New_York;
use common::{Rig, draft, nd, read, source, starts, utc};
use eds_calendar::{Client, Config, Kind, Reply, Request, Source, start};

#[test]
fn sources_come_with_colors_enabled_state_accounts_and_kinds() {
    let rig = Rig::start();
    let list = rig.client().sources().unwrap();
    let work = source(&list, "Work");
    assert_eq!(work.kind, Kind::Calendar);
    assert_eq!(work.color.as_deref(), Some("#e66100"));
    assert!(work.enabled);
    assert_eq!(work.account, "river@example.test");
    assert_eq!(work.backend, "local");
    assert_eq!(source(&list, "Family").color.as_deref(), Some("#33d17a"));
    let hidden = source(&list, "Hidden");
    assert!(!hidden.enabled);
    assert_eq!(hidden.color.as_deref(), Some("#9141ac"));
    let chores = source(&list, "Chores");
    assert_eq!(chores.kind, Kind::TaskList);
    assert_eq!(chores.color.as_deref(), Some("#f6d32d"));
    // The calendars EDS makes itself (Personal, Birthdays) belong to this computer and come first.
    let personal = source(&list, "Personal");
    assert_eq!(personal.kind, Kind::Calendar);
    assert_eq!(personal.account, "");
    let first_with_account = list.iter().position(|s| !s.account.is_empty()).unwrap();
    assert!(
        list[..first_with_account]
            .iter()
            .any(|s| s.uid == personal.uid)
    );
    assert!(
        list[first_with_account..]
            .iter()
            .all(|s| !s.account.is_empty())
    );
    // Account sources and address books are not calendars.
    assert!(list.iter().all(|s| s.uid != "rig-acct"));
}

#[test]
fn a_weekly_series_expands_with_a_skipped_and_a_moved_day() {
    let rig = Rig::start();
    let c = rig.client();
    let work = source(&c.sources().unwrap(), "Work");
    // Mon 1 to Sun 7 March 2027, in UTC. Wed 3 is skipped; Thu 4 moved from 09:00 to 10:00.
    let read = c
        .read_calendar(&work, New_York, utc(2027, 3, 1), utc(2027, 3, 8))
        .unwrap();
    let mut starts: Vec<NaiveDateTime> = read
        .events
        .iter()
        .filter(|e| e.summary == "Standup")
        .map(|e| e.start)
        .collect();
    starts.sort();
    assert_eq!(
        starts,
        [
            nd(2027, 3, 1, 9, 0),
            nd(2027, 3, 2, 9, 0),
            nd(2027, 3, 4, 10, 0),
            nd(2027, 3, 5, 9, 0)
        ]
    );
    assert!(read.events.iter().all(|e| e.source == work.uid));
    assert!(read.events.iter().all(|e| e.repeats));
    assert!(read.writable);
}

#[test]
fn an_all_day_event_keeps_its_dates_in_any_zone() {
    let rig = Rig::start();
    let c = rig.client();
    let family = source(&c.sources().unwrap(), "Family");
    let read = c
        .read_calendar(&family, New_York, utc(2027, 3, 7), utc(2027, 3, 14))
        .unwrap();
    let brk = read
        .events
        .iter()
        .find(|e| e.summary == "Spring break")
        .expect("the break is listed");
    assert!(brk.all_day);
    let (from, to) = brk.local_span(chrono_tz::Asia::Tokyo);
    assert_eq!((from, to), (nd(2027, 3, 8, 0, 0), nd(2027, 3, 11, 0, 0)));
    // A timed event moves with the zone it is shown in: 17:00 New York is 07:00 next day in Tokyo.
    let dinner = read
        .events
        .iter()
        .find(|e| e.summary == "Family dinner")
        .unwrap();
    assert_eq!(
        dinner.local_span(chrono_tz::Asia::Tokyo).0,
        nd(2027, 3, 8, 7, 0)
    );
}

/// Reads and watchers that open the same fresh calendars at once, as an app does at start-up, all
/// see the writable calendars as writable.
#[test]
fn reads_and_watches_opening_the_same_calendars_at_once_keep_them_writable() {
    let rig = Rig::start();
    let handle = start(Config {
        bus_address: Some(rig.bus.clone()),
        call_timeout: Duration::from_secs(30),
        ..Config::default()
    });
    let list = rig.client().sources().unwrap();
    let shown: Vec<Source> = ["Personal", "Work", "Family", "Holidays"]
        .iter()
        .map(|n| source(&list, n))
        .collect();
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let (bus, shown) = (rig.bus.clone(), shown.clone());
            std::thread::spawn(move || {
                let c = Client::connect(Some(&bus), Duration::from_secs(30)).unwrap();
                shown
                    .iter()
                    .map(|s| {
                        let r = c.read_calendar(s, New_York, utc(2027, 3, 1), utc(2027, 4, 1));
                        (s.name.clone(), r.unwrap().writable)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    handle.send(Request::Watch(shown.clone()));
    handle.send(Request::Events {
        seq: 1,
        from: utc(2027, 3, 1),
        to: utc(2027, 4, 1),
        zone: New_York,
        sources: shown.clone(),
    });
    let r = loop {
        match handle.replies().recv_blocking().unwrap() {
            Reply::Events(r) => break r,
            Reply::SourcesChanged | Reply::Changed(_) => {}
            _ => panic!("expected events"),
        }
    };
    let mut seen: Vec<(String, bool)> = r
        .calendars
        .iter()
        .map(|(uid, res)| {
            let name = shown.iter().find(|s| &s.uid == uid).unwrap().name.clone();
            (name, res.as_ref().unwrap().writable)
        })
        .collect();
    for t in threads {
        seen.extend(t.join().unwrap());
    }
    for (name, writable) in seen {
        assert_eq!(writable, name != "Holidays", "{name}");
    }
}

// ---- writing ----

use eds_calendar::{Op, Repeat, Scope};

#[test]
fn a_created_event_reads_back_with_its_times_and_text() {
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let family = source(&list, "Family");
    let mut d = draft(
        "Picnic, with friends",
        nd(2027, 3, 20, 12, 0),
        nd(2027, 3, 20, 14, 30),
    );
    d.location = "The park".into();
    d.description = "Bring a blanket;\nand food".into();
    d.alarms = Some(vec![chrono::Duration::minutes(10)]);
    let uid = c.create_event(&family, &d).unwrap();
    let got = read(&c, &list, "Family", (3, 20), (3, 22));
    assert_eq!(got.len(), 1);
    let e = &got[0];
    assert_eq!(e.uid, uid);
    assert_eq!(e.summary, "Picnic, with friends");
    assert_eq!(e.location, "The park");
    assert_eq!(e.description, "Bring a blanket;\nand food");
    assert_eq!(e.start, nd(2027, 3, 20, 12, 0));
    assert_eq!(e.tz, New_York);
    assert_eq!(e.duration, chrono::Duration::minutes(150));
    assert_eq!(
        eds_calendar::alarm::editable(&e.alarms),
        [chrono::Duration::minutes(10)]
    );
    assert!(!e.repeats);
}

fn standup(c: &Client, list: &[Source], day: u32) -> eds_calendar::Event {
    read(c, list, "Work", (3, 1), (3, 8))
        .into_iter()
        .find(|e| {
            e.summary == "Standup"
                && e.start.date() == NaiveDate::from_ymd_opt(2027, 3, day).unwrap()
        })
        .unwrap_or_else(|| panic!("no standup on {day} March"))
}

#[test]
fn editing_one_occurrence_leaves_the_series_alone() {
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let work = source(&list, "Work");
    let tue = standup(&c, &list, 2);
    let d = draft(
        "Standup (late)",
        nd(2027, 3, 2, 14, 0),
        nd(2027, 3, 2, 14, 15),
    );
    c.modify_event(&work, &tue, Scope::This, &d).unwrap();
    let after = read(&c, &list, "Work", (3, 1), (3, 8));
    assert_eq!(
        starts(&after, "Standup"),
        [
            nd(2027, 3, 1, 9, 0),
            nd(2027, 3, 4, 10, 0),
            nd(2027, 3, 5, 9, 0)
        ]
    );
    assert_eq!(starts(&after, "Standup (late)"), [nd(2027, 3, 2, 14, 0)]);
}

#[test]
fn editing_all_events_moves_every_occurrence_but_keeps_the_exceptions() {
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let work = source(&list, "Work");
    let tue = standup(&c, &list, 2);
    let mut d = draft("Daily sync", nd(2027, 3, 2, 9, 30), nd(2027, 3, 2, 9, 45));
    d.repeat = Repeat::Weekdays;
    c.modify_event(&work, &tue, Scope::All, &d).unwrap();
    let after = read(&c, &list, "Work", (3, 1), (3, 8));
    // The skipped Wednesday stays skipped; Thursday's moved instance had the series' title, so it
    // takes the new one and moves with the series: 10:00 became 10:30.
    assert_eq!(
        starts(&after, "Daily sync"),
        [
            nd(2027, 3, 1, 9, 30),
            nd(2027, 3, 2, 9, 30),
            nd(2027, 3, 4, 10, 30),
            nd(2027, 3, 5, 9, 30)
        ]
    );
    assert_eq!(
        after
            .iter()
            .filter(|e| e.summary == "Daily sync" || e.summary == "Standup")
            .count(),
        4
    );
    assert!(starts(&after, "Standup").is_empty());
}

#[test]
fn removing_one_occurrence_skips_that_day_only() {
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let tue = standup(&c, &list, 2);
    c.remove_event(&source(&list, "Work"), &tue, Scope::This)
        .unwrap();
    let after = read(&c, &list, "Work", (3, 1), (3, 8));
    assert_eq!(
        starts(&after, "Standup"),
        [
            nd(2027, 3, 1, 9, 0),
            nd(2027, 3, 4, 10, 0),
            nd(2027, 3, 5, 9, 0)
        ]
    );
}

#[test]
fn writing_to_a_read_only_calendar_fails_with_an_error_code() {
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let d = draft("Nope", nd(2027, 3, 17, 9, 0), nd(2027, 3, 17, 10, 0));
    let err = c.create_event(&source(&list, "Holidays"), &d).unwrap_err();
    assert!(!err.0.is_empty());
    assert!(
        read(&c, &list, "Holidays", (3, 17), (3, 18))
            .iter()
            .all(|e| e.summary != "Nope")
    );
}

fn next_reply(h: &eds_calendar::Handle, secs: u64) -> Option<Reply> {
    h.replies().recv_blocking_timeout(Duration::from_secs(secs))
}

trait RecvTimeout {
    fn recv_blocking_timeout(&self, d: Duration) -> Option<Reply>;
}

impl RecvTimeout for eds_calendar::Receiver<Reply> {
    fn recv_blocking_timeout(&self, d: Duration) -> Option<Reply> {
        let end = std::time::Instant::now() + d;
        while std::time::Instant::now() < end {
            if let Ok(r) = self.try_recv() {
                return Some(r);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

#[test]
fn a_change_by_another_program_is_reported_and_a_write_is_answered() {
    let rig = Rig::start();
    let other = rig.client();
    let list = other.sources().unwrap();
    let family = source(&list, "Family");
    let handle = start(Config {
        bus_address: Some(rig.bus.clone()),
        call_timeout: Duration::from_secs(30),
        ..Config::default()
    });
    handle.send(Request::Watch(vec![family.clone()]));
    // The watcher needs a moment to load its view; the initial load itself must not be reported.
    std::thread::sleep(Duration::from_secs(2));
    assert!(next_reply(&handle, 1).is_none_or(|r| !matches!(r, Reply::Changed(_))));
    let t = std::time::Instant::now();
    other
        .create_event(
            &family,
            &draft(
                "From elsewhere",
                nd(2027, 3, 21, 9, 0),
                nd(2027, 3, 21, 10, 0),
            ),
        )
        .unwrap();
    let mut changed = false;
    while let Some(r) = next_reply(&handle, 5) {
        if let Reply::Changed(uid) = r {
            assert_eq!(uid, family.uid);
            changed = true;
            break;
        }
    }
    assert!(changed, "no change was reported");
    assert!(t.elapsed() < Duration::from_secs(20));

    // An edit sent through the worker is answered with its id, and also reported as a change.
    handle.send(Request::Write {
        id: 41,
        op: Box::new(Op::Create {
            source: family.clone(),
            draft: draft(
                "Through the worker",
                nd(2027, 3, 22, 9, 0),
                nd(2027, 3, 22, 10, 0),
            ),
        }),
    });
    let (mut written, mut changed) = (false, false);
    while !(written && changed) {
        match next_reply(&handle, 5).expect("replies keep coming") {
            Reply::Written { id, result, .. } => {
                assert_eq!(id, 41);
                assert!(result.is_ok());
                written = true;
            }
            Reply::Changed(_) => changed = true,
            _ => {}
        }
    }
    let got = read(&other, &list, "Family", (3, 22), (3, 23));
    assert_eq!(got.len(), 1);
}
