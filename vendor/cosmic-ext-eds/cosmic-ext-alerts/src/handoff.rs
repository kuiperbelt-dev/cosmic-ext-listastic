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
    fn the_packaged_reference_copy_is_the_written_file() {
        let text = override_text();
        assert_eq!(classify(Some(&text)), Override::Ours);
        assert_eq!(
            text,
            include_str!("../res/org.gnome.Evolution-alarm-notify.desktop")
        );
    }

    #[test]
    fn only_cosmic_counts_as_cosmic() {
        assert!(is_cosmic(Some("COSMIC")));
        assert!(is_cosmic(Some("pop:COSMIC")));
        assert!(is_cosmic(Some("cosmic")));
        assert!(!is_cosmic(Some("GNOME")));
        assert!(!is_cosmic(Some("ubuntu:GNOME")));
        assert!(!is_cosmic(Some("KDE")));
        assert!(!is_cosmic(Some("")));
        assert!(!is_cosmic(None));
    }

    mod glib {
        use std::ffi::{c_char, c_int, c_void};
        unsafe extern "C" {
            pub fn g_key_file_new() -> *mut c_void;
            pub fn g_key_file_free(k: *mut c_void);
            pub fn g_key_file_load_from_data(
                k: *mut c_void,
                data: *const c_char,
                len: usize,
                flags: c_int,
                err: *mut *mut c_void,
            ) -> c_int;
            pub fn g_key_file_get_string(
                k: *mut c_void,
                group: *const c_char,
                key: *const c_char,
                err: *mut *mut c_void,
            ) -> *mut c_char;
            pub fn g_shell_parse_argv(
                cmd: *const c_char,
                argc: *mut c_int,
                argv: *mut *mut *mut c_char,
                err: *mut *mut c_void,
            ) -> c_int;
            pub fn g_strfreev(v: *mut *mut c_char);
            pub fn g_free(p: *mut c_void);
        }
    }

    /// The override's Exec as GLib's desktop file launcher splits it: key file unescaping, then
    /// shell quoting.
    fn exec_argv(text: &str) -> Vec<String> {
        use std::ffi::{CStr, CString};
        let data = CString::new(text).unwrap();
        let (group, key) = (c"Desktop Entry", c"Exec");
        // SAFETY: GLib calls with valid strings; everything returned is freed here.
        unsafe {
            let kf = glib::g_key_file_new();
            let null = std::ptr::null_mut();
            assert_ne!(
                glib::g_key_file_load_from_data(kf, data.as_ptr(), text.len(), 0, null),
                0
            );
            let exec = glib::g_key_file_get_string(kf, group.as_ptr(), key.as_ptr(), null);
            assert!(!exec.is_null());
            let (mut argc, mut argv) = (0, std::ptr::null_mut());
            assert_ne!(
                glib::g_shell_parse_argv(exec, &mut argc, &mut argv, null),
                0
            );
            let out = (0..argc as usize)
                .map(|i| CStr::from_ptr(*argv.add(i)).to_string_lossy().into_owned())
                .collect();
            glib::g_strfreev(argv);
            glib::g_free(exec.cast());
            glib::g_key_file_free(kf);
            out
        }
    }

    #[test]
    fn the_override_starts_eds_notifier_except_on_cosmic_with_this_service() {
        let argv = exec_argv(&override_text());
        assert_eq!(argv[..2], ["sh", "-c"]);
        assert_eq!(argv.len(), 3);
        // The fallback stands in for EDS's notifier: it only prints.
        let script = argv[2].replace(EAN_PATH, "/bin/echo started-eds-notifier");
        assert_ne!(script, argv[2]);
        let dir = tempfile::tempdir().unwrap();
        // Each folder is the whole PATH, so what this machine has installed does not matter.
        let with = dir.path().join("with");
        let without = dir.path().join("without");
        for folder in [&with, &without] {
            std::fs::create_dir_all(folder).unwrap();
            std::os::unix::fs::symlink("/bin/sh", folder.join("sh")).unwrap();
        }
        let stub = with.join("cosmic-ext-alerts");
        std::fs::write(&stub, "#!/bin/sh\nexit 0\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        // (desktop, service installed, EDS's notifier starts)
        let cases = [
            (Some("COSMIC"), true, false),
            (Some("pop:COSMIC"), true, false),
            (Some("COSMIC"), false, true),
            (Some("GNOME"), true, true),
            (Some("ubuntu:GNOME"), true, true),
            (Some("KDE"), true, true),
            (None, true, true),
        ];
        for (desktop, installed, starts) in cases {
            let mut cmd = std::process::Command::new(&argv[0]);
            cmd.arg(&argv[1]).arg(&script).env_clear();
            cmd.env("PATH", if installed { &with } else { &without });
            if let Some(d) = desktop {
                cmd.env("XDG_CURRENT_DESKTOP", d);
            }
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{desktop:?} {installed}");
            let started = String::from_utf8_lossy(&out.stdout).contains("started-eds-notifier");
            assert_eq!(started, starts, "{desktop:?} installed={installed}");
            // The service makes the same call about the desktop.
            if installed {
                assert_eq!(is_cosmic(desktop), !starts, "{desktop:?}");
            }
        }
    }

    #[test]
    fn files_are_told_apart() {
        assert_eq!(classify(None), Override::Missing);
        assert_eq!(
            classify(Some("[Desktop Entry]\nHidden=true\n")),
            Override::ForeignOff
        );
        assert_eq!(
            classify(Some("[Desktop Entry]\nX-GNOME-Autostart-enabled=false\n")),
            Override::ForeignOff
        );
        assert_eq!(
            classify(Some("[Desktop Entry]\nExec=evolution-alarm-notify\n")),
            Override::ForeignOn
        );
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
    fn a_file_deleted_by_hand_is_not_rewritten_and_the_apps_are_asked() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        p.apply(&decide(Alerter::Cosmic, p.found(), false, false))
            .unwrap();
        std::fs::remove_file(&p.autostart).unwrap();
        let plan = decide(Alerter::Cosmic, p.found(), p.written_before(), false);
        p.apply(&plan).unwrap();
        assert_eq!(p.found(), Override::Missing);
        assert!(p.ask.exists());
        // Answered "COSMIC" in an app, which removes the marker: the next start takes over and clears it.
        std::fs::remove_file(&p.written).unwrap();
        let plan = decide(Alerter::Cosmic, p.found(), p.written_before(), false);
        p.apply(&plan).unwrap();
        assert_eq!(p.found(), Override::Ours);
        assert!(!p.ask.exists());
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

    #[test]
    fn eds_notifier_is_recognized_by_its_truncated_process_name() {
        assert!(is_ean("evolution-alarm\n"));
        assert!(is_ean("evolution-alarm-notify"));
        assert!(!is_ean("evolution"));
        assert!(!is_ean("evolution-sourc"));
        assert!(!is_ean(""));
    }
}
