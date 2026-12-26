//! A followed series through `EdsStore` against a private EDS: nothing of an entry
//! reaches the list, by any way of writing. The rig's list Errands is taken for one that stores no repeat.

use std::time::Duration;

use chrono::NaiveDate;
use cosmic_ext_listastic::eds_store::EdsStore;
use eds_calendar::Source;
use eds_calendar::rig::Rig;
use reminders_core::{Due, Extras, Repeat, Task, TaskStore, is_entry};

const LIST: &str = "rig-errands";

fn source(rig: &Rig) -> Source {
    rig.client()
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.uid == LIST)
        .expect("the list")
}

/// What the list holds, by UID.
fn held(rig: &Rig) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = rig
        .client()
        .read_tasks(&source(rig))
        .unwrap()
        .todos
        .into_iter()
        .map(|t| (t.uid, t.ics))
        .collect();
    all.sort();
    all
}

fn entry(store: &EdsStore) -> Option<Task> {
    store
        .tasks(LIST)
        .unwrap()
        .into_iter()
        .find(|t| is_entry(&t.uid))
}

fn march(d: u32) -> Option<Due> {
    Some(Due::Date(NaiveDate::from_ymd_opt(2027, 3, d).unwrap()))
}

#[test]
fn an_entry_and_its_repeat_stay_on_this_computer() {
    // SAFETY: this program has this one test, and no other thread yet.
    unsafe { std::env::set_var("LISTASTIC_DATE_ONLY", LIST) };
    let rig = Rig::start();
    rig.client()
        .create_task(
            &source(&rig),
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:bins\r\nSUMMARY:Bins\r\n\
             DUE;VALUE=DATE:20270301\r\nSTATUS:COMPLETED\r\nCOMPLETED:20270301T120000Z\r\nEND:VTODO\r\n\
             END:VCALENDAR\r\n",
        )
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let extras = dir.path().join("eds-extras.txt");
    let mut store = EdsStore::open_on(Some(&rig.bus), &extras).expect("the store opens");
    let uids = || held(&rig).into_iter().map(|(u, _)| u).collect::<Vec<_>>();
    let before = uids();
    assert!(before.contains(&"bins".to_string()));

    let mut bins = store
        .tasks(LIST)
        .unwrap()
        .into_iter()
        .find(|t| t.uid == "bins")
        .unwrap();
    bins.repeat = Some(Repeat::from_rrule("FREQ=WEEKLY"));
    store.save(&bins).unwrap();
    let shown = entry(&store).expect("the entry shows at once");
    assert_eq!(shown.due, march(8));

    // Checked off, and undone.
    let mut off = shown.clone();
    off.complete(chrono::Utc::now());
    store.save(&off).unwrap();
    assert_eq!(entry(&store).unwrap().due, march(15));
    store.save(&shown).unwrap();
    assert_eq!(entry(&store).unwrap().due, march(8));

    // It cannot leave its list.
    let chores = store
        .lists()
        .into_iter()
        .find(|l| l.name == "Chores")
        .unwrap();
    let mut moved = shown.clone();
    moved.list = chores.id.clone();
    assert!(store.move_task(&moved, &shown).is_err());
    assert!(entry(&store).is_some());
    assert!(
        !store
            .tasks(&chores.id)
            .unwrap()
            .iter()
            .any(|t| is_entry(&t.uid))
    );

    // Deleted, and the deletion undone.
    store.delete(&shown).unwrap();
    assert_eq!(entry(&store), None);
    assert!(Extras::load(&extras).unwrap().series(&shown.uid).is_none());
    store.save(&shown).unwrap();
    assert_eq!(entry(&store).unwrap().due, march(8));

    // The command line marks it done.
    let done = std::process::Command::new(env!("CARGO_BIN_EXE_cosmic-ext-listastic"))
        .args(["--done", &shown.uid])
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", &rig.bus)
        .env("HOME", dir.path())
        .env("LISTASTIC_DATA_DIR", dir.path().join("lists"))
        .env("LISTASTIC_DATE_ONLY", LIST)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let kept = Extras::load(&extras).unwrap();
    assert_eq!(
        kept.series(&shown.uid).map(|s| Some(s.next)),
        Some(march(15))
    );

    assert_eq!(uids(), before, "the list holds what it held");
    for (_, ics) in held(&rig) {
        assert!(
            !ics.contains("followed-series") && !ics.contains("RRULE"),
            "{ics}"
        );
    }

    // Another program ends the series: no list says anything, and the store does.
    let changes = store.changes();
    std::thread::sleep(Duration::from_millis(2500));
    while changes.try_recv().is_ok() {}
    Extras::update(&extras, |x| x.forget(&shown.uid)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while entry(&store).is_some() || changes.try_recv().is_err() {
        assert!(std::time::Instant::now() < deadline, "the entry stayed");
        std::thread::sleep(Duration::from_millis(50));
    }
}
