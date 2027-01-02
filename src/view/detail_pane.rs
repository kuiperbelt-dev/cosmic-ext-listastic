//! Detail of the window.

use super::*;
use crate::repeat_words;
use account_bar::slots;
use chrono::{NaiveDate, Weekday};
use cosmic::iced::core::text::Wrapping;
use cosmic_ext_parts::named::alone;

pub(crate) fn chip<'a>(
    label: String,
    color: Option<fn(&cosmic::Theme) -> cosmic::iced::widget::text::Style>,
) -> Element<'a, Message> {
    let sp = theme::spacing();
    let t = text::caption(label);
    let t = match color {
        Some(f) => t.class(theme::Text::Custom(f)),
        None => t,
    };
    container(t)
        .padding([sp.space_xxxs, sp.space_xs])
        .class(theme::Container::custom(|t| {
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(
                    t.cosmic().primary_component_color().into(),
                )),
                border: cosmic::iced::Border {
                    radius: t.cosmic().corner_radii.radius_xl.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }))
        .into()
}

// ---- detail

/// Four lines of notes and the field's padding; longer notes scroll.
const NOTES_HEIGHT: f32 = 96.0;

pub(super) fn toggle_row<'a>(
    label: String,
    sub: Option<String>,
    on: bool,
    msg: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let mut item = widget::settings::item_row(vec![
        column::with_capacity(2)
            .push(text::body(label))
            .push_maybe(sub.map(|s| text::caption(s).class(theme::Text::Custom(accent_text))))
            .width(Length::Fill)
            .into(),
        widget::toggler(on).on_toggle(msg).into(),
    ]);
    item = item.align_y(Alignment::Center);
    item.into()
}

const PRIORITIES: [Priority; 4] = [
    Priority::None,
    Priority::Low,
    Priority::Medium,
    Priority::High,
];

/// The side of a day in the date picker.
const DAY_CELL: f32 = 40.0;

/// The date's or the time's row: the field, the calendar beside the date, and the clear mark. Every part
/// keeps its room, so nothing below the row moves.
fn due_row<'a>(app: &'a App, t: &'a Task, field: DueField) -> Element<'a, Message> {
    let sp = theme::spacing();
    let typing = app.typing[field as usize];
    let (label, id, value, placeholder, unreadable) = match field {
        DueField::Date => (
            fl!("detail-date"),
            "detail-date",
            app.date_text.as_str(),
            fl!("date-placeholder"),
            fl!("date-unreadable"),
        ),
        DueField::Time => (
            fl!("detail-time"),
            "detail-time",
            app.time_text.as_str(),
            fl!("time-placeholder"),
            fl!("time-unreadable"),
        ),
    };
    let title = row::with_capacity(2)
        .spacing(sp.space_xs)
        .push(text::body(label).width(Length::Fill))
        .push_maybe(
            typing
                .unreadable
                .then(|| text::body(unreadable).class(theme::Text::Custom(red))),
        );
    let mut input = widget::text_input(placeholder, value)
        .id(widget::Id::new(id))
        .on_input(move |s| Message::DueInput(field, s))
        .on_submit(move |_| Message::DueSubmit(field))
        .on_unfocus(Message::DueLeft(field))
        .width(Length::Fill);
    if typing.unreadable {
        input = input.style(unreadable_field());
    }
    let calendar = button::icon(icon::from_name("x-office-calendar-symbolic").size(16))
        .id(app.date_button_id.clone())
        .on_press(Message::PickerToggle);
    let calendar: Element<'a, Message> = match field {
        DueField::Date => {
            let mut anchor = anchored::anchored(calendar)
                .modal(true)
                .on_close(Message::PickerToggle);
            if let Some(cursor) = app.picker {
                anchor = anchor.popup(date_picker(app, t, cursor));
            }
            anchor.into()
        }
        DueField::Time => slots::reserve(
            button::icon(icon::from_name("x-office-calendar-symbolic").size(16)),
            false,
        ),
    };
    let (set, clear) = match field {
        DueField::Date => (t.due.is_some(), Message::DateClear),
        DueField::Time => (
            t.due.is_some_and(|d| d.time().is_some()),
            Message::TimeClear,
        ),
    };
    let clear =
        button::icon(icon::from_name("edit-clear-symbolic").size(16)).on_press(clear.clone());
    column::with_capacity(2)
        .spacing(sp.space_xxs)
        .push(title)
        .push(
            row::with_capacity(3)
                .spacing(sp.space_xxs)
                .align_y(Alignment::Center)
                .push(input)
                .push(calendar)
                .push(slots::reserve(clear, set)),
        )
        .into()
}

/// The quick dates and the month, in the card under the calendar button.
fn date_picker<'a>(app: &'a App, t: &'a Task, cursor: NaiveDate) -> Element<'a, Message> {
    let sp = theme::spacing();
    let preset = |label: String, p: DatePreset| -> Element<'a, Message> {
        button::standard(label)
            .on_press(Message::DatePreset(p))
            .into()
    };
    // Stock buttons, going to a second line where the three do not fit over the month.
    let presets = widget::flex_row(vec![
        preset(fl!("preset-today"), DatePreset::Today),
        preset(fl!("preset-tomorrow"), DatePreset::Tomorrow),
        preset(fl!("preset-next-week"), DatePreset::NextWeek),
    ])
    .spacing(sp.space_xxs);
    let month = mini_month::Month {
        shown: cursor,
        week_start: Weekday::Sun,
        today: app.now.date(),
        chosen: t.due.map(|d| d.date()),
        cursor: Some(cursor),
        range: None,
        title: cursor.format("%B %Y").to_string(),
        weekday: |d| d.to_string(),
        cell: DAY_CELL,
        on_day: Box::new(Message::PickerSelect),
        on_previous: Message::PickerStep(-1),
        on_next: Message::PickerStep(1),
    };
    mini_month::card(
        column::with_capacity(2)
            .spacing(sp.space_xxs)
            .width(Length::Fixed(mini_month::width(DAY_CELL)))
            .push(presets)
            .push(mini_month::keys(
                app.month_id.clone(),
                Message::PickerKey,
                month.view(),
            )),
    )
}

/// What Notify offers, and what each choice is called. A date with no time has its two mornings; one that
/// was given another alert elsewhere still shows it.
pub(super) fn notify_choices(app: &App, t: &Task) -> (Vec<Option<i32>>, Vec<String>) {
    let general = |m: &Option<i32>| {
        let at = NOTIFY_MINUTES.iter().position(|n| n == m)?;
        app.notify_labels.get(at).cloned()
    };
    if !matches!(t.due, Some(Due::Date(_))) {
        return (NOTIFY_MINUTES.to_vec(), app.notify_labels.clone());
    }
    let time = chrono::NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default();
    let time = fmt::time_text(time, app.h24);
    let mut values = NOTIFY_ON_DATE.to_vec();
    let mut labels = vec![
        fl!("notify-none"),
        fl!("notify-on-day", time = time.as_str()),
        fl!("notify-day-before", time = time.as_str()),
    ];
    if !values.contains(&t.notify)
        && let Some(label) = general(&t.notify)
    {
        values.push(t.notify);
        labels.push(label);
    }
    (values, labels)
}

pub(super) fn detail<'a>(app: &'a App, t: &'a Task, narrow: bool) -> Element<'a, Message> {
    let sp = theme::spacing();
    let uid = &t.uid;
    // A followed series' entry keeps a title, a date and time, a repeat and a notify time. The rest is not offered.
    let entry = is_entry(uid);
    let fields = column::with_capacity(2)
        .spacing(sp.space_xs)
        .push(
            row::with_capacity(3)
                .align_y(Alignment::Center)
                .push_maybe(narrow.then(|| {
                    button::icon(icon::from_name("go-previous-symbolic"))
                        .on_press(Message::DetailClose)
                }))
                // The way back takes the place before it when the window becomes narrow.
                .push(alone(
                    widget::text_input(fl!("title-placeholder"), t.title.as_str())
                        .id(widget::Id::new("detail-title"))
                        .on_input(Message::Title)
                        .width(Length::Fill),
                ))
                .push_maybe((!narrow).then(|| {
                    button::icon(icon::from_name("window-close-symbolic"))
                        .on_press(Message::DetailClose)
                })),
        )
        .push_maybe((!entry).then(|| {
            cosmic::iced::widget::text_editor(&app.notes)
                .id(widget::Id::new("detail-notes"))
                .placeholder(fl!("notes-placeholder"))
                .on_action(Message::NotesAction)
                .class(theme::iced::TextEditor::Custom(Box::new(field_editor)))
                .padding(sp.space_xs)
                .wrapping(Wrapping::WordOrGlyph)
                .height(Length::Fixed(NOTES_HEIGHT))
        }));
    // A list not read yet takes no changes either, and says nothing about it.
    let locked = app
        .list_of(&t.list)
        .is_some_and(|l| !l.caps.writable)
        .then(|| text::caption(fl!("list-read-only")).into());
    let head = account_bar::slots::under([locked], sp.space_xs.into(), fields);

    let mut when = widget::settings::section()
        .add(due_row(app, t, DueField::Date))
        .add(due_row(app, t, DueField::Time));
    let (notify, labels) = notify_choices(app, t);
    let notify_at = notify.iter().position(|m| *m == t.notify).unwrap_or(0);
    when = when.add(widget::settings::item(
        fl!("detail-notify"),
        keyed_dropdown_wide(
            "detail-notify",
            labels,
            Some(notify_at),
            move |i| Message::Notify(notify.get(i).copied().flatten()),
            // A date alone has long choices.
            match t.due {
                Some(Due::Date(_)) => Length::Fixed(220.0),
                _ => Length::Shrink,
            },
        ),
    ));
    if let Some(rows) = app.repeat_rows() {
        when = when.add(widget::settings::item(
            fl!("detail-repeat"),
            keyed_dropdown(
                "detail-repeat",
                rows.names,
                Some(rows.selected),
                Message::Repeat,
            ),
        ));
    }

    let mut flags = widget::settings::section();
    flags = flags.add(toggle_row(
        fl!("detail-flag"),
        None,
        t.flagged,
        Message::Flag,
    ));
    flags = flags.add(widget::settings::item(
        fl!("detail-priority"),
        keyed_dropdown(
            "detail-priority",
            app.priority_labels.clone(),
            PRIORITIES.iter().position(|p| *p == t.priority),
            |i| Message::Priority(PRIORITIES[i.min(PRIORITIES.len() - 1)]),
        ),
    ));

    let writable: Vec<&TaskList> = app.lists.iter().filter(|l| l.caps.writable).collect();
    let list_names: Vec<String> = writable.iter().map(|l| short(&l.name)).collect();
    let list_at = writable.iter().position(|l| l.id == t.list);
    let mut place = widget::settings::section();
    place = place.add(widget::settings::item(
        fl!("detail-list"),
        keyed_dropdown("detail-list", list_names, list_at, Message::MoveToList),
    ));
    place = place.add(widget::settings::item(
        fl!("detail-section"),
        widget::text_input(
            fl!("section-placeholder"),
            t.section.clone().unwrap_or_default(),
        )
        .id(widget::Id::new("detail-section"))
        .on_input(Message::Section)
        .width(Length::Fixed(140.0)),
    ));

    let kids: Vec<&Task> = app
        .tasks
        .iter()
        .filter(|k| k.parent.as_deref() == Some(uid.as_str()))
        .collect();
    let (done, total) = smart::subtask_progress(&app.tasks, uid);
    let mut subs = widget::settings::section().title(if total > 0 {
        fl!("detail-subtasks-count", done = done, total = total)
    } else {
        fl!("detail-subtasks")
    });
    for k in kids {
        let color = list_color(app.list_of(&k.list));
        subs = subs.add(
            row::with_capacity(2)
                .spacing(sp.space_xs)
                .align_y(Alignment::Center)
                .push(
                    button::custom(check_circle(color, app.check_of(k)))
                        .padding(sp.space_xxs)
                        .class(theme::Button::Text)
                        .on_press(Message::Check(k.uid.clone())),
                )
                .push(
                    button::custom(
                        container(if k.done {
                            one_line(text::body(k.title.clone()).class(theme::Text::Custom(muted)))
                        } else {
                            one_line(text::body(k.title.clone()))
                        })
                        .center_y(Length::Fill),
                    )
                    .padding(0)
                    .class(theme::Button::Text)
                    .width(Length::Fill)
                    .height(Length::Fixed(sp.space_l.into()))
                    .on_press(Message::Select(k.uid.clone())),
                ),
        );
    }
    // Its place changes with the number of subtasks above it.
    subs = subs.add(alone(
        widget::text_input(fl!("subtask-placeholder"), app.subtask_text.as_str())
            .id(widget::Id::new("detail-subtask"))
            .on_input(Message::SubtaskInput)
            .on_submit(|_| Message::SubtaskAdd),
    ));

    let l = app.list_of(&t.list);
    let lost = l.map(|l| l.caps.cannot_keep(t)).unwrap_or_default();
    let mut body = column::with_capacity(9)
        .spacing(sp.space_s)
        .push(head)
        .push(when)
        .push_maybe((!entry).then_some(flags))
        .push_maybe((!entry).then_some(place))
        .push_maybe((!entry).then_some(subs));
    if !lost.is_empty() && !entry && !app.syncing.carries(&t.list) {
        body = body.push(text::caption(fmt::kept_here(&lost)).class(theme::Text::Custom(muted)));
    }
    let body = body.push(
        button::standard(fl!("detail-delete"))
            .leading_icon(icon::from_name("edit-delete-symbolic").size(16))
            .on_press(Message::Delete),
    );
    container(widget::scrollable(container(body).padding([
        0,
        sp.space_xs,
        sp.space_s,
        0,
    ])))
    .width(if narrow {
        Length::Fill
    } else {
        Length::Fixed(DETAIL_W)
    })
    .height(Length::Fill)
    .into()
}

impl App {
    /// The repeat dropdown of the selected reminder.
    pub fn repeat_rows(&self) -> Option<repeat_words::Rows> {
        let t = self.selected_task()?;
        let (start, tz) = t
            .series_start(self.zone)
            .unwrap_or((self.now.date(), self.zone));
        Some(repeat_words::rows(t.repeat.as_ref(), start, tz))
    }

    pub fn nav_is_smart(&self) -> bool {
        !self.search.is_empty() || matches!(self.nav, Nav::Smart(_))
    }
}
