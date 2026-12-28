//! The right-click menus of a reminder's row and of a list's row, and the Edit menu's list entries.

use super::*;

/// What a right-click menu acts on: the row it was opened on.
#[derive(Default)]
pub struct Context {
    /// The reminder.
    pub row: Option<String>,
    /// The list.
    pub list: Option<String>,
    /// A menu is up, which marks its row.
    pub open: bool,
}

/// What a row's menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowAction {
    Check,
    Flag,
    /// To the list at this place among those that can be written to.
    Move(usize),
    Copy,
    Delete,
}

impl App {
    pub(super) fn row_action(&mut self, a: RowAction) -> Task<Message> {
        let Some(uid) = self.context.row.clone().filter(|u| self.task(u).is_some()) else {
            return Task::none();
        };
        match a {
            RowAction::Check => self.check(&uid),
            RowAction::Flag => self.edit(&uid, |t| t.flagged = !t.flagged),
            RowAction::Move(i) => {
                let target = self.lists.iter().filter(|l| l.caps.writable).nth(i);
                if let Some(target) = target.map(|l| l.id.clone()) {
                    self.move_to_list(&uid, &target);
                }
            }
            RowAction::Copy => return self.copy_reminder(&uid),
            RowAction::Delete if self.selected.as_ref() == Some(&uid) => self.delete_selected(),
            RowAction::Delete => {
                self.delete_uid(&uid);
            }
        }
        Task::none()
    }

    pub(super) fn copy_selected(&mut self) -> Task<Message> {
        match self.selected.clone() {
            Some(uid) => self.copy_reminder(&uid),
            None => Task::none(),
        }
    }

    fn copy_reminder(&mut self, uid: &str) -> Task<Message> {
        let Some(t) = self.task(uid) else {
            return Task::none();
        };
        let copied = crate::copy::copied(t, self.now, self.h24);
        let write = cosmic::iced::clipboard::write_data(copied);
        Task::batch([write, self.toast(fl!("copied"))])
    }

    /// Whether the list can be deleted: it takes changes, has been read and is not one the account keeps.
    pub(crate) fn deletable(&self, list: &str) -> bool {
        self.changeable(list) && !self.kept.contains(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{HOME, demo};

    #[test]
    fn a_rows_menu_acts_on_its_row_not_on_the_selected_one() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let open: Vec<String> = app
            .tasks
            .iter()
            .filter(|t| t.is_open() && !t.flagged && t.parent.is_none())
            .map(|t| t.uid.clone())
            .collect();
        let (picked, clicked) = (open[0].clone(), open[1].clone());
        app.selected = Some(picked.clone());
        let _ = app.update_inner(Message::ContextRow(clicked.clone()));
        let _ = app.row_action(RowAction::Flag);
        assert!(app.task(&clicked).unwrap().flagged);
        assert!(!app.task(&picked).unwrap().flagged);
        let _ = app.row_action(RowAction::Delete);
        assert!(app.task(&clicked).is_none());
        assert_eq!(app.selected, Some(picked));
    }
}
