//! The dialog that offers to move the old file lists into Evolution Data Server.

use cosmic::Element;
use cosmic::widget::{self, button};

use crate::app::{Message, MigrateState};
use crate::fl;

/// `primary` is the id of the main button, which takes the focus.
pub fn dialog(state: &MigrateState, primary: widget::Id) -> Element<'_, Message> {
    match state {
        MigrateState::Offer(m) => widget::dialog()
            .title(fl!("migrate-title"))
            .body(fl!("migrate-body", lists = m.lists, tasks = m.tasks))
            .primary_action(
                button::suggested(fl!("migrate-move"))
                    .id(primary)
                    .on_press(Message::MigrateStart),
            )
            .secondary_action(
                button::standard(fl!("migrate-later")).on_press(Message::MigrateLater),
            )
            .tertiary_action(button::text(fl!("migrate-never")).on_press(Message::MigrateNever))
            .into(),
        MigrateState::Working(_) => widget::dialog()
            .title(fl!("migrate-title"))
            .body(fl!("migrate-working"))
            .into(),
        MigrateState::Failed(_) => widget::dialog()
            .title(fl!("migrate-failed-title"))
            .body(fl!("migrate-failed-body"))
            .primary_action(
                button::suggested(fl!("migrate-retry"))
                    .id(primary)
                    .on_press(Message::MigrateRetry),
            )
            .secondary_action(button::standard(fl!("close")).on_press(Message::MigrateClose))
            .into(),
    }
}
