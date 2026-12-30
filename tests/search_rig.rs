//! The answers to searches from elsewhere, against a private EDS (run with `tools/test-eds.sh`).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cosmic_ext_listastic::searching::Reminders;
use eds_calendar::rig::Rig;
use search_provider::Source;

/// Every file and folder below `root` with its bytes and time.
fn all(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let mut out = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = std::fs::metadata(&path).unwrap();
            if meta.is_dir() {
                folders.push(path.clone());
            }
            let bytes = std::fs::read(&path).unwrap_or_default();
            out.push((path, bytes, meta.modified().unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn a_search_writes_nothing_even_when_a_series_has_moved_on() {
    let rig = Rig::start();
    let client = rig.client();
    let errands = client
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.uid == "rig-errands")
        .expect("the list");
    client
        .create_task(
            &errands,
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:bins\r\nSUMMARY:Bins\r\n\
             DUE;VALUE=DATE:20270301\r\nSTATUS:COMPLETED\r\nCOMPLETED:20270301T120000Z\r\nEND:VTODO\r\n\
             END:VCALENDAR\r\n",
        )
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    // A monthly series whose date that finished copy has passed: the window moves it on and writes that down.
    let kept = "task=followed-series:bins\ndue=20270301T000000\nrepeat=FREQ=MONTHLY\nsection=Bins\nparent=rig-errands\n";
    let extras = dir.path().join("eds-extras.txt");
    std::fs::write(&extras, kept).unwrap();
    let before = all(dir.path());
    let mut source = Reminders::new(Some(rig.bus.clone()), extras);
    let ids = source.search(&["bins".to_string()]);
    assert!(!ids.is_empty());
    assert_eq!(source.metas(&ids).len(), ids.len());
    assert_eq!(all(dir.path()), before);
}

#[test]
fn the_id_of_a_reminder_that_is_gone_stands_for_no_other() {
    let rig = Rig::start();
    let dir = tempfile::tempdir().unwrap();
    let extras = dir.path().join("eds-extras.txt");
    let ids = Reminders::new(Some(rig.bus.clone()), extras.clone()).search(&["parcel".to_string()]);
    assert_eq!(ids.len(), 1);
    let mut store = cosmic_ext_listastic::eds_store::EdsStore::open_on(Some(&rig.bus), &extras)
        .expect("the store opens");
    use reminders_core::TaskStore;
    let gone = store
        .all_tasks()
        .into_iter()
        .find(|t| t.uid == "post")
        .unwrap();
    store.delete(&gone).unwrap();
    // Another reminder with the same words takes its place in the list.
    let mut next = reminders_core::Task::new("Post the parcel");
    next.list = gone.list.clone();
    store.save(&next).unwrap();
    let mut later = Reminders::new(Some(rig.bus.clone()), extras);
    assert_eq!(later.metas(&ids), []);
}
