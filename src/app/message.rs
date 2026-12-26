//! The window's messages and the menu and key bindings.

use super::*;
use crate::keys::{self, Command, Group};
use cosmic::widget::color_picker::ColorPickerUpdate;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Nav {
    Smart(SmartList),
    List(String),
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
}

/// The app takes no command from a second launch; it only raises the running window.
#[derive(Clone, Debug)]
pub struct NoCommand;

impl std::fmt::Display for NoCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("none")
    }
}

impl cosmic::app::CosmicFlags for Flags {
    type SubCommand = NoCommand;
    type Args = Vec<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuAction {
    NewReminder,
    NewList,
    Find,
    Accounts,
    ToggleCompleted,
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
        .filter(|b| b.group == Group::Window || b.command == Command::Delete)
        .filter_map(|b| {
            let action = match b.command {
                // Listed beside the menu entry; the list itself takes the key.
                Command::Delete => MenuAction::DeleteReminder,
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
    Check(String),
    Search(String),
    SearchClear,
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
    Notify(usize),
    Repeat(usize),
    MoveToList(usize),
    Section(String),
    SubtaskInput(String),
    SubtaskAdd,
    DetailClose,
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
    DragSection(String),
    DragList(String),
    DragListLeave(String),
    SectionEditOpen(String),
    SectionEditInput(String),
    SectionEditSave,
    SectionEditClose,
    SectionDelete,
    SectionFold(String),
    SectionAdd,
    SectionInput(String),
    SectionNew(bool),
    ListNew,
    ListOpen(String),
    ListName(String),
    ListColor(String),
    ListSave,
    ListDelete,
    ListUndo(ToastId, u64),
    /// Undo in the toast of a new list closed before it was added.
    ListReopen(ToastId, u64),
    /// Undo in the toast of a deleted reminder, or of a repeating one that moved on.
    Undo(ToastId, u64),
    ListDrawerClose,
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
    Surface(cosmic::surface::Action),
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

pub const NOTIFY_MINUTES: [Option<u32>; 7] = [
    None,
    Some(0),
    Some(5),
    Some(15),
    Some(30),
    Some(60),
    Some(1440),
];
