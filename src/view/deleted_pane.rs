//! The Recently deleted page, and the question before something leaves it forever.

use super::*;
use chrono::Local;
use reminders_core::trash::{Entry, KEPT_DAYS};

/// An entry's title: the reminder's, or what its notes begin with.
fn title_of(e: &Entry) -> String {
    let Some(t) = e.tasks.first() else {
        return String::new();
    };
    match t.title.trim() {
        "" => t.notes.lines().next().unwrap_or_default().to_string(),
        title => title.to_string(),
    }
}

fn entry_row<'a>(app: &'a App, e: &'a Entry, narrow: bool) -> Element<'a, Message> {
    let sp = theme::spacing();
    let deleted = e.deleted.with_timezone(&Local).naive_local();
    let when = fmt::due_text(Due::DateTime(deleted), app.now, app.h24);
    let mut second = fl!("deleted-line", list = e.list_name.as_str(), when = when);
    let subtasks = e.tasks.len().saturating_sub(1);
    if subtasks > 0 {
        second = fl!("deleted-subtasks", line = second, count = subtasks);
    }
    let words = column::with_capacity(2)
        .spacing(sp.space_xxxs)
        .width(Length::Fill)
        .push(one_line(text::body(title_of(e))))
        .push(one_line(text::caption(second)).class(theme::Text::Custom(muted)));
    let ready = !app.restoring(&e.id);
    let buttons: Vec<Element<'a, Message>> = vec![
        button::standard(fl!("restore"))
            .on_press_maybe(ready.then(|| Message::Restore(e.id.clone())))
            .into(),
        button::standard(fl!("delete-forever"))
            .leading_icon(icon::from_name("edit-delete-symbolic").size(16))
            .on_press_maybe(ready.then(|| Message::PurgeAsk(Some(e.id.clone()))))
            .into(),
    ];
    let line: Element<'a, Message> = if narrow {
        column::with_capacity(2)
            .spacing(sp.space_xxs)
            .push(words)
            .push(widget::flex_row(buttons).spacing(sp.space_xxs))
            .into()
    } else {
        row::with_children(
            std::iter::once(words.into())
                .chain(buttons)
                .collect::<Vec<_>>(),
        )
        .spacing(sp.space_xs)
        .align_y(Alignment::Center)
        .into()
    };
    container(line).padding([sp.space_xs, sp.space_xs]).into()
}

/// The page, in the place of a list's. `compact`: it has the window without the sidebar.
pub(super) fn pane(app: &App, compact: bool) -> Element<'_, Message> {
    // A row's buttons stand under its words where there is no room beside them.
    let narrow = compact || app.window_w < NARROW_W;
    let sp = theme::spacing();
    let mut page = column::with_capacity(5).spacing(sp.space_xxs);
    if compact {
        page = page.push(
            button::text(fl!("show-lists"))
                .leading_icon(icon::from_name("go-previous-symbolic").size(16))
                .on_press(Message::Sidebar(true)),
        );
    }
    let mut head = row::with_capacity(2)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center)
        .push(one_line(text::title1(fl!("recently-deleted"))).width(Length::Fill));
    if !app.deleted.is_empty() {
        head = head.push(button::standard(fl!("trash-empty")).on_press(Message::PurgeAsk(None)));
    }
    page = page.push(head).push(
        column::with_capacity(2)
            .push(
                text::caption(fl!("trash-kept", days = KEPT_DAYS))
                    .class(theme::Text::Custom(muted)),
            )
            .push(text::caption(fl!("trash-here")).class(theme::Text::Custom(muted))),
    );
    if app.deleted.is_empty() {
        let none = empty::page("edit-delete-symbolic", fl!("trash-none")).view();
        page = page.push(container(none).height(Length::Fill));
    } else {
        let mut rows = column::with_capacity(app.deleted.len() * 2);
        for (i, e) in app.deleted.iter().enumerate() {
            if i > 0 {
                rows = rows.push(divider());
            }
            rows = rows.push(entry_row(app, e, narrow));
        }
        // The scroll bar lies over the right edge.
        let rows = container(rows).padding([0, sp.space_s, sp.space_s, 0]);
        page = page.push(widget::scrollable(rows).height(Length::Fill));
    }
    // A toast lies over the bottom of the window.
    if app.toast_shown() {
        page = page.push(
            widget::space::vertical().height(Length::Fixed(super::repeat_notice::toast_room())),
        );
    }
    container(page)
        .padding([sp.space_xs, sp.space_xs, 0, sp.space_xs])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub fn purge_dialog(app: &App, cancel: widget::Id) -> Option<Element<'_, Message>> {
    let title = match app.purge_ask.as_ref()? {
        Some(id) => {
            let e = app.deleted.iter().find(|e| &e.id == id)?;
            fl!("purge-one", name = short(&title_of(e)))
        }
        None => fl!("purge-all", count = app.deleted.len()),
    };
    Some(
        widget::dialog()
            .title(title)
            .primary_action(button::destructive(fl!("delete-forever")).on_press(Message::Purge))
            .secondary_action(
                button::standard(fl!("cancel"))
                    .id(cancel)
                    .on_press(Message::PurgeKeep),
            )
            .into(),
    )
}
