//! The window's dialogs: which one is up, what Enter and Escape mean in it, where the focus goes, and the
//! date picker and color mixer that open over the window.

use cosmic::iced::{Color, Length};
use cosmic::widget::color_picker::{ColorPickerModel, ColorPickerUpdate};
use cosmic::widget::{self, button, container};

use super::editing::FocusedId;
use super::*;

/// The width of the color mixer.
const MIXER_W: f32 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    MigrateOffer,
    MigrateWorking,
    MigrateFailed,
    /// The Online Accounts tool is not installed.
    Accounts,
    /// A color being mixed for a list.
    Color,
}

impl DialogKind {
    /// What Enter does: the main button.
    pub fn accept(self) -> Option<Message> {
        match self {
            DialogKind::MigrateOffer => Some(Message::MigrateStart),
            DialogKind::MigrateWorking => None,
            DialogKind::MigrateFailed => Some(Message::MigrateRetry),
            DialogKind::Accounts => Some(Message::Copy(
                eds_calendar::ACCOUNTS_INSTALL_COMMAND.to_string(),
            )),
            DialogKind::Color => Some(Message::ColorUse),
        }
    }

    /// What Escape does: the quiet way out. A move under way cannot be left.
    pub fn dismiss(self) -> Option<Message> {
        match self {
            DialogKind::MigrateOffer => Some(Message::MigrateLater),
            DialogKind::MigrateWorking => None,
            DialogKind::MigrateFailed => Some(Message::MigrateClose),
            DialogKind::Accounts => Some(Message::AccountsDialogClose),
            DialogKind::Color => Some(Message::ColorCancel),
        }
    }
}

impl App {
    pub fn dialog_kind(&self) -> Option<DialogKind> {
        match &self.migrate {
            Some(MigrateState::Offer(_)) => Some(DialogKind::MigrateOffer),
            Some(MigrateState::Working(_)) => Some(DialogKind::MigrateWorking),
            Some(MigrateState::Failed(_)) => Some(DialogKind::MigrateFailed),
            None if self.accounts_missing => Some(DialogKind::Accounts),
            None => self.mixing.as_ref().map(|_| DialogKind::Color),
        }
    }

    pub(super) fn dialog_view(&self) -> Option<Element<'_, Message>> {
        let primary = self.primary_id.clone();
        Some(match self.dialog_kind()? {
            DialogKind::Accounts => crate::accounts_view::dialog(primary),
            DialogKind::Color => {
                let mix = self.mixing.as_ref()?.builder(Message::ColorMix).build(
                    fl!("color-recent"),
                    fl!("copy"),
                    fl!("color-copied"),
                );
                widget::dialog()
                    .title(fl!("list-color"))
                    .control(
                        container(container(mix).width(Length::Fixed(MIXER_W)))
                            .center_x(Length::Fill),
                    )
                    .primary_action(
                        button::suggested(fl!("color-use"))
                            .id(primary)
                            .on_press(Message::ColorUse),
                    )
                    .secondary_action(
                        button::standard(fl!("cancel")).on_press(Message::ColorCancel),
                    )
                    .into()
            }
            _ => crate::migrate_view::dialog(self.migrate.as_ref()?, primary),
        })
    }

    pub(super) fn dialog_accept(&mut self) -> Task<Message> {
        match self.dialog_kind().and_then(DialogKind::accept) {
            Some(m) => self.update_inner(m),
            None => Task::none(),
        }
    }

    pub(super) fn dialog_dismiss(&mut self) -> Task<Message> {
        match self.dialog_kind().and_then(DialogKind::dismiss) {
            Some(m) => self.update_inner(m),
            None => Task::none(),
        }
    }

    /// Notes what has the focus, then gives it to the main button.
    pub(super) fn dialog_opened(&mut self) -> Task<Message> {
        cosmic::iced::runtime::task::widget(FocusedId(None))
            .map(|focused| cosmic::Action::App(Message::DialogFrom(focused)))
    }

    pub(super) fn dialog_from(&mut self, focused: Option<widget::Id>) -> Task<Message> {
        self.dialog_return = focused;
        widget::button::focus(self.primary_id.clone())
    }

    /// Gives the focus back to what had it before the dialog.
    pub(super) fn dialog_closed(&mut self) -> Task<Message> {
        match self.dialog_return.take() {
            Some(id) => widget::button::focus(id),
            None => Task::none(),
        }
    }

    pub(super) fn color_custom(&mut self) -> Task<Message> {
        let Some(e) = &self.list_edit else {
            return Task::none();
        };
        let current = e
            .color
            .as_deref()
            .and_then(crate::fmt::parse_hex)
            .map(|[r, g, b]| Color::from_rgb8(r, g, b));
        self.mixing = Some(
            ColorPickerModel::new(fl!("color-hex"), fl!("color-rgb"), None, current)
                .width(Length::Fixed(MIXER_W))
                .height(Length::Fixed(140.0)),
        );
        self.dialog_opened()
    }

    pub(super) fn color_mix(&mut self, update: ColorPickerUpdate) -> Task<Message> {
        match &mut self.mixing {
            Some(m) => m.update::<Message>(update).map(cosmic::Action::App),
            None => Task::none(),
        }
    }

    /// Takes the mixed color for the list in the drawer.
    pub(super) fn color_use(&mut self) -> Task<Message> {
        let Some(mut mixing) = self.mixing.take() else {
            return Task::none();
        };
        let task = mixing
            .update::<Message>(ColorPickerUpdate::AppliedColor)
            .map(cosmic::Action::App);
        if let (Some(c), Some(e)) = (mixing.get_applied_color(), self.list_edit.as_mut()) {
            let [r, g, b, _] = c.into_rgba8();
            e.color = Some(format!("#{r:02x}{g:02x}{b:02x}"));
        }
        Task::batch([task, self.dialog_closed()])
    }

    /// Opens the date picker on the day of the date field, or closes it when it is open.
    pub(super) fn toggle_picker(&mut self) -> Task<Message> {
        if self.picker.is_some() {
            return self.close_picker();
        }
        self.due_flush();
        self.picker = Some(
            self.selected_task()
                .and_then(|t| t.due)
                .map_or(self.now.date(), |d| d.date()),
        );
        widget::button::focus(self.month_id.clone())
    }

    /// Closes the date picker and gives the keyboard back to its button.
    pub(super) fn close_picker(&mut self) -> Task<Message> {
        match self.picker.take() {
            Some(_) => widget::button::focus(self.date_button_id.clone()),
            None => Task::none(),
        }
    }

    pub(super) fn picker_key(&mut self, action: mini_month::Action) -> Task<Message> {
        let Some(cursor) = self.picker else {
            return Task::none();
        };
        if action == mini_month::Action::Choose {
            self.apply_date(cursor);
            return self.close_picker();
        }
        self.picker = Some(action.moved(cursor, self.now.date()));
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_presses_the_main_button_and_escape_takes_the_quiet_one() {
        use DialogKind::*;
        let named = |m: Option<Message>| m.map(|m| format!("{m:?}"));
        for (kind, enter, escape) in [
            (MigrateOffer, Some("MigrateStart"), Some("MigrateLater")),
            (MigrateWorking, None, None),
            (MigrateFailed, Some("MigrateRetry"), Some("MigrateClose")),
            (
                Accounts,
                Some("Copy(\"sudo apt install gnome-online-accounts-gtk\")"),
                Some("AccountsDialogClose"),
            ),
            (Color, Some("ColorUse"), Some("ColorCancel")),
        ] {
            assert_eq!(named(kind.accept()).as_deref(), enter, "{kind:?}");
            assert_eq!(named(kind.dismiss()).as_deref(), escape, "{kind:?}");
        }
    }
}
