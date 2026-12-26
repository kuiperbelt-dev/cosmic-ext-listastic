//! Main pane of the window.

use super::long_list::{Line, LongList};
use super::*;
use crate::app::{Silence, window_line};
use crate::named::alone;
use account_bar::slots;

/// The "+ Section" link, or the field for its name.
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
            None => button::link(fl!("section-add"))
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
        SectionKey::Morning => (fl!("section-morning"), false),
        SectionKey::Afternoon => (fl!("section-afternoon"), false),
        SectionKey::Tonight => (fl!("section-tonight"), false),
        SectionKey::Day(d) => (fmt::day_heading(*d, app.now), *d < app.now.date()),
        SectionKey::Plain => return None,
        SectionKey::Named(n) => (n.clone(), false),
    })
}

fn heading_color(app: &App) -> Color {
    match &app.nav {
        Nav::Smart(s) if !app.search.is_empty() || *s == SmartList::Today => accent(),
        Nav::Smart(s) => smart_color(*s),
        Nav::List(id) => list_color(app.list_of(id)),
    }
}

/// What an empty view says, and what can be done next.
fn empty_state(app: &App) -> Element<'_, Message> {
    if app.view_loading() {
        return widget::space::horizontal().width(0.0).into();
    }
    let sp = theme::spacing();
    let unread = matches!(&app.nav, Nav::List(id) if app.unread.contains(id));
    let (title, body, add, accounts) = if !app.search.is_empty() {
        (fl!("empty-search"), fl!("empty-search-body"), false, false)
    } else if app.lists.is_empty() {
        (
            fl!("empty-no-lists"),
            fl!("empty-no-lists-body"),
            false,
            true,
        )
    } else if unread {
        (
            fl!("empty-unread"),
            fl!("empty-unread-body", app = crate::APP_NAME),
            false,
            false,
        )
    } else if app.tasks.is_empty() {
        (fl!("empty-first"), fl!("empty-first-body"), true, true)
    } else {
        match &app.nav {
            Nav::Smart(SmartList::Today) => {
                (fl!("empty-today"), fl!("empty-add-body"), true, false)
            }
            Nav::Smart(SmartList::Scheduled) => {
                (fl!("empty-scheduled"), fl!("empty-add-body"), true, false)
            }
            Nav::Smart(SmartList::Flagged) => (
                fl!("empty-flagged"),
                fl!("empty-flagged-body"),
                false,
                false,
            ),
            Nav::Smart(SmartList::Completed) => (
                fl!("empty-completed"),
                fl!("empty-completed-body"),
                false,
                false,
            ),
            Nav::Smart(SmartList::All) => (fl!("empty-all"), fl!("empty-add-body"), true, false),
            Nav::List(id) if app.list_of(id).is_some_and(|l| !l.caps.writable) => {
                (fl!("empty-list"), fl!("list-read-only"), false, false)
            }
            Nav::List(_) => (fl!("empty-list"), fl!("empty-add-body"), true, false),
        }
    };
    let mut buttons: Vec<Element<'_, Message>> = Vec::new();
    if app.lists.is_empty() {
        buttons.push(
            button::suggested(fl!("list-add"))
                .on_press(Message::ListNew)
                .into(),
        );
    } else if add {
        buttons.push(
            button::suggested(fl!("menu-new"))
                .on_press(Message::QuickOpen)
                .into(),
        );
    }
    if accounts {
        buttons.push(
            button::standard(fl!("menu-accounts"))
                .on_press(Message::Menu(MenuAction::Accounts))
                .into(),
        );
    }
    let mut col = column::with_capacity(3)
        .spacing(sp.space_xs)
        .align_x(Alignment::Center)
        .push(text::title4(title))
        .push(
            text::body(body)
                .class(theme::Text::Custom(muted))
                .align_x(Alignment::Center),
        );
    if !buttons.is_empty() {
        col = col.push(widget::flex_row(buttons).spacing(sp.space_xs));
    }
    container(col)
        .padding(sp.space_l)
        .center_x(Length::Fill)
        .into()
}

pub(super) fn main_pane(app: &App, compact: bool) -> Element<'_, Message> {
    let sp = theme::spacing();
    let (secs, show_list) = app.view_sections();
    let total: usize = secs.iter().map(|s| s.rows.len()).sum();
    let color = heading_color(app);
    let (title, subtitle): (String, Option<Element<'_, Message>>) = if !app.search.is_empty() {
        (fl!("search-results"), None)
    } else {
        match &app.nav {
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
    let count = match (&app.nav, app.search.is_empty()) {
        (Nav::Smart(SmartList::Completed), true) => total,
        _ => total,
    };
    let edit_list = match (&app.nav, app.search.is_empty()) {
        (Nav::List(id), true) => Some(
            button::icon(icon::from_name("edit-symbolic"))
                .tooltip(fl!("list-edit"))
                .on_press(Message::ListOpen(id.clone())),
        ),
        _ => None,
    };
    let head = row::with_capacity(3)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center)
        .push(
            one_line(text::title1(title))
                .class(tinted(color))
                .width(Length::Fill),
        )
        .push_maybe(edit_list)
        .push(text::title1(count.to_string()).class(tinted(color)));

    let lists_button = compact.then(|| {
        button::text(fl!("show-lists"))
            .leading_icon(icon::from_name("go-previous-symbolic").size(16))
            .on_press(Message::Sidebar(true))
            .into()
    });
    let search = compact.then(|| super::search_field(app, Length::Fill));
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
    let list = lines(app, secs, show_list);
    let foot = column::with_capacity(2)
        .spacing(gap)
        .push(list)
        .push(slots::under(
            [silence],
            gap,
            crate::quick_view::quick_add(app),
        ));
    slots::under(
        [
            lists_button,
            search,
            warning,
            crate::accounts_view::bars(app, compact, gap),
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
        button::destructive(fl!("section-delete"))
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
    /// What a view with no reminders says.
    Empty,
}

impl Part {
    fn section(self) -> Option<usize> {
        match self {
            Part::Heading(n) | Part::NoRows(n) | Part::Row(n, _) => Some(n),
            Part::Empty => None,
        }
    }
}

/// The sections as the lines of one long list.
fn lines(app: &App, secs: Vec<Section>, show_list: bool) -> Element<'_, Message> {
    let sp = theme::spacing();
    let progress = smart::subtasks(&app.tasks);
    // Each with whether it begins a section below another, which has a gap above it.
    let mut parts: Vec<(Part, bool)> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut add = |part: Part, key: String, bits: &[bool]| {
        let gap = parts
            .last()
            .is_some_and(|(p, _)| p.section() != part.section());
        parts.push((part, gap));
        let kind = match part {
            Part::Heading(_) => 0,
            Part::NoRows(_) => 1,
            Part::Row(..) => 2,
            Part::Empty => 3,
        };
        lines.push(Line {
            key,
            shape: bits
                .iter()
                .fold(kind << 1 | u32::from(gap), |v, b| v << 1 | u32::from(*b)),
            holds: matches!(part, Part::Row(..)),
        });
    };
    for (n, s) in secs.iter().enumerate() {
        if section_title(&s.key, app).is_some() {
            let editing = app.section_edit.is_some();
            add(Part::Heading(n), format!("section {:?}", s.key), &[editing]);
        }
        if app.section_is_folded(&s.key) {
            continue;
        }
        if s.rows.is_empty() && named_section(app, s).is_some() {
            add(Part::NoRows(n), format!("none {:?}", s.key), &[]);
        }
        for (i, r) in s.rows.iter().enumerate() {
            let t = &app.tasks[r.index];
            let has_subtasks = progress.contains_key(t.uid.as_str());
            let bits = [
                i + 1 < s.rows.len(),
                has_details(app, t, show_list, has_subtasks),
                app.selected.as_deref() == Some(&t.uid) && !t.notes.is_empty(),
                app.editing.as_deref() == Some(&t.uid),
            ];
            // Two lists can hold a reminder of the same UID.
            add(Part::Row(n, i), format!("{} {}", t.list, t.uid), &bits);
        }
    }
    // Named sections with nothing in them still count as an empty view unless the list declares them.
    if secs
        .iter()
        .all(|s| s.rows.is_empty() && s.key == SectionKey::Plain)
    {
        add(Part::Empty, "empty".into(), &[]);
    }
    let row_key = |uid: &Option<String>| {
        let t = app.task(uid.as_deref()?)?;
        Some(format!("{} {}", t.list, t.uid))
    };
    let (keep, chosen) = (row_key(&app.editing), row_key(&app.selected));
    let view = format!("{:?} {}", app.nav, app.search);
    LongList::new(
        lines,
        move |line| {
            let (part, gap) = parts[line];
            let content = match part {
                Part::Heading(n) => section_heading(app, &secs[n]),
                Part::NoRows(n) => section_empty(app, &secs[n]),
                Part::Row(n, i) => section_row(app, &secs[n], i, show_list, &progress),
                Part::Empty => empty_state(app),
            };
            if gap {
                container(content).padding([sp.space_xs, 0, 0, 0]).into()
            } else {
                content
            }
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
    let mut head = row::with_capacity(3)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center);
    if let SectionKey::Named(name) = &s.key
        && app.in_list_view()
    {
        head = head.push(
            button::icon(
                icon::from_name(if folded {
                    "go-next-symbolic"
                } else {
                    "go-down-symbolic"
                })
                .size(14),
            )
            .padding(0)
            .tooltip(fl!("section-fold"))
            .on_press(Message::SectionFold(name.clone())),
        );
    }
    head = head.push(t).push(n);
    if let Some((name, true)) = &named {
        head = head
            .push(widget::space::horizontal().width(Length::Fill))
            .push(
                button::icon(icon::from_name("edit-symbolic").size(14))
                    .padding(sp.space_xxxs)
                    .tooltip(fl!("section-edit"))
                    .on_press(Message::SectionEditOpen(name.clone())),
            );
    }
    let head: Element<'a, Message> = match app.section_edit.as_ref() {
        Some(e) if named.as_ref().is_some_and(|(n, _)| *n == e.old) => section_editor(app, e),
        _ => head
            .padding([sp.space_xs, sp.space_xs, sp.space_xxs, sp.space_xs])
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
    let color = list_color(list);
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
                    .push(text::caption(l.name.clone()).class(theme::Text::Custom(muted)))
                    .into(),
            );
        }
    }
    if !t.notes.is_empty() {
        meta.push(icon::from_name("edit-symbolic").size(12).into());
    }
    if total > 0 {
        meta.push(
            row::with_capacity(2)
                .spacing(sp.space_xxxs)
                .align_y(Alignment::Center)
                .push(icon::from_name("go-next-symbolic").size(12))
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
    let check = button::custom(check_circle(color, t.done))
        .padding(sp.space_xxs)
        .class(theme::Button::Text)
        .on_press_maybe((!app.task_locked(&t.uid)).then(|| Message::Check(t.uid.clone())));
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
        .class(row_button(selected))
        .on_press(Message::Select(t.uid.clone()))
        .on_press_down(Message::DragStart(t.uid.clone()))
        // Rows move while one is dragged; the id keeps the pressed state with its own row.
        .id(widget::Id::from(format!("row-{}", t.uid)));
    widget::mouse_area(row_widget)
        .on_enter(Message::DragOver(t.uid.clone()))
        .into()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_shows_its_time_on_the_chosen_clock() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let now = day.and_hms_opt(8, 0, 0).unwrap();
        let due = Due::DateTime(day.and_hms_opt(17, 15, 0).unwrap());
        assert_eq!(due_label(due, now, true, false), "5:15 PM");
        assert_eq!(due_label(due, now, true, true), "17:15");
        assert_eq!(due_label(due, now, false, true), "Today, 17:15");
    }
}
