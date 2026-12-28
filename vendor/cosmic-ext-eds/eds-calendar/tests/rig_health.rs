//! Account health against the private EDS and a fake Online Accounts (`tools/test-eds.sh test`).

mod common;

use std::time::{Duration, Instant};

use common::{Rig, draft, nd, serve, wait};
use eds_calendar::Config;
use eds_calendar::health::{self, Account, State, Watch};
use zbus::blocking::{Connection, connection};
use zbus::zvariant::OwnedObjectPath;

/// Waits for a report whose one account is in `want`.
fn reaches(watch: &Watch, want: impl Fn(&State) -> bool) -> Account {
    let end = Instant::now() + Duration::from_secs(20);
    let mut last = None;
    while Instant::now() < end {
        if let Ok(accounts) = watch.reports().try_recv() {
            if accounts.len() == 1 && want(&accounts[0].state) {
                return accounts[0].clone();
            }
            last = Some(accounts);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("not reached; the last report was {last:?}");
}

fn config(rig: &Rig) -> Config {
    Config {
        bus_address: Some(rig.bus.clone()),
        call_timeout: Duration::from_secs(30),
        ..Config::default()
    }
}

type Objects = std::collections::HashMap<
    OwnedObjectPath,
    std::collections::HashMap<
        String,
        std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
    >,
>;

/// The registry's object for each source, by UID.
fn source_objects(conn: &Connection) -> std::collections::HashMap<String, OwnedObjectPath> {
    let manager = zbus::blocking::Proxy::new(
        conn,
        "org.gnome.evolution.dataserver.Sources5",
        "/org/gnome/evolution/dataserver/SourceManager",
        "org.freedesktop.DBus.ObjectManager",
    )
    .unwrap();
    let objects: Objects = manager.call("GetManagedObjects", &()).unwrap();
    objects
        .into_iter()
        .filter_map(|(path, i)| {
            let uid = i.get("org.gnome.evolution.dataserver.Source")?.get("UID")?;
            Some((<&str>::try_from(uid).ok()?.to_string(), path))
        })
        .collect()
}

/// The registry's object for the source `uid`.
fn source_object(conn: &Connection, uid: &str) -> OwnedObjectPath {
    source_objects(conn)
        .remove(uid)
        .expect("the source is listed")
}

fn source_proxy<'a>(conn: &'a Connection, uid: &str) -> zbus::blocking::Proxy<'a> {
    zbus::blocking::Proxy::new(
        conn,
        "org.gnome.evolution.dataserver.Sources5",
        source_object(conn, uid),
        "org.gnome.evolution.dataserver.Source",
    )
    .unwrap()
}

/// The message of the request the registry still holds for `uid`.
fn held_request(conn: &Connection, uid: &str) -> String {
    let reply = source_proxy(conn, uid)
        .call_method("GetLastCredentialsRequiredArguments", &())
        .unwrap();
    let args: (String, String, String, String, String) = reply.body().deserialize().unwrap();
    args.4
}

#[test]
fn signing_out_and_in_again_is_reported_while_watching() {
    let rig = Rig::with_account();
    let watch = health::watch(&config(&rig));
    let account = reaches(&watch, |s| *s == State::Fine);
    assert_eq!(account.uid, "rig-acct");
    assert_eq!(account.provider, "Google");

    rig.set_attention(true);
    reaches(&watch, |s| *s == State::NeedsSignIn);
    rig.set_attention(false);
    reaches(&watch, |s| *s == State::Fine);
}

/// Fails when any report within `time` has an account in another state than `want`.
fn stays(watch: &Watch, time: Duration, want: &State) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        if let Ok(accounts) = watch.reports().try_recv() {
            assert!(accounts.iter().all(|a| a.state == *want), "{accounts:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Adds a CalDAV calendar "rig-remote" to the account. Nothing listens on port 1 of this computer.
fn write_refusing_calendar(rig: &Rig) {
    std::fs::write(
        rig.dir.join("config/evolution/sources/rig-remote.source"),
        "[Data Source]\nDisplayName=Remote\nParent=rig-acct\nEnabled=true\n\n[Calendar]\nBackendName=caldav\n\n\
         [Authentication]\nHost=127.0.0.1\nPort=1\nMethod=none\nUser=river\n\n[Security]\nMethod=none\n\n[WebDAV Backend]\nResourcePath=/cal/\n",
    )
    .unwrap();
}

#[test]
fn a_calendar_whose_server_refuses_the_connection_makes_the_account_unreachable() {
    let rig = Rig::start();
    write_refusing_calendar(&rig);
    let watch = health::watch(&config(&rig));
    reaches(&watch, |s| *s == State::Fine);
    let client = rig.client();
    let end = Instant::now() + Duration::from_secs(20);
    let remote = loop {
        if let Some(s) = client
            .sources()
            .unwrap()
            .into_iter()
            .find(|s| s.uid == "rig-remote")
        {
            break s;
        }
        assert!(Instant::now() < end, "the new source was not listed");
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = client.refresh(&remote);
    reaches(&watch, |s| *s == State::Unreachable);
}

/// Adds an event to a calendar whose server refuses it with `status`, and waits until EDS asks for a password. The
/// account's state is then for `follow` to check. EDS itself waits 60 s.
fn refused_change(status: &str, follow: impl FnOnce(&Watch)) {
    let rig = Rig::start();
    let (server, client, remote) = serve(&rig);
    // The first fetch connects the calendar.
    wait("connection", || {
        let _ = client.refresh(&remote);
        let all = client.sources().unwrap();
        let s = all.iter().find(|s| s.uid == remote.uid)?;
        (s.status == "connected").then_some(())
    });
    std::fs::write(server.dir.join("refuse"), status).unwrap();
    let watch = health::watch(&config(&rig));
    server_reaches(&watch, |s| *s == State::Fine);
    let saving = std::thread::spawn(move || {
        let d = draft("Lunch", nd(2027, 3, 12, 12, 0), nd(2027, 3, 12, 13, 0));
        let _ = client.create_event(&remote, &d);
    });
    let conn = connection::Builder::address(rig.bus.as_str())
        .unwrap()
        .build()
        .unwrap();
    wait("request for a password", || {
        held_request(&conn, "rig-dav")
            .contains(status)
            .then_some(())
    });
    follow(&watch);
    drop(rig);
    let _ = saving.join();
}

/// Waits for a report in which the account of the CalDAV server is in `want`.
fn server_reaches(watch: &Watch, want: impl Fn(&State) -> bool) {
    wait("such a report", || {
        let all = watch.reports().try_recv().ok()?;
        all.iter()
            .any(|a| a.uid == "rig-dav" && want(&a.state))
            .then_some(())
    });
}

#[test]
fn a_change_a_server_without_a_password_forbids_is_no_sign_out() {
    refused_change("403", |watch| {
        stays(watch, Duration::from_secs(25), &State::Fine)
    });
}

#[test]
fn a_change_a_server_wants_a_password_for_is_a_sign_out() {
    refused_change("401", |watch| {
        server_reaches(watch, |s| *s == State::NeedsSignIn)
    });
}
