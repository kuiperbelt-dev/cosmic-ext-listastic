//! The WebDAV remote against a local test server on 127.0.0.1 with a temp folder.

mod davserver;

use std::fs;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cosmic_ext_cloud::remote::{Error, is_synced};
use cosmic_ext_cloud::webdav::{WebDav, connect};
use cosmic_ext_cloud::{App, Cond, Pace, Remote};
use davserver::DavServer;

const APP: App = App {
    name: "Jotmark",
    icon: "",
    mark: ("jotmark", "root"),
    keyring: &["jotmark"],
    dav_folder: "Notes",
    scratch: ".notes",
    takes: is_synced,
    pace: Pace {
        after_change: Duration::from_secs(2),
        every: Duration::from_secs(30),
        on_focus: false,
    },
};

fn server() -> (tempfile::TempDir, DavServer) {
    let d = tempfile::tempdir().unwrap();
    let s = DavServer::start(&d.path().join("served"), "kit", "app-pass-1");
    (d, s)
}

fn client(s: &DavServer) -> WebDav {
    WebDav::new(&APP, &s.url(), "kit", "app-pass-1")
}

#[test]
fn files_round_trip_with_their_revisions() {
    let (_d, s) = server();
    let mut c = client(&s);
    c.check().unwrap();
    let e1 = c
        .put("Work/Trip & plan #2.md", b"one\n", &Cond::Absent, None)
        .unwrap()
        .rev;
    assert_eq!(
        fs::read_to_string(s.root.join("Work/Trip & plan #2.md")).unwrap(),
        "one\n"
    );
    // Creating over an existing file, or writing over a changed one, is refused.
    assert_eq!(
        c.put("Work/Trip & plan #2.md", b"two\n", &Cond::Absent, None),
        Err(Error::Changed)
    );
    assert_eq!(
        c.put(
            "Work/Trip & plan #2.md",
            b"two\n",
            &Cond::Match("\"old\"".into()),
            None
        ),
        Err(Error::Changed)
    );
    let e2 = c
        .put(
            "Work/Trip & plan #2.md",
            b"two\n",
            &Cond::Match(e1.clone()),
            None,
        )
        .unwrap()
        .rev;
    assert_ne!(e1, e2);
    let read = c.get("Work/Trip & plan #2.md").unwrap();
    assert_eq!((read.data, read.rev), (b"two\n".to_vec(), e2.clone()));
    assert_eq!(c.look("Top.md"), Ok(None));
    assert_eq!(c.get("missing.md"), Err(Error::NotFound));

    c.put("Top.md", b"top\n", &Cond::Absent, None).unwrap();
    fs::create_dir_all(s.root.join(".obsidian")).unwrap();
    fs::write(s.root.join(".obsidian/app.json"), "{}").unwrap();
    let l = c.list(None).unwrap().unwrap();
    let names: Vec<&str> = l.files.keys().map(String::as_str).collect();
    assert_eq!(names, vec!["Top.md", "Work/Trip & plan #2.md"]);
    assert_eq!(l.files["Work/Trip & plan #2.md"].etag, e2);
    assert_eq!(l.files["Top.md"].size, 4);

    let moved = c
        .rename("Work/Trip & plan #2.md", "Archive/2026/Trip.md", &e2)
        .unwrap();
    assert_eq!(c.get("Archive/2026/Trip.md").unwrap().rev, moved);
    assert_eq!(
        c.rename("Top.md", "Archive/2026/Trip.md", "x"),
        Err(Error::Changed)
    );
    assert_eq!(
        c.delete("Top.md", &Cond::Match("\"old\"".into())),
        Err(Error::Changed)
    );
    let top = c.look("Top.md").unwrap().unwrap().etag;
    assert_eq!(c.get("Top.md").unwrap().rev, top);
    c.delete("Top.md", &Cond::Match(top)).unwrap();
    // Deleting what is already gone is fine.
    c.delete("Top.md", &Cond::Match("\"x\"".into())).unwrap();
    assert!(!s.root.join("Top.md").exists());
}

#[test]
fn a_wrong_password_and_a_dead_server_are_told_apart() {
    let (_d, s) = server();
    let mut bad = WebDav::new(&APP, &s.url(), "kit", "wrong");
    assert_eq!(bad.list(None), Err(Error::Auth));
    let mut c = client(&s);
    s.set_offline(true);
    match c.list(None) {
        Err(Error::Offline(_)) => {}
        other => panic!("{other:?}"),
    }
    let mut nobody = WebDav::new(&APP, "http://127.0.0.1:9/dav/", "kit", "x");
    match nobody.list(None) {
        Err(Error::Offline(_)) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn any_nextcloud_address_a_person_has_leads_to_a_folder() {
    let (_d, s) = server();
    s.odd.nextcloud.store(true, Ordering::SeqCst);
    fs::create_dir_all(s.root.join("Work/My notes")).unwrap();
    let host = format!("http://127.0.0.1:{}", s.port);
    let files = format!("{host}/remote.php/dav/files/kit");
    for (typed, folder) in [
        ("", "Notes"),
        ("/", "Notes"),
        ("/login", "Notes"),
        ("/apps/files/files", "Notes"),
        ("/apps/files/files/12?dir=/", "Notes"),
        ("/index.php/apps/notes/", "Notes"),
        (
            "/apps/files/files/7?dir=/Work/My%20notes",
            "Work/My%20notes",
        ),
        ("/remote.php/dav/", "Notes"),
        ("/remote.php/dav/files/kit/", "Notes"),
        ("/remote.php/webdav/", "Notes"),
        ("/remote.php/webdav/Work", "Work"),
        ("/remote.php/dav/files/kit/Work", "Work"),
    ] {
        let got = connect(&APP, &format!("{host}{typed}"), "kit", "app-pass-1");
        assert_eq!(got, Ok(format!("{files}/{folder}")), "{typed}");
    }
    assert!(s.root.join("Notes").is_dir());
    assert_eq!(connect(&APP, &host, "kit", "wrong"), Err(Error::Auth));
    // A folder the browser showed is never made: a mistyped one is an error.
    let gone = format!("{host}/apps/files/files?dir=/Nowhere");
    assert!(connect(&APP, &gone, "kit", "app-pass-1").is_err());
    assert!(!s.root.join("Nowhere").exists());
}

#[test]
fn an_address_of_another_kind_is_never_replaced_by_the_notes_folder() {
    let (_d, s) = server();
    s.odd.nextcloud.store(true, Ordering::SeqCst);
    fs::create_dir_all(s.root.join("Work")).unwrap();
    let host = format!("http://127.0.0.1:{}", s.port);
    for path in [
        "/remote.php/dav/spaces/abc/Work",
        "/remote.php/dav/public-files/tok/Work",
        "/remote.php/dav/calendars/kit",
        "/remote.php/dav/principals/users/kit",
    ] {
        let got = connect(&APP, &format!("{host}{path}"), "kit", "app-pass-1");
        // The stand-in has no such folder, so it is an error; a server that has one gets the
        // address as typed.
        assert!(got.is_err(), "{path}: {got:?}");
    }
    assert!(!s.root.join("Notes").exists());
}

#[test]
fn a_redirect_to_another_host_is_not_followed() {
    use std::io::{Read, Write};
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for mut c in other.incoming().flatten() {
            seen.store(true, Ordering::SeqCst);
            let _ = c.read(&mut [0; 4096]);
            let _ = c.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nPlease sign in",
            );
        }
    });
    let (_d, s) = server();
    let mut c = client(&s);
    c.put("Plan.md", b"plan\n", &Cond::Absent, None).unwrap();
    *s.odd.redirect_get.lock().unwrap() = Some(format!("http://localhost:{port}/login"));
    let got = c.get("Plan.md");
    assert!(matches!(got, Err(Error::Other(_))), "{got:?}");
    assert!(!asked.load(Ordering::SeqCst));
}
