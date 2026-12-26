//! `EdsStore` against a private EDS (run with `tools/test-eds.sh`). The rig has two task
//! lists under the account river@example.test (Chores with four tasks, Errands with one) and the built-in
//! list on this computer.

use std::time::Duration;

use cosmic_ext_listastic::eds_store::EdsStore;
use eds_calendar::rig::Rig;
use reminders_core::{Caps, Due, Priority, Task, TaskList, TaskStore};

fn open(rig: &Rig, dir: &std::path::Path) -> EdsStore {
    EdsStore::open_on(Some(&rig.bus), &dir.join("extras.txt")).expect("the store opens")
}

fn list(store: &EdsStore, name: &str) -> TaskList {
    store
        .lists()
        .into_iter()
        .find(|l| l.name == name)
        .unwrap_or_else(|| panic!("no list {name}"))
}

fn task(store: &EdsStore, list: &str, uid: &str) -> Task {
    store
        .tasks(list)
        .unwrap()
        .into_iter()
        .find(|t| t.uid == uid)
        .unwrap_or_else(|| panic!("no task {uid}"))
}

fn wait_for_change(store: &EdsStore) {
    let rx = store.changes();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if rx.try_recv().is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the store did not report a change");
}

#[test]
fn lists_come_grouped_by_account_with_colors_and_tasks_with_every_field() {
    let rig = Rig::start();
    let dir = tempfile::tempdir().unwrap();
    let store = open(&rig, dir.path());
    let lists = store.lists();
    let local = lists
        .iter()
        .position(|l| l.account == "On this computer")
        .unwrap();
    let chores = list(&store, "Chores");
    let errands = list(&store, "Errands");
    assert_eq!(chores.account, "river@example.test");
    assert_eq!(chores.color.as_deref(), Some("#f6d32d"));
    assert_eq!(chores.caps, Caps::FULL);
    assert!(
        lists[..=local]
            .iter()
            .all(|l| l.account == "On this computer"),
        "local lists come first"
    );
    assert_eq!(errands.account, chores.account);

    let trip = task(&store, &chores.id, "trip");
    assert_eq!(trip.title, "Plan the trip");
    assert_eq!(trip.notes, "Ask Dana about dates.");
    assert_eq!(trip.priority, Priority::High);
    assert_eq!(trip.tags, ["travel"]);
    assert_eq!(trip.section.as_deref(), Some("Planning"));
    assert!(
        trip.extra_props
            .iter()
            .any(|p| p.name == "X-FUTURE-APP" && p.value == "keep-me")
    );
    let flights = task(&store, &chores.id, "flights");
    assert_eq!(flights.parent.as_deref(), Some("trip"));
    assert!(flights.done);
    let dishes = task(&store, &chores.id, "dishes");
    assert!(dishes.flagged);
    assert!(matches!(dishes.due, Some(Due::Date(_))));
    let bill = task(&store, &chores.id, "bill");
    assert!(matches!(bill.due, Some(Due::DateTime(_))));
    assert_eq!(
        bill.repeat.as_ref().map(|r| r.rrule()),
        Some("FREQ=MONTHLY")
    );
    assert_eq!(bill.notify, Some(30));
}

#[test]
fn a_saved_task_is_stored_in_eds_and_an_edit_keeps_properties_this_app_does_not_know() {
    let rig = Rig::start();
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&rig, dir.path());
    let chores = list(&store, "Chores");
    let mut t = Task::new("Water the plants");
    t.list = chores.id.clone();
    t.flagged = true;
    t.priority = Priority::Medium;
    store.save(&t).unwrap();

    // Another connection sees it, with the text in the shared form.
    let c = rig.client();
    let src = c
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.uid == chores.id)
        .unwrap();
    let stored = c
        .read_tasks(&src)
        .unwrap()
        .todos
        .into_iter()
        .find(|r| r.uid == t.uid)
        .unwrap();
    assert!(stored.ics.contains("SUMMARY:Water the plants"));
    assert!(stored.ics.contains("X-PINNED:true"));
    assert!(stored.ics.contains("PRIORITY:5"));

    let mut trip = task(&store, &chores.id, "trip");
    trip.title = "Plan the long trip".into();
    store.save(&trip).unwrap();
    let after = c
        .read_tasks(&src)
        .unwrap()
        .todos
        .into_iter()
        .find(|r| r.uid == "trip")
        .unwrap();
    assert!(after.ics.contains("SUMMARY:Plan the long trip"));
    assert!(after.ics.contains("X-FUTURE-APP:keep-me"));
    assert!(after.ics.contains("DESCRIPTION:Ask Dana about dates."));

    store.delete(&t).unwrap();
    assert!(
        c.read_tasks(&src)
            .unwrap()
            .todos
            .iter()
            .all(|r| r.uid != t.uid)
    );
    assert!(
        store
            .tasks(&chores.id)
            .unwrap()
            .iter()
            .all(|x| x.uid != t.uid)
    );
}

#[test]
fn a_change_by_another_program_reaches_the_store_and_is_announced() {
    let rig = Rig::start();
    let dir = tempfile::tempdir().unwrap();
    let store = open(&rig, dir.path());
    let errands = list(&store, "Errands");
    std::thread::sleep(Duration::from_millis(1500));
    while store.changes().try_recv().is_ok() {}

    let c = rig.client();
    let src = c
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.uid == errands.id)
        .unwrap();
    let started = std::time::Instant::now();
    c.create_task(
        &src,
        "BEGIN:VTODO\r\nUID:elsewhere\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Added elsewhere\r\nEND:VTODO\r\n",
    )
    .unwrap();
    wait_for_change(&store);
    eprintln!("change latency: {} ms", started.elapsed().as_millis());
    assert_eq!(
        task(&store, &errands.id, "elsewhere").title,
        "Added elsewhere"
    );
}

#[test]
fn lists_are_created_renamed_recolored_and_deleted_and_sections_are_kept() {
    let rig = Rig::start();
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&rig, dir.path());
    let id = store.create_list("Garage", Some("#112233")).unwrap();
    let l = list(&store, "Garage");
    assert_eq!(l.id, id);
    assert_eq!(l.account, "On this computer");
    assert_eq!(l.color.as_deref(), Some("#112233"));
    store.rename_list(&id, "Workshop").unwrap();
    store.set_list_color(&id, Some("#445566")).unwrap();
    store
        .set_list_sections(&id, &["Tools".into(), " Paint ".into(), "Tools".into()])
        .unwrap();
    let l = list(&store, "Workshop");
    assert_eq!(l.color.as_deref(), Some("#445566"));
    assert_eq!(l.sections, ["Tools", "Paint"]);
    drop(store);

    // A new run reads the same lists and the sections kept on this computer.
    let mut store = open(&rig, dir.path());
    assert_eq!(list(&store, "Workshop").sections, ["Tools", "Paint"]);
    store.delete_list(&id).unwrap();
    assert!(store.lists().iter().all(|l| l.id != id));
    let names: Vec<String> = rig
        .client()
        .sources()
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(!names.contains(&"Workshop".to_string()));
}

fn raw_ics(rig: &Rig, list: &str, uid: &str) -> String {
    let c = rig.client();
    let src = c
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.name == list)
        .unwrap();
    c.read_tasks(&src)
        .unwrap()
        .todos
        .into_iter()
        .find(|r| r.uid == uid)
        .unwrap_or_else(|| panic!("no {uid} in {list}"))
        .ics
}

fn add_raw(rig: &Rig, list: &str, body: &str) {
    let c = rig.client();
    let src = c
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.name == list)
        .unwrap();
    c.create_task(&src, &format!("BEGIN:VTODO\r\n{body}END:VTODO\r\n"))
        .unwrap();
}

#[test]
fn an_edit_keeps_the_status_the_percent_and_the_zone_of_the_due_time() {
    let rig = Rig::start();
    add_raw(
        &rig,
        "Chores",
        "UID:cancelled\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Old plan\r\nSTATUS:CANCELLED\r\n",
    );
    add_raw(
        &rig,
        "Chores",
        "UID:partway\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Paint\r\nSTATUS:IN-PROCESS\r\n\
PERCENT-COMPLETE:50\r\nDUE;TZID=Europe/Berlin:20270310T090000\r\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&rig, dir.path());
    let chores = list(&store, "Chores");
    let mut cancelled = task(&store, &chores.id, "cancelled");
    assert!(!cancelled.is_open());
    cancelled.title = "Old plan, renamed".into();
    store.save(&cancelled).unwrap();
    let ics = raw_ics(&rig, "Chores", "cancelled");
    assert!(ics.contains("STATUS:CANCELLED"), "{ics}");

    let mut partway = task(&store, &chores.id, "partway");
    partway.notes = "two coats".into();
    store.save(&partway).unwrap();
    let ics = raw_ics(&rig, "Chores", "partway");
    assert!(ics.contains("STATUS:IN-PROCESS"), "{ics}");
    assert!(ics.contains("PERCENT-COMPLETE:50"), "{ics}");
    assert!(
        ics.contains("DUE;TZID=Europe/Berlin:20270310T090000"),
        "{ics}"
    );
}

#[test]
fn a_reminder_in_a_read_only_list_is_not_moved_out() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::start();
    let file = rig.dir.join("data/evolution/tasks/rig-errands/tasks.ics");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&rig, dir.path());
    let errands = list(&store, "Errands");
    let chores = list(&store, "Chores");
    assert!(!errands.caps.writable);
    let old = task(&store, &errands.id, "post");
    let mut moved = old.clone();
    moved.list = chores.id.clone();
    assert!(store.move_task(&moved, &old).is_err());
    assert!(
        store
            .tasks(&errands.id)
            .unwrap()
            .iter()
            .any(|t| t.uid == "post")
    );
    assert!(
        store
            .tasks(&chores.id)
            .unwrap()
            .iter()
            .all(|t| t.uid != "post")
    );
    assert!(raw_ics(&rig, "Errands", "post").contains("UID:post"));
}

#[test]
fn a_move_between_writable_lists_leaves_the_task_in_the_new_list_only() {
    let rig = Rig::start();
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&rig, dir.path());
    let errands = list(&store, "Errands");
    let chores = list(&store, "Chores");
    let old = task(&store, &errands.id, "post");
    let mut moved = old.clone();
    moved.list = chores.id.clone();
    store.move_task(&moved, &old).unwrap();
    assert!(
        store
            .tasks(&errands.id)
            .unwrap()
            .iter()
            .all(|t| t.uid != "post")
    );
    assert!(
        store
            .tasks(&chores.id)
            .unwrap()
            .iter()
            .any(|t| t.uid == "post")
    );
    assert!(raw_ics(&rig, "Chores", "post").contains("UID:post"));
}

#[test]
fn a_repeating_task_with_a_moved_occurrence_is_one_row_and_a_save_keeps_the_occurrence() {
    let rig = Rig::start();
    let file = rig.dir.join("data/evolution/tasks/rig-chores/tasks.ics");
    let text = std::fs::read_to_string(&file).unwrap();
    let extra = "BEGIN:VTODO\r\nUID:rec\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Water plants\r\nDTSTART;VALUE=DATE:20270301\r\nDUE;VALUE=DATE:20270301\r\nRRULE:FREQ=WEEKLY\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\n\
BEGIN:VTODO\r\nUID:rec\r\nDTSTAMP:20270301T080000Z\r\nRECURRENCE-ID;VALUE=DATE:20270308\r\nSUMMARY:Water plants (moved)\r\nDTSTART;VALUE=DATE:20270309\r\nDUE;VALUE=DATE:20270309\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\n";
    std::fs::write(
        &file,
        text.replace("END:VCALENDAR\r\n", &format!("{extra}END:VCALENDAR\r\n")),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&rig, dir.path());
    let chores = list(&store, "Chores");
    let rows: Vec<Task> = store
        .tasks(&chores.id)
        .unwrap()
        .into_iter()
        .filter(|t| t.uid == "rec")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Water plants");

    let mut master = rows[0].clone();
    master.complete(chrono::Utc::now());
    store.save(&master).unwrap();
    let c = rig.client();
    let src = c
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.name == "Chores")
        .unwrap();
    let stored: Vec<String> = c
        .read_tasks(&src)
        .unwrap()
        .todos
        .into_iter()
        .filter(|r| r.uid == "rec")
        .map(|r| r.ics)
        .collect();
    assert!(
        stored.iter().any(|ics| ics.contains("RECURRENCE-ID")),
        "the moved occurrence is still stored: {stored:?}"
    );
    assert!(
        stored
            .iter()
            .any(|ics| ics.contains("DUE;VALUE=DATE:20270308") && ics.contains("RRULE")),
        "the series moved to its next day: {stored:?}"
    );
}

#[test]
fn an_edit_keeps_the_alarm_identity_and_its_acknowledgement() {
    let rig = Rig::start();
    add_raw(
        &rig,
        "Chores",
        "UID:alarmed\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Call\r\nDUE:20270310T090000\r\n\
BEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:keep-this-id\r\nACTION:DISPLAY\r\nDESCRIPTION:Call\r\n\
TRIGGER;RELATED=END:-PT15M\r\nACKNOWLEDGED:20270310T083000Z\r\nEND:VALARM\r\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&rig, dir.path());
    let chores = list(&store, "Chores");
    let mut t = task(&store, &chores.id, "alarmed");
    assert_eq!(t.notify, Some(15));
    t.notes = "edited".into();
    store.save(&t).unwrap();
    let ics = raw_ics(&rig, "Chores", "alarmed");
    assert!(ics.contains("X-EVOLUTION-ALARM-UID:keep-this-id"), "{ics}");
    assert!(ics.contains("ACKNOWLEDGED:20270310T083000Z"), "{ics}");
}
