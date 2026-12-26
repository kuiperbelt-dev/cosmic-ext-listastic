//! The shortcuts drawer, listed from the key table.

use cosmic::widget::{self, settings, text};
use cosmic::{Element, theme};

use crate::app::Message;
use crate::keys::{self, GROUPS};

pub fn shortcuts<'a>() -> Element<'a, Message> {
    let table = keys::table();
    let mut col = widget::column::with_capacity(GROUPS.len()).spacing(theme::spacing().space_m);
    for g in GROUPS {
        let mut section = settings::section().title(keys::group_name(g));
        for b in table.iter().filter(|b| b.group == g) {
            section = section.add(
                settings::item::builder(keys::label(b.command)).control(text::body(keys::text(b))),
            );
        }
        col = col.push(section);
    }
    col.into()
}
