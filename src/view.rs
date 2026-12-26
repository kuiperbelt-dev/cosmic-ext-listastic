//! The widgets: header, sidebar, list, quick add and the detail pane.

use cosmic::iced::advanced::text::{Ellipsize, EllipsizeHeightLimit};
use cosmic::iced::core::text::Wrapping;
use cosmic::iced::{Alignment, Color, Length};
use cosmic::widget::menu::Item;
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Application, Element, theme};
use reminders_core::smart::{self, Section, SectionKey, SmartList};
use reminders_core::{Due, Priority, Task, TaskList, is_entry};

use crate::app::{
    App, DatePreset, DueField, ListEdit, MenuAction, Message, NOTIFY_MINUTES, Nav, SectionEdit,
};
use crate::fl;
use crate::fmt;

pub const SIDEBAR_W: f32 = 260.0;
pub const DETAIL_W: f32 = 370.0;
pub(crate) const CHECK: f32 = 22.0;

// ---- header

pub fn header_start(app: &App) -> Vec<Element<'_, Message>> {
    let has_selection = app.selected.is_some();
    let in_list = matches!(app.nav, Nav::List(_));
    let file = vec![
        Item::Button(fl!("menu-new"), None, MenuAction::NewReminder),
        Item::Divider,
        Item::Button(fl!("menu-accounts"), None, MenuAction::Accounts),
        Item::Divider,
        Item::Button(fl!("menu-close"), None, MenuAction::Close),
        Item::Button(fl!("menu-quit"), None, MenuAction::Quit),
    ];
    let edit = vec![if has_selection {
        Item::Button(fl!("menu-delete"), None, MenuAction::DeleteReminder)
    } else {
        Item::ButtonDisabled(fl!("menu-delete"), None, MenuAction::DeleteReminder)
    }];
    let view = vec![
        Item::Button(fl!("menu-find"), None, MenuAction::Find),
        if in_list {
            Item::Button(fl!("menu-completed"), None, MenuAction::ToggleCompleted)
        } else {
            Item::ButtonDisabled(fl!("menu-completed"), None, MenuAction::ToggleCompleted)
        },
        Item::Divider,
        Item::Button(fl!("menu-settings"), None, MenuAction::Settings),
        Item::Button(fl!("menu-shortcuts-item"), None, MenuAction::Shortcuts),
        Item::Divider,
        Item::Button(
            fl!("menu-about", name = crate::APP_NAME),
            None,
            MenuAction::About,
        ),
    ];
    // Wide enough for the longest entry and its shortcut.
    let bar = widget::responsive_menu_bar()
        // Rows that fit their content: a separator is a line, not a row's height.
        .item_height(widget::menu::ItemHeight::Dynamic(40))
        .item_width(widget::menu::ItemWidth::Uniform(280));
    vec![bar.into_element(
        app.core(),
        &app.keybinds,
        app.menus.id(),
        Message::Surface,
        vec![
            (fl!("menu-file"), file),
            (fl!("menu-edit"), edit),
            (fl!("menu-view"), view),
        ],
    )]
}

/// The search field, `width` wide.
fn search_field(app: &App, width: Length) -> Element<'_, Message> {
    let input = widget::search_input(fl!("search-placeholder"), app.search.as_str())
        .id(app.search_id.clone())
        .on_input(Message::Search)
        .width(width);
    if app.search.is_empty() {
        input.into()
    } else {
        input.on_clear(Message::SearchClear).into()
    }
}

pub fn header_center(app: &App) -> Vec<Element<'_, Message>> {
    // A small window has it above the list instead.
    if app.core().is_condensed() {
        return Vec::new();
    }
    vec![search_field(app, Length::Fixed(320.0))]
}

/// A spinner while something is still being read, in a place that is there either way.
fn loading_sign(app: &App) -> Element<'_, Message> {
    let size = f32::from(theme::spacing().space_s);
    let inner: Element<'_, Message> = if app.loading_sign.shown(std::time::Instant::now()) {
        widget::tooltip(
            widget::indeterminate_circular().size(size),
            text::body(fl!("loading")),
            widget::tooltip::Position::Bottom,
        )
        .into()
    } else {
        widget::space::horizontal().width(0.0).into()
    };
    container(inner)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

pub fn header_end(app: &App) -> Vec<Element<'_, Message>> {
    // A small window has no room for the button; the list's own New row does the same.
    if app.core().is_condensed() {
        return vec![loading_sign(app)];
    }
    vec![
        loading_sign(app),
        button::standard(fl!("new-reminder"))
            .leading_icon(icon::from_name("list-add-symbolic").size(16))
            .on_press(Message::QuickOpen)
            .into(),
    ]
}

// ---- shared pieces

pub(crate) fn muted(t: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style {
        color: Some(t.cosmic().palette.neutral_8.into()),
        ..Default::default()
    }
}

pub(crate) fn red(t: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style {
        color: Some(t.cosmic().destructive_text_color().into()),
        ..Default::default()
    }
}

pub(crate) fn accent_text(t: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style {
        color: Some(t.cosmic().accent_text_color().into()),
        ..Default::default()
    }
}

fn tinted(color: Color) -> theme::Text {
    theme::Text::Color(color)
}

pub(crate) fn one_line<'a>(t: widget::Text<'a, cosmic::Theme>) -> widget::Text<'a, cosmic::Theme> {
    t.wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
}

pub(crate) fn accent() -> Color {
    theme::active().cosmic().accent.base.into()
}

/// A list's own color, or the theme accent when it has none.
pub(crate) fn list_color(l: Option<&TaskList>) -> Color {
    l.and_then(|l| l.color.as_deref())
        .and_then(fmt::parse_hex)
        .map(|[r, g, b]| Color::from_rgb8(r, g, b))
        .unwrap_or_else(accent)
}

fn smart_color(s: SmartList) -> Color {
    let c = theme::active();
    let c = c.cosmic();
    match s {
        SmartList::Today => c.accent.base.into(),
        SmartList::Scheduled => c.destructive.base.into(),
        SmartList::Flagged => c.warning.base.into(),
        SmartList::All | SmartList::Completed => c.palette.neutral_6.into(),
    }
}

fn smart_icon(s: SmartList) -> &'static str {
    match s {
        SmartList::Today => "office-calendar-symbolic",
        SmartList::Scheduled => "x-office-calendar-symbolic",
        SmartList::All => "view-list-symbolic",
        SmartList::Flagged => "mail-flag-symbolic",
        SmartList::Completed => "object-select-symbolic",
    }
}

fn smart_name(s: SmartList) -> String {
    match s {
        SmartList::Today => fl!("smart-today"),
        SmartList::Scheduled => fl!("smart-scheduled"),
        SmartList::All => fl!("smart-all"),
        SmartList::Flagged => fl!("smart-flagged"),
        SmartList::Completed => fl!("smart-completed"),
    }
}

pub(crate) fn disc<'a, M: 'a>(
    color: Color,
    size: f32,
    inner: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let c = container(inner.unwrap_or_else(|| widget::space::horizontal().width(0.0).into()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .class(theme::Container::custom(move |_| {
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(color)),
                border: cosmic::iced::Border {
                    radius: (size / 2.0).into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }));
    c.into()
}

/// The check circle of a row: an outline in the list color, filled when done.
fn check_circle<'a>(color: Color, done: bool) -> Element<'a, Message> {
    let mark: Option<Element<'a, Message>> =
        done.then(|| icon::from_name("object-select-symbolic").size(14).into());
    let fill = if done { color } else { Color::TRANSPARENT };
    container(mark.unwrap_or_else(|| widget::space::horizontal().width(0.0).into()))
        .width(Length::Fixed(CHECK))
        .height(Length::Fixed(CHECK))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .class(theme::Container::custom(move |_| {
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(fill)),
                border: cosmic::iced::Border {
                    radius: (CHECK / 2.0).into(),
                    width: 2.0,
                    color,
                },
                ..Default::default()
            }
        }))
        .into()
}

pub(crate) fn row_button(selected: bool) -> theme::Button {
    button_class(selected, false)
}

/// A button that is tinted with the accent when selected, and with the component color when `filled`.
fn button_class(selected: bool, filled: bool) -> theme::Button {
    use cosmic::widget::button::{Catalog, Style};
    let base = || theme::Button::ListItem([8.0; 4]);
    let tint = move |t: &cosmic::Theme, mut s: Style| {
        if selected {
            let mut c: Color = t.cosmic().accent.base.into();
            c.a = t.cosmic().small_widget_divider().alpha;
            s.background = Some(cosmic::iced::Background::Color(c));
        } else if filled {
            s.background = Some(cosmic::iced::Background::Color(
                t.cosmic().primary_component_color().into(),
            ));
        }
        s
    };
    theme::Button::Custom {
        active: Box::new(move |f, t| tint(t, t.active(f, false, &base()))),
        disabled: Box::new(move |t| t.disabled(&base())),
        hovered: Box::new(move |f, t| tint(t, t.hovered(f, false, &base()))),
        pressed: Box::new(move |f, t| tint(t, t.pressed(f, false, &base()))),
    }
}

pub(crate) fn divider<'a>() -> Element<'a, Message> {
    container(widget::space::vertical().height(1.0))
        .width(Length::Fill)
        .class(theme::Container::custom(|t| {
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(
                    t.cosmic().bg_divider().into(),
                )),
                ..Default::default()
            }
        }))
        .into()
}

// ---- layout

/// Below this window width the detail pane takes the whole window instead of sitting beside the list.
pub const NARROW_W: f32 = 900.0;

pub fn content(app: &App) -> Element<'_, Message> {
    // In a window libcosmic calls condensed, the sidebar and the list take turns.
    let compact = app.core().is_condensed();
    widget::responsive(move |size| layout(app, size.width < NARROW_W, compact)).into()
}

fn layout(app: &App, narrow: bool, compact: bool) -> Element<'_, Message> {
    let sp = theme::spacing();
    let mut r = row::with_capacity(3)
        .spacing(sp.space_s)
        .height(Length::Fill);
    match app.selected_task() {
        Some(t) if narrow => r = r.push(detail(app, t, true)),
        None if compact && app.sidebar_open => r = r.push(sidebar(app, true)),
        None if compact => r = r.push(main_pane(app, true)),
        Some(t) => {
            r = r
                .push(sidebar(app, false))
                .push(main_pane(app, false))
                .push(detail(app, t, false))
        }
        None => {
            r = r.push(sidebar(app, false)).push(main_pane(app, false));
        }
    }
    container(r)
        .padding([0, sp.space_s, sp.space_s, sp.space_s])
        .into()
}

mod detail_pane;
mod drawer;
mod keyed;
mod list_pane;
mod long_list;
mod settings;
mod shortcuts;
mod sidebar_pane;

pub(crate) use detail_pane::chip;
use detail_pane::detail;
pub use drawer::list_drawer;
pub(crate) use keyed::{field_editor, keyed_dropdown, unreadable_field};
use list_pane::main_pane;
pub use settings::settings;
pub use shortcuts::shortcuts;
use sidebar_pane::sidebar;
