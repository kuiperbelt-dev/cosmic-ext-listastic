//! Writes to a reminder that another program has changed since it was read, against a private EDS (`tools/test-eds.sh`).

use chrono::{NaiveDate, Utc};
use cosmic_ext_listastic::eds_store::EdsStore;
use eds_calendar::rig::Rig;
use eds_calendar::{Client, Source};
use reminders_core::store::{CHANGED, GONE};
use reminders_core::{Due, Priority, Task, TaskStore};

/// A window's store, the reminder `uid` of Chores as it shows it, and another program.
struct Place {
    store: EdsStore,
    shown: Task,
    other: Client,
    source: Source,
    _dir: tempfile::TempDir,
    _rig: Rig,
}

impl Place {
    fn new(uid: &str) -> Place {
        let rig = Rig::start();
        let dir = tempfile::tempdir().unwrap();
        let extras = dir.path().join("extras.txt");
        let store = EdsStore::open_on(Some(&rig.bus), &extras).expect("the store opens");
        let other = rig.client();
        let source = source(&other, "Chores");
        let shown = store.tasks(&source.uid).unwrap();
        let shown = shown.into_iter().find(|t| t.uid == uid).unwrap();
        Place {
            store,
            shown,
            other,
            source,
            _dir: dir,
            _rig: rig,
        }
    }

    fn text(&self, uid: &str) -> Option<String> {
        let all = self.other.read_tasks(&self.source).unwrap().todos;
        let found = all.into_iter().find(|t| t.uid == uid)?;
        Some(found.ics.replace("\r\n ", ""))
    }

    fn now(&self) -> String {
        self.text(&self.shown.uid).expect("it is there")
    }

    /// The other program puts `new` in place of `old`.
    fn elsewhere(&self, old: &str, new: &str) {
        let now = self.now();
        assert!(now.contains(old), "{now}");
        let text = now.replace(old, new);
        self.other.modify_task(&self.source, &text).unwrap();
    }

    fn edit(&mut self, f: impl FnOnce(&mut Task)) -> Result<Task, String> {
        let mut t = self.shown.clone();
        f(&mut t);
        let r = self.store.change(&t, &self.shown);
        r.map(|()| t).map_err(|e| e.0)
    }

    /// The reminder as the store shows it right after.
    fn shows(&self) -> Option<Task> {
        let all = self.store.tasks(&self.source.uid).unwrap();
        all.into_iter().find(|t| t.uid == self.shown.uid)
    }
}

fn source(c: &Client, name: &str) -> Source {
    let all = c.sources().unwrap();
    all.into_iter().find(|s| s.name == name).unwrap()
}

fn check_off(t: &mut Task) {
    t.complete(Utc::now());
}

fn day(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, d).unwrap()
}

#[test]
fn an_edit_keeps_what_another_program_changed_and_shows_it() {
    let mut p = Place::new("trip");
    p.elsewhere("Ask Dana about dates.", "Ask Dana about trains.");
    p.edit(|t| t.title = "Plan the long trip".into()).unwrap();
    let now = p.now();
    assert!(now.contains("SUMMARY:Plan the long trip"), "{now}");
    assert!(now.contains("DESCRIPTION:Ask Dana about trains."), "{now}");
    assert!(now.contains("X-FUTURE-APP:keep-me"), "{now}");
    let shows = p.shows().unwrap();
    assert_eq!(shows.title, "Plan the long trip");
    assert_eq!(shows.notes, "Ask Dana about trains.");
}

#[test]
fn an_edit_of_what_another_program_changed_is_refused_and_theirs_shows() {
    let mut p = Place::new("trip");
    p.elsewhere("Plan the trip", "Plan the walk");
    let e = p.edit(|t| t.title = "Plan the long trip".into());
    assert_eq!(e.unwrap_err(), CHANGED);
    assert!(p.now().contains("SUMMARY:Plan the walk"));
    assert_eq!(p.shows().unwrap().title, "Plan the walk");
}

#[test]
fn a_check_off_moves_a_repeat_once_and_leaves_the_rest() {
    let mut p = Place::new("bill");
    p.elsewhere("20270310T090000", "20270410T090000");
    p.edit(check_off).unwrap();
    assert!(p.now().contains("20270410T090000"), "{}", p.now());
    assert_eq!(p.shows().unwrap().due.map(Due::date), Some(day(4, 10)));
    // From there on, with a title from elsewhere.
    p.shown = p.shows().unwrap();
    let title = format!("SUMMARY:{}", p.shown.title);
    p.elsewhere(&title, "SUMMARY:Pay all bills");
    p.edit(check_off).unwrap();
    let now = p.now();
    assert!(now.contains("20270510T090000"), "{now}");
    assert!(now.contains("SUMMARY:Pay all bills"), "{now}");
}

#[test]
fn an_undo_leaves_a_reminder_that_changed_since() {
    let mut p = Place::new("bill");
    let left = p.edit(check_off).unwrap();
    let title = format!("SUMMARY:{}", p.shown.title);
    p.elsewhere(&title, "SUMMARY:Pay all bills");
    let before = p.shown.clone();
    let e = p.store.undo(&before, Some(&left)).unwrap_err();
    assert_eq!(e.0, CHANGED);
    let now = p.now();
    assert!(now.contains("20270410T090000") && now.contains("SUMMARY:Pay all bills"));

    // Nobody else has touched this one.
    p.elsewhere("SUMMARY:Pay all bills", &title);
    p.store.undo(&before, Some(&left)).unwrap();
    assert!(p.now().contains("20270310T090000"));
}

#[test]
fn a_reminder_deleted_elsewhere_is_not_brought_back() {
    let mut p = Place::new("dishes");
    p.other.remove_task(&p.source, "dishes").unwrap();
    let e = p.edit(|t| t.title = "Do them".into()).unwrap_err();
    assert_eq!(e, GONE);
    assert_eq!(p.text("dishes"), None);
    assert_eq!(p.shows(), None);
    // Deleting it here as well is fine.
    p.store.delete(&p.shown.clone()).unwrap();
}

#[test]
fn a_reminder_changed_elsewhere_is_not_deleted_and_not_moved() {
    let mut p = Place::new("dishes");
    p.elsewhere("SUMMARY:Do the dishes", "SUMMARY:Do all the dishes");
    let shown = p.shown.clone();
    assert_eq!(p.store.delete(&shown).unwrap_err().0, CHANGED);
    assert!(p.now().contains("SUMMARY:Do all the dishes"));
    let mut moved = shown.clone();
    moved.list = source(&p.other, "Errands").uid;
    assert_eq!(p.store.move_task(&moved, &shown).unwrap_err().0, CHANGED);
    assert!(p.now().contains("SUMMARY:Do all the dishes"));
    let errands = p.store.tasks(&moved.list).unwrap();
    assert!(errands.iter().all(|t| t.uid != "dishes"));

    // As it is now, it goes, and Undo puts it back once.
    let now = p.shows().unwrap();
    p.store.delete(&now).unwrap();
    assert_eq!(p.text("dishes"), None);
    p.store.undo(&now, None).unwrap();
    assert!(p.now().contains("SUMMARY:Do all the dishes"));
    p.elsewhere("SUMMARY:Do all the dishes", "SUMMARY:Do them");
    assert_eq!(p.store.undo(&now, None).unwrap_err().0, CHANGED);
    assert!(p.now().contains("SUMMARY:Do them"));
}

/// What is kept on this computer for a reminder follows its write: a refused one leaves it as it was.
#[test]
fn a_refused_edit_leaves_the_kept_time() {
    let mut p = Place::new("dishes");
    // SAFETY: the tests of this file run on one thread.
    unsafe { std::env::set_var("LISTASTIC_DATE_ONLY", &p.source.uid) };
    let extras = p._dir.path().join("extras.txt");
    p.store = EdsStore::open_on(Some(&p._rig.bus), &extras).unwrap();
    unsafe { std::env::remove_var("LISTASTIC_DATE_ONLY") };
    p.shown = p.shows().unwrap();
    let date = p.shown.due.unwrap().date();
    let at = |h| Some(Due::DateTime(date.and_hms_opt(h, 0, 0).unwrap()));
    p.shown = p.edit(|t| t.due = at(9)).unwrap();
    assert_eq!(p.shows().unwrap().due, at(9));
    p.elsewhere("SUMMARY:Do the dishes", "SUMMARY:Do all the dishes");
    let e = p.edit(|t| {
        t.title = "Dishes".into();
        t.due = at(11);
        t.priority = Priority::High;
    });
    assert_eq!(e.unwrap_err(), CHANGED);
    let shows = p.shows().unwrap();
    assert_eq!(
        (shows.title.as_str(), shows.due),
        ("Do all the dishes", at(9))
    );
}
