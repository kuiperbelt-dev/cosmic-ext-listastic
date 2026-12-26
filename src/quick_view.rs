//! The quick-add card: an editor that colors the words it recognizes, and a preview of what will be saved.

use std::ops::Range;

use cosmic::iced::advanced::text::Highlighter;
use cosmic::iced::advanced::text::highlighter::Format;
use cosmic::iced::core::text::Wrapping;
use cosmic::iced::{Alignment, Color, Length};
use cosmic::widget::text_editor::Binding;
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Element, theme};
use reminders_core::quick::{self, PartKind};
use reminders_core::{Task, TaskList};

use crate::app::{App, Message, QuickPreview};
use crate::fl;
use crate::fmt;
use crate::keys::{self, Command, Group};
use crate::view::{CHECK, disc, list_color, muted, one_line, red, row_button};

/// What a recognized word sets, which decides its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Due,
    Repeat,
    Priority,
    List,
    MissingList,
    Flag,
}

impl Tone {
    fn of(kind: PartKind) -> Tone {
        match kind {
            PartKind::Date | PartKind::Time => Tone::Due,
            PartKind::Repeat => Tone::Repeat,
            PartKind::Priority => Tone::Priority,
            PartKind::List => Tone::List,
            PartKind::Flag => Tone::Flag,
        }
    }

    pub fn color(self, t: &cosmic::Theme) -> Color {
        let c = t.cosmic();
        match self {
            Tone::Due => c.palette.accent_blue,
            Tone::Repeat => c.palette.accent_purple,
            Tone::Priority => c.palette.accent_pink,
            Tone::List => c.palette.accent_orange,
            Tone::MissingList => c.destructive_text_color(),
            Tone::Flag => c.palette.accent_yellow,
        }
        .into()
    }
}

/// The colored spans of each line of the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Spans(pub Vec<Vec<(Range<usize>, Tone)>>);

pub struct QuickHighlighter {
    spans: Spans,
    line: usize,
}

impl Highlighter for QuickHighlighter {
    type Settings = Spans;
    type Highlight = Tone;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Tone)>;

    fn new(settings: &Spans) -> Self {
        QuickHighlighter {
            spans: settings.clone(),
            line: 0,
        }
    }

    fn update(&mut self, settings: &Spans) {
        self.spans = settings.clone();
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let spans = self
            .spans
            .0
            .get(self.line)
            .map(|v| {
                v.iter()
                    .filter(|(r, _)| r.end <= line.len())
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.line += 1;
        spans.into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

fn format(tone: &Tone, t: &cosmic::Theme) -> Format<cosmic::iced::Font> {
    Format {
        color: Some(tone.color(t)),
        font: None,
    }
}

/// The recognized words of every line, with a list name that matches no writable list marked.
fn spans(app: &App, text: &str) -> Spans {
    let names: Vec<String> = app
        .lists
        .iter()
        .filter(|l| l.caps.writable)
        .map(|l| l.name.clone())
        .collect();
    let lines: Vec<&str> = text.split('\n').collect();
    Spans(
        quick::line_parts(text, app.now)
            .into_iter()
            .enumerate()
            .map(|(i, parts)| {
                parts
                    .into_iter()
                    .map(|p| {
                        let missing = p.kind == PartKind::List
                            && lines
                                .get(i)
                                .and_then(|l| l.get(p.range.start + 1..p.range.end))
                                .is_some_and(|n| quick::match_lists(n, &names).is_empty());
                        let tone = if missing {
                            Tone::MissingList
                        } else {
                            Tone::of(p.kind)
                        };
                        (p.range, tone)
                    })
                    .collect()
            })
            .collect(),
    )
}

fn field_row<'a>(
    label: String,
    tone: Option<Tone>,
    value: Element<'a, Message>,
) -> Element<'a, Message> {
    let sp = theme::spacing();
    let swatch: Element<'a, Message> = match tone {
        Some(tone) => container(widget::space::horizontal().width(0.0))
            .width(Length::Fixed(10.0))
            .height(Length::Fixed(10.0))
            .class(theme::Container::custom(move |t| {
                cosmic::iced::widget::container::Style {
                    background: Some(cosmic::iced::Background::Color(tone.color(t))),
                    border: cosmic::iced::Border {
                        radius: t.cosmic().corner_radii.radius_xs.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            }))
            .into(),
        None => widget::space::horizontal().width(10.0).into(),
    };
    row::with_capacity(3)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center)
        .push(
            container(text::body(label).class(theme::Text::Custom(muted)))
                .width(Length::Fixed(72.0)),
        )
        .push(swatch)
        .push(value)
        .into()
}

fn priority_name(p: reminders_core::Priority) -> String {
    use reminders_core::Priority::*;
    match p {
        None => String::new(),
        Low => fl!("priority-name-low"),
        Medium => fl!("priority-name-medium"),
        High => fl!("priority-name-high"),
    }
}

fn list_name<'a>(l: &TaskList) -> Element<'a, Message> {
    row::with_capacity(2)
        .spacing(theme::spacing().space_xs)
        .align_y(Alignment::Center)
        .push(disc(list_color(Some(l)), 8.0, None))
        .push(one_line(text::body(format!("{} ({})", l.name, l.account))))
        .into()
}

/// The table of what one reminder will get, as the mockup shows it.
fn details<'a>(app: &'a App, p: &QuickPreview<'a>) -> Element<'a, Message> {
    let sp = theme::spacing();
    let q = &p.q;
    let mut col = column::with_capacity(8).spacing(sp.space_xxs);
    let title = if q.title.is_empty() {
        text::body(fl!("quick-no-title")).class(theme::Text::Custom(muted))
    } else {
        text::body(q.title.clone())
    };
    col = col.push(field_row(fl!("quick-title"), None, one_line(title).into()));
    if let Some(d) = q.due {
        col = col.push(field_row(
            fl!("quick-due"),
            Some(Tone::Due),
            text::body(fmt::due_text(d, app.now, app.h24)).into(),
        ));
    }
    if let Some(r) = &q.repeat {
        col = col.push(field_row(
            fl!("quick-repeat"),
            Some(Tone::Repeat),
            text::body(crate::repeat_words::say(
                r.rrule(),
                q.due.map_or(app.now.date(), |d| d.date()),
                app.zone,
            ))
            .into(),
        ));
    }
    if q.priority != reminders_core::Priority::None {
        col = col.push(field_row(
            fl!("quick-priority"),
            Some(Tone::Priority),
            text::body(priority_name(q.priority)).into(),
        ));
    }
    if q.flagged {
        col = col.push(field_row(
            fl!("quick-flag"),
            Some(Tone::Flag),
            text::body(fl!("flagged")).into(),
        ));
    }
    let list_value: Element<'a, Message> = match p.list {
        Some(l) if p.found => list_name(l),
        _ => text::body(fl!(
            "quick-no-list",
            name = q.list.clone().unwrap_or_default()
        ))
        .class(theme::Text::Custom(red))
        .into(),
    };
    col = col.push(field_row(
        fl!("quick-list"),
        Some(if p.found {
            Tone::List
        } else {
            Tone::MissingList
        }),
        list_value,
    ));
    if !q.subtasks.is_empty() {
        col = col.push(
            text::caption(fl!("quick-subtasks", count = q.subtasks.len()))
                .class(theme::Text::Custom(muted)),
        );
    }
    if let (true, Some(l)) = (p.found, p.list) {
        let mut probe = Task::new("");
        probe.due = q.due;
        probe.repeat = q.repeat.clone();
        probe.priority = q.priority;
        let lost = l.caps.cannot_keep(&probe);
        if !lost.is_empty() {
            col = col.push(text::caption(fmt::kept_here(&lost)).class(theme::Text::Custom(muted)));
        }
    }
    col.into()
}

/// A pasted list: how many reminders, and their titles.
fn batch<'a>(previews: &[QuickPreview<'a>]) -> Element<'a, Message> {
    let sp = theme::spacing();
    let mut col = column::with_capacity(previews.len() + 1)
        .spacing(sp.space_xxs)
        .push(text::body(fl!("quick-adds-many", count = previews.len())));
    for p in previews.iter().take(6) {
        let mut r = row::with_capacity(3)
            .spacing(sp.space_xs)
            .align_y(Alignment::Center);
        match p.list {
            Some(l) if p.found => r = r.push(disc(list_color(Some(l)), 8.0, None)),
            _ => r = r.push(disc(Tone::MissingList.color(&theme::active()), 8.0, None)),
        }
        let title = if p.q.title.is_empty() {
            fl!("quick-no-title")
        } else {
            p.q.title.clone()
        };
        r = r.push(one_line(text::caption(title)).width(Length::Fill));
        if let Some(l) = p.list {
            r = r.push(text::caption(l.name.clone()).class(theme::Text::Custom(muted)));
        }
        if !p.found {
            r = r.push(
                text::caption(fl!(
                    "quick-no-list",
                    name = p.q.list.clone().unwrap_or_default()
                ))
                .class(theme::Text::Custom(red)),
            );
        }
        col = col.push(r);
    }
    col.into()
}

pub fn quick_add(app: &App) -> Element<'_, Message> {
    let sp = theme::spacing();
    let (Some(content), Some(text_value)) = (app.quick.as_ref(), app.quick_text()) else {
        return button::custom(
            row::with_capacity(3)
                .spacing(sp.space_xs)
                .align_y(Alignment::Center)
                .push(icon::from_name("list-add-symbolic").size(CHECK as u16))
                .push(text::body(fl!("new-reminder")).class(theme::Text::Custom(muted)))
                .push(crate::view::chip(fl!("shortcut-new"), None)),
        )
        .padding([sp.space_xs, sp.space_xs])
        .class(row_button(false))
        .on_press(Message::QuickOpen)
        .into();
    };
    let editor = cosmic::iced::widget::text_editor(content)
        .id(app.quick_id.clone())
        .placeholder(fl!("quick-placeholder", time = fmt::example_hour(app.h24)))
        .on_action(Message::QuickAction)
        .class(theme::iced::TextEditor::Custom(Box::new(
            crate::view::field_editor,
        )))
        .padding(sp.space_xs)
        .wrapping(Wrapping::WordOrGlyph)
        .max_height(160.0)
        .key_binding(
            |kp| match keys::command(Group::QuickAdd, kp.modifiers, &kp.key) {
                Some(Command::Add) => Some(Binding::Custom(Message::QuickSubmit)),
                Some(Command::Cancel) => Some(Binding::Custom(Message::QuickClose)),
                Some(Command::NewLine) => Some(Binding::Enter),
                _ => Binding::from_key_press(kp),
            },
        )
        .highlight_with::<QuickHighlighter>(spans(app, &text_value), format);

    let previews = app.quick_previews();
    let mut col = column::with_capacity(4)
        .spacing(sp.space_s)
        .padding(sp.space_xs)
        .push(editor);
    match previews.as_slice() {
        [one] => col = col.push(details(app, one)),
        [] => {
            if let Some(l) = app.quick_target() {
                col = col.push(field_row(fl!("quick-list"), Some(Tone::List), list_name(l)));
            }
        }
        many => col = col.push(batch(many)),
    }
    col = col.push(
        row::with_capacity(2)
            .push(widget::space::horizontal().width(Length::Fill))
            .push(text::caption(fl!("quick-keys")).class(theme::Text::Custom(muted))),
    );
    container(col)
        .width(Length::Fill)
        .class(theme::Container::custom(|t| {
            cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(
                    t.cosmic().primary_component_color().into(),
                )),
                border: cosmic::iced::Border {
                    radius: t.cosmic().corner_radii.radius_s.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        }))
        .into()
}
