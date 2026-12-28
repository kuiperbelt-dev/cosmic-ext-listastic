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
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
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
                None => say!("{} a task file could not be read", crate::clock()),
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
    fn saving_again_replaces_instead_of_adding() {
        let (_d, mut s) = temp_store();
        let l = s.create_list("Home", None).unwrap();
        let mut t = task_in(&l, "a");
        s.save(&t).unwrap();
        t.title = "b".into();
        s.save(&t).unwrap();
        let got = s.tasks(&l).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "b");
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

    #[test]
    fn lists_have_names_colors_and_unique_ids() {
        let (_d, mut s) = temp_store();
        let a = s.create_list("Home", Some("#ff8800")).unwrap();
        let b = s.create_list("home", None).unwrap();
        assert_ne!(a, b);
        s.rename_list(&b, "Garden  shed").unwrap();
        s.set_list_color(&b, Some("#00ff00")).unwrap();
        let ls = s.lists();
        assert_eq!(ls.len(), 2);
        let g = ls.iter().find(|l| l.id == b).unwrap();
        assert_eq!(g.name, "Garden shed");
        assert_eq!(g.color.as_deref(), Some("#00ff00"));
        let h = ls.iter().find(|l| l.id == a).unwrap();
        assert_eq!(
            (h.name.as_str(), h.color.as_deref()),
            ("Home", Some("#ff8800"))
        );
        s.set_list_color(&b, None).unwrap();
        assert_eq!(s.lists().iter().find(|l| l.id == b).unwrap().color, None);
    }

    #[test]
    fn section_order_is_kept_through_renames_and_reopening() {
        let (d, mut s) = temp_store();
        let l = s.create_list("Home", Some("#ff8800")).unwrap();
        let names: Vec<String> = ["Kitchen", " Attic ", "Kitchen", ""]
            .map(String::from)
            .to_vec();
        s.set_list_sections(&l, &names).unwrap();
        s.rename_list(&l, "House").unwrap();
        s.set_list_color(&l, None).unwrap();
        let again = FileStore::open(&d.path().join("lists")).unwrap();
        let got = again.lists();
        assert_eq!(got[0].sections, ["Kitchen", "Attic"]);
        assert_eq!(got[0].name, "House");
    }

    #[test]
    fn memory_store_keeps_section_order() {
        let mut s = MemoryStore::new();
        let l = s.create_list("Home", None).unwrap();
        s.set_list_sections(&l, &["B".to_string(), "A".to_string()])
            .unwrap();
        assert_eq!(s.lists()[0].sections, ["B", "A"]);
        assert!(s.set_list_sections("nope", &[]).is_err());
    }

    #[test]
    fn deleting_a_list_removes_its_tasks() {
        let (d, mut s) = temp_store();
        let l = s.create_list("Home", None).unwrap();
        s.save(&task_in(&l, "a")).unwrap();
        s.delete_list(&l).unwrap();
        assert!(s.lists().is_empty());
        assert!(!d.path().join("lists").join(&l).exists());
    }

    #[test]
    fn list_ids_cannot_leave_the_folder() {
        let (_d, mut s) = temp_store();
        assert!(s.tasks("../x").is_err());
        assert!(s.tasks("").is_err());
        assert!(s.save(&task_in("..", "x")).is_err());
        assert!(s.delete_list("../..").is_err());
    }

    #[test]
    fn a_task_with_an_odd_uid_gets_a_safe_file_name() {
        assert_eq!(file_name_for("a/b\\c:d@x"), "a_b_c_d@x.ics");
    }

    #[test]
    fn memory_store_behaves_like_the_file_store() {
        let mut s = MemoryStore::new();
        let l = s.add_list("Work", None, "Google", Caps::DATE_ONLY);
        let mut t = task_in(&l, "a");
        s.save(&t).unwrap();
        t.title = "b".into();
        s.save(&t).unwrap();
        assert_eq!(s.tasks(&l).unwrap().len(), 1);
        assert_eq!(s.all_tasks()[0].title, "b");
        s.delete(&t).unwrap();
        assert!(s.all_tasks().is_empty());
        assert!(s.tasks("nope").is_err());
    }

    #[test]
    fn a_move_leaves_a_task_in_a_read_only_list_alone() {
        let mut s = MemoryStore::new();
        let from = s.add_list("Shared", None, "CalDAV", Caps::FULL.read_only());
        let to = s.add_list("Mine", None, "On this computer", Caps::FULL);
        let old = task_in(&from, "a");
        // The read-only list holds the task already; the store would refuse writes through `save`.
        s.tasks.get_mut(&from).unwrap().push(old.clone());
        let mut moved = old.clone();
        moved.list = to.clone();
        assert_eq!(
            s.move_task(&moved, &old),
            Err(StoreError("read-only".into()))
        );
        assert_eq!(s.tasks(&from).unwrap().len(), 1);
        assert!(s.tasks(&to).unwrap().is_empty());
    }

    /// A store whose deletes fail.
    struct Sticky(MemoryStore);

    impl TaskStore for Sticky {
        fn lists(&self) -> Vec<TaskList> {
            self.0.lists()
        }
        fn tasks(&self, list: &str) -> Result<Vec<Task>> {
            self.0.tasks(list)
        }
        fn save(&mut self, task: &Task) -> Result<()> {
            self.0.save(task)
        }
        fn delete(&mut self, task: &Task) -> Result<()> {
            if task.list == "list-1" {
                return Err(StoreError("offline".into()));
            }
            self.0.delete(task)
        }
        fn create_list(&mut self, _: &str, _: Option<&str>) -> Result<ListId> {
            unreachable!()
        }
        fn rename_list(&mut self, _: &str, _: &str) -> Result<()> {
            unreachable!()
        }
        fn set_list_color(&mut self, _: &str, _: Option<&str>) -> Result<()> {
            unreachable!()
        }
        fn delete_list(&mut self, _: &str) -> Result<()> {
            unreachable!()
        }
        fn set_list_sections(&mut self, _: &str, _: &[String]) -> Result<()> {
            unreachable!()
        }
    }

    #[test]
    fn a_move_whose_removal_fails_leaves_the_task_where_it_was_only() {
        let mut s = MemoryStore::new();
        let from = s.add_list("A", None, "x", Caps::FULL);
        let to = s.add_list("B", None, "x", Caps::FULL);
        let old = task_in(&from, "a");
        s.save(&old).unwrap();
        let mut s = Sticky(s);
        let mut moved = old.clone();
        moved.list = to.clone();
        assert_eq!(s.move_task(&moved, &old), Err(StoreError("offline".into())));
        assert_eq!(s.tasks(&from).unwrap().len(), 1);
        assert!(s.tasks(&to).unwrap().is_empty());
    }

    #[test]
    fn a_move_between_writable_lists_takes_the_task_along() {
        let mut s = MemoryStore::new();
        let from = s.add_list("A", None, "x", Caps::FULL);
        let to = s.add_list("B", None, "x", Caps::FULL);
        let old = task_in(&from, "a");
        s.save(&old).unwrap();
        let mut moved = old.clone();
        moved.list = to.clone();
        s.move_task(&moved, &old).unwrap();
        assert!(s.tasks(&from).unwrap().is_empty());
        assert_eq!(s.tasks(&to).unwrap()[0].uid, old.uid);
    }

    #[test]
    fn what_a_list_cannot_keep() {
        use crate::repeat::{Freq, Repeat};
        let mut t = Task::new("x");
        assert!(Caps::DATE_ONLY.cannot_keep(&t).is_empty());
        t.due = Some(Due::Date(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()));
        assert!(Caps::DATE_ONLY.cannot_keep(&t).is_empty());
        t.due = Some(Due::DateTime(
            NaiveDate::from_ymd_opt(2026, 1, 1)
                .unwrap()
                .and_hms_opt(9, 0, 0)
                .unwrap(),
        ));
        t.repeat = Some(Repeat::every(Freq::Daily, 1));
        t.priority = Priority::High;
        assert_eq!(
            Caps::DATE_ONLY.cannot_keep(&t),
            vec!["time", "repeat", "priority"]
        );
        assert!(Caps::FULL.cannot_keep(&t).is_empty());
    }
}
