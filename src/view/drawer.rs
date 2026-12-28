//! List drawer of the window.

use super::*;
use reminders_core::colors::PALETTE;

/// The fields of the list drawer: name, color, and the buttons.
pub fn list_drawer<'a>(app: &'a App, e: &'a ListEdit) -> Element<'a, Message> {
    let sp = theme::spacing();
    let read_only =
        e.id.as_deref()
            .and_then(|id| app.list_of(id))
            .is_some_and(|l| !l.caps.writable);
    let writable = !read_only && e.id.as_ref().is_none_or(|id| !app.stale.contains(id));
    let name_ok = !e.name.trim().is_empty();
    let mut input = widget::text_input(fl!("list-name-placeholder"), e.name.as_str())
        .id(app.list_name_id.clone());
    if writable {
        input = input.on_input(Message::ListName);
        if name_ok {
            input = input.on_submit(|_| Message::ListSave);
        }
    }
    let swatch = |hex: &str| {
        let color = fmt::parse_hex(hex)
            .map(|[r, g, b]| Color::from_rgb8(r, g, b))
            .unwrap_or_else(accent);
        let chosen = e
            .color
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case(hex));
        // A ring in the text color marks the list's color; the others keep its room.
        let ringed = widget::container(disc::<Message>(color, 22.0, None))
            .padding(3)
            .class(theme::Container::custom(move |t| {
                cosmic::iced::widget::container::Style {
                    border: cosmic::iced::Border {
                        radius: t.cosmic().corner_radii.radius_xl.into(),
                        width: if chosen { 2.0 } else { 0.0 },
                        color: t.cosmic().on_bg_color().into(),
                    },
                    ..Default::default()
                }
            }));
        let b = button::custom(ringed).padding(0).class(theme::Button::Text);
        Element::from(if writable {
            b.on_press(Message::ListColor(hex.to_string()))
        } else {
            b
        })
    };
    // A color of the list's own, as an account set it or as it was mixed, comes after the named ones.
    let own = e
        .color
        .as_deref()
        .filter(|c| PALETTE.iter().all(|(_, hex)| !hex.eq_ignore_ascii_case(c)));
    let swatches = widget::flex_row(
        PALETTE
            .iter()
            .map(|(_, hex)| swatch(hex))
            .chain(own.map(swatch))
            .collect(),
    )
    .spacing(sp.space_xs);
    let custom =
        button::text(fl!("color-custom")).on_press_maybe(writable.then_some(Message::ColorCustom));
    // A list that exists takes its changes as they are made; only a new one has to be added.
    let add =
        e.id.is_none()
            .then(|| button::suggested(fl!("list-add-new")));
    let mut col = column::with_capacity(8)
        .spacing(sp.space_s)
        .push(text::heading(fl!("list-name")))
        .push(input)
        .push(text::heading(fl!("list-color")))
        .push(swatches)
        .push(custom)
        .push_maybe(writable.then(|| {
            super::detail_pane::toggle_row(
                fl!("list-default"),
                None,
                e.default,
                Message::ListDefault,
            )
        }))
        .push_maybe(
            add.map(|b| b.on_press_maybe((writable && name_ok).then_some(Message::ListSave))),
        );
    if e.id.is_some() {
        let kept = e.id.as_ref().is_some_and(|id| app.kept.contains(id));
        let delete = button::standard(fl!("list-delete"))
            .leading_icon(icon::from_name("edit-delete-symbolic").size(16))
            .on_press_maybe((writable && !kept).then_some(Message::ListDelete));
        let local =
            e.id.as_ref()
                .and_then(|id| app.list_of(id))
                .is_some_and(|l| l.account == reminders_core::LOCAL_ACCOUNT);
        let why = match local {
            true => fl!("list-built-in"),
            false => fl!("list-kept"),
        };
        col = match kept {
            true => col.push(widget::tooltip(
                delete,
                text::body(why),
                widget::tooltip::Position::Bottom,
            )),
            false => col.push(delete),
        };
    }
    if read_only {
        col = col.push(text::caption(fl!("list-read-only")).class(theme::Text::Custom(muted)));
    }
    col.into()
}
