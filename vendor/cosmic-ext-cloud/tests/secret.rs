//! Passwords in the Secret Service, against gnome-keyring-daemon on a private D-Bus with a temp home.
//! Never the user's own keyring: the bus is started here and nothing else is on it.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use cosmic_ext_cloud::secret;

struct Kill(Vec<Child>);

impl Drop for Kill {
    fn drop(&mut self) {
        for c in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn need(bin: &str) {
    let found = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false);
    assert!(found, "{bin} is needed for this test and is not installed");
}

#[test]
fn passwords_are_stored_found_replaced_and_removed() {
    need("dbus-daemon");
    need("gnome-keyring-daemon");
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let run = home.join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::set_permissions(&run, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let conf = home.join("bus.conf");
    std::fs::write(
        &conf,
        format!(
            r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>
</busconfig>"#,
            run.display()
        ),
    )
    .unwrap();
    let mut bus = Command::new("dbus-daemon")
        .arg(format!("--config-file={}", conf.display()))
        .args(["--nofork", "--print-address=1"])
        .env_clear()
        .env("HOME", home)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut addr = String::new();
    BufReader::new(bus.stdout.take().unwrap())
        .read_line(&mut addr)
        .unwrap();
    let addr = addr.trim().to_string();
    assert!(addr.starts_with("unix:"), "{addr}");
    let mut kill = Kill(vec![bus]);

    let env = [
        ("HOME", home.to_path_buf()),
        ("XDG_DATA_HOME", home.join("data")),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_CACHE_HOME", home.join("cache")),
        ("XDG_RUNTIME_DIR", run.clone()),
    ];
    let mut keyring = Command::new("gnome-keyring-daemon")
        .args(["--foreground", "--components=secrets", "--unlock"])
        .env_clear()
        .envs(env.iter().map(|(k, v)| (*k, v.as_os_str())))
        .env("DBUS_SESSION_BUS_ADDRESS", &addr)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    keyring
        .stdin
        .take()
        .unwrap()
        .write_all(b"test-keyring-pass")
        .unwrap();
    kill.0.push(keyring);

    // This test binary runs only this test, so its environment is ours to point at the private bus.
    unsafe {
        for (k, v) in &env {
            std::env::set_var(k, v);
        }
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &addr);
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("DISPLAY");
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let app = "io.example.drive_test";
        let start = Instant::now();
        loop {
            match secret::store(app, "webdav-1", "Files: files.example.test", "app-pass-1").await {
                Ok(()) => break,
                Err(e) if start.elapsed() < Duration::from_secs(10) => {
                    let _ = e;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => panic!("the private keyring never answered: {e}"),
            }
        }
        assert_eq!(
            secret::load(app, "webdav-1").await.unwrap().as_deref(),
            Some("app-pass-1")
        );
        assert_eq!(secret::load(app, "webdav-2").await.unwrap(), None);
        // What a released app has in the keyring is found by these two names.
        let ring = oo7::Keyring::new().await.unwrap();
        let by = std::collections::HashMap::from([("application", app), ("account", "webdav-1")]);
        assert_eq!(ring.search_items(&by).await.unwrap().len(), 1);
        secret::store(app, "webdav-1", "Files: files.example.test", "app-pass-2")
            .await
            .unwrap();
        assert_eq!(
            secret::load(app, "webdav-1").await.unwrap().as_deref(),
            Some("app-pass-2")
        );
        secret::remove(app, "webdav-1").await.unwrap();
        assert_eq!(secret::load(app, "webdav-1").await.unwrap(), None);
    });
    drop(kill);
}
