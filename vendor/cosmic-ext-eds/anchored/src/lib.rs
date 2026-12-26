// Adapted from libcosmic's popover (Copyright 2022 System76 <info@system76.com>, MPL-2.0).

//! A container that shows a card next to it, on the side where it fits: below, above, or beside,
//! never over the container and never outside the window (see [`place`]).

pub mod place;

use cosmic::iced::core::event::Event;
use cosmic::iced::core::widget::{Operation, Tree};
use cosmic::iced::core::{
    Clipboard, Element, Layout, Length, Point, Rectangle, Shell, Size, Vector, Widget, layout,
    mouse, overlay, renderer, touch,
};
use cosmic::iced::widget;

/// Space kept from the window's edges.
const MARGIN: f32 = 8.0;
/// Space between the container and its card.
const GAP: f32 = 4.0;

pub fn anchored<'a, Message, Renderer>(
    content: impl Into<Element<'a, Message, cosmic::Theme, Renderer>>,
) -> Anchored<'a, Message, Renderer> {
    Anchored::new(content)
}

/// A container which displays overlays when a popup widget is assigned.
#[must_use]
pub struct Anchored<'a, Message, Renderer> {
    id: widget::Id,
    content: Element<'a, Message, cosmic::Theme, Renderer>,
    modal: bool,
    popup: Option<Element<'a, Message, cosmic::Theme, Renderer>>,
    on_close: Option<Message>,
}

impl<'a, Message, Renderer> Anchored<'a, Message, Renderer> {
    pub fn new(content: impl Into<Element<'a, Message, cosmic::Theme, Renderer>>) -> Self {
        Self {
            id: widget::Id::unique(),
            content: content.into(),
            modal: false,
            popup: None,
            on_close: None,
        }
    }

    /// Set the Id
    #[inline]
    pub fn id(mut self, id: widget::Id) -> Self {
        self.id = id;
        self
    }

    /// A modal popup intercepts user inputs while a popup is active.
    #[inline]
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// Emitted when the popup is closed.
    #[inline]
    pub fn on_close(mut self, on_close: Message) -> Self {
        self.on_close = Some(on_close);
        self
    }

    #[inline]
    pub fn popup(
        mut self,
        popup: impl Into<Element<'a, Message, cosmic::Theme, Renderer>>,
    ) -> Self {
        self.popup = Some(popup.into());
        self
    }
}

impl<Message: Clone, Renderer> Widget<Message, cosmic::Theme, Renderer>
    for Anchored<'_, Message, Renderer>
where
    Renderer: cosmic::iced::core::Renderer,
{
    fn id(&self) -> Option<widget::Id> {
        Some(self.id.clone())
    }

    fn set_id(&mut self, id: widget::Id) {
        self.id = id;
    }

    fn children(&self) -> Vec<Tree> {
        if let Some(popup) = &self.popup {
            vec![Tree::new(&self.content), Tree::new(popup)]
        } else {
            vec![Tree::new(&self.content)]
        }
    }

    fn diff(&mut self, tree: &mut Tree) {
        if let Some(popup) = &mut self.popup {
            tree.diff_children(&mut [&mut self.content, popup]);
        } else {
            tree.diff_children(&mut [&mut self.content]);
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let tree = &mut tree.children[0];
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        // Skip operating on background content, prevents Tab from escaping
        if self.modal && self.popup.is_some() {
            return;
        }
        self.content
            .as_widget_mut()
            .operate(content_tree_mut(tree), layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor_position: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if self.popup.is_some() {
            if self.modal {
                if matches!(event, Event::Mouse(_) | Event::Touch(_)) {
                    shell.capture_event();
                    return;
                }
            } else if let Some(on_close) = self.on_close.as_ref()
                && matches!(
                    event,
                    Event::Mouse(mouse::Event::ButtonPressed(_))
                        | Event::Touch(touch::Event::FingerPressed { .. })
                )
                && !cursor_position.is_over(layout.bounds())
            {
                shell.publish(on_close.clone());
            }
        }

        // Hide cursor from background content when modal popup is active
        let cursor = if self.modal && self.popup.is_some() {
            mouse::Cursor::Unavailable
        } else {
            cursor_position
        };
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor_position: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.modal && self.popup.is_some() && cursor_position.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(
            content_tree(tree),
            layout,
            cursor_position,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &cosmic::Theme,
        renderer_style: &renderer::Style,
        layout: Layout<'_>,
        cursor_position: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        // Hide cursor from background content when a modal popup is active
        let cursor = if self.modal && self.popup.is_some() {
            mouse::Cursor::Unavailable
        } else {
            cursor_position
        };
        self.content.as_widget().draw(
            content_tree(tree),
            renderer,
            theme,
            renderer_style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, Renderer>> {
        if let Some(popup) = &mut self.popup {
            let bounds = layout.bounds();
            let anchor = Rectangle {
                x: bounds.x + translation.x,
                y: bounds.y + translation.y,
                width: bounds.width,
                height: bounds.height,
            };
            Some(overlay::Element::new(Box::new(Overlay {
                tree: &mut tree.children[1],
                content: popup,
                anchor,
                modal: self.modal,
                on_close: self.on_close.clone(),
            })))
        } else {
            self.content.as_widget_mut().overlay(
                &mut tree.children[0],
                layout,
                renderer,
                viewport,
                translation,
            )
        }
    }

    fn drag_destinations(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        dnd_rectangles: &mut cosmic::iced::core::clipboard::DndDestinationRectangles,
    ) {
        self.content.as_widget().drag_destinations(
            content_tree(tree),
            layout,
            renderer,
            dnd_rectangles,
        );
    }
}

impl<'a, Message, Renderer> From<Anchored<'a, Message, Renderer>>
    for Element<'a, Message, cosmic::Theme, Renderer>
where
    Message: 'static + Clone,
    Renderer: cosmic::iced::core::Renderer + 'static,
{
    fn from(popover: Anchored<'a, Message, Renderer>) -> Self {
        Self::new(popover)
    }
}

pub struct Overlay<'a, 'b, Message, Renderer> {
    tree: &'a mut Tree,
    content: &'a mut Element<'b, Message, cosmic::Theme, Renderer>,
    anchor: Rectangle,
    modal: bool,
    on_close: Option<Message>,
}

impl<Message, Renderer> overlay::Overlay<Message, cosmic::Theme, Renderer>
    for Overlay<'_, '_, Message, Renderer>
where
    Message: Clone,
    Renderer: cosmic::iced::core::Renderer,
{
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let measure = |this: &mut Self, max_height: f32| {
            let limits = layout::Limits::new(
                Size::UNIT,
                Size::new(bounds.width - 2.0 * MARGIN, max_height),
            );
            this.content
                .as_widget_mut()
                .layout(this.tree, renderer, &limits)
        };
        let node = measure(self, bounds.height - 2.0 * MARGIN);
        let size = node.size();
        let a = self.anchor;
        let p = place::card(
            place::Rect::new(a.x, a.y, a.width, a.height),
            (size.width, size.height),
            (bounds.width, bounds.height),
            MARGIN,
            GAP,
        );
        let node = if p.height < size.height {
            measure(self, p.height)
        } else {
            node
        };
        node.move_to(Point::new(p.x.round(), p.y.round()))
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation<()>,
    ) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor_position: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        if self.modal
            && matches!(event, Event::Mouse(_) | Event::Touch(_))
            && !cursor_position.is_over(layout.bounds())
        {
            // A press outside the card closes it and goes no further. Other events are still
            // forwarded so an interaction started inside it (such as a selection drag) receives
            // its release once the cursor leaves the bounds.
            let is_press = matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(_))
                    | Event::Touch(touch::Event::FingerPressed { .. })
            );
            if is_press && let Some(close) = &self.on_close {
                shell.publish(close.clone());
            }
            if !is_press {
                self.content.as_widget_mut().update(
                    self.tree,
                    event,
                    layout,
                    cursor_position,
                    renderer,
                    clipboard,
                    shell,
                    &layout.bounds(),
                );
            }
            shell.capture_event();
            return;
        }

        self.content.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor_position,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        )
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor_position: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.modal && !cursor_position.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }

        self.content.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor_position,
            &layout.bounds(),
            renderer,
        )
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor_position: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        self.content.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor_position,
            &bounds,
        );
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'c, Message, cosmic::Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            self.tree,
            layout,
            renderer,
            &layout.bounds(),
            Default::default(),
        )
    }
}

/// The first child in [`Anchored::children`] is always the wrapped content.
fn content_tree(tree: &Tree) -> &Tree {
    &tree.children[0]
}

/// The first child in [`Anchored::children`] is always the wrapped content.
fn content_tree_mut(tree: &mut Tree) -> &mut Tree {
    &mut tree.children[0]
}
