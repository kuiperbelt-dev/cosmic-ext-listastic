//! The order of the lists in the sidebar, which a drag changes. Each account keeps its own lists together.

use super::App;
use reminders_core::TaskList;
use reminders_core::store::LOCAL_ACCOUNT;

/// A list being dragged. `moved` is set once it has changed places, so the release does not also open it.
pub struct ListDrag {
    pub id: String,
    pub moved: bool,
}

impl App {
    /// The account whose heading a list is under: its name, and the UID that tells two accounts of one name apart.
    /// This computer is one heading, also with a list in it that has a password of its own.
    pub fn list_group<'a>(&'a self, l: &'a TaskList) -> (&'a str, &'a str) {
        let uid = if l.account == LOCAL_ACCOUNT {
            ""
        } else {
            self.list_accounts.get(&l.id).map_or("", String::as_str)
        };
        (&l.account, uid)
    }

    /// Puts the lists of each account in the order they were dragged into. New ones come last.
    pub(super) fn order_lists(&mut self) {
        let mut lists = std::mem::take(&mut self.lists);
        let order = &self.settings.list_order;
        for group in lists.chunk_by_mut(|a, b| self.list_group(a) == self.list_group(b)) {
            group.sort_by_key(|l| order.iter().position(|o| *o == l.id).unwrap_or(usize::MAX));
        }
        self.lists = lists;
    }

    /// The pointer is over the row of the list at `slot`: the dragged list takes that place. Naming the place, not the
    /// list in it, makes the same event twice harmless.
    pub(super) fn drag_list_to(&mut self, slot: usize) {
        let Some(drag) = &self.list_drag else {
            return;
        };
        let Some(from) = self.lists.iter().position(|l| l.id == drag.id) else {
            return;
        };
        let same_account = self
            .lists
            .get(slot)
            .is_some_and(|l| self.list_group(l) == self.list_group(&self.lists[from]));
        if from == slot || !same_account {
            return;
        }
        let l = self.lists.remove(from);
        self.lists.insert(slot, l);
        if let Some(d) = self.list_drag.as_mut() {
            d.moved = true;
        }
        // Lists that are away for now, such as those of an account that is signed out, keep their order.
        let mut order: Vec<String> = self.lists.iter().map(|l| l.id.clone()).collect();
        let away = std::mem::take(&mut self.settings.list_order);
        order.extend(away.into_iter().filter(|o| self.list_of(o).is_none()));
        self.settings.list_order = order;
    }

    pub(super) fn list_drag_end(&mut self) {
        if self.list_drag.take().is_some_and(|d| d.moved) {
            self.save_settings();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{HOME, demo};
    use crate::app::{Message, Nav};
    use cosmic::Application;
    use reminders_core::Caps;

    fn list(id: &str, account: &str) -> TaskList {
        TaskList {
            id: id.into(),
            name: id.into(),
            color: None,
            account: account.into(),
            caps: Caps::FULL,
            sections: Vec::new(),
        }
    }

    fn ids(app: &App) -> Vec<&str> {
        app.lists.iter().map(|l| l.id.as_str()).collect()
    }

    fn app() -> (tempfile::TempDir, App) {
        let (home, mut app) = demo();
        app.lists = vec![
            list("a", LOCAL_ACCOUNT),
            list("b", LOCAL_ACCOUNT),
            list("c", LOCAL_ACCOUNT),
            list("x", "Example"),
            list("y", "Example"),
        ];
        (home, app)
    }

    #[test]
    fn a_dragged_list_takes_each_place_it_passes_and_the_release_does_not_open_it() {
        let _home = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_dir, mut app) = app();
        let before = app.nav.clone();
        let _ = app.update(Message::ListPress("a".into()));
        let _ = app.update(Message::DragList("b".into(), 1));
        assert_eq!(ids(&app), ["b", "a", "c", "x", "y"]);
        let _ = app.update(Message::DragList("b".into(), 1));
        assert_eq!(ids(&app), ["b", "a", "c", "x", "y"], "the same event twice");
        let _ = app.update(Message::DragList("c".into(), 2));
        assert_eq!(ids(&app), ["b", "c", "a", "x", "y"]);
        let _ = app.update(Message::Nav(Nav::List("a".into())));
        assert!(app.nav == before);
        let _ = app.update(Message::DragEnd);
        let _ = app.update(Message::Nav(Nav::List("a".into())));
        assert!(app.nav == Nav::List("a".into()));
        assert_eq!(app.settings.list_order, ["b", "c", "a", "x", "y"]);
    }
}
