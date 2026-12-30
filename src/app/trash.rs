//! Recently deleted: what goes there before a delete is sent, bringing it back, and deleting it forever.

use chrono::Utc;
use reminders_core::series;
use reminders_core::trash::{Entry, Trash, entries_of};
use reminders_core::{Task as Reminder, new_uid};

use super::*;
use crate::worker::{Output, What, forget, trash_failed};

/// The file in the app's data folder. The demo has one only in a data folder that was named for it, and else keeps
/// its deleted reminders in memory.
pub(super) fn open(flags: &Flags) -> Trash {
    let named = std::env::var_os("LISTASTIC_DATA_DIR").is_some();
    let path =
        (!flags.demo || named).then(|| crate::data_dir().with_file_name("recently-deleted.json"));
    let (trash, read) = Trash::open(path, Utc::now());
    if let Err(e) = read {
        cosmic_ext_log::warning!(
            "trash-unreadable",
            "The list of deleted reminders could not be opened: {:?}",
            e.kind()
        );
    }
    trash
}

impl App {
    /// Writes `tasks` to Recently deleted, before anything is deleted. Returns their entries' ids, or `None`,
    /// having said so, when they could not be written.
    pub(super) fn keep_deleted(&mut self, tasks: &[Reminder]) -> Option<Vec<String>> {
        let entries = entries_of(
            tasks,
            |id| self.list_of(id).map(|l| l.name.clone()).unwrap_or_default(),
            Utc::now(),
        );
        match self.trash.add(entries) {
            Ok(ids) => {
                self.deleted = self.trash.entries();
                Some(ids)
            }
            Err(e) => {
                cosmic_ext_log::error!("delete-failed", "Nothing was deleted: {:?}", e.kind());
                self.deferred_toast(fl!("delete-not-kept"));
                None
            }
        }
    }

    /// Whether the entry is being restored.
    pub fn restoring(&self, id: &str) -> bool {
        self.restoring.values().any(|(e, _)| e == id)
    }

    /// Puts an entry back in its list, or when that is gone or read-only in the default list.
    pub(super) fn restore(&mut self, id: &str) {
        if self.restoring(id) {
            return;
        }
        let Some(entry) = self.deleted.iter().find(|e| e.id == id).cloned() else {
            return;
        };
        // A list not read yet is not gone.
        if self.opening || self.eds_unreachable || self.stale.contains(&entry.list) {
            self.deferred_toast(fl!("restore-loading"));
            return;
        }
        let target = [self.list_of(&entry.list), self.default_list()]
            .into_iter()
            .flatten()
            .chain(&self.lists)
            .find(|l| self.changeable(&l.id))
            .map(|l| (l.id.clone(), l.name.clone()));
        let Some((list, name)) = target else {
            self.deferred_toast(fl!("restore-failed"));
            return;
        };
        let tasks = self.placed(&entry, &list);
        let (trash, ids) = (self.trash.clone(), vec![entry.id.clone()]);
        let dates = entry.dates.clone();
        let job = self.worker.submit(What::Restore, move |s| {
            let mut stored = Vec::new();
            let result = crate::worker::each(&tasks, |(was, t)| {
                if let Some(dates) = dates.get(was) {
                    s.bring_dates(&t.uid, dates);
                }
                s.undo(t, None)?;
                stored.push(was.clone());
                Ok(())
            });
            forget(&trash, &ids, &stored);
            result.map(|_| Output::Nothing)
        });
        self.restoring.insert(job, (entry.id, name));
        self.worker.reload();
    }

    /// The reminders of an entry as they go into `list`, each with the UID the entry knows it by.
    fn placed(&self, entry: &Entry, list: &str) -> Vec<(String, Reminder)> {
        entry
            .tasks
            .iter()
            .map(|was| {
                let mut t = was.clone();
                t.list = list.to_string();
                // A parent that is in neither place would leave the reminder out of sight.
                if let Some(parent) = &t.parent
                    && !entry.tasks.iter().any(|x| &x.uid == parent)
                    && !self
                        .tasks
                        .iter()
                        .any(|x| &x.uid == parent && x.list == list)
                {
                    t.parent = None;
                }
                // The entry of a followed series belongs to its list; elsewhere it is an ordinary reminder.
                if list != entry.list && series::is_entry(&t.uid) {
                    t.uid = new_uid();
                    t.followed = None;
                }
                (was.uid.clone(), t)
            })
            .collect()
    }

    /// The store's answer to a restore. A failure has its own message.
    pub(super) fn restored(&mut self, job: usize, done: bool) {
        if let Some((_, list)) = self.restoring.remove(&job)
            && done
        {
            let _ = self.toast(fl!("restored-to", list = list));
        }
    }

    pub(super) fn purge_ask(&mut self, which: Option<String>) -> Task<Message> {
        self.purge_ask = Some(which);
        self.dialog_opened()
    }

    /// The dialog's "Delete forever".
    pub(super) fn purge(&mut self) -> Task<Message> {
        let Some(which) = self.purge_ask.take() else {
            return Task::none();
        };
        let done = self.trash.update(|all| match &which {
            Some(id) => all.retain(|e| &e.id != id),
            None => all.clear(),
        });
        if done.is_err() {
            trash_failed();
            self.deferred_toast(fl!("purge-failed"));
        }
        self.deleted = self.trash.entries();
        self.dialog_closed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{HOME, demo};
    use chrono::NaiveDate;
    use cosmic::Application;
    use reminders_core::{Due, Repeat};

    /// The window's trash kept in a file of the test's own.
    fn in_file(app: &mut App, path: std::path::PathBuf) {
        app.trash = Trash::open(Some(path), Utc::now()).0;
        app.deleted = app.trash.entries();
    }

    #[test]
    fn a_deleted_reminder_comes_back_whole_after_a_restart() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (home, mut app) = demo();
        let file = home.path().join("recently-deleted.json");
        in_file(&mut app, file.clone());
        let list = app
            .lists
            .iter()
            .find(|l| l.name == "Home")
            .unwrap()
            .id
            .clone();
        let day = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap();
        let mut parent = Reminder::new("Service the boiler");
        parent.list = list.clone();
        parent.notes = "Ring first".into();
        let at = day.and_hms_opt(15, 30, 0).unwrap();
        parent.due = Some(Due::DateTime(at));
        parent.due_zone = Some(reminders_core::model::DueZone {
            tzid: "Europe/Paris".into(),
            value: day.and_hms_opt(21, 30, 0).unwrap(),
            local: at,
        });
        parent.repeat = Some(Repeat::every(reminders_core::Freq::Monthly, 3));
        parent.flagged = true;
        parent.section = Some("Cellar".into());
        let mut kid = Reminder::new("Find the manual");
        kid.list = list.clone();
        kid.parent = Some(parent.uid.clone());
        let uid = parent.uid.clone();
        app.save_new(vec![parent.clone(), kid.clone()]);
        app.tasks.extend([parent.clone(), kid.clone()]);
        app.delete_uid(&uid);
        app.worker.drain();

        // A new window reads the file.
        let (_other, mut again) = demo();
        let _keep = &home;
        in_file(&mut again, file);
        assert_eq!(again.deleted.len(), 1, "one row, subtasks in it");
        let id = again.deleted[0].id.clone();
        let _ = again.update(Message::Restore(id));
        again.worker.drain();
        let back = again.trash.entries();
        assert!(back.is_empty(), "it leaves once it is stored");
        again.worker.reload();
        again.worker.drain();
        let rx = crate::worker::take_answers().unwrap();
        while let Ok(done) = rx.try_recv() {
            let _ = again.stored(done);
        }
        let got = again.task(&uid).expect("restored");
        assert_eq!(
            (got.title.as_str(), got.notes.as_str()),
            ("Service the boiler", "Ring first")
        );
        assert_eq!(got.due, parent.due);
        assert_eq!(got.due_zone, parent.due_zone);
        assert_eq!(got.repeat, parent.repeat);
        assert!(got.flagged);
        assert_eq!(got.section.as_deref(), Some("Cellar"));
        assert_eq!(
            again.task(&kid.uid).unwrap().parent.as_deref(),
            Some(uid.as_str())
        );
    }

    #[test]
    fn nothing_is_deleted_when_it_cannot_be_written_down() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (home, mut app) = demo();
        // A file where the folder should be.
        let blocked = home.path().join("blocked");
        std::fs::write(&blocked, "").unwrap();
        app.trash = Trash::open(Some(blocked.join("recently-deleted.json")), Utc::now()).0;
        let uid = app.tasks[0].uid.clone();
        let list = app.tasks[0].list.clone();
        let count = app.tasks.len();
        app.delete_uid(&uid);
        let _ = app.delete_list(&list);
        assert_eq!(app.tasks.len(), count);
        assert!(app.lists.iter().any(|l| l.id == list));
        assert_eq!(app.undoes(), None);
        app.worker.drain();
        assert_eq!(app.worker.queued(), 0);
    }

    #[test]
    fn a_restore_into_a_list_that_is_gone_goes_to_the_default_list() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let gone = app
            .lists
            .iter()
            .find(|l| l.name == "Garden")
            .unwrap()
            .id
            .clone();
        let target = app
            .lists
            .iter()
            .find(|l| l.name == "Work")
            .unwrap()
            .id
            .clone();
        app.settings.default_list = Some(target.clone());
        let uid = app
            .tasks
            .iter()
            .find(|t| t.list == gone)
            .unwrap()
            .uid
            .clone();
        let _ = app.delete_list(&gone);
        let id = app
            .deleted
            .iter()
            .find(|e| e.tasks[0].uid == uid)
            .unwrap()
            .id
            .clone();
        let _ = app.update(Message::Restore(id.clone()));
        app.worker.drain();
        let rx = crate::worker::take_answers().unwrap();
        while let Ok(done) = rx.try_recv() {
            let _ = app.stored(done);
        }
        assert_eq!(app.task(&uid).expect("restored").list, target);
        assert!(app.deleted.iter().all(|e| e.id != id));
    }
}
