//! Hands a reminder that is dragged out of the window to the program it is dropped on.

use cosmic::iced::clipboard::dnd::DndAction;
use cosmic::iced::core::clipboard::{DndSource, IconSurface, start_dnd};
use cosmic::iced::core::widget::{Operation, Tree, tree};
use cosmic::iced::core::{
    Clipboard, Event, Layout, Length, Rectangle, Shell, Size, Vector, Widget, layout, mouse,
    renderer,
};
use cosmic::iced::window;
use cosmic::widget::{container, row, text};
use cosmic::{Element, theme};

use crate::app::Message;
use crate::scrap::Copied;

/// The width of what hangs on the pointer.
const WIDTH: f32 = 240.0;

/// What is dragged: its title, what another program gets, and the window it leaves.
pub struct Load {
    pub title: String,
    pub content: Copied,
    pub window: window::Id,
}

/// `content`, and `load` while a reminder is dragged in it. The drag becomes one between programs where the pointer
/// leaves the window, and `Message::DragOut` says so.
pub fn drag_out<'a>(
    content: impl Into<Element<'a, Message>>,
    load: Option<Load>,
) -> Element<'a, Message> {
    Element::new(DragOut {
        load,
        content: content.into(),
    })
}

struct DragOut<'a> {
    load: Option<Load>,
    content: Element<'a, Message>,
}

fn on_the_pointer(title: String) -> Element<'static, ()> {
    let label = super::one_line(text::body(title));
    // A row keeps no state, which the state given with the icon has to match.
    row![
        container(label)
            .padding(theme::spacing().space_xs)
            .width(Length::Fixed(WIDTH))
            .class(cosmic::style::Container::Tooltip)
    ]
    .into()
}

impl Widget<Message, cosmic::Theme, cosmic::Renderer> for DragOut<'_> {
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
        let left = matches!(event, Event::Mouse(mouse::Event::CursorMoved { position })
            if !viewport.contains(*position));
        let load = if left { self.load.take() } else { None };
        // The window hears nothing of the release once another program may get the reminder: the pressed row is let
        // go here, with the pointer nowhere, so that it does not count as a click.
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let (event, cursor) = match load {
            Some(_) => (&release, mouse::Cursor::Unavailable),
            None => (event, cursor),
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
        );
        if let Some(load) = load {
            shell.publish(Message::DragOut);
            start_dnd(
                clipboard,
                false,
                Some(DndSource::Surface(load.window)),
                Some(IconSurface::new(
                    on_the_pointer(load.title),
                    tree::State::None,
                    Vector::new(12.0, 8.0),
                )),
                Box::new(load.content),
                DndAction::Copy,
            );
        }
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
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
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
