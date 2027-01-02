//! EDS sources: the registry's key files, which of them are calendars or task lists, their
//! colors and the account each one belongs to.

use std::collections::HashMap;

/// Backends that are not a calendar anyone plans with: weather forecasts.
const SKIPPED_BACKENDS: &[&str] = &["weather"];

/// One source as the registry lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSource {
    pub uid: String,
    /// The source's key file.
    pub data: String,
    /// "connected", "awaiting-credentials", ... or empty.
    pub status: String,
}

/// What a source holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Kind {
    /// VEVENTs.
    Calendar,
    /// VTODOs. Listed, but nothing reads them yet.
    TaskList,
}

impl Kind {
    /// The key file section that marks a source of this kind.
    pub(crate) fn section(self) -> &'static str {
        match self {
            Kind::Calendar => "Calendar",
            Kind::TaskList => "Task List",
        }
    }
}

/// A calendar or task list with what a sidebar needs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Source {
    pub uid: String,
    pub kind: Kind,
    pub name: String,
    /// `#rrggbb` as EDS stores it, when the source has one.
    pub color: Option<String>,
    /// EDS's own switch: a disabled source is neither synced nor read.
    pub enabled: bool,
    /// The display name of the account the source belongs to; empty for sources on this computer.
    pub account: String,
    /// The account's UID; empty for sources on this computer.
    pub account_uid: String,
    /// The account's provider as EDS names it: "google", "webdav", "owncloud", ... or empty.
    pub provider: String,
    pub status: String,
    /// True when the source or one of its parents waits for a new sign-in.
    pub needs_sign_in: bool,
    /// The backend that serves the source: "local", "caldav", "google", "http" (a subscription),
    /// "contacts" (birthdays) and so on.
    pub backend: String,
    /// EDS's sort position among its siblings.
    pub order: i64,
    /// What the server calls a task list of Google or Microsoft To Do, the same on every computer while
    /// `uid` is not; empty for every other source.
    #[cfg_attr(feature = "serde", serde(default))]
    pub server_id: String,
}

impl Source {
    /// An ICS link the user subscribed to.
    pub fn subscribed(&self) -> bool {
        self.backend == "http"
    }

    /// The birthdays EDS builds from address books.
    pub fn from_contacts(&self) -> bool {
        self.backend == "contacts"
    }
}

/// A value from a key file section.
pub fn key_value<'a>(data: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in data.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name == section;
        } else if inside
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim());
        }
    }
    None
}

fn has_section(data: &str, section: &str) -> bool {
    data.lines()
        .any(|l| l.trim().strip_prefix('[').and_then(|l| l.strip_suffix(']')) == Some(section))
}

fn is_enabled(data: &str) -> bool {
    key_value(data, "Data Source", "Enabled").is_none_or(|v| !v.eq_ignore_ascii_case("false"))
}

/// A color EDS wrote, if it is `#rgb` or `#rrggbb`; the result is always `#rrggbb` in lower case.
pub fn parse_color(text: &str) -> Option<String> {
    let hex = text.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{}", hex.to_ascii_lowercase())),
        3 => {
            let d: String = hex.chars().flat_map(|c| [c, c]).collect();
            Some(format!("#{}", d.to_ascii_lowercase()))
        }
        _ => None,
    }
}

fn kind_of(data: &str) -> Option<Kind> {
    [Kind::Calendar, Kind::TaskList]
        .into_iter()
        .find(|k| has_section(data, k.section()))
}

/// Whether the source is read from a server it names itself. Added by hand, outside any account, it has a
/// password of its own and is an account by itself.
pub(crate) fn is_remote(data: &str) -> bool {
    key_value(data, "Authentication", "Host").is_some_and(|h| !h.is_empty())
}

/// The calendars and task lists among `sources`, enabled or not, ordered by account (this computer
/// first), then EDS's order, then name.
pub fn list(sources: &[RawSource]) -> Vec<Source> {
    let by_uid: HashMap<&str, &RawSource> = sources.iter().map(|s| (s.uid.as_str(), s)).collect();
    let parent_of = |s: &RawSource| {
        key_value(&s.data, "Data Source", "Parent")
            .and_then(|p| by_uid.get(p).copied())
            .filter(|p| p.uid != s.uid)
    };
    let mut out = Vec::new();
    for s in sources {
        let Some(kind) = kind_of(&s.data) else {
            continue;
        };
        let backend = key_value(&s.data, kind.section(), "BackendName").unwrap_or("");
        if SKIPPED_BACKENDS.contains(&backend) {
            continue;
        }
        let mut needs_sign_in = s.status == "awaiting-credentials";
        // The account is the highest parent that is not one of EDS's built-in templates
        // ("local-stub", "google-stub").
        let mut account_source: Option<&RawSource> = None;
        let mut top = s;
        for _ in 0..8 {
            let Some(parent) = parent_of(top) else { break };
            needs_sign_in |= parent.status == "awaiting-credentials";
            if !parent.uid.ends_with("-stub") {
                account_source = Some(parent);
            }
            top = parent;
        }
        let text = |s: Option<&RawSource>, sec: &str, key: &str| {
            s.and_then(|a| key_value(&a.data, sec, key))
                .unwrap_or("")
                .to_string()
        };
        let server_id = match (kind, backend) {
            (Kind::TaskList, "gtasks") => {
                key_value(&s.data, "Resource", "Identity").map(str::to_string)
            }
            (Kind::TaskList, "microsoft365") => key_value(&s.data, "Microsoft365 Folder", "Id")
                .filter(|id| !id.is_empty())
                .map(|id| format!("microsoft365::{id}")),
            _ => None,
        }
        .unwrap_or_default();
        out.push(Source {
            uid: s.uid.clone(),
            kind,
            name: key_value(&s.data, "Data Source", "DisplayName")
                .filter(|n| !n.is_empty())
                .unwrap_or(&s.uid)
                .to_string(),
            color: key_value(&s.data, kind.section(), "Color").and_then(parse_color),
            enabled: is_enabled(&s.data),
            account: text(account_source, "Data Source", "DisplayName"),
            account_uid: match account_source {
                Some(a) => a.uid.clone(),
                None if is_remote(&s.data) => s.uid.clone(),
                None => String::new(),
            },
            provider: text(account_source, "Collection", "BackendName"),
            status: s.status.clone(),
            needs_sign_in,
            backend: backend.to_string(),
            order: key_value(&s.data, kind.section(), "Order")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            server_id,
        });
    }
    out.sort_by(|a, b| {
        (!a.account.is_empty(), &a.account, a.order, &a.name, &a.uid).cmp(&(
            !b.account.is_empty(),
            &b.account,
            b.order,
            &b.name,
            &b.uid,
        ))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(uid: &str, data: &str, status: &str) -> RawSource {
        RawSource {
            uid: uid.into(),
            data: data.into(),
            status: status.into(),
        }
    }

    const CAL: &str = "[Data Source]\nDisplayName=Work\nEnabled=true\nParent=acct\n\n[Calendar]\nBackendName=caldav\nColor=#E66100\nOrder=3\n";

    fn acct() -> RawSource {
        raw(
            "acct",
            "[Data Source]\nDisplayName=river@example.test\nParent=google-stub\n\n[Collection]\nBackendName=google\n",
            "",
        )
    }

    #[test]
    fn the_account_is_the_top_of_the_parent_chain_without_templates() {
        let all = list(&[
            raw("cal", CAL, ""),
            acct(),
            raw("google-stub", "[Data Source]\nDisplayName=Google\n", ""),
        ]);
        assert_eq!(all[0].account, "river@example.test");
        assert_eq!(all[0].account_uid, "acct");
        assert_eq!(all[0].provider, "google");
        assert_eq!(all[0].order, 3);
    }
}
