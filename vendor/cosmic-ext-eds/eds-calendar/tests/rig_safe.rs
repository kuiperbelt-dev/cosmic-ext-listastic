//! Changes of a repeating event that fail half way, on the private EDS of `tools/test-eds.sh`: the server refuses
//! after some writes. Whatever happens, the event ends as it was or as it was to
//! be, with every changed day. Run with `tools/test-eds.sh test`.

mod common;

use std::time::Duration as Wait;

use chrono::Duration;
use common::gym::{Place, gym, plain, remote};
use common::{draft, wait};
use eds_calendar::{Draft, Event, Failed, Repeat, Saved, Scope};

/// An edit: its name, the day opened, what it reaches, the draft, and how many changed days it takes away.
struct Case {
    name: &'static str,
    day: u32,
    scope: Scope,
    change: fn(&mut Draft),
    drops: usize,
}

fn later(d: &mut Draft) {
    d.start += Duration::days(1);
    d.end += Duration::days(1);
}

const CASES: [Case; 4] = [
    Case {
        name: "place, all",
        day: 8,
        scope: Scope::All,
        change: |d| d.location = "Barn".into(),
        drops: 0,
    },
    Case {
        name: "a day later, all",
        day: 8,
        scope: Scope::All,
        change: later,
        drops: 0,
    },
    // From the 9th: the 11th moves to the 12th and goes, the 12th to the 13th.
    Case {
        name: "a day later and every second day, all",
        day: 8,
        scope: Scope::All,
        change: |d| {
            later(d);
            d.repeat = Repeat::Other("FREQ=DAILY;INTERVAL=2".into());
        },
        drops: 1,
    },
    Case {
        name: "rename, this and following",
        day: 14,
        scope: Scope::Following,
        change: |d| d.summary = "New".into(),
        drops: 0,
    },
];

fn draft_of(e: &Event, case: &Case) -> Draft {
    let mut d = draft(&e.summary, e.start, e.start + e.duration);
    d.location = e.location.clone();
    d.repeat = Repeat::Unchanged;
    (case.change)(&mut d);
    d
}

fn edit(at: &Place, uid: &str, case: &Case) -> Result<Option<Saved>, Failed> {
    let e = at.on(uid, case.day);
    at.client
        .modify_event_saving(&at.source, &e, case.scope, &draft_of(&e, case))
}

fn write_count(at: &Place) -> usize {
    at.puts().len()
}

/// The SEQUENCE of the series in each write of `uid`.
fn sequences(puts: &[String], uid: &str) -> Vec<u32> {
    puts.iter()
        .filter(|p| p.contains(&format!("UID:{uid}\r")))
        .map(|p| {
            let series = p.split("BEGIN:VEVENT").skip(1);
            let series = series.into_iter().find(|b| !b.contains("RECURRENCE-ID"));
            let line = series.unwrap().lines().find(|l| l.starts_with("SEQUENCE:"));
            line.map_or(0, |l| l[9..].trim().parse().unwrap())
        })
        .collect()
}

fn rising(all: &[u32]) -> bool {
    all.is_sorted()
}

/// One row of the table: how it ended.
fn row(
    at: &Place,
    uid: &str,
    case: &str,
    what: &str,
    new: &[String],
    r: &Result<Option<Saved>, Failed>,
) {
    let old = plain(&gym(uid, ""));
    let now = at.held(uid);
    let end = if now == old {
        "old"
    } else if now == new {
        "new"
    } else {
        "NEITHER"
    };
    let said = match r {
        Ok(_) => "saved",
        Err(Failed { kept: None, .. }) => "failed, put back",
        Err(_) => "failed, Restore",
    };
    println!("ROW | {case} | {what} | {said} | {end} |");
    assert!(end != "NEITHER", "{case}, {what}: {now:#?}");
    assert_eq!(end == "new", r.is_ok(), "{case}, {what}");
    assert_eq!(
        at.stored(uid),
        now,
        "{case}, {what}: EDS and the server differ"
    );
    assert_eq!(
        at.copies(),
        1 + usize::from(r.is_ok() && case.contains("following")),
        "{case}, {what}"
    );
}

/// Runs `case` whole, to learn what it leaves and how many writes it takes.
fn whole(at: &Place, case: &Case, uid: &str) -> (Vec<String>, usize) {
    at.add(uid, "");
    at.rig.fail_write(1000);
    let saved = edit(at, uid, case).unwrap().unwrap();
    let writes = 999 - at.rig.writes_left();
    let new = at.held(uid);
    let days = new.iter().filter(|t| t.contains("RECURRENCE-ID")).count();
    let added = saved.modified.as_ref().unwrap().added.as_ref();
    let added = added.map_or(0, |(_, t)| {
        t.iter().filter(|t| t.contains("RECURRENCE-ID")).count()
    });
    assert_eq!(days + added, 3 - case.drops, "{}", case.name);
    at.client.restore_event(&at.source, &saved).unwrap();
    assert_eq!(at.held(uid), plain(&gym(uid, "")), "undo of {}", case.name);
    at.remove(uid);
    (new, writes)
}

fn named(new: &[String], was: &str, uid: &str) -> Vec<String> {
    let mut v: Vec<String> = new
        .iter()
        .map(|t| t.replace(&format!("UID:{was}"), &format!("UID:{uid}")))
        .collect();
    v.sort();
    v
}

#[test]
fn a_series_survives_a_server_that_refuses_after_any_write() {
    let at = remote();
    let allow = at.dir().join("allow");
    for (n, case) in CASES.iter().enumerate() {
        let (new, writes) = whole(&at, case, "gym-whole");
        for after in 0..writes {
            for soon in [true, false] {
                let uid = format!("gym-{n}-{after}-{soon}");
                at.add(&uid, "");
                let first = write_count(&at);
                std::fs::write(&allow, after.to_string()).unwrap();
                // The server is back while the tries go on, or only after them.
                let back = soon.then(|| {
                    let (allow, puts) = (allow.clone(), at.dir().join("puts"));
                    std::thread::spawn(move || {
                        wait("refusal", || {
                            let taken = std::fs::read_dir(&puts).unwrap().count() - first;
                            (taken >= after).then_some(())
                        });
                        std::thread::sleep(Wait::from_millis(700));
                        std::fs::remove_file(allow).unwrap();
                    })
                });
                let r = edit(&at, &uid, case);
                let when = match back {
                    Some(back) => {
                        back.join().unwrap();
                        "back soon"
                    }
                    None => {
                        std::fs::remove_file(&allow).unwrap();
                        "back later"
                    }
                };
                let failed = r.as_ref().unwrap_err();
                assert_eq!(
                    failed.kept.is_some(),
                    !soon && after > 0,
                    "{} {after}",
                    case.name
                );
                // What a person presses Restore for.
                if let Some(kept) = &failed.kept {
                    at.client.restore_event(&at.source, kept).unwrap();
                }
                let what = format!("server refuses after {after} of {writes}, {when}");
                row(
                    &at,
                    &uid,
                    case.name,
                    &what,
                    &named(&new, "gym-whole", &uid),
                    &r,
                );
                let sent = sequences(&at.puts()[first..], &uid);
                assert!(rising(&sent), "{}, {what}: {sent:?}", case.name);
                at.remove(&uid);
            }
        }
    }
}
