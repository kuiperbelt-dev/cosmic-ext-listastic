//! A reminder made while offline, against a private EDS. The rig's list Errands is taken for one that stores no
//! repeat, and a removal and a new task with another UID stand in for the server giving its own.

use chrono::NaiveDate;
use cosmic_ext_listastic::eds_store::EdsStore;
use eds_calendar::rig::Rig;
use reminders_core::{Due, Task, TaskStore};

const LIST: &str = "rig-errands";

#[test]
fn a_time_set_offline_is_there_after_reconnecting() {
    // SAFETY: this program has this one test, and no other thread yet.
    unsafe { std::env::set_var("LISTASTIC_DATE_ONLY", LIST) };
    let rig = Rig::start();
    let client = rig.client();
    let source = client
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.uid == LIST)
        .expect("the list");
    let dir = tempfile::tempdir().unwrap();
    let extras = dir.path().join("eds-extras.txt");
    let open = || EdsStore::open_on(Some(&rig.bus), &extras).expect("the store opens");
    let nine = Some(Due::DateTime(
        NaiveDate::from_ymd_opt(2027, 3, 5)
            .unwrap()
            .and_hms_opt(9, 30, 0)
            .unwrap(),
    ));
    let add = |store: &mut EdsStore, title: &str| {
        let mut t = Task::new(title);
        t.list = LIST.into();
        t.due = nine;
        store.save(&t).unwrap();
        t.uid
    };
    // What the server's answer does to the list.
    let give = |old: &str, new: &str| {
        let all = client.read_tasks(&source).unwrap().todos;
        let ics = all.into_iter().find(|t| t.uid == old).unwrap().ics;
        client.create_task(&source, &ics.replace(old, new)).unwrap();
        client.remove_task(&source, old).unwrap();
    };
    let due = |store: &EdsStore, uid: &str| {
        let all = store.tasks(LIST).unwrap();
        all.into_iter().find(|t| t.uid == uid).unwrap().due
    };

    // Nothing of these programs runs while the UID changes.
    let mut store = open();
    let plumber = add(&mut store, "Call the plumber");
    drop(store);
    give(&plumber, "server-1");
    let mut store = open();
    assert_eq!(due(&store, "server-1"), nine);

    let first = add(&mut store, "Water the plants");
    let second = add(&mut store, "Water the plants");
    drop(store);
    give(&first, "server-2");
    give(&second, "server-3");
    let store = open();
    let date = Some(Due::Date(NaiveDate::from_ymd_opt(2027, 3, 5).unwrap()));
    assert_eq!(due(&store, "server-2"), date);
    assert_eq!(due(&store, "server-3"), date);
}
