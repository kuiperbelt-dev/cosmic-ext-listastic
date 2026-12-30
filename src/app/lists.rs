//! Creating, renaming, recoloring and deleting lists, with undo for a delete.

use cosmic::app::Task;
use cosmic::widget;
use cosmic::widget::toaster::Toast;
use reminders_core::colors::PALETTE;
use reminders_core::{Task as Reminder, TaskList};
use std::time::Duration;

use super::{App, Message};
use crate::fl;
use crate::worker::{Output, What, forget, keep_dates, trash_failed};

/// How long the toast with Undo stays up.
pub(super) const UNDO_FOR: Duration = Duration::from_secs(15);

/// The list drawer's fields. `id` is `None` while a new list is being made.
#[derive(Clone, Debug, PartialEq)]
pub struct ListEdit {
    pub id: Option<String>,
    pub name: String,
    pub color: Option<String>,
    /// Quick add saves here when no list is typed.
    pub default: bool,
}

/// A deleted list and its reminders, kept so Undo can put them back.
pub struct DeletedList {
    list: TaskList,
    tasks: Vec<Reminder>,
}

impl DeletedList {
    pub(super) fn is_in(&self, lists: &[TaskList]) -> bool {
        lists.iter().any(|l| l.id == self.list.id)
    }
}

/// A list's name as it is stored: single spaces, none at the ends.
fn one_spaced(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl App {
    fn show_drawer(&mut self, e: ListEdit) -> Task<Message> {
        self.save_list_edit();
        self.mixing = None;
        self.drawer = None;
        self.list_edit = Some(e);
        widget::text_input::focus(self.list_name_id.clone())
    }

    pub fn list_new(&mut self) -> Task<Message> {
        let color = Some(PALETTE[6].1.to_string());
        self.show_drawer(ListEdit {
            id: None,
            name: String::new(),
            color,
            default: false,
        })
    }

    pub fn list_open(&mut self, id: &str) -> Task<Message> {
        let Some(l) = self.list_of(id).cloned() else {
            return Task::none();
        };
        let default = self.default_list().is_some_and(|t| t.id == l.id);
        self.show_drawer(ListEdit {
            id: Some(l.id),
            name: l.name,
            color: l.color,
            default,
        })
    }

    /// Closes the list drawer. A list's changes are kept, as every drawer keeps its changes; a new list
    /// that was named but not added can be taken up again from the toast.
    pub fn list_drawer_close(&mut self) {
        if let Some(e) = self.list_edit.as_ref()
            && e.id.is_none()
            && !e.name.trim().is_empty()
        {
            let n = self.dropped_lists.add(e.clone());
            self.push_toast(
                Toast::new(fl!("list-not-added"))
                    .action(fl!("undo"), move |id| Message::ListReopen(id, n))
                    .duration(UNDO_FOR),
            );
        }
        self.save_list_edit();
        self.close_list_drawer();
    }

    fn close_list_drawer(&mut self) {
        self.list_edit = None;
        self.mixing = None;
    }

    /// Opens the drawer on a new list that was closed before it was added.
    pub fn list_reopen(&mut self, n: u64) -> Task<Message> {
        match self.dropped_lists.take(n) {
            Some(e) => self.show_drawer(e),
            None => Task::none(),
        }
    }

    /// Stores what the drawer changed on an existing list. An empty name keeps the old one.
    pub fn save_list_edit(&mut self) {
        let Some(e) = self.list_edit.clone() else {
            return;
        };
        let Some(id) = e.id.clone() else {
            return;
        };
        if self.stale.contains(&id) {
            return;
        }
        let Some(l) = self
            .lists
            .iter_mut()
            .find(|l| l.id == id && l.caps.writable)
        else {
            return;
        };
        let name = Some(one_spaced(&e.name))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| l.name.clone());
        let color = e.color.clone();
        let changed = l.name != name || l.color != color;
        l.name = name.clone();
        l.color = color.clone();
        if e.default && self.default_list().is_none_or(|l| l.id != id) {
            self.set_default_list(Some(id.clone()));
        }
        if changed {
            self.worker.submit(What::ListEdit, move |s| {
                s.rename_list(&id, &name)?;
                s.set_list_color(&id, color.as_deref())?;
                Ok(Output::Nothing)
            });
        }
    }

    /// The drawer's main button, and Enter in its name field.
    pub fn list_save(&mut self) -> Task<Message> {
        let Some(e) = self.list_edit.clone() else {
            return Task::none();
        };
        let name = one_spaced(&e.name);
        if name.is_empty() {
            return Task::none();
        }
        match e.id {
            None => {
                let color = e.color.clone();
                self.new_list_default = e.default;
                self.worker.submit(What::ListCreate, move |s| {
                    s.create_list(&name, color.as_deref()).map(Output::List)
                });
                self.worker.reload();
                self.close_list_drawer();
                self.set_selected(None);
            }
            Some(_) => {
                self.save_list_edit();
                self.close_list_drawer();
            }
        }
        Task::none()
    }

    /// The drawer's Delete list.
    pub fn list_delete(&mut self) -> Task<Message> {
        match self.list_edit.as_ref().and_then(|e| e.id.clone()) {
            Some(id) => self.delete_list(&id),
            None => Task::none(),
        }
    }

    pub fn delete_list(&mut self, id: &str) -> Task<Message> {
        let id = id.to_string();
        let Some(list) = self.list_of(&id).cloned() else {
            return Task::none();
        };
        // Undo could only put back what has been read.
        if self.stale.contains(&id) || self.kept.contains(&id) {
            return Task::none();
        }
        let tasks: Vec<Reminder> = self
            .tasks
            .iter()
            .filter(|t| t.list == id)
            .cloned()
            .collect();
        let Some(ids) = self.keep_deleted(&tasks) else {
            return Task::none();
        };
        cosmic_ext_log::debug!(
            "list-deleted",
            "a list with {} reminders was deleted",
            tasks.len()
        );
        self.lists.retain(|l| l.id != id);
        self.tasks.retain(|t| t.list != id);
        self.fix_nav();
        let list_id = id.clone();
        let target = id.clone();
        let trash = self.trash.clone();
        let uids: Vec<String> = tasks.iter().map(|t| t.uid.clone()).collect();
        let doomed = tasks.clone();
        let job = self.worker.submit(What::ListDelete, move |s| {
            let deleted = (doomed.iter())
                .try_for_each(|t| keep_dates(s, &trash, &ids, t))
                .and_then(|()| s.delete_list(&target));
            if deleted.is_err() && trash.not_deleted(s, &ids, &target, &uids).is_err() {
                trash_failed();
            }
            deleted?;
            Ok(Output::Nothing)
        });
        let name = list.name.clone();
        let n = self.deleted_lists.add(DeletedList { list, tasks });
        self.deleting.insert(job, (n, name));
        if self
            .list_edit
            .as_ref()
            .is_some_and(|e| e.id.as_deref() == Some(&list_id))
        {
            self.close_list_drawer();
        }
        self.set_selected(None);
        Task::none()
    }

    /// The answer to a list delete: only one that happened is announced, with its Undo.
    pub(super) fn list_deleted(&mut self, job: usize, gone: bool) {
        let Some((n, name)) = self.deleting.remove(&job) else {
            return;
        };
        if !gone {
            return;
        }
        self.push_toast(
            Toast::new(fl!("list-deleted", name = name))
                .action(fl!("undo"), move |id| Message::ListUndo(id, n))
                .duration(UNDO_FOR),
        );
    }

    /// Puts a deleted list back with its reminders and section order.
    pub fn list_undo(&mut self, n: u64) -> Task<Message> {
        let Some(d) = self.deleted_lists.take(n) else {
            return Task::none();
        };
        let trash = self.trash.clone();
        let uids: Vec<String> = d.tasks.iter().map(|t| t.uid.clone()).collect();
        let ids = trash.holding(&uids);
        self.worker.submit(What::ListUndo, move |s| {
            let id = s.create_list(&d.list.name, d.list.color.as_deref())?;
            s.set_list_sections(&id, &d.list.sections)?;
            // One that cannot be stored whole does not keep the others from coming back.
            let mut saved = Ok(());
            let mut stored = Vec::new();
            for t in &d.tasks {
                let mut t = t.clone();
                t.list = id.clone();
                let r = s.save(&t);
                if r.is_ok() {
                    stored.push(t.uid);
                }
                saved = saved.and(r);
            }
            forget(&trash, &ids, &stored);
            saved.map(|()| Output::List(id))
        });
        self.worker.reload();
        self.set_selected(None);
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lists_changes_act_without_a_save_button() {
        use crate::app::testing::{HOME, demo};
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let id = app.lists[0].id.clone();
        let _ = app.list_open(&id);
        let _ = app.update_inner(Message::ListColor("#123456".into()));
        assert_eq!(app.lists[0].color.as_deref(), Some("#123456"));
        let _ = app.update_inner(Message::ListName("Renamed".into()));
        let _ = app.update_inner(Message::ListFlush(app.list_name_seq));
        assert_eq!(app.lists[0].name, "Renamed");
        let _ = app.update_inner(Message::ListName("Closed at once".into()));
        let _ = app.update_inner(Message::DrawerClose);
        assert_eq!(app.lists[0].name, "Closed at once");
    }

    #[test]
    fn undo_of_a_list_delete_brings_back_its_reminders() {
        use crate::app::testing::{HOME, demo};
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let titles = |tasks: &[Reminder], list: &str| {
            let of_list = tasks.iter().filter(|t| t.list == list);
            let mut all: Vec<String> = of_list.map(|t| t.title.clone()).collect();
            all.sort();
            all
        };
        let id = app.lists[0].id.clone();
        let before = titles(&app.tasks, &id);
        assert!(!before.is_empty());
        let _ = app.delete_list(&id);
        let n = app.deleting.values().next().unwrap().0;
        let _ = app.list_undo(n);
        let answers = crate::worker::take_answers().unwrap();
        let mut last = false;
        while !last {
            let done = answers.recv_blocking().unwrap();
            last = app.worker.is_last(&done);
            let _ = app.stored(done);
        }
        let crate::app::Nav::List(back) = &app.nav else {
            panic!("the list that came back is open");
        };
        assert_eq!(titles(&app.tasks, back), before);
    }
}
