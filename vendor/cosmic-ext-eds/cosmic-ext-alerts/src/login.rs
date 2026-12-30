//! The login item (`/etc/xdg/autostart`), which runs this program with [`ARG`]. The user may have turned it off
//! with a file of their own under the earlier ID; that choice goes along to the new one.

use std::path::Path;

use cosmic_ext_new_id::{LoginItem, carry_login_item};

use crate::settings::{APP_ID, OLD_APP_ID};
use cosmic_ext_log::{debug, error, warning};

pub const ARG: &str = "at-login";
const UNIT: &str = "cosmic-ext-alerts.service";

/// Gives the user's own item the new ID. False: it is turned off.
pub fn carry(config_home: &Path) -> bool {
    match carry_login_item(config_home, OLD_APP_ID, APP_ID) {
        Ok(item) => item != LoginItem::Off,
        Err(e) => {
            warning!(
                "login-item-not-carried",
                "The login item of the earlier version was not taken over: {:?}",
                e.kind()
            );
            true
        }
    }
}

/// Starts the unit, unless the user has turned the login item off.
pub fn at_login(config_home: &Path) {
    if !carry(config_home) {
        debug!("login-off", "the login item is turned off");
        return;
    }
    match std::process::Command::new("systemctl")
        .args(["--user", "start", UNIT])
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => error!("start-failed", "The service was not started: {status}"),
        Err(e) => error!("start-failed", "systemctl did not run: {:?}", e.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(dir: &Path, id: &str) -> std::path::PathBuf {
        dir.join("autostart").join(format!("{id}.desktop"))
    }

    #[test]
    fn an_item_turned_off_under_the_earlier_id_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("autostart")).unwrap();
        assert!(carry(dir.path()));
        let old = item(dir.path(), "io.github.prestonbrown.cosmic_ext_alerts");
        std::fs::write(&old, "[Desktop Entry]\nHidden=true\n").unwrap();
        assert!(!carry(dir.path()));
        assert!(item(dir.path(), "dev.kuiperbelt.Alerts").is_file());
        assert!(old.is_file(), "the earlier version still finds it");
    }
}
