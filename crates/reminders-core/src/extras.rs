//! The parts of a task its list cannot store, kept on this computer and keyed by the task's UID.
//!
//! `strip` splits a task in two: what the backend gets and what stays here. `apply` puts the kept parts
//! back on a task read from the backend. A kept due time is used only while the backend still has the same
//! due date, so a date changed by another program wins over a stale local time.
//!
//! The text form (`to_text`, `from_text`) is a few lines per task; values are percent-escaped. A followed
//! series (see `series`) is written as a task block under its entry's UID, using only keys that every
//! program of this file keeps, so one that does not know series writes it back unchanged:
//! `due` is the next date (`collapsed=1` when it has a time), `section` the title, `order` the anchor day
//! and `parent` the list.
//!
//! A file that has held an entry also holds its own random id, as the `section` of a block under the UID
//! `extras-file`, which no reminder has. A program that does not know it writes the block back unchanged. It
//! tells a file whose entries were taken out, which keeps the id, from one that was lost and written anew,
//! which has another one (see `shared`).
//!
//! More than one program keeps entries in the same file. A program reads it with `load` and changes it only
//! through `update`, which takes a lock, reads the file again and changes what it was asked to.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};

use crate::ical;
use crate::model::{Due, Priority, Task, new_uid};
use crate::repeat::Repeat;
use crate::series::{self, Series};
use crate::store::{Caps, replace_file};

/// The UID of the block that holds the file's id.
const ID_BLOCK: &str = "extras-file";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    /// The task was created by one of these programs, so a repeat set on it is its own.
    pub(crate) made: bool,
    pub(crate) due: Option<NaiveDateTime>,
    pub(crate) repeat: Option<String>,
    /// The day of the month the repeat returns to; set while a short month has moved the date off it.
    pub(crate) anchor: Option<u32>,
    pub(crate) priority: Option<Priority>,
    pub(crate) notify: Option<i32>,
    pub(crate) flagged: bool,
    pub(crate) section: Option<String>,
    pub(crate) order: Option<i64>,
    pub(crate) collapsed: bool,
    pub(crate) parent: Option<String>,
}

impl Kept {
    pub(crate) fn is_empty(&self) -> bool {
        *self == Kept::default()
    }

    /// The task block a followed series is written as.
    fn of_series(s: &Series) -> Kept {
        Kept {
            due: Some(match s.next {
                Due::Date(d) => d.and_time(NaiveTime::MIN),
                Due::DateTime(t) => t,
            }),
            repeat: Some(s.repeat.rrule().to_string()),
            notify: s.notify,
            section: Some(s.title.clone()),
            order: s.anchor_day.map(i64::from),
            collapsed: s.next.time().is_some(),
            parent: Some(s.list.clone()),
            ..Kept::default()
        }
    }

    fn into_series(self, id: &str) -> Option<Series> {
        let next = self.due?;
        Some(Series {
            id: id.to_string(),
            list: self.parent?,
            title: self.section.unwrap_or_default(),
            repeat: Repeat::from_rrule(&self.repeat?),
            next: if self.collapsed {
                Due::DateTime(next)
            } else {
                Due::Date(next.date())
            },
            notify: self.notify,
            anchor_day: self.order.and_then(|d| u32::try_from(d).ok()),
        })
    }
}

/// What tells one writing of the file from the next, for a program that shows what another one keeps in it.
/// The file is replaced on each write, so its time, size and number change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp(Option<(std::time::SystemTime, u64, u64)>);

impl Stamp {
    /// The stamp of the file at `path`; the default one while there is none.
    pub fn of(path: &Path) -> Stamp {
        use std::os::unix::fs::MetadataExt;
        Stamp(
            std::fs::metadata(path)
                .ok()
                .and_then(|m| Some((m.modified().ok()?, m.len(), m.ino()))),
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    pub(crate) tasks: BTreeMap<String, Kept>,
    /// Followed series by the UID of their entry.
    pub(crate) series: BTreeMap<String, Series>,
    /// Section names in display order, by list id.
    pub(crate) sections: BTreeMap<String, Vec<String>>,
    /// The file's own id; none before it has held an entry.
    pub(crate) id: Option<String>,
}

impl Extras {
    /// The task as the backend will store it; what the list cannot hold is remembered here. A new task
    /// goes through `strip_new` instead.
    ///
    /// In a list that stores no repeat, a repeat set on a task none of these programs made becomes a
    /// followed series, and saving a series' entry changes its series.
    pub fn strip(&mut self, task: &Task, caps: &Caps) -> Task {
        self.strip_on(task, caps, Local::now().date_naive(), &Local)
    }

    /// Like `strip`, for a task being created in this list: its repeat is its own.
    pub fn strip_new(&mut self, task: &Task, caps: &Caps) -> Task {
        if !caps.repeat && !series::is_entry(&task.uid) {
            self.tasks.entry(task.uid.clone()).or_default().made = true;
        }
        self.strip(task, caps)
    }

    /// Like `strip`, with the day it is and the zone the times are in.
    pub fn strip_on<Z: TimeZone>(
        &mut self,
        task: &Task,
        caps: &Caps,
        today: NaiveDate,
        here: &Z,
    ) -> Task {
        if series::is_entry(&task.uid) {
            if !caps.repeat {
                self.save_entry(task);
            }
            return task.clone();
        }
        // What is the task's own: what goes to the list and what is kept for it.
        let own = match &task.followed {
            Some(mark) if !caps.repeat => self.follow_time(task, mark, caps),
            _ => task.clone(),
        };
        let mut out = own.clone();
        out.followed = None;
        // An entry is no parent a list can name.
        if task.parent.as_deref().is_some_and(series::is_entry) {
            out.parent = None;
        }
        let made = self.made_here(&task.uid);
        let mut kept = Kept {
            made: self.tasks.get(&task.uid).is_some_and(|k| k.made)
                || self.repeats_itself(&task.uid),
            ..Kept::default()
        };
        if !caps.due_time {
            if let Some(Due::DateTime(t)) = own.due {
                kept.due = Some(t);
                out.due = Some(Due::Date(t.date()));
            } else {
                // A time kept for the date the task has was shown and is now cleared. One for another date
                // was not shown: the list here may not have its new date yet.
                let day = own.due.map(Due::date);
                kept.due = self.kept_time(&task.uid).filter(|t| Some(t.date()) != day);
            }
        }
        if !caps.repeat {
            // A finished task cannot move its own date on, so one with no repeat yet starts a series.
            let moves_itself = !task.done || self.repeats_itself(&task.uid);
            if made && moves_itself && task.followed.is_none() {
                kept.repeat = task.repeat.as_ref().map(|r| r.rrule().to_string());
                kept.anchor = kept
                    .repeat
                    .as_ref()
                    .and_then(|_| ical::anchor_day(&task.extra_props));
            } else {
                self.follow_repeat(task, today, here);
            }
            out.repeat = None;
        } else if task.followed.is_some() {
            out.repeat = None;
        }
        if !caps.priority && task.priority != Priority::None {
            kept.priority = Some(task.priority);
            out.priority = Priority::None;
        }
        if !caps.notify {
            kept.notify = own.notify;
            out.notify = None;
        }
        if !caps.props {
            kept.flagged = task.flagged;
            kept.section = task.section.clone();
            kept.order = task.order;
            kept.collapsed = task.collapsed;
            out.flagged = false;
            out.section = None;
            out.order = None;
            out.collapsed = false;
        }
        if !caps.subtasks {
            kept.parent = out.parent.take();
        }
        if kept.is_empty() {
            self.tasks.remove(&task.uid);
        } else {
            self.tasks.insert(task.uid.clone(), kept);
        }
        out
    }

    /// Like `strip`, for a person's change of the task they were shown as `was`. Only what they changed is
    /// written: a field that is the same in `was` and `task` keeps what is kept now, which another program may
    /// have written since (the due time goes with its date as one field). A time they never saw goes only
    /// with a date they choose that it is not for, and moves with the date of a task that repeats by itself.
    ///
    /// For undo, `was` is the task as the change left it and `task` the one to bring back.
    pub fn strip_change(&mut self, was: &Task, task: &Task, caps: &Caps) -> Task {
        if series::is_entry(&task.uid) {
            return self.strip(task, caps);
        }
        let before = self.tasks.get(&task.uid).cloned().unwrap_or_default();
        let mut task = Cow::Borrowed(task);
        // Or a repeat that another program ended since would start a series.
        if !caps.repeat && task.followed.is_none() && was.repeat == task.repeat {
            task.to_mut().repeat = before.repeat.as_deref().map(Repeat::from_rrule);
        }
        let out = self.strip(&task, caps);
        let mut kept = self.tasks.remove(&task.uid).unwrap_or_default();
        let time = |t: &Task| t.due.and_then(|d| d.time());
        if !caps.due_time {
            if was.due == task.due {
                kept.due = before.due;
            } else if time(&task).is_none() {
                let day = task.due.map(Due::date);
                kept.due = match (before.due, day) {
                    _ if time(was).is_some() => None,
                    (Some(t), Some(d)) if kept.repeat.is_some() => Some(d.and_time(t.time())),
                    (t, d) => t.filter(|t| Some(t.date()) == d),
                };
            }
        }
        // The list may have lost the mark of it from the task.
        if !caps.repeat && was.due == task.due && kept.repeat.is_some() {
            kept.anchor = before.anchor;
        }
        if !caps.priority && was.priority == task.priority {
            kept.priority = before.priority;
        }
        if !caps.notify && was.notify == task.notify {
            kept.notify = before.notify;
        }
        if !caps.props {
            if was.flagged == task.flagged {
                kept.flagged = before.flagged;
            }
            if was.section == task.section {
                kept.section = before.section;
            }
            if was.order == task.order {
                kept.order = before.order;
            }
            if was.collapsed == task.collapsed {
                kept.collapsed = before.collapsed;
            }
        }
        if !caps.subtasks && was.parent == task.parent {
            kept.parent = before.parent;
        }
        if !kept.is_empty() {
            self.tasks.insert(task.uid.clone(), kept);
        }
        out
    }

    /// Puts what is kept now on a task that has what was kept before: what its list cannot store is taken off
    /// first. A series' entry is left alone, and a copy of a series needs `show` again.
    pub fn reapply(&self, task: &mut Task, caps: &Caps) {
        if series::is_entry(&task.uid) {
            return;
        }
        if !caps.due_time
            && let Some(Due::DateTime(t)) = task.due
        {
            task.due = Some(Due::Date(t.date()));
        }
        if !caps.repeat {
            task.repeat = None;
            task.followed = None;
        }
        if !caps.priority {
            task.priority = Priority::None;
        }
        if !caps.notify {
            task.notify = None;
        }
        if !caps.props {
            task.flagged = false;
            task.section = None;
            task.order = None;
            task.collapsed = false;
        }
        if !caps.subtasks {
            task.parent = None;
        }
        self.apply(task, caps);
    }

    fn kept_time(&self, uid: &str) -> Option<NaiveDateTime> {
        self.tasks.get(uid).and_then(|k| k.due)
    }

    /// Puts back what was kept for a task read from a list with `caps`.
    pub fn apply(&self, task: &mut Task, caps: &Caps) {
        let Some(k) = self.tasks.get(&task.uid) else {
            return;
        };
        if !caps.due_time
            && let (Some(t), Some(Due::Date(d))) = (k.due, task.due)
            && t.date() == d
        {
            task.due = Some(Due::DateTime(t));
        }
        if !caps.repeat {
            task.repeat = k.repeat.as_deref().map(Repeat::from_rrule);
            // Only on the last day of a month, which is where a short month puts the date: a date another
            // program chose since is its own.
            if let Some(day) = k.anchor
                && let Some(date) = task.due.map(Due::date)
                && date.day() < day
                && date.succ_opt().is_some_and(|next| next.day() == 1)
            {
                ical::set_anchor_day(&mut task.extra_props, Some(day));
            }
        }
        if !caps.priority
            && let Some(p) = k.priority
        {
            task.priority = p;
        }
        if !caps.notify {
            task.notify = k.notify;
        }
        if !caps.props {
            task.flagged = k.flagged;
            task.section = k.section.clone();
            task.order = k.order;
            task.collapsed = k.collapsed;
        }
        if !caps.subtasks {
            task.parent = k.parent.clone();
        }
    }

    /// What the file at `path` keeps; nothing when there is no file.
    pub fn load(path: &Path) -> io::Result<Extras> {
        Ok(Extras::from_text(&read(path)?.unwrap_or_default()))
    }

    /// Applies `change` to what the file at `path` keeps now and returns the result. Other writers wait on
    /// the lock file beside it, which the system releases when its holder exits. The file is not created
    /// while there is nothing to keep.
    pub fn update(path: &Path, change: impl FnOnce(&mut Extras)) -> io::Result<Extras> {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let old = read(path)?;
        let mut all = Extras::from_text(old.as_deref().unwrap_or_default());
        change(&mut all);
        if all.id.is_none() && !all.holds_nothing() {
            all.id = Some(new_uid());
        }
        let text = all.to_text();
        if text != old.unwrap_or_default() {
            replace_file(path, &text)?;
        }
        Ok(all)
    }

    /// Whether the task's block says one of these programs created it.
    pub(crate) fn made(&self, uid: &str) -> bool {
        self.tasks.get(uid).is_some_and(|k| k.made)
    }

    /// Whether one of these programs made the task.
    fn made_here(&self, uid: &str) -> bool {
        self.tasks.get(uid).is_some_and(|k| k.made) || self.repeats_itself(uid)
    }

    /// Whether the task has a repeat of its own kept here, which makes it no copy of a series.
    pub(crate) fn repeats_itself(&self, uid: &str) -> bool {
        self.tasks.get(uid).is_some_and(|k| k.repeat.is_some())
    }

    /// Makes what is kept for the task, the series a repeat set on it made included, the same as in `before`.
    pub fn restore(&mut self, uid: &str, before: &Extras) {
        for id in [uid.to_string(), series::entry_id(uid)] {
            match before.series.get(&id) {
                Some(s) => self.series.insert(id, s.clone()),
                None => self.series.remove(&id),
            };
        }
        match before.tasks.get(uid) {
            Some(k) => self.tasks.insert(uid.to_string(), k.clone()),
            None => self.tasks.remove(uid),
        };
    }

    /// Puts back what was kept `before` a write of the task `uid` that failed, that of the series it follows included.
    pub fn put_back(&mut self, uid: &str, series: Option<&str>, before: &Extras) {
        for id in std::iter::once(uid).chain(series) {
            self.restore(id, before);
        }
    }

    /// Files what is kept for `from` under `to`, the UID its server gave the task, also as a parent.
    pub fn rename(&mut self, from: &str, to: &str) {
        if let Some(k) = self.tasks.remove(from) {
            self.tasks.insert(to.to_string(), k);
        }
        for k in self.tasks.values_mut() {
            if k.parent.as_deref() == Some(from) {
                k.parent = Some(to.to_string());
            }
        }
    }

    /// Drops what is kept for a task; for the entry of a followed series, ends the series.
    pub fn forget(&mut self, uid: &str) {
        self.tasks.remove(uid);
        self.series.remove(uid);
    }

    /// Whether anything is kept for the task.
    pub fn holds(&self, uid: &str) -> bool {
        self.tasks.contains_key(uid) || self.series.contains_key(uid)
    }

    fn holds_nothing(&self) -> bool {
        self.tasks.is_empty() && self.series.is_empty() && self.sections.is_empty()
    }

    pub fn sections(&self, list: &str) -> Vec<String> {
        self.sections.get(list).cloned().unwrap_or_default()
    }

    pub fn set_sections(&mut self, list: &str, sections: &[String]) {
        if sections.is_empty() {
            self.sections.remove(list);
        } else {
            self.sections.insert(list.to_string(), sections.to_vec());
        }
    }

    pub fn to_text(&self) -> String {
        let mut s = String::new();
        if let Some(id) = &self.id {
            s.push_str(&format!("task={ID_BLOCK}\nsection={}\n\n", esc(id)));
        }
        let mut blocks: BTreeMap<&str, Cow<'_, Kept>> = self
            .tasks
            .iter()
            .map(|(uid, k)| (uid.as_str(), Cow::Borrowed(k)))
            .collect();
        for (uid, series) in &self.series {
            blocks.insert(uid, Cow::Owned(Kept::of_series(series)));
        }
        for (uid, k) in blocks {
            s.push_str(&format!("task={}\n", esc(uid)));
            if let Some(t) = k.due {
                s.push_str(&format!("due={}\n", t.format("%Y%m%dT%H%M%S")));
            }
            if let Some(r) = &k.repeat {
                s.push_str(&format!("repeat={}\n", esc(r)));
            }
            if let Some(d) = k.anchor {
                s.push_str(&format!("anchor={d}\n"));
            }
            if let Some(p) = k.priority {
                s.push_str(&format!("priority={}\n", priority_name(p)));
            }
            if let Some(n) = k.notify {
                s.push_str(&format!("notify={n}\n"));
            }
            if k.flagged {
                s.push_str("flagged=1\n");
            }
            if let Some(v) = &k.section {
                s.push_str(&format!("section={}\n", esc(v)));
            }
            if let Some(o) = k.order {
                s.push_str(&format!("order={o}\n"));
            }
            if k.collapsed {
                s.push_str("collapsed=1\n");
            }
            if let Some(p) = &k.parent {
                s.push_str(&format!("parent={}\n", esc(p)));
            }
            if k.made {
                s.push_str("made=1\n");
            }
            s.push('\n');
        }
        for (list, names) in &self.sections {
            s.push_str(&format!("list={}\n", esc(list)));
            for n in names {
                s.push_str(&format!("section={}\n", esc(n)));
            }
            s.push('\n');
        }
        s
    }

    pub fn from_text(text: &str) -> Extras {
        let mut ex = Extras::default();
        let mut task: Option<(String, Kept)> = None;
        let mut list: Option<(String, Vec<String>)> = None;
        fn finish(
            ex: &mut Extras,
            task: &mut Option<(String, Kept)>,
            list: &mut Option<(String, Vec<String>)>,
        ) {
            if let Some((uid, k)) = task.take()
                && !k.is_empty()
            {
                if uid == ID_BLOCK {
                    ex.id = k.section;
                } else if series::is_entry(&uid) {
                    if let Some(s) = k.into_series(&uid) {
                        ex.series.insert(uid, s);
                    }
                } else {
                    ex.tasks.insert(uid, k);
                }
            }
            if let Some((id, names)) = list.take()
                && !names.is_empty()
            {
                ex.sections.insert(id, names);
            }
        }
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                finish(&mut ex, &mut task, &mut list);
                continue;
            };
            match key {
                "task" => {
                    finish(&mut ex, &mut task, &mut list);
                    task = Some((unesc(value), Kept::default()));
                }
                "list" => {
                    finish(&mut ex, &mut task, &mut list);
                    list = Some((unesc(value), Vec::new()));
                }
                "section" if list.is_some() => {
                    if let Some((_, names)) = list.as_mut() {
                        names.push(unesc(value));
                    }
                }
                _ => {
                    let Some((_, k)) = task.as_mut() else {
                        continue;
                    };
                    match key {
                        "due" => k.due = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok(),
                        "repeat" => k.repeat = Some(unesc(value)),
                        "anchor" => k.anchor = value.parse().ok(),
                        "priority" => k.priority = priority_from(value),
                        "notify" => k.notify = value.parse().ok(),
                        "flagged" => k.flagged = value == "1",
                        "section" => k.section = Some(unesc(value)),
                        "order" => k.order = value.parse().ok(),
                        "collapsed" => k.collapsed = value == "1",
                        "parent" => k.parent = Some(unesc(value)),
                        "made" => k.made = value == "1",
                        _ => {}
                    }
                }
            }
        }
        finish(&mut ex, &mut task, &mut list);
        ex
    }
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn priority_name(p: Priority) -> &'static str {
    match p {
        Priority::None => "none",
        Priority::Low => "low",
        Priority::Medium => "medium",
        Priority::High => "high",
    }
}

pub(crate) fn priority_from(s: &str) -> Option<Priority> {
    match s {
        "low" => Some(Priority::Low),
        "medium" => Some(Priority::Medium),
        "high" => Some(Priority::High),
        _ => None,
    }
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
}

pub(crate) fn unesc(s: &str) -> String {
    s.replace("%0A", "\n")
        .replace("%0D", "\r")
        .replace("%25", "%")
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::repeat::Freq;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("a real date")
    }

    fn at(d: u32, h: u32) -> NaiveDateTime {
        date(2027, 3, d).and_hms_opt(h, 30, 0).unwrap()
    }

    fn rich() -> Task {
        let mut t = Task::new("Pay rent");
        t.uid = "u1".into();
        t.due = Some(Due::DateTime(at(5, 9)));
        t.repeat = Some(Repeat::every(Freq::Weekly, 2));
        t.priority = Priority::High;
        t.notify = Some(15);
        t.flagged = true;
        t.section = Some("Bills".into());
        t.order = Some(3);
        t.collapsed = true;
        t.parent = Some("p1".into());
        t
    }

    #[test]
    fn a_date_only_list_gets_the_date_and_keeps_the_rest_here() {
        let mut ex = Extras::default();
        let sent = ex.strip_new(&rich(), &Caps::DATE_ONLY);
        assert_eq!(sent.due, Some(Due::Date(date(2027, 3, 5))));
        assert_eq!(sent.repeat, None);
        assert_eq!(sent.priority, Priority::None);
        assert_eq!(sent.notify, None);
        assert!(!sent.flagged && sent.section.is_none() && sent.order.is_none() && !sent.collapsed);
        assert_eq!(sent.parent, None);
        assert_eq!(sent.title, "Pay rent");
        // What the backend sends back is the stripped task; applying the kept parts restores the rest.
        let mut back = sent.clone();
        ex.apply(&mut back, &Caps::DATE_ONLY);
        assert_eq!(back, rich());
    }

    #[test]
    fn a_time_for_another_date_is_not_shown_and_only_the_person_takes_it_away() {
        let mut ex = Extras::default();
        let _ = ex.strip_new(&rich(), &Caps::DATE_ONLY);
        let mut moved = rich();
        moved.due = Some(Due::Date(date(2027, 3, 8)));
        ex.apply(&mut moved, &Caps::DATE_ONLY);
        assert_eq!(moved.due, Some(Due::Date(date(2027, 3, 8))));
        let mut gone = rich();
        gone.due = None;
        ex.apply(&mut gone, &Caps::DATE_ONLY);
        assert_eq!(gone.due, None);

        // The list still has an older date than the time is for, and the person changes something else.
        let dated = |d| {
            let mut t = rich();
            t.due = Some(Due::Date(date(2027, 3, d)));
            t
        };
        let shown = |ex: &Extras| {
            let mut t = dated(5);
            ex.apply(&mut t, &Caps::DATE_ONLY);
            t.due
        };
        let _ = ex.strip(&dated(1), &Caps::DATE_ONLY);
        let _ = ex.strip_change(&dated(1), &dated(1), &Caps::DATE_ONLY);
        assert_eq!(shown(&ex), rich().due);
        // It arrived after the date-only task was on the screen.
        let _ = ex.strip_change(&dated(5), &dated(5), &Caps::DATE_ONLY);
        assert_eq!(shown(&ex), rich().due);
        // Cleared, or left behind by a date the person chose.
        for (was, now) in [(rich(), dated(5)), (dated(1), dated(2))] {
            let mut other = ex.clone();
            let _ = other.strip_change(&was, &now, &Caps::DATE_ONLY);
            assert_eq!(shown(&other), Some(Due::Date(date(2027, 3, 5))));
        }
        let _ = ex.strip(&dated(5), &Caps::DATE_ONLY);
        assert_eq!(shown(&ex), Some(Due::Date(date(2027, 3, 5))));
    }

    #[test]
    fn the_text_form_round_trips_with_awkward_characters() {
        let mut ex = Extras::default();
        let mut t = rich();
        t.uid = "a%b\nc@x".into();
        t.section = Some("100% done".into());
        let _ = ex.strip(&t, &Caps::DATE_ONLY);
        ex.set_sections("list one", &["A".to_string(), "B C".to_string()]);
        let text = ex.to_text();
        assert_eq!(Extras::from_text(&text), ex);
        assert!(text.contains("task=a%25b%0Ac@x\n"));
        assert!(text.contains("due=20270305T093000\n"));
        assert!(text.contains("repeat=FREQ=WEEKLY;INTERVAL=2\n"));
        assert!(text.contains("priority=high\n"));
        assert!(text.contains("list=list one\nsection=A\nsection=B C\n"));
    }

    #[test]
    fn a_monthly_repeat_on_the_31st_in_a_date_only_list_returns_to_it_after_a_short_month() {
        let mut ex = Extras::default();
        let mut t = rich();
        t.due = Some(Due::Date(date(2027, 1, 31)));
        t.repeat = Some(Repeat::every(Freq::Monthly, 1));
        let _ = ex.strip_new(&t, &Caps::DATE_ONLY);
        for (month, day) in [(2, 28), (3, 31), (4, 30)] {
            let was = t.clone();
            t.complete(chrono::Utc::now());
            // The list hands back the date and none of the `X-` properties.
            t = ex.strip_change(&was, &t, &Caps::DATE_ONLY);
            t.extra_props.clear();
            ex = Extras::from_text(&ex.to_text());
            ex.apply(&mut t, &Caps::DATE_ONLY);
            assert_eq!(t.due.map(Due::date), Some(date(2027, month, day)));
        }
    }

    fn google(uid: &str) -> Task {
        let mut t = Task::new("x");
        t.uid = uid.into();
        t.flagged = true;
        t
    }

    fn record(path: &Path, uid: &str) -> Extras {
        Extras::update(path, |ex| {
            ex.strip(&google(uid), &Caps::DATE_ONLY);
        })
        .unwrap()
    }

    #[test]
    fn writers_at_the_same_time_lose_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.txt");
        std::thread::scope(|s| {
            for w in 0..4 {
                let path = &path;
                s.spawn(move || {
                    for n in 0..25 {
                        record(path, &format!("{w}-{n}"));
                    }
                });
            }
        });
        let all = Extras::load(&path).unwrap();
        for w in 0..4 {
            for n in 0..25 {
                assert!(all.holds(&format!("{w}-{n}")), "{w}-{n}");
            }
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_or_written_is_an_error_and_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.txt");
        Extras::update(&path, |_| {}).unwrap();
        assert!(!path.exists(), "nothing kept, nothing written");
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(Extras::update(&path, |ex| ex.forget("a")).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe]);
        // A file where the folder should be.
        let blocked = dir.path().join("file");
        std::fs::write(&blocked, "x").unwrap();
        assert!(Extras::update(&blocked.join("extras.txt"), |_| {}).is_err());
    }
}
