//! The command line without a reachable Evolution Data Server: it fails and saves nothing anywhere.

use std::process::Command;

#[test]
fn add_without_eds_fails_loudly_and_leaves_no_files() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("data");
    let out = Command::new(env!("CARGO_BIN_EXE_cosmic-ext-listastic"))
        .args(["--add", "buy milk tomorrow"])
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")
        .env("HOME", home.path())
        .env("XDG_DATA_HOME", home.path().join("xdg"))
        .env("XDG_CONFIG_HOME", home.path().join("cfg"))
        .env("LISTASTIC_DATA_DIR", &data)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("Evolution Data Server is not available"),
        "{err}"
    );
    assert!(out.stdout.is_empty());
    assert!(!data.exists(), "no store was created");
}
