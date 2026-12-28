//! Controls the toolkit leaves out of the Tab order, and the look shared by the text areas.

use cosmic::iced::core::keyboard::{Event as KeyEvent, Key, key::Named};
use cosmic::iced::core::widget::operation::Focusable;
use cosmic::iced::core::widget::{Id, Operation, Tree, tree};
use cosmic::iced::core::{
    Border, Clipboard, Color, Event, Layout, Length, Rectangle, Shell, Size, Widget, layout, mouse,
    renderer,
};
use cosmic::{Element, theme, widget};

/// The row the arrow keys move to from `selected`, among `count`. `None` at an end.
fn stepped(selected: usize, count: usize, forward: bool) -> Option<usize> {
    let next = if forward {
        selected + 1
    } else {
        selected.checked_sub(1)?
    };
    (next < count).then_some(next)
}

/// A dropdown of `names` that Tab reaches; the arrow keys then choose the row before or after.
pub fn keyed_dropdown<'a, Message: Clone + 'static>(
    id: &'static str,
    names: Vec<String>,
    selected: Option<usize>,
    on_pick: impl Fn(usize) -> Message + Send + Sync + Clone + 'static,
) -> Element<'a, Message> {
    keyed_dropdown_wide(id, names, selected, on_pick, cosmic::iced::Length::Shrink)
}

/// [`keyed_dropdown`] of a width of its own. The menu opens at the button's left edge and is as wide as its
/// longest entry, so beside the window's edge a wider button keeps long entries in view.
pub fn keyed_dropdown_wide<'a, Message: Clone + 'static>(
    id: &'static str,
    names: Vec<String>,
    selected: Option<usize>,
    on_pick: impl Fn(usize) -> Message + Send + Sync + Clone + 'static,
    width: cosmic::iced::Length,
) -> Element<'a, Message> {
    let count = names.len();
    let pick = on_pick.clone();
    Element::new(Keyed {
        id: Id::new(id),
        selected,
        count,
        on_pick: Box::new(pick),
        content: widget::dropdown(names, selected, on_pick)
            .width(width)
            .into(),
    })
}

struct Keyed<'a, Message> {
    id: Id,
    selected: Option<usize>,
    count: usize,
    on_pick: Box<dyn Fn(usize) -> Message + 'a>,
    content: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    focused: bool,
    /// The dropdown's menu is up.
    open: bool,
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

impl<Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for Keyed<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &cosmic::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        operation.focusable(Some(&self.id), layout.bounds(), state);
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                state.focused = false;
            }
            Event::Keyboard(KeyEvent::KeyPressed { key, .. }) if state.focused || state.open => {
                // With the menu up, Enter closes it as Escape does; its choice is already made. Without it,
                // Enter and Space are not for the list behind.
                if matches!(key, Key::Named(Named::Enter))
                    || matches!(key, Key::Character(c) if c == " ")
                {
                    if state.open {
                        let mut close = event.clone();
                        if let Event::Keyboard(KeyEvent::KeyPressed { key, .. }) = &mut close {
                            *key = Key::Named(Named::Escape);
                        }
                        self.content.as_widget_mut().update(
                            &mut tree.children[0],
                            &close,
                            layout,
                            cursor,
                            renderer,
                            clipboard,
                            shell,
                            viewport,
                        );
                    }
                    shell.capture_event();
                    return;
                }
                let forward = match key {
                    Key::Named(Named::ArrowDown | Named::ArrowRight) => Some(true),
                    Key::Named(Named::ArrowUp | Named::ArrowLeft) => Some(false),
                    _ => None,
                };
                if let Some(forward) = forward {
                    if let Some(next) = stepped(self.selected.unwrap_or(0), self.count, forward) {
                        shell.publish((self.on_pick)(next));
                    }
                    shell.capture_event();
                    return;
                }
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<State>().focused {
            let c = theme.cosmic();
            cosmic::iced::core::Renderer::fill_quad(
                renderer,
                renderer::Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        radius: c.corner_radii.radius_xl.into(),
                        width: 2.0,
                        color: c.accent.base.into(),
                    },
                    ..renderer::Quad::default()
                },
                Color::TRANSPARENT,
            );
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: cosmic::iced::Vector,
    ) -> Option<cosmic::iced::core::overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>>
    {
        let menu = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        tree.state.downcast_mut::<State>().open = menu.is_some();
        menu
    }
}

/// Takes `content` out of the Tab order while `skip`.
pub fn skip_tab<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    skip: bool,
) -> Element<'a, Message> {
    Element::new(Stop {
        role: Role::Skip(skip),
        content: content.into(),
    })
}

/// One Tab stop named `id` for all of `content`, ringed while it has the keyboard. What `content` itself lets
/// Tab reach stays reachable after it.
pub fn tab_stop<'a, Message: 'a>(
    id: &'static str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Stop {
        role: Role::Own(Id::new(id)),
        content: content.into(),
    })
}

enum Role {
    Skip(bool),
    Own(Id),
}

struct Stop<'a, Message> {
    role: Role,
    content: Element<'a, Message>,
}

impl<Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for Stop<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &cosmic::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation,
    ) {
        match &self.role {
            Role::Skip(true) => return,
            Role::Skip(false) => {}
            Role::Own(id) => {
                let state = tree.state.downcast_mut::<State>();
                operation.focusable(Some(id), layout.bounds(), state);
            }
        }
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) {
            tree.state.downcast_mut::<State>().focused = false;
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<State>().focused {
            let c = theme.cosmic();
            cosmic::iced::core::Renderer::fill_quad(
                renderer,
                renderer::Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        radius: c.corner_radii.radius_s.into(),
                        width: 2.0,
                        color: c.accent.base.into(),
                    },
                    ..renderer::Quad::default()
                },
                Color::TRANSPARENT,
            );
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: cosmic::iced::Vector,
    ) -> Option<cosmic::iced::core::overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>>
    {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// The single-line field's look with a red outline, for text that cannot be read.
pub fn unreadable_field() -> theme::TextInput {
    use cosmic::widget::text_input::{Appearance, StyleSheet};
    fn red(t: &cosmic::Theme, mut a: Appearance) -> Appearance {
        a.border_color = t.cosmic().destructive_color().into();
        a
    }
    let field = || theme::TextInput::Default;
    theme::TextInput::Custom {
        active: Box::new(move |t| red(t, t.active(&field()))),
        error: Box::new(move |t| red(t, t.error(&field()))),
        hovered: Box::new(move |t| red(t, t.hovered(&field()))),
        focused: Box::new(move |t| red(t, t.focused(&field()))),
        disabled: Box::new(move |t| red(t, t.disabled(&field()))),
    }
}

/// A text area that looks like the single-line fields: the same ground and outline.
pub fn field_editor(
    t: &cosmic::Theme,
    status: cosmic::iced::widget::text_editor::Status,
) -> cosmic::iced::widget::text_editor::Style {
    use cosmic::iced::widget::text_editor::Status;
    use cosmic::widget::text_input::StyleSheet;
    let field = theme::TextInput::Default;
    let look = match status {
        Status::Focused { .. } => t.focused(&field),
        Status::Hovered => t.hovered(&field),
        _ => t.active(&field),
    };
    let c = t.cosmic();
    cosmic::iced::widget::text_editor::Style {
        background: look.background,
        border: Border {
            radius: look.border_radius,
            width: look.border_width,
            color: look.border_color,
        },
        placeholder: look.placeholder_color,
        value: c.palette.neutral_9.into(),
        selection: c.accent.base.into(),
    }
}
