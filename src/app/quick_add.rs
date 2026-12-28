//! Quick add: what it would save and saving it.

use super::*;
use cosmic::widget::text_editor::{Action, Content, Motion};

/// A line quick add has sent to the store.
pub(super) struct Adding {
    job: usize,
    list: String,
    line: String,
    /// The phrases of the line that were turned back into text.
    plain: Vec<String>,
}

/// Whether the error of a write means that the server could not be reached.
fn unanswered(error: &str) -> bool {
    // GIO's connection errors, as EDS passes them on, and its own words for a server out of reach.
    [
        "g_2dio_2derror",
        "g_2dresolver",
        "g_2dtls",
        "RepositoryOffline",
        "OfflineUnavailable",
    ]
    .iter()
    .any(|code| error.contains(code))
}
use reminders_core::{plan, quick};

/// The click at byte `column` of line `line`: the phrase there goes into `plain`, or comes out of it.
fn toggle_plain(
    plain: &mut Vec<String>,
    text: &str,
    now: chrono::NaiveDateTime,
    line: usize,
    column: usize,
) {
    let Some(on) = text.split('\n').nth(line) else {
        return;
    };
    let found = on.to_ascii_lowercase();
    let held = plain.iter().position(|p| {
        found
            .match_indices(p.as_str())
            .any(|(i, _)| (i..i + p.len()).contains(&column))
    });
    if let Some(i) = held {
        plain.remove(i);
        return;
    }
    let parts = quick::line_parts_plain(text, now, plain);
    let hit = parts
        .get(line)
        .and_then(|p| p.iter().find(|p| p.range.contains(&column)));
    if let Some(phrase) = hit.and_then(|p| on.get(p.range.clone())) {
        plain.push(phrase.to_lowercase());
    }
}

impl App {
    /// The default list from the settings.
    pub fn default_list(&self) -> Option<&TaskList> {
        self.settings.default_for(&self.lists)
    }

    /// The list on screen: none for a smart list or search results.
    pub(crate) fn open_list(&self) -> Option<&str> {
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

    /// What quick add would save: each reminder with the list it goes to. In Today, one with no date is due
    /// today, so that it stays in view.
    pub fn quick_previews(&self) -> Vec<QuickPreview<'_>> {
        let Some(text) = self.quick_text() else {
            return Vec::new();
        };
        let mut planned = plan::plan_plain(
            &text,
            &self.quick_plain,
            self.now,
            &self.lists,
            &self.settings,
            self.open_list(),
        );
        if self.nav == Nav::Smart(SmartList::Today) && self.search.is_empty() {
            for p in &mut planned {
                if p.q.due.is_none() && !p.q.bad_date {
                    p.q.due = Some(Due::Date(self.now.date()));
                }
            }
        }
        planned
    }

    pub(super) fn quick_open(&mut self) -> Task<Message> {
        // Recently deleted has no place to add to.
        if self.nav == Nav::Deleted {
            self.nav = Nav::Smart(SmartList::Today);
        }
        if self.quick.is_none() {
            self.quick = Some(self.quick_kept.take().unwrap_or_default());
        }
        cosmic::widget::text_input::focus(self.quick_id.clone())
    }

    /// A click in the editor: on a colored word it turns the phrase back into text, and on such a phrase it
    /// lets it be read again.
    pub(super) fn quick_action(&mut self, action: Action) {
        let click = matches!(action, Action::Click(_));
        let Some(content) = self.quick.as_mut() else {
            return;
        };
        content.perform(action);
        if !click {
            return;
        }
        let at = content.cursor().position;
        if let Some(text) = self.quick_text() {
            toggle_plain(&mut self.quick_plain, &text, self.now, at.line, at.column);
        }
    }

    /// Closes quick add. A line not yet added is there again when it next opens.
    pub(super) fn quick_close(&mut self) {
        let Some(typed) = self.quick.take() else {
            return;
        };
        if !typed.text().trim().is_empty() {
            self.quick_kept = Some(typed);
        }
    }

    /// What the store said of one line. Once every line has answered, the ones it did not take are put back
    /// into quick add, before anything typed since.
    pub(super) fn added_answer(&mut self, job: usize, error: Option<&str>) -> Task<Message> {
        let Some(at) = self.adding.iter().position(|a| a.job == job) else {
            return Task::none();
        };
        let Adding {
            list, line, plain, ..
        } = self.adding.remove(at);
        match error {
            None => {
                self.unreached.remove(&list);
            }
            Some(e) => {
                // A list with no account is stored on this computer and has no server.
                let remote = self.list_accounts.contains_key(&list) && unanswered(e);
                self.quick_failed = Some(match self.list_of(&list) {
                    Some(l) if remote => fl!("quick-no-answer", name = l.name.clone()),
                    _ => fl!("quick-not-saved"),
                });
                if remote {
                    self.unreached.insert(list);
                }
                self.returned.push(line);
                self.quick_plain.extend(plain);
            }
        }
        if !self.adding.is_empty() || self.returned.is_empty() {
            return Task::none();
        }
        let typed = self
            .quick
            .take()
            .or_else(|| self.quick_kept.take())
            .map(|c| c.text())
            .unwrap_or_default();
        let mut lines = std::mem::take(&mut self.returned);
        if !typed.trim().is_empty() {
            lines.push(typed.trim_end_matches('\n').to_string());
        }
        let mut content = Content::with_text(&lines.join("\n"));
        content.perform(Action::Move(Motion::DocumentEnd));
        self.quick = Some(content);
        cosmic::widget::text_input::focus(self.quick_id.clone())
    }

    pub(super) fn quick_submit(&mut self) -> Task<Message> {
        let previews = self.quick_previews();
        if previews.is_empty() || previews.iter().any(|p| p.q.title.is_empty()) {
            return Task::none();
        }
        // One line each when several are added, so that only what was not stored comes back.
        let text = self.quick_text().unwrap_or_default();
        let lines: Vec<String> = match previews.len() {
            1 => vec![text],
            _ => text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_string)
                .collect(),
        };
        let mut made: Vec<(Vec<Reminder>, String, String)> = Vec::new();
        for (p, line) in previews.into_iter().zip(lines) {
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
            let of_line = plan::reminders(&p.q, &list.id);
            made.push((of_line, list.id.clone(), line));
        }
        self.flush();
        let last = made.last().map(|(of_line, ..)| of_line[0].uid.clone());
        self.quick_failed = None;
        if let Some((_, list, _)) = made.last() {
            self.settings.last_list = Some(list.clone());
            self.save_settings();
        }
        let plain = std::mem::take(&mut self.quick_plain);
        for (of_line, list, line) in made {
            self.tasks.extend(of_line.iter().cloned());
            let job = self.save_added(of_line);
            self.adding.push(Adding {
                job,
                list,
                line,
                plain: plain.clone(),
            });
        }
        // Ready for the next line. No row is selected, so that no key meant for it acts on one.
        self.quick = Some(Content::new());
        self.set_selected(None);
        self.added = last;
        self.shows += 1;
        cosmic::widget::text_input::focus(self.quick_id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{HOME, demo};
    use cosmic::Application;
    use cosmic::widget::text_editor::{Action, Edit};

    fn type_in(app: &mut App, text: &str) {
        let paste = Edit::Paste(std::sync::Arc::new(text.to_string()));
        let _ = app.update(Message::QuickAction(Action::Edit(paste)));
    }

    fn titled<'a>(app: &'a App, title: &str) -> Option<&'a Reminder> {
        app.tasks.iter().find(|t| t.title == title)
    }

    #[test]
    fn a_line_the_server_did_not_take_comes_back_with_its_list() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let _ = app.update(Message::QuickOpen);
        let list = app.quick_target().unwrap().clone();
        app.list_accounts.insert(list.id.clone(), "acct".into());
        type_in(&mut app, "buy stamps\nbuy glue");
        let _ = app.update(Message::QuickSubmit);
        // Written in Today, it stays in view.
        let today = Due::Date(app.now.date());
        assert_eq!(titled(&app, "buy stamps").unwrap().due, Some(today));
        type_in(&mut app, "typed since");
        let jobs: Vec<usize> = app.adding.iter().map(|a| a.job).collect();
        let refused = "save: org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code39";
        for job in jobs {
            let _ = app.added_answer(job, Some(refused));
        }
        assert_eq!(
            app.quick_text().as_deref(),
            Some("buy stamps\nbuy glue\ntyped since")
        );
        assert!(app.unreached.contains(&list.id));
        let said = app.quick_failed.clone().unwrap();
        assert!(
            said.contains("does not answer") && said.contains(&list.name),
            "{said}"
        );
        // Taken the next time: the mark goes.
        let _ = app.update(Message::QuickSubmit);
        assert_eq!(app.quick_failed, None);
        let jobs: Vec<usize> = app.adding.iter().map(|a| a.job).collect();
        for job in jobs {
            let _ = app.added_answer(job, None);
        }
        assert!(app.unreached.is_empty());
    }

    #[test]
    fn a_typed_time_alerts_also_in_a_list_that_keeps_only_dates() {
        let _one = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, mut app) = demo();
        let _ = app.update(Message::QuickOpen);
        let id = app.quick_target().unwrap().id.clone();
        let list = app.lists.iter_mut().find(|l| l.id == id).unwrap();
        list.caps = reminders_core::Caps::DATE_ONLY;
        type_in(&mut app, "pay the rent 9am");
        let _ = app.update(Message::QuickSubmit);
        assert_eq!(titled(&app, "pay the rent").unwrap().notify, Some(0));
    }
}
