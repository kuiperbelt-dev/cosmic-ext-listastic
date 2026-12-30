//! The Due window: what a click on a reminder's alert opens (`--show-due`). It is a window of its own, so it
//! appears whether or not the main window is open.

use cosmic_ext_log::{debug, error, warning};
use std::time::Duration;

use chrono::NaiveDateTime;
use cosmic::app::{Core, Task};
use cosmic::iced::Subscription;
use cosmic::iced::core::keyboard::{Key, Modifiers};
use cosmic::iced::event::{self, Event as IcedEvent};
use cosmic::iced::keyboard;
use cosmic::widget;
use cosmic::{Application, ApplicationExt, Element};
use reminders_core::due::{self, Snooze};
use reminders_core::{Task as Reminder, TaskList};

use crate::alerts::{self, Target};
use crate::app::{Flags, open_store_strict};
use crate::fl;
use crate::keys::{self, Command, Group};
use crate::worker::{self, Snapshot, What, Worker};

mod view;

pub const SIZE: (f32, f32) = (460.0, 400.0);
const TICK: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub struct DueFlags {
    pub store: Flags,
    pub wanted: Vec<Target>,
}

#[derive(Clone, Debug)]
pub enum Message {
    /// Escape pressed in the "Pick a time" field.
    PickLeft,
    Select(usize),
    Done,
    Snooze(Snooze),
    More(bool),
    PickOpen,
    PickInput(String),
    PickSubmit,
    Later,
    /// The window was closed from its header or by the desktop.
    Close,
    Retry,
    OpenApp,
    Key(Key, Modifiers),
    Stored(Box<worker::Done>),
    Snoozed(String, Result<(), String>),
    Dismissed(String),
    Tick,
    /// The window got the keyboard focus.
    Focused,
}

/// The "Snooze…" choices: closed, the list of choices, or the field for a typed time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Menu {
    Closed,
    Choices,
    Pick(String),
}

pub struct DueApp {
    core: Core,
    flags: DueFlags,
    worker: Option<Worker>,
    /// The store could not be opened.
    pub unreachable: bool,
    pub rows: Vec<Reminder>,
    pub lists: Vec<TaskList>,
    pub selected: usize,
    pub menu: Menu,
    pub now: NaiveDateTime,
    /// What went wrong with the last action.
    pub error: Option<String>,
    /// The UID of the reminder an action is running for.
    pub busy: Option<String>,
    /// Asked to close while an action was running: the window goes once it has finished.
    leaving: bool,
    pub pick_id: widget::Id,
    pub first_choice: widget::Id,
    /// Times of day are shown on a 24-hour clock.
    pub h24: bool,
}

impl DueApp {
    fn open(&mut self) {
        match open_store_strict(&self.flags.store, self.now) {
            Ok(opened) => {
                self.unreachable = false;
                let snap = Snapshot::of(opened.store.as_ref());
                self.rows = due::pick(&snap.tasks, &self.flags.wanted)
                    .into_iter()
                    .filter(|t| t.is_open())
                    .cloned()
                    .collect();
                self.lists = snap.lists;
                let (worker, answers) = Worker::start(opened.store);
                worker::publish(answers);
                self.worker = Some(worker);
                debug!(
                    "due-window",
                    "due window: {} of {} reminders are open",
                    self.rows.len(),
                    self.flags.wanted.len()
                );
            }
            Err(e) => {
                warning!("store-failed", "The reminders could not be opened: {e}");
                self.unreachable = true;
            }
        }
    }

    pub fn current(&self) -> Option<&Reminder> {
        self.rows.get(self.selected)
    }

    pub fn list_of(&self, id: &str) -> Option<&TaskList> {
        self.lists.iter().find(|l| l.id == id)
    }

    pub fn can_complete(&self) -> bool {
        self.busy.is_none()
            && self
                .current()
                .and_then(|t| self.list_of(&t.list))
                .is_some_and(|l| l.caps.writable)
    }

    fn done(&mut self) {
        if !self.can_complete() {
            return;
        }
        let (Some(worker), Some(t)) = (&self.worker, self.current().cloned()) else {
            return;
        };
        self.error = None;
        self.menu = Menu::Closed;
        self.busy = Some(t.uid.clone());
        worker.submit(What::Save, move |s| {
            due::finish(s, &t, chrono::Utc::now())?;
            Ok(worker::Output::Nothing)
        });
    }

    /// Opens the later times with the first one focused, or closes them.
    fn more(&mut self, open: bool) -> Task<Message> {
        if open && !self.rows.is_empty() && self.busy.is_none() {
            self.menu = Menu::Choices;
            return widget::button::focus(self.first_choice.clone());
        }
        self.menu = Menu::Closed;
        Task::none()
    }

    fn snooze(&mut self, how: Snooze) -> Task<Message> {
        if self.busy.is_some() {
            return Task::none();
        }
        let Some(t) = self.current() else {
            return Task::none();
        };
        let Some(until) = how.until(self.now, chrono::Utc::now().timestamp(), &chrono::Local)
        else {
            return Task::none();
        };
        let (uid, target) = (t.uid.clone(), (t.list.clone(), t.uid.clone()));
        self.error = None;
        self.menu = Menu::Closed;
        self.busy = Some(uid.clone());
        cosmic::task::future(async move {
            Message::Snoozed(uid, alerts::snooze(vec![target], until).await)
        })
    }

    /// Takes the reminder off the window; the window closes with its last one.
    fn finished(&mut self, uid: &str) -> Task<Message> {
        self.busy = None;
        self.rows.retain(|t| t.uid != uid);
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        if self.rows.is_empty() || self.leaving {
            return self.close();
        }
        Task::none()
    }

    /// Ends the process, after a running action and its write.
    fn close(&mut self) -> Task<Message> {
        if self.busy.is_some() {
            self.leaving = true;
            return Task::none();
        }
        if let Some(w) = &self.worker {
            w.drain();
        }
        crate::leave()
    }

    fn failed(&mut self, error: String) -> Task<Message> {
        self.busy = None;
        self.error = Some(error);
        if self.leaving {
            return self.close();
        }
        Task::none()
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> Task<Message> {
        match keys::command(Group::Due, modifiers, &key) {
            // Enter only marks done while the plain buttons are showing.
            Some(Command::Done) if self.menu == Menu::Closed => self.done(),
            Some(Command::SelectUp) => self.selected = self.selected.saturating_sub(1),
            Some(Command::SelectDown) => {
                self.selected = (self.selected + 1).min(self.rows.len().saturating_sub(1));
            }
            Some(Command::Snooze) => return self.snooze(Snooze::TenMinutes),
            Some(Command::SnoozeMore) => return self.more(self.menu == Menu::Closed),
            _ => {}
        }
        Task::none()
    }
}

impl Application for DueApp {
    type Executor = cosmic::executor::Default;
    type Flags = DueFlags;
    type Message = Message;
    const APP_ID: &'static str = crate::APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, flags: DueFlags) -> (Self, Task<Message>) {
        crate::fl::init();
        core.set_header_title(fl!("due-title"));
        core.set_keyboard_nav(true);
        let mut app = DueApp {
            core,
            flags,
            worker: None,
            unreachable: false,
            rows: Vec::new(),
            lists: Vec::new(),
            selected: 0,
            menu: Menu::Closed,
            now: crate::now(),
            h24: eds_calendar::clock::from_env(),
            error: None,
            busy: None,
            leaving: false,
            pick_id: widget::Id::new("pick-time"),
            first_choice: widget::Id::new("snooze-first"),
        };
        app.open();
        let title = match app.core.main_window_id() {
            Some(id) => app.set_window_title(fl!("due-title"), id),
            None => Task::none(),
        };
        (app, title)
    }

    fn on_escape(&mut self) -> Task<Message> {
        if self.menu != Menu::Closed {
            self.menu = Menu::Closed;
            return Task::none();
        }
        self.close()
    }

    fn on_app_exit(&mut self) -> Option<Message> {
        Some(Message::Close)
    }

    fn on_close_requested(&self, id: cosmic::iced::window::Id) -> Option<Message> {
        crate::app::closing_ends_app(id, self.core.main_window_id()).then_some(Message::Close)
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            // Keys a focused button or field used are theirs.
            event::listen_with(|e, status, _| match e {
                IcedEvent::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                    if status == event::Status::Ignored =>
                {
                    Some(Message::Key(key, modifiers))
                }
                // The "Pick a time" field takes Escape for itself; one press still leaves it.
                IcedEvent::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(keyboard::key::Named::Escape),
                    ..
                }) => Some(Message::PickLeft),
                IcedEvent::Window(cosmic::iced::window::Event::Focused) => Some(Message::Focused),
                _ => None,
            }),
            cosmic::iced::time::every(TICK).map(|_| Message::Tick),
        ];
        if self.worker.is_some() {
            all.push(worker::answers().map(|m| match m {
                crate::app::Message::Stored(done) => Message::Stored(done),
                _ => Message::Tick,
            }));
        }
        Subscription::batch(all)
    }

    fn view(&self) -> Element<'_, Message> {
        view::view(self)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Select(i) => self.selected = i.min(self.rows.len().saturating_sub(1)),
            Message::Done => self.done(),
            Message::Snooze(how) => return self.snooze(how),
            Message::More(open) => return self.more(open),
            Message::PickOpen => {
                self.menu = Menu::Pick(String::new());
                return widget::text_input::focus(self.pick_id.clone());
            }
            Message::PickInput(s) => self.menu = Menu::Pick(s),
            Message::PickSubmit => {
                if let Menu::Pick(text) = &self.menu
                    && let Some(t) = due::picked_time(text, self.now)
                {
                    return self.snooze(Snooze::At(t));
                }
            }
            Message::Later | Message::Close => return self.close(),
            Message::Focused => self.h24 = eds_calendar::clock::from_env(),
            Message::Retry => {
                self.now = crate::now();
                self.open();
            }
            Message::OpenApp => {
                if let Err(e) = std::env::current_exe()
                    .and_then(|p| std::process::Command::new(p).spawn().map(|_| ()))
                {
                    error!(
                        "open-failed",
                        "The main window could not be opened: {:?}",
                        e.kind()
                    );
                    return Task::none();
                }
                return self.close();
            }
            Message::Key(key, modifiers) => return self.key(key, modifiers),
            Message::Stored(done) => {
                if done.what != What::Save {
                    return Task::none();
                }
                let Some(uid) = self.busy.clone() else {
                    return Task::none();
                };
                if let Err(e) = &done.result {
                    error!("write-failed", "A reminder could not be completed: {e}");
                    return self.failed(fl!("due-done-failed"));
                }
                let Some(list) = self
                    .rows
                    .iter()
                    .find(|t| t.uid == uid)
                    .map(|t| t.list.clone())
                else {
                    return Task::none();
                };
                // The reminder is done either way; a service that does not answer only keeps its own note.
                return cosmic::task::future(async move {
                    if let Err(e) = alerts::dismiss(vec![(list, uid.clone())]).await {
                        warning!("dismiss-failed", "The alert was not dismissed: {e}");
                    }
                    Message::Dismissed(uid)
                });
            }
            Message::Dismissed(uid) => return self.finished(&uid),
            Message::Snoozed(uid, Ok(())) => return self.finished(&uid),
            Message::Snoozed(_, Err(e)) => {
                error!("snooze-failed", "A reminder was not snoozed: {e}");
                return self.failed(fl!("due-snooze-failed"));
            }
            Message::PickLeft => {
                if matches!(self.menu, Menu::Pick(_)) {
                    self.menu = Menu::Closed;
                }
            }
            Message::Tick => self.now = crate::now(),
        }
        Task::none()
    }
}
