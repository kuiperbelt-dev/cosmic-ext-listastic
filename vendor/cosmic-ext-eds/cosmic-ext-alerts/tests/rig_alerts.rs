//! The service against a private EDS and a fake notification daemon on the rig's private bus
//! (`tools/test-eds.sh`). Nothing here reaches the user's session bus, EDS, notification daemon or
//! autostart folder: HOME and every XDG folder are inside the rig's scratch folder.
//!
//! Run with `tools/test-eds.sh test-alerts`. Each test starts its own rig and runs the real binary.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Timelike, Utc};
use eds_calendar::alerts::{Files, Status, status};
use eds_calendar::rig::Rig;
use eds_calendar::{Draft, Kind, Scope, Source};
use reminders_core::{Caps, Due, Extras, Repeat, Task};
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

#[path = "rig_alerts/forgotten.rs"]
mod forgotten;

const SERVICE_NAME: &str = "io.github.prestonbrown.cosmic_ext_alerts";
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const EAN_NAME: &str = "org.gnome.Evolution-alarm-notify";

// ---------------------------------------------------------------------------------------------
// The fake notification daemon

#[derive(Debug, Clone)]
struct Posted {
    replaces: u32,
    summary: String,
    body: String,
    actions: Vec<String>,
    app: String,
    id: u32,
}

struct Daemon {
    posted: Mutex<Sender<Posted>>,
    next_id: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Daemon {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        _app_name: String,
        replaces: u32,
        _icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _expire: i32,
    ) -> u32 {
        let id = if replaces != 0 {
            replaces
        } else {
            self.next_id.fetch_add(1, Ordering::SeqCst)
        };
        let app = hints
            .get("desktop-entry")
            .and_then(|v| String::try_from(v.clone()).ok())
            .unwrap_or_default();
        let _ = self.posted.lock().unwrap().send(Posted {
            replaces,
            summary,
            body,
            actions,
            app,
            id,
        });
        id
    }

    fn close_notification(&self, _id: u32) {}
}

struct Fake {
    conn: Connection,
    posted: Receiver<Posted>,
    bus: String,
}

fn own_daemon(bus: &str) -> (Connection, Receiver<Posted>) {
    let (tx, posted) = channel();
    let conn = zbus::blocking::connection::Builder::address(bus)
        .unwrap()
        .name(NOTIFICATIONS)
        .unwrap()
        .serve_at(
            PATH,
            Daemon {
                posted: Mutex::new(tx),
                // Each daemon run numbers its cards from the start.
                next_id: Arc::new(AtomicU32::new(1)),
            },
        )
        .unwrap()
        .build()
        .unwrap();
    (conn, posted)
}

impl Fake {
    fn start(bus: &str) -> Fake {
        let (conn, posted) = own_daemon(bus);
        Fake {
            conn,
            posted,
            bus: bus.into(),
        }
    }

    fn next(&self, within: Duration) -> Posted {
        self.posted
            .recv_timeout(within)
            .expect("a card within the time limit")
    }

    fn none_for(&self, d: Duration) {
        if let Ok(p) = self.posted.recv_timeout(d) {
            panic!("unexpected card: {p:?}");
        }
    }

    fn emit(
        conn: &Connection,
        member: &str,
        body: &(u32, impl serde::Serialize + zbus::zvariant::Type),
    ) {
        conn.emit_signal(None::<&str>, PATH, NOTIFICATIONS, member, body)
            .unwrap();
    }

    /// The user picks `key` on card `id`; like COSMIC's daemon, the card then closes as dismissed.
    fn action(&self, id: u32, key: &str) {
        Self::emit(&self.conn, "ActionInvoked", &(id, key.to_string()));
        Self::emit(&self.conn, "NotificationClosed", &(id, 2u32));
    }

    /// The daemon restarts: a new one takes the name and counts ids from the start. Returns the old
    /// connection, which can still send signals.
    fn restart(&mut self) -> Connection {
        self.conn.release_name(NOTIFICATIONS).unwrap();
        let (conn, posted) = own_daemon(&self.bus);
        self.posted = posted;
        std::mem::replace(&mut self.conn, conn)
    }
}

// ---------------------------------------------------------------------------------------------
// The service

struct Service {
    child: Child,
    log: PathBuf,
}

fn rig_env(rig: &Rig) -> Vec<(String, String)> {
    let out = Command::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/test-eds.sh"))
        .arg("env")
        .arg(&rig.dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// A folder of stand-in programs the service may start: each records its arguments.
fn stubs(rig: &Rig) -> PathBuf {
    let dir = rig.dir.join("stubs");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["cosmic-ext-calendar", "cosmic-ext-listastic"] {
        let p = dir.join(name);
        std::fs::write(
            &p,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}/{name}.args\"\n",
                dir.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

fn bus(rig: &Rig) -> Connection {
    zbus::blocking::connection::Builder::address(rig.bus.as_str())
        .unwrap()
        .build()
        .unwrap()
}

fn has_owner(conn: &Connection, name: &str) -> bool {
    zbus::blocking::fdo::DBusProxy::new(conn)
        .unwrap()
        .name_has_owner(name.try_into().unwrap())
        .unwrap()
}

fn wait_for(what: &str, limit: Duration, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Service {
    fn start(rig: &Rig) -> Service {
        Self::start_with(rig, &[])
    }

    /// Starts a service whose watcher reads its lists only after the first command has arrived.
    fn start_command_first(rig: &Rig) -> Service {
        Self::start_with(rig, &[("COSMIC_EXT_ALERTS_COMMAND_FIRST", "1")])
    }

    fn start_with(rig: &Rig, env: &[(&str, &str)]) -> Service {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cosmic-ext-alerts"));
        cmd.env_clear();
        for (k, v) in rig_env(rig) {
            cmd.env(k, v);
        }
        cmd.env("XDG_CURRENT_DESKTOP", "COSMIC");
        // The rig's lists are all local; this one stands in for a Google list.
        cmd.env("COSMIC_EXT_ALERTS_NO_NOTIFY", "Chores");
        // Snooze and dismiss state must outlive a restart, as dconf keeps it on a desktop.
        cmd.env("GSETTINGS_BACKEND", "keyfile");
        cmd.env("PATH", format!("{}:/usr/bin:/bin", stubs(rig).display()));
        cmd.envs(env.iter().copied());
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(rig.dir.join("alerts.log"))
            .unwrap();
        cmd.stdout(Stdio::null()).stderr(log);
        let child = cmd.spawn().unwrap();
        let conn = bus(rig);
        wait_for("the service's name", Duration::from_secs(10), || {
            has_owner(&conn, SERVICE_NAME)
        });
        Service {
            child,
            log: rig.dir.join("alerts.log"),
        }
    }

    fn stop(&mut self) -> ExitStatus {
        // SAFETY: a child this test started.
        unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s;
            }
            assert!(
                Instant::now() < deadline,
                "the service did not stop on SIGTERM"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::thread::panicking() {
            eprintln!(
                "service log:\n{}",
                std::fs::read_to_string(&self.log).unwrap_or_default()
            );
        }
    }
}

fn log_of(rig: &Rig) -> String {
    std::fs::read_to_string(rig.dir.join("alerts.log")).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Fixture helpers

fn source(rig: &Rig, name: &str) -> Source {
    rig.client()
        .sources()
        .unwrap()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap()
}

fn stamp(t: DateTime<Utc>) -> String {
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

/// An event that starts ten minutes after its one alarm, due `offset` seconds from now.
/// EDS skips an alarm due before its calendar last notified, so an alarm added to show that the
/// watcher runs is due a little in the future.
fn add_event(rig: &Rig, uid: &str, summary: &str, offset: i64) -> DateTime<Utc> {
    let trigger = Utc::now() + chrono::Duration::seconds(offset);
    let start = trigger + chrono::Duration::minutes(10);
    let text = format!(
        "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:{now}\r\nSUMMARY:{summary}\r\nLOCATION:Room 4\r\nDTSTART:{s}\r\nDTEND:{e}\r\nBEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:{uid}-alarm\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:{t}\r\nEND:VALARM\r\nEND:VEVENT\r\n",
        now = stamp(Utc::now()),
        s = stamp(start),
        e = stamp(start + chrono::Duration::minutes(30)),
        t = stamp(trigger),
    );
    rig.client()
        .create_event_text(&source(rig, "Work"), &text)
        .unwrap();
    trigger
}

fn add_task(rig: &Rig, uid: &str, summary: &str, offset: i64) {
    add_task_at(
        rig,
        uid,
        summary,
        Utc::now() + chrono::Duration::seconds(offset),
    );
}

/// Tasks that must share a card are given one trigger time.
fn add_task_at(rig: &Rig, uid: &str, summary: &str, trigger: DateTime<Utc>) {
    let due = trigger + chrono::Duration::minutes(30);
    let text = format!(
        "BEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:{now}\r\nSUMMARY:{summary}\r\nDUE:{d}\r\nSTATUS:NEEDS-ACTION\r\nBEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:{uid}-alarm\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:{t}\r\nEND:VALARM\r\nEND:VTODO\r\n",
        now = stamp(Utc::now()),
        d = stamp(due),
        t = stamp(trigger),
    );
    let chores = source(rig, "Chores");
    assert_eq!(chores.kind, Kind::TaskList);
    rig.client().create_task(&chores, &text).unwrap();
}

/// The shared GSettings key, as the keyfile backend stores it.
fn setting(rig: &Rig, key: &str) -> String {
    let text = std::fs::read_to_string(rig.dir.join("config/glib-2.0/settings/keyfile"))
        .unwrap_or_default();
    text.lines()
        .find(|l| l.starts_with(&format!("{key}=")))
        .unwrap_or("")
        .to_string()
}

fn set_config(rig: &Rig, key: &str, value: &str) {
    let dir = rig.dir.join("config/cosmic").join(SERVICE_NAME).join("v1");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(key), value).unwrap();
}

// ---------------------------------------------------------------------------------------------
// The methods the apps call

const APP_PATH: &str = "/io/github/prestonbrown/cosmic_ext_alerts";
const APP_INTERFACE: &str = "io.github.prestonbrown.CosmicExtAlerts1";

fn snooze(rig: &Rig, tasks: &[(&str, &str)], until: i64) -> u32 {
    let reply = bus(rig)
        .call_method(
            Some(SERVICE_NAME),
            APP_PATH,
            Some(APP_INTERFACE),
            "Snooze",
            &(tasks, until),
        )
        .unwrap();
    reply.body().deserialize().unwrap()
}

fn dismiss(rig: &Rig, tasks: &[(&str, &str)]) -> u32 {
    let reply = bus(rig)
        .call_method(
            Some(SERVICE_NAME),
            APP_PATH,
            Some(APP_INTERFACE),
            "Dismiss",
            &(tasks,),
        )
        .unwrap();
    reply.body().deserialize().unwrap()
}

const CARD: Duration = Duration::from_secs(30);
const QUIET: Duration = Duration::from_secs(6);

// ---------------------------------------------------------------------------------------------
// Tests

#[test]
fn a_past_due_alarm_shows_once_and_not_again_after_a_restart() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    add_event(&rig, "late", "Missed sync", -120);
    let mut service = Service::start(&rig);
    let card = fake.next(CARD);
    assert_eq!(card.summary, "Missed sync");
    assert!(
        card.body.ends_with("Room 4\nClick to open in Calendar"),
        "{}",
        card.body
    );
    assert_eq!(card.app, "io.github.prestonbrown.cosmic_ext_calendar");
    assert_eq!(card.actions[0], "default");
    assert!(card.actions.contains(&"snooze-10".to_string()));
    assert!(card.actions.contains(&"dismiss".to_string()));
    fake.none_for(QUIET);
    assert!(setting(&rig, "reminders-past").contains("late-alarm"));

    assert!(service.stop().success());
    let _service = Service::start(&rig);
    // A new alarm proves the restarted watcher runs; the old one must not come with it.
    add_event(&rig, "fresh", "Fresh alarm", 2);
    let card = fake.next(CARD);
    assert_eq!(card.summary, "Fresh alarm");
    fake.none_for(QUIET);
    // Not dismissed: it stays in the shared past list for other EDS clients.
    assert!(setting(&rig, "reminders-past").contains("late-alarm"));
}

/// Every fourth week from a week ago, and one extra date: today, which with the later ones moves to where its alert is
/// due in a few seconds.
#[test]
fn an_extra_date_changed_with_the_later_ones_alerts_once() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    let due = (Utc::now() + chrono::Duration::seconds(12))
        .with_nanosecond(0)
        .unwrap();
    let start = due + chrono::Duration::minutes(10);
    let was = start + chrono::Duration::hours(1);
    let week = chrono::Duration::days(7);
    let half = chrono::Duration::minutes(30);
    let text = format!(
        "BEGIN:VEVENT\r\nUID:extra\r\nDTSTAMP:{now}\r\nSUMMARY:Choir\r\nDTSTART:{first}\r\nDTEND:{end}\r\n\
         RRULE:FREQ=WEEKLY;INTERVAL=4\r\nRDATE:{was}\r\nBEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:extra-alarm\r\n\
         ACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\n",
        now = stamp(Utc::now()),
        first = stamp(was - week),
        end = stamp(was - week + half),
        was = stamp(was),
    );
    let (client, work) = (rig.client(), source(&rig, "Work"));
    client.create_event_text(&work, &text).unwrap();
    let day = chrono::Duration::days(1);
    let read = client.read_calendar(&work, chrono_tz::UTC, was - day, was + day);
    let mut events = read.unwrap().events.into_iter();
    let extra = events.find(|e| e.start == was.naive_utc()).unwrap();
    let draft = Draft {
        summary: "Choir, earlier".into(),
        location: String::new(),
        description: String::new(),
        all_day: false,
        start: start.naive_utc(),
        end: (start + half).naive_utc(),
        zone: chrono_tz::UTC,
        repeat: eds_calendar::Repeat::Unchanged,
        alarms: None,
    };
    client
        .modify_event_saving(&work, &extra, Scope::Following, &draft)
        .unwrap();
    let card = fake.next(CARD);
    assert_eq!(card.summary, "Choir, earlier");
    assert!(Utc::now() >= due);
    fake.none_for(QUIET);
}

#[test]
fn a_dismissed_alarm_leaves_the_shared_list_and_never_returns() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let mut service = Service::start(&rig);
    add_event(&rig, "dis", "Dismiss me", 2);
    let card = fake.next(CARD);
    assert_eq!(card.summary, "Dismiss me");
    wait_for(
        "the reminder in the past list",
        Duration::from_secs(5),
        || setting(&rig, "reminders-past").contains("dis-alarm"),
    );
    fake.action(card.id, "dismiss");
    wait_for("the dismissal", Duration::from_secs(10), || {
        !setting(&rig, "reminders-past").contains("dis-alarm")
    });
    assert!(service.stop().success());
    let _service = Service::start(&rig);
    add_event(&rig, "after", "After restart", 2);
    assert_eq!(fake.next(CARD).summary, "After restart");
    fake.none_for(QUIET);
}

#[test]
fn two_events_in_the_same_minute_get_one_card_each() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    add_event(&rig, "one", "First meeting", 3);
    add_event(&rig, "two", "Second meeting", 3);
    let mut got = [fake.next(CARD), fake.next(CARD)];
    got.sort_by(|a, b| a.summary.cmp(&b.summary));
    assert_eq!(got[0].summary, "First meeting");
    assert_eq!(got[1].summary, "Second meeting");
    assert_ne!(got[0].id, got[1].id);
    assert!(got.iter().all(|c| c.replaces == 0));
    fake.none_for(QUIET);
}

#[test]
fn task_alarms_in_the_same_minute_share_a_card_that_opens_listastic() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    let at = Utc::now() + chrono::Duration::seconds(3);
    add_task_at(&rig, "task-a", "Water the plants", at);
    add_task_at(&rig, "task-b", "Call the garage", at);
    let card = fake.next(CARD);
    assert_eq!(card.app, "io.github.prestonbrown.cosmic_ext_listastic");
    assert_eq!(card.summary, "2 reminders due");
    assert!(card.body.contains("Water the plants"));
    assert!(card.body.contains("Call the garage"));
    fake.none_for(QUIET);
    // A click opens Listastic on both tasks; the card is closed but the reminders are not dismissed.
    fake.action(card.id, "default");
    let args = rig.dir.join("stubs/cosmic-ext-listastic.args");
    wait_for("Listastic to start", Duration::from_secs(10), || {
        args.exists()
    });
    let args = std::fs::read_to_string(args).unwrap();
    let lines: Vec<&str> = args.lines().collect();
    assert_eq!(lines[0], "--show-due");
    assert!(
        lines.contains(&"task-a") && lines.contains(&"task-b"),
        "{args}"
    );
    std::thread::sleep(Duration::from_secs(1));
    assert!(setting(&rig, "reminders-past").contains("task-a-alarm"));
}

/// A repeating task as Listastic writes it, with an alarm at its due time.
fn due_task(uid: &str, due: DateTime<Utc>) -> String {
    format!(
        "BEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:{now}\r\nSUMMARY:{uid}\r\nDTSTART:{d}\r\nDUE:{d}\r\nRRULE:FREQ=DAILY\r\nSTATUS:NEEDS-ACTION\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:{uid}\r\nTRIGGER;RELATED=END:PT0S\r\nEND:VALARM\r\nEND:VTODO\r\n",
        now = stamp(Utc::now()),
        d = stamp(due),
    )
}

#[test]
fn a_changed_task_alerts_once_at_its_new_time_and_a_removed_or_finished_one_not_at_all() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    let c = rig.client();
    let chores = source(&rig, "Chores");
    let first = Utc::now() + chrono::Duration::seconds(6);
    for uid in ["moved", "removed", "done-early"] {
        c.create_task(&chores, &due_task(uid, first)).unwrap();
    }
    std::thread::sleep(Duration::from_secs(2));
    let later = first + chrono::Duration::seconds(6);
    c.modify_task(&chores, &due_task("moved", later)).unwrap();
    c.remove_task(&chores, "removed").unwrap();
    // Checked off before it was due: it moved to its next day.
    let tomorrow = first + chrono::Duration::days(1);
    c.modify_task(&chores, &due_task("done-early", tomorrow))
        .unwrap();
    let card = fake.next(CARD);
    assert_eq!(card.summary, "moved");
    assert!(Utc::now().timestamp() >= later.timestamp());
    fake.none_for(QUIET);
}

#[test]
fn a_snooze_survives_a_restart_and_the_alarm_returns_once() {
    let rig = Rig::start();
    set_config(&rig, "snooze_minutes", "[1]");
    let fake = Fake::start(&rig.bus);
    let mut service = Service::start(&rig);
    add_event(&rig, "nap", "Snooze me", 2);
    let card = fake.next(CARD);
    assert!(
        card.actions.contains(&"snooze-1".to_string()),
        "{:?}",
        card.actions
    );
    let snoozed_at = Instant::now();
    fake.action(card.id, "snooze-1");
    wait_for(
        "the snooze in the shared list",
        Duration::from_secs(10),
        || setting(&rig, "reminders-snoozed").contains("nap-alarm"),
    );
    assert!(!setting(&rig, "reminders-past").contains("nap-alarm"));
    assert!(service.stop().success());
    let _service = Service::start(&rig);
    // Nothing before the snooze ends.
    fake.none_for(Duration::from_secs(40).saturating_sub(snoozed_at.elapsed()));
    let back = fake.next(Duration::from_secs(60));
    assert_eq!(back.summary, "Snooze me");
    assert!(
        snoozed_at.elapsed() >= Duration::from_secs(59),
        "{:?}",
        snoozed_at.elapsed()
    );
    fake.none_for(QUIET);
    assert!(!setting(&rig, "reminders-snoozed").contains("nap-alarm"));
}

#[test]
fn a_restarted_daemon_gets_new_cards_and_old_ids_mean_nothing() {
    let rig = Rig::start();
    let mut fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    add_event(&rig, "old", "Before the restart", 2);
    add_event(&rig, "old2", "Also before", 2);
    let (first, second) = (fake.next(CARD), fake.next(CARD));
    let old = if first.id < second.id { first } else { second };
    let stale = fake.restart();
    add_event(&rig, "new", "After the restart", 2);
    let new = fake.next(CARD);
    assert_eq!(new.summary, "After the restart");
    assert_eq!(
        new.replaces, 0,
        "ids from the old daemon are never replaced"
    );
    // The new daemon counts from the start, so its card has the old card's id. A click the old daemon
    // reports for its card must not reach the new one, and a click the new daemon reports for another
    // program's card must not reach an old card with that id.
    assert_eq!(new.id, old.id);
    Fake::emit(&stale, "ActionInvoked", &(old.id, "snooze-5".to_string()));
    Fake::emit(
        &fake.conn,
        "ActionInvoked",
        &(old.id + 1, "snooze-5".to_string()),
    );
    // A real dismissal after them: once it is through, the two before it would have been too.
    fake.action(new.id, "dismiss");
    wait_for("the real dismissal", Duration::from_secs(10), || {
        !setting(&rig, "reminders-past").contains("new-alarm")
    });
    std::thread::sleep(Duration::from_secs(1));
    let past = setting(&rig, "reminders-past");
    assert!(past.contains("old-alarm") && past.contains("old2-alarm"));
    assert!(!setting(&rig, "reminders-snoozed").contains("-alarm"));
}

#[test]
fn a_second_copy_exits_and_nothing_alerts_twice() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cosmic-ext-alerts"));
    cmd.env_clear()
        .envs(rig_env(&rig))
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_CURRENT_DESKTOP", "COSMIC");
    let status = cmd.stderr(Stdio::null()).status().unwrap();
    assert!(status.success());
    add_event(&rig, "single", "Only once", 2);
    assert_eq!(fake.next(CARD).summary, "Only once");
    fake.none_for(QUIET);
}

#[test]
fn outside_cosmic_the_service_exits_and_touches_nothing() {
    let rig = Rig::start();
    let conn = bus(&rig);
    for desktop in ["GNOME", "ubuntu:GNOME", "KDE", ""] {
        let status = Command::new(env!("CARGO_BIN_EXE_cosmic-ext-alerts"))
            .env_clear()
            .envs(rig_env(&rig))
            .env("PATH", "/usr/bin:/bin")
            .env("XDG_CURRENT_DESKTOP", desktop)
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "{desktop}");
        assert!(!has_owner(&conn, SERVICE_NAME), "{desktop}");
    }
    assert!(!rig.dir.join("config/autostart").exists());
    assert!(!rig.dir.join("state/cosmic-ext-alerts").exists());
}

#[test]
fn with_evolution_chosen_the_service_stays_quiet() {
    let rig = Rig::start();
    set_config(&rig, "alerter", "Evolution");
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    add_event(&rig, "quiet", "Nobody here", -30);
    fake.none_for(Duration::from_secs(10));
    assert!(
        !rig.dir
            .join("config/autostart/org.gnome.Evolution-alarm-notify.desktop")
            .exists()
    );
}

#[test]
fn a_task_the_service_does_not_hold_matches_nothing() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    let chores = source(&rig, "Chores").uid;
    add_task(&rig, "held", "Water the plants", 2);
    fake.next(CARD);
    let until = Utc::now().timestamp() + 600;
    // Neither an unknown task, nor a held UID in another list, nor a held list with another UID.
    for tasks in [
        ("nowhere", "nothing"),
        ("nowhere", "held"),
        (&chores, "other"),
    ] {
        assert_eq!(snooze(&rig, &[tasks], until), 0, "{tasks:?}");
        assert_eq!(dismiss(&rig, &[tasks]), 0, "{tasks:?}");
    }
    assert!(setting(&rig, "reminders-past").contains("held-alarm"));
    assert!(!setting(&rig, "reminders-snoozed").contains("held-alarm"));
}

#[test]
fn an_app_snoozes_and_dismisses_one_task_of_a_shared_card() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    let chores = source(&rig, "Chores").uid;
    let at = Utc::now() + chrono::Duration::seconds(3);
    add_task_at(&rig, "task-a", "Water the plants", at);
    add_task_at(&rig, "task-b", "Call the garage", at);
    assert_eq!(fake.next(CARD).summary, "2 reminders due");

    let until = Utc::now().timestamp() + 20;
    assert_eq!(snooze(&rig, &[(&chores, "task-a")], until), 1);
    wait_for("the snooze", Duration::from_secs(10), || {
        setting(&rig, "reminders-snoozed").contains("task-a-alarm")
    });
    assert!(!setting(&rig, "reminders-past").contains("task-a-alarm"));
    assert!(setting(&rig, "reminders-past").contains("task-b-alarm"));
    assert!(!setting(&rig, "reminders-snoozed").contains("task-b-alarm"));

    assert_eq!(dismiss(&rig, &[(&chores, "task-b")]), 1);
    wait_for("the dismissal", Duration::from_secs(10), || {
        !setting(&rig, "reminders-past").contains("task-b-alarm")
    });

    // Only the snoozed one comes back, on a card of its own, not before its time.
    let back = fake.next(CARD);
    assert_eq!(back.summary, "Water the plants");
    assert!(Utc::now().timestamp() >= until - 1);
    fake.none_for(QUIET);
}

/// A call that started the service, or comes just as it starts, has its answer: never a wait without end.
#[test]
fn a_call_in_the_moment_the_service_starts_is_answered() {
    let rig = Rig::start();
    let conn = zbus::blocking::connection::Builder::address(rig.bus.as_str())
        .unwrap()
        .method_timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let none: &[(&str, &str)] = &[];
    for round in 0..30 {
        let end = Instant::now() + Duration::from_secs(20);
        let mut service = std::thread::scope(|scope| {
            let starting = scope.spawn(|| Service::start(&rig));
            loop {
                let answer = conn.call_method(
                    Some(SERVICE_NAME),
                    APP_PATH,
                    Some(APP_INTERFACE),
                    "Dismiss",
                    &(none,),
                );
                match answer {
                    Ok(_) => break,
                    Err(zbus::Error::MethodError(name, ..)) => {
                        // Not there yet, or there and still reading: both are answers.
                        if name.as_str() == "org.freedesktop.DBus.Error.Failed" {
                            break;
                        }
                        assert_eq!(name.as_str(), "org.freedesktop.DBus.Error.ServiceUnknown");
                        assert!(Instant::now() < end, "round {round}: no service");
                    }
                    Err(e) => panic!("round {round}: {e}"),
                }
            }
            starting.join().unwrap()
        });
        assert!(service.stop().success());
    }
}

#[test]
fn an_apps_snooze_survives_a_restart_and_the_task_returns_once() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let mut service = Service::start(&rig);
    let chores = source(&rig, "Chores").uid;
    // Far enough ahead that both are in the list before either is due.
    add_task(&rig, "nap", "Snooze me", 8);
    add_task(&rig, "gone", "Dealt with", 8);
    wait_for("both reminders held", CARD, || {
        let past = setting(&rig, "reminders-past");
        past.contains("nap-alarm") && past.contains("gone-alarm")
    });
    // Their cards, one or two, are out of the way before the snooze.
    fake.next(CARD);
    let _ = fake.posted.recv_timeout(Duration::from_secs(1));
    let until = Utc::now().timestamp() + 30;
    let both = [(chores.as_str(), "nap"), (chores.as_str(), "gone")];
    assert_eq!(snooze(&rig, &both, until), 2);
    wait_for("the snooze", Duration::from_secs(10), || {
        let snoozed = setting(&rig, "reminders-snoozed");
        snoozed.contains("nap-alarm") && snoozed.contains("gone-alarm")
    });
    assert!(service.stop().success());
    let _service = Service::start(&rig);
    // A call made as soon as the name is taken already sees what the last run held.
    assert_eq!(dismiss(&rig, &[(&chores, "gone")]), 1);
    let back = fake.next(Duration::from_secs(60));
    assert_eq!(back.summary, "Snooze me");
    assert!(Utc::now().timestamp() >= until - 1);
    fake.none_for(QUIET);
    assert!(!setting(&rig, "reminders-snoozed").contains("-alarm"));
}

/// Stands in for evolution-alarm-notify when started as a copy named after it: owns its bus name
/// until killed. Passes at once in a normal test run.
#[test]
fn fake_ean_helper() {
    let Ok(bus) = std::env::var("FAKE_EAN_BUS") else {
        return;
    };
    let _conn = zbus::blocking::connection::Builder::address(bus.as_str())
        .unwrap()
        .name(EAN_NAME)
        .unwrap()
        .build()
        .unwrap();
    std::thread::sleep(Duration::from_secs(120));
}

fn stand_in_notifier(rig: &Rig) -> Child {
    // A copy of this test program named like EDS's notifier, so its process name matches.
    let exe = rig.dir.join("tmp/evolution-alarm-notify");
    if !exe.exists() {
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    }
    Command::new(&exe)
        .args(["--exact", "fake_ean_helper", "--nocapture"])
        .env_clear()
        .env("FAKE_EAN_BUS", &rig.bus)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Runs the service until it holds a shown reminder, "late", and two snoozed for `seconds`, "nap" and
/// "gone"; then stops it. Returns when the snooze ends.
fn held_over_a_stop(rig: &Rig, fake: &Fake, chores: &str, seconds: i64) -> i64 {
    let mut service = Service::start(rig);
    let at = Utc::now() + chrono::Duration::seconds(10);
    for (uid, summary) in [
        ("late", "Still open"),
        ("nap", "Snooze me"),
        ("gone", "Dealt with"),
    ] {
        add_task_at(rig, uid, summary, at);
    }
    wait_for("the reminders held", CARD, || {
        let past = setting(rig, "reminders-past");
        ["late-alarm", "nap-alarm", "gone-alarm"]
            .iter()
            .all(|a| past.contains(a))
    });
    // Their cards, however many, are out of the way.
    fake.next(CARD);
    while fake.posted.recv_timeout(Duration::from_secs(1)).is_ok() {}
    let until = Utc::now().timestamp() + seconds;
    assert_eq!(snooze(rig, &[(chores, "nap"), (chores, "gone")], until), 2);
    wait_for("the snooze", Duration::from_secs(10), || {
        let snoozed = setting(rig, "reminders-snoozed");
        snoozed.contains("nap-alarm") && snoozed.contains("gone-alarm")
    });
    assert!(service.stop().success());
    until
}

#[test]
fn a_dismissal_before_the_lists_are_read_finds_a_snoozed_reminder() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let chores = source(&rig, "Chores").uid;
    let until = held_over_a_stop(&rig, &fake, &chores, 30);
    let _service = Service::start_command_first(&rig);
    assert_eq!(dismiss(&rig, &[(&chores, "gone")]), 1);
    let back = fake.next(Duration::from_secs(60));
    assert_eq!(back.summary, "Snooze me");
    assert!(Utc::now().timestamp() >= until - 1);
    fake.none_for(QUIET);
    assert!(!setting(&rig, "reminders-snoozed").contains("-alarm"));
}

/// A process of the rig that does nothing until this is dropped.
struct Stopped(libc::pid_t);

impl Stopped {
    /// No calendar can be opened, as when a server is slow to answer.
    fn factory(rig: &Rig) -> Stopped {
        let pid = std::fs::read_to_string(rig.dir.join("pids/evolution-calendar-factory")).unwrap();
        let pid = pid.trim().parse().unwrap();
        // SAFETY: a process of this test's rig.
        unsafe { libc::kill(pid, libc::SIGSTOP) };
        Stopped(pid)
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        // SAFETY: as in `factory`; the rig is still there.
        unsafe { libc::kill(self.0, libc::SIGCONT) };
    }
}

#[test]
fn a_dismissal_is_stored_though_the_service_stops_before_the_calendar_opens() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let chores = source(&rig, "Chores").uid;
    held_over_a_stop(&rig, &fake, &chores, 600);
    let factory = Stopped::factory(&rig);
    let mut service = Service::start_command_first(&rig);
    assert_eq!(dismiss(&rig, &[(&chores, "gone")]), 1);
    // Dealt with already.
    assert_eq!(dismiss(&rig, &[(&chores, "gone")]), 0);
    assert!(service.stop().success());
    drop(factory);
    let snoozed = setting(&rig, "reminders-snoozed");
    assert!(!snoozed.contains("gone-alarm"), "{snoozed}");
    assert!(snoozed.contains("nap-alarm"), "{snoozed}");
}

#[test]
fn a_reminder_dismissed_during_the_start_gets_no_card_though_it_is_due() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let chores = source(&rig, "Chores").uid;
    let until = held_over_a_stop(&rig, &fake, &chores, 5);
    wait_for("the end of the snooze", Duration::from_secs(10), || {
        Utc::now().timestamp() > until
    });
    let factory = Stopped::factory(&rig);
    let _service = Service::start_command_first(&rig);
    assert_eq!(dismiss(&rig, &[(&chores, "gone")]), 1);
    let card = fake.posted.recv_timeout(Duration::from_secs(15));
    drop(factory);
    assert_eq!(card.expect("a card meanwhile").summary, "Snooze me");
    fake.none_for(QUIET);
    // Stored once its calendar has opened, or 45 s after the call when it does not.
    wait_for("the dismissal", Duration::from_secs(60), || {
        let held = setting(&rig, "reminders-past") + &setting(&rig, "reminders-snoozed");
        !held.contains("gone-alarm")
    });
    fake.none_for(Duration::from_secs(1));
}

#[test]
fn a_snooze_before_the_lists_are_read_keeps_the_ones_already_snoozed() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let chores = source(&rig, "Chores").uid;
    held_over_a_stop(&rig, &fake, &chores, 30);
    let _service = Service::start_command_first(&rig);
    let hour = Utc::now().timestamp() + 3600;
    assert_eq!(snooze(&rig, &[(&chores, "late")], hour), 1);
    let snoozed = setting(&rig, "reminders-snoozed");
    for alarm in ["late-alarm", "nap-alarm", "gone-alarm"] {
        assert!(snoozed.contains(alarm), "{alarm} is not in {snoozed}");
    }
    assert!(!setting(&rig, "reminders-past").contains("late-alarm"));
}

#[test]
fn a_dismissal_while_eds_notifier_is_being_stopped_waits_or_is_refused() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let chores = source(&rig, "Chores").uid;
    held_over_a_stop(&rig, &fake, &chores, 30);
    let mut ean = stand_in_notifier(&rig);
    let conn = bus(&rig);
    wait_for("the stand-in notifier", Duration::from_secs(10), || {
        has_owner(&conn, EAN_NAME)
    });
    // A stopped process keeps its bus name and gets SIGTERM only when it goes on.
    // SAFETY: a child this test started.
    unsafe { libc::kill(ean.id() as libc::pid_t, libc::SIGSTOP) };
    let _service = Service::start(&rig);
    let call = |uid: &str| {
        let tasks = [(chores.clone(), uid.to_string())];
        bus(&rig).call_method(
            Some(SERVICE_NAME),
            APP_PATH,
            Some(APP_INTERFACE),
            "Dismiss",
            &(&tasks[..],),
        )
    };
    // Nothing to look up, nothing to wait for.
    assert_eq!(dismiss(&rig, &[]), 0);
    // Not answered 0, which would say that no such reminder is held.
    assert!(matches!(
        call("nap"),
        Err(zbus::Error::MethodError(name, _, _)) if name.as_str().ends_with(".Failed")
    ));
    std::thread::scope(|s| {
        let waiting = s.spawn(|| call("gone"));
        wait_for("the call held", Duration::from_secs(3), || {
            log_of(&rig).matches("waits for the reminders").count() == 2
        });
        // SAFETY: as above.
        unsafe { libc::kill(ean.id() as libc::pid_t, libc::SIGCONT) };
        let reply = waiting.join().unwrap().unwrap();
        assert_eq!(reply.body().deserialize::<u32>().unwrap(), 1);
    });
    ean.wait().unwrap();
    wait_for("the dismissal", Duration::from_secs(10), || {
        !setting(&rig, "reminders-snoozed").contains("gone-alarm")
    });
    // The refused one was not carried out later.
    assert!(setting(&rig, "reminders-snoozed").contains("nap-alarm"));
}

#[test]
fn eds_notifier_is_stopped_and_replaced_by_the_override() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let notifier = || stand_in_notifier(&rig);
    let mut ean = notifier();
    let conn = bus(&rig);
    wait_for("the stand-in notifier", Duration::from_secs(10), || {
        has_owner(&conn, EAN_NAME)
    });
    let _service = Service::start(&rig);
    let started = Instant::now();
    let status = loop {
        if let Some(s) = ean.try_wait().unwrap() {
            break s;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "not stopped");
        std::thread::sleep(Duration::from_millis(50));
    };
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    let file = rig
        .dir
        .join("config/autostart/org.gnome.Evolution-alarm-notify.desktop");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("command -v cosmic-ext-alerts"), "{text}");
    // Alerting starts once it is gone.
    add_event(&rig, "mine", "Now from COSMIC", 2);
    assert_eq!(fake.next(CARD).summary, "Now from COSMIC");
    assert!(log_of(&rig).contains("stopped evolution-alarm-notify"));

    // Evolution is chosen and its notifier starts: the service leaves it alone.
    set_config(&rig, "alerter", "Evolution");
    let mut ean = notifier();
    wait_for("the service to step aside", Duration::from_secs(10), || {
        !file.exists()
    });
    assert!(ean.try_wait().unwrap().is_none());
    ean.kill().unwrap();
    ean.wait().unwrap();
    wait_for("the name to go", Duration::from_secs(10), || {
        !has_owner(&conn, EAN_NAME)
    });
    // COSMIC again, with a notifier running: it is stopped, though one was stopped before.
    set_config(&rig, "alerter", "Cosmic");
    let mut ean = notifier();
    wait_for("the second stop", Duration::from_secs(10), || {
        ean.try_wait().unwrap().is_some()
    });
}

#[test]
fn a_notifier_that_comes_back_is_left_alone_and_reported() {
    let rig = Rig::start();
    let notifier = || stand_in_notifier(&rig);
    let env = rig_env(&rig);
    let dir = |key: &str| PathBuf::from(&env.iter().find(|(k, _)| k == key).unwrap().1);
    let files = Files::new(dir("XDG_CONFIG_HOME"), dir("XDG_STATE_HOME"));
    let conn = bus(&rig);
    let mut first = notifier();
    wait_for("the stand-in notifier", Duration::from_secs(10), || {
        has_owner(&conn, EAN_NAME)
    });
    let _service = Service::start(&rig);
    wait_for("the stop", Duration::from_secs(10), || {
        first.try_wait().unwrap().is_some()
    });
    assert_eq!(status(&files, false), Status::Cosmic);
    let mut back = notifier();
    wait_for("the report", Duration::from_secs(10), || {
        status(&files, has_owner(&conn, EAN_NAME)) == Status::EvolutionInstead
    });
    assert!(back.try_wait().unwrap().is_none());
    back.kill().unwrap();
    back.wait().unwrap();
    wait_for("the report to end", Duration::from_secs(10), || {
        !files.ask_pending()
    });
}

#[test]
fn a_signed_out_account_is_told_once_per_sign_out() {
    let rig = Rig::with_account();
    let fake = Fake::start(&rig.bus);
    let service = Service::start(&rig);
    fake.none_for(Duration::from_secs(14));

    rig.set_attention(true);
    let card = fake.next(Duration::from_secs(30));
    assert_eq!(card.summary, "Google needs you to sign in again");
    assert_eq!(card.app, "io.github.prestonbrown.cosmic_ext_calendar");
    assert_eq!(card.actions, ["default", "Sign in…"]);
    fake.none_for(Duration::from_secs(14));

    // A new start of the service says nothing about the same sign-out.
    drop(service);
    let _service = Service::start(&rig);
    fake.none_for(Duration::from_secs(16));

    // Fine for a moment, as at a login before the accounts are checked: still the same sign-out.
    rig.set_attention(false);
    fake.none_for(Duration::from_secs(5));
    rig.set_attention(true);
    fake.none_for(Duration::from_secs(14));

    // It has worked for two minutes: the next sign-out is a new one.
    rig.set_attention(false);
    fake.none_for(Duration::from_secs(125));
    rig.set_attention(true);
    let card = fake.next(Duration::from_secs(30));
    assert_eq!(card.summary, "Google needs you to sign in again");
}

// ---------------------------------------------------------------------------------------------
// Reminder times kept on this computer for a list that stores none ("Chores" here)

/// A moment of the wall clock, `offset` seconds from now, to the second as the file of kept fields has it.
fn wall(offset: i64) -> NaiveDateTime {
    let t = Local::now().naive_local() + chrono::Duration::seconds(offset);
    t.with_nanosecond(0).unwrap()
}

/// Puts a task in a list with a date and nothing else, as a Google list holds it.
fn add_dated(rig: &Rig, list: &str, uid: &str, date: NaiveDate, extra: &str) {
    let text = format!(
        "BEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:{now}\r\nSUMMARY:{uid}\r\nDUE;VALUE=DATE:{d}\r\n{extra}END:VTODO\r\n",
        now = stamp(Utc::now()),
        d = date.format("%Y%m%d"),
    );
    rig.client().create_task(&source(rig, list), &text).unwrap();
}

fn extras_file(rig: &Rig) -> PathBuf {
    rig.dir
        .join("data/io.github.prestonbrown.cosmic_ext_listastic/eds-extras.txt")
}

/// The task as Listastic has it: in `list`, due at `due`, to notify `notify` minutes before.
fn listed(rig: &Rig, list: &str, uid: &str, due: NaiveDateTime, notify: Option<u32>) -> Task {
    let mut t = Task::new(uid);
    t.uid = uid.into();
    t.list = source(rig, list).uid;
    t.due = Some(Due::DateTime(due));
    t.notify = notify;
    t
}

/// Writes the file of kept fields as Listastic does when it saves `task` to a Google list.
fn keep(rig: &Rig, task: &Task) {
    Extras::update(&extras_file(rig), |x| {
        x.strip(task, &Caps::DATE_ONLY);
    })
    .unwrap();
}

/// A task in the stand-in Google list with a kept time `offset` seconds from now.
fn add_kept(rig: &Rig, uid: &str, offset: i64) -> Task {
    let due = wall(offset);
    let task = listed(rig, "Chores", uid, due, Some(0));
    keep(rig, &task);
    add_dated(rig, "Chores", uid, due.date(), "");
    task
}

fn not_before(due: NaiveDateTime) {
    assert!(Local::now().naive_local() >= due, "shown before its time");
}

#[test]
fn a_kept_time_alerts_once_and_a_list_that_stores_notify_gets_no_second_card() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    // Missed while the service was not running.
    add_kept(&rig, "missed", -120);
    // A kept time left over for a task now in a list that stores notify itself, with no alarm there.
    let left = wall(-60);
    keep(&rig, &listed(&rig, "Errands", "left-over", left, Some(0)));
    add_dated(&rig, "Errands", "left-over", left.date(), "");
    let mut service = Service::start(&rig);
    let card = fake.next(CARD);
    assert_eq!(card.summary, "missed");
    assert_eq!(card.app, "io.github.prestonbrown.cosmic_ext_listastic");
    assert!(card.body.starts_with("Due "), "{}", card.body);

    let soon = add_kept(&rig, "soon", 8);
    // Both have a kept time too, but the task's own alarm already makes EDS alert.
    for (list, uid) in [("Errands", "stored"), ("Chores", "own-alarm")] {
        let due = wall(8);
        keep(&rig, &listed(&rig, list, uid, due, Some(0)));
        let at = Utc::now() + chrono::Duration::seconds(8);
        let alarm = format!(
            "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:{}\r\nEND:VALARM\r\n",
            stamp(at)
        );
        add_dated(&rig, list, uid, due.date(), &alarm);
    }
    // EDS's two share a card when they fall in one minute, so names are counted on all the cards.
    let mut shown = String::new();
    let names = ["own-alarm", "soon", "stored"];
    while !names.iter().all(|n| shown.contains(n)) {
        let card = fake.next(CARD);
        if card.summary == "soon" {
            not_before(soon.due.map(|d| d.sort_key()).unwrap());
            fake.action(card.id, "default");
        }
        let group = card.summary.ends_with("reminders due");
        shown.push_str(if group { &card.body } else { &card.summary });
        shown.push('\n');
    }
    fake.none_for(QUIET);
    for name in names {
        assert_eq!(shown.matches(name).count(), 1, "{shown}");
    }
    assert!(!shown.contains("left-over"), "{shown}");
    let args = rig.dir.join("stubs/cosmic-ext-listastic.args");
    wait_for("Listastic to start", Duration::from_secs(10), || {
        args.exists()
    });
    assert_eq!(
        std::fs::read_to_string(args).unwrap(),
        format!("--show-due\n{}\nsoon\n", soon.list)
    );

    assert!(service.stop().success());
    let _service = Service::start(&rig);
    add_kept(&rig, "fresh", 5);
    assert_eq!(fake.next(CARD).summary, "fresh");
    fake.none_for(QUIET);
}

#[test]
fn a_task_changed_on_either_side_moves_or_cancels_its_kept_alarm() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    let mut moved = add_kept(&rig, "moved", 16);
    let finished = add_kept(&rig, "finished", 16);
    add_kept(&rig, "removed", 16);
    let mut quieted = add_kept(&rig, "quieted", 16);
    // A task there before it has any notify time.
    add_dated(&rig, "Chores", "asked-later", wall(30).date(), "");
    std::thread::sleep(Duration::from_secs(2));

    // Each step changes one side only and is read before the next, so each is seen for itself. First the file.
    let later = wall(20);
    moved.due = Some(Due::DateTime(later));
    keep(&rig, &moved);
    quieted.notify = None;
    keep(&rig, &quieted);
    std::thread::sleep(Duration::from_secs(6));

    // Then the list.
    let chores = source(&rig, "Chores");
    rig.client()
        .modify_task(
            &chores,
            &format!(
                "BEGIN:VTODO\r\nUID:finished\r\nSUMMARY:finished\r\nDUE;VALUE=DATE:{}\r\nSTATUS:COMPLETED\r\nEND:VTODO\r\n",
                finished.due.unwrap().date().format("%Y%m%d")
            ),
        )
        .unwrap();
    rig.client().remove_task(&chores, "removed").unwrap();

    assert_eq!(fake.next(CARD).summary, "moved");
    not_before(later);

    // And the file alone brings a new alarm.
    let asked = wall(6);
    keep(&rig, &listed(&rig, "Chores", "asked-later", asked, Some(0)));
    assert_eq!(fake.next(CARD).summary, "asked-later");
    not_before(asked);
    fake.none_for(QUIET);
}

#[test]
fn snoozed_and_dismissed_kept_reminders_stay_so_over_a_restart() {
    let rig = Rig::start();
    set_config(&rig, "snooze_minutes", "[1]");
    let fake = Fake::start(&rig.bus);
    let mut service = Service::start(&rig);
    let chores = source(&rig, "Chores").uid;
    let mut cards = HashMap::new();
    for uid in ["by-card", "by-app", "dismissed", "app-dismissed"] {
        // Apart, so each has a card of its own even over a minute's end.
        add_kept(&rig, uid, 5);
        let card = fake.next(CARD);
        cards.insert(card.summary.clone(), card);
    }
    let snoozed_at = Instant::now();
    fake.action(cards["by-card"].id, "snooze-1");
    fake.action(cards["dismissed"].id, "dismiss");
    let until = Utc::now().timestamp() + 25;
    assert_eq!(snooze(&rig, &[(&chores, "by-app")], until), 1);
    assert_eq!(dismiss(&rig, &[(&chores, "app-dismissed")]), 1);
    assert_eq!(dismiss(&rig, &[(&chores, "app-dismissed")]), 0);
    std::thread::sleep(Duration::from_secs(1));

    assert!(service.stop().success());
    let _service = Service::start(&rig);
    assert_eq!(dismiss(&rig, &[(&chores, "dismissed")]), 0);
    let back = fake.next(Duration::from_secs(60));
    assert_eq!(back.summary, "by-app");
    assert!(Utc::now().timestamp() >= until);
    let back = fake.next(Duration::from_secs(60));
    assert_eq!(back.summary, "by-card");
    assert!(snoozed_at.elapsed() >= Duration::from_secs(59));
    fake.none_for(QUIET);
}

/// What the stand-in Google list holds, as sorted texts.
fn held_by_the_server(rig: &Rig) -> Vec<String> {
    let read = rig.client().read_tasks(&source(rig, "Chores")).unwrap();
    let mut texts: Vec<String> = read.todos.into_iter().map(|t| t.ics).collect();
    texts.sort();
    texts
}

#[test]
fn a_followed_series_alerts_through_its_entry_or_open_copy_and_done_writes_nothing_to_the_list() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let _service = Service::start(&rig);
    // A weekly repeat set on the finished task of a week ago, at a time a few seconds from now.
    let due = wall(8);
    let week = chrono::Duration::days(7);
    let mut old = listed(&rig, "Chores", "Bins", due - week, Some(0));
    old.done = true;
    old.repeat = Some(Repeat::from_rrule("FREQ=WEEKLY"));
    add_dated(
        &rig,
        "Chores",
        "Bins",
        (due - week).date(),
        "STATUS:COMPLETED\r\n",
    );
    keep(&rig, &old);
    // Another series, a little later in the day, whose open copy the server has handed out: a date alone,
    // which alerts at the series' time.
    let later = due + chrono::Duration::seconds(12);
    let mut other = listed(&rig, "Chores", "Plants", later - week, Some(0));
    other.done = true;
    other.repeat = old.repeat.clone();
    keep(&rig, &other);
    let text = format!(
        "BEGIN:VTODO\r\nUID:copy\r\nSUMMARY:Plants\r\nDUE;VALUE=DATE:{}\r\nEND:VTODO\r\n",
        later.date().format("%Y%m%d")
    );
    rig.client()
        .create_task(&source(&rig, "Chores"), &text)
        .unwrap();
    let before = held_by_the_server(&rig);

    let card = fake.next(CARD);
    assert_eq!(card.summary, "Bins");
    not_before(due);
    let card = fake.next(CARD);
    assert_eq!(card.summary, "Plants");
    not_before(later);
    fake.none_for(QUIET);

    // Done, as Listastic does it: complete the entry, save it, dismiss its alert.
    let list = old.list.clone();
    let extras = Extras::load(&extras_file(&rig)).unwrap();
    let mut tasks = Vec::new();
    extras.show(&list, &mut tasks, &Local);
    let mut entry = tasks.into_iter().find(|t| t.title == "Bins").unwrap();
    assert!(!entry.complete(Utc::now()));
    keep(&rig, &entry);
    assert_eq!(dismiss(&rig, &[(&list, &entry.uid)]), 1);
    let kept = std::fs::read_to_string(extras_file(&rig)).unwrap();
    assert!(
        kept.contains(&(due + week).format("due=%Y%m%dT%H%M%S").to_string()),
        "{kept}"
    );
    fake.none_for(QUIET);
    assert_eq!(held_by_the_server(&rig), before);
}

#[test]
fn a_google_list_marked_by_eds_as_without_reminders_alerts_until_evolution_is_chosen() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    // What EDS's Google module writes into each task list it adds.
    let chores = rig.dir.join("config/evolution/sources/rig-chores.source");
    let mut text = std::fs::read_to_string(&chores).unwrap();
    text.push_str("\n[Alarms]\nIncludeMe=false\n");
    std::fs::write(&chores, text).unwrap();
    wait_for("the registry to see it", Duration::from_secs(10), || {
        rig.client()
            .raw_sources()
            .unwrap()
            .iter()
            .any(|s| s.uid == "rig-chores" && s.data.contains("IncludeMe=false"))
    });
    add_kept(&rig, "bins", -60);
    let _service = Service::start(&rig);
    assert_eq!(fake.next(CARD).summary, "bins");

    // Evolution chosen while it runs: seen at the next check of the settings.
    set_config(&rig, "alerter", "Evolution");
    wait_for("the service to step aside", Duration::from_secs(40), || {
        log_of(&rig).contains("alerting=Off")
    });
    add_kept(&rig, "evolutions", -30);
    fake.none_for(Duration::from_secs(10));
}
