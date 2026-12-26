//! Moving the lists of the old file store into another store (Evolution Data Server's "On this computer").
//!
//! Nothing is removed from the old store. The move can be repeated after a failure: `Progress` records which
//! new list each old list became, so a second run fills the same lists (saving a task twice replaces it) and
//! never makes a second copy of a list. A run succeeds only when every old reminder is read back from the new
//! store; until then the old store is the one to trust.

use std::collections::BTreeMap;

use crate::model::Task;
use crate::store::{ListId, Result, StoreError, TaskStore};

/// How far a move got. Kept next to the old files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// New list id by old list id.
    pub map: BTreeMap<ListId, ListId>,
    /// Every reminder was read back from the new store.
    pub complete: bool,
    /// The person said not to ask again.
    pub declined: bool,
}

impl Progress {
    pub fn from_text(text: &str) -> Progress {
        let mut p = Progress::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("list", v)) => {
                    if let Some((old, new)) = v.split_once(' ') {
                        p.map.insert(old.to_string(), new.to_string());
                    }
                }
                Some(("complete", "true")) => p.complete = true,
                Some(("declined", "true")) => p.declined = true,
                _ => {}
            }
        }
        p
    }

    pub fn to_text(&self) -> String {
        let mut t = String::new();
        for (old, new) in &self.map {
            t.push_str(&format!("list={old} {new}\n"));
        }
        t.push_str(&format!("complete={}\n", self.complete));
        t.push_str(&format!("declined={}\n", self.declined));
        t
    }
}

/// What a finished move did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub lists: usize,
    pub tasks: usize,
}

/// How much there is to offer: the old lists and reminders, or `None` when there is nothing worth moving
/// (no reminder and at most one list) or the question is settled.
pub fn offer(old: &dyn TaskStore, progress: &Progress) -> Option<Moved> {
    if progress.complete || progress.declined {
        return None;
    }
    let lists = old.lists();
    let tasks: usize = lists
        .iter()
        .map(|l| old.tasks(&l.id).map(|t| t.len()).unwrap_or(0))
        .sum();
    (tasks > 0 || lists.len() > 1).then_some(Moved {
        lists: lists.len(),
        tasks,
    })
}

fn same(a: &Task, b: &Task) -> bool {
    a.uid == b.uid
        && a.title == b.title
        && a.notes == b.notes
        && a.done == b.done
        && a.due == b.due
        && a.parent == b.parent
        && a.section == b.section
}

/// Copies every list and reminder of `old` into `new`, then reads them back. `persist` is called each time
/// `progress` changed, so a crash keeps what was learned.
pub fn run(
    old: &dyn TaskStore,
    new: &mut dyn TaskStore,
    progress: &mut Progress,
    persist: &mut dyn FnMut(&Progress) -> Result<()>,
) -> Result<Moved> {
    let mut moved = Moved { lists: 0, tasks: 0 };
    let mut sent: Vec<(ListId, Vec<Task>)> = Vec::new();
    for l in old.lists() {
        let target = match progress.map.get(&l.id) {
            Some(t) => t.clone(),
            None => {
                let t = new.create_list(&l.name, l.color.as_deref())?;
                progress.map.insert(l.id.clone(), t.clone());
                persist(progress)?;
                t
            }
        };
        new.set_list_sections(&target, &l.sections)?;
        let mut tasks = old.tasks(&l.id)?;
        for t in &mut tasks {
            t.list = target.clone();
            new.save(t)?;
        }
        moved.lists += 1;
        moved.tasks += tasks.len();
        sent.push((target, tasks));
    }
    for (target, tasks) in &sent {
        let back = new.tasks(target)?;
        let missing = tasks
            .iter()
            .filter(|t| !back.iter().any(|b| same(t, b)))
            .count();
        if missing > 0 {
            return Err(StoreError(format!(
                "{missing} reminders were not found after the move"
            )));
        }
    }
    progress.complete = true;
    persist(progress)?;
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Due;
    use crate::store::{Caps, MemoryStore};
    use chrono::NaiveDate;

    fn old_store() -> MemoryStore {
        let mut s = MemoryStore::new();
        let home = s.add_list("Home", Some("#112233"), "On this computer", Caps::FULL);
        let work = s.add_list("Work", None, "On this computer", Caps::FULL);
        s.set_list_sections(&home, &["Garage".to_string(), "Yard".to_string()])
            .unwrap();
        let mut a = Task::new("Regrout the shower");
        a.list = home.clone();
        a.notes = "grey grout".into();
        a.due = Some(Due::Date(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()));
        a.section = Some("Garage".into());
        let mut sub = Task::new("Buy grout");
        sub.list = home.clone();
        sub.parent = Some(a.uid.clone());
        let mut done = Task::new("Pay rent");
        done.list = work.clone();
        done.done = true;
        for t in [&a, &sub, &done] {
            s.save(t).unwrap();
        }
        s
    }

    /// Fails the nth save and every save after it until `heal` is set.
    struct Flaky {
        inner: MemoryStore,
        saves: usize,
        fail_from: usize,
        drop_titles: Vec<String>,
    }

    impl TaskStore for Flaky {
        fn lists(&self) -> Vec<crate::store::TaskList> {
            self.inner.lists()
        }
        fn tasks(&self, l: &str) -> Result<Vec<Task>> {
            self.inner.tasks(l)
        }
        fn save(&mut self, t: &Task) -> Result<()> {
            self.saves += 1;
            if self.saves >= self.fail_from {
                return Err(StoreError("disk full".into()));
            }
            if self.drop_titles.contains(&t.title) {
                return Ok(());
            }
            self.inner.save(t)
        }
        fn delete(&mut self, t: &Task) -> Result<()> {
            self.inner.delete(t)
        }
        fn create_list(&mut self, n: &str, c: Option<&str>) -> Result<ListId> {
            self.inner.create_list(n, c)
        }
        fn rename_list(&mut self, l: &str, n: &str) -> Result<()> {
            self.inner.rename_list(l, n)
        }
        fn set_list_color(&mut self, l: &str, c: Option<&str>) -> Result<()> {
            self.inner.set_list_color(l, c)
        }
        fn delete_list(&mut self, l: &str) -> Result<()> {
            self.inner.delete_list(l)
        }
        fn set_list_sections(&mut self, l: &str, s: &[String]) -> Result<()> {
            self.inner.set_list_sections(l, s)
        }
    }

    fn flaky(fail_from: usize) -> Flaky {
        Flaky {
            inner: MemoryStore::new(),
            saves: 0,
            fail_from,
            drop_titles: Vec::new(),
        }
    }

    fn titles(s: &dyn TaskStore, list_name: &str) -> Vec<String> {
        let l = s.lists().into_iter().find(|l| l.name == list_name).unwrap();
        let mut v: Vec<String> = s
            .tasks(&l.id)
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        v.sort();
        v
    }

    #[test]
    fn every_list_and_reminder_arrives_with_its_fields_and_the_old_store_is_untouched() {
        let old = old_store();
        let before = (old.lists(), old.all_tasks());
        let mut new = MemoryStore::new();
        let mut p = Progress::default();
        let moved = run(&old, &mut new, &mut p, &mut |_| Ok(())).unwrap();
        assert_eq!(moved, Moved { lists: 2, tasks: 3 });
        assert!(p.complete);
        let home = new.lists().into_iter().find(|l| l.name == "Home").unwrap();
        assert_eq!(home.color.as_deref(), Some("#112233"));
        assert_eq!(home.sections, ["Garage", "Yard"]);
        assert_eq!(titles(&new, "Home"), ["Buy grout", "Regrout the shower"]);
        assert_eq!(titles(&new, "Work"), ["Pay rent"]);
        let t = new
            .tasks(&home.id)
            .unwrap()
            .into_iter()
            .find(|t| t.title == "Regrout the shower")
            .unwrap();
        assert_eq!(t.notes, "grey grout");
        assert_eq!(t.section.as_deref(), Some("Garage"));
        assert_eq!(t.list, home.id, "the reminder belongs to the new list");
        let sub = new
            .tasks(&home.id)
            .unwrap()
            .into_iter()
            .find(|t| t.title == "Buy grout")
            .unwrap();
        assert_eq!(sub.parent.as_deref(), Some(t.uid.as_str()));
        assert_eq!((old.lists(), old.all_tasks()), before);
    }

    #[test]
    fn a_move_that_fails_midway_is_not_complete_and_a_second_run_makes_no_duplicates() {
        let old = old_store();
        let mut new = flaky(3); // the third save fails
        let mut p = Progress::default();
        let mut persisted = Vec::new();
        let r = run(&old, &mut new, &mut p, &mut |p| {
            persisted.push(p.clone());
            Ok(())
        });
        assert!(r.is_err());
        assert!(!p.complete);
        assert!(!persisted.is_empty() && !persisted.last().unwrap().complete);
        // The disk recovers; the run resumes from what was recorded.
        new.fail_from = usize::MAX;
        let mut p = persisted.pop().unwrap();
        run(&old, &mut new, &mut p, &mut |_| Ok(())).unwrap();
        assert_eq!(new.lists().len(), 2, "no second copy of a list");
        assert_eq!(titles(&new, "Home"), ["Buy grout", "Regrout the shower"]);
        assert_eq!(titles(&new, "Work"), ["Pay rent"]);
        assert!(p.complete);
    }

    #[test]
    fn a_store_that_accepts_a_save_and_loses_it_is_caught_by_the_read_back() {
        let old = old_store();
        let mut new = flaky(usize::MAX);
        new.drop_titles = vec!["Pay rent".into()];
        let mut p = Progress::default();
        let r = run(&old, &mut new, &mut p, &mut |_| Ok(()));
        assert!(r.unwrap_err().0.contains("1 reminders"));
        assert!(!p.complete);
    }

    #[test]
    fn the_offer_exists_only_while_there_is_something_to_move_and_nothing_decided() {
        let old = old_store();
        let none = Progress::default();
        assert_eq!(offer(&old, &none), Some(Moved { lists: 2, tasks: 3 }));
        for p in [
            Progress {
                complete: true,
                ..Progress::default()
            },
            Progress {
                declined: true,
                ..Progress::default()
            },
        ] {
            assert_eq!(offer(&old, &p), None);
        }
        let mut empty = MemoryStore::new();
        empty.add_list("Reminders", None, "On this computer", Caps::FULL);
        assert_eq!(
            offer(&empty, &none),
            None,
            "one empty list is not worth asking about"
        );
        empty.add_list("Other", None, "On this computer", Caps::FULL);
        assert!(offer(&empty, &none).is_some(), "a second list is kept");
    }

    #[test]
    fn progress_round_trips() {
        let mut p = Progress::default();
        p.map.insert("a b".replace(' ', "_"), "x-1".into());
        p.complete = true;
        assert_eq!(Progress::from_text(&p.to_text()), p);
    }
}
