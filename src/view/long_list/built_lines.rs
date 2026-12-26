//! The lines of a long list that are built, each at its place in the scrolled content.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use cosmic::iced::core::widget::{Operation, Tree, tree};
use cosmic::iced::core::{
    Clipboard, Event, Layout, Length, Point, Rectangle, Shell, Size, Vector, Widget, layout, mouse,
    overlay, renderer,
};
use cosmic::{Element, Renderer, Theme};

/// The heights the lines were laid out with, in order.
pub(super) type Measured = Rc<RefCell<Vec<f32>>>;

pub(super) struct BuiltLines<'a, Message> {
    keys: Vec<String>,
    lines: Vec<Element<'a, Message>>,
    tops: Vec<f32>,
    /// The height of the whole list.
    height: f32,
    measured: Measured,
}

/// The keys of the lines the tree's children belong to.
#[derive(Default)]
struct Keys(Vec<String>);

/// The trees of `had` in the order of `keys`, with `None` for a line that had none.
fn by_key<T>(had: Vec<(String, T)>, keys: &[String]) -> Vec<Option<T>> {
    let mut had: HashMap<String, T> = had.into_iter().collect();
    keys.iter().map(|k| had.remove(k)).collect()
}

impl<'a, Message> BuiltLines<'a, Message> {
    pub fn new(
        lines: Vec<(String, Element<'a, Message>)>,
        tops: Vec<f32>,
        height: f32,
        measured: Measured,
    ) -> Self {
        let (keys, lines) = lines.into_iter().unzip();
        BuiltLines {
            keys,
            lines,
            tops,
            height,
            measured,
        }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for BuiltLines<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Keys>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Keys::default())
    }

    /// What a line remembers, such as a press or a text being edited, goes with its key.
    fn diff(&mut self, tree: &mut Tree) {
        let keys = std::mem::replace(&mut tree.state.downcast_mut::<Keys>().0, self.keys.clone());
        let had = keys.into_iter().zip(tree.children.drain(..)).collect();
        tree.children = by_key(had, &self.keys)
            .into_iter()
            .zip(&mut self.lines)
            .map(|(tree, line)| {
                let mut tree = tree.unwrap_or_else(|| Tree::new(&*line));
                tree.diff(line);
                tree
            })
            .collect();
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let line = layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
        let nodes: Vec<layout::Node> = self
            .lines
            .iter_mut()
            .zip(&mut tree.children)
            .zip(&self.tops)
            .map(|((l, tree), top)| {
                l.as_widget_mut()
                    .layout(tree, renderer, &line)
                    .move_to(Point::new(0.0, *top))
            })
            .collect();
        *self.measured.borrow_mut() = nodes.iter().map(|n| n.size().height).collect();
        layout::Node::with_children(Size::new(width, self.height), nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for ((l, tree), at) in self
                .lines
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                let at = at.with_virtual_offset(layout.virtual_offset());
                l.as_widget_mut().operate(tree, at, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((l, tree), at) in self
            .lines
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            let at = at.with_virtual_offset(layout.virtual_offset());
            l.as_widget_mut().update(
                tree, event, at, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.lines
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((l, tree), at)| {
                let at = at.with_virtual_offset(layout.virtual_offset());
                l.as_widget()
                    .mouse_interaction(tree, at, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((l, tree), at) in self.lines.iter().zip(&tree.children).zip(layout.children()) {
            if at.bounds().intersects(viewport) {
                let at = at.with_virtual_offset(layout.virtual_offset());
                l.as_widget()
                    .draw(tree, renderer, theme, style, at, cursor, viewport);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(
            &mut self.lines,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_keeps_its_state_when_lines_come_before_it() {
        let keys = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
        let had = keys("abc").into_iter().zip([1, 2, 3]).collect();
        assert_eq!(
            by_key(had, &keys("xcya")),
            [None, Some(3), None, Some(1)],
            "in the new order"
        );
    }
}
