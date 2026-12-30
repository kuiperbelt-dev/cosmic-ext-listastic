//! Turning quick-add text into the reminders it saves and the lists they go to. The window and the
//! command line (`--add`, used by Sextant) both go through here, so they file a line the same way.

use chrono::NaiveDateTime;

use crate::model::Task;
use crate::quick::{self, QuickAdd};
use crate::settings::Settings;
use crate::store::{Result, StoreError, TaskList, TaskStore};

/// One reminder quick add is about to save.
pub struct Planned<'a> {
    pub q: QuickAdd,
    /// The list it goes to: the typed `#list` when one matches, else the open list, else the default list.
    /// A `#word` that names no writable list stays in the title.
    pub list: Option<&'a TaskList>,
}

/// The list a reminder with no `#list` goes to: `open`, the list on screen, when it can be written, else the
/// default list.
pub fn target<'a>(
    lists: &'a [TaskList],
    settings: &Settings,
    open: Option<&str>,
) -> Option<&'a TaskList> {
    open.and_then(|id| lists.iter().find(|l| l.id == id && l.caps.writable))
        .or_else(|| settings.default_for(lists))
}

/// What `text` would save, one entry per reminder.
pub fn plan<'a>(
    text: &str,
    now: NaiveDateTime,
    lists: &'a [TaskList],
    settings: &Settings,
    open: Option<&str>,
) -> Vec<Planned<'a>> {
    plan_plain(text, &[], now, lists, settings, open)
}

/// `plan` with the phrases of `quick::parse_plain`.
pub fn plan_plain<'a>(
    text: &str,
    plain: &[String],
    now: NaiveDateTime,
    lists: &'a [TaskList],
    settings: &Settings,
    open: Option<&str>,
) -> Vec<Planned<'a>> {
    let writable: Vec<&TaskList> = lists.iter().filter(|l| l.caps.writable).collect();
    let names: Vec<String> = writable.iter().map(|l| l.name.clone()).collect();
    quick::parse_batch_plain(text, now, plain)
        .into_iter()
        .map(|mut q| {
            let typed = q
                .list
                .as_deref()
                .and_then(|typed| quick::match_lists(typed, &names).first().copied());
            let list = match typed {
                Some(i) => Some(writable[i]),
                None => {
                    if q.list.is_some() {
                        q.list_word_back();
                    }
                    target(lists, settings, open)
                }
            };
            Planned { q, list }
        })
        .collect()
}

/// The reminder and its subtasks, filed in `list`. A typed time notifies.
pub fn reminders(q: &QuickAdd, list: &str) -> Vec<Task> {
    let mut t = Task::new(&q.title);
    t.list = list.to_string();
    t.set_due(q.due);
    t.repeat = q.repeat.clone();
    t.priority = q.priority;
    t.flagged = q.flagged;
    t.notes = q.notes.clone();
    let mut out = vec![t];
    for (i, s) in q.subtasks.iter().enumerate() {
        let mut sub = Task::new(s);
        sub.list = list.to_string();
        sub.parent = Some(out[0].uid.clone());
        sub.order = Some(i as i64);
        out.push(sub);
    }
    out
}

/// What `add` saved.
pub struct Added {
    pub task: Task,
    pub list: String,
}

/// Files every reminder in `text` into its list. Nothing is saved when the text is empty, a reminder has no
/// title or there is no list to save to.
pub fn add(
    store: &mut dyn TaskStore,
    text: &str,
    now: NaiveDateTime,
    settings: &Settings,
) -> Result<Vec<Added>> {
    let lists = store.lists();
    let planned = plan(text, now, &lists, settings, None);
    if planned.is_empty() || planned.iter().any(|p| p.q.title.is_empty()) {
        return Err(StoreError("nothing to add".into()));
    }
    let mut made = Vec::new();
    for p in &planned {
        let list = p
            .list
            .ok_or_else(|| StoreError("there is no list to save to".into()))?;
        let all = reminders(&p.q, &list.id);
        made.push((all, list.name.clone()));
    }
    let mut out = Vec::new();
    for (all, list) in made {
        for t in &all {
            store.save(t)?;
        }
        out.push(Added {
            task: all.into_iter().next().expect("a reminder"),
            list,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Caps, LOCAL_ACCOUNT};
    use chrono::NaiveDate;

    fn list(id: &str, name: &str, caps: Caps) -> TaskList {
        TaskList {
            id: id.into(),
            name: name.into(),
            color: None,
            account: LOCAL_ACCOUNT.into(),
            caps,
            sections: Vec::new(),
        }
    }

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 21)
            .unwrap()
            .and_hms_opt(8, 0, 0)
            .unwrap()
    }

    fn lists() -> Vec<TaskList> {
        vec![
            list("l1", "Home", Caps::FULL),
            list("l2", "Work", Caps::FULL),
            list("l3", "Shared", Caps::FULL.read_only()),
        ]
    }

    #[test]
    fn a_typed_list_overrides_the_default_and_an_unknown_word_stays_in_the_title() {
        let mut lists = lists();
        // A whole name goes before a longer one that starts with it.
        lists.insert(0, list("l0", "Homework", Caps::FULL));
        let s = Settings {
            default_list: Some("l2".into()),
            ..Settings::default()
        };
        let p = plan("call mom #home", now(), &lists, &s, None);
        assert_eq!(p[0].list.map(|l| l.id.as_str()), Some("l1"));
        assert_eq!(p[0].q.title, "call mom");
        // A read-only list cannot be typed as a target either.
        for text in ["Order part #4471 today", "call mom #shared"] {
            let p = plan(text, now(), &lists, &s, None);
            assert_eq!(p[0].list.map(|l| l.id.as_str()), Some("l2"));
            assert_eq!(p[0].q.title, text.trim_end_matches(" today"));
        }
    }

    #[test]
    fn a_pasted_list_plans_one_reminder_per_line() {
        let lists = lists();
        let p = plan("a\nb #work\nc", now(), &lists, &Settings::default(), None);
        let got: Vec<_> = p.iter().map(|p| p.list.map(|l| l.id.as_str())).collect();
        assert_eq!(got, [Some("l1"), Some("l2"), Some("l1")]);
    }

    #[test]
    fn an_open_list_that_cannot_be_written_or_is_gone_leaves_the_default_list() {
        let lists = lists();
        let s = Settings {
            default_list: Some("l2".into()),
            ..Settings::default()
        };
        for open in ["l3", "gone"] {
            let p = plan("buy milk", now(), &lists, &s, Some(open));
            assert_eq!(p[0].list.map(|l| l.id.as_str()), Some("l2"), "{open}");
        }
    }

    fn store() -> crate::store::MemoryStore {
        let mut s = crate::store::MemoryStore::new();
        s.add_list("Home", None, LOCAL_ACCOUNT, Caps::FULL);
        s.add_list("Work", None, LOCAL_ACCOUNT, Caps::FULL);
        s
    }

    #[test]
    fn add_saves_into_the_default_list_with_its_subtasks() {
        let mut s = store();
        let work = s.lists()[1].id.clone();
        let set = Settings {
            default_list: Some(work.clone()),
            ..Settings::default()
        };
        let added = add(&mut s, "Trip friday\n- tickets", now(), &set).unwrap();
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].list, "Work");
        let saved = s.tasks(&work).unwrap();
        assert_eq!(saved.len(), 2);
        assert!(saved.iter().any(|t| t.title == "Trip" && t.due.is_some()));
        let sub = saved.iter().find(|t| t.title == "tickets").unwrap();
        assert_eq!(sub.parent.as_ref(), Some(&added[0].task.uid));
        assert!(s.tasks(&s.lists()[0].id).unwrap().is_empty());
    }

    #[test]
    fn add_saves_nothing_when_any_line_is_wrong() {
        let mut s = store();
        for text in ["", "ok one\ntomorrow", "   "] {
            assert!(
                add(&mut s, text, now(), &Settings::default()).is_err(),
                "{text:?}"
            );
        }
        assert!(s.all_tasks().is_empty());
        let mut none = crate::store::MemoryStore::new();
        assert!(add(&mut none, "x", now(), &Settings::default()).is_err());
    }
}
