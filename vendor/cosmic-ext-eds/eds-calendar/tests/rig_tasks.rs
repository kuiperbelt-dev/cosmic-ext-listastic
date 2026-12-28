//! Task lists against the private EDS (`tools/test-eds.sh test`). The rig has Chores (four tasks: a pinned
//! dated one, a parent with a done subtask and a property no app here knows, a monthly timed one with an
//! alarm) and Errands (one task), both under the account river@example.test, plus the built-in task list.

mod common;

use chrono::{TimeZone, Utc};
use common::{Rig, source};
use eds_calendar::{Kind, todo};

fn vtodo(uid: &str, summary: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:{summary}\r\nEND:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

#[test]
fn a_task_list_reads_every_task_with_its_text_intact() {
    let rig = Rig::start();
    let c = rig.client();
    let chores = source(&c.sources().unwrap(), "Chores");
    assert_eq!(chores.kind, Kind::TaskList);
    let read = c.read_tasks(&chores).unwrap();
    assert!(read.writable);
    let mut uids: Vec<&str> = read.todos.iter().map(|t| t.uid.as_str()).collect();
    uids.sort();
    assert_eq!(uids, ["bill", "dishes", "flights", "trip"]);
    let trip = read.todos.iter().find(|t| t.uid == "trip").unwrap();
    assert!(trip.ics.contains("X-FUTURE-APP:keep-me"));
    assert!(trip.ics.contains("PRIORITY:1"));
    let flights = read.todos.iter().find(|t| t.uid == "flights").unwrap();
    assert!(flights.ics.contains("RELATED-TO:trip"));
    assert!(flights.ics.contains("STATUS:COMPLETED"));
    let bill = read.todos.iter().find(|t| t.uid == "bill").unwrap();
    assert!(bill.ics.contains("BEGIN:VALARM"));
    assert!(bill.ics.contains("RRULE:FREQ=MONTHLY"));
}

#[test]
fn a_created_task_reads_back_and_an_edit_keeps_what_the_editor_did_not_touch() {
    let rig = Rig::start();
    let c = rig.client();
    let errands = source(&c.sources().unwrap(), "Errands");
    assert_eq!(
        c.create_task(&errands, &vtodo("new-1", "Buy stamps"))
            .unwrap(),
        "new-1"
    );
    let read = c.read_tasks(&errands).unwrap();
    assert_eq!(read.todos.len(), 2);
    let stored = read.todos.iter().find(|t| t.uid == "new-1").unwrap();
    assert!(stored.ics.contains("SUMMARY:Buy stamps"));

    // The editor changes the title in the text it read; a property it never heard of stays.
    let edited = stored
        .ics
        .replace("SUMMARY:Buy stamps", "SUMMARY:Buy stamps and tape")
        .replace("END:VTODO", "X-FUTURE-APP:still-here\r\nEND:VTODO");
    c.modify_task(&errands, &edited).unwrap();
    let again = c.read_tasks(&errands).unwrap();
    let t = again.todos.iter().find(|t| t.uid == "new-1").unwrap();
    assert!(t.ics.contains("SUMMARY:Buy stamps and tape"));
    assert!(t.ics.contains("X-FUTURE-APP:still-here"));
    assert_eq!(again.todos.len(), 2);
}

#[test]
fn checking_a_task_off_and_on_again_goes_through_the_store() {
    let rig = Rig::start();
    let c = rig.client();
    let chores = source(&c.sources().unwrap(), "Chores");
    let dishes = c
        .read_tasks(&chores)
        .unwrap()
        .todos
        .into_iter()
        .find(|t| t.uid == "dishes")
        .unwrap();
    let when = Utc.with_ymd_and_hms(2027, 3, 5, 18, 30, 0).unwrap();
    let done = todo::set_completed(&dishes.ics, true, when).unwrap();
    c.modify_task(&chores, &done).unwrap();
    let t = c
        .read_tasks(&chores)
        .unwrap()
        .todos
        .into_iter()
        .find(|t| t.uid == "dishes")
        .unwrap();
    assert!(t.ics.contains("STATUS:COMPLETED"));
    assert!(t.ics.contains("COMPLETED:20270305T183000Z"));
    assert!(t.ics.contains("X-PINNED:true"), "other lines survive");
    let open = todo::set_completed(&t.ics, false, when).unwrap();
    c.modify_task(&chores, &open).unwrap();
    let t = c
        .read_tasks(&chores)
        .unwrap()
        .todos
        .into_iter()
        .find(|t| t.uid == "dishes")
        .unwrap();
    assert!(!t.ics.contains("COMPLETED:"));
    assert!(t.ics.contains("STATUS:NEEDS-ACTION"));
}
