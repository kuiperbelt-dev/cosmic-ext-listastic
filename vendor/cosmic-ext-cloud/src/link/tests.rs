//! The thread against a keyring held in memory and a folder held in memory.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use super::keys::Keys;
use super::*;
use crate::MemoryRemote;
use crate::app::Pace;
use crate::secret::Stored;

static APP: App = App {
    name: "Files",
    icon: "",
    mark: ("files", "root"),
    keyring: &["io.example.files"],
    dav_folder: "Files",
    scratch: ".files",
    takes: |_| true,
    pace: Pace {
        after_change: Duration::from_millis(20),
        every: Duration::from_secs(3600),
        on_focus: false,
    },
};

#[derive(Clone, Default)]
struct MemoryKeys(Arc<Mutex<HashMap<String, String>>>, Arc<Mutex<bool>>);

impl MemoryKeys {
    fn get(&self, account: &str) -> Option<String> {
        self.0.lock().unwrap().get(account).cloned()
    }
}

impl Keys for MemoryKeys {
    fn load(&self, _: &[&str], account: &str, _: bool) -> Result<Stored, String> {
        Ok(self.get(account).map_or(Stored::Missing, Stored::Password))
    }
    fn store(&self, _: &str, account: &str, _: &str, secret: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(account.into(), secret.into());
        Ok(())
    }
    fn remove(&self, _: &[&str], account: &str) -> Result<(), String> {
        if *self.1.lock().unwrap() {
            return Err("the prompt was dismissed".into());
        }
        self.0.lock().unwrap().remove(account);
        Ok(())
    }
}

/// Says when a run starts and ends, and holds it until the test lets it go.
struct Held {
    remote: Option<Box<dyn Remote + Send>>,
    said: Sender<&'static str>,
    go: Receiver<Result<(), Stop>>,
}

impl Job for Held {
    fn connected(&mut self, remote: Box<dyn Remote + Send>) {
        self.remote = Some(remote);
    }
    fn run(&mut self) -> Result<Done, Stop> {
        self.said.send("run").unwrap();
        let go = self.go.recv_timeout(SOON).unwrap();
        self.remote
            .as_mut()
            .unwrap()
            .list(None)
            .map_err(Stop::Remote)?;
        self.said.send("end").unwrap();
        go.map(|()| Done::default())
    }
    fn forget(&mut self) {
        self.said.send("forget").unwrap();
    }
}

const SOON: Duration = Duration::from_secs(5);
const A_WHILE: Duration = Duration::from_millis(150);

struct Rig {
    setup: Setup,
    keys: MemoryKeys,
    remote: MemoryRemote,
    /// What the service would take the secret to be now.
    token: Arc<Mutex<String>>,
    clock: Arc<Mutex<SystemTime>>,
    account: Account,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let keys = MemoryKeys::default();
    let remote = MemoryRemote::new();
    let token = Arc::new(Mutex::new("first".to_string()));
    let clock = Arc::new(Mutex::new(
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000),
    ));
    let account = Account {
        service: Service::GoogleDrive,
        url: String::new(),
        user: String::new(),
    };
    keys.store("", &account.id(), "", "first").unwrap();
    let mut setup = Setup::new(&APP, dir.path().join("memo"), Page::default());
    setup.keys = Arc::new(keys.clone());
    let (r, t, c) = (remote.clone(), token.clone(), clock.clone());
    setup.connect = Arc::new(move |_, _, _, _| {
        let token = t.clone();
        Some(Connection {
            remote: Box::new(r.clone()),
            secret: Box::new(move || token.lock().unwrap().clone()),
        })
    });
    setup.now = Arc::new(move || *c.lock().unwrap());
    Rig {
        setup,
        keys,
        remote,
        token,
        clock,
        account,
        _dir: dir,
    }
}

struct Window {
    link: Link,
    job: Receiver<&'static str>,
    go: Sender<Result<(), Stop>>,
    events: Receiver<Event>,
}

fn open(rig: &Rig) -> Window {
    let (said, job) = mpsc::channel();
    let (go, gone) = mpsc::channel();
    let (tell, events) = mpsc::channel();
    let held = Held {
        remote: None,
        said,
        go: gone,
    };
    let link = Link::open(
        rig.setup.clone(),
        Some(rig.account.clone()),
        Box::new(held),
        move |e| {
            let _ = tell.send(e);
        },
    );
    Window {
        link,
        job,
        go,
        events,
    }
}

impl Window {
    fn job(&self, what: &str) {
        assert_eq!(self.job.recv_timeout(SOON), Ok(what));
    }
    fn state(&self) -> State {
        loop {
            if let Event::State(state) = self.events.recv_timeout(SOON).unwrap() {
                return state;
            }
        }
    }
}

#[test]
fn a_renewed_token_does_not_come_back_after_disconnect() {
    let rig = rig();
    let w = open(&rig);
    w.job("run");
    *rig.token.lock().unwrap() = "renewed".into();
    // The run hangs, and Disconnect does not wait for it.
    w.link.disconnect();
    assert_eq!(w.state(), State::Syncing);
    assert_eq!(w.state(), State::Off);
    let since = std::time::Instant::now();
    while rig.keys.get("google-drive").is_some() {
        assert!(since.elapsed() < SOON, "the sign-in is still stored");
        std::thread::yield_now();
    }
    w.go.send(Ok(())).unwrap();
    // What was synced is forgotten once the run is over, not during it.
    w.job("end");
    w.job("forget");
    let _ = w.link.close(SOON);
    assert_eq!(rig.keys.get("google-drive"), None);
    assert!(
        w.events.try_iter().next().is_none(),
        "the old run was heard"
    );
}

#[test]
fn a_refused_sign_in_is_not_sent_again_before_its_time() {
    let rig = rig();
    rig.remote.set_signed_out(true);
    let w = open(&rig);
    w.job("run");
    w.go.send(Ok(())).unwrap();
    assert_eq!(w.state(), State::Syncing);
    assert_eq!(w.state(), State::SignedOut);
    w.link.changed();
    assert!(w.job.recv_timeout(A_WHILE).is_err());
    let _ = w.link.close(SOON);

    let (said, runs) = mpsc::channel();
    let (go, gone) = mpsc::channel();
    let mut job = Held {
        remote: None,
        said,
        go: gone,
    };
    let after = |minutes: u64| *rig.clock.lock().unwrap() += Duration::from_secs(minutes * 60);
    let refused = Once::Ran(Err(Stop::Remote(remote::Error::Auth)));
    assert_eq!(once(&rig.setup, &rig.account, &mut job), Once::Waiting);
    assert!(runs.try_recv().is_err());
    after(1);
    go.send(Ok(())).unwrap();
    assert_eq!(once(&rig.setup, &rig.account, &mut job), refused);
    after(4);
    assert_eq!(once(&rig.setup, &rig.account, &mut job), Once::Waiting);
    after(1);
    go.send(Ok(())).unwrap();
    assert_eq!(once(&rig.setup, &rig.account, &mut job), refused);
}

#[test]
fn a_change_during_a_run_is_followed_by_one_more_and_every_run_ends() {
    let rig = rig();
    let w = open(&rig);
    w.job("run");
    for _ in 0..3 {
        w.link.changed();
    }
    assert!(w.job.recv_timeout(A_WHILE).is_err(), "two runs at once");
    w.go.send(Ok(())).unwrap();
    w.job("end");
    w.job("run");
    w.go.send(Err(Stop::Local("disk".into()))).unwrap();
    w.job("end");
    assert!(w.job.recv_timeout(A_WHILE).is_err(), "a third run");
    assert_eq!(w.state(), State::Syncing);
    assert!(matches!(w.state(), State::Synced { failed: 0, .. }));
    assert_eq!(w.state(), State::Syncing);
    assert_eq!(w.state(), State::Failed);
}

#[test]
fn a_sign_in_that_could_not_be_removed_is_not_taken_up_again() {
    let rig = rig();
    *rig.keys.1.lock().unwrap() = true;
    let w = open(&rig);
    w.job("run");
    w.go.send(Ok(())).unwrap();
    w.job("end");
    w.link.disconnect();
    w.job("forget");
    let _ = w.link.close(SOON);
    assert!(rig.keys.get("google-drive").is_some(), "the removal failed");

    // Neither a run without a window nor the next window uses what is left.
    let ran = once(&rig.setup, &rig.account, &mut job_for_once());
    assert_eq!(ran, Once::NotConnected);
    let job = job_for_once();
    let (tell, events) = mpsc::channel();
    let link = Link::open(rig.setup.clone(), None, Box::new(job), move |e| {
        let _ = tell.send(e);
    });
    link.adopt(rig.account.clone());
    std::thread::sleep(A_WHILE);
    assert!(
        !events
            .try_iter()
            .any(|e| matches!(e, Event::Account(Some(_))))
    );
    let _ = link.close(SOON);

    // Once the keyring lets go, it is removed.
    *rig.keys.1.lock().unwrap() = false;
    assert_eq!(
        once(&rig.setup, &rig.account, &mut job_for_once()),
        Once::NotConnected
    );
    assert_eq!(rig.keys.get("google-drive"), None);
}

fn job_for_once() -> Held {
    Held {
        remote: None,
        said: mpsc::channel().0,
        go: mpsc::channel().1,
    }
}
