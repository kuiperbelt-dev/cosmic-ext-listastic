//! The names a released app has written: in the keyring, in its own state and on the service. One
//! that changes costs a person a second sign-in or a second upload of everything.

mod davserver;
mod drivestub;

use std::time::{Duration, UNIX_EPOCH};

use cosmic_ext_cloud::drive::Drive;
use cosmic_ext_cloud::remote::{Error, is_synced};
use cosmic_ext_cloud::signin::{Handle, Session};
use cosmic_ext_cloud::webdav::WebDav;
use cosmic_ext_cloud::{Account, App, Cond, Pace, Remote, Service};
use davserver::DavServer;
use drivestub::Stub;
use serde_json::json;

/// Jotmark as it is out.
const JOTMARK: App = App {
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

#[test]
fn the_names_a_released_app_wrote_stay() {
    let account = |service, url: &str, user: &str| Account {
        service,
        url: url.into(),
        user: user.into(),
    };
    assert_eq!(account(Service::GoogleDrive, "", "").id(), "google-drive");
    let dav = account(
        Service::WebDav,
        "https://cloud.example.test/dav/files/kit/Notes/",
        "kit",
    );
    assert_eq!(dav.id(), "webdav-967bbef6dd69");

    let stub = Stub::start();
    let drive = || {
        let (config, urls) = stub.google();
        let session = Handle::from(Session::new(config, "refresh"));
        Drive::new(&JOTMARK, session, urls, None)
    };
    let mut first = drive();
    let date = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    first
        .put("Plan.md", b"plan\n", &Cond::Absent, Some(date))
        .unwrap();
    assert_eq!(stub.props("Jotmark"), json!({ "jotmark": "root" }));
    assert_eq!(
        stub.props("Plan.md"),
        json!({ "written": "2023-11-14T22:13:20.000Z cce62c9d336e6dd2fd641f3353ed94fc" })
    );
    assert_eq!(JOTMARK.trash(), ".notes-trash");
    let rev = first.look("Plan.md").unwrap().unwrap().etag;
    assert_eq!(
        first.rename("Plan.md", ".notes-trash/Plan.md", &rev),
        Err(Error::Unsupported)
    );
    let state = r#"{"folder":"id0001","ids":{"Plan.md":"id0003"}}"#;
    assert_eq!(first.state().as_deref(), Some(state));
    let mut again = drive();
    again.restore(state);
    assert_eq!(again.get("Plan.md").unwrap().date, Some(date));

    let dir = tempfile::tempdir().unwrap();
    let server = DavServer::start(dir.path(), "kit", "app-pass-1");
    let mut webdav = WebDav::new(&JOTMARK, &server.url(), "kit", "app-pass-1");
    webdav.probe_conditions().unwrap();
    webdav.check_conditions_first(true);
    webdav
        .put("Plan.md", b"plan\n", &Cond::Absent, None)
        .unwrap();
    let asked = server.requests.lock().unwrap().clone();
    assert!(asked.iter().any(|r| r == "PUT /dav/.notes-probe"));
    assert!(
        asked
            .iter()
            .any(|r| r.starts_with("PUT /dav/.notes-upload-"))
    );
}
