//! The known window states `LISTASTIC_SCENE` sets up for screenshots.

use super::*;

impl App {
    /// `LISTASTIC_SCENE` puts the window in a known state for screenshots; unset means normal start.
    pub(super) fn apply_scene(&mut self) -> Task<Message> {
        let Some(scene) = std::env::var("LISTASTIC_SCENE").ok() else {
            return Task::none();
        };
        let list = |app: &App, name: &str| {
            app.lists
                .iter()
                .find(|l| l.name == name)
                .map(|l| l.id.clone())
        };
        let pick = |app: &App, title: &str| {
            app.tasks
                .iter()
                .find(|t| t.title == title)
                .map(|t| t.uid.clone())
        };
        match scene.as_str() {
            "today" => {}
            "list-detail" => {
                if let Some(id) = list(self, "Home") {
                    self.nav = Nav::List(id);
                }
                self.set_selected(pick(self, "Regrout the shower"));
                self.subtask_text = "Return the tile saw".into();
            }
            "row-edit" => {
                if let Some(id) = list(self, "Home") {
                    self.nav = Nav::List(id);
                }
                if let Some(uid) = pick(self, "Return the tile saw") {
                    return self.edit_start(&uid);
                }
            }
            "list-drawer" => {
                if let Some(id) = list(self, "Home") {
                    self.nav = Nav::List(id.clone());
                    return self.list_open(&id);
                }
            }
            "section-new" => {
                if let Some(id) = list(self, "Home") {
                    self.nav = Nav::List(id);
                    self.section_text = Some("Garage".into());
                }
            }
            "paste-list" => {
                self.quick = Some(Content::with_text(
                    "Buy stamps tomorrow\nCall the plumber friday 9am !!\nRenew passport dec 31 #home\nWater the ferns every 3 days",
                ));
                return widget::text_input::focus(self.quick_id.clone());
            }
            "quick-add" => {
                self.quick = Some(Content::with_text(
                    "Call dentist tomorrow 9am every 6 months !! #personal *",
                ));
                return widget::text_input::focus(self.quick_id.clone());
            }
            "quick-add-google" => {
                self.quick = Some(Content::with_text("Call mom tomorrow 5pm !! #personal"));
                return widget::text_input::focus(self.quick_id.clone());
            }
            "migrate" => {
                self.migrate = migrate::pending_offer(&crate::data_dir()).map(MigrateState::Offer);
                return self.dialog_opened();
            }
            "migrate-working" => {
                self.migrate =
                    migrate::pending_offer(&crate::data_dir()).map(MigrateState::Working);
            }
            "migrate-failed" => {
                self.migrate = Some(MigrateState::Failed("write".into()));
                return self.dialog_opened();
            }
            "accounts-missing" => {
                self.accounts_missing = true;
                return self.dialog_opened();
            }
            "settings" => return self.open_drawer(Drawer::Settings),
            "shortcuts" => return self.open_drawer(Drawer::Shortcuts),
            "about" => return self.open_drawer(Drawer::About),
            "first-run" => self.tasks.clear(),
            "no-lists" => {
                self.tasks.clear();
                self.lists.clear();
            }
            "search" => self.search = "shower".into(),
            "search-none" => self.search = "zeppelin".into(),
            "lists" => self.sidebar_open = true,
            "section-edit" => {
                if let Some(id) = list(self, "Home") {
                    self.nav = Nav::List(id);
                    return self.section_edit_open("Kitchen".into());
                }
            }
            "long" => {
                let long = "Ask the neighbors whether the fence between the two gardens can be painted before the frost";
                if let Some(id) = list(self, "Home") {
                    self.nav = Nav::List(id.clone());
                    if let Some(l) = self.lists.iter_mut().find(|l| l.id == id) {
                        l.name = "Home, garden and everything around the house".into();
                    }
                }
                if let Some(uid) = pick(self, "Regrout the shower") {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
                        t.title = long.into();
                    }
                    self.set_selected(Some(uid));
                }
            }
            _ => cosmic_ext_log::debug!("unknown-scene", "unknown scene"),
        }
        Task::none()
    }
}
