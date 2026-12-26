//! What the app remembers: which list quick add saves to and which sections are folded.

use std::collections::BTreeSet;

use crate::store::TaskList;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The id of the list quick add (and Sextant) saves to when no `#list` is typed.
    pub default_list: Option<String>,
    /// Folded sections, as (list id, section name).
    pub folded: BTreeSet<(String, String)>,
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
        for (list, section) in &self.folded {
            out.push_str(&format!("folded={list}\t{section}\n"));
        }
        if self.alerts_line_closed {
            out.push_str("alerts_line_closed=1\n");
        }
        out
    }

    /// The list a reminder goes to when none is named: the chosen one while it exists and can be written,
    /// else the first writable list.
    pub fn default_for<'a>(&self, lists: &'a [TaskList]) -> Option<&'a TaskList> {
        self.default_list
            .as_deref()
            .and_then(|id| lists.iter().find(|l| l.id == id && l.caps.writable))
            .or_else(|| lists.iter().find(|l| l.caps.writable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Caps, LOCAL_ACCOUNT};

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
    fn text_round_trips_and_ignores_unknown_lines() {
        let s = Settings {
            alerts_line_closed: false,
            default_list: Some("abc-1".into()),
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
