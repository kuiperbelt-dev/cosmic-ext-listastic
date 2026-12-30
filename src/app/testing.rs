//! The demo window for tests of what it does.

use super::*;
use cosmic::app::Core;

/// One home folder at a time: the environment is the whole process's.
pub static HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The made-up lists, in a home folder of its own and away from the session's services. Hold [`HOME`] while it
/// is in use.
pub fn demo() -> (tempfile::TempDir, App) {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the tests that read these hold the same lock.
    unsafe {
        std::env::set_var("HOME", home.path());
        for (name, dir) in [("CONFIG", "config"), ("DATA", "data"), ("CACHE", "cache")] {
            std::env::set_var(format!("XDG_{name}_HOME"), home.path().join(dir));
        }
        std::env::remove_var("DBUS_SESSION_BUS_ADDRESS");
        std::env::set_var("XDG_RUNTIME_DIR", home.path());
    }
    let flags = Flags {
        demo: true,
        files: false,
        slow_store_ms: None,
        fail_store: false,
        quick: None,
        ask: None,
    };
    (home, App::init(Core::default(), flags).0)
}
