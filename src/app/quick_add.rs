//! Quick add: what it would save and saving it.

use super::*;
use reminders_core::plan;

impl App {
    /// The default list from the settings.
    pub fn default_list(&self) -> Option<&TaskList> {
        self.settings.default_for(&self.lists)
    }

    /// The list on screen: none for a smart list or search results.
    fn open_list(&self) -> Option<&str> {
        match &self.nav {
            Nav::List(id) if self.search.is_empty() => Some(id),
            _ => None,
        }
    }

    /// The list quick add saves a reminder with no `#list` to.
    pub fn quick_target(&self) -> Option<&TaskList> {
        plan::target(&self.lists, &self.settings, self.open_list())
    }

    /// The quick-add text, without the editor's trailing line break.
    pub fn quick_text(&self) -> Option<String> {
        let t = self.quick.as_ref()?.text();
        Some(t.strip_suffix('\n').unwrap_or(&t).to_string())
    }

    /// What quick add would save: each reminder with the list it goes to. The flag is false when a typed
    /// `#list` matches no writable list.
    pub fn quick_previews(&self) -> Vec<QuickPreview<'_>> {
        let Some(text) = self.quick_text() else {
            return Vec::new();
        };
        plan::plan(
            &text,
            self.now,
            &self.lists,
            &self.settings,
            self.open_list(),
        )
    }

    pub(super) fn quick_submit(&mut self) -> Task<Message> {
        let previews = self.quick_previews();
        if previews.is_empty() || previews.iter().any(|p| p.q.title.is_empty() || !p.found) {
            return Task::none();
        }
        let mut made: Vec<Reminder> = Vec::new();
        for p in previews {
            let Some(list) = p.list else {
                // While lists are still being read, the one it goes to may not be known.
                if self.loading() {
                    return Task::none();
                }
                return self.toast(fl!("no-writable-list"));
            };
            // The text stays in the field until the list has been read.
            if self.stale.contains(&list.id) {
                return Task::none();
            }
            made.extend(plan::reminders(&p.q, &list.id, list.caps.notify));
        }
        self.flush();
        let last = made
            .iter()
            .rev()
            .find(|t| t.parent.is_none())
            .map(|t| t.uid.clone());
        self.tasks.extend(made.iter().cloned());
        self.save_new(made);
        self.quick = None;
        self.set_selected(last);
        self.shows += 1;
        Task::none()
    }
}
