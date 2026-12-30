//! Keyboard movement, inline title editing, indent and outdent, and drag to reorder.

use cosmic::app::Task;
use cosmic::iced::Rectangle;
use cosmic::iced::advanced::widget::operation::{Focusable, Outcome};
use cosmic::iced::advanced::widget::{Id, Operation};
use cosmic::iced::core::keyboard::{Key, Modifiers, key::Named};
use cosmic::widget;
use reminders_core::outline;
use reminders_core::smart::{self, Section, SectionKey};
use reminders_core::{Task as Reminder, is_entry};

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use super::history::Kind;
use super::{App, Message, Nav};
use crate::fl;
use crate::keys::{self, Command, Group};
use crate::worker::{Output, What, each};

/// A row being dragged. `moved` is set once it has changed places, so the release does not also select it.
pub struct Drag {
    pub uid: String,
    pub moved: bool,
    /// The row the pointer entered last; entering it again without leaving is one event delivered twice.
    over: Option<String>,
    /// The sidebar list under the pointer; releasing there moves the reminder to it.
    pub list: Option<String>,
    /// The reminders that changed places on the way, as they were.
    before: Vec<Reminder>,
}

impl Drag {
    pub fn new(uid: String) -> Drag {
        Drag {
            uid,
            moved: false,
            over: None,
            list: None,
            before: Vec::new(),
        }
    }
}

/// A section's name being edited.
pub struct SectionEdit {
    pub list: String,
    pub old: String,
    pub text: String,
}

/// Finds the widget that has keyboard focus, answering `None` when no widget with an id does.
pub(super) struct FocusedId(pub(super) Option<Id>);

impl Operation<Option<Id>> for FocusedId {
    fn focusable(&mut self, id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused() && id.is_some() {
            self.0 = id.cloned();
        }
    }

    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<Id>>)) {
        operate(self);
    }

    fn finish(&self) -> Outcome<Option<Id>> {
        Outcome::Some(self.0.clone())
    }
}

/// Ids of the fields where typing happens; list keys leave them alone.
pub const TEXT_FIELDS: [&str; 6] = [
    "detail-title",
    "detail-notes",
    "detail-date",
    "detail-time",
    "detail-section",
    "detail-subtask",
];

/// The words of a search, as [`has_words`] takes them.
pub fn words(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_string).collect()
}

/// Whether every word is in the reminder's title or notes.
pub fn has_words(t: &Reminder, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let (title, notes) = (fold(&t.title), fold(&t.notes));
    words
        .iter()
        .all(|w| title.contains(w.as_str()) || notes.contains(w.as_str()))
}

/// The reminders a search for `words` shows, as places in `tasks`: the open ones first, otherwise in the tasks' own
/// order.
pub fn search_hits(tasks: &[Reminder], words: &[String]) -> Vec<usize> {
    let mut hits: Vec<usize> = (0..tasks.len())
        .filter(|&i| has_words(&tasks[i], words))
        .collect();
    hits.sort_by_key(|&i| tasks[i].completed.is_some());
    hits
}

/// Text as search compares it: lowercase, without accents.
fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

impl App {
    fn is_text_field(&self, id: &Id) -> bool {
        [
            &self.quick_id,
            &self.search_id,
            &self.edit_id,
            &self.section_id,
            &self.section_edit_id,
            &self.list_name_id,
        ]
        .contains(&id)
            || TEXT_FIELDS.iter().any(|n| *id == Id::new(*n))
    }

    /// The sections the open view shows, and whether rows carry their list name.
    pub fn view_sections(&self) -> (Vec<Section>, bool) {
        let words = words(&self.search);
        if !words.is_empty() {
            let rows: Vec<smart::Row> = search_hits(&self.tasks, &words)
                .into_iter()
                .map(|index| smart::Row { index, depth: 0 })
                .collect();
            let s = if rows.is_empty() {
                vec![]
            } else {
                vec![Section {
                    key: SectionKey::Plain,
                    rows,
                }]
            };
            return (s, true);
        }
        match &self.nav {
            // Its rows are not reminders of the lists.
            Nav::Deleted => (Vec::new(), false),
            Nav::Smart(s) => (
                smart::smart_sections(*s, &self.tasks_in_view(), self.now),
                true,
            ),
            Nav::List(id) => {
                let order = self
                    .list_of(id)
                    .map(|l| l.sections.clone())
                    .unwrap_or_default();
                (
                    smart::list_sections(
                        &self.tasks_in_view(),
                        id,
                        self.completed_shown.contains(id),
                        &order,
                    ),
                    false,
                )
            }
        }
    }

    pub fn section_is_folded(&self, key: &SectionKey) -> bool {
        if *key == SectionKey::Overdue {
            return self.settings.overdue_folded;
        }
        match (&self.nav, key) {
            (Nav::List(id), SectionKey::Named(n)) => {
                self.settings.folded.contains(&(id.clone(), n.clone()))
            }
            _ => false,
        }
    }

    /// The uids of the rows on screen, top to bottom.
    pub fn visible_uids(&self) -> Vec<String> {
        self.view_sections()
            .0
            .iter()
            .filter(|s| !self.section_is_folded(&s.key))
            .flat_map(|s| s.rows.iter().map(|r| self.tasks[r.index].uid.clone()))
            .collect()
    }

    /// Whether the open view is a list, where rows can be moved and nested.
    pub fn in_list_view(&self) -> bool {
        self.search.is_empty() && matches!(self.nav, Nav::List(_))
    }

    /// Saves the tasks an outline change returned and takes them into the view.
    fn apply(&mut self, mut changed: Vec<Reminder>) {
        // A series' entry has no place in an outline, its own or another's.
        changed.retain(|c| !is_entry(&c.uid) && !c.parent.as_deref().is_some_and(is_entry));
        changed.retain(|c| !self.task_locked(&c.uid));
        if changed.is_empty() {
            return;
        }
        for c in &changed {
            if let Some(slot) = self.tasks.iter_mut().find(|t| t.uid == c.uid) {
                *slot = c.clone();
            }
        }
        self.save_changed(changed);
    }

    fn focus_edit(&self) -> Task<Message> {
        widget::text_input::focus(self.edit_id.clone())
    }

    pub fn edit_start(&mut self, uid: &str) -> Task<Message> {
        let Some(list) = self.task(uid).map(|t| t.list.clone()) else {
            return Task::none();
        };
        // A list not read yet can be looked at: the row is selected, not edited.
        if self.stale.contains(&list) {
            self.set_selected(Some(uid.to_string()));
            return Task::none();
        }
        self.set_selected(Some(uid.to_string()));
        self.edit_title = self.task(uid).map(|t| t.title.clone()).unwrap_or_default();
        self.editing = Some(uid.to_string());
        self.core.set_keyboard_nav(false);
        self.focus_edit()
    }

    /// Leaves title editing; a reminder left without a title is removed.
    pub fn edit_done(&mut self) {
        let Some(uid) = self.editing.take() else {
            return;
        };
        self.core.set_keyboard_nav(true);
        let empty = self.title_is_empty(&uid);
        if !empty {
            self.flush();
            return;
        }
        self.unsaved = None;
        // Undo brings it back with the title it had.
        self.put_title_back(&uid);
        self.delete_uid(&uid);
    }

    fn title_is_empty(&self, uid: &str) -> bool {
        self.task(uid).is_some_and(|t| t.title.trim().is_empty())
    }

    fn put_title_back(&mut self, uid: &str) {
        let title = self.edit_title.clone();
        if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
            t.title = title;
        }
    }

    /// Ends title editing because the window goes: a new row left empty is removed, and an emptied title is
    /// put back, as there is no Undo any more.
    pub(super) fn leave_title(&mut self) {
        let Some(uid) = self.editing.take() else {
            return;
        };
        if !self.title_is_empty(&uid) {
            return;
        }
        if self.edit_title.trim().is_empty() {
            self.unsaved = None;
            self.delete_uid(&uid);
        } else {
            self.put_title_back(&uid);
            self.save(&uid);
        }
    }

    /// Enter in a row's title: finish it and start a new row below it.
    pub fn edit_enter(&mut self) -> Task<Message> {
        let Some(uid) = self.editing.clone() else {
            return Task::none();
        };
        let Some(cur) = self.task(&uid).cloned() else {
            self.edit_done();
            return Task::none();
        };
        let empty = cur.title.trim().is_empty();
        self.edit_done();
        if empty || !self.in_list_view() {
            return Task::none();
        }
        let mut fresh = Reminder::new("");
        fresh.list = cur.list.clone();
        fresh.parent = cur.parent.clone();
        fresh.section = cur.section.clone();
        let new_uid = fresh.uid.clone();
        self.save_new(vec![fresh.clone()]);
        self.tasks.push(fresh);
        let changed = outline::place(&self.tasks, &new_uid, &uid, true);
        self.apply(changed);
        self.shows += 1;
        self.edit_start(&new_uid)
    }

    /// Removes a reminder and its subtasks. False when they stay, having said why if that is news.
    pub fn delete_uid(&mut self, uid: &str) -> bool {
        if self.task_locked(uid) {
            return false;
        }
        let doomed: Vec<Reminder> = self
            .tasks
            .iter()
            .filter(|x| x.uid == uid || x.parent.as_deref() == Some(uid))
            .cloned()
            .collect();
        let Some(ids) = self.keep_deleted(&doomed) else {
            return false;
        };
        self.tasks
            .retain(|x| !doomed.iter().any(|d| d.uid == x.uid));
        self.send_delete(&doomed, ids);
        // A row left empty was never a reminder.
        if doomed
            .iter()
            .any(|d| !d.title.trim().is_empty() || !d.notes.is_empty())
        {
            let changes = doomed.into_iter().map(|d| (Some(d), None)).collect();
            let step = self.history.record(Kind::Delete, changes);
            self.offer_undo(fl!("reminder-deleted"), step);
        }
        if self.selected.as_deref() == Some(uid) {
            self.selected = None;
        }
        true
    }

    /// Asks the window which field has focus, then handles the key as `ListKey`.
    pub fn list_key_probe(&mut self, key: Key, modifiers: Modifiers) -> Task<Message> {
        let wanted = keys::command(Group::List, modifiers, &key).is_some()
            || keys::command(Group::Row, modifiers, &key).is_some();
        if !wanted || self.list_edit.is_some() || self.picker.is_some() {
            return Task::none();
        }
        cosmic::iced::runtime::task::widget(FocusedId(None)).map(move |focused| {
            cosmic::Action::App(Message::ListKey {
                key: key.clone(),
                modifiers,
                focused,
            })
        })
    }

    /// Selects the first search result and takes the keyboard out of the search box.
    pub fn search_first(&mut self) -> Task<Message> {
        if self.search.is_empty() {
            return Task::none();
        }
        let Some(first) = self.visible_uids().into_iter().next() else {
            return Task::none();
        };
        self.set_selected(Some(first));
        self.shows += 1;
        // Focusing what no widget is unfocuses the one that had the keyboard.
        cosmic::widget::text_input::focus(Id::new("search-results"))
    }

    pub fn list_key(&mut self, key: Key, mods: Modifiers, focused: Option<Id>) -> Task<Message> {
        let in_row_edit = self.editing.is_some() && focused.as_ref() == Some(&self.edit_id);
        let typing = focused.as_ref().is_some_and(|f| self.is_text_field(f));
        // Enter in a row's title arrives from the field itself.
        if in_row_edit
            && let Some(c @ (Command::Indent | Command::Outdent)) =
                keys::command(Group::Row, mods, &key)
        {
            let Some(uid) = self.editing.clone() else {
                return Task::none();
            };
            let changed = if c == Command::Outdent {
                outline::outdent(&self.tasks, &uid)
            } else {
                outline::indent(&self.tasks, &uid)
            };
            self.apply(changed);
            self.shows += 1;
            return self.focus_edit();
        }
        if typing {
            // Down leaves the search box for what it found.
            if focused.as_ref() == Some(&self.search_id)
                && mods.is_empty()
                && key == Key::Named(Named::ArrowDown)
            {
                return self.search_first();
            }
            return Task::none();
        }
        match keys::command(Group::List, mods, &key) {
            Some(Command::SelectUp) => self.select_neighbor(false),
            Some(Command::SelectDown) => self.select_neighbor(true),
            Some(c @ (Command::MoveUp | Command::MoveDown)) => {
                if let (Some(uid), true) = (self.selected.clone(), self.in_list_view()) {
                    let by = if c == Command::MoveDown { 1 } else { -1 };
                    let changed = outline::step(&self.tasks, &uid, by);
                    self.apply(changed);
                    self.shows += 1;
                }
            }
            Some(Command::Toggle) => {
                if let Some(uid) = self.selected.clone() {
                    self.check(&uid);
                }
            }
            Some(Command::Details) if self.selected_task().is_some() => {
                return widget::text_input::focus(Id::new("detail-title"));
            }
            Some(Command::Undo) => self.undo(None),
            Some(Command::Redo) => self.redo(),
            Some(Command::Copy) => return self.scrap_message(crate::scrap::Msg::CopySelected),
            Some(Command::Delete) => self.delete_selected(),
            Some(Command::EditTitle) => {
                if let Some(uid) = self.selected.clone() {
                    self.shows += 1;
                    return self.edit_start(&uid);
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn select_neighbor(&mut self, down: bool) {
        let rows = self.visible_uids();
        if rows.is_empty() {
            return;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|s| rows.iter().position(|u| u == s));
        let to = match (at, down) {
            (None, true) => 0,
            (None, false) => rows.len() - 1,
            (Some(i), true) => (i + 1).min(rows.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
        };
        self.set_selected(Some(rows[to].clone()));
        self.shows += 1;
    }

    /// The pointer entered another row while one is dragged: the dragged row takes its place.
    pub fn drag_over(&mut self, over: &str) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        if drag.over.as_deref() == Some(over) {
            return;
        }
        drag.over = Some(over.to_string());
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        if drag.uid == over || !self.in_list_view() {
            return;
        }
        let (Some(x), Some(y)) = (self.task(&drag.uid), self.task(over)) else {
            return;
        };
        if x.parent != y.parent {
            return;
        }
        let rows = self.visible_uids();
        let (Some(px), Some(py)) = (
            rows.iter().position(|u| *u == drag.uid),
            rows.iter().position(|u| u == over),
        ) else {
            return;
        };
        let after = if x.section == y.section {
            px < py
        } else {
            px > py
        };
        let uid = drag.uid.clone();
        let changed = outline::place(&self.tasks, &uid, over, after);
        if changed.is_empty() {
            return;
        }
        if let Some(d) = self.drag.as_mut() {
            d.moved = true;
        }
        self.keep_places(&changed);
        self.apply(changed);
    }

    /// Adds the typed section name to the open list.
    pub fn section_add(&mut self) {
        let Some(name) = self.section_text.take() else {
            return;
        };
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let Nav::List(id) = self.nav.clone() else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let mut sections = self
            .list_of(&id)
            .map(|l| l.sections.clone())
            .unwrap_or_default();
        if !sections.contains(&name) {
            sections.push(name);
        }
        if let Some(l) = self.lists.iter_mut().find(|l| l.id == id) {
            l.sections = sections.clone();
        }
        self.worker.submit(What::Other, move |s| {
            s.set_list_sections(&id, &sections)?;
            Ok(Output::Nothing)
        });
    }

    /// The pointer entered a section's heading or its empty space while a row is dragged: the row moves there.
    pub fn drag_into_section(&mut self, name: &str) {
        let Some(uid) = self.drag.as_ref().map(|d| d.uid.clone()) else {
            return;
        };
        let here =
            matches!(&self.nav, Nav::List(id) if self.task(&uid).is_some_and(|t| &t.list == id));
        if !self.in_list_view() || !here {
            return;
        }
        let changed = outline::into_section(&self.tasks, &uid, Some(name));
        if changed.is_empty() {
            return;
        }
        if let Some(d) = self.drag.as_mut() {
            d.moved = true;
            d.over = None;
        }
        self.keep_places(&changed);
        self.apply(changed);
    }

    /// Remembers where the reminders of `changed` were when the drag began.
    fn keep_places(&mut self, changed: &[Reminder]) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        for c in changed {
            if !drag.before.iter().any(|b| b.uid == c.uid) {
                let old = self.tasks.iter().find(|t| t.uid == c.uid);
                drag.before.extend(old.cloned());
            }
        }
    }

    /// The dragged reminder is on its way to another program: here everything is where it was.
    pub fn drag_left(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let back = drag
            .before
            .into_iter()
            .filter_map(|old| {
                let mut t = self.task(&old.uid)?.clone();
                (t.order, t.section, t.parent) = (old.order, old.section, old.parent);
                Some(t)
            })
            .collect();
        self.apply(back);
    }

    /// The sidebar list a dragged reminder would be dropped into: one that is not its own and can be changed.
    pub fn drop_list(&self) -> Option<&str> {
        let d = self.drag.as_ref()?;
        let id = d.list.as_deref()?;
        let own = is_entry(&d.uid) || self.task(&d.uid).is_some_and(|t| t.list == id);
        (!own && self.changeable(id)).then_some(id)
    }

    pub fn drag_end(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.flush();
        if let Some(list) = drag.list {
            self.move_to_list(&drag.uid, &list);
        }
    }

    /// Moves a reminder and its subtasks to another list, out of any section.
    pub fn move_to_list(&mut self, uid: &str, target: &str) {
        let Some(old) = self.task(uid).cloned() else {
            return;
        };
        // A series' entry is bound to its list.
        if old.list == target || is_entry(uid) {
            return;
        }
        if self.stale.contains(&old.list) {
            return;
        }
        if self.task_locked(uid) {
            self.deferred_toast(fl!("move-read-only"));
            return;
        }
        if self.stale.contains(target) {
            return;
        }
        if !self.changeable(target) {
            self.deferred_toast(fl!("list-read-only"));
            return;
        }
        self.flush();
        let kids = self
            .tasks
            .iter()
            .filter(|t| t.parent.as_deref() == Some(uid))
            .cloned();
        let pairs: Vec<(Reminder, Reminder)> = std::iter::once(old.clone())
            .chain(kids)
            .map(|k| {
                let mut m = k.clone();
                m.list = target.to_string();
                m.section = None;
                // A subtask moved without its parent stands on its own.
                if m.uid == old.uid {
                    m.parent = None;
                }
                (m, k)
            })
            .collect();
        for (m, _) in &pairs {
            if let Some(slot) = self.tasks.iter_mut().find(|t| t.uid == m.uid) {
                *slot = m.clone();
            }
            self.known.insert(m.uid.clone(), m.clone());
        }
        let changes = pairs
            .iter()
            .map(|(m, k)| (Some(k.clone()), Some(m.clone())))
            .collect();
        let step = self.history.record(Kind::Move, changes);
        if let Some(name) = self.list_of(target).map(|l| l.name.clone()) {
            self.offer_undo(fl!("reminder-moved", name = name), step);
        }
        if let Some(open) = self.selected.clone()
            && pairs.iter().any(|(m, _)| m.uid == open)
            && !self.visible_uids().contains(&open)
        {
            self.set_selected(None);
        }
        self.worker.submit(What::Move, move |s| {
            each(&pairs, |(m, k)| s.move_task(m, k))
        });
    }

    pub fn overdue_fold(&mut self) {
        self.settings.overdue_folded = !self.settings.overdue_folded;
        self.save_settings();
    }

    pub fn section_fold(&mut self, name: String) {
        let Nav::List(id) = &self.nav else {
            return;
        };
        let key = (id.clone(), name);
        if !self.settings.folded.remove(&key) {
            self.settings.folded.insert(key);
        }
        self.save_settings();
    }

    pub fn section_edit_open(&mut self, name: String) -> Task<Message> {
        let Nav::List(list) = self.nav.clone() else {
            return Task::none();
        };
        self.section_text = None;
        self.section_edit = Some(SectionEdit {
            list,
            old: name.clone(),
            text: name,
        });
        widget::text_input::focus(self.section_edit_id.clone())
    }

    pub fn section_rename(&mut self) {
        let Some(e) = self.section_edit.take() else {
            return;
        };
        let name = e.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !name.is_empty() && name != e.old {
            self.change_section(&e.list, &e.old, Some(name));
        }
    }

    /// Removes the section; its reminders stay in the list.
    pub fn section_delete(&mut self) {
        if let Some(e) = self.section_edit.take() {
            self.change_section(&e.list, &e.old, None);
        }
    }

    fn change_section(&mut self, list: &str, old: &str, new: Option<String>) {
        if !self.changeable(list) {
            return;
        }
        let Some(l) = self.lists.iter_mut().find(|l| l.id == list) else {
            return;
        };
        l.sections = outline::rename_in_order(&l.sections, old, new.as_deref());
        let sections = l.sections.clone();
        if self
            .settings
            .folded
            .remove(&(list.to_string(), old.to_string()))
        {
            if let Some(n) = &new {
                self.settings.folded.insert((list.to_string(), n.clone()));
            }
            self.save_settings();
        }
        self.flush();
        let changed = outline::rename_section(&self.tasks, list, old, new.as_deref());
        self.apply(changed);
        let list = list.to_string();
        self.worker.submit(What::Other, move |s| {
            s.set_list_sections(&list, &sections)?;
            Ok(Output::Nothing)
        });
    }
}
