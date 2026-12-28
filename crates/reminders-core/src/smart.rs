//! Smart lists and the grouping of rows: which tasks a view shows, in which sections and order.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

use crate::model::Task;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SmartList {
    Today,
    Scheduled,
    All,
    Flagged,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SectionKey {
    Overdue,
    /// Due today with no time of day.
    AnyTime,
    Morning,
    Afternoon,
    Tonight,
    Day(NaiveDate),
    /// Rows with no section in a list, or the single group of a view that has none.
    Plain,
    Named(String),
}

/// One row: the index into the task slice given, and how deeply it is nested under a parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub index: usize,
    pub depth: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub key: SectionKey,
    pub rows: Vec<Row>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub today: usize,
    pub scheduled: usize,
    pub all: usize,
    pub flagged: usize,
}

pub fn matches(list: SmartList, t: &Task, now: NaiveDateTime) -> bool {
    match list {
        SmartList::Completed => t.done,
        _ if !t.is_open() => false,
        SmartList::All => true,
        SmartList::Flagged => t.flagged,
        SmartList::Scheduled => t.due.is_some(),
        SmartList::Today => t.due.is_some_and(|d| d.date() <= now.date()),
    }
}

pub fn counts(tasks: &[Task], now: NaiveDateTime) -> Counts {
    let n = |l| tasks.iter().filter(|t| matches(l, t, now)).count();
    Counts {
        today: n(SmartList::Today),
        scheduled: n(SmartList::Scheduled),
        all: n(SmartList::All),
        flagged: n(SmartList::Flagged),
    }
}

fn title_key(t: &Task) -> String {
    t.title.to_lowercase()
}

/// Manual order first, then due, then title.
pub(crate) fn by_default(a: &Task, b: &Task) -> Ordering {
    let key = |t: &Task| {
        (
            t.order.unwrap_or(i64::MAX),
            t.due.map(|d| d.sort_key()),
            title_key(t),
        )
    };
    let (ka, kb) = (key(a), key(b));
    ka.0.cmp(&kb.0)
        // `None` due sorts last.
        .then_with(|| match (ka.1, kb.1) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        })
        .then_with(|| ka.2.cmp(&kb.2))
}

fn by_due(a: &Task, b: &Task) -> Ordering {
    let key = |t: &Task| t.due.map(|d| d.sort_key());
    match (key(a), key(b)) {
        (Some(x), Some(y)) => x.cmp(&y).then_with(|| by_default(a, b)),
        _ => by_default(a, b),
    }
}

/// Orders `members` and puts each child under its parent when the parent is also a member.
/// A parent with `collapsed` hides its descendants. Parent loops end up as top-level rows.
fn nest(tasks: &[Task], mut members: Vec<usize>, cmp: fn(&Task, &Task) -> Ordering) -> Vec<Row> {
    members.sort_by(|&a, &b| cmp(&tasks[a], &tasks[b]).then(a.cmp(&b)));
    let by_uid: HashMap<&str, usize> = members
        .iter()
        .map(|&i| (tasks[i].uid.as_str(), i))
        .collect();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut roots = Vec::new();
    for &i in &members {
        match tasks[i].parent.as_deref().and_then(|p| by_uid.get(p)) {
            Some(&p) if p != i => children.entry(p).or_default().push(i),
            _ => roots.push(i),
        }
    }
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    fn walk(
        i: usize,
        depth: usize,
        tasks: &[Task],
        children: &HashMap<usize, Vec<usize>>,
        seen: &mut HashSet<usize>,
        rows: &mut Vec<Row>,
    ) {
        if !seen.insert(i) {
            return;
        }
        rows.push(Row { index: i, depth });
        let hidden = tasks[i].collapsed;
        for &c in children.get(&i).into_iter().flatten() {
            if hidden {
                hide(c, children, seen);
            } else {
                walk(c, depth + 1, tasks, children, seen, rows);
            }
        }
    }
    fn hide(i: usize, children: &HashMap<usize, Vec<usize>>, seen: &mut HashSet<usize>) {
        if seen.insert(i) {
            for &c in children.get(&i).into_iter().flatten() {
                hide(c, children, seen);
            }
        }
    }
    for r in roots {
        walk(r, 0, tasks, &children, &mut seen, &mut rows);
    }
    // Members in a parent loop have no root; show each once at the top.
    for &i in &members {
        if !seen.contains(&i) {
            walk(i, 0, tasks, &children, &mut seen, &mut rows);
        }
    }
    rows
}

fn today_key(t: &Task, now: NaiveDateTime) -> SectionKey {
    let due = t.due.expect("a Today task has a due");
    if due.is_overdue(now) {
        return SectionKey::Overdue;
    }
    match due.time() {
        None => SectionKey::AnyTime,
        Some(tm) if tm < NaiveTime::from_hms_opt(12, 0, 0).unwrap() => SectionKey::Morning,
        Some(tm) if tm < NaiveTime::from_hms_opt(18, 0, 0).unwrap() => SectionKey::Afternoon,
        Some(_) => SectionKey::Tonight,
    }
}

/// The sections of a smart list. `tasks` is every task; row indexes refer to it.
pub fn smart_sections(list: SmartList, tasks: &[Task], now: NaiveDateTime) -> Vec<Section> {
    let ids: Vec<usize> = (0..tasks.len())
        .filter(|&i| matches(list, &tasks[i], now))
        .collect();
    match list {
        SmartList::Today => {
            let order = [
                SectionKey::Overdue,
                SectionKey::AnyTime,
                SectionKey::Morning,
                SectionKey::Afternoon,
                SectionKey::Tonight,
            ];
            order
                .into_iter()
                .filter_map(|key| {
                    let members: Vec<usize> = ids
                        .iter()
                        .copied()
                        .filter(|&i| today_key(&tasks[i], now) == key)
                        .collect();
                    (!members.is_empty()).then(|| Section {
                        rows: nest(tasks, members, by_due),
                        key,
                    })
                })
                .collect()
        }
        SmartList::Scheduled => {
            let (late, ids): (Vec<usize>, Vec<usize>) = ids
                .into_iter()
                .partition(|&i| tasks[i].due.is_some_and(|d| d.is_overdue(now)));
            let mut days: Vec<NaiveDate> = ids
                .iter()
                .filter_map(|&i| tasks[i].due.map(|d| d.date()))
                .collect();
            days.sort();
            days.dedup();
            let overdue = Section {
                key: SectionKey::Overdue,
                rows: nest(tasks, late, by_due),
            };
            let by_day = days.into_iter().map(|day| Section {
                key: SectionKey::Day(day),
                rows: nest(
                    tasks,
                    ids.iter()
                        .copied()
                        .filter(|&i| tasks[i].due.map(|d| d.date()) == Some(day))
                        .collect(),
                    by_due,
                ),
            });
            std::iter::once(overdue).chain(by_day).collect()
        }
        SmartList::Completed => {
            let mut v = ids;
            v.sort_by_key(|&i| std::cmp::Reverse(tasks[i].completed));
            vec![Section {
                key: SectionKey::Plain,
                rows: v.into_iter().map(|index| Row { index, depth: 0 }).collect(),
            }]
        }
        SmartList::All | SmartList::Flagged => {
            vec![Section {
                key: SectionKey::Plain,
                rows: nest(tasks, ids, by_default),
            }]
        }
    }
    .into_iter()
    .filter(|s| !s.rows.is_empty())
    .collect()
}

/// The sections of one list: rows with no section first, then the named sections in `order` (empty ones
/// included), then any other named section A to Z.
/// A subtask belongs to its parent's section. Completed tasks are left out unless `show_completed`; cancelled ones always.
pub fn list_sections(
    tasks: &[Task],
    list: &str,
    show_completed: bool,
    order: &[String],
) -> Vec<Section> {
    let ids: Vec<usize> = (0..tasks.len())
        .filter(|&i| {
            tasks[i].list == list && (tasks[i].is_open() || (show_completed && tasks[i].done))
        })
        .collect();
    let by_uid: HashMap<&str, usize> = ids.iter().map(|&i| (tasks[i].uid.as_str(), i)).collect();
    // Follows parents to the top, with a step limit so a loop cannot hang.
    let section_of = |mut i: usize| -> Option<String> {
        for _ in 0..32 {
            match tasks[i].parent.as_deref().and_then(|p| by_uid.get(p)) {
                Some(&p) if p != i => i = p,
                _ => break,
            }
        }
        tasks[i].section.clone()
    };
    let mut groups: Vec<(Option<String>, Vec<usize>)> = Vec::new();
    for &i in &ids {
        let s = section_of(i);
        match groups.iter_mut().find(|(k, _)| *k == s) {
            Some((_, v)) => v.push(i),
            None => groups.push((s, vec![i])),
        }
    }
    for name in order {
        if !groups.iter().any(|(k, _)| k.as_ref() == Some(name)) {
            groups.push((Some(name.clone()), Vec::new()));
        }
    }
    groups.sort_by_key(|(k, _)| match k {
        None => (0, 0, String::new()),
        Some(n) => match order.iter().position(|o| o == n) {
            Some(p) => (1, p, String::new()),
            None => (2, 0, n.to_lowercase()),
        },
    });
    groups
        .into_iter()
        .map(|(k, members)| Section {
            key: k.map_or(SectionKey::Plain, SectionKey::Named),
            rows: nest(tasks, members, by_default),
        })
        .collect()
}

/// Open tasks in a list.
pub fn open_count(tasks: &[Task], list: &str) -> usize {
    tasks
        .iter()
        .filter(|t| t.list == list && t.is_open())
        .count()
}

/// Done and total subtasks of each task that has any, by its UID.
pub type Subtasks<'a> = HashMap<&'a str, (usize, usize)>;

pub fn subtasks(tasks: &[Task]) -> Subtasks<'_> {
    let mut all = Subtasks::new();
    for t in tasks {
        if let Some(parent) = t.parent.as_deref() {
            let (done, total) = all.entry(parent).or_default();
            *done += usize::from(t.done);
            *total += 1;
        }
    }
    all
}

/// Done and total subtasks of a task.
pub fn subtask_progress(tasks: &[Task], uid: &str) -> (usize, usize) {
    subtasks(tasks).get(uid).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Due;

    /// Monday 2026-12-21, 2 PM.
    fn now() -> NaiveDateTime {
        at(21, 14)
    }

    fn at(d: u32, h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, 0, 0)
            .unwrap()
    }

    fn task(uid: &str, due: Option<Due>) -> Task {
        let mut t = Task::new(uid);
        t.uid = uid.into();
        t.list = "l".into();
        t.due = due;
        t
    }

    fn dt(d: u32, h: u32) -> Option<Due> {
        Some(Due::DateTime(at(d, h)))
    }

    fn date(d: u32) -> Option<Due> {
        Some(Due::Date(NaiveDate::from_ymd_opt(2026, 12, d).unwrap()))
    }

    fn uids<'a>(tasks: &'a [Task], s: &Section) -> Vec<(&'a str, usize)> {
        s.rows
            .iter()
            .map(|r| (tasks[r.index].uid.as_str(), r.depth))
            .collect()
    }

    fn sample() -> Vec<Task> {
        let mut flagged = task("flag", None);
        flagged.flagged = true;
        let mut done = task("done", date(21));
        done.done = true;
        vec![
            task("overdue-day", date(20)),
            task("overdue-time", dt(21, 9)),
            task("today-date", date(21)),
            task("later-today", dt(21, 20)),
            task("tomorrow", dt(22, 9)),
            task("nodate", None),
            flagged,
            done,
        ]
    }

    #[test]
    fn matching() {
        let t = sample();
        let m = |l: SmartList| -> Vec<&str> {
            t.iter()
                .filter(|x| matches(l, x, now()))
                .map(|x| x.uid.as_str())
                .collect()
        };
        assert_eq!(
            m(SmartList::Today),
            vec!["overdue-day", "overdue-time", "today-date", "later-today"]
        );
        assert_eq!(
            m(SmartList::Scheduled),
            vec![
                "overdue-day",
                "overdue-time",
                "today-date",
                "later-today",
                "tomorrow"
            ]
        );
        assert_eq!(m(SmartList::All).len(), 7);
        assert_eq!(m(SmartList::Flagged), vec!["flag"]);
        assert_eq!(m(SmartList::Completed), vec!["done"]);
    }

    #[test]
    fn today_sections() {
        let mut t = sample();
        t.push(task("afternoon", dt(21, 15)));
        t.push(task("early", dt(21, 18)));
        t.push(task("morning-later", dt(21, 23)));
        let s = smart_sections(SmartList::Today, &t, now());
        let keys: Vec<_> = s.iter().map(|x| x.key.clone()).collect();
        assert_eq!(
            keys,
            vec![
                SectionKey::Overdue,
                SectionKey::AnyTime,
                SectionKey::Afternoon,
                SectionKey::Tonight
            ]
        );
        assert_eq!(
            uids(&t, &s[0]),
            vec![("overdue-day", 0), ("overdue-time", 0)]
        );
        assert_eq!(uids(&t, &s[1]), vec![("today-date", 0)]);
        assert_eq!(uids(&t, &s[2]), vec![("afternoon", 0)]);
        assert_eq!(
            uids(&t, &s[3]),
            vec![("early", 0), ("later-today", 0), ("morning-later", 0)]
        );
    }

    #[test]
    fn a_subtask_whose_parent_is_not_in_the_view_stands_alone() {
        let mut child = task("child", dt(21, 20));
        child.parent = Some("parent".into());
        let t = vec![child, task("parent", None)];
        let s = smart_sections(SmartList::Today, &t, now());
        assert_eq!(uids(&t, &s[0]), vec![("child", 0)]);
    }

    #[test]
    fn list_sections_order_and_inheritance() {
        let mut a = task("a", None);
        a.section = Some("Kitchen".into());
        let mut b = task("b", None);
        b.section = Some("bathroom".into());
        let mut b_kid = task("b-kid", None);
        b_kid.parent = Some("b".into());
        b_kid.section = Some("Kitchen".into());
        let plain = task("plain", None);
        let mut other = task("other", None);
        other.list = "elsewhere".into();
        let t = vec![a, b, b_kid, plain, other];
        let s = list_sections(&t, "l", false, &[]);
        let keys: Vec<_> = s.iter().map(|x| x.key.clone()).collect();
        assert_eq!(
            keys,
            vec![
                SectionKey::Plain,
                SectionKey::Named("bathroom".into()),
                SectionKey::Named("Kitchen".into())
            ]
        );
        assert_eq!(uids(&t, &s[1]), vec![("b", 0), ("b-kid", 1)]);
        assert_eq!(uids(&t, &s[2]), vec![("a", 0)]);
    }

    #[test]
    fn manual_order_beats_due_and_title() {
        let mut a = task("a", date(22));
        a.order = Some(2);
        let mut b = task("b", date(30));
        b.order = Some(1);
        let c = task("c", date(21));
        let t = vec![a, b, c];
        let s = list_sections(&t, "l", false, &[]);
        assert_eq!(uids(&t, &s[0]), vec![("b", 0), ("a", 0), ("c", 0)]);
    }
}
