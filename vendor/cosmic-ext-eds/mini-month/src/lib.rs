//! A small month: the month and year, buttons to the months beside it, the day names' first letters and
//! six weeks of days to press. The words come from the app.
//!
//! [`Month`] draws it. For a popover that picks a date, [`card`] gives it a ground and [`keys`] hands it
//! the arrow keys and Enter.

pub mod days;
mod keys;

use chrono::{Datelike, NaiveDate, Weekday};
use cosmic::iced::widget::button::{Status, Style};
use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::widget::{self, button, column, container, icon, row, text};
use cosmic::{Element, Theme, theme};

pub use days::{Action, months_later};
pub use keys::keys;

/// The width of a month with cells of `cell`.
pub fn width(cell: f32) -> f32 {
    7.0 * cell
}

/// What a month shows. Its height depends on `cell` alone.
pub struct Month<'a, Message> {
    /// Any day of the month to draw.
    pub shown: NaiveDate,
    pub week_start: Weekday,
    pub today: NaiveDate,
    /// The day in a filled circle.
    pub chosen: Option<NaiveDate>,
    /// The day the keyboard is on, in a ring.
    pub cursor: Option<NaiveDate>,
    /// The first and last day of a span to shade.
    pub range: Option<(NaiveDate, NaiveDate)>,
    /// The month and year.
    pub title: String,
    /// A short name of a weekday; its first letter heads the column.
    pub weekday: fn(Weekday) -> String,
    /// The side of a day's square.
    pub cell: f32,
    pub on_day: Box<dyn Fn(NaiveDate) -> Message + 'a>,
    pub on_previous: Message,
    pub on_next: Message,
}

impl<'a, Message: Clone + 'static> Month<'a, Message> {
    pub fn view(self) -> Element<'a, Message> {
        let sp = theme::spacing();
        let arrow = |name: &'static str, message: Message| {
            button::icon(icon::from_name(name).size(14))
                .padding(sp.space_xxxs)
                .on_press(message)
        };
        let header = row::with_capacity(3)
            .align_y(Alignment::Center)
            .push(text::caption_heading(self.title.clone()).width(Length::Fill))
            .push(arrow("go-previous-symbolic", self.on_previous.clone()))
            .push(arrow("go-next-symbolic", self.on_next.clone()));
        let weeks = days::weeks(self.shown, self.week_start);
        let mut names = row::with_capacity(7);
        for d in weeks[0] {
            let initial = (self.weekday)(d.weekday()).chars().next();
            names = names.push(
                container(text::caption(initial.map(String::from).unwrap_or_default()))
                    .center_x(Length::Fixed(self.cell)),
            );
        }
        let mut grid = column::with_capacity(8)
            .width(Length::Fixed(width(self.cell)))
            .push(header)
            .push(names);
        for week in weeks {
            let mut r = row::with_capacity(7);
            for (column, d) in week.into_iter().enumerate() {
                r = r.push(self.day(d, column));
            }
            grid = grid.push(r);
        }
        grid.into()
    }

    fn day(&self, d: NaiveDate, column: usize) -> Element<'a, Message> {
        let chosen = self.chosen == Some(d);
        let today = self.today == d;
        let cursor = self.cursor == Some(d);
        let outside = d.month() != self.shown.month();
        let number = d.day().to_string();
        let label = if chosen || today {
            text::heading(number)
        } else {
            text::body(number)
        };
        let cell = self.cell;
        // A container of the default class would color the number itself, not the button's style.
        let label = container(label)
            .center(Length::Fill)
            .class(theme::Container::custom(|_| container::Style::default()));
        let day = cosmic::iced::widget::button(label)
            .width(Length::Fixed(cell))
            .height(Length::Fixed(cell))
            .padding(0)
            .class(theme::iced::Button::Custom(Box::new(move |t, status| {
                day_style(t, status, chosen, today, cursor, outside, cell)
            })))
            .on_press((self.on_day)(d));
        let shade = days::shade(d, column, self.range);
        container(day)
            .class(theme::Container::custom(move |t| {
                let c = t.cosmic();
                let r = c.corner_radii.radius_xl[0];
                container::Style {
                    background: shade.map(|_| {
                        let mut accent: Color = c.accent.base.into();
                        accent.a = 0.16;
                        Background::Color(accent)
                    }),
                    border: Border {
                        radius: shade.map_or(0.0.into(), |s| {
                            let left = if s.round_left { r } else { 0.0 };
                            let right = if s.round_right { r } else { 0.0 };
                            [left, right, right, left].into()
                        }),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }
            }))
            .into()
    }
}

fn day_style(
    t: &Theme,
    status: Status,
    chosen: bool,
    today: bool,
    cursor: bool,
    outside: bool,
    cell: f32,
) -> Style {
    let c = t.cosmic();
    let faded = |color: Color, a: f32| Color { a, ..color };
    let ink: Color = c.on_bg_color().into();
    let accent: Color = c.accent.base.into();
    let hovered = matches!(status, Status::Hovered | Status::Pressed);
    let (background, text_color) = if chosen {
        let fill = if hovered {
            c.accent.hover.into()
        } else {
            accent
        };
        (Some(fill), c.on_accent_color().into())
    } else {
        let text = if today {
            c.accent_text_color().into()
        } else if outside {
            faded(ink, 0.45)
        } else {
            ink
        };
        (hovered.then(|| faded(ink, 0.12)), text)
    };
    // The ring of the keyboard's day, and of today when it is not filled.
    let (ring, line) = if cursor {
        (ink, 2.0)
    } else if today && !chosen {
        (accent, 1.0)
    } else {
        (Color::TRANSPARENT, 0.0)
    };
    Style {
        background: background.map(Background::Color),
        text_color,
        border: Border {
            radius: (cell / 2.0).into(),
            width: line,
            color: ring,
        },
        ..Style::default()
    }
}

/// The ground of a month shown in a popover.
pub fn card<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    widget::container(content)
        .padding(theme::spacing().space_xs)
        .class(theme::Container::Dialog(false))
        .into()
}
