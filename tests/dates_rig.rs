//! The single dates of a repeating reminder that were changed by themselves, through delete, Undo and a move,
//! against a private EDS and `fake-caldav.py` (`tools/test-eds.sh`).

#[path = "../vendor/cosmic-ext-eds/eds-calendar/tests/common/mod.rs"]
mod common;

use std::time::Duration;

use common::{Rig, Server, dav_source, source, wait};
use cosmic_ext_listastic::eds_store::EdsStore;
use eds_calendar::{Client, Source};
use reminders_core::store::CHANGED_DATES;
use reminders_core::{Task, TaskStore};

fn todo(lines: &str) -> String {
    format!(
        "BEGIN:VTODO\r\nUID:water\r\nDTSTAMP:20270301T080000Z\r\n{lines}STATUS:NEEDS-ACTION\r\nEND:VTODO\r\n"
    )
}

/// A weekly reminder whose second date has a title and a day of its own.
fn water() -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//rig//EN\r\n{}{}END:VCALENDAR\r\n",
        todo(
            "SUMMARY:Water\r\nDTSTART;VALUE=DATE:20270308\r\nDUE;VALUE=DATE:20270308\r\nRRULE:FREQ=WEEKLY\r\n"
        ),
        todo(
            "RECURRENCE-ID;VALUE=DATE:20270315\r\nSUMMARY:Water the fern too\r\n\
DTSTART;VALUE=DATE:20270316\r\nDUE;VALUE=DATE:20270316\r\n"
        ),
    )
}

/// A list on a CalDAV server that holds [`water`], and the local list Errands beside it.
struct Place {
    // The server is dropped before the rig, whose folder it is in.
    server: Server,
    store: EdsStore,
    client: Client,
    remote: Source,
    errands: Source,
    _dir: tempfile::TempDir,
    _rig: Rig,
}

impl Place {
    fn new() -> Place {
        Place::with(None)
    }

    /// `date_only` names a list to treat as one that keeps no repeat, as Google's.
    fn with(date_only: Option<&str>) -> Place {
        let rig = Rig::start();
        let (server, port) = common::caldav(&rig, "water", &water(), &["--tasks"]);
        let (client, remote) = dav_source(&rig, "rig-dav", "Server", "Task List", &port, "");
        wait("both dates", || {
            let read = client.read_tasks(&remote).ok()?;
            (read.todos.len() == 2).then_some(())
        });
        let errands = source(&client.sources().unwrap(), "Errands");
        let dir = tempfile::tempdir().unwrap();
        let only = date_only.map(|name| source(&client.sources().unwrap(), name).uid);
        // The store asks what each list keeps at every read, so this stays set for the whole test.
        // SAFETY: the tests of this file run on one thread.
        unsafe {
            match &only {
                Some(uid) => std::env::set_var("LISTASTIC_DATE_ONLY", uid),
                None => std::env::remove_var("LISTASTIC_DATE_ONLY"),
            }
        }
        let store = EdsStore::open_on(Some(&rig.bus), &dir.path().join("extras.txt"));
        Place {
            server,
            store: store.expect("the store opens"),
            client,
            remote,
            errands,
            _dir: dir,
            _rig: rig,
        }
    }

    fn control(&self, name: &str, text: &str) {
        std::fs::write(self.server.dir.join(name), text).unwrap();
    }

    fn on_server(&self) -> String {
        let path = self.server.dir.join("water.ics");
        let text = std::fs::read_to_string(path).unwrap_or_default();
        text.replace("\r\n ", "")
    }

    /// Every object the server holds, whatever its file is called.
    fn server_text(&self) -> String {
        let all = std::fs::read_dir(&self.server.dir).unwrap();
        let text = all
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "ics"))
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect::<String>();
        text.replace("\r\n ", "")
    }

    /// The titles EDS holds in `list`: the series' and each changed date's, sorted.
    fn held(&self, list: &Source) -> Vec<String> {
        let todos = self.client.read_tasks(list).unwrap().todos;
        let mut titles: Vec<String> = todos
            .iter()
            .filter(|t| t.uid == "water")
            .flat_map(|t| {
                let text = t.ics.replace("\r\n ", "");
                let title = text.lines().find_map(|l| l.strip_prefix("SUMMARY:"));
                title.map(str::to_string)
            })
            .collect();
        titles.sort();
        titles
    }

    fn shown(&self, list: &Source) -> Task {
        let all = self.store.tasks(&list.uid).unwrap();
        let mut rows = all.into_iter().filter(|t| t.uid == "water");
        let row = rows.next().expect("a row");
        assert!(rows.next().is_none(), "one row");
        row
    }

    fn move_to(&mut self, from: &Source, to: &Source) -> Result<(), String> {
        let old = self.shown(from);
        let mut moved = old.clone();
        moved.list = to.uid.clone();
        self.store.move_task(&moved, &old).map_err(|e| e.0)
    }
}

const BOTH: [&str; 2] = ["Water", "Water the fern too"];

fn whole_on_server(text: &str) {
    for line in [
        "RRULE:FREQ=WEEKLY",
        "SUMMARY:Water\r\n",
        "RECURRENCE-ID;VALUE=DATE:20270315",
        "SUMMARY:Water the fern too",
        "DUE;VALUE=DATE:20270316",
    ] {
        assert!(text.contains(line), "no {line:?} in {text}");
    }
}

#[test]
fn undo_of_a_delete_brings_back_the_changed_dates() {
    let mut p = Place::new();
    let remote = p.remote.clone();
    let shown = p.shown(&remote);
    p.store.delete(&shown).unwrap();
    assert_eq!(p.server_text(), "");
    assert!(p.held(&remote).is_empty());
    p.store.undo(&shown, None).unwrap();
    assert_eq!(p.held(&remote), BOTH);
    wait("both dates", || {
        p.server_text().contains("RECURRENCE-ID").then_some(())
    });
    whole_on_server(&p.server_text());
}

#[test]
fn a_move_takes_the_changed_dates_along_and_back() {
    let mut p = Place::new();
    let (remote, errands) = (p.remote.clone(), p.errands.clone());
    p.move_to(&remote, &errands).unwrap();
    assert!(p.held(&remote).is_empty());
    assert_eq!(p.held(&errands), BOTH);
    assert_eq!(p.server_text(), "");
    p.move_to(&errands, &remote).unwrap();
    assert!(p.held(&errands).is_empty());
    assert_eq!(p.held(&remote), BOTH);
    wait("both dates", || {
        p.server_text().contains("RECURRENCE-ID").then_some(())
    });
    whole_on_server(&p.server_text());
}

#[test]
fn a_refused_delete_leaves_the_series_and_its_changed_dates() {
    let mut p = Place::new();
    let remote = p.remote.clone();
    let shown = p.shown(&remote);
    p.control("allow", "0");
    assert!(p.store.delete(&shown).is_err());
    whole_on_server(&p.on_server());
    wait("both dates", || (p.held(&remote) == BOTH).then_some(()));
}

#[test]
fn a_list_that_keeps_no_changed_dates_is_not_moved_to() {
    let mut p = Place::with(Some("Errands"));
    let (remote, errands) = (p.remote.clone(), p.errands.clone());
    let before = p.held(&errands);
    assert_eq!(p.move_to(&remote, &errands).unwrap_err(), CHANGED_DATES);
    assert_eq!(p.held(&remote), BOTH);
    assert_eq!(p.held(&errands), before);
    whole_on_server(&p.on_server());
}

#[test]
fn a_move_whose_changed_dates_cannot_be_stored_takes_the_copy_back() {
    let mut p = Place::new();
    let (remote, errands) = (p.remote.clone(), p.errands.clone());
    // The series and its changed date are in the local list, and not on the server.
    let whole = p.client.read_tasks(&remote).unwrap().todos;
    let (dates, series): (Vec<_>, Vec<_>) = whole
        .into_iter()
        .map(|t| t.ics)
        .partition(|t| t.contains("RECURRENCE-ID"));
    p.client.remove_task(&remote, "water").unwrap();
    p.client.create_task(&errands, &series[0]).unwrap();
    p.client.restore_task_dates(&errands, &dates).unwrap();
    wait("the row", || {
        p.store.reread();
        let all = p.store.tasks(&errands.uid).unwrap();
        let gone = p.store.tasks(&remote.uid).unwrap().is_empty();
        (gone && all.iter().any(|t| t.uid == "water")).then_some(())
    });
    // The server takes the series and refuses the write after it, which is the changed date.
    p.control("busy", "1 507 1");
    assert!(p.move_to(&errands, &remote).is_err());
    assert_eq!(p.held(&errands), BOTH);
    std::thread::sleep(Duration::from_secs(2));
    assert!(p.held(&remote).is_empty(), "{:?}", p.held(&remote));
    assert_eq!(p.server_text(), "");
}

#[test]
fn undo_of_a_list_delete_brings_back_the_changed_dates() {
    let mut p = Place::new();
    let garden = p.store.create_list("Garden", None).unwrap();
    let list = source(&p.client.sources().unwrap(), "Garden");
    let read = p.client.read_tasks(&p.remote).unwrap().todos;
    let (dates, series): (Vec<_>, Vec<_>) = read
        .into_iter()
        .map(|t| t.ics)
        .partition(|t| t.contains("RECURRENCE-ID"));
    p.client.create_task(&list, &series[0]).unwrap();
    p.client.restore_task_dates(&list, &dates).unwrap();
    wait("the row", || {
        p.store.reread();
        let all = p.store.tasks(&garden).unwrap();
        (!all.is_empty()).then_some(())
    });
    let mut shown = p.shown(&list);
    p.store.delete_list(&garden).unwrap();
    // What the window's Undo does: a new list, and each reminder saved into it.
    shown.list = p.store.create_list("Garden", None).unwrap();
    p.store.save(&shown).unwrap();
    let restored = source(&p.client.sources().unwrap(), "Garden");
    assert_eq!(p.held(&restored), BOTH);
}
