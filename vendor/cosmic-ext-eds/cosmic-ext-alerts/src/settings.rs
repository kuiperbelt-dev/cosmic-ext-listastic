//! The service's settings, kept the way cosmic-config keeps them so the apps write them with
//! `cosmic_config`: one RON value per file in `$XDG_CONFIG_HOME/cosmic/<APP_ID>/v1/<key>`.
//!
//! - `alerter`: `Cosmic` (default) or `Evolution`: who shows alarms.
//! - `snooze_minutes`: the snooze choices on a card, default `[5, 10, 15]`.
//!
//! The clock format follows [`eds_calendar::clock`].

use std::path::Path;

use eds_calendar::clock;

pub const APP_ID: &str = "io.github.prestonbrown.cosmic_ext_alerts";
pub const DEFAULT_SNOOZE: [u32; 3] = [5, 10, 15];
const MAX_SNOOZE_CHOICES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Alerter {
    #[default]
    Cosmic,
    Evolution,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub alerter: Alerter,
    pub snooze_minutes: Vec<u32>,
    pub twelve_hour: bool,
}

fn key(config_home: &Path, app: &str, key: &str) -> Option<String> {
    std::fs::read_to_string(config_home.join("cosmic").join(app).join("v1").join(key)).ok()
}

/// `[5, 10, 15]` as numbers from 1 to 1440, at most four; None when the text is not such a list.
fn parse_minutes(text: &str) -> Option<Vec<u32>> {
    let inner = text.trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut out = Vec::new();
    for part in inner.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let m: u32 = part.parse().ok()?;
        if !(1..=24 * 60).contains(&m) {
            return None;
        }
        if !out.contains(&m) {
            out.push(m);
        }
    }
    if out.is_empty() {
        return None;
    }
    out.truncate(MAX_SNOOZE_CHOICES);
    Some(out)
}

impl Settings {
    pub fn load(config_home: &Path, locale: &str) -> Settings {
        let alerter = match key(config_home, APP_ID, "alerter")
            .as_deref()
            .map(str::trim)
        {
            Some("Evolution") => Alerter::Evolution,
            _ => Alerter::Cosmic,
        };
        let snooze_minutes = key(config_home, APP_ID, "snooze_minutes")
            .and_then(|t| parse_minutes(&t))
            .unwrap_or_else(|| DEFAULT_SNOOZE.to_vec());
        let twelve_hour = !clock::is_24h(config_home, locale);
        Settings {
            alerter,
            snooze_minutes,
            twelve_hour,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, app: &str, k: &str, v: &str) {
        let p = dir.join("cosmic").join(app).join("v1");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join(k), v).unwrap();
    }

    #[test]
    fn missing_files_give_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::load(dir.path(), "en_US.UTF-8");
        assert_eq!(s.alerter, Alerter::Cosmic);
        assert_eq!(s.snooze_minutes, [5, 10, 15]);
        assert!(s.twelve_hour);
        assert!(!Settings::load(dir.path(), "de_DE.UTF-8").twelve_hour);
    }

    #[test]
    fn written_values_are_read() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), APP_ID, "alerter", "Evolution\n");
        write(
            dir.path(),
            APP_ID,
            "snooze_minutes",
            "[\n    1,\n    30,\n]",
        );
        write(
            dir.path(),
            "com.system76.CosmicAppletTime",
            "military_time",
            "true",
        );
        let s = Settings::load(dir.path(), "en_US.UTF-8");
        assert_eq!(s.alerter, Alerter::Evolution);
        assert_eq!(s.snooze_minutes, [1, 30]);
        assert!(!s.twelve_hour);
    }

    #[test]
    fn bad_snooze_lists_fall_back_to_the_defaults() {
        for bad in ["[]", "[0]", "[5, x]", "5", "[2000]"] {
            assert_eq!(parse_minutes(bad), None, "{bad}");
        }
        assert_eq!(parse_minutes("[5, 5, 1, 2, 3, 4]"), Some(vec![5, 1, 2, 3]));
    }
}
