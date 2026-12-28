//! Exactly one notifier: whether this service alerts, and how evolution-alarm-notify is kept from
//! alerting too.
//!
//! EDS starts evolution-alarm-notify from `/etc/xdg/autostart/org.gnome.Evolution-alarm-notify.desktop`.
//! A user file of the same name replaces it. When COSMIC alerts, the service writes that file with an
//! `Exec` that starts EDS's notifier only when this service is not installed, so removing the package
//! brings EDS's notifier back at the next login. It never edits a file it did not write: a deleted or
//! foreign file is the user's choice, and the apps ask again.

use std::path::{Path, PathBuf};

use crate::settings::Alerter;

use eds_calendar::alerts::{
    EVOLUTION_AUTOSTART as DESKTOP_FILE, EVOLUTION_PROGRAM as EAN_PATH, OVERRIDE_MARK as MARK,
};
pub use eds_calendar::alerts::{
    EVOLUTION_NAME as EAN_NAME, Override, classify_override as classify,
};

/// Whether `XDG_CURRENT_DESKTOP` (a colon-separated list) names COSMIC. The service runs only there;
/// the override's `Exec` makes the same check in the shell.
pub fn is_cosmic(current_desktop: Option<&str>) -> bool {
    current_desktop.is_some_and(|d| d.split(':').any(|n| n.eq_ignore_ascii_case("COSMIC")))
}

/// The override file this service writes. On COSMIC with this service installed it starts nothing;
/// on any other desktop, or without the service, it starts EDS's notifier as the system file would.
pub fn override_text() -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Evolution Alarm Notify\n\
         Comment=On COSMIC, calendar alarms come from cosmic-ext-alerts while it is installed\n\
         Exec=sh -c \"case \\\\$XDG_CURRENT_DESKTOP in *COSMIC*) command -v cosmic-ext-alerts >/dev/null \
         && exit 0;; esac; exec {EAN_PATH}\"\n\
         NoDisplay=true\n\
         {MARK}\n"
    )
}

/// What the service does about evolution-alarm-notify.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Plan {
    /// This service shows alarms.
    pub alert: bool,
    pub write_override: bool,
    pub remove_override: bool,
    /// Send SIGTERM to the running evolution-alarm-notify.
    pub stop_ean: bool,
    /// This service leaves Evolution's notifier alone although COSMIC is chosen (the override it wrote is gone
    /// or was replaced, or the notifier came back after being stopped): the apps say so.
    pub ask: bool,
}

/// The decision. `written_before`: this service wrote the override at some point and has not removed it
/// itself since. `ean_running`: evolution-alarm-notify owns its bus name.
pub fn decide(alerter: Alerter, found: Override, written_before: bool, ean_running: bool) -> Plan {
    match (alerter, found) {
        (Alerter::Evolution, Override::Ours) => Plan {
            remove_override: true,
            ..Plan::default()
        },
        (Alerter::Evolution, _) => Plan::default(),
        (Alerter::Cosmic, Override::Ours | Override::ForeignOff) => Plan {
            alert: true,
            stop_ean: ean_running,
            ..Plan::default()
        },
        (Alerter::Cosmic, Override::Missing) if !written_before => Plan {
            alert: true,
            write_override: true,
            stop_ean: ean_running,
            ..Plan::default()
        },
        // Removed or replaced by hand: not rewritten, and never two notifiers. This service alerts
        // only while EDS's notifier is not running.
        (Alerter::Cosmic, Override::Missing | Override::ForeignOn) => Plan {
            alert: !ean_running,
            ask: true,
            ..Plan::default()
        },
    }
}

/// Where the hand-off keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    pub autostart: PathBuf,
    /// Present while the override this service wrote should exist.
    pub written: PathBuf,
    /// Present while the apps should say that Evolution's notifier is left alone.
    pub ask: PathBuf,
}

impl Paths {
    pub fn new(config_home: &Path, state_home: &Path) -> Paths {
        let state = state_home.join("cosmic-ext-alerts");
        Paths {
            autostart: config_home.join("autostart").join(DESKTOP_FILE),
            written: state.join("override-written"),
            ask: state.join("ask"),
        }
    }

    pub fn found(&self) -> Override {
        classify(std::fs::read_to_string(&self.autostart).ok().as_deref())
    }

    pub fn written_before(&self) -> bool {
        self.written.exists()
    }

    /// Carries out the file part of `plan`. Stopping evolution-alarm-notify is the caller's.
    pub fn apply(&self, plan: &Plan) -> std::io::Result<()> {
        if plan.write_override {
            write_atomic(&self.autostart, &override_text())?;
            write_atomic(&self.written, "")?;
        }
        if plan.remove_override {
            // Only ever our own file: `decide` asks for removal only of `Override::Ours`.
            if self.found() == Override::Ours {
                std::fs::remove_file(&self.autostart)?;
            }
            let _ = std::fs::remove_file(&self.written);
        }
        if plan.ask {
            write_atomic(&self.ask, "")?;
        } else if self.ask.exists() {
            std::fs::remove_file(&self.ask)?;
        }
        Ok(())
    }
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp-cosmic-ext-alerts");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Whether the process looks like EDS's notifier; `comm` is its `/proc/PID/comm` (15 bytes at most).
pub fn is_ean(comm: &str) -> bool {
    let comm = comm.trim();
    !comm.is_empty() && "evolution-alarm-notify".starts_with(comm) && comm.len() >= 15
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_starts_eds_notifier_except_on_cosmic_with_this_service() {
        use std::os::unix::fs::PermissionsExt;
        let text = override_text();
        let exec = text.lines().find_map(|l| l.strip_prefix("Exec=sh -c \""));
        let script = exec.unwrap().trim_end_matches('"').replace(r"\\$", "$");
        let script = script.replace(EAN_PATH, "/bin/echo started");
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("cosmic-ext-alerts");
        std::fs::write(&stub, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (with, without) = (dir.path(), Path::new("/nonexistent"));
        for (desktop, path, starts) in [
            ("COSMIC", with, false),
            ("COSMIC", without, true),
            ("GNOME", with, true),
        ] {
            let mut sh = std::process::Command::new("/bin/sh");
            sh.args(["-c", &script]).env_clear().env("PATH", path);
            let out = sh.env("XDG_CURRENT_DESKTOP", desktop).output().unwrap();
            assert_eq!(out.stdout == b"started\n", starts, "{desktop} {path:?}");
        }
    }

    #[test]
    fn the_decision_table() {
        use Alerter::*;
        use Override::*;
        let p = |alert, write_override, remove_override, stop_ean, ask| Plan {
            alert,
            write_override,
            remove_override,
            stop_ean,
            ask,
        };
        // (alerter, found, written before, EDS's notifier running) -> plan
        let cases = [
            // First start: take over.
            (
                (Cosmic, Missing, false, true),
                p(true, true, false, true, false),
            ),
            (
                (Cosmic, Missing, false, false),
                p(true, true, false, false, false),
            ),
            // Already ours: a notifier that got started anyway is stopped.
            (
                (Cosmic, Ours, true, true),
                p(true, false, false, true, false),
            ),
            (
                (Cosmic, Ours, true, false),
                p(true, false, false, false, false),
            ),
            (
                (Cosmic, Ours, false, false),
                p(true, false, false, false, false),
            ),
            // Someone turned EDS's notifier off themselves.
            (
                (Cosmic, ForeignOff, false, true),
                p(true, false, false, true, false),
            ),
            // Deleted by hand: not rewritten; ask; alert only while EDS's is not running.
            (
                (Cosmic, Missing, true, true),
                p(false, false, false, false, true),
            ),
            (
                (Cosmic, Missing, true, false),
                p(true, false, false, false, true),
            ),
            // Replaced by hand with a file that starts it.
            (
                (Cosmic, ForeignOn, true, true),
                p(false, false, false, false, true),
            ),
            (
                (Cosmic, ForeignOn, false, false),
                p(true, false, false, false, true),
            ),
            // Evolution chosen: our file goes, nothing else is touched, never alert.
            (
                (Evolution, Ours, true, false),
                p(false, false, true, false, false),
            ),
            (
                (Evolution, Missing, true, true),
                p(false, false, false, false, false),
            ),
            (
                (Evolution, ForeignOff, false, false),
                p(false, false, false, false, false),
            ),
            (
                (Evolution, ForeignOn, false, true),
                p(false, false, false, false, false),
            ),
        ];
        for ((a, f, w, r), want) in cases {
            assert_eq!(
                decide(a, f, w, r),
                want,
                "{a:?} {f:?} written={w} running={r}"
            );
        }
    }

    #[test]
    fn never_two_notifiers() {
        for a in [Alerter::Cosmic, Alerter::Evolution] {
            for f in [
                Override::Missing,
                Override::Ours,
                Override::ForeignOff,
                Override::ForeignOn,
            ] {
                for w in [false, true] {
                    let plan = decide(a, f, w, true);
                    assert!(
                        !plan.alert || plan.stop_ean,
                        "{a:?} {f:?} {w}: alerts beside a running notifier"
                    );
                }
            }
        }
    }

    fn paths(dir: &Path) -> Paths {
        Paths::new(&dir.join("config"), &dir.join("state"))
    }

    #[test]
    fn taking_over_writes_the_file_and_the_marker_and_handing_back_removes_both() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        let plan = decide(Alerter::Cosmic, p.found(), p.written_before(), false);
        p.apply(&plan).unwrap();
        assert_eq!(p.found(), Override::Ours);
        assert!(p.written_before());
        assert!(
            p.autostart
                .ends_with("config/autostart/org.gnome.Evolution-alarm-notify.desktop")
        );
        let plan = decide(Alerter::Evolution, p.found(), p.written_before(), false);
        p.apply(&plan).unwrap();
        assert_eq!(p.found(), Override::Missing);
        assert!(!p.written_before());
        // And COSMIC again: a fresh take-over, not an "ask".
        let plan = decide(Alerter::Cosmic, p.found(), p.written_before(), false);
        assert!(plan.write_override && !plan.ask);
    }

    #[test]
    fn a_foreign_file_is_never_removed() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        std::fs::create_dir_all(p.autostart.parent().unwrap()).unwrap();
        std::fs::write(&p.autostart, "[Desktop Entry]\nHidden=true\n").unwrap();
        // A forced removal plan still leaves it.
        p.apply(&Plan {
            remove_override: true,
            ..Plan::default()
        })
        .unwrap();
        assert_eq!(p.found(), Override::ForeignOff);
    }
}
