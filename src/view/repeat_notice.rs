//! The notice about a repeat, drawn like a toast at the bottom of the window, above any toasts.

use cosmic::iced::widget::{opaque, stack};
use cosmic::iced::{Alignment, Length};
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Application, Element, theme};
use reminders_core::{Freq, Repeat};

use crate::app::repeat_ask::RepeatAsk;
use crate::app::{App, Message};
use crate::fl;
use crate::view::short;

/// The room a toast takes, and the toaster's distance from the bottom.
const BOTTOM: f32 = 15.0;
const WIDEST: f32 = 560.0;

/// How far libcosmic's toasts stand apart: a button with the toast's padding around it, and the gap.
fn toast_step() -> f32 {
    let sp = theme::spacing();
    f32::from(sp.space_l + 2 * sp.space_xxs + sp.space_xxxs)
}

/// The room one toast takes at the bottom of the window, with its margin.
pub(super) fn toast_room() -> f32 {
    toast_step() + f32::from(theme::spacing().space_xxxs)
}

/// What the notice needs below the list beyond the room of one toast.
pub(super) fn extra_room(app: &App) -> f32 {
    match &app.repeat_ask {
        // The buttons go under the words.
        Some(a) if app.core().is_condensed() && a.rule.is_some() => {
            toast_step() * (1 + app.plain_toasts()) as f32
        }
        Some(_) => toast_step() * app.plain_toasts() as f32 + f32::from(theme::spacing().space_xxs),
        None => 0.0,
    }
}

fn question(rule: &Repeat) -> String {
    match (rule.freq(), rule.interval()) {
        (Some(Freq::Daily), _) => fl!("repeat-ask-daily"),
        (Some(Freq::Monthly), _) => fl!("repeat-ask-monthly"),
        (Some(Freq::Yearly), _) => fl!("repeat-ask-yearly"),
        (_, 1) => fl!("repeat-ask-weekly"),
        (_, n) => fl!("repeat-ask-weeks", count = n),
    }
}

fn card<'a>(app: &'a App, ask: &'a RepeatAsk) -> Element<'a, Message> {
    let sp = theme::spacing();
    let n = ask.n;
    let words = column::with_capacity(2)
        .push(text::body(fl!(
            "reminder-completed",
            name = short(&ask.name)
        )))
        .push_maybe(ask.rule.as_ref().map(|r| text::body(question(r))));
    let answer: Element<'a, Message> = if ask.rule.is_some() {
        button::suggested(fl!("repeat-ask-yes"))
            .on_press(Message::RepeatYes(n))
            .into()
    } else {
        button::text(fl!("repeat-ask-more"))
            .on_press(Message::RepeatOpen(n))
            .into()
    };
    let buttons = row::with_capacity(3)
        .spacing(sp.space_xxs)
        .align_y(Alignment::Center)
        .push(answer)
        .push(button::standard(fl!("undo")).on_press(Message::RepeatUndo(n)))
        .push(
            button::icon(icon::from_name("window-close-symbolic"))
                .on_press(Message::RepeatClose(n)),
        );
    // A question takes two lines, so a narrow window has its buttons under it.
    let inside: Element<'a, Message> = if app.core().is_condensed() && ask.rule.is_some() {
        column::with_capacity(2)
            .spacing(sp.space_xxs)
            .align_x(Alignment::End)
            .push(words.width(Length::Fill))
            .push(buttons)
            .into()
    } else {
        row::with_capacity(2)
            .spacing(sp.space_s)
            .align_y(Alignment::Center)
            .push(words)
            .push(buttons)
            .into()
    };
    container(inside)
        .padding([sp.space_xxs, sp.space_s, sp.space_xxs, sp.space_m])
        .max_width(WIDEST)
        .class(cosmic::style::Container::Tooltip)
        .into()
}

/// `content` with the notice over it, when there is one.
pub fn with_repeat_notice<'a>(app: &'a App, content: Element<'a, Message>) -> Element<'a, Message> {
    let above: Element<'a, Message> = match &app.repeat_ask {
        Some(ask) => container(opaque(card(app, ask)))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End)
            .padding([
                0.0,
                f32::from(theme::spacing().space_xs),
                BOTTOM + toast_step() * app.plain_toasts() as f32,
                f32::from(theme::spacing().space_xs),
            ])
            .into(),
        None => widget::space::horizontal().width(0.0).into(),
    };
    stack![content, above].into()
}
