//! Fixed places for parts that come and go.
//!
//! The toolkit finds the state of a widget (keyboard focus, cursor, scroll position) by the widget's position among
//! its siblings. A part that is only sometimes there would move everything after it to another position, and a field
//! would lose the keyboard while someone types in it. So a part that is not shown leaves an empty place.

use std::hash::{DefaultHasher, Hash, Hasher};

use cosmic::Element;
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use cosmic::iced::widget::keyed;
use cosmic::iced::{Event, Length, Padding, Rectangle, Size, Vector};
use cosmic::widget::{self, Column, Row, container};

/// `body` under the parts of `above`, each followed by `gap`. A part that is `None` takes no room and keeps its
/// place; pass the same number of parts every time.
pub fn under<'a, M: 'a, const N: usize>(
    above: [Option<Element<'a, M>>; N],
    gap: f32,
    body: impl Into<Element<'a, M>>,
) -> Column<'a, M, cosmic::Theme> {
    let mut col = widget::column::with_capacity(N + 1).width(Length::Fill);
    for part in above {
        // An element with a fixed size of zero would be left out of the column, and its place with it.
        col = col.push(match part {
            Some(p) => container(p).padding(Padding::ZERO.bottom(gap)).into(),
            None => Element::from(widget::space::horizontal()),
        });
    }
    col.push(body)
}

/// `cells` side by side. A cell that is `None` takes no room and keeps its place.
pub fn beside<'a, M: 'a, const N: usize>(
    cells: [Option<Element<'a, M>>; N],
) -> Row<'a, M, cosmic::Theme> {
    let mut row = widget::row::with_capacity(N).height(Length::Fill);
    for cell in cells {
        row = row.push(cell.unwrap_or_else(|| widget::space::vertical().into()));
    }
    row
}

/// `parts` under each other, `gap` apart. Each is known by its name, so the others keep their state when one of them
/// goes away. All parts must be the same kind of widget: one that takes over another's place is not checked
/// against its state, and a different kind would panic.
pub fn named<'a, M: 'a>(parts: Vec<(&str, Element<'a, M>)>, gap: f32) -> Element<'a, M> {
    keyed::Column::with_children(parts.into_iter().map(|(name, part)| {
        let mut h = DefaultHasher::new();
        name.hash(&mut h);
        (h.finish(), part)
    }))
    .spacing(gap)
    .width(Length::Fill)
    .into()
}

/// `part` while `shown`, else an empty place of exactly its size: nothing is drawn there and it takes neither
/// the pointer nor the keyboard. What stands around it stays where it is.
pub fn reserve<'a, M: 'a>(part: impl Into<Element<'a, M>>, shown: bool) -> Element<'a, M> {
    Element::new(Reserve {
        part: part.into(),
        shown,
    })
}

struct Reserve<'a, M> {
    part: Element<'a, M>,
    shown: bool,
}

/// The part's own tag and state, so it is the same widget to the toolkit whether shown or not.
impl<M> Widget<M, cosmic::Theme, cosmic::Renderer> for Reserve<'_, M> {
    fn tag(&self) -> tree::Tag {
        self.part.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.part.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.part.as_widget().children()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.part.as_widget_mut().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.part.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &cosmic::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.part.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.shown {
            self.part
                .as_widget_mut()
                .operate(tree, layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if self.shown {
            self.part.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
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
        if !self.shown {
            return mouse::Interaction::None;
        }
        self.part
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        if self.shown {
            self.part
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, cosmic::Theme, cosmic::Renderer>> {
        if !self.shown {
            return None;
        }
        self.part
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}
