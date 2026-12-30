//! What the window does when it is asked from outside to show a reminder or a search.

use super::*;
use crate::searching::result_id;

impl App {
    pub(super) fn asked(&mut self, ask: Ask) -> Task<Message> {
        self.drawer = None;
        self.sidebar_open = false;
        match ask {
            Ask::Reminder(id) => {
                self.wanted = Some(id);
                self.look_for_wanted()
            }
            Ask::Search(words) => {
                self.wanted = None;
                self.set_selected(None);
                self.search = words.join(" ");
                self.find()
            }
        }
    }

    /// Shows the reminder asked for once it is here. It is given up when every list has answered without it, or when
    /// the person has moved on in the meantime.
    pub(super) fn look_for_wanted(&mut self) -> Task<Message> {
        let Some(id) = &self.wanted else {
            return Task::none();
        };
        let Some(t) = self
            .tasks
            .iter()
            .find(|t| result_id(&t.list, &t.uid) == *id)
        else {
            if !self.loading() {
                self.wanted = None;
            }
            return Task::none();
        };
        let (uid, list, section, done) = (
            t.uid.clone(),
            t.list.clone(),
            t.section.clone(),
            t.completed.is_some(),
        );
        self.wanted = None;
        let nav = self.show_list(&list, section, done);
        // The window knows a reminder by its UID alone and takes the first. Where that one is in another list, this
        // one's list is shown with nothing selected, never the other reminder's details.
        if self.task(&uid).is_some_and(|first| first.list == list) {
            self.set_selected(Some(uid));
            self.shows += 1;
        }
        nav
    }

    /// Opens the list with the place of one of its reminders unfolded.
    pub(super) fn show_list(
        &mut self,
        list: &str,
        section: Option<String>,
        done: bool,
    ) -> Task<Message> {
        let nav = self.update_inner(Message::Nav(Nav::List(list.to_string())));
        if done {
            self.completed_shown.insert(list.to_string());
        }
        if let Some(section) = section {
            self.settings.folded.remove(&(list.to_string(), section));
        }
        nav
    }
}
