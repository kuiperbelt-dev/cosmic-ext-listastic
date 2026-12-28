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
//! More than one program keeps entries in the same file. A program reads it with `load` and changes it only
//! through `update`, which takes a lock, reads the file again and changes what it was asked to.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};

use crate::model::{Due, Priority, Task};
use crate::repeat::Repeat;
use crate::series::{self, Series};
use crate::store::{Caps, replace_file};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Kept {
    /// The task was created by one of these programs, so a repeat set on it is its own.
    made: bool,
    due: Option<NaiveDateTime>,
    repeat: Option<String>,
    priority: Option<Priority>,
    notify: Option<i32>,
    flagged: bool,
    section: Option<String>,
    order: Option<i64>,
    collapsed: bool,
    parent: Option<String>,
}

impl Kept {
    fn is_empty(&self) -> bool {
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
    tasks: BTreeMap<String, Kept>,
    /// Followed series by the UID of their entry.
    pub(crate) series: BTreeMap<String, Series>,
    /// Section names in display order, by list id.
    sections: BTreeMap<String, Vec<String>>,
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
        if !caps.due_time
            && let Some(Due::DateTime(t)) = own.due
        {
            kept.due = Some(t);
            out.due = Some(Due::Date(t.date()));
        }
        if !caps.repeat {
            if made && task.followed.is_none() {
                kept.repeat = task.repeat.as_ref().map(|r| r.rrule().to_string());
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
        let text = all.to_text();
        if text != old.unwrap_or_default() {
            replace_file(path, &text)?;
        }
        Ok(all)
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
                if series::is_entry(&uid) {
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

fn priority_name(p: Priority) -> &'static str {
    match p {
        Priority::None => "none",
        Priority::Low => "low",
        Priority::Medium => "medium",
        Priority::High => "high",
    }
}

fn priority_from(s: &str) -> Option<Priority> {
    match s {
        "low" => Some(Priority::Low),
        "medium" => Some(Priority::Medium),
        "high" => Some(Priority::High),
        _ => None,
    }
}

fn esc(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
}

fn unesc(s: &str) -> String {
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
    fn a_full_list_keeps_nothing_here() {
        let mut ex = Extras::default();
        let sent = ex.strip(&rich(), &Caps::FULL);
        assert_eq!(sent, rich());
        assert!(!ex.holds("u1"));
    }

    #[test]
    fn microsoft_keeps_the_time_and_loses_priority_flag_and_parent() {
        let mut ex = Extras::default();
        let sent = ex.strip(&rich(), &Caps::MICROSOFT);
        assert_eq!(sent.due, Some(Due::DateTime(at(5, 9))));
        assert!(sent.repeat.is_some() && sent.notify == Some(15));
        assert_eq!(sent.priority, Priority::None);
        assert!(!sent.flagged);
        assert_eq!(sent.parent, None);
        let mut back = sent;
        ex.apply(&mut back, &Caps::MICROSOFT);
        assert_eq!(back.priority, Priority::High);
        assert!(back.flagged);
        assert_eq!(back.parent.as_deref(), Some("p1"));
    }

    #[test]
    fn a_time_kept_here_is_dropped_when_the_date_changed_elsewhere() {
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
    }

    #[test]
    fn clearing_the_time_forgets_it() {
        let mut ex = Extras::default();
        let _ = ex.strip(&rich(), &Caps::DATE_ONLY);
        let mut plain = Task::new("x");
        plain.uid = "u1".into();
        plain.due = Some(Due::Date(date(2027, 3, 5)));
        let _ = ex.strip(&plain, &Caps::DATE_ONLY);
        assert!(!ex.holds("u1"));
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
    fn unreadable_text_gives_nothing_instead_of_failing() {
        assert_eq!(Extras::from_text("junk\n=\nzz=1\n\n"), Extras::default());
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
    fn two_stores_open_at_once_keep_each_others_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("extras.txt");
        // Both read the file before either writes.
        let first = Extras::load(&path).unwrap();
        let second = Extras::load(&path).unwrap();
        assert!(!first.holds("a") && !second.holds("b"));
        record(&path, "a");
        let second = record(&path, "b");
        assert!(second.holds("a") && second.holds("b"));
        let first = Extras::update(&path, |ex| ex.forget("a")).unwrap();
        assert!(!first.holds("a") && first.holds("b"));
        assert_eq!(Extras::load(&path).unwrap(), first);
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
    fn a_writer_waits_for_the_lock_and_gets_it_when_the_holder_is_killed() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extras.txt");
        // Another program holding the lock: the shell becomes `sleep`, which keeps the locked file open.
        let mut holder = Command::new("sh")
            .args([
                "-c",
                "exec 9>\"$1\"; flock 9 || exit 1; echo held; exec sleep 60",
                "sh",
            ])
            .arg(path.with_extension("lock"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(holder.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line, "held\n");
        let (tx, rx) = mpsc::channel();
        let target = path.clone();
        std::thread::spawn(move || tx.send(record(&target, "a").holds("a")));
        let waited = rx.recv_timeout(Duration::from_millis(300)).is_err();
        holder.kill().unwrap();
        holder.wait().unwrap();
        assert!(
            waited,
            "the writer went ahead while another program held the lock"
        );
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(true));
    }

    #[test]
    fn what_is_kept_follows_a_task_to_the_uid_its_server_gave_it() {
        let mut ex = Extras::default();
        ex.strip(&google("mine"), &Caps::DATE_ONLY);
        let mut kid = google("kid");
        kid.parent = Some("mine".into());
        ex.strip(&kid, &Caps::DATE_ONLY);
        ex.rename("mine", "servers");
        assert!(ex.holds("servers") && !ex.holds("mine"));
        let mut back = Task::new("x");
        back.uid = "kid".into();
        ex.apply(&mut back, &Caps::DATE_ONLY);
        assert_eq!(back.parent.as_deref(), Some("servers"));
    }

    #[test]
    fn restoring_an_entry_leaves_the_others() {
        let mut before = Extras::default();
        before.strip(&google("a"), &Caps::DATE_ONLY);
        let mut now = Extras::default();
        now.strip(&google("b"), &Caps::DATE_ONLY);
        now.restore("a", &before);
        assert!(now.holds("a") && now.holds("b"));
        now.restore("b", &before);
        assert!(!now.holds("b"));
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
