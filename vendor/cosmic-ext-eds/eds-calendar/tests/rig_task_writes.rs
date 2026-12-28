//! Changing and removing a task that someone else has changed since it was read (`tools/test-eds.sh test`): another
//! program on the same EDS, and another device whose change is on the server and not yet in EDS.

mod common;

use std::time::Duration;

use common::{Rig, Server, caldav, dav_source, wait};
use eds_calendar::{
    Client, Config, Error, Handle, Request, Source, TASK_CHANGED, TASK_GONE, start,
};

const TASK: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//rig//EN\r\nBEGIN:VTODO\r\nUID:todo\r\n\
DTSTAMP:20270301T080000Z\r\nSUMMARY:Old\r\nDUE;VALUE=DATE:20270310\r\nX-OTHER-APP;X-A=\"b:c\":a\\,b\r\n\
STATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

struct Place {
    // Dropped before the rig, whose folder it is in.
    server: Server,
    client: Client,
    source: Source,
    /// Keeps the list open, as an app does. EDS asks the server for news when a list is opened anew.
    _watch: Handle,
    _rig: Rig,
}

fn remote() -> Place {
    let rig = Rig::start();
    let (server, port) = caldav(&rig, "todo", TASK, &["--tasks"]);
    let (client, source) = dav_source(&rig, "rig-dav", "Server", "Task List", &port, "");
    wait("task", || {
        let read = client.read_tasks(&source).ok()?;
        (read.todos.len() == 1).then_some(())
    });
    let watch = start(Config {
        bus_address: Some(rig.bus.clone()),
        ..Config::default()
    });
    watch.send(Request::Watch(vec![source.clone()]));
    std::thread::sleep(Duration::from_millis(1500));
    Place {
        server,
        client,
        source,
        _watch: watch,
        _rig: rig,
    }
}

impl Place {
    fn control(&self, name: &str, text: &str) {
        std::fs::write(self.server.dir.join(name), text).unwrap();
    }

    /// Another device puts `new` in place of `old`, just before the next write from here arrives.
    fn elsewhere(&self, old: &str, new: &str) {
        self.control("before", &format!("1|{old}=>{new}"));
    }

    fn on_server(&self) -> Option<String> {
        std::fs::read_to_string(self.server.dir.join("todo.ics")).ok()
    }

    /// The lines of the task on the server that matter here.
    fn says(&self) -> String {
        lines(&self.on_server().expect("the task is on the server"))
    }
}

fn lines(text: &str) -> String {
    let text = text.replace("\r\n ", "");
    let mut all: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("SUMMARY") || l.starts_with("DUE"))
        .collect();
    all.sort_unstable();
    all.join(" ")
}

fn stored(client: &Client, source: &Source, uid: &str) -> Option<String> {
    let all = client.read_tasks(source).unwrap().todos;
    all.into_iter().find(|t| t.uid == uid).map(|t| t.ics)
}

/// Makes `line`, by its name, the one of the text.
fn with(text: &str, line: &str) -> String {
    let name = &line[..line.find([':', ';']).unwrap()];
    let changed = text.lines().map(|l| {
        let same = l.starts_with(name) && l[name.len()..].starts_with([':', ';']);
        if same { line } else { l }
    });
    changed.map(|l| format!("{}\r\n", l.trim_end())).collect()
}

/// An edit of the title alone, made from a task titled Old.
fn title(client: &Client, source: &Source, uid: &str, new: &str) -> Result<(), Error> {
    client.change_task(source, uid, &mut |now| {
        if !now.contains("SUMMARY:Old") && !now.contains("SUMMARY:Post the parcel") {
            return Err(Error(TASK_CHANGED.into()));
        }
        Ok(Some(with(now, &format!("SUMMARY:{new}"))))
    })
}

#[test]
fn a_change_of_another_device_that_eds_has_not_seen_stays() {
    let p = remote();
    p.elsewhere("20270310", "20270320");
    title(&p.client, &p.source, "todo", "New").unwrap();
    assert_eq!(p.says(), "DUE;VALUE=DATE:20270320 SUMMARY:New");
    let held = stored(&p.client, &p.source, "todo").unwrap();
    assert_eq!(lines(&held), "DUE;VALUE=DATE:20270320 SUMMARY:New");
    let on_server = p.on_server().unwrap().replace("\r\n ", "");
    assert!(on_server.contains("X-OTHER-APP;X-A=\"b:c\":a\\,b\r\n"));
}

#[test]
fn a_task_removed_by_another_device_is_not_brought_back() {
    let p = remote();
    std::fs::remove_file(p.server.dir.join("todo.ics")).unwrap();
    let e = title(&p.client, &p.source, "todo", "New").unwrap_err();
    assert_eq!(e.0, TASK_GONE);
    assert_eq!(p.on_server(), None);
    wait("the list without it", || {
        stored(&p.client, &p.source, "todo").is_none().then_some(())
    });
}

#[test]
fn a_removal_leaves_a_task_that_another_device_changed() {
    let p = remote();
    p.control("todo.ics", &with(TASK, "SUMMARY:Theirs"));
    let mut same = |now: &str| now.contains("SUMMARY:Old");
    let e = p.client.remove_task_if(&p.source, "todo", &mut same);
    assert_eq!(e.unwrap_err().0, TASK_CHANGED);
    assert_eq!(p.says(), "DUE;VALUE=DATE:20270310 SUMMARY:Theirs");
}

#[test]
fn an_edit_right_after_another_stays_on_a_server_whose_reads_are_behind() {
    let p = remote();
    p.control("noetag", "");
    p.control("lag", "2");
    title(&p.client, &p.source, "todo", "New").unwrap();
    let due = "DUE;VALUE=DATE:20270320";
    let mut make = |now: &str| Ok(Some(with(now, due)));
    p.client.change_task(&p.source, "todo", &mut make).unwrap();
    assert_eq!(p.says(), format!("{due} SUMMARY:New"));
    // What the server had before is not taken for someone else's change.
    let mut again = |now: &str| match now.contains(due) {
        true => Ok(Some(with(now, "SUMMARY:Newer"))),
        false => Err(Error(TASK_CHANGED.into())),
    };
    p.client.change_task(&p.source, "todo", &mut again).unwrap();
    assert_eq!(p.says(), format!("{due} SUMMARY:Newer"));
}
