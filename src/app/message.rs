//! The window's messages and the menu and key bindings.

use super::*;
use crate::keys::{self, Command, Group};
use cosmic::widget::color_picker::ColorPickerUpdate;
use reminders_core::model::{DAY_BEFORE, ON_THE_DAY};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Nav {
    Smart(SmartList),
    List(String),
    /// Recently deleted.
    Deleted,
}

/// What the command line asked for.
#[derive(Clone, Debug, Default)]
pub struct Flags {
    pub demo: bool,
    /// Keep the lists as files on this computer instead of reading Evolution Data Server.
    pub files: bool,
    /// Every store write takes this many milliseconds: for checking that the window stays usable.
    pub slow_store_ms: Option<u64>,
    /// Every store write fails: for checking that the window puts back what was not stored.
    pub fail_store: bool,
    /// Open quick add with this text filled in.
    pub quick: Option<String>,
    /// A reminder or a search to show.
    pub ask: Option<Ask>,
}

/// What a second launch hands to the window that is open. Without one it only raises the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The reminder a search result stands for, see [`crate::searching::result_id`].
    Reminder(String),
    /// Show the search with these words.
    Search(Vec<String>),
}

impl Ask {
    const REMINDER: &str = "open-reminder";
    const SEARCH: &str = "search";

    pub fn args(&self) -> &[String] {
        match self {
            Ask::Reminder(id) => std::slice::from_ref(id),
            Ask::Search(words) => words,
        }
    }

    /// From a command line or the bus: the action's name and what follows it.
    pub fn read(action: &str, args: &[String]) -> Option<Ask> {
        match (action, args) {
            (Ask::REMINDER, [id]) => Some(Ask::Reminder(id.clone())),
            (Ask::SEARCH, words) => Some(Ask::Search(words.to_vec())),
            _ => None,
        }
    }
}

impl std::fmt::Display for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Ask::Reminder(_) => Ask::REMINDER,
            Ask::Search(_) => Ask::SEARCH,
        })
    }
}

impl cosmic::app::CosmicFlags for Flags {
    type SubCommand = Ask;
    type Args = Vec<String>;

    fn action(&self) -> Option<&Ask> {
        self.ask.as_ref()
    }

    fn args(&self) -> Vec<&str> {
        let args = self.ask.as_ref().map(Ask::args).unwrap_or_default();
        args.iter().map(String::as_str).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuAction {
    NewReminder,
    NewList,
    /// From a row's right-click menu.
    Row(RowAction),
    EditList,
    DeleteList,
    /// From a list's right-click menu.
    EditRowList,
    DeleteRowList,
    Find,
    Undo,
    Redo,
    Sidebar,
    Accounts,
    ToggleCompleted,
    CopyReminder,
    DeleteReminder,
    Settings,
    Shortcuts,
    About,
    Close,
    Quit,
}

impl menu::Action for MenuAction {
    type Message = Message;

    fn message(&self) -> Message {
        Message::Menu(*self)
    }
}

/// The shortcut each menu entry shows: the first chord of its command.
pub fn keybinds() -> HashMap<KeyBind, MenuAction> {
    keys::table()
        .into_iter()
        .filter(|b| {
            b.group == Group::Window
                || matches!(
                    b.command,
                    Command::Copy | Command::Delete | Command::Undo | Command::Redo
                )
        })
        .filter_map(|b| {
            let action = match b.command {
                // Listed beside the menu entry; the list itself takes the key.
                Command::Copy => MenuAction::CopyReminder,
                Command::Delete => MenuAction::DeleteReminder,
                Command::Undo => MenuAction::Undo,
                Command::Redo => MenuAction::Redo,
                c => menu_action(c)?,
            };
            Some((b.chords.into_iter().next()?, action))
        })
        .collect()
}

pub fn menu_action(c: Command) -> Option<MenuAction> {
    Some(match c {
        Command::New => MenuAction::NewReminder,
        Command::Find => MenuAction::Find,
        Command::Sidebar => MenuAction::Sidebar,
        Command::Close => MenuAction::Close,
        Command::Quit => MenuAction::Quit,
        Command::Shortcuts => MenuAction::Shortcuts,
        Command::Settings => MenuAction::Settings,
        _ => return None,
    })
}

/// What the context drawer shows beside the list drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawer {
    Settings,
    Shortcuts,
    About,
}

pub use reminders_core::plan::Planned as QuickPreview;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatePreset {
    Today,
    Tomorrow,
    NextWeek,
}

#[derive(Clone, Debug)]
pub enum Message {
    Nav(Nav),
    Select(String),
    /// A right press on a reminder's row, or on a list's.
    ContextRow(String),
    ContextList(String),
    ContextOpen(bool),
    Check(String),
    Search(String),
    SearchClear,
    FocusSearch,
    QuickOpen,
    QuickAction(text_editor::Action),
    QuickSubmit,
    QuickClose,
    ToggleCompleted,
    Title(String),
    NotesAction(text_editor::Action),
    Flag(bool),
    Priority(Priority),
    DatePreset(DatePreset),
    DueInput(DueField, String),
    DueRead(DueField, u64),
    DueSubmit(DueField),
    DueLeft(DueField),
    DateClear,
    TimeClear,
    PickerToggle,
    PickerStep(i32),
    PickerKey(mini_month::Action),
    PickerSelect(NaiveDate),
    Notify(Option<i32>),
    Repeat(usize),
    MoveToList(usize),
    Section(String),
    SubtaskInput(String),
    SubtaskAdd,
    DetailClose,
    /// A checked reminder has been in view long enough.
    Leave(u64),
    Left(u64),
    Delete,
    EditEnter,
    EditDone,
    /// A key the list handles, with the id of the text field that has focus (if any) from the window.
    ListKey {
        key: Key,
        modifiers: Modifiers,
        focused: Option<widget::Id>,
    },
    DragStart(String),
    DragOver(String),
    DragEnd,
    /// The dragged reminder has left the window, for another program.
    DragOut,
    DragSection(String),
    /// The pointer pressed a list in the sidebar.
    ListPress(String),
    /// The pointer came over a list in the sidebar, at this place among the lists.
    DragList(String, usize),
    DragListLeave(String),
    SectionEditOpen(String),
    SectionEditInput(String),
    SectionEditSave,
    SectionEditClose,
    SectionDelete,
    /// Enter in a text field while searching, with the field that has the keyboard.
    SearchEnter(Option<widget::Id>),
    /// Folds Today's overdue section, or opens it.
    OverdueFold,
    SectionFold(String),
    SectionAdd,
    SectionInput(String),
    SectionNew(bool),
    ListNew,
    ListOpen(String),
    ListName(String),
    ListColor(String),
    ListSave,
    /// The list's name has not changed for a while.
    ListFlush(u64),
    Snoozes(Vec<((String, String), i64)>),
    ListDelete,
    ListUndo(ToastId, u64),
    /// Undo in the toast of a new list closed before it was added.
    ListReopen(ToastId, u64),
    /// Undo in the toast of a deleted reminder, or of a repeating one that moved on.
    Undo(ToastId, u64),
    ListDrawerClose,
    /// Restore, on the entry of Recently deleted with this id.
    Restore(String),
    /// "Delete forever" on one entry, or "Empty…" for all: asked first.
    PurgeAsk(Option<String>),
    Purge,
    PurgeKeep,
    /// The buttons of the notice about a repeat, by the number it carries.
    RepeatYes(u64),
    RepeatOpen(u64),
    RepeatUndo(u64),
    /// Closed, or its time ran out.
    RepeatClose(u64),
    Flush(u64),
    Tick,
    /// The loading sign is due.
    SignDue,
    /// The window got the keyboard focus.
    Focused,
    /// The store thread finished a write.
    Stored(Box<crate::worker::Done>),
    MigrateStart,
    MigrateRetry,
    MigrateLater,
    MigrateNever,
    MigrateClose,
    /// The list drawer's "quick add saves here" box.
    ListDefault(bool),
    /// The store's copy of the lists changed (another program wrote to EDS, or an account synced).
    StoreChanged,
    /// Whether each online account works.
    Accounts(Vec<eds_calendar::health::Account>),
    /// Close on the bar of the account with this UID.
    CloseSignIn(String),
    AccountsDialogClose,
    /// A dialog has opened while the widget with this id had the focus.
    DialogFrom(Option<widget::Id>),
    ColorCustom,
    ColorMix(ColorPickerUpdate),
    ColorUse,
    ColorCancel,
    Copy(String),
    Menu(MenuAction),
    DrawerClose,
    Sync(super::sync::Msg),
    /// The alert service was started, or could not be had.
    AlertsStarted(eds_calendar::alerts::Service),
    CloseAlertsLine,
    /// Whether the service is on the bus, and whether Evolution's notifier runs.
    AlertsChecked(eds_calendar::alerts::Service, bool),
    AlertsFrom(eds_calendar::alerts::Alerter),
    /// What a choice of who alerts came to.
    AlerterChosen(Result<eds_calendar::alerts::Chosen, std::io::ErrorKind>),
    QuitNow,
    SettingsList(usize),
    Sidebar(bool),
    OpenUrl(String),
    Key {
        key: Key,
        modifiers: Modifiers,
        captured: bool,
    },
    CloseToast(ToastId),
    /// Another app asks about a reminder, or one is to be copied as a card.
    Scrap(crate::scrap::Msg),
    Surface(cosmic::surface::Action<Message>),
}

impl Message {
    /// Whether this is something done in the detail pane that would change the selected reminder.
    pub fn edits_the_selected(&self) -> bool {
        matches!(
            self,
            Message::Title(_)
                | Message::Flag(_)
                | Message::Priority(_)
                | Message::DatePreset(_)
                | Message::DueInput(..)
                | Message::DueSubmit(_)
                | Message::DateClear
                | Message::TimeClear
                | Message::PickerSelect(_)
                | Message::Notify(_)
                | Message::Repeat(_)
                | Message::MoveToList(_)
                | Message::Section(_)
                | Message::SubtaskInput(_)
                | Message::SubtaskAdd
                | Message::Delete
        )
    }
}

pub const NOTIFY_MINUTES: [Option<i32>; 7] = [
    None,
    Some(0),
    Some(5),
    Some(15),
    Some(30),
    Some(60),
    Some(1440),
];

/// The choices for a date with no time, which counts from its midnight.
pub const NOTIFY_ON_DATE: [Option<i32>; 3] = [None, Some(ON_THE_DAY), Some(DAY_BEFORE)];
