//! The drawer for a list, settings, keyboard shortcuts and About, and where it goes.

use cosmic::iced::Length;
use cosmic::widget;
use cosmic_ext_parts::drawer::{self, Place};

use super::*;

/// The sidebar and a list that can still be read.
const LISTS_NEED: f32 = 640.0;
/// One pane alone: a list, or a reminder's details.
const PANE_NEEDS: f32 = 360.0;
/// Below this width the sidebar, a list that can be read and a reminder's details do not fit side by side.
const THREE_PANES: f32 = 1040.0;

/// The width the panes need to stay as they are while a drawer is beside them.
fn needs(window_w: f32, selected: bool, sidebar: bool) -> f32 {
    if selected && window_w >= view::NARROW_W {
        view::NARROW_W
    } else if selected || !sidebar {
        PANE_NEEDS
    } else {
        LISTS_NEED
    }
}

/// Whether a drawer would lie over the details of a selected reminder.
fn covers_details(window_w: f32, sidebar: bool) -> bool {
    matches!(
        drawer::place(window_w, needs(window_w, true, sidebar)),
        Place::Over(_)
    )
}

impl App {
    /// Whether the sidebar is wanted. In a narrow window it takes turns with the list.
    pub fn sidebar_shown(&self) -> bool {
        if self.core.is_condensed() {
            self.sidebar_open
        } else {
            !self.sidebar_hidden && !self.folded_for_details()
        }
    }

    /// The sidebar gives its room to the list while the details stand beside it.
    pub(crate) fn folded_for_details(&self) -> bool {
        (view::NARROW_W..THREE_PANES).contains(&self.window_w) && self.selected_task().is_some()
    }

    pub(super) fn toggle_sidebar(&mut self) {
        if self.core.is_condensed() {
            self.sidebar_open = !self.sidebar_open;
        } else if self.folded_for_details() {
            // The sidebar was asked for: the details make way.
            self.set_selected(None);
            self.sidebar_hidden = false;
        } else {
            self.sidebar_hidden = !self.sidebar_hidden;
        }
    }

    /// The reminder about to be selected is not left under a drawer.
    pub(super) fn uncover_details(&mut self) {
        if covers_details(self.window_w, !self.sidebar_hidden) {
            if self.list_edit.is_some() {
                self.list_drawer_close();
            }
            self.drawer = None;
        }
    }

    /// `content` with the drawer that is open.
    pub(super) fn with_drawer<'a>(&'a self, content: Element<'a, Message>) -> Element<'a, Message> {
        let place = drawer::place(
            self.window_w,
            needs(self.window_w, self.selected.is_some(), !self.sidebar_hidden),
        );
        drawer::with(content, self.drawer_panel(), place)
    }

    fn drawer_panel(&self) -> Option<drawer::Drawer<'_, Message>> {
        let close = fl!("close");
        if let Some(d) = self.drawer {
            return Some(match d {
                Drawer::Settings => {
                    drawer::drawer(view::settings(self), close, Message::DrawerClose)
                        .title(fl!("settings-title"))
                }
                Drawer::About => drawer::drawer(
                    widget::container(widget::about(&self.about, |url| {
                        Message::OpenUrl(url.to_string())
                    }))
                    .width(Length::Fill),
                    close,
                    Message::DrawerClose,
                ),
                Drawer::Shortcuts => drawer::drawer(view::shortcuts(), close, Message::DrawerClose)
                    .title(fl!("menu-shortcuts")),
            });
        }
        let e = self.list_edit.as_ref()?;
        let title = if e.id.is_some() {
            fl!("list-edit-title")
        } else {
            fl!("list-new-title")
        };
        Some(
            drawer::drawer(view::list_drawer(self, e), close, Message::ListDrawerClose)
                .title(title),
        )
    }
}
