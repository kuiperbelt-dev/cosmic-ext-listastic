//! The Due window's widgets.

use cosmic::Element;
use cosmic::iced::{Alignment, Length};
use cosmic::theme;
use cosmic::widget::{self, button, column, container, row, text};
use reminders_core::Task;
use reminders_core::due::{self, Picked, Snooze};

use super::{DueApp, Menu, Message};
use crate::fl;
use crate::fmt;
use crate::view::{disc, list_color, muted, one_line, red, row_button};

fn reminder<'a>(app: &'a DueApp, i: usize, t: &'a Task) -> Element<'a, Message> {
    let sp = theme::spacing();
    let list = app.list_of(&t.list);
    let title = if t.title.is_empty() {
        fl!("untitled")
    } else {
        t.title.clone()
    };
    let mut meta = row::with_capacity(3)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center);
    if let Some(d) = t.due {
        let label = text::caption(fmt::due_text(d, app.now, app.h24));
        meta = meta.push(if d.is_overdue(app.now) {
            label.class(theme::Text::Custom(red))
        } else {
            label.class(theme::Text::Custom(muted))
        });
    }
    if let Some(l) = list {
        meta = meta.push(disc(list_color(Some(l)), 8.0, None));
        meta = meta.push(one_line(text::caption(l.name.clone())).class(theme::Text::Custom(muted)));
    }
    let mut col = column::with_capacity(3)
        .spacing(sp.space_xxxs)
        .width(Length::Fill)
        .push(text::title4(title))
        .push(meta);
    if !t.notes.is_empty() {
        col = col.push(one_line(text::caption(t.notes.clone())).class(theme::Text::Custom(muted)));
    }
    // With one reminder there is nothing to choose, so it is not a button.
    if app.rows.len() == 1 {
        return container(col).padding(sp.space_xs).into();
    }
    button::custom(col)
        .padding(sp.space_xs)
        .width(Length::Fill)
        .class(row_button(app.selected == i))
        .on_press(Message::Select(i))
        .into()
}

/// The later times, in place of the main buttons.
fn choices(app: &DueApp) -> Element<'_, Message> {
    let offered = [
        (Snooze::Hour, fl!("snooze-hour")),
        (Snooze::Evening, fl!("snooze-evening")),
        (Snooze::Tomorrow, fl!("snooze-tomorrow")),
    ];
    let mut all: Vec<Element<'_, Message>> = Vec::new();
    for (how, label) in offered {
        if how.offered(app.now) {
            let mut b = button::standard(label).on_press(Message::Snooze(how));
            if all.is_empty() {
                b = b.id(app.first_choice.clone());
            }
            all.push(b.into());
        }
    }
    all.push(
        button::standard(fl!("snooze-pick"))
            .on_press(Message::PickOpen)
            .into(),
    );
    all.push(
        button::text(fl!("back"))
            .on_press(Message::More(false))
            .into(),
    );
    widget::flex_row(all)
        .spacing(theme::spacing().space_xs)
        .into()
}

fn pick<'a>(app: &'a DueApp, typed: &'a str) -> Element<'a, Message> {
    let sp = theme::spacing();
    let hint = |words: String, class| Element::from(text::caption(words).class(class));
    let note = match due::read_pick(typed, app.now) {
        Picked::At(t) => hint(
            fl!(
                "snooze-until",
                when = fmt::due_text(reminders_core::Due::DateTime(t), app.now, app.h24)
            ),
            theme::Text::Default,
        ),
        Picked::Unreadable => hint(fl!("time-unreadable"), theme::Text::Custom(red)),
        Picked::Past => hint(fl!("snooze-pick-help"), theme::Text::Custom(red)),
        Picked::Nothing => hint(fl!("snooze-pick-help"), theme::Text::Custom(muted)),
    };
    column::with_capacity(2)
        .spacing(sp.space_xxs)
        .push(
            widget::text_input(
                fl!("snooze-pick-placeholder", time = fmt::example_hour(app.h24)),
                typed,
            )
            .id(app.pick_id.clone())
            .on_input(Message::PickInput)
            .on_submit(|_| Message::PickSubmit),
        )
        .push(note)
        .into()
}

fn buttons(app: &DueApp) -> Element<'_, Message> {
    let sp = theme::spacing();
    let idle = app.busy.is_none();
    widget::flex_row(vec![
        button::suggested(fl!("due-done"))
            .on_press_maybe(app.can_complete().then_some(Message::Done))
            .into(),
        button::standard(fl!("due-snooze-10"))
            .on_press_maybe(idle.then_some(Message::Snooze(Snooze::TenMinutes)))
            .into(),
        button::standard(fl!("due-snooze-more"))
            .on_press_maybe(idle.then_some(Message::More(true)))
            .into(),
        button::text(fl!("due-later"))
            .on_press(Message::Later)
            .into(),
    ])
    .spacing(sp.space_xs)
    .into()
}

/// A window with nothing to act on: what happened and what to do next.
fn state<'a>(title: String, body: String, action: Element<'a, Message>) -> Element<'a, Message> {
    let sp = theme::spacing();
    container(
        column::with_capacity(3)
            .spacing(sp.space_s)
            .align_x(Alignment::Center)
            .push(text::title4(title))
            .push(text::body(body).align_x(Alignment::Center))
            .push(
                row::with_capacity(2)
                    .spacing(sp.space_xs)
                    .push(action)
                    .push(button::text(fl!("close")).on_press(Message::Later)),
            ),
    )
    .center(Length::Fill)
    .padding(sp.space_m)
    .into()
}

pub fn view(app: &DueApp) -> Element<'_, Message> {
    let sp = theme::spacing();
    if app.unreachable {
        return state(
            fl!("due-unreachable-title"),
            fl!("due-unreachable-body"),
            button::suggested(fl!("migrate-retry"))
                .on_press(Message::Retry)
                .into(),
        );
    }
    if app.rows.is_empty() {
        return state(
            fl!("due-gone-title"),
            fl!("due-gone-body"),
            button::suggested(fl!("due-open-app", app = crate::APP_NAME))
                .on_press(Message::OpenApp)
                .into(),
        );
    }
    // The right padding keeps the scrollbar off the rows.
    let mut list = column::with_capacity(app.rows.len())
        .spacing(sp.space_xxs)
        .padding([0, sp.space_s, 0, 0]);
    for (i, t) in app.rows.iter().enumerate() {
        list = list.push(reminder(app, i, t));
    }
    let mut col = column::with_capacity(4)
        .spacing(sp.space_xs)
        .padding([0, sp.space_s, sp.space_s, sp.space_s])
        .push(widget::scrollable(list).height(Length::Fill));
    if let Some(e) = &app.error {
        col = col.push(text::body(e.clone()).class(theme::Text::Custom(red)));
    }
    col = match &app.menu {
        Menu::Closed => col.push(buttons(app)),
        Menu::Choices => col.push(choices(app)),
        Menu::Pick(typed) => col.push(pick(app, typed)),
    };
    let keys = match app.menu {
        Menu::Closed => fl!("due-keys"),
        _ => fl!("due-keys-menu"),
    };
    col.push(text::caption(keys).class(theme::Text::Custom(muted)))
        .into()
}
