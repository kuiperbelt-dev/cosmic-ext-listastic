//! Where tasks live. `TaskStore` is what the window talks to; `MemoryStore` serves tests and the demo, and
//! `FileStore` keeps one VTODO file per task on this computer.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::ical;
use crate::model::{Priority, Task};
use crate::series;

pub type ListId = String;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError(e.to_string())
    }
}

/// The error of a change to a task that someone else has changed in the meantime. Nothing was written.
pub const CHANGED: &str = "changed";
/// The error of a change to a task that is no longer in its list.
pub const GONE: &str = "gone";
/// The error of a move to a list that cannot keep the single dates a repeating task had changed. Nothing was moved.
pub const CHANGED_DATES: &str = "changed-dates";

pub type Result<T> = std::result::Result<T, StoreError>;

/// What a list can keep. A field it cannot keep is shown with a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    pub writable: bool,
    pub due_time: bool,
    pub repeat: bool,
    pub priority: bool,
    pub notify: bool,
    pub subtasks: bool,
    /// Whether the list keeps the flag, section, order and collapsed state (`X-` properties).
    pub props: bool,
}

impl Caps {
    pub const FULL: Caps = Caps {
        writable: true,
        due_time: true,
        repeat: true,
        priority: true,
        notify: true,
        subtasks: true,
        props: true,
    };

    /// Google Tasks keeps the date, not the time, and no repeat, priority or notify time.
    pub const DATE_ONLY: Caps = Caps {
        writable: true,
        due_time: false,
        repeat: false,
        priority: false,
        notify: false,
        subtasks: false,
        props: false,
    };

    /// Microsoft To Do keeps date, time, repeat and reminder time, but no priority, subtasks or flag.
    pub const MICROSOFT: Caps = Caps {
        writable: true,
        due_time: true,
        repeat: true,
        priority: false,
        notify: true,
        subtasks: false,
        props: false,
    };

    /// What a list kept by the Evolution Data Server backend named `backend` can store. A list EDS says
    /// cannot be changed keeps nothing new.
    pub fn for_backend(backend: &str, writable: bool) -> Caps {
        let caps = match backend {
            "gtasks" => Caps::DATE_ONLY,
            "microsoft365" => Caps::MICROSOFT,
            _ => Caps::FULL,
        };
        if writable { caps } else { caps.read_only() }
    }

    /// The same capabilities for a list the server will not let us change.
    pub fn read_only(self) -> Caps {
        Caps {
            writable: false,
            ..self
        }
    }

    /// Names, in words, the parts of a task this list cannot keep.
    pub fn cannot_keep(&self, task: &Task) -> Vec<&'static str> {
        let mut v = Vec::new();
        if !self.due_time && task.due.is_some_and(|d| d.time().is_some()) {
            v.push("time");
        }
        if !self.repeat && task.repeat.is_some() {
            v.push("repeat");
        }
        if !self.priority && task.priority != Priority::None {
            v.push("priority");
        }
        if !self.notify && task.notify.is_some() {
            v.push("notification");
        }
        if !self.props && task.flagged {
            v.push("flag");
        }
        if !self.props && task.section.is_some() {
            v.push("section");
        }
        v
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskList {
    pub id: ListId,
    pub name: String,
    /// `#rrggbb`.
    pub color: Option<String>,
    /// The account heading in the sidebar; "On this computer" for local lists.
    pub account: String,
    pub caps: Caps,
    /// Section names in display order, including sections with no task yet.
    pub sections: Vec<String>,
}

/// A task that a server stored under a UID of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    pub list: ListId,
    pub from: String,
    pub to: String,
}

impl Renamed {
    /// Gives a task of that list the new UID, and a subtask its parent's.
    pub fn apply(&self, t: &mut Task) {
        if t.list != self.list {
            return;
        }
        if t.uid == self.from {
            t.uid = self.to.clone();
        }
        if t.parent.as_ref() == Some(&self.from) {
            t.parent = Some(self.to.clone());
        }
    }
}

pub trait TaskStore {
    fn lists(&self) -> Vec<TaskList>;
    fn tasks(&self, list: &str) -> Result<Vec<Task>>;
    /// Writes the task into `task.list`, creating or replacing it.
    fn save(&mut self, task: &Task) -> Result<()>;
    /// Writes what is different in `task` from `was`, the task it was made from. A store that others write to as well
    /// keeps what they changed since, and fails with [`CHANGED`] or [`GONE`] when it cannot do both.
    fn change(&mut self, task: &Task, _was: &Task) -> Result<()> {
        self.save(task)
    }
    /// Takes a change back: `before` is the task before it and `left` what it left, `None` for a deleted task. Such a
    /// store fails with [`CHANGED`] or [`GONE`] when the task is another one since.
    fn undo(&mut self, before: &Task, _left: Option<&Task>) -> Result<()> {
        self.save(before)
    }
    /// The lists that cannot be deleted, such as those an account keeps.
    fn kept_lists(&self) -> Vec<ListId> {
        Vec::new()
    }
    /// Deletes the task. Such a store fails with [`CHANGED`] when it is not as `task` says any more.
    fn delete(&mut self, task: &Task) -> Result<()>;
    /// The single dates of a repeating task that were changed by themselves and would go with it when deleted.
    fn dates_of(&mut self, _task: &Task) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// Hands back the dates [`TaskStore::dates_of`] gave, for the [`TaskStore::undo`] of that task's delete.
    fn bring_dates(&mut self, _uid: &str, _dates: &[String]) {}
    /// Moves a task to the list in `moved.list`: `old` is the task in its list now. Nothing happens when the
    /// list it is in does not allow changes. When it cannot be taken out of its list and is still there, the
    /// copy is taken back, so it is not left in both.
    fn move_task(&mut self, moved: &Task, old: &Task) -> Result<()> {
        check_writable(self, &old.list)?;
        self.save(moved)?;
        let r = self.delete(old);
        if r.is_err()
            && self
                .tasks(&old.list)
                .is_ok_and(|v| v.iter().any(|t| t.uid == old.uid))
        {
            self.delete(moved)?;
        }
        r
    }
    fn create_list(&mut self, name: &str, color: Option<&str>) -> Result<ListId>;
    fn rename_list(&mut self, list: &str, name: &str) -> Result<()>;
    fn set_list_color(&mut self, list: &str, color: Option<&str>) -> Result<()>;
    fn delete_list(&mut self, list: &str) -> Result<()>;
    fn set_list_sections(&mut self, list: &str, sections: &[String]) -> Result<()>;

    /// The lists of online accounts, each with the UID of its account's source.
    fn accounts(&self) -> Vec<(ListId, String)> {
        Vec::new()
    }

    /// Asks for the lists to be read from their source again. The store reports what changed.
    fn reread(&self) {}

    /// The tasks a server stored under a UID of its own: (list, UID saved, UID now).
    fn renamed(&self) -> Vec<Renamed> {
        Vec::new()
    }

    /// The lists whose reminders could not be read; the store keeps trying.
    fn unread(&self) -> Vec<ListId> {
        Vec::new()
    }

    /// The lists not read since the program started: what they show is from the last run, or nothing, and they
    /// take no changes.
    fn stale(&self) -> Vec<ListId> {
        Vec::new()
    }

    /// The tasks of every list, in list order.
    fn all_tasks(&self) -> Vec<Task> {
        self.lists()
            .iter()
            .flat_map(|l| self.tasks(&l.id).unwrap_or_default())
            .collect()
    }
}

/// Fails with "read-only" when the list does not allow changes.
pub fn check_writable<S: TaskStore + ?Sized>(store: &S, list: &str) -> Result<()> {
    match store.lists().iter().find(|l| l.id == list) {
        Some(l) if !l.caps.writable => Err(StoreError("read-only".into())),
        _ => Ok(()),
    }
}

/// Fails for the entry of a followed series, which no list holds.
fn check_stored(task: &Task) -> Result<()> {
    if series::is_entry(&task.uid) {
        return Err(StoreError("not a stored task".into()));
    }
    Ok(())
}

fn clean_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Section names trimmed, with blanks and repeats dropped.
fn clean_sections(sections: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in sections {
        let s = clean_name(s);
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// A copy of the task with its created time set (when missing) and its modified time now.
pub fn stamped(task: &Task) -> Task {
    let mut t = task.clone();
    let now = Utc::now();
    t.created.get_or_insert(now);
    t.modified = Some(now);
    t
}

/// Lists and tasks held in memory.
#[derive(Default)]
pub struct MemoryStore {
    lists: Vec<TaskList>,
    tasks: BTreeMap<ListId, Vec<Task>>,
    next: u32,
}

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }

    /// Adds a list with the given account heading and capabilities.
    pub fn add_list(
        &mut self,
        name: &str,
        color: Option<&str>,
        account: &str,
        caps: Caps,
    ) -> ListId {
        self.next += 1;
        let id = format!("list-{}", self.next);
        self.lists.push(TaskList {
            id: id.clone(),
            name: clean_name(name),
            color: color.map(str::to_string),
            account: account.to_string(),
            caps,
            sections: Vec::new(),
        });
        self.tasks.insert(id.clone(), Vec::new());
        id
    }
}

impl TaskStore for MemoryStore {
    fn lists(&self) -> Vec<TaskList> {
        self.lists.clone()
    }

    fn tasks(&self, list: &str) -> Result<Vec<Task>> {
        self.tasks
            .get(list)
            .cloned()
            .ok_or_else(|| StoreError("no such list".into()))
    }

    fn save(&mut self, task: &Task) -> Result<()> {
        check_stored(task)?;
        let v = self
            .tasks
            .get_mut(&task.list)
            .ok_or_else(|| StoreError("no such list".into()))?;
        let t = stamped(task);
        match v.iter_mut().find(|x| x.uid == t.uid) {
            Some(slot) => *slot = t,
            None => v.push(t),
        }
        Ok(())
    }

    fn delete(&mut self, task: &Task) -> Result<()> {
        let v = self
            .tasks
            .get_mut(&task.list)
            .ok_or_else(|| StoreError("no such list".into()))?;
        v.retain(|x| x.uid != task.uid);
        Ok(())
    }

    fn create_list(&mut self, name: &str, color: Option<&str>) -> Result<ListId> {
        Ok(self.add_list(name, color, "On this computer", Caps::FULL))
    }

    fn rename_list(&mut self, list: &str, name: &str) -> Result<()> {
        let l = self
            .lists
            .iter_mut()
            .find(|l| l.id == list)
            .ok_or_else(|| StoreError("no such list".into()))?;
        l.name = clean_name(name);
        Ok(())
    }

    fn set_list_color(&mut self, list: &str, color: Option<&str>) -> Result<()> {
        let l = self
            .lists
            .iter_mut()
            .find(|l| l.id == list)
            .ok_or_else(|| StoreError("no such list".into()))?;
        l.color = color.map(str::to_string);
        Ok(())
    }

    fn delete_list(&mut self, list: &str) -> Result<()> {
        self.lists.retain(|l| l.id != list);
        self.tasks.remove(list);
        Ok(())
    }

    fn set_list_sections(&mut self, list: &str, sections: &[String]) -> Result<()> {
        let l = self
            .lists
            .iter_mut()
            .find(|l| l.id == list)
            .ok_or_else(|| StoreError("no such list".into()))?;
        l.sections = clean_sections(sections);
        Ok(())
    }
}

const META: &str = "list.meta";
/// The sidebar heading for lists kept on this computer.
pub const LOCAL_ACCOUNT: &str = "On this computer";

/// `<root>/<list id>/list.meta` and `<root>/<list id>/<uid>.ics`.
pub struct FileStore {
    root: PathBuf,
    /// Files that could not be read, left untouched.
    pub problems: Vec<PathBuf>,
}

fn file_name_for(uid: &str) -> String {
    let safe: String = uid
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}.ics")
}

struct Meta {
    name: String,
    color: Option<String>,
    sections: Vec<String>,
}

fn read_meta(dir: &Path) -> Meta {
    let text = fs::read_to_string(dir.join(META)).unwrap_or_default();
    let mut name = None;
    let mut color = None;
    let mut sections = Vec::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k {
                "name" => name = Some(v.to_string()),
                "color" if !v.is_empty() => color = Some(v.to_string()),
                "section" => sections.push(v.to_string()),
                _ => {}
            }
        }
    }
    let fallback = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Meta {
        name: name.filter(|n| !n.is_empty()).unwrap_or(fallback),
        color,
        sections: clean_sections(&sections),
    }
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    replace_file(path, text)?;
    Ok(())
}

/// Replaces a file whole: after a crash or a power cut it holds the old text or the new one.
pub(crate) fn replace_file(path: &Path, text: &str) -> std::io::Result<()> {
    replace_with(path, text, 0o666)
}

/// Like [`replace_file`], for a file only its owner may read.
pub(crate) fn replace_private(path: &Path, text: &str) -> std::io::Result<()> {
    replace_with(path, text, 0o600)
}

fn replace_with(path: &Path, text: &str, mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::options()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(mode)
        .open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_data()?;
    fs::rename(&tmp, path)
}

impl FileStore {
    /// Opens a folder, creating it when missing.
    pub fn open(root: &Path) -> Result<FileStore> {
        fs::create_dir_all(root)?;
        Ok(FileStore {
            root: root.to_path_buf(),
            problems: Vec::new(),
        })
    }

    fn dir(&self, list: &str) -> Result<PathBuf> {
        if list.is_empty() || list.contains(['/', '\\']) || list.starts_with('.') {
            return Err(StoreError("bad list id".into()));
        }
        let d = self.root.join(list);
        if d.is_dir() {
            Ok(d)
        } else {
            Err(StoreError("no such list".into()))
        }
    }

    fn write_meta(dir: &Path, meta: &Meta) -> Result<()> {
        let mut text = format!(
            "name={}\ncolor={}\n",
            clean_name(&meta.name),
            meta.color.as_deref().unwrap_or("")
        );
        for s in &meta.sections {
            text.push_str(&format!("section={s}\n"));
        }
        write_atomic(&dir.join(META), &text)
    }
}

impl TaskStore for FileStore {
    fn lists(&self) -> Vec<TaskList> {
        let Ok(rd) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut v: Vec<TaskList> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| {
                let m = read_meta(&e.path());
                TaskList {
                    id: e.file_name().to_string_lossy().into_owned(),
                    name: m.name,
                    color: m.color,
                    account: LOCAL_ACCOUNT.to_string(),
                    caps: Caps::FULL,
                    sections: m.sections,
                }
            })
            .collect();
        v.sort_by_key(|l| (l.name.to_lowercase(), l.id.clone()));
        v
    }

    fn tasks(&self, list: &str) -> Result<Vec<Task>> {
        let dir = self.dir(list)?;
        let mut out = Vec::new();
        for e in fs::read_dir(&dir)?.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "ics") {
                continue;
            }
            match fs::read_to_string(&p)
                .ok()
                .and_then(|s| ical::parse_todo(&s).ok())
            {
                Some(mut t) => {
                    t.list = list.to_string();
                    out.push(t);
                }
                // The folder is read again after every change.
                None => {
                    static TOLD: std::sync::Once = std::sync::Once::new();
                    TOLD.call_once(|| {
                        crate::trouble("task-unreadable", "A task file could not be read");
                    });
                }
            }
        }
        out.sort_by(|a, b| (a.created, &a.uid).cmp(&(b.created, &b.uid)));
        Ok(out)
    }

    fn save(&mut self, task: &Task) -> Result<()> {
        check_stored(task)?;
        let dir = self.dir(&task.list)?;
        write_atomic(
            &dir.join(file_name_for(&task.uid)),
            &ical::write_todo(&stamped(task)),
        )
    }

    fn delete(&mut self, task: &Task) -> Result<()> {
        let dir = self.dir(&task.list)?;
        match fs::remove_file(dir.join(file_name_for(&task.uid))) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn create_list(&mut self, name: &str, color: Option<&str>) -> Result<ListId> {
        let slug: String = clean_name(name)
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let slug = slug.trim_matches('-');
        let base = if slug.is_empty() { "list" } else { slug };
        let id = (0..)
            .map(|n| {
                if n == 0 {
                    base.to_string()
                } else {
                    format!("{base}-{n}")
                }
            })
            .find(|id| !self.root.join(id).exists())
            .expect("an unused name");
        let dir = self.root.join(&id);
        fs::create_dir_all(&dir)?;
        Self::write_meta(
            &dir,
            &Meta {
                name: name.to_string(),
                color: color.map(str::to_string),
                sections: Vec::new(),
            },
        )?;
        Ok(id)
    }

    fn rename_list(&mut self, list: &str, name: &str) -> Result<()> {
        let dir = self.dir(list)?;
        let mut m = read_meta(&dir);
        m.name = name.to_string();
        Self::write_meta(&dir, &m)
    }

    fn set_list_color(&mut self, list: &str, color: Option<&str>) -> Result<()> {
        let dir = self.dir(list)?;
        let mut m = read_meta(&dir);
        m.color = color.map(str::to_string);
        Self::write_meta(&dir, &m)
    }

    fn set_list_sections(&mut self, list: &str, sections: &[String]) -> Result<()> {
        let dir = self.dir(list)?;
        let mut m = read_meta(&dir);
        m.sections = clean_sections(sections);
        Self::write_meta(&dir, &m)
    }

    fn delete_list(&mut self, list: &str) -> Result<()> {
        let dir = self.dir(list)?;
        // Only the files this store wrote; anything else in the folder stays and keeps the folder.
        for e in fs::read_dir(&dir)?.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "ics") || e.file_name() == META {
                fs::remove_file(p)?;
            }
        }
        let _ = fs::remove_dir(&dir);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Due;
    use chrono::NaiveDate;

    #[test]
    fn each_backend_keeps_what_it_can() {
        assert_eq!(Caps::for_backend("gtasks", true), Caps::DATE_ONLY);
        assert_eq!(Caps::for_backend("microsoft365", true), Caps::MICROSOFT);
        assert_eq!(Caps::for_backend("caldav", true), Caps::FULL);
        assert!(!Caps::for_backend("caldav", false).writable);
    }

    fn temp_store() -> (tempfile::TempDir, FileStore) {
        let d = tempfile::tempdir().unwrap();
        let s = FileStore::open(&d.path().join("lists")).unwrap();
        (d, s)
    }

    fn task_in(list: &str, title: &str) -> Task {
        let mut t = Task::new(title);
        t.list = list.to_string();
        t
    }

    #[test]
    fn a_saved_task_reads_back_and_a_deleted_one_is_gone() {
        let (_d, mut s) = temp_store();
        let l = s.create_list("Home", Some("#ff8800")).unwrap();
        let mut t = task_in(&l, "Fix hinge");
        t.due = Some(Due::Date(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()));
        t.flagged = true;
        s.save(&t).unwrap();
        let got = s.tasks(&l).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "Fix hinge");
        assert_eq!(got[0].due, t.due);
        assert!(got[0].flagged);
        assert_eq!(got[0].list, l);
        assert!(got[0].modified.is_some() && got[0].created.is_some());
        s.delete(&t).unwrap();
        assert!(s.tasks(&l).unwrap().is_empty());
        s.delete(&t).unwrap();
    }

    #[test]
    fn unknown_properties_in_a_file_survive_a_save() {
        let (d, mut s) = temp_store();
        let l = s.create_list("Home", None).unwrap();
        let path = d.path().join("lists").join(&l).join("other.ics");
        fs::write(
            &path,
            "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:other\r\nSUMMARY:From a phone\r\nX-ODD;P=1:odd value\r\nEND:VTODO\r\nEND:VCALENDAR\r\n",
        )
        .unwrap();
        let mut t = s.tasks(&l).unwrap().remove(0);
        t.title = "Edited".into();
        s.save(&t).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("X-ODD;P=1:odd value"), "{text}");
        assert!(text.contains("SUMMARY:Edited"));
    }

    #[test]
    fn an_unreadable_file_is_skipped_and_kept() {
        let (d, mut s) = temp_store();
        let l = s.create_list("Home", None).unwrap();
        let bad = d.path().join("lists").join(&l).join("bad.ics");
        fs::write(&bad, "not a calendar").unwrap();
        s.save(&task_in(&l, "ok")).unwrap();
        assert_eq!(s.tasks(&l).unwrap().len(), 1);
        assert_eq!(fs::read_to_string(&bad).unwrap(), "not a calendar");
    }
}
