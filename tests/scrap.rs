//! Another program and the window, over a private bus. Needs `dbus-daemon`. The window is the real app with
//! the demo lists, without anything on screen.

use std::future::Future;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use cosmic::Application;
use cosmic_ext_listastic::app::{App, Flags, Message, Nav};
use cosmic_ext_listastic::{scrap, worker};
use scrap_core::{Card, Client, Fault, Formats, Input, Link, Part, Update, Watch};
use zbus::Connection;

struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn new(dir: &std::path::Path) -> Self {
        let config = dir.join("bus.conf");
        // No service folders: nothing of the real session can be started.
        std::fs::write(
            &config,
            r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is needed");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Bus {
            daemon,
            address: address.trim().into(),
        }
    }

    async fn connect(&self) -> Connection {
        zbus::connection::Builder::address(self.address.as_str())
            .unwrap()
            .build()
            .await
            .unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

struct Window {
    app: App,
    questions: async_channel::Receiver<scrap::Msg>,
    /// What the store thread says, as the window's subscription would pass it on.
    answers: async_channel::Receiver<worker::Done>,
}

impl Window {
    /// The demo window, on the bus.
    async fn open(bus: &Bus) -> Window {
        let flags = Flags {
            demo: true,
            ..Default::default()
        };
        let (mut app, _) = App::init(cosmic::Core::default(), flags);
        app.zone = chrono_tz::America::New_York;
        let answers = worker::take_answers().expect("the store thread answers");
        let (tx, questions) = async_channel::unbounded();
        scrap::start(&bus.connect().await, &bus.connect().await, tx)
            .await
            .unwrap();
        Window {
            app,
            questions,
            answers,
        }
    }
}

impl Window {
    /// Waits for `call` while the window answers what it is asked.
    async fn answering<T>(&mut self, call: impl Future<Output = T>) -> T {
        let mut call = std::pin::pin!(call);
        let answer = async {
            loop {
                tokio::select! {
                    done = &mut call => return done,
                    Ok(msg) = self.questions.recv() => {
                        let _ = self.app.update(Message::Scrap(msg));
                    }
                    Ok(done) = self.answers.recv() => {
                        let _ = self.app.update(Message::Stored(Box::new(done)));
                    }
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), answer)
            .await
            .expect("no answer came")
    }

    async fn next(&mut self, watch: &mut Watch) -> Card {
        match self.answering(watch.next()).await {
            Some(Update::Card(card)) => card,
            other => panic!("{other:?}"),
        }
    }

    async fn quiet(&mut self, watch: &mut Watch) {
        let update = self
            .answering(tokio::time::timeout(
                Duration::from_millis(300),
                watch.next(),
            ))
            .await;
        assert!(update.is_err(), "{update:?}");
    }
}

const SEEDLINGS: &str = "demo-water-the-seedlings";
const DENTIST: &str = "demo-call-dentist-to-move-cleaning";

fn link(uid: &str) -> Link {
    Link::new("dev.kuiperbelt.Listastic", uid).unwrap()
}

/// Whether the box is checked, and the time, as the card says them.
fn state(card: &Card) -> (bool, String) {
    let done = card
        .parts
        .iter()
        .any(|p| matches!(p, Part::CheckBox { value: true, .. }));
    let due = card.parts.iter().find_map(|p| match p {
        Part::DateTimeInput { value, .. } => Some(value.to_string()),
        _ => None,
    });
    (done, due.unwrap_or_default())
}

// One test: the environment is set for the whole process before anything runs.
#[test]
fn another_app_reads_checks_and_follows_reminders() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: no other thread of this test program reads the environment yet.
    unsafe {
        std::env::set_var("LISTASTIC_DATA_DIR", dir.path().join("lists"));
        std::env::set_var("XDG_CONFIG_HOME", dir.path());
        std::env::set_var("XDG_STATE_HOME", dir.path());
        std::env::set_var("LISTASTIC_NOW", "2026-12-21T08:00");
        std::env::remove_var("LISTASTIC_SCENE");
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(run(dir.path()));
}

async fn run(dir: &std::path::Path) {
    let bus = Bus::new(dir);
    let mut window = Window::open(&bus).await;
    let client = Client::new(bus.connect().await);

    let unknown = window.answering(client.info(&link("no-such"))).await;
    assert!(matches!(unknown, Err(Fault::NotFound(_))), "{unknown:?}");

    // A link copied from a release before still finds its reminder.
    let old = Link::new("io.github.prestonbrown.cosmic_ext_listastic", SEEDLINGS).unwrap();
    let card = window.answering(client.info(&old)).await.unwrap();
    assert_eq!(card.title, "Water the seedlings");

    // A repeating reminder moves on once, however often the same click arrives.
    let (seeds, teeth) = (link(SEEDLINGS), link(DENTIST));
    let watch = client.watch(&seeds);
    let mut seedlings = window.answering(watch).await.unwrap();
    let card = window.next(&mut seedlings).await;
    assert_eq!(card.title, "Water the seedlings");
    assert_eq!(
        state(&card),
        (false, "2026-12-21T14:00:00-05:00[America/New_York]".into())
    );
    let on = Input::Check(true);
    window
        .answering(async {
            // Both are sent before either is answered.
            let first = client.run(&seeds, "done:2026-12-21T14:00", &on);
            let second = client.run(&seeds, "done:2026-12-21T14:00", &on);
            let (first, second) = tokio::join!(first, second);
            first.unwrap();
            assert!(matches!(second, Err(Fault::NotOffered(_))), "{second:?}");
        })
        .await;
    let moved = "2026-12-23T14:00:00-05:00[America/New_York]";
    assert_eq!(
        state(&window.next(&mut seedlings).await),
        (false, moved.into())
    );
    window.quiet(&mut seedlings).await;

    // Checked in the window, the watcher hears of it once; what changes nothing says nothing.
    let watch = client.watch(&teeth);
    let mut dentist = window.answering(watch).await.unwrap();
    assert!(!state(&window.next(&mut dentist).await).0);
    let _ = window.app.update(Message::Check(DENTIST.into()));
    assert!(state(&window.next(&mut dentist).await).0);
    let _ = window.app.update(Message::Tick);
    window.quiet(&mut dentist).await;

    window
        .answering(client.run(&teeth, "done", &on))
        .await
        .unwrap();
    assert!(window.app.task(DENTIST).unwrap().done);
    assert!(state(&window.next(&mut dentist).await).0);
    window
        .answering(client.run(&teeth, "done", &Input::Check(false)))
        .await
        .unwrap();
    assert!(!state(&window.next(&mut dentist).await).0);
    assert!(!window.app.task(DENTIST).unwrap().done);
    window.quiet(&mut dentist).await;

    let list = window.app.task(DENTIST).unwrap().list.clone();

    // A list that takes no changes.
    for l in &mut window.app.lists {
        l.caps.writable &= l.id != list;
    }
    let refused = window.answering(client.run(&teeth, "done", &on)).await;
    assert!(
        matches!(&refused, Err(Fault::Refused(why)) if why == "This list is read only."),
        "{refused:?}"
    );
    window
        .answering(client.run(&teeth, "done", &Input::Check(false)))
        .await
        .unwrap();
    assert!(!state(&window.next(&mut dentist).await).0);
    for l in &mut window.app.lists {
        l.caps.writable = true;
    }

    // Deleted in the window.
    let _ = window.app.update(Message::Nav(Nav::List(list)));
    window.answering(client.show(&teeth, None)).await.unwrap();
    let _ = window.app.update(Message::Delete);
    assert_eq!(window.answering(dentist.next()).await, Some(Update::Gone));
    let gone = window.answering(client.info(&teeth)).await;
    assert!(matches!(gone, Err(Fault::NotFound(_))), "{gone:?}");

    adds(&mut window, &client).await;
}

const APP: &str = "dev.kuiperbelt.Listastic";
const OLD: &str = "io.github.prestonbrown.cosmic_ext_listastic";

fn text(words: &str) -> Formats {
    Formats::from([("text/plain".to_string(), words.as_bytes().to_vec())])
}

async fn adds(window: &mut Window, client: &Client) {
    let made = window
        .answering(client.add(APP, &text("Buy stamps\nTwenty")))
        .await
        .unwrap();
    let card = window.answering(client.info(&made)).await.unwrap();
    assert_eq!(card.title, "Buy stamps");
    let list = window.app.default_list().unwrap().id.clone();
    let task = window.app.task(made.id()).unwrap();
    assert_eq!((&task.list, task.notes.as_str()), (&list, "Twenty"));

    let calendar = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:x\r\nSUMMARY:Pay the rent\r\n\
        DUE;VALUE=DATE:20261231\r\nATTACH:file:///made/up\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
    let formats = Formats::from([("text/calendar".to_string(), calendar.as_bytes().to_vec())]);
    let made = window.answering(client.add(OLD, &formats)).await.unwrap();
    let card = window.answering(client.info(&made)).await.unwrap();
    assert_eq!(
        (card.title.as_str(), state(&card).1.as_str()),
        ("Pay the rent", "2026-12-31")
    );
    // A server's list would send the file along.
    assert!(!format!("{:?}", window.app.task(made.id())).contains("made/up"));
}
