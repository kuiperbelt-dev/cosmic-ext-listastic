//! The exchange of the kept fields against a pretend Drive and a pretend WebDAV server: each data folder is one
//! computer.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::NaiveDate;
use cosmic_ext_cloud::drive::Drive;
use cosmic_ext_cloud::remote::{Cond, Remote};
use cosmic_ext_cloud::signin::{Handle, Session};
use cosmic_ext_cloud::webdav::WebDav;
use cosmic_ext_listastic::exchange::{APP, Outcome, Trouble, exchange, google_drive};
use reminders_core::shared::{Lists, Unreadable};
use reminders_core::{Caps, Due, Extras, Freq, Repeat, Task};
use serde_json::{Value, json};

#[path = "../vendor/cosmic-ext-cloud/tests/davserver/mod.rs"]
mod davserver;
#[path = "../vendor/cosmic-ext-cloud/tests/drivestub/mod.rs"]
mod drivestub;
use davserver::DavServer;
use drivestub::Stub;

const FILE: &str = "listastic-extras.json";

/// Where the computers meet.
enum Service {
    Drive(Stub),
    Server {
        server: DavServer,
        _files: tempfile::TempDir,
    },
}

impl Service {
    fn drive() -> Service {
        Service::Drive(Stub::start())
    }

    fn server() -> Service {
        let dir = tempfile::tempdir().unwrap();
        Service::Server {
            server: DavServer::start(dir.path(), "kit", "made-up"),
            _files: dir,
        }
    }

    fn both() -> [Service; 2] {
        [Service::drive(), Service::server()]
    }

    /// A new connection, and the account it is.
    fn connect(&self) -> (Box<dyn Remote>, &'static str) {
        match self {
            Service::Drive(stub) => {
                let (config, urls) = stub.google();
                let session = Handle::from(Session::new(config, "refresh"));
                (
                    Box::new(Drive::new(&APP, session, urls, None)),
                    "google-drive",
                )
            }
            Service::Server { server, .. } => {
                let remote = WebDav::new(&APP, &server.url(), "kit", "made-up");
                (Box::new(remote), "webdav-000000000000")
            }
        }
    }

    fn read(&self) -> String {
        let data = self.connect().0.get(FILE).expect("the file").data;
        String::from_utf8(data).unwrap()
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.read()).unwrap()
    }

    /// Another computer's save.
    fn save(&self, content: &str) {
        let mut remote = self.connect().0;
        let rev = remote.look(FILE).unwrap().expect("the file").etag;
        remote
            .put(FILE, content.as_bytes(), &Cond::Match(rev), None)
            .unwrap();
    }
}

struct Computer {
    _dir: tempfile::TempDir,
    extras: PathBuf,
    list: &'static str,
}

impl Computer {
    fn new(list: &'static str) -> Computer {
        let dir = tempfile::tempdir().unwrap();
        let extras = dir.path().join("eds-extras.txt");
        Computer {
            _dir: dir,
            extras,
            list,
        }
    }

    fn try_exchange(&self, service: &Service) -> Result<Outcome, Trouble> {
        let mut lists = Lists::default();
        lists.add(self.list, "gtasks::errands", &Caps::DATE_ONLY);
        let (mut remote, account) = service.connect();
        exchange(
            remote.as_mut(),
            account,
            &self.extras,
            &lists,
            &BTreeMap::new(),
        )
    }

    fn exchange(&self, service: &Service) -> Outcome {
        self.try_exchange(service).expect("the exchange")
    }

    fn keep(&self, task: &Task) {
        Extras::update(&self.extras, |x| {
            x.strip_new(task, &Caps::DATE_ONLY);
        })
        .unwrap();
    }

    /// The time shown for a reminder its list has with this day of March.
    fn due(&self, uid: &str, day: u32) -> Option<Due> {
        let mut t = Task::new("x");
        t.uid = uid.into();
        t.due = Some(Due::Date(march(day)));
        Extras::load(&self.extras)
            .unwrap()
            .apply(&mut t, &Caps::DATE_ONLY);
        t.due
    }
}

fn march(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 3, day).unwrap()
}

fn at(day: u32, h: u32, m: u32) -> Due {
    Due::DateTime(march(day).and_hms_opt(h, m, 0).unwrap())
}

fn task(uid: &str, due: Due) -> Task {
    let mut t = Task::new("Call the plumber");
    t.uid = uid.into();
    t.due = Some(due);
    t
}

#[test]
fn a_time_series_and_section_arrive_under_the_other_computers_list() {
    for service in Service::both() {
        arrives_under_the_other_computers_list(&service);
    }
}

fn arrives_under_the_other_computers_list(service: &Service) {
    let (a, b) = (Computer::new("a-list"), Computer::new("b-list"));
    let mut timed = task("t1", at(5, 9, 30));
    timed.section = Some("Bills".into());
    a.keep(&timed);
    let mut bins = task("t2", at(8, 19, 0));
    bins.title = "Bins".into();
    bins.list = "a-list".into();
    bins.repeat = Some(Repeat::every(Freq::Weekly, 1));
    Extras::update(&a.extras, |x| {
        x.strip(&bins, &Caps::DATE_ONLY);
        x.set_sections("a-list", &["Bills".to_string()]);
    })
    .unwrap();

    a.exchange(service);
    b.exchange(service);

    assert_eq!(b.due("t1", 5), Some(at(5, 9, 30)));
    let kept = Extras::load(&b.extras).unwrap();
    assert_eq!(kept.sections("b-list"), ["Bills"]);
    let text = kept.to_text();
    for line in ["due=20270308T190000\n", "section=Bins\n", "parent=b-list\n"] {
        assert!(text.contains(line), "{line} in {text}");
    }
    assert!(!text.contains("a-list"), "{text}");
}

#[test]
fn a_save_between_the_look_and_the_upload_is_not_lost() {
    let service = Service::drive();
    let a = Computer::new("a-list");
    a.keep(&task("t1", at(5, 9, 30)));
    a.exchange(&service);

    let mut theirs = service.json();
    theirs["tasks"]["t3"] = json!({ "date": "2027-03-07", "time": "11:00" });
    let Service::Drive(stub) = &service else {
        unreachable!()
    };
    stub.state().race = Some((FILE.into(), theirs.to_string()));
    a.keep(&task("t1", at(5, 10, 15)));
    a.exchange(&service);

    assert!(stub.state().race.is_none(), "the other save happened");
    let merged = service.json();
    assert_eq!(merged["tasks"]["t1"]["time"], "10:15");
    assert_eq!(merged["tasks"]["t3"]["time"], "11:00");
    assert_eq!(a.due("t1", 5), Some(at(5, 10, 15)));
    assert_eq!(a.due("t3", 7), Some(at(7, 11, 0)));
}

#[test]
fn a_lost_extras_file_and_an_unreadable_drive_file_lose_nothing() {
    for service in Service::both() {
        let a = Computer::new("a-list");
        a.keep(&task("t1", at(5, 9, 30)));
        a.exchange(&service);

        std::fs::remove_file(&a.extras).unwrap();
        a.exchange(&service);
        assert_eq!(service.json()["tasks"]["t1"]["time"], "09:30");
        assert_eq!(a.due("t1", 5), Some(at(5, 9, 30)));

        let here = std::fs::read_to_string(&a.extras).unwrap();
        for (content, why) in [
            ("{", Unreadable::Broken),
            (r#"{"format":2}"#, Unreadable::Newer),
        ] {
            service.save(content);
            match a.try_exchange(&service) {
                Err(Trouble::Unreadable(found)) => assert_eq!(found, why),
                other => panic!("{other:?}"),
            }
            assert_eq!(service.read(), content);
            assert_eq!(std::fs::read_to_string(&a.extras).unwrap(), here);
        }
    }
}

#[test]
fn a_folder_deleted_for_good_is_made_anew() {
    let service = Service::drive();
    let a = Computer::new("a-list");
    a.keep(&task("t1", at(5, 9, 30)));
    a.exchange(&service);

    let Service::Drive(stub) = &service else {
        unreachable!()
    };
    stub.delete("Listastic");
    a.exchange(&service);

    assert_eq!(service.json()["tasks"]["t1"]["time"], "09:30");
}

#[test]
fn a_change_made_after_a_broken_off_exchange_stays() {
    let service = Service::drive();
    let (a, b) = (Computer::new("a-list"), Computer::new("b-list"));
    a.keep(&task("t1", at(5, 9, 30)));
    a.exchange(&service);
    b.exchange(&service);
    b.keep(&task("t1", at(5, 11, 0)));
    b.exchange(&service);

    a.keep(&task("t2", at(6, 8, 0)));
    let Service::Drive(stub) = &service else {
        unreachable!()
    };
    stub.state().cut_upload = true;
    a.try_exchange(&service).expect_err("the upload broke off");
    assert_eq!(a.due("t1", 5), Some(at(5, 11, 0)));
    a.keep(&task("t1", at(5, 9, 30)));
    a.exchange(&service);

    assert_eq!(a.due("t1", 5), Some(at(5, 9, 30)));
    assert_eq!(service.json()["tasks"]["t1"]["time"], "09:30");
}

/// A server has no file ids: what the file holds says whether it is the one the last exchange left.
#[test]
fn a_file_made_anew_on_a_server_by_a_computer_that_was_behind_takes_no_time_away() {
    let service = Service::server();
    let (a, b) = (Computer::new("a-list"), Computer::new("b-list"));
    a.keep(&task("t1", at(5, 9, 30)));
    a.exchange(&service);
    b.exchange(&service);
    a.keep(&task("t2", at(6, 8, 0)));
    a.exchange(&service);

    let Service::Server { server, .. } = &service else {
        unreachable!()
    };
    std::fs::remove_file(server.root.join(FILE)).unwrap();
    b.exchange(&service);
    a.exchange(&service);

    assert_eq!(a.due("t1", 5), Some(at(5, 9, 30)));
    assert_eq!(a.due("t2", 6), Some(at(6, 8, 0)));
    assert_eq!(service.json()["tasks"]["t2"]["time"], "08:00");
}

/// The state file and the file on Drive as 0.4.0~test2 leaves them: no account and no revision named.
#[test]
fn what_an_earlier_exchange_with_drive_left_goes_on_without_a_new_upload() {
    let service = Service::drive();
    let a = Computer::new("a-list");
    a.keep(&task("t1", at(5, 9, 30)));
    a.exchange(&service);
    let path = a.extras.with_file_name("eds-extras-shared.json");
    let now: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let left = json!({
        "folder": now["folder"], "file": now["file"], "drive": now["drive"], "base": now["base"], "fault": "",
    });
    std::fs::write(&path, left.to_string()).unwrap();
    let Service::Drive(stub) = &service else {
        unreachable!()
    };
    stub.state().calls.clear();

    assert_eq!(google_drive().id(), "google-drive");
    let done = a.exchange(&service);
    assert_eq!(
        done,
        Outcome::Done {
            sent: false,
            taken: false
        }
    );
    let calls = stub.state().calls.clone();
    assert!(!calls.iter().any(|c| c.contains("/upload")), "{calls:?}");
    assert_eq!(stub.count(FILE), 1);

    // A change made here since: against the old base it is this computer's, and it goes up.
    std::fs::write(&path, left.to_string()).unwrap();
    a.keep(&task("t1", at(5, 10, 0)));
    a.exchange(&service);

    assert_eq!(service.json()["tasks"]["t1"]["time"], "10:00");
    assert_eq!(a.due("t1", 5), Some(at(5, 10, 0)));
}
