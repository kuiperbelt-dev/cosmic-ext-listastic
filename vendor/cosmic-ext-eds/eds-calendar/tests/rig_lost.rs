//! Edits that a server answers and then does not show, or keeps only in part, on the private EDS of
//! `tools/test-eds.sh`: none is called saved and is gone. Run with `tools/test-eds.sh test --test rig_lost`.

mod common;

use std::time::Duration;

use common::ME;
use common::edits::Kind::*;
use common::edits::{
    Kind, answer, answers_within, edit, put, saved_as, send, shown, stored, title_and_hour, worker,
};
use common::gym::{Place, remote};
use eds_calendar::ical::Reply;
use eds_calendar::{Handle, Op, Saved};

/// Runs `f` for a kind of event on a server that answers with an ETag, or one that does not, for each of `cases`.
fn each(cases: &[(Kind, bool)], f: impl Fn(&Place, Kind, &str)) {
    let at = remote();
    for (kind, etag) in cases {
        if !etag {
            at.control("noetag", Some(""));
        }
        put(&at, stored(*kind));
        f(&at, *kind, &format!("{kind:?}, ETag {etag}"));
        at.remove("gym");
        if !etag {
            at.control("noetag", None);
        }
    }
}

/// Where a save has to be found on the server. EDS keeps what it sent of an event without changed days when it gets an
/// ETag, and a plain series is written like a single event.
const LOOKED_FOR: [(Kind, bool); 3] = [(WithDays, true), (Single, false), (WithDays, false)];

fn ok(ids: &[u64]) -> Vec<String> {
    ids.iter().map(|id| format!("{id}: ok")).collect()
}

/// The answers until the write `last` has one.
fn answers_to(worker: &Handle, last: u64) -> Vec<String> {
    let mut all = Vec::new();
    loop {
        let a = answer(worker);
        all.push(format!("{}: {}", a.id, saved_as(&a.result)));
        if a.id == last {
            return all;
        }
    }
}

/// EDS has what the server has, and the made-up server is an ordinary one again.
fn settle(at: &Place) {
    at.control("lag", None);
    common::wait("reads", || {
        at.client.refresh(&at.source).unwrap();
        (at.stored("gym") == at.held("gym")).then_some(())
    });
}

/// The same server for longer than anyone looks: both edits are said to be gone, and nothing is made from the old event.
#[test]
fn edits_on_a_server_that_stays_with_an_old_event_are_not_called_saved() {
    let at = remote();
    put(&at, stored(WithDays));
    let worker = worker(&at);
    let from = shown(&at, &worker);
    send(&worker, 1, edit(&at, &from, 1, "Gym", ""));
    assert_eq!(answers_to(&worker, 1), ok(&[1]));
    at.control("lag", Some("60 base"));
    let now = shown(&at, &worker);
    send(&worker, 2, edit(&at, &now, 0, "New", ""));
    assert_eq!(answers_to(&worker, 2), ok(&[2]));
    let puts = at.puts().len();
    send(&worker, 3, edit(&at, &now, 1, "Gym", ""));
    assert_eq!(answers_to(&worker, 3), ["2: not-kept", "3: not-kept"]);
    assert_eq!(at.puts().len(), puts);
}

#[test]
fn what_the_server_leaves_out_of_a_save_is_said_and_the_rest_stays() {
    each(&LOOKED_FOR, |at, kind, what| {
        let worker = worker(at);
        let from = shown(at, &worker);
        at.control("drop", Some("DESCRIPTION"));
        send(&worker, 1, edit(at, &from, 1, "New", "Bring a towel"));
        let said = answers_within(&worker, Duration::from_secs(20));
        assert_eq!(said, ["1: partly-kept: notes"], "{what}");
        assert_eq!(at.held("gym"), title_and_hour(kind, "New", 1), "{what}");
        // Nothing else was in this one.
        let now = shown(at, &worker);
        send(&worker, 2, edit(at, &now, 0, "New", "Bring a towel"));
        let said = answers_within(&worker, Duration::from_secs(30));
        assert_eq!(said.last().unwrap(), "2: not-kept", "{what}");
        at.control("drop", None);
        // The next edit is made from what is there, at once.
        send(&worker, 3, edit(at, &now, 0, "Newer", ""));
        let said = answers_within(&worker, Duration::from_secs(12));
        assert_eq!(said, ok(&[3]), "{what}");
        assert_eq!(at.held("gym"), title_and_hour(kind, "Newer", 1), "{what}");
    });
}

fn undo(at: &Place, saved: Option<Box<Saved>>) -> Op {
    Op::Restore {
        source: at.source.clone(),
        saved: *saved.expect("something to undo"),
    }
}

#[test]
fn an_undo_is_done_only_when_the_server_shows_it() {
    each(&[(Single, false), (WithDays, false)], |at, _, what| {
        let worker = worker(at);
        let from = shown(at, &worker);
        send(&worker, 1, edit(at, &from, 0, "New", ""));
        let saved = answer(&worker).saved;
        at.control("lag", Some("60 first"));
        send(&worker, 2, undo(at, saved));
        let undone = answer(&worker);
        assert!(undone.result.is_err(), "{what}: said to be undone");
        assert!(undone.saved.is_some(), "{what}: nothing to try again");
        settle(at);
    });
}

/// Lines that make the user a guest of the event.
fn invited() -> String {
    format!(
        "ORGANIZER:mailto:tomas@example.test\r\nATTENDEE;PARTSTAT=ACCEPTED:mailto:tomas@example.test\r\n\
ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:{ME}\r\n"
    )
}

/// An answer that the server does not show, and one that an edit follows at once.
#[test]
fn an_answer_is_called_sent_only_when_it_is_kept() {
    let at = remote();
    at.control("noetag", Some(""));
    let one = stored(Single)[0].replace("END:VEVENT", &format!("{}END:VEVENT", invited()));
    let worker = worker(&at);
    let answer_op = |answer| Op::Answer {
        source: at.source.clone(),
        uid: "gym".into(),
        me: ME.into(),
        answer,
    };
    put(&at, vec![one]);
    let from = shown(&at, &worker);
    at.control("lag", Some("2 first"));
    send(&worker, 1, answer_op(Reply::Accepted));
    send(&worker, 2, edit(&at, &from, 0, "New", ""));
    assert_eq!(answers_to(&worker, 2), ok(&[1, 2]));
    let held = at.held("gym").join("");
    assert!(held.contains("SUMMARY:New"), "{held}");
    assert!(
        held.contains(&format!("PARTSTAT=ACCEPTED:mailto:{ME}")),
        "{held}"
    );
    settle(&at);
    at.control("lag", Some("60 first"));
    send(&worker, 3, answer_op(Reply::Declined));
    let said = answers_within(&worker, Duration::from_secs(12));
    assert_eq!(said, ["3: ok", "3: not-kept"]);
}
