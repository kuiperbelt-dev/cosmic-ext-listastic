//! What the app remembers: which list quick add saves to and which sections are folded.

use std::collections::{BTreeMap, BTreeSet};

use crate::series::title_key;
use crate::store::{LOCAL_ACCOUNT, TaskList};

/// After this many unanswered questions, whether a task repeats is no longer asked for its title and list.
const IGNORED_ENOUGH: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The id of the list quick add (and Sextant) saves to when no `#list` is typed.
    pub default_list: Option<String>,
    /// The id of the list the last new reminder went to, used while none is chosen.
    pub last_list: Option<String>,
    /// Folded sections, as (list id, section name).
    pub folded: BTreeSet<(String, String)>,
    /// The ids of the lists in the order they were dragged into. Lists that are not in it come after them.
    pub list_order: Vec<String>,
    /// Today's overdue reminders are folded away.
    pub overdue_folded: bool,
    /// The line asking for the alert service was closed.
    pub alerts_line_closed: bool,
    /// How often the question whether a task repeats went unanswered, by (list id, title as compared).
    pub repeat_ignored: BTreeMap<(String, String), u8>,
    /// The cloud account the kept fields are synced with. Its sign-in is in the keyring.
    pub sync: Option<SyncAccount>,
}

/// Which account on which service: nothing secret.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncAccount {
    /// `google-drive` or `webdav`.
    pub service: String,
    /// The server folder and user name of a WebDAV account; empty otherwise.
    pub url: String,
    pub user: String,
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
            if let Some(v) = line.strip_prefix("list_order=") {
                s.list_order = v.split('\t').map(str::to_string).collect();
            }
            if line.trim() == "overdue_folded=1" {
                s.overdue_folded = true;
            }
            if line.trim() == "alerts_line_closed=1" {
                s.alerts_line_closed = true;
            }
            if let Some((count, rest)) = line
                .strip_prefix("repeat_ignored=")
                .and_then(|v| v.split_once('\t'))
                && let (Ok(count), Some((list, title))) = (count.parse(), rest.split_once('\t'))
            {
                s.repeat_ignored
                    .insert((list.to_string(), title.to_string()), count);
            }
            if let Some(v) = line.strip_prefix("sync_service=") {
                s.sync.get_or_insert_default().service = v.trim().to_string();
            }
            if let Some(v) = line.strip_prefix("sync_url=") {
                s.sync.get_or_insert_default().url = v.to_string();
            }
            if let Some(v) = line.strip_prefix("sync_user=") {
                s.sync.get_or_insert_default().user = v.to_string();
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
        if !self.list_order.is_empty() {
            out.push_str(&format!("list_order={}\n", self.list_order.join("\t")));
        }
        if self.overdue_folded {
            out.push_str("overdue_folded=1\n");
        }
        if self.alerts_line_closed {
            out.push_str("alerts_line_closed=1\n");
        }
        for ((list, title), count) in &self.repeat_ignored {
            out.push_str(&format!("repeat_ignored={count}\t{list}\t{title}\n"));
        }
        if let Some(a) = &self.sync {
            out.push_str(&format!("sync_service={}\n", a.service));
            out.push_str(&format!("sync_url={}\nsync_user={}\n", a.url, a.user));
        }
        out
    }

    /// Whether to ask if the task of this title in this list repeats.
    pub fn asks_repeat(&self, list: &str, title: &str) -> bool {
        let key = (list.to_string(), title_key(title));
        self.repeat_ignored.get(&key).copied().unwrap_or(0) < IGNORED_ENOUGH
    }

    pub fn repeat_question_ignored(&mut self, list: &str, title: &str) {
        let key = (list.to_string(), title_key(title));
        let count = self.repeat_ignored.entry(key).or_default();
        *count = count.saturating_add(1);
    }

    pub fn repeat_question_answered(&mut self, list: &str, title: &str) {
        self.repeat_ignored
            .remove(&(list.to_string(), title_key(title)));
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
            repeat_ignored: [(("l2".to_string(), "feed = cat".to_string()), 2)].into(),
            list_order: vec!["l2".into(), "abc-1".into()],
            default_list: Some("abc-1".into()),
            last_list: Some("l2".into()),
            folded: [("abc-1", "Back yard = shed"), ("l2", "Attic")]
                .map(|(l, s)| (l.to_string(), s.to_string()))
                .into(),
            sync: Some(SyncAccount {
                service: "webdav".into(),
                url: "https://cloud.example.test/dav/Lists =1".into(),
                user: "river q".into(),
            }),
        };
        assert_eq!(Settings::from_text(&s.to_text()), s);
        assert_eq!(
            Settings::from_text("future=1\ndefault_list=\n"),
            Settings::default()
        );
    }
}
