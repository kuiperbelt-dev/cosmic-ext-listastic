//! The widgets: header, sidebar, list, quick add and the detail pane.

use cosmic::iced::advanced::text::{Ellipsize, EllipsizeHeightLimit};
use cosmic::iced::core::text::Wrapping;
use cosmic::iced::{Alignment, Color, Length};
use cosmic::widget::menu::Item;
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Application, Element, theme};
use cosmic_ext_parts::named::alone;
use cosmic_ext_parts::{empty, search, sidebar};
use reminders_core::smart::{self, Section, SectionKey, SmartList};
use reminders_core::{Due, Priority, Task, TaskList, is_entry};

use crate::app::{
    App, DatePreset, DueField, Kind, ListEdit, MenuAction, Message, NOTIFY_MINUTES, NOTIFY_ON_DATE,
    Nav, SectionEdit,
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
        Item::Button(fl!("menu-new-list"), None, MenuAction::NewList),
        Item::Divider,
        Item::Button(fl!("menu-accounts"), None, MenuAction::Accounts),
        Item::Divider,
        Item::Button(fl!("menu-quit"), None, MenuAction::Quit),
    ];
    let what = |kind| match kind {
        Kind::Check => fl!("step-check"),
        Kind::Reopen => fl!("step-reopen"),
        Kind::Move => fl!("step-move"),
        Kind::Delete => fl!("step-delete"),
        Kind::Date => fl!("step-date"),
    };
    let edit = vec![
        match app.undoes() {
            Some(k) => Item::Button(fl!("undo-what", what = what(k)), None, MenuAction::Undo),
            None => Item::ButtonDisabled(fl!("undo"), None, MenuAction::Undo),
        },
        match app.redoes() {
            Some(k) => Item::Button(fl!("redo-what", what = what(k)), None, MenuAction::Redo),
            None => Item::ButtonDisabled(fl!("redo"), None, MenuAction::Redo),
        },
        Item::Divider,
        if has_selection {
            Item::Button(fl!("menu-copy"), None, MenuAction::CopyReminder)
        } else {
            Item::ButtonDisabled(fl!("menu-copy"), None, MenuAction::CopyReminder)
        },
        Item::Divider,
        Item::Button(fl!("menu-find"), None, MenuAction::Find),
        Item::Divider,
        match app.open_list().filter(|id| app.list_of(id).is_some()) {
            Some(_) => Item::Button(fl!("menu-list-edit"), None, MenuAction::EditList),
            None => Item::ButtonDisabled(fl!("menu-list-edit"), None, MenuAction::EditList),
        },
        match app.open_list().filter(|id| app.deletable(id)) {
            Some(_) => Item::Button(fl!("list-delete"), None, MenuAction::DeleteList),
            None => Item::ButtonDisabled(fl!("list-delete"), None, MenuAction::DeleteList),
        },
        Item::Divider,
        if has_selection {
            Item::Button(fl!("menu-delete"), None, MenuAction::DeleteReminder)
        } else {
            Item::ButtonDisabled(fl!("menu-delete"), None, MenuAction::DeleteReminder)
        },
    ];
    let completed_shown = matches!(&app.nav, Nav::List(id) if app.completed_shown.contains(id));
    let view = vec![
        Item::CheckBox(
            fl!("menu-sidebar"),
            None,
            app.sidebar_shown(),
            MenuAction::Sidebar,
        ),
        if in_list {
            Item::CheckBox(
                fl!("menu-completed"),
                None,
                completed_shown,
                MenuAction::ToggleCompleted,
            )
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
    // A small window has the list's own way back to the sidebar, and no room for a button beside the menus.
    let sidebar_button = (!app.core().is_condensed()).then(|| {
        widget::nav_bar_toggle()
            .active(app.sidebar_shown())
            .on_toggle(Message::Menu(MenuAction::Sidebar))
            .into()
    });
    let menus = bar.into_element(
        app.core(),
        &app.keybinds,
        app.menus.id(),
        Message::Surface,
        vec![
            (fl!("menu-file"), file),
            (fl!("menu-edit"), edit),
            (fl!("menu-view"), view),
        ],
    );
    // The sidebar button before it comes and goes with the window's width.
    sidebar_button.into_iter().chain([alone(menus)]).collect()
}

/// The search box in its place for the window's width.
fn search_field(app: &App, form: search::Form) -> Element<'_, Message> {
    search::field(
        form,
        app.search_id.clone(),
        fl!("search-placeholder"),
        &app.search,
        Message::Search,
        Message::SearchClear,
    )
}

pub fn header_center(app: &App) -> Vec<Element<'_, Message>> {
    match app.search_form() {
        form @ search::Form::Header(_) => vec![search_field(app, form)],
        search::Form::Button | search::Form::Line => Vec::new(),
    }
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
    let mut v = vec![loading_sign(app)];
    if !matches!(app.search_form(), search::Form::Header(_)) {
        v.push(search::magnifier(
            fl!("search-tip"),
            Message::Menu(MenuAction::Find),
        ));
    }
    v.push(
        button::standard(fl!("new-reminder"))
            .leading_icon(icon::from_name("list-add-symbolic").size(16))
            .on_press(Message::QuickOpen)
            .into(),
    );
    v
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

/// A name cut to fit a dropdown, which does not shorten what it shows itself.
pub(crate) fn short(name: &str) -> String {
    const MOST: usize = 24;
    if name.chars().count() <= MOST {
        return name.to_string();
    }
    let kept: String = name.chars().take(MOST - 1).collect();
    format!("{}\u{2026}", kept.trim_end())
}

pub(crate) fn accent() -> Color {
    theme::active().cosmic().accent.base.into()
}

/// How far apart two colors are to the eye, from 1 to 21 (WCAG).
fn contrast(a: Color, b: Color) -> f32 {
    let light = |c: Color| {
        let part = |v: f32| match v <= 0.04045 {
            true => v / 12.92,
            false => ((v + 0.055) / 1.055).powf(2.4),
        };
        0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The one of black and white that reads better on `on`.
pub(crate) fn mark_on(on: Color) -> Color {
    match contrast(Color::WHITE, on) > contrast(Color::BLACK, on) {
        true => Color::WHITE,
        false => Color::BLACK,
    }
}

/// `color`, darkened or lightened only as far as it takes to stand `min` to 1 against `background`.
fn readable_on(color: Color, background: Color, min: f32) -> Color {
    let end = mark_on(background);
    let step = |n: u8| {
        let t = f32::from(n) / 20.0;
        let mix = |c: f32, e: f32| c + (e - c) * t;
        Color::from_rgb(
            mix(color.r, end.r),
            mix(color.g, end.g),
            mix(color.b, end.b),
        )
    };
    (0..=20)
        .map(step)
        .find(|c| contrast(*c, background) >= min)
        .unwrap_or(end)
}

/// A list's color as text or a ring on the window: 4.5 to 1 for text.
pub(crate) fn readable(color: Color, min: f32) -> Color {
    readable_on(
        color,
        theme::active().cosmic().background(false).base.into(),
        min,
    )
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

/// A symbolic icon in black or white, whichever reads on the disc of color `on` behind it.
pub(crate) fn mark<'a, M: 'a>(name: &'static str, size: u16, on: Color) -> Element<'a, M> {
    let color = mark_on(on);
    icon::from_name(name)
        .size(size)
        .icon()
        .class(theme::Svg::Custom(std::rc::Rc::new(move |_| {
            cosmic::iced::widget::svg::Style { color: Some(color) }
        })))
        .into()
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
    let base = || theme::Button::ListItem(theme::active().cosmic().radius_s());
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
        None if compact && app.sidebar_open => r = r.push(side_pane(app, true)),
        None if compact => r = r.push(main_pane(app, true, false)),
        t => {
            r = r
                .push_maybe(app.sidebar_shown().then(|| side_pane(app, false)))
                .push(main_pane(app, false, t.is_some()))
                .push_maybe(t.map(|t| detail(app, t, false)))
        }
    }
    container(r)
        .padding([0, sp.space_s, sp.space_s, sp.space_s])
        .into()
}

mod deleted_pane;
pub use deleted_pane::purge_dialog;
mod detail_pane;
mod drawer;
mod keyed;
mod list_pane;
mod long_list;
mod repeat_notice;
pub use repeat_notice::with_repeat_notice;
mod settings;
mod shortcuts;
mod sidebar_pane;

pub(crate) use detail_pane::chip;
use detail_pane::detail;
pub use drawer::list_drawer;
pub(crate) use keyed::{
    field_editor, keyed_dropdown, keyed_dropdown_wide, skip_tab, tab_stop, unreadable_field,
};
use list_pane::main_pane;
pub use settings::settings;
pub use shortcuts::shortcuts;
use sidebar_pane::side_pane;
