//! Random edits of random series, made and judged by `tests/random-edits.py`, which finds the days on its own.
//! `RANDOM_EDITS` is how many (default 4000) and `RANDOM_SEED` another seed.

use std::io::Write;
use std::process::{Command, Stdio};

use chrono::{NaiveDateTime, TimeZone, Utc};
use chrono_tz::America::New_York;

use super::{after_cut, edited};
use crate::ical::parse_events;
use crate::split::truncate;
use crate::write::{Draft, Repeat, Scope, component_texts};

/// What the edit in `line` leaves, or why it was refused.
fn carried_out(line: &str) -> Result<Vec<String>, String> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [_, scope, day, start, end, all_day, rule, title, stored] = fields[..] else {
        panic!("{line}")
    };
    let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S").unwrap();
    let stored = stored.replace("\\r", "\r\n");
    let texts = component_texts(&stored).into_iter();
    let components: Vec<String> = texts.map(|(_, text)| text).collect();
    let year = |y| Utc.with_ymd_and_hms(y, 1, 1, 0, 0, 0).unwrap();
    let events = parse_events(&stored, New_York);
    let mut shown = crate::recur::expand(&events, year(2025), year(2033)).into_iter();
    let day = shown.find(|e| e.start == at(day)).ok_or("not-shown")?;
    let draft = Draft {
        summary: match title {
            "-" => day.summary.clone(),
            _ => title.into(),
        },
        location: String::new(),
        description: String::new(),
        all_day: all_day == "1",
        start: at(start),
        end: at(end),
        zone: New_York,
        repeat: match rule {
            "-" => Repeat::Unchanged,
            _ => Repeat::from_rrule(Some(rule)),
        },
        alarms: None,
    };
    if scope == "delete" {
        let cut = truncate(&stored, &day)?;
        return Ok(cut.map_or(Vec::new(), |cut| after_cut(&components, cut, Vec::new())));
    }
    let scope = match scope {
        "all" => Scope::All,
        _ => Scope::Following,
    };
    let change = edited(&components, &day, scope, &draft).map_err(|e| e.0)?;
    let added = change.added.map_or(Vec::new(), |(_, all)| all);
    Ok(change.wanted.into_iter().chain(added).collect())
}

#[test]
fn random_edits() {
    let setting = |name, default: &str| std::env::var(name).unwrap_or(default.into());
    let (count, seed) = (setting("RANDOM_EDITS", "4000"), setting("RANDOM_SEED", "1"));
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random-edits.py");
    let python = |what: &str| {
        let mut command = Command::new("python3");
        command.args([script, what, &count, &seed]);
        command.stdout(Stdio::piped());
        command
    };
    let made = python("make").output().expect("python3");
    assert!(made.status.success());
    let edits = String::from_utf8(made.stdout).unwrap();
    let mut results = String::new();
    for (n, line) in edits.lines().enumerate() {
        let result = match std::panic::catch_unwind(|| carried_out(line)) {
            Ok(Ok(all)) => format!("OK {}", all.concat().replace("\r\n", "\\r")),
            Ok(Err(e)) => format!("ERR {e}"),
            Err(_) => "PANIC".into(),
        };
        results.push_str(&format!("{n}\t{result}\n"));
    }
    let mut check = python("check").stdin(Stdio::piped()).spawn().unwrap();
    let mut input = check.stdin.take().unwrap();
    input.write_all(results.as_bytes()).unwrap();
    drop(input);
    let said = check.wait_with_output().unwrap();
    println!("{}", String::from_utf8_lossy(&said.stdout));
    assert!(said.status.success(), "seed {seed}, {count} edits");
}
