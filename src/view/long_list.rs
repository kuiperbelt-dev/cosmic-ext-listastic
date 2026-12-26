//! A scrolled list that builds only the lines near the view, so a list of any length costs what a short one does.
//!
//! Lines differ in height, and a line's height is known once it has been laid out. Until then it is taken to be as
//! tall as the last line of the same shape. When a line above the view turns out taller or shorter, or reminders
//! arrive above it, the list scrolls by the difference, so what is being looked at stays where it is.
//!
//! A line chosen or moved by a key is scrolled into view, by no more than it takes.

use std::collections::HashMap;
use std::ops::Range;

use cosmic::iced::core::widget::operation::{Operation, Scrollable, scrollable::AbsoluteOffset};
use cosmic::iced::core::widget::{Id, Tree, tree};
use cosmic::iced::core::{
    Clipboard, Event, Layout, Length, Padding, Rectangle, Shell, Size, Vector, Widget, layout,
    mouse, overlay, renderer,
};
use cosmic::widget::{self, container};
use cosmic::{Element, Renderer, Theme};

mod built_lines;

use built_lines::{BuiltLines, Measured};

/// The height of a line before any of its shape has been laid out.
const GUESS: f32 = 48.0;
/// Lines this far above and below the view are built too, so a turn of the wheel shows them at once.
const MARGIN: f32 = 400.0;
/// The most times one layout is done over because lines were not as tall as taken.
const PASSES: usize = 4;
/// How much of the line beyond shows when the list scrolls to a line.
const PEEK: f32 = 24.0;

/// One line: a reminder, a heading, or what an empty section says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Unlike every other line's.
    pub key: String,
    /// The parts it has. Lines of one shape are as tall as each other, unless a text wraps.
    pub shape: u32,
    /// The pointer resting on it holds the list in place when reminders arrive.
    pub holds: bool,
}

/// The heights the lines had when last laid out, at one width.
#[derive(Default)]
struct Heights {
    width: f32,
    lines: HashMap<String, (u32, f32)>,
    shapes: HashMap<u32, f32>,
}

impl Heights {
    fn at_width(&mut self, width: f32) {
        if self.width != width {
            *self = Heights {
                width,
                ..Heights::default()
            };
        }
    }

    fn of(&self, line: &Line) -> f32 {
        match self.lines.get(&line.key) {
            Some((shape, h)) if *shape == line.shape => *h,
            _ => self.shapes.get(&line.shape).copied().unwrap_or(GUESS),
        }
    }

    /// Takes the height a line was laid out with. Returns whether it was taken to be another.
    fn learn(&mut self, line: &Line, height: f32) -> bool {
        let wrong = (self.of(line) - height).abs() > 0.01;
        self.lines.insert(line.key.clone(), (line.shape, height));
        self.shapes.insert(line.shape, height);
        wrong
    }

    /// Where each line begins, and after them where the last ends.
    fn tops(&self, lines: &[Line], first: f32) -> Vec<f32> {
        let mut y = first;
        let mut tops = Vec::with_capacity(lines.len() + 1);
        tops.push(y);
        for l in lines {
            y += self.of(l);
            tops.push(y);
        }
        tops
    }
}

/// The lines that show between `from` and `to`.
fn between(tops: &[f32], from: f32, to: f32) -> Range<usize> {
    let count = tops.len() - 1;
    let first = tops[1..].partition_point(|end| *end <= from);
    let last = tops[..count].partition_point(|top| *top < to);
    first..last.max(first)
}

/// The lines the list may be held by, best first: the one under the pointer, then those in view of a list that is
/// scrolled. At its top a list shows what arrives there.
fn holders(
    lines: &[Line],
    tops: &[f32],
    offset: f32,
    height: f32,
    pointer: Option<f32>,
) -> Vec<usize> {
    let pointed = pointer.and_then(|y| between(tops, y + offset, y + offset + 0.5).next());
    let in_view = if offset > 0.0 {
        between(tops, offset, offset + height)
    } else {
        0..0
    };
    pointed
        .into_iter()
        .chain(in_view)
        .filter(|&i| lines[i].holds)
        .collect()
}

/// How far the first of `held` that is still among `lines` is from where it was.
fn moved(held: &[(String, f32)], lines: &[Line], tops: &[f32]) -> f32 {
    held.iter()
        .find_map(|(key, top)| {
            let i = lines.iter().position(|l| l.key == *key)?;
            Some(tops[i] - top)
        })
        .unwrap_or(0.0)
}

/// The offset nearest to `offset` at which line `at` shows whole, with a little of the line beyond it and, below a
/// heading, the heading. `offset` itself when the line already shows whole.
fn showing(lines: &[Line], tops: &[f32], at: usize, offset: f32, height: f32) -> f32 {
    let (top, bottom) = (tops[at], tops[at + 1]);
    if top >= offset && bottom <= offset + height {
        return offset;
    }
    if top < offset {
        let headed = at > 0 && !lines[at - 1].holds;
        let above = if headed { tops[at - 1] } else { top };
        (above - PEEK).max(bottom - height).min(top)
    } else {
        (bottom + PEEK - height).min(top)
    }
}

/// What is remembered between frames.
#[derive(Default)]
struct State {
    heights: Heights,
    lines: Vec<Line>,
    tops: Vec<f32>,
    /// The lines that are built, in order.
    built: Vec<usize>,
    offset: f32,
    height: f32,
    /// The pointer's distance below the top of the view.
    pointer: Option<f32>,
    view: String,
    news: u64,
    shows: u64,
}

impl State {
    /// Whether every line in view is built.
    fn covers(&self) -> bool {
        self.tops.is_empty()
            || between(&self.tops, self.offset, self.offset + self.height)
                .all(|i| self.built.binary_search(&i).is_ok())
    }

    fn held(&self, pointer: Option<f32>) -> Vec<(String, f32)> {
        if self.tops.is_empty() {
            return Vec::new();
        }
        holders(&self.lines, &self.tops, self.offset, self.height, pointer)
            .into_iter()
            .map(|i| (self.lines[i].key.clone(), self.tops[i]))
            .collect()
    }
}

pub struct LongList<'a, Message> {
    lines: Vec<Line>,
    build: Box<dyn Fn(usize) -> Element<'a, Message> + 'a>,
    padding: Padding,
    /// Which list this is; the lines of another one are not followed.
    view: String,
    /// Changes when reminders arrive that were not changed in this window.
    news: u64,
    /// A line that is built wherever it is: the one being edited.
    keep: Option<String>,
    /// The line to scroll to when `shows` changes.
    show: Option<String>,
    shows: u64,
    content: Element<'a, Message>,
}

impl<'a, Message: 'static> LongList<'a, Message> {
    pub fn new(
        lines: Vec<Line>,
        build: impl Fn(usize) -> Element<'a, Message> + 'a,
        padding: impl Into<Padding>,
    ) -> Self {
        LongList {
            lines,
            build: Box::new(build),
            padding: padding.into(),
            view: String::new(),
            news: 0,
            keep: None,
            show: None,
            shows: 0,
            content: widget::space::vertical().into(),
        }
    }

    pub fn view(mut self, view: String, news: u64) -> Self {
        self.view = view;
        self.news = news;
        self
    }

    pub fn keep(mut self, key: Option<String>) -> Self {
        self.keep = key;
        self
    }

    /// Scrolls to the line `key` each time `count` changes, unless it already shows whole.
    pub fn show(mut self, key: Option<String>, count: u64) -> Self {
        self.show = key;
        self.shows = count;
        self
    }

    /// The lines to build with the view at `offset`.
    fn wanted(&self, tops: &[f32], offset: f32, height: f32) -> Vec<usize> {
        let near = between(tops, offset - MARGIN, offset + height + MARGIN);
        let kept = self
            .keep
            .as_ref()
            .and_then(|k| self.lines.iter().position(|l| l.key == *k));
        let mut v: Vec<usize> = near.clone().collect();
        if let Some(k) = kept.filter(|k| !near.contains(k)) {
            v.insert(if k < near.start { 0 } else { v.len() }, k);
        }
        v
    }

    /// The scrolled content: the `built` lines, each at its top.
    fn scrolled(&self, tops: &[f32], built: &[usize], heights: Measured) -> Element<'a, Message> {
        let lines = built
            .iter()
            .map(|&i| (self.lines[i].key.clone(), (self.build)(i)))
            .collect();
        let lines = BuiltLines::new(
            lines,
            built.iter().map(|&i| tops[i]).collect(),
            tops[self.lines.len()] + self.padding.bottom,
            heights,
        );
        let padding = Padding {
            top: 0.0,
            bottom: 0.0,
            ..self.padding
        };
        widget::scrollable(container(Element::new(lines)).padding(padding))
            .height(Length::Fill)
            .into()
    }
}

/// Reads how far a scrollable is scrolled, or scrolls it to `to`.
struct Offset {
    to: Option<f32>,
    now: f32,
}

impl Operation for Offset {
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        self.now = translation.y;
        if let Some(y) = self.to {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(y),
            });
        }
    }
}

impl<Message: 'static> LongList<'_, Message> {
    fn offset(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        to: Option<f32>,
    ) -> f32 {
        let mut op = Offset { to, now: 0.0 };
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut op);
        op.now
    }
}

impl<Message: 'static> Widget<Message, Theme, Renderer> for LongList<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, _tree: &mut Tree) {
        // The lines are known only at layout, which is where they are compared.
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.max();
        let mut state = std::mem::take(tree.state.downcast_mut::<State>());
        let was = state.offset;
        let same = state.view == self.view;
        let show = self
            .show
            .as_ref()
            .filter(|_| same && state.shows != self.shows)
            .and_then(|key| self.lines.iter().position(|l| l.key == *key));
        // Where the offset is counted from, and the lines that are to stay where they were at that offset.
        let mut from = was;
        let mut held = if let Some(at) = show {
            // The line to show may itself have moved, so the others tell where the view was.
            let mut others = state.held(None);
            others.retain(|(key, _)| *key != self.lines[at].key);
            others
        } else if same && state.news != self.news {
            state.held(state.pointer)
        } else {
            Vec::new()
        };
        state.height = size.height;
        state.heights.at_width(size.width);
        if !same {
            state.heights.lines.clear();
        }
        state.lines.clone_from(&self.lines);
        let mut pass = 0;
        let node = loop {
            pass += 1;
            let tops = state.heights.tops(&self.lines, self.padding.top);
            let end = tops[self.lines.len()] + self.padding.bottom;
            let mut offset = from + moved(&held, &self.lines, &tops);
            if let Some(at) = show {
                offset = showing(&self.lines, &tops, at, offset, size.height);
            }
            state.offset = offset.clamp(0.0, (end - size.height).max(0.0));
            state.built = self.wanted(&tops, state.offset, size.height);
            state.tops = tops;
            let heights = Measured::default();
            self.content = self.scrolled(&state.tops, &state.built, heights.clone());
            tree.diff_children(std::slice::from_mut(&mut self.content));
            let node = self
                .content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits);
            let mut wrong = false;
            for (&i, h) in state.built.iter().zip(heights.borrow().iter()) {
                wrong |= state.heights.learn(&self.lines[i], *h);
            }
            if !wrong || pass == PASSES {
                break node;
            }
            // Done over with the heights just learned, which must not move what is in view.
            if held.is_empty() && show.is_none() {
                from = state.offset;
                held = state.held(None);
            }
        };
        if state.offset != was {
            self.offset(tree, Layout::new(&node), renderer, Some(state.offset));
        }
        state.view.clone_from(&self.view);
        state.news = self.news;
        state.shows = self.shows;
        *tree.state.downcast_mut::<State>() = state;
        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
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
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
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
        let offset = self.offset(tree, layout, renderer, None);
        let state = tree.state.downcast_mut::<State>();
        state.offset = offset;
        state.pointer = cursor.position_in(layout.bounds()).map(|p| p.y);
        if !state.covers() {
            shell.invalidate_layout();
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
        renderer: &mut Renderer,
        theme: &Theme,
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
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'static> From<LongList<'a, Message>> for Element<'a, Message> {
    fn from(l: LongList<'a, Message>) -> Self {
        Element::new(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(key: &str) -> Line {
        Line {
            key: key.into(),
            shape: 1,
            holds: true,
        }
    }

    fn lines(keys: &str) -> Vec<Line> {
        keys.chars().map(|c| line(&c.to_string())).collect()
    }

    #[test]
    fn the_lines_in_view_are_those_any_part_of_which_shows() {
        // Lines 10..30, 30..60, 60..100.
        let tops = [10.0, 30.0, 60.0, 100.0];
        assert_eq!(between(&tops, 0.0, 30.0), 0..1);
        assert_eq!(between(&tops, 0.0, 30.5), 0..2);
        assert_eq!(between(&tops, 30.0, 60.0), 1..2);
        assert_eq!(between(&tops, 29.0, 61.0), 0..3);
        assert!(between(&tops, 100.0, 200.0).is_empty());
        assert!(between(&[10.0], 0.0, 100.0).is_empty(), "no lines");
    }

    #[test]
    fn a_line_not_laid_out_yet_is_as_tall_as_the_last_of_its_shape() {
        let mut h = Heights::default();
        h.at_width(400.0);
        assert!(h.learn(&line("a"), 55.0));
        assert!(!h.learn(&line("a"), 55.0));
        assert!(!h.learn(&line("b"), 55.0), "as taken");
        assert!(h.learn(&line("c"), 70.0), "its text wrapped");
        let bare = Line {
            shape: 2,
            ..line("d")
        };
        assert!(h.learn(&bare, 30.0));
        assert_eq!(
            h.tops(&[line("a"), line("c"), bare, line("e")], 5.0),
            [5.0, 60.0, 130.0, 160.0, 230.0]
        );
        // A line that gained a part is no longer as tall as it was.
        let grown = Line {
            shape: 2,
            ..line("a")
        };
        assert_eq!(h.of(&grown), 30.0);
        h.at_width(300.0);
        assert_eq!(h.of(&line("a")), GUESS, "texts wrap elsewhere");
    }

    #[test]
    fn the_line_under_the_pointer_holds_the_list_then_the_first_in_view_when_scrolled() {
        let (l, tops) = (lines("abcd"), [0.0, 50.0, 100.0, 150.0, 200.0]);
        assert_eq!(holders(&l, &tops, 0.0, 100.0, Some(60.0)), [1]);
        assert!(holders(&l, &tops, 0.0, 100.0, None).is_empty());
        assert!(holders(&l, &tops, 0.0, 300.0, Some(250.0)).is_empty());
        assert_eq!(holders(&l, &tops, 60.0, 100.0, None), [1, 2, 3]);
        assert_eq!(holders(&l, &tops, 60.0, 100.0, Some(50.0)), [2, 1, 2, 3]);
    }

    #[test]
    fn a_held_line_is_followed_and_one_that_is_gone_leaves_it_to_the_next() {
        let held = [("b".to_string(), 50.0), ("c".to_string(), 100.0)];
        let tops: Vec<f32> = (0..6).map(|n| n as f32 * 50.0).collect();
        assert_eq!(moved(&held, &lines("axybc"), &tops), 100.0);
        assert_eq!(moved(&held, &lines("cxyzw"), &tops), -100.0);
        assert_eq!(moved(&held, &lines("vwxyz"), &tops), 0.0);
    }

    /// Lines `keys` of 50 each, a capital being a heading, in a view of 200.
    fn shown(keys: &str, at: usize, offset: f32) -> f32 {
        let mut all = lines(keys);
        for l in &mut all {
            l.holds = l.key.chars().all(char::is_lowercase);
        }
        let tops: Vec<f32> = (0..=all.len()).map(|n| n as f32 * 50.0).collect();
        showing(&all, &tops, at, offset, 200.0)
    }

    #[test]
    fn a_line_that_shows_whole_does_not_scroll_the_list() {
        for (at, offset) in [(2, 100.0), (3, 100.0), (5, 100.0), (2, 73.0)] {
            assert_eq!(shown("abcdefgh", at, offset), offset, "line {at}");
        }
    }

    #[test]
    fn a_line_out_of_view_is_scrolled_to_by_no_more_than_shows_some_of_the_next() {
        // Line 5 is 250..300, and 24 of the one below it are to show.
        assert_eq!(shown("abcdefgh", 5, 99.0), 124.0, "cut off below");
        assert_eq!(shown("abcdefgh", 5, 0.0), 124.0, "wholly below");
        // Line 2 is 100..150.
        assert_eq!(shown("abcdefgh", 2, 101.0), 76.0, "cut off above");
        assert_eq!(shown("abcdefgh", 2, 200.0), 76.0, "wholly above");
    }

    #[test]
    fn the_first_line_of_a_section_shows_with_its_heading_when_scrolled_up_to() {
        assert_eq!(shown("abcDefgh", 4, 210.0), 126.0);
        assert_eq!(shown("abcDefgh", 5, 260.0), 226.0, "the second alone");
        assert_eq!(shown("abcdeDgh", 6, 0.0), 174.0, "scrolled down to");
    }

    #[test]
    fn a_line_taller_than_the_view_shows_from_its_top() {
        let (l, tops) = (lines("abc"), [0.0, 50.0, 350.0, 400.0]);
        assert_eq!(showing(&l, &tops, 1, 0.0, 200.0), 50.0);
        assert_eq!(showing(&l, &tops, 1, 380.0, 200.0), 50.0);
    }

    #[test]
    fn scrolling_through_builds_every_line_in_turn_and_never_more_than_are_near() {
        let all: Vec<Line> = (0..1400).map(|n| line(&n.to_string())).collect();
        let heights = Heights::default();
        let tops = heights.tops(&all, 0.0);
        let list = LongList::<()>::new(all, |_| unreachable!("nothing is laid out"), Padding::ZERO)
            .keep(Some("700".into()));
        let mut seen = vec![false; 1400];
        // 1,400 lines of 48, a view of 480 at a time.
        for page in 0..140 {
            let offset = page as f32 * 480.0;
            let built = list.wanted(&tops, offset, 480.0);
            assert!(built.is_sorted_by(|a, b| a < b), "each once, in order");
            assert!(built.contains(&700), "the line being edited stays");
            // Ten in view, and at most 9 above, 9 below and the one kept.
            assert!(built.len() <= 29, "{} at page {page}", built.len());
            assert!((0..10).all(|n| built.contains(&(page * 10 + n))));
            built.iter().for_each(|&i| seen[i] = true);
        }
        assert!(seen.iter().all(|s| *s));
    }
}
