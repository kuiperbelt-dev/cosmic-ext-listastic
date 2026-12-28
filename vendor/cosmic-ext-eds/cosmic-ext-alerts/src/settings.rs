//! The service's settings, kept the way cosmic-config keeps them: one RON value per file in
//! `$XDG_CONFIG_HOME/cosmic/<ID>/v1/<key>`. See [`eds_calendar::alerts::read_setting`] for the ID.
//!
//! - `alerter`: `Cosmic` (default) or `Evolution`: who shows alarms.
//! - `snooze_minutes`: the snooze choices on a card, default `[10]`.
//!
//! The clock format follows [`eds_calendar::clock`].

use std::path::Path;

use eds_calendar::alerts::read_setting;
use eds_calendar::clock;

pub use eds_calendar::alerts::{OLD_SERVICE_NAME as OLD_APP_ID, SERVICE_NAME as APP_ID};
pub const DEFAULT_SNOOZE: [u32; 1] = [10];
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
        let alerter = match read_setting(config_home, "alerter")
            .as_deref()
            .map(str::trim)
        {
            Some("Evolution") => Alerter::Evolution,
            _ => Alerter::Cosmic,
        };
        let snooze_minutes = read_setting(config_home, "snooze_minutes")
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
