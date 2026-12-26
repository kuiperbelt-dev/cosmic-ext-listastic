//! Every key the app handles. The handlers look keys up here and the shortcuts view lists this table.

use cosmic::iced::core::keyboard::{Key, Modifiers, key::Named};
use cosmic::widget::menu::KeyBind;
use cosmic::widget::menu::key_bind::Modifier::{self, Alt, Ctrl, Shift};

use crate::fl;

/// Where a binding applies, and the heading it is listed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Anywhere in the main window.
    Window,
    /// The list, while no text field has focus.
    List,
    /// A title being edited in its row.
    Row,
    QuickAdd,
    Due,
}

pub const GROUPS: [Group; 5] = [
    Group::Window,
    Group::List,
    Group::Row,
    Group::QuickAdd,
    Group::Due,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    New,
    Find,
    Close,
    Quit,
    Shortcuts,
    Settings,
    Back,
    SelectUp,
    SelectDown,
    MoveUp,
    MoveDown,
    Toggle,
    EditTitle,
    Delete,
    NextRow,
    Indent,
    Outdent,
    Add,
    NewLine,
    Cancel,
    Done,
    Snooze,
    SnoozeMore,
    Later,
}

pub struct Binding {
    pub group: Group,
    pub command: Command,
    pub chords: Vec<KeyBind>,
}

fn chord(modifiers: &[Modifier], key: Key) -> KeyBind {
    KeyBind {
        modifiers: modifiers.to_vec(),
        key,
    }
}

fn ch(c: &str) -> Key {
    Key::Character(c.into())
}

pub fn table() -> Vec<Binding> {
    use Command::*;
    use Group::*;
    let named = Key::Named;
    let one = |group, command, m: &[Modifier], key| Binding {
        group,
        command,
        chords: vec![chord(m, key)],
    };
    vec![
        one(Window, New, &[Ctrl], ch("n")),
        one(Window, Find, &[Ctrl], ch("f")),
        Binding {
            group: Window,
            command: Shortcuts,
            chords: vec![
                chord(&[Ctrl], ch("?")),
                chord(&[Ctrl, Shift], ch("?")),
                chord(&[Ctrl, Shift], ch("/")),
            ],
        },
        one(Window, Settings, &[Ctrl], ch(",")),
        one(Window, Back, &[], named(Named::Escape)),
        one(Window, Close, &[Ctrl], ch("w")),
        one(Window, Quit, &[Ctrl], ch("q")),
        one(List, SelectUp, &[], named(Named::ArrowUp)),
        one(List, SelectDown, &[], named(Named::ArrowDown)),
        one(List, MoveUp, &[Alt], named(Named::ArrowUp)),
        one(List, MoveDown, &[Alt], named(Named::ArrowDown)),
        one(List, Toggle, &[], ch(" ")),
        one(List, Delete, &[], named(Named::Delete)),
        Binding {
            group: List,
            command: EditTitle,
            chords: vec![
                chord(&[], named(Named::Enter)),
                chord(&[], named(Named::F2)),
            ],
        },
        one(Row, NextRow, &[], named(Named::Enter)),
        one(Row, Indent, &[], named(Named::Tab)),
        one(Row, Outdent, &[Shift], named(Named::Tab)),
        one(QuickAdd, Add, &[], named(Named::Enter)),
        one(QuickAdd, NewLine, &[Shift], named(Named::Enter)),
        one(QuickAdd, Cancel, &[], named(Named::Escape)),
        one(Due, Done, &[], named(Named::Enter)),
        one(Due, Snooze, &[], ch("s")),
        one(Due, SnoozeMore, &[], ch("m")),
        one(Due, Later, &[], named(Named::Escape)),
        one(Due, SelectUp, &[], named(Named::ArrowUp)),
        one(Due, SelectDown, &[], named(Named::ArrowDown)),
    ]
}

/// What `key` means in `group`.
pub fn command(group: Group, modifiers: Modifiers, key: &Key) -> Option<Command> {
    table()
        .into_iter()
        .find(|b| b.group == group && b.chords.iter().any(|c| c.matches(modifiers, key, None)))
        .map(|b| b.command)
}

pub fn group_name(g: Group) -> String {
    match g {
        Group::Window => fl!("keys-window"),
        Group::List => fl!("keys-list"),
        Group::Row => fl!("keys-row"),
        Group::QuickAdd => fl!("keys-quick"),
        Group::Due => fl!("due-title"),
    }
}

pub fn label(command: Command) -> String {
    use Command::*;
    match command {
        New => fl!("menu-new"),
        Find => fl!("menu-find"),
        Close => fl!("menu-close"),
        Quit => fl!("menu-quit"),
        Shortcuts => fl!("menu-shortcuts"),
        Settings => fl!("menu-settings"),
        Back => fl!("key-back"),
        SelectUp => fl!("key-select-up"),
        SelectDown => fl!("key-select-down"),
        MoveUp => fl!("key-move-up"),
        MoveDown => fl!("key-move-down"),
        Toggle => fl!("key-toggle"),
        EditTitle => fl!("key-edit-title"),
        Delete => fl!("menu-delete"),
        NextRow => fl!("key-next-row"),
        Indent => fl!("key-indent"),
        Outdent => fl!("key-outdent"),
        Add => fl!("key-add"),
        NewLine => fl!("key-new-line"),
        Cancel => fl!("cancel"),
        Done => fl!("key-done"),
        Snooze => fl!("due-snooze-10"),
        SnoozeMore => fl!("key-snooze-more"),
        Later => fl!("due-later"),
    }
}

fn key_name(key: &Key) -> String {
    match key {
        Key::Character(c) if c == " " => "Space".into(),
        Key::Character(c) => c.to_uppercase(),
        Key::Named(Named::ArrowUp) => "Up".into(),
        Key::Named(Named::ArrowDown) => "Down".into(),
        Key::Named(Named::Escape) => "Esc".into(),
        Key::Named(n) => format!("{n:?}"),
        Key::Unidentified => String::new(),
    }
}

/// The keys of a binding as written for people, such as `Alt+Up` or `Enter, F2`.
pub fn text(b: &Binding) -> String {
    let mut shown: Vec<String> = Vec::new();
    for c in &b.chords {
        // A shifted punctuation key is how Ctrl+? is typed, not a second shortcut.
        let punctuation = matches!(&c.key, Key::Character(k) if k == "?" || k == "/");
        if punctuation && c.modifiers.contains(&Shift) {
            continue;
        }
        let mut parts: Vec<String> = c
            .modifiers
            .iter()
            .map(|m| match m {
                Modifier::Ctrl => "Ctrl".into(),
                Modifier::Alt => "Alt".into(),
                Modifier::Shift => "Shift".into(),
                Modifier::Super => "Super".into(),
            })
            .collect();
        parts.push(key_name(&c.key));
        shown.push(parts.join("+"));
    }
    shown.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_mean_what_the_group_says() {
        let enter = Key::Named(Named::Enter);
        let none = Modifiers::empty();
        assert_eq!(command(Group::List, none, &enter), Some(Command::EditTitle));
        assert_eq!(command(Group::Row, none, &enter), Some(Command::NextRow));
        assert_eq!(command(Group::Due, none, &enter), Some(Command::Done));
        assert_eq!(
            command(Group::QuickAdd, Modifiers::SHIFT, &enter),
            Some(Command::NewLine)
        );
        let up = Key::Named(Named::ArrowUp);
        assert_eq!(
            command(Group::List, Modifiers::ALT, &up),
            Some(Command::MoveUp)
        );
        assert_eq!(command(Group::List, Modifiers::CTRL, &up), None);
        let delete = Key::Named(Named::Delete);
        assert_eq!(command(Group::List, none, &delete), Some(Command::Delete));
        // In a row being edited it deletes text.
        assert_eq!(command(Group::Row, none, &delete), None);
    }

    #[test]
    fn ctrl_question_mark_and_ctrl_shift_slash_both_open_the_shortcuts() {
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        for (m, k) in [(Modifiers::CTRL, "?"), (ctrl_shift, "?"), (ctrl_shift, "/")] {
            assert_eq!(
                command(Group::Window, m, &ch(k)),
                Some(Command::Shortcuts),
                "{k}"
            );
        }
    }

    #[test]
    fn keys_are_written_as_people_read_them_and_no_group_uses_one_twice() {
        let all = table();
        let of = |c| text(all.iter().find(|b| b.command == c).unwrap());
        assert_eq!(of(Command::Shortcuts), "Ctrl+?");
        assert_eq!(of(Command::EditTitle), "Enter, F2");
        assert_eq!(of(Command::MoveDown), "Alt+Down");
        assert_eq!(of(Command::Toggle), "Space");
        for g in GROUPS {
            let mut seen: Vec<(Vec<Modifier>, Key)> = Vec::new();
            for c in all.iter().filter(|b| b.group == g).flat_map(|b| &b.chords) {
                let k = (c.modifiers.clone(), c.key.clone());
                assert!(!seen.contains(&k), "{g:?} {k:?}");
                seen.push(k);
            }
        }
    }
}
