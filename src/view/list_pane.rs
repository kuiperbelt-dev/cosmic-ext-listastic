//! Main pane of the window.

use super::long_list::{Line, LongList};
use super::*;
use crate::app::{RowAction, Silence, window_line};
use crate::keys::{Command, Group};
use account_bar::slots;
use cosmic::widget::menu::{Item, KeyBind};
use cosmic_ext_parts::motion::{self, Fold};
use cosmic_ext_parts::named::alone;
use std::collections::HashMap;

/// The "+ Section" button, or the field for its name.
fn section_field<'a>(app: &'a App, l: Option<&TaskList>) -> Vec<Element<'a, Message>> {
    let writable = l.is_some_and(|l| app.changeable(&l.id));
    let mut v: Vec<Element<'a, Message>> = Vec::new();
    if writable {
        v.push(match &app.section_text {
            Some(text) => widget::text_input(fl!("section-name-placeholder"), text.as_str())
                .id(app.section_id.clone())
                .on_input(Message::SectionInput)
                .on_submit(|_| Message::SectionAdd)
                .width(Length::Fixed(180.0))
                .into(),
            None => button::standard(fl!("section-add"))
                .on_press(Message::SectionNew(true))
                .into(),
        });
    }
    v
}

/// How a section is titled, and whether it is drawn as a warning.
fn section_title(key: &SectionKey, app: &App) -> Option<(String, bool)> {
    Some(match key {
        SectionKey::Overdue => (fl!("section-overdue"), true),
        SectionKey::AnyTime => (fl!("section-any-time"), false),
        SectionKey::Morning => (fl!("section-morning"), false),
        SectionKey::Afternoon => (fl!("section-afternoon"), false),
        SectionKey::Tonight => (fl!("section-tonight"), false),
        SectionKey::Day(d) => (fmt::day_heading(*d, app.now), *d < app.now.date()),
        SectionKey::Plain => return None,
        SectionKey::Named(n) => (n.clone(), false),
    })
}

fn open_count(app: &App, secs: &[Section]) -> usize {
    let rows = secs.iter().flat_map(|s| &s.rows);
    rows.filter(|r| app.tasks[r.index].completed.is_none() && !app.tasks[r.index].done)
        .count()
}

fn heading_color(app: &App) -> Color {
    match &app.nav {
        _ if !app.search.is_empty() => accent(),
        Nav::Smart(SmartList::Today) => accent(),
        Nav::Smart(s) => smart_color(*s),
        Nav::List(id) => list_color(app.list_of(id)),
        Nav::Deleted => accent(),
    }
}

/// Whether a new reminder belongs in the view on show: not in Flagged or Completed, a read-only list, or
/// while there is no list at all.
fn takes_new(app: &App) -> bool {
    !app.lists.is_empty()
        && match &app.nav {
            _ if !app.search.is_empty() => true,
            Nav::Deleted => false,
            Nav::Smart(s) => !matches!(s, SmartList::Flagged | SmartList::Completed),
            Nav::List(id) => app.list_of(id).is_none_or(|l| l.caps.writable),
        }
}

/// Whether the middle of an empty view already offers a new reminder.
fn middle_offers_new(app: &App) -> bool {
    takes_new(app)
        && app.search.is_empty()
        && !app.view_loading()
        && !matches!(&app.nav, Nav::List(id) if app.unread.contains(id))
}

/// What an empty view says, and what can be done next.
fn empty_state(app: &App) -> Element<'_, Message> {
    if app.view_loading() {
        return widget::space::horizontal().width(0.0).into();
    }
    if !app.search.is_empty() {
        return empty::page("system-search-symbolic", fl!("empty-search")).view();
    }
    let add = || (fl!("menu-new"), Message::QuickOpen);
    let accounts = || (fl!("menu-accounts"), Message::Menu(MenuAction::Accounts));
    if app.lists.is_empty() {
        return empty::page("view-list-symbolic", fl!("empty-no-lists"))
            .buttons([(fl!("list-add"), Message::ListNew), accounts()])
            .view();
    }
    if matches!(&app.nav, Nav::List(id) if app.unread.contains(id)) {
        return empty::page("dialog-warning-symbolic", fl!("empty-unread"))
            .line(fl!("empty-unread-body", app = crate::APP_NAME))
            .view();
    }
    if app.tasks.is_empty() {
        return empty::page("view-list-symbolic", fl!("empty-first"))
            .buttons([add(), accounts()])
            .view();
    }
    let page = match &app.nav {
        // The page is `deleted_pane`'s.
        Nav::Deleted => return widget::space::horizontal().width(0.0).into(),
        Nav::Smart(s) => {
            let title = match s {
                SmartList::Today => fl!("empty-today"),
                SmartList::Scheduled => fl!("empty-scheduled"),
                SmartList::Flagged => fl!("empty-flagged"),
                SmartList::Completed => fl!("empty-completed"),
                SmartList::All => fl!("empty-all"),
            };
            let page = empty::page(smart_icon(*s), title);
            match takes_new(app) {
                true => page.buttons([add()]),
                false => page,
            }
        }
        Nav::List(_) => {
            let page = empty::page("view-list-symbolic", fl!("empty-list"));
            if !takes_new(app) {
                page.line(fl!("list-read-only"))
            } else {
                page.buttons([add()])
            }
        }
    };
    page.view()
}

/// `beside`: the details stand next to it, so its bars keep their buttons under the text.
pub(super) fn main_pane(app: &App, compact: bool, beside: bool) -> Element<'_, Message> {
    if app.nav == Nav::Deleted && app.search.is_empty() {
        return super::deleted_pane::pane(app, compact);
    }
    let sp = theme::spacing();
    let (secs, show_list) = app.view_sections();
    let total: usize = secs.iter().map(|s| s.rows.len()).sum();
    let color = readable(heading_color(app), 4.5);
    let (title, subtitle): (String, Option<Element<'_, Message>>) = if !app.search.is_empty() {
        (fl!("search-results"), None)
    } else {
        match &app.nav {
            Nav::Deleted => (String::new(), None),
            Nav::Smart(s) => {
                let sub = (*s == SmartList::Today).then(|| {
                    text::caption(fmt::long_date(app.now.date()))
                        .class(theme::Text::Custom(muted))
                        .into()
                });
                (smart_name(*s), sub)
            }
            Nav::List(id) => {
                let l = app.list_of(id);
                let done = app.tasks.iter().filter(|t| &t.list == id && t.done).count();
                let shown = app.completed_shown.contains(id);
                let link = (done > 0).then(|| {
                    button::link(if shown {
                        fl!("hide-completed")
                    } else {
                        fl!("show-completed", count = done)
                    })
                    // Room above and below the words, so it takes a click as a control does.
                    .padding([sp.space_xxxs, 0])
                    .on_press(Message::ToggleCompleted)
                });
                let mut items: Vec<Element<'_, Message>> = vec![
                    text::caption(l.map(|l| l.account.clone()).unwrap_or_default())
                        .class(theme::Text::Custom(muted))
                        .into(),
                ];
                if app.section_text.is_none() {
                    items.extend(link.map(Element::from));
                }
                items.extend(section_field(app, l));
                let sub = widget::flex_row(items)
                    .spacing(sp.space_xs)
                    .align_items(Alignment::Center);
                (
                    l.map(|l| l.name.clone()).unwrap_or_default(),
                    Some(sub.into()),
                )
            }
        }
    };
    // As the sidebar counts: what is still open, except where the view is about something else.
    let count = match (&app.nav, app.search.is_empty()) {
        (Nav::Smart(SmartList::Completed), true) | (_, false) => total,
        _ => open_count(app, &secs),
    };
    let edit_list = match (&app.nav, app.search.is_empty()) {
        (Nav::List(id), true) => Some(
            button::icon(icon::from_name("edit-symbolic"))
                .tooltip(fl!("list-edit"))
                .on_press(Message::ListOpen(id.clone())),
        ),
        _ => None,
    };
    // Named sections with nothing in them still count as an empty view unless the list declares them.
    let empty = secs
        .iter()
        .all(|s| s.rows.is_empty() && s.key == SectionKey::Plain);
    let new = (takes_new(app) && !(empty && middle_offers_new(app))).then(|| {
        button::standard(fl!("new-reminder"))
            .leading_icon(icon::from_name("list-add-symbolic").size(16))
            .on_press(Message::QuickOpen)
    });
    let head = row::with_capacity(4)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center)
        .push(
            one_line(text::title1(title))
                .class(tinted(color))
                .width(Length::Fill),
        )
        .push_maybe(edit_list)
        .push_maybe(new)
        .push(text::title1(count.to_string()).class(tinted(color)));

    let lists_button = compact.then(|| {
        button::text(fl!("show-lists"))
            .leading_icon(icon::from_name("go-previous-symbolic").size(16))
            .on_press(Message::Sidebar(true))
            .into()
    });
    let form = app.search_form();
    let search = (form == search::Form::Line).then(|| super::search_field(app, form));
    let warning = app.eds_unreachable.then(|| {
        text::body(fl!("eds-unreachable", app = crate::APP_NAME))
            .class(theme::Text::Custom(red))
            .width(Length::Fill)
            .into()
    });
    let gap = f32::from(sp.space_xxs);
    let timed = (app.tasks.iter())
        .any(|t| t.completed.is_none() && matches!(t.due, Some(Due::DateTime(_))));
    let shown = window_line(app.alerts.silence(), timed, app.settings.alerts_line_closed);
    let silence = shown.map(|why| {
        let line = text::caption(silence_line(why))
            .class(theme::Text::Custom(muted))
            .width(Length::Fill);
        let close = (why == Silence::Missing).then(|| {
            button::icon(icon::from_name("window-close-symbolic"))
                .extra_small()
                .on_press(Message::CloseAlertsLine)
        });
        row::with_capacity(2)
            .align_y(Alignment::Center)
            .push(line)
            .push_maybe(close)
            .into()
    });
    // Fixed places: the fields and the scrolled list stay put while the parts around them come and go.
    let list = if empty {
        container(empty_state(app)).height(Length::Fill).into()
    } else {
        tab_stop("list", lines(app, secs, show_list))
    };
    // A toast lies over the bottom of the window: New and quick add stand above it.
    let toast_room = app.toast_shown().then(|| {
        let height = super::repeat_notice::toast_room() + super::repeat_notice::extra_room(app);
        widget::space::vertical().height(Length::Fixed(height))
    });
    let foot = column::with_capacity(3)
        .spacing(gap)
        .push(list)
        .push(slots::under(
            [silence],
            gap,
            crate::quick_view::quick_add(app),
        ))
        .push_maybe(toast_room);
    slots::under(
        [
            lists_button,
            search,
            warning,
            crate::accounts_view::bars(app, compact || beside, gap),
            Some(head.into()),
            subtitle,
        ],
        gap,
        foot,
    )
    .padding([sp.space_xs, sp.space_xs, 0, sp.space_xs])
    .into()
}

fn section_editor<'a>(app: &'a App, e: &'a SectionEdit) -> Element<'a, Message> {
    let sp = theme::spacing();
    let input = widget::text_input(fl!("section-name-placeholder"), e.text.as_str())
        .id(app.section_edit_id.clone())
        .on_input(Message::SectionEditInput)
        .on_submit(|_| Message::SectionEditSave)
        .width(Length::Fixed(180.0));
    let items: Vec<Element<'a, Message>> = vec![
        input.into(),
        button::suggested(fl!("list-save"))
            .on_press(Message::SectionEditSave)
            .into(),
        button::standard(fl!("section-delete"))
            .leading_icon(icon::from_name("edit-delete-symbolic").size(16))
            .on_press(Message::SectionDelete)
            .into(),
        button::text(fl!("cancel"))
            .on_press(Message::SectionEditClose)
            .into(),
    ];
    widget::flex_row(items)
        .spacing(sp.space_xs)
        .padding([sp.space_xs, sp.space_xs])
        .into()
}

/// What one line of the list is.
#[derive(Clone, Copy)]
enum Part {
    /// The heading of a section.
    Heading(usize),
    /// What a named section with no reminders says.
    NoRows(usize),
    /// A reminder: its section and its place in it.
    Row(usize, usize),
}

impl Part {
    fn section(self) -> Option<usize> {
        match self {
            Part::Heading(n) | Part::NoRows(n) | Part::Row(n, _) => Some(n),
        }
    }
}

/// A line of the list: what it is, and how it stands.
#[derive(Clone, Copy)]
struct Placed {
    part: Part,
    /// It begins a section below another, which has a gap above it.
    gap: bool,
    fold: Fold,
    gap_fold: Fold,
}

/// The one of two folds that ends last.
fn later(a: Fold, b: Fold) -> Fold {
    match (a, b) {
        (Fold::Closing(x), Fold::Closing(y)) => Fold::Closing(x.max(y)),
        (Fold::Open, _) => b,
        _ => a,
    }
}

/// How a section as a whole stands: it folds away with its rows when nothing of it is to be left. A named section of
/// a list stays, empty.
fn section_fold(app: &App, s: &Section) -> Fold {
    if named_section(app, s).is_some() || app.section_is_folded(&s.key) {
        return Fold::Open;
    }
    let mut all = Fold::Open;
    for r in &s.rows {
        match app.fold_of(&app.tasks[r.index]) {
            Fold::Open => return Fold::Open,
            fold => all = later(all, fold),
        }
    }
    all
}

/// The sections as the lines of one long list.
fn lines(app: &App, secs: Vec<Section>, show_list: bool) -> Element<'_, Message> {
    let sp = theme::spacing();
    let progress = smart::subtasks(&app.tasks);
    let mut parts: Vec<Placed> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    // Since when every line so far has been folding away.
    let mut gone_above: Option<Fold> = None;
    let mut add = |part: Part, key: String, bits: &[bool], fold: Fold, section: Fold| {
        let gap = parts
            .last()
            .is_some_and(|p| p.part.section() != part.section());
        // The gap goes with a section that goes, and with all that is above it.
        let gap_fold = match gone_above {
            Some(above) if section == Fold::Open => above,
            _ => section,
        };
        gone_above = match (parts.is_empty(), gone_above) {
            (true, _) => (fold != Fold::Open).then_some(fold),
            (false, Some(above)) if fold != Fold::Open => Some(later(above, fold)),
            _ => None,
        };
        parts.push(Placed {
            part,
            gap,
            fold,
            gap_fold,
        });
        let kind = match part {
            Part::Heading(_) => 0,
            Part::NoRows(_) => 1,
            Part::Row(..) => 2,
        };
        lines.push(Line {
            key,
            shape: bits
                .iter()
                .fold(kind << 1 | u32::from(gap), |v, b| v << 1 | u32::from(*b)),
            holds: matches!(part, Part::Row(..)),
            folding: fold != Fold::Open || gap && gap_fold != Fold::Open,
        });
    };
    for (n, s) in secs.iter().enumerate() {
        let section = section_fold(app, s);
        if section_title(&s.key, app).is_some() {
            let editing = app.section_edit.is_some();
            let folded = app.section_is_folded(&s.key);
            add(
                Part::Heading(n),
                format!("section {:?}", s.key),
                &[editing, folded],
                section,
                section,
            );
        }
        if app.section_is_folded(&s.key) {
            continue;
        }
        if s.rows.is_empty() && named_section(app, s).is_some() {
            let key = format!("none {:?}", s.key);
            add(Part::NoRows(n), key, &[], Fold::Open, section);
        }
        for (i, r) in s.rows.iter().enumerate() {
            let t = &app.tasks[r.index];
            let has_subtasks = progress.contains_key(t.uid.as_str());
            let bits = [
                i + 1 < s.rows.len(),
                has_details(app, t, show_list, has_subtasks),
                app.selected.as_deref() == Some(&t.uid) && !t.notes.is_empty(),
                app.editing.as_deref() == Some(&t.uid),
                app.snoozed_until(t).is_some(),
            ];
            // Two lists can hold a reminder of the same UID.
            let key = format!("{} {}", t.list, t.uid);
            add(Part::Row(n, i), key, &bits, app.fold_of(t), section);
        }
    }
    let row_key = |uid: &Option<String>| {
        let t = app.task(uid.as_deref()?)?;
        Some(format!("{} {}", t.list, t.uid))
    };
    let (keep, chosen) = (
        row_key(&app.editing),
        row_key(&app.selected).or_else(|| row_key(&app.added)),
    );
    let view = format!("{:?} {}", app.nav, app.search);
    LongList::new(
        lines,
        move |line| {
            let Placed {
                part,
                gap,
                fold,
                gap_fold,
            } = parts[line];
            let content = match part {
                Part::Heading(n) => section_heading(app, &secs[n]),
                Part::NoRows(n) => section_empty(app, &secs[n]),
                Part::Row(n, i) => section_row(app, &secs[n], i, show_list, &progress),
            };
            let above = if gap { f32::from(sp.space_xs) } else { 0.0 };
            // Always the same two parts, so what a row remembers stays its own while it folds.
            column::with_capacity(2)
                .push(motion::fold(
                    widget::space::vertical().height(Length::Fixed(above)),
                    gap_fold,
                ))
                .push(motion::fold(content, fold))
                .into()
        },
        [sp.space_s, sp.space_xs, sp.space_s, 0],
    )
    .view(view, app.news)
    .keep(keep)
    .show(chosen, app.shows)
    .into()
}

/// The name of the section of the open list `s` is, and whether it can be changed.
fn named_section(app: &App, s: &Section) -> Option<(String, bool)> {
    match (&s.key, &app.nav) {
        (SectionKey::Named(n), Nav::List(id)) if app.in_list_view() => {
            Some((n.clone(), app.list_of(id).is_some_and(|l| l.caps.writable)))
        }
        _ => None,
    }
}

fn section_heading<'a>(app: &'a App, s: &Section) -> Element<'a, Message> {
    let sp = theme::spacing();
    let named = named_section(app, s);
    let folded = app.section_is_folded(&s.key);
    let (title, warn) = section_title(&s.key, app).unwrap_or_default();
    let t = text::heading(title);
    let t = if warn {
        t.class(theme::Text::Custom(red))
    } else {
        t.class(theme::Text::Custom(muted))
    };
    let n = text::caption(s.rows.len().to_string()).class(theme::Text::Custom(if warn {
        red
    } else {
        muted
    }));
    // As high as its buttons, so a heading with none is as high as one with.
    let mut head = row::with_capacity(3)
        .spacing(sp.space_xs)
        // The height includes the padding above it.
        .height(Length::Fixed((sp.space_l + sp.space_xxs).into()))
        .align_y(Alignment::Center);
    let fold = match &s.key {
        SectionKey::Named(name) if app.in_list_view() => Some(Message::SectionFold(name.clone())),
        SectionKey::Overdue => Some(Message::OverdueFold),
        _ => None,
    };
    if let Some(fold) = fold {
        head = head.push(
            button::icon(icon::from_name(if folded {
                "go-next-symbolic"
            } else {
                "go-down-symbolic"
            }))
            .tooltip(fl!("section-fold"))
            .on_press(fold),
        );
    }
    head = head.push(t).push(n);
    if let Some((name, true)) = &named {
        head = head
            .push(widget::space::horizontal().width(Length::Fill))
            .push(
                button::icon(icon::from_name("edit-symbolic"))
                    .tooltip(fl!("section-edit"))
                    .on_press(Message::SectionEditOpen(name.clone())),
            );
    }
    let head: Element<'a, Message> = match app.section_edit.as_ref() {
        Some(e) if named.as_ref().is_some_and(|(n, _)| *n == e.old) => section_editor(app, e),
        _ => head
            .padding([sp.space_xxs, sp.space_xs, 0, sp.space_xs])
            .into(),
    };
    match named {
        Some((name, _)) => widget::mouse_area(head)
            .on_enter(Message::DragSection(name))
            .into(),
        None => head,
    }
}

fn section_empty<'a>(app: &'a App, s: &Section) -> Element<'a, Message> {
    let sp = theme::spacing();
    let name = named_section(app, s).map(|(n, _)| n).unwrap_or_default();
    widget::mouse_area(
        container(text::caption(fl!("section-empty")).class(theme::Text::Custom(muted)))
            .padding([sp.space_xxs, sp.space_l])
            .width(Length::Fill),
    )
    .on_enter(Message::DragSection(name))
    .into()
}

/// Reminder `i` of the section, with the line under it unless it is the last.
fn section_row<'a>(
    app: &'a App,
    s: &Section,
    i: usize,
    show_list: bool,
    progress: &smart::Subtasks<'a>,
) -> Element<'a, Message> {
    let r = s.rows[i];
    let t = &app.tasks[r.index];
    let today_view = app.search.is_empty() && app.nav == Nav::Smart(SmartList::Today);
    let time_only = today_view && s.key != SectionKey::Overdue;
    let subtasks = progress.get(t.uid.as_str()).copied().unwrap_or_default();
    column::with_capacity(2)
        .push(task_row(app, t, r.depth, show_list, time_only, subtasks))
        .push_maybe((i + 1 < s.rows.len()).then(divider))
        .into()
}

/// Whether the reminder's row has the smaller line under its title.
fn has_details(app: &App, t: &Task, show_list: bool, has_subtasks: bool) -> bool {
    t.due.is_some()
        || t.repeat.is_some()
        || has_subtasks
        || show_list
        || app.nav_is_smart()
        || !t.notes.is_empty()
}

fn due_label(due: Due, now: chrono::NaiveDateTime, time_only: bool, h24: bool) -> String {
    if time_only {
        match due.time() {
            Some(t) => fmt::time_text(t, h24),
            None => fl!("due-today"),
        }
    } else {
        fmt::due_text(due, now, h24)
    }
}

fn task_row<'a>(
    app: &'a App,
    t: &'a Task,
    depth: usize,
    show_list: bool,
    time_only: bool,
    (done, total): (usize, usize),
) -> Element<'a, Message> {
    let sp = theme::spacing();
    let list = app.list_of(&t.list);
    let color = readable(list_color(list), 4.5);
    let selected = app.selected.as_deref() == Some(&t.uid);
    let overdue = t.is_open() && t.due.is_some_and(|d| d.is_overdue(app.now));

    let mut title = row::with_capacity(2)
        .spacing(sp.space_xxs)
        .align_y(Alignment::Center);
    if t.priority != Priority::None {
        title = title.push(text::body(t.priority.marks()).class(tinted(color)));
    }
    let title_text = if t.title.is_empty() {
        fl!("untitled")
    } else {
        t.title.clone()
    };
    let title_text = if t.done {
        text::body(title_text).class(theme::Text::Custom(muted))
    } else {
        text::body(title_text)
    };
    if app.editing.as_deref() == Some(t.uid.as_str()) {
        // The priority's mark before it can come and go while the title is typed.
        title = title.push(alone(
            widget::text_input("", t.title.as_str())
                .id(app.edit_id.clone())
                .on_input(Message::Title)
                .on_submit(|_| Message::EditEnter)
                .width(Length::Fill),
        ));
    } else {
        title = title.push(one_line(title_text).width(Length::Fill));
    }

    // Wraps item by item in a narrow window.
    let mut meta: Vec<Element<'a, Message>> = Vec::new();
    if let Some(d) = t.due {
        let label = text::caption(due_label(d, app.now, time_only, app.h24));
        meta.push(
            if overdue {
                label.class(theme::Text::Custom(red))
            } else {
                label.class(theme::Text::Custom(muted))
            }
            .into(),
        );
    }
    if let Some(at) = app.snoozed_until(t) {
        let when = if at.date() == app.now.date() {
            fmt::time_text(at.time(), app.h24)
        } else {
            fmt::due_text(Due::DateTime(at), app.now, app.h24)
        };
        meta.push(
            text::caption(fl!("row-snoozed", when = when.as_str()))
                .class(theme::Text::Custom(muted))
                .into(),
        );
    }
    if let Some(r) = &t.repeat {
        let (start, tz) = t
            .series_start(app.zone)
            .unwrap_or((app.now.date(), app.zone));
        meta.push(
            row::with_capacity(2)
                .spacing(sp.space_xxxs)
                .align_y(Alignment::Center)
                .push(icon::from_name("media-playlist-repeat-symbolic").size(12))
                .push(
                    text::caption(crate::repeat_words::say(r.rrule(), start, tz))
                        .class(theme::Text::Custom(muted)),
                )
                .into(),
        );
    }
    if (show_list || app.nav_is_smart())
        && let Some(l) = list
    {
        {
            meta.push(
                row::with_capacity(2)
                    .spacing(sp.space_xxxs)
                    .align_y(Alignment::Center)
                    .push(disc(list_color(Some(l)), 8.0, None))
                    .push(one_line(text::caption(l.name.clone())).class(theme::Text::Custom(muted)))
                    .into(),
            );
        }
    }
    if !t.notes.is_empty() {
        meta.push(icon::from_name("text-x-generic-symbolic").size(12).into());
    }
    if total > 0 {
        meta.push(
            row::with_capacity(2)
                .spacing(sp.space_xxxs)
                .align_y(Alignment::Center)
                .push(
                    text::caption(fl!("subtask-progress", done = done, total = total))
                        .class(theme::Text::Custom(muted)),
                )
                .into(),
        );
    }
    let mut lines = column::with_capacity(3).width(Length::Fill).push(title);
    if has_details(app, t, show_list, total > 0) {
        lines = lines.push(
            widget::flex_row(meta)
                .spacing(sp.space_xs)
                .align_items(Alignment::Center),
        );
    }
    if selected && !t.notes.is_empty() {
        lines = lines.push(one_line(
            text::caption(t.notes.clone()).class(theme::Text::Custom(muted)),
        ));
    }
    let flag = t
        .flagged
        .then(|| icon::from_name("mail-flag-symbolic").size(16));
    // The list is one Tab stop: its keys act on the selected row, so no row or circle is a stop of its own.
    let check = skip_tab(
        button::custom(check_circle(color, app.check_of(t)))
            .padding(sp.space_xxs)
            .class(theme::Button::Text)
            .on_press_maybe((!app.task_locked(&t.uid)).then(|| Message::Check(t.uid.clone()))),
        true,
    );
    let body = row::with_capacity(4)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center)
        .push(widget::space::horizontal().width(Length::Fixed(depth as f32 * 28.0)))
        .push(check)
        .push(lines)
        .push_maybe(flag);
    let row_widget = button::custom(body)
        .padding([sp.space_xxs, sp.space_xs])
        .width(Length::Fill)
        .class(row_button(
            selected || app.context.open && app.context.row.as_deref() == Some(&t.uid),
        ))
        .on_press(Message::Select(t.uid.clone()))
        .on_press_down(Message::DragStart(t.uid.clone()))
        // Rows move while one is dragged; the id keeps the pressed state with its own row.
        .id(widget::Id::from(format!("row-{}", t.uid)));
    // The title being typed in the row keeps the keyboard, so that row stays reachable.
    let editing = app.editing.as_deref() == Some(t.uid.as_str());
    let area = widget::mouse_area(skip_tab(row_widget, !editing))
        .on_enter(Message::DragOver(t.uid.clone()))
        .on_right_press(Message::ContextRow(t.uid.clone()));
    // Never taken away, so the widgets inside keep their state.
    let menu = (!editing).then(|| widget::menu::items(&row_keys(), row_menu(app, t)));
    widget::context_menu(area, menu)
        .on_open(Message::ContextOpen(true))
        .on_close(Message::ContextOpen(false))
        .on_surface_action(Message::Surface)
        .into()
}

/// The keys a row's menu shows.
fn row_keys() -> HashMap<KeyBind, MenuAction> {
    crate::keys::table()
        .into_iter()
        .filter(|b| b.group == Group::List)
        .filter_map(|b| {
            let action = match b.command {
                Command::Toggle => RowAction::Check,
                Command::Copy => RowAction::Copy,
                Command::Delete => RowAction::Delete,
                _ => return None,
            };
            Some((b.chords.into_iter().next()?, MenuAction::Row(action)))
        })
        .collect()
}

fn row_menu(app: &App, t: &Task) -> Vec<Item<MenuAction, String>> {
    let item = |label: String, a: RowAction, enabled: bool| match enabled {
        true => Item::Button(label, None, MenuAction::Row(a)),
        false => Item::ButtonDisabled(label, None, MenuAction::Row(a)),
    };
    let open = !app.task_locked(&t.uid);
    let lists: Vec<_> = (app.lists.iter().filter(|l| l.caps.writable).enumerate())
        .map(|(i, l)| item(l.name.clone(), RowAction::Move(i), open && l.id != t.list))
        .collect();
    let check = match t.done {
        true => fl!("row-reopen"),
        false => fl!("row-check"),
    };
    let flag = match t.flagged {
        true => fl!("row-unflag"),
        false => fl!("detail-flag"),
    };
    let entry = reminders_core::is_entry(&t.uid);
    let mut menu = vec![item(check, RowAction::Check, open)];
    if !entry {
        menu.push(item(flag, RowAction::Flag, open));
        menu.push(Item::Folder(fl!("row-move"), lists));
    }
    menu.push(item(fl!("menu-copy"), RowAction::Copy, true));
    menu.push(Item::Divider);
    menu.push(item(fl!("menu-delete"), RowAction::Delete, open));
    menu
}

/// The quiet line for a window whose reminders nothing will alert for.
pub(crate) fn silence_text(app: &App) -> Option<String> {
    app.alerts.silence().map(silence_line)
}

fn silence_line(why: Silence) -> String {
    match why {
        Silence::Off => fl!("alerts-off"),
        Silence::Missing => fl!("alerts-missing", package = eds_calendar::alerts::PACKAGE),
        Silence::OtherDesktop => fl!("alerts-other-desktop"),
    }
}
