//! The window's state and how it answers messages.

use cosmic_ext_log::{debug, error};
use cosmic_ext_parts::transfer;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{NaiveDate, NaiveDateTime, Utc};
use cosmic::app::{Core, Task};
use cosmic::iced::Subscription;
use cosmic::iced::core::keyboard::{Key, Modifiers};
use cosmic::iced::event::{self, Event as IcedEvent};
use cosmic::iced::keyboard;
use cosmic::widget::color_picker::ColorPickerModel;
use cosmic::widget::menu::{self, KeyBind};
use cosmic::widget::text_editor::{self, Content};
use cosmic::widget::toaster::{Toast, ToastId, Toasts};
use cosmic::widget::{self};
use cosmic::{Application, Element};
use cosmic_ext_parts::search;
use eds_calendar::loading;
use eds_calendar::sign_in::SignIns;
use reminders_core::quick;
use reminders_core::settings::Settings;
use reminders_core::smart::SmartList;
use reminders_core::trash::{Entry, Trash};
use reminders_core::{Due, Priority, Repeat, Task as Reminder, TaskList};

use crate::fl;
use crate::view;
use crate::worker::{self, Snapshot, Worker};
use cosmic_ext_parts::menus::Menus;

pub mod accounts;
mod alerts;
mod context;
pub use context::{Context, RowAction};
mod dialogs;
mod drawers;
mod due_field;
pub use alerts::{Alerts, Silence, window_line};
mod asked;
mod editing;
mod history;
mod leaving;
mod list_order;
mod lists;
mod message;
mod migrate;
mod quick_add;
pub mod repeat_ask;
mod scene;
mod scrap;
mod store_open;
mod stored;
pub mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod trash;
mod update;
mod writes;

pub use dialogs::DialogKind;
pub use due_field::{DueField, Typing};

pub use editing::{SectionEdit, has_words, search_hits, words};
pub use history::Kind;
pub use lists::{DeletedList, ListEdit};
pub use message::*;
pub use migrate::State as MigrateState;
pub use store_open::{Opened, extras_path, open_store, open_store_strict};

pub const DEFAULT_SIZE: (f32, f32) = (1100.0, 720.0);
/// Text edits are saved this long after the last key.
const SAVE_AFTER: Duration = Duration::from_millis(600);
/// Two clicks on a row this close together start editing its title.
const DOUBLE_CLICK: Duration = Duration::from_millis(450);
/// The clock the views use is refreshed this often.
const TICK: Duration = Duration::from_secs(30);
/// How long a closed window waits for an answer, beyond the wait for Evolution's notifier.
const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// How long a toast without Undo stays up.
const NOTICE_FOR: Duration = Duration::from_secs(5);

pub struct App {
    core: Core,
    pub worker: Worker,
    pub settings: Settings,
    /// The offer to move the old file lists into EDS, while it is on screen.
    pub migrate: Option<migrate::State>,
    /// The list being created should become the default list once it exists.
    new_list_default: bool,
    pub lists: Vec<TaskList>,
    pub tasks: Vec<Reminder>,
    known: writes::Known,
    /// The lists whose reminders could not be read.
    pub unread: Vec<String>,
    /// The lists not read since the start: they show what was kept of them and take no changes.
    pub stale: HashSet<String>,
    /// The lists that cannot be deleted.
    pub kept: HashSet<String>,
    /// The list deletes not yet answered, by job: the number Undo takes and the list's name.
    deleting: HashMap<usize, (u64, String)>,
    /// Counts the times the store's state was put on screen.
    pub news: u64,
    /// Counts the times a key chose or moved a reminder, which the list then scrolls to.
    pub shows: u64,
    /// The reminder quick add saved last, which the list scrolls to while no row is selected.
    pub added: Option<String>,
    /// The store is still being opened.
    pub opening: bool,
    pub loading_sign: loading::Sign,
    started: std::time::Instant,
    /// The log lines still owed: the first list read, and all of them answered.
    owes: (bool, bool),
    flags_demo_files: bool,
    /// The account UID of each list of an online account.
    pub list_accounts: HashMap<String, String>,
    /// Whether each account works; signed-out ones get a bar.
    pub sign_ins: SignIns,
    /// Runs while the lists come from EDS.
    _account_watch: Option<eds_calendar::health::Watch>,
    /// Evolution Data Server could not be reached, so the lists shown are this computer's files.
    pub eds_unreachable: bool,
    /// In a window too small for both, the sidebar is what shows.
    pub sidebar_open: bool,
    /// The user put the sidebar away in a window wide enough for it.
    pub sidebar_hidden: bool,
    pub window_w: f32,
    /// The search box of a narrow window was asked for.
    pub search_open: bool,
    pub now: NaiveDateTime,
    pub nav: Nav,
    pub selected: Option<String>,
    pub context: Context,
    pub search: String,
    /// Lists whose completed reminders are shown.
    pub completed_shown: HashSet<String>,
    pub quick: Option<Content>,
    /// The phrases of quick add the user turned back into text.
    pub quick_plain: Vec<String>,
    /// What quick add held when it was closed with something typed: the next one opens with it.
    quick_kept: Option<Content>,
    /// The lines quick add has sent to the store and not heard of yet.
    adding: Vec<quick_add::Adding>,
    /// The words of lines that were not stored, kept until all of them have answered.
    returned: Vec<String>,
    /// Why the line in quick add is there again.
    pub quick_failed: Option<String>,
    /// The lists whose server did not take the last reminder added.
    pub unreached: HashSet<String>,
    /// The day the keyboard is on in the date picker, while it is open.
    pub picker: Option<NaiveDate>,
    pub month_id: widget::Id,
    pub date_button_id: widget::Id,
    pub date_text: String,
    pub time_text: String,
    pub typing: [Typing; 2],
    read_seq: u64,
    /// This computer's time zone.
    pub zone: chrono_tz::Tz,
    /// The color being mixed for the list in the drawer.
    pub mixing: Option<ColorPickerModel>,
    /// The button a dialog's Enter presses, and what had the focus before the dialog opened.
    pub primary_id: widget::Id,
    dialog_return: Option<widget::Id>,
    /// Times of day are shown on a 24-hour clock.
    pub h24: bool,
    pub subtask_text: String,
    /// The selected reminder's notes, as the text area holds them.
    pub notes: Content,
    /// The reminder whose title is being edited in its row.
    pub editing: Option<String>,
    pub edit_id: widget::Id,
    /// The title before it was edited in its row.
    edit_title: String,
    history: history::History,
    /// What other apps were last told of each reminder they asked about, and since when it has been so.
    scrap_told: HashMap<String, scrap_core::Card>,
    /// The reminders another app added that the store has yet to answer for, by job.
    scrap_adding: Vec<scrap::Adding>,
    /// The reminder asked for from outside, while the list that may hold it is still to be read.
    wanted: Option<String>,
    /// The reminder a click last checked off or deleted, and when.
    clicked_away: Option<(String, std::time::Instant)>,
    leaving: leaving::Leaving,
    drag: Option<editing::Drag>,
    pub(crate) list_drag: Option<list_order::ListDrag>,
    last_click: Option<(String, std::time::Instant)>,
    /// The section whose name is being edited in its heading.
    pub section_edit: Option<SectionEdit>,
    pub section_edit_id: widget::Id,
    /// The name being typed for a new section; `None` when the field is closed.
    pub section_text: Option<String>,
    pub section_id: widget::Id,
    pub list_edit: Option<ListEdit>,
    pub list_name_id: widget::Id,
    list_name_seq: u64,
    /// The toasts on screen, and those already counted off.
    toasts_up: usize,
    toasts_gone: HashSet<ToastId>,
    /// When each snoozed reminder returns (Unix seconds), as the alert service last said.
    snoozed: HashMap<(String, String), i64>,
    /// The shortcuts or About drawer, when one is open.
    pub drawer: Option<Drawer>,
    about: cosmic::widget::about::About,
    deleted_lists: Undos<DeletedList>,
    /// Recently deleted: the file, and what it held when last looked at, newest first.
    pub(crate) trash: Trash,
    pub deleted: Vec<Entry>,
    /// The entries being restored, by job: the entry's id and the list it goes to.
    restoring: HashMap<usize, (String, String)>,
    /// What "Delete forever" is being asked about: one entry, or with `None` in it all of them.
    pub purge_ask: Option<Option<String>>,
    /// New lists closed before they were added.
    dropped_lists: Undos<ListEdit>,
    pub keybinds: HashMap<KeyBind, MenuAction>,
    pub toasts: Toasts<Message>,
    /// The notice about a repeat, and how many there have been.
    pub repeat_ask: Option<repeat_ask::RepeatAsk>,
    repeat_asks: u64,
    /// The accounts tool could not be started: the window tells how to install it.
    pub accounts_missing: bool,
    pub alerts: Alerts,
    /// The sync that takes the kept fields to the person's other computers.
    pub syncing: sync::Syncing,
    /// The app ends once the choice of who alerts is settled.
    quitting: bool,
    pub demo: bool,
    pub quick_id: widget::Id,
    pub search_id: widget::Id,
    pub(crate) menus: Menus<Message>,
    deferred: Vec<Task<Message>>,
    save_seq: u64,
    unsaved: Option<String>,
    pub notify_labels: Vec<String>,
    pub priority_labels: Vec<String>,
}

/// What the toasts on screen can put back, by the number each toast carries. Several can be up at once.
struct Undos<T> {
    next: u64,
    held: Vec<(u64, T)>,
}

impl<T> Default for Undos<T> {
    fn default() -> Self {
        Undos {
            next: 0,
            held: Vec::new(),
        }
    }
}

impl<T> Undos<T> {
    /// More than a screen of toasts; older ones are gone from it.
    const KEEP: usize = 8;

    fn add(&mut self, what: T) -> u64 {
        self.next += 1;
        self.held.push((self.next, what));
        if self.held.len() > Self::KEEP {
            self.held.remove(0);
        }
        self.next
    }

    fn take(&mut self, n: u64) -> Option<T> {
        let at = self.held.iter().position(|(k, _)| *k == n)?;
        Some(self.held.remove(at).1)
    }

    fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        self.held.retain(|(_, t)| keep(t));
    }
}

/// Whether a closed surface ends the app. libcosmic reports every surface that closes, popup menus included, so
/// only the main window counts. With no main window known, any close does.
pub fn closing_ends_app(
    closed: cosmic::iced::window::Id,
    main: Option<cosmic::iced::window::Id>,
) -> bool {
    main.is_none_or(|m| m == closed)
}

/// Where the settings are kept, next to the folder of lists.
pub fn settings_path() -> std::path::PathBuf {
    crate::data_dir().with_file_name("settings.txt")
}

/// Passes a line of `eds-calendar` to the system log.
pub(crate) fn library_line(level: eds_calendar::Level, kind: &'static str, text: &str) {
    use cosmic_ext_log::Level;
    let level = match level {
        eds_calendar::Level::Error => Level::Error,
        eds_calendar::Level::Warning => Level::Warning,
        eds_calendar::Level::Info => Level::Info,
        eds_calendar::Level::Debug => Level::Debug,
    };
    cosmic_ext_log::line(level, kind, format_args!("{text}"));
}

fn about() -> cosmic::widget::about::About {
    let repository = env!("CARGO_PKG_REPOSITORY");
    cosmic::widget::about::About::default()
        .name(crate::APP_NAME)
        .icon(widget::icon::from_name(crate::APP_ID))
        .version(env!("CARGO_PKG_VERSION"))
        .author("Preston Brown")
        .comments(fl!("app-summary"))
        .license(env!("CARGO_PKG_LICENSE"))
        .license_url(concat!(
            "https://spdx.org/licenses/",
            env!("CARGO_PKG_LICENSE")
        ))
        .links([
            (fl!("about-repository"), repository.to_string()),
            (
                fl!("about-feedback"),
                cosmic_ext_parts::feedback::feedback_link("listastic", env!("CARGO_PKG_VERSION")),
            ),
        ])
}

/// The text of an editor, without the line break the editor ends it with.
fn editor_text(content: &Content) -> String {
    let text = content.text();
    text.strip_suffix('\n').unwrap_or(&text).to_string()
}

/// The message an event of the toolkit is for the window, if any.
fn heard(e: IcedEvent, status: event::Status) -> Option<Message> {
    match e {
        IcedEvent::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat,
            ..
        }) => (!(repeat && crate::keys::once_a_press(modifiers, &key))).then_some(Message::Key {
            key,
            modifiers,
            captured: status == event::Status::Captured,
        }),
        IcedEvent::Mouse(cosmic::iced::mouse::Event::ButtonReleased(
            cosmic::iced::mouse::Button::Left,
        )) => Some(Message::DragEnd),
        IcedEvent::Window(cosmic::iced::window::Event::Focused) => Some(Message::Focused),
        _ => None,
    }
}

/// The repeat choices of the dropdown, in order, as rules. Index 0 is "Never".
pub fn repeat_choices() -> Vec<Option<Repeat>> {
    use reminders_core::Freq;
    vec![
        None,
        Some(Repeat::every(Freq::Daily, 1)),
        Some(Repeat::every(Freq::Weekly, 1)),
        Some(Repeat::weekdays()),
        Some(Repeat::every(Freq::Monthly, 1)),
        Some(Repeat::every(Freq::Yearly, 1)),
    ]
}

impl App {
    /// Falls back to Today when the open list is gone.
    pub fn fix_nav(&mut self) {
        if let Nav::List(id) = &self.nav
            && !self.lists.iter().any(|l| &l.id == id)
        {
            self.nav = Nav::Smart(SmartList::Today);
        }
    }

    pub fn set_default_list(&mut self, id: Option<String>) {
        self.settings.default_list = id;
        self.save_settings();
    }

    pub(crate) fn close_alerts_line(&mut self) {
        self.settings.alerts_line_closed = true;
        self.save_settings();
    }

    /// The demo keeps nothing.
    fn save_settings(&mut self) {
        if self.demo {
            return;
        }
        let text = self.settings.to_text();
        let path = settings_path();
        self.worker.submit(worker::What::Other, move |_| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, &path)?;
            Ok(worker::Output::Nothing)
        });
    }

    pub fn undoes(&self) -> Option<Kind> {
        self.history.undoes()
    }

    pub fn redoes(&self) -> Option<Kind> {
        self.history.redoes()
    }

    pub fn list_of(&self, id: &str) -> Option<&TaskList> {
        self.lists.iter().find(|l| l.id == id)
    }

    pub fn task(&self, uid: &str) -> Option<&Reminder> {
        self.tasks.iter().find(|t| t.uid == uid)
    }

    pub fn selected_task(&self) -> Option<&Reminder> {
        self.task(self.selected.as_deref()?)
    }

    fn set_selected(&mut self, uid: Option<String>) {
        if self.editing.is_some() && self.editing != uid {
            self.edit_done();
        }
        self.due_flush();
        self.flush();
        self.picker = None;
        if uid.is_some() && uid != self.selected {
            self.uncover_details();
        }
        self.subtask_text.clear();
        self.added = None;
        if self.selected != uid {
            self.history.seal();
        }
        self.selected = uid;
        self.sync_edit_text();
        self.sync_notes();
    }

    /// Puts the selected reminder's notes in the text area, unless it already shows them.
    pub fn sync_notes(&mut self) {
        let notes = self
            .selected_task()
            .map(|t| t.notes.as_str())
            .unwrap_or_default();
        if editor_text(&self.notes) != notes {
            self.notes = Content::with_text(notes);
        }
    }

    /// Moves in the notes and edits them; a reminder that cannot be changed only scrolls and selects.
    fn notes_action(&mut self, action: text_editor::Action) -> Task<Message> {
        let Some(uid) = self.selected.clone() else {
            return Task::none();
        };
        if action.is_edit() && self.task_locked(&uid) {
            return Task::none();
        }
        let edit = action.is_edit();
        self.notes.perform(action);
        if !edit {
            return Task::none();
        }
        let notes = editor_text(&self.notes);
        self.edit_text(&uid, |t| t.notes = notes)
    }

    /// Takes up a clock format changed while the window was away.
    fn set_clock(&mut self, h24: bool) {
        if self.h24 != h24 {
            self.h24 = h24;
            self.sync_time_text();
        }
    }

    fn sync_date_text(&mut self) {
        self.date_text = self
            .selected_task()
            .and_then(|t| t.due)
            .map(|d| crate::fmt::detail_date(d.date()))
            .unwrap_or_default();
    }

    fn sync_time_text(&mut self) {
        self.time_text = self
            .selected_task()
            .and_then(|t| t.due)
            .and_then(|d| d.time())
            .map(|t| crate::fmt::time_text(t, self.h24))
            .unwrap_or_default();
    }

    /// Fills the date and time boxes from the selected reminder.
    fn sync_edit_text(&mut self) {
        self.typing = Default::default();
        self.sync_date_text();
        self.sync_time_text();
    }

    /// Shows a message; the toast's timer task runs after the current update.
    fn toast(&mut self, text: String) -> Task<Message> {
        self.push_toast(Toast::new(text).duration(NOTICE_FOR));
        Task::none()
    }

    fn push_toast(&mut self, toast: Toast<Message>) {
        // The toasts keep five.
        self.toasts_up = (self.toasts_up + 1).min(5);
        let t = self.toasts.push(toast).map(cosmic::Action::App);
        self.deferred.push(t);
    }

    fn close_toast(&mut self, id: ToastId) {
        // A toast closed by hand is named again when its time runs out.
        if self.toasts_gone.insert(id) {
            self.toasts_up = self.toasts_up.saturating_sub(1);
        }
        self.toasts.remove(id);
    }

    /// Whether a toast lies over the bottom of the window.
    pub fn toast_shown(&self) -> bool {
        self.toasts_up > 0 || self.repeat_ask.is_some()
    }

    /// The plain toasts on screen.
    pub fn plain_toasts(&self) -> usize {
        self.toasts_up
    }

    /// A toast from code that does not return a task.
    fn deferred_toast(&mut self, text: String) {
        let _ = self.toast(text);
    }

    /// Saves a pending text edit now.
    pub fn flush(&mut self) {
        self.save_list_edit();
        if let Some(uid) = self.unsaved.take() {
            self.save(&uid);
        }
    }

    /// Whether the list takes changes: it allows them, and has been read.
    pub fn changeable(&self, list: &str) -> bool {
        self.list_of(list).is_some_and(|l| l.caps.writable) && !self.stale.contains(list)
    }

    /// Whether the reminder is in a list that takes no changes.
    pub fn task_locked(&self, uid: &str) -> bool {
        self.task(uid)
            .is_some_and(|t| self.list_of(&t.list).is_some() && !self.changeable(&t.list))
    }

    /// Whether the store or a list has yet to answer. A list that failed has answered.
    pub fn loading(&self) -> bool {
        self.opening || self.stale.iter().any(|l| !self.unread.contains(l))
    }

    /// Whether the open view may still be missing reminders, so that it cannot be called empty.
    pub fn view_loading(&self) -> bool {
        match &self.nav {
            Nav::List(id) if self.search.is_empty() => {
                self.opening || self.stale.contains(id) && !self.unread.contains(id)
            }
            _ => self.loading(),
        }
    }

    /// Follows [`App::loading`] with the sign, and draws again when it is due.
    fn watch_loading(&mut self) -> Task<Message> {
        let now = std::time::Instant::now();
        if !self.loading_sign.set(self.loading(), now) {
            return Task::none();
        }
        cosmic::task::future(async {
            tokio::time::sleep(loading::AFTER).await;
            Message::SignDue
        })
    }

    fn log_since_start(&self, what: &str) {
        debug!(
            "timing",
            "{what} after {} ms",
            self.started.elapsed().as_millis()
        );
    }

    /// Logs when the first list and then all of them have answered.
    fn note_progress(&mut self) {
        if self.opening {
            return;
        }
        if self.owes.0 && self.lists.iter().any(|l| !self.stale.contains(&l.id)) {
            self.owes.0 = false;
            self.log_since_start("first list read");
        }
        if self.owes.1 && !self.loading() {
            self.owes.1 = false;
            self.log_since_start("all lists answered");
        }
    }

    /// What waits for the store: who the accounts are, the offer to move old lists, the alerts and the sync.
    fn store_opened(&mut self, eds: bool) -> Task<Message> {
        self.opening = false;
        self.log_since_start("store opened");
        let demo_or_files = self.flags_demo_files;
        self.eds_unreachable = !eds && !demo_or_files;
        if !eds || self.demo {
            return Task::none();
        }
        self._account_watch = Some(accounts::watch());
        self.migrate = migrate::pending_offer(&crate::data_dir()).map(MigrateState::Offer);
        if let Some(MigrateState::Offer(m)) = &self.migrate {
            debug!(
                "move-offered",
                "offering to move {} old lists with {} reminders into EDS", m.lists, m.tasks
            );
        }
        let dialog = match self.migrate {
            Some(_) => self.dialog_opened(),
            None => Task::none(),
        };
        // Alerts come from reminders in EDS; the demo and the file lists have none to raise.
        Task::batch([dialog, alerts::start(), self.syncing.start(&self.settings)])
    }

    fn edit(&mut self, uid: &str, f: impl FnOnce(&mut Reminder)) {
        if self.task_locked(uid) {
            return;
        }
        if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
            f(t);
        }
        self.save(uid);
    }

    /// Changes the reminder and saves it after a pause in typing.
    fn edit_text(&mut self, uid: &str, f: impl FnOnce(&mut Reminder)) -> Task<Message> {
        if self.task_locked(uid) {
            return Task::none();
        }
        if self.unsaved.as_deref().is_some_and(|u| u != uid) {
            self.flush();
        }
        if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
            f(t);
        }
        self.unsaved = Some(uid.to_string());
        self.save_seq += 1;
        let seq = self.save_seq;
        cosmic::task::future(async move {
            tokio::time::sleep(SAVE_AFTER).await;
            Message::Flush(seq)
        })
    }

    fn check_off(&mut self, uid: &str) {
        let now = Utc::now();
        self.edit(uid, |t| {
            if t.done {
                t.reopen();
            } else {
                t.complete(now);
            }
        });
    }

    fn add_subtask(&mut self) {
        let title = self.subtask_text.trim().to_string();
        let Some(parent) = self.selected_task().cloned() else {
            return;
        };
        if title.is_empty() || self.task_locked(&parent.uid) {
            return;
        }
        let mut sub = Reminder::new(&title);
        sub.list = parent.list.clone();
        sub.parent = Some(parent.uid.clone());
        sub.section = parent.section.clone();
        sub.order = Some(
            self.tasks
                .iter()
                .filter(|t| t.parent.as_deref() == Some(&parent.uid))
                .count() as i64,
        );
        self.save_new(vec![sub.clone()]);
        self.tasks.push(sub);
        self.subtask_text.clear();
    }

    fn delete_selected(&mut self) {
        let Some(uid) = self.selected.clone() else {
            return;
        };
        let rows = self.visible_uids();
        if !self.delete_uid(&uid) {
            return;
        }
        self.unsaved = None;
        self.editing = None;
        // In a narrow window the details cover the list, which comes back instead of another reminder.
        if self.selected.is_some() || self.window_w < view::NARROW_W {
            return;
        }
        let at = rows.iter().position(|u| *u == uid).unwrap_or(0);
        let (before, from) = rows.split_at(at.min(rows.len()));
        let next = from
            .iter()
            .chain(before.iter().rev())
            .find(|u| self.task(u).is_some());
        self.set_selected(next.cloned());
    }

    /// The selected reminder's due moved to `date`, its time kept.
    fn dated(&self, date: NaiveDate) -> Due {
        match self.selected_task().and_then(|t| t.due) {
            Some(d) => d.with_date(date),
            None => Due::Date(date),
        }
    }

    fn set_due(&mut self, due: Option<Due>) {
        let Some(uid) = self.selected.clone() else {
            return;
        };
        self.change_due(&uid, due);
        self.sync_edit_text();
    }

    fn open_drawer(&mut self, d: Drawer) -> Task<Message> {
        self.save_list_edit();
        self.list_edit = None;
        self.mixing = None;
        self.drawer = Some(d);
        Task::none()
    }

    /// Opens the drawer, or closes it when it is the one showing.
    fn toggle_drawer(&mut self, d: Drawer) -> Task<Message> {
        if self.drawer == Some(d) {
            self.close_drawer();
            return Task::none();
        }
        self.open_drawer(d)
    }

    /// Ends the process once everything typed and queued is stored. A choice of who alerts that is not settled
    /// is waited for: Evolution is saved before its notifier is started.
    fn quit(&mut self) -> Task<Message> {
        self.leave_title();
        self.due_flush();
        self.save_list_edit();
        self.flush();
        if !self.alerts.starting {
            self.end();
        }
        self.quitting = true;
        cosmic::task::future(async {
            tokio::time::sleep(alerts::START_WAIT + CLOSE_WAIT).await;
            Message::QuitNow
        })
    }

    fn end(&mut self) -> ! {
        self.worker.drain();
        // A sign-in that ended while closing: its event is no longer handled.
        if let Some(account) = self.syncing.finish()
            && account != self.settings.sync
        {
            self.settings.sync = account;
            self.save_settings();
            self.worker.drain();
        }
        crate::leave()
    }

    fn close_drawer(&mut self) {
        self.save_list_edit();
        self.drawer = None;
    }

    /// Puts the keyboard in the search box, opening the one of a narrow window.
    fn find(&mut self) -> Task<Message> {
        self.sidebar_open = false;
        if self.window_w < view::NARROW_W {
            self.set_selected(None);
        }
        if matches!(self.search_form(), search::Form::Header(_)) {
            return widget::text_input::focus(self.search_id.clone());
        }
        self.search_open = true;
        // A box that was just opened has to be drawn before it can take the keyboard.
        cosmic::task::future(async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            Message::FocusSearch
        })
    }

    pub fn search_form(&self) -> search::Form {
        search::form(self.window_w, self.search_open || !self.search.is_empty())
    }

    /// Escape in the search: the text goes first, then the box.
    fn search_back(&mut self) {
        if self.search.is_empty() {
            self.search_open = false;
        } else {
            self.search.clear();
        }
    }

    fn menu(&mut self, a: MenuAction) -> Task<Message> {
        match a {
            MenuAction::NewReminder => self.quick_open(),
            MenuAction::NewList => self.list_new(),
            MenuAction::Row(a) => self.row_action(a),
            MenuAction::EditList => match self.open_list().map(String::from) {
                Some(id) => self.list_open(&id),
                None => Task::none(),
            },
            MenuAction::DeleteList => match self.open_list().map(String::from) {
                Some(id) => self.delete_list(&id),
                None => Task::none(),
            },
            MenuAction::EditRowList => match self.context.list.clone() {
                Some(id) => self.list_open(&id),
                None => Task::none(),
            },
            MenuAction::DeleteRowList => match self.context.list.clone() {
                Some(id) => self.delete_list(&id),
                None => Task::none(),
            },
            MenuAction::Find => self.find(),
            MenuAction::Sidebar => {
                self.toggle_sidebar();
                Task::none()
            }
            MenuAction::Accounts => {
                if let Err(e) = eds_calendar::open_online_accounts() {
                    error!(
                        "open-failed",
                        "Online Accounts could not be started: {:?}",
                        e.kind()
                    );
                    self.accounts_missing = true;
                    return self.dialog_opened();
                }
                Task::none()
            }
            MenuAction::ToggleCompleted => {
                if let Nav::List(id) = self.nav.clone()
                    && !self.completed_shown.remove(&id)
                {
                    self.completed_shown.insert(id);
                }
                Task::none()
            }
            MenuAction::Undo => {
                self.undo(None);
                Task::none()
            }
            MenuAction::Redo => {
                self.redo();
                Task::none()
            }
            MenuAction::CopyReminder => self.scrap_message(crate::scrap::Msg::CopySelected),
            MenuAction::DeleteReminder => {
                self.delete_selected();
                Task::none()
            }
            MenuAction::Settings => {
                let drawer = self.toggle_drawer(Drawer::Settings);
                self.syncing.look();
                Task::batch([drawer, self.check_alerts()])
            }
            MenuAction::Shortcuts => self.toggle_drawer(Drawer::Shortcuts),
            MenuAction::About => self.toggle_drawer(Drawer::About),
            MenuAction::Close | MenuAction::Quit => self.quit(),
        }
    }
}

impl Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = Flags;
    type Message = Message;
    const APP_ID: &'static str = crate::APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, flags: Flags) -> (Self, Task<Message>) {
        crate::fl::init();
        core.set_header_title(String::new());
        let started = std::time::Instant::now();
        let now = crate::now();
        // EDS is opened and read on the store thread, so the window is there first. The demo and the files are
        // read here.
        let opening = store_open::waits_for_eds(&flags);
        let (worker, answers, snap) = if opening {
            let (kept, preview) = match store_open::copied() {
                Some((k, s)) => (Some(k), Some(s)),
                None => (None, None),
            };
            let store_flags = flags.clone();
            let (worker, answers) = Worker::opening(move || {
                let opened = store_open::open_store(&store_flags, now, kept);
                (opened.store, opened.eds)
            });
            (worker, answers, preview)
        } else {
            let opened = store_open::open_store(&flags, now, None);
            let snap = Snapshot::of(opened.store.as_ref());
            let (worker, answers) = Worker::start(opened.store);
            (worker, answers, Some(snap))
        };
        worker::publish(answers);
        let copy_shown = opening && snap.is_some();
        let snap = snap.unwrap_or_default();
        let settings = std::fs::read_to_string(settings_path())
            .map(|t| Settings::from_text(&t))
            .unwrap_or_default();
        let trash = trash::open(&flags);
        let (menus, menu_actions) = Menus::new("listastic-menu");
        let mut app = App {
            core,
            worker,
            settings,
            migrate: None,
            new_list_default: false,
            lists: snap.lists,
            known: writes::known(&snap.tasks),
            tasks: snap.tasks,
            unread: snap.unread,
            stale: snap.stale.into_iter().collect(),
            kept: Default::default(),
            deleting: Default::default(),
            news: 0,
            shows: 0,
            added: None,
            opening,
            loading_sign: loading::Sign::default(),
            started,
            owes: (opening, opening),
            flags_demo_files: flags.demo || flags.files,
            list_accounts: snap.accounts,
            sign_ins: SignIns::default(),
            _account_watch: None,
            eds_unreachable: false,
            sidebar_open: false,
            sidebar_hidden: false,
            window_w: DEFAULT_SIZE.0,
            search_open: false,
            now,
            nav: Nav::Smart(SmartList::Today),
            selected: None,
            context: Default::default(),
            search: String::new(),
            completed_shown: HashSet::new(),
            quick: None,
            quick_kept: None,
            quick_plain: Vec::new(),
            adding: Vec::new(),
            returned: Vec::new(),
            quick_failed: None,
            unreached: HashSet::new(),
            picker: None,
            month_id: widget::Id::new("date-month"),
            date_button_id: widget::Id::new("date-button"),
            date_text: String::new(),
            time_text: String::new(),
            typing: Default::default(),
            read_seq: 0,
            zone: iana_time_zone::get_timezone()
                .ok()
                .and_then(|z| z.parse().ok())
                .unwrap_or(chrono_tz::UTC),
            mixing: None,
            primary_id: widget::Id::new("dialog-primary"),
            dialog_return: None,
            h24: eds_calendar::clock::from_env(),
            subtask_text: String::new(),
            notes: Content::new(),
            editing: None,
            edit_id: widget::Id::new("row-title"),
            edit_title: String::new(),
            history: Default::default(),
            scrap_told: HashMap::new(),
            scrap_adding: Vec::new(),
            wanted: None,
            clicked_away: None,
            leaving: Default::default(),
            drag: None,
            list_drag: None,
            last_click: None,
            section_edit: None,
            section_edit_id: widget::Id::new("section-rename"),
            section_text: None,
            section_id: widget::Id::new("section-name"),
            list_edit: None,
            list_name_seq: 0,
            toasts_up: 0,
            toasts_gone: HashSet::new(),
            snoozed: HashMap::new(),
            list_name_id: widget::Id::new("list-name"),
            deleted_lists: Undos::default(),
            deleted: trash.entries(),
            trash,
            restoring: HashMap::new(),
            purge_ask: None,
            dropped_lists: Undos::default(),
            drawer: None,
            about: about(),
            keybinds: keybinds(),
            toasts: Toasts::new(Message::CloseToast),
            repeat_ask: None,
            repeat_asks: 0,
            accounts_missing: false,
            alerts: Alerts::load(),
            syncing: Default::default(),
            quitting: false,
            demo: flags.demo,
            quick_id: widget::Id::new("quick-add"),
            search_id: widget::Id::new("search"),
            menus,
            deferred: Vec::new(),
            save_seq: 0,
            unsaved: None,
            notify_labels: vec![
                fl!("notify-none"),
                fl!("notify-at"),
                fl!("notify-5"),
                fl!("notify-15"),
                fl!("notify-30"),
                fl!("notify-60"),
                fl!("notify-1440"),
            ],
            priority_labels: vec![
                fl!("priority-none"),
                fl!("priority-low"),
                fl!("priority-medium"),
                fl!("priority-high"),
            ],
        };
        app.core.set_keyboard_nav(true);
        // No navigation bar of libcosmic's: without this a wide window keeps its margin at the left.
        app.core.nav_bar_set_toggled(false);
        app.order_lists();
        app.fix_nav();
        let mut focus = app.apply_scene();
        if let Some(text) = flags.quick {
            app.quick = Some(Content::with_text(&text));
            focus = widget::text_input::focus(app.quick_id.clone());
        }
        if let Some(ask) = flags.ask {
            focus = app.asked(ask);
        }
        debug!(
            "ready",
            "started with {} lists and {} reminders",
            app.lists.len(),
            app.tasks.len()
        );
        if copy_shown {
            app.log_since_start("copy shown");
        }
        let sign = app.watch_loading();
        (app, Task::batch([menu_actions, focus, sign]))
    }

    fn on_escape(&mut self) -> Task<Message> {
        if self.menus.escape(false) {
            return Task::none();
        }
        if self.dialog_kind().is_some() {
            return self.dialog_dismiss();
        }
        if self.picker.is_some() {
            return self.close_picker();
        }
        if self.drawer.is_some() {
            self.close_drawer();
        } else if self.list_edit.is_some() {
            self.list_drawer_close();
        } else if self.section_text.is_some() {
            self.section_text = None;
        } else if self.section_edit.is_some() {
            self.section_edit = None;
        } else if self.editing.is_some() {
            self.edit_done();
        } else if self.quick.is_some() {
            self.quick_close();
        } else if self.selected.is_some() {
            self.set_selected(None);
        } else if self.sidebar_open {
            self.sidebar_open = false;
        } else {
            self.search_back();
        }
        Task::none()
    }

    fn on_app_exit(&mut self) -> Option<Message> {
        Some(Message::Menu(MenuAction::Quit))
    }

    fn on_close_requested(&self, id: cosmic::iced::window::Id) -> Option<Message> {
        self.menus.closed(id);
        closing_ends_app(id, self.core.main_window_id()).then_some(Message::Menu(MenuAction::Close))
    }

    fn on_window_resize(&mut self, _id: cosmic::iced::window::Id, width: f32, _height: f32) {
        self.window_w = width;
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        view::header_start(self)
    }

    fn header_center(&self) -> Vec<Element<'_, Message>> {
        view::header_center(self)
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        view::header_end(self)
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            event::listen_with(|e, status, _| heard(e, status)),
            cosmic::iced::time::every(TICK).map(|_| Message::Tick),
            // Both channels exist once the store is open.
            if self.opening {
                Subscription::none()
            } else {
                Subscription::batch([store_open::changes(), accounts::reports()])
            },
            worker::answers(),
            crate::scrap::subscription(),
        ])
    }

    fn dbus_activation(&mut self, msg: cosmic::dbus_activation::Message) -> Task<Message> {
        let cosmic::dbus_activation::Details::ActivateAction { action, args } = msg.msg else {
            return Task::none();
        };
        let Some(ask) = Ask::read(&action, &args) else {
            return Task::none();
        };
        let task = self.asked(ask);
        crate::scrap::poke();
        Task::batch([task].into_iter().chain(self.deferred.drain(..)))
    }

    fn dialog(&self) -> Option<Element<'_, Message>> {
        self.dialog_view()
    }

    fn view(&self) -> Element<'_, Message> {
        let content = view::with_repeat_notice(self, view::content(self));
        let window = self.with_drawer(widget::toaster(&self.toasts, content));
        transfer::source(window, self.core.main_window_id(), || self.drag_load())
            .on_start(Message::DragOut)
            .into()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        // A question from another app changes nothing that its watchers have not been told.
        let asked = matches!(message, Message::Scrap(_));
        let task = self.update_inner(message);
        self.check_ask();
        if !asked {
            crate::scrap::poke();
        }
        let sign = self.watch_loading();
        Task::batch([task, sign].into_iter().chain(self.deferred.drain(..)))
    }
}

impl App {
    /// Sets the date of the selected reminder, keeping its time.
    fn apply_date(&mut self, date: NaiveDate) {
        let due = self.dated(date);
        let Some(uid) = self.selected.clone() else {
            return;
        };
        self.change_due(&uid, Some(due));
        self.date_text = crate::fmt::detail_date(date);
        self.typing = Default::default();
        self.time_text = due
            .time()
            .map(|t| crate::fmt::time_text(t, self.h24))
            .unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::iced::window::Id;

    #[test]
    fn only_the_main_window_closing_ends_the_app() {
        let main = Id::unique();
        let popup = Id::unique();
        assert!(closing_ends_app(main, Some(main)));
        assert!(
            !closing_ends_app(popup, Some(main)),
            "a popup menu closing must not end the app"
        );
        assert!(closing_ends_app(popup, None));
    }
}

#[cfg(test)]
mod heard_tests {
    use super::*;
    use cosmic::iced::keyboard::key::{Code, Named, Physical};

    #[test]
    fn a_held_delete_or_space_reaches_the_window_once() {
        let press = |key: Key, repeat| {
            let e = IcedEvent::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: Physical::Code(Code::Delete),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: None,
                repeat,
            });
            heard(e, event::Status::Ignored).is_some()
        };
        for key in [Key::Named(Named::Delete), Key::Character(" ".into())] {
            assert!(press(key.clone(), false));
            assert!(!press(key, true));
        }
        // A held arrow still walks the list.
        assert!(press(Key::Named(Named::ArrowDown), true));
    }
}
