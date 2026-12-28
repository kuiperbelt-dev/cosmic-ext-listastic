//! What the app remembers: which list quick add saves to and which sections are folded.

use std::collections::BTreeSet;

use crate::store::{LOCAL_ACCOUNT, TaskList};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The id of the list quick add (and Sextant) saves to when no `#list` is typed.
    pub default_list: Option<String>,
    /// The id of the list the last new reminder went to, used while none is chosen.
    pub last_list: Option<String>,
    /// Folded sections, as (list id, section name).
    pub folded: BTreeSet<(String, String)>,
    /// Today's overdue reminders are folded away.
    pub overdue_folded: bool,
    /// The line asking for the alert service was closed.
    pub alerts_line_closed: bool,
}

impl Settings {
    pub fn from_text(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("default_list=") {
                s.default_list = Some(v.trim().to_string()).filter(|v| !v.is_empty());
            }
            if let Some(v) = line.strip_prefix("last_list=") {
                s.last_list = Some(v.trim().to_string()).filter(|v| !v.is_empty());
            }
            if line.trim() == "overdue_folded=1" {
                s.overdue_folded = true;
            }
            if line.trim() == "alerts_line_closed=1" {
                s.alerts_line_closed = true;
            }
            // A tab cannot be part of a list id or a section name.
            if let Some((list, section)) = line
                .strip_prefix("folded=")
                .and_then(|v| v.split_once('\t'))
            {
                s.folded.insert((list.to_string(), section.to_string()));
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        let mut out = format!(
            "default_list={}\n",
            self.default_list.as_deref().unwrap_or("")
        );
        if let Some(last) = &self.last_list {
            out.push_str(&format!("last_list={last}\n"));
        }
        for (list, section) in &self.folded {
            out.push_str(&format!("folded={list}\t{section}\n"));
        }
        if self.overdue_folded {
            out.push_str("overdue_folded=1\n");
        }
        if self.alerts_line_closed {
            out.push_str("alerts_line_closed=1\n");
        }
        out
    }

    /// The list a reminder goes to when none is named. The first of these that exists and can be written: the
    /// chosen one, the one used last, a list of an online account, a list on this computer.
    pub fn default_for<'a>(&self, lists: &'a [TaskList]) -> Option<&'a TaskList> {
        let named = |id: &Option<String>| {
            let id = id.as_deref()?;
            lists.iter().find(|l| l.id == id && l.caps.writable)
        };
        let writable = || lists.iter().filter(|l| l.caps.writable);
        named(&self.default_list)
            .or_else(|| named(&self.last_list))
            .or_else(|| writable().find(|l| l.account != LOCAL_ACCOUNT))
            .or_else(|| writable().next())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Caps;

    fn list(id: &str, writable: bool) -> TaskList {
        TaskList {
            id: id.into(),
            name: id.into(),
            color: None,
            account: LOCAL_ACCOUNT.into(),
            caps: if writable {
                Caps::FULL
            } else {
                Caps::FULL.read_only()
            },
            sections: Vec::new(),
        }
    }

    fn id_of(l: Option<&TaskList>) -> Option<&str> {
        l.map(|l| l.id.as_str())
    }

    #[test]
    fn a_folded_overdue_section_is_remembered() {
        let mut s = Settings::default();
        assert!(!Settings::from_text(&s.to_text()).overdue_folded);
        s.overdue_folded = true;
        assert_eq!(Settings::from_text(&s.to_text()), s);
    }

    #[test]
    fn a_closed_alerts_line_is_remembered() {
        let mut s = Settings::default();
        assert!(!Settings::from_text(&s.to_text()).alerts_line_closed);
        s.alerts_line_closed = true;
        assert_eq!(Settings::from_text(&s.to_text()), s);
    }

    #[test]
    fn the_chosen_list_wins_while_it_can_be_written() {
        let lists = [list("a", true), list("b", true), list("c", false)];
        let s = Settings {
            default_list: Some("b".into()),
            ..Settings::default()
        };
        assert_eq!(id_of(s.default_for(&lists)), Some("b"));
    }

    #[test]
    fn a_missing_or_read_only_choice_falls_back_to_the_first_writable_list() {
        let lists = [list("a", false), list("b", true), list("c", true)];
        for choice in [None, Some("zzz"), Some("a")] {
            let s = Settings {
                default_list: choice.map(str::to_string),
                ..Settings::default()
            };
            assert_eq!(id_of(s.default_for(&lists)), Some("b"), "{choice:?}");
        }
        assert_eq!(
            id_of(Settings::default().default_for(&[list("a", false)])),
            None
        );
    }

    #[test]
    fn with_none_chosen_the_list_used_last_comes_before_an_online_one() {
        let online = |id: &str, writable| TaskList {
            account: "river@example.test".into(),
            ..list(id, writable)
        };
        let lists = [
            list("here", true),
            online("shared", false),
            online("work", true),
            online("home", true),
        ];
        let with = |chosen: Option<&str>, last: Option<&str>| Settings {
            default_list: chosen.map(str::to_string),
            last_list: last.map(str::to_string),
            ..Settings::default()
        };
        let got = |s: Settings| id_of(s.default_for(&lists)).map(str::to_string);
        assert_eq!(got(with(None, None)).as_deref(), Some("work"));
        assert_eq!(got(with(None, Some("here"))).as_deref(), Some("here"));
        assert_eq!(got(with(None, Some("home"))).as_deref(), Some("home"));
        assert_eq!(got(with(None, Some("gone"))).as_deref(), Some("work"));
        assert_eq!(
            got(with(Some("here"), Some("home"))).as_deref(),
            Some("here")
        );
        assert_eq!(
            got(with(Some("shared"), Some("home"))).as_deref(),
            Some("home")
        );
    }

    #[test]
    fn text_round_trips_and_ignores_unknown_lines() {
        let s = Settings {
            alerts_line_closed: false,
            overdue_folded: false,
            default_list: Some("abc-1".into()),
            last_list: Some("l2".into()),
            folded: [("abc-1", "Back yard = shed"), ("l2", "Attic")]
                .map(|(l, s)| (l.to_string(), s.to_string()))
                .into(),
        };
        assert_eq!(Settings::from_text(&s.to_text()), s);
        assert_eq!(
            Settings::from_text("future=1\ndefault_list=\n"),
            Settings::default()
        );
    }
}
