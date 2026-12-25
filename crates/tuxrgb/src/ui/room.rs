//! Little room (4.7.3): what the pages do in a small window, or in a
//! language with longer words, so that no text is cut or squeezed. (Every
//! page is checked, in every language: `app::fits`.)

use crate::app::Message;
use crate::theme::tokens::space;
use iced::advanced::layout::{Limits, Node};
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, mouse, overlay, renderer};
use iced::font::Weight;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use std::cell::RefCell;
use std::collections::HashMap;

/// Widths kept by [`width_of`], for each size and weight.
type Widths = HashMap<(u32, Weight), HashMap<String, f32>>;

/// Width of `content` on one line in the interface's font, px. Measured
/// once: the pages are laid out at every image of a live preview.
pub fn width_of(content: &str, size: f32, weight: Weight) -> f32 {
    thread_local! {
        static KNOWN: RefCell<Widths> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|known| {
        let known = known.entry((size.to_bits(), weight)).or_default();
        if let Some(width) = known.get(content) {
            return *width;
        }
        let measured = <Renderer as text::Renderer>::Paragraph::with_text(text::Text {
            content,
            bounds: Size::INFINITE,
            size: size.into(),
            line_height: text::LineHeight::default(),
            font: super::widgets::weight(weight),
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::default(),
            wrapping: text::Wrapping::None,
        })
        .min_width();
        // (Names typed by the user, numbers that change.)
        if known.len() >= 256 {
            known.clear();
        }
        known.insert(content.to_owned(), measured);
        measured
    })
}

/// The pieces of `text` a line may end between: after a space, or after a
/// hyphen that no digit follows (« DDR5-6000 » stays whole).
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let ends = |(c, next): (char, char)| c == ' ' || c == '-' && !next.is_ascii_digit();
        let mut pairs = rest.char_indices().zip(rest.chars().skip(1));
        let last = pairs.find(|((_, c), next)| ends((*c, *next)));
        let (piece, after) = rest.split_at(last.map_or(rest.len(), |((at, _), _)| at + 1));
        rest = after;
        (!piece.is_empty()).then_some(piece)
    })
}

/// Width of the widest word of `texts`, px.
pub fn widest_word<'t>(texts: impl IntoIterator<Item = &'t str>, size: f32, weight: Weight) -> f32 {
    texts
        .into_iter()
        .flat_map(pieces)
        .map(|word| width_of(word.trim_end(), size, weight))
        .fold(0.0, f32::max)
}

/// The largest of `sizes` at which every word of `texts` fits in `width`,
/// or the last one.
pub fn size_that_fits<'t>(
    texts: impl IntoIterator<Item = &'t str> + Clone,
    sizes: &[f32],
    weight: Weight,
    width: f32,
) -> f32 {
    let fits = |size: &&f32| widest_word(texts.clone(), **size, weight) <= width;
    let size = sizes.iter().find(fits).or_else(|| sizes.last());
    size.copied().unwrap_or(16.0)
}

/// A title in the largest of `sizes` at which each of its words has room.
pub fn title<'a>(
    content: String,
    sizes: &'static [f32],
    weight: Weight,
    color: iced::Color,
) -> Element<'a, Message> {
    iced::widget::responsive(move |place| {
        let size = size_that_fits([content.as_str()], sizes, weight, place.width);
        iced::widget::text(content.clone())
            .size(size)
            .font(super::widgets::weight(weight))
            .color(color)
            .into()
    })
    .height(Length::Shrink)
    .into()
}

/// A few words, a sentence may be laid out in this little width, px; not
/// in less.
pub const WORDS: f32 = 130.0;
pub const SENTENCE: f32 = 200.0;
/// Buttons keep their own width.
pub const WHOLE: f32 = f32::INFINITY;

/// Something on the left and its control on the right, or under it when
/// that would leave it too little room: less than its own width, and less
/// than `least`.
struct Beside<'a> {
    /// What is on the left, then the control.
    parts: [Element<'a, Message>; 2],
    /// Between them.
    gap: f32,
    least: f32,
}

pub fn beside<'a>(
    left: impl Into<Element<'a, Message>>,
    least: f32,
    control: impl Into<Element<'a, Message>>,
    gap: f32,
) -> Element<'a, Message> {
    Element::new(Beside {
        parts: [left.into(), control.into()],
        gap,
        least,
    })
}

impl Widget<Message, Theme, Renderer> for Beside<'_> {
    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let width = limits.max().width;
        let mut lay = |i: usize, width: f32| {
            let limits = Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
            let part = self.parts[i].as_widget_mut();
            part.layout(&mut tree.children[i], renderer, &limits)
        };
        let control = lay(1, width);
        let room = width - control.size().width - self.gap;
        // (Laid out once, always as wide: a text that changes width is
        // broken into lines and drawn again, here at every image.)
        let enough = room >= self.least;
        let mut left = lay(0, if enough { room } else { width });
        let aside = enough || left.size().width <= room;
        let (l, c) = (left.size(), control.size());
        let (height, at) = if aside {
            let height = l.height.max(c.height);
            left = left.move_to(Point::new(0.0, (height - l.height) / 2.0));
            (
                height,
                Point::new(width - c.width, (height - c.height) / 2.0),
            )
        } else {
            let under = l.height + space::S;
            (under + c.height, Point::new(0.0, under))
        };
        Node::with_children(Size::new(width, height), vec![left, control.move_to(at)])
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
            for ((part, tree), layout) in self
                .parts
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                part.as_widget_mut()
                    .operate(tree, layout, renderer, operation);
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
        for ((part, tree), layout) in self
            .parts
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            part.as_widget_mut().update(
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
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.parts
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((part, tree), layout)| {
                part.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        for ((part, tree), layout) in self.parts.iter().zip(&tree.children).zip(layout.children()) {
            if layout.bounds().intersects(viewport) {
                part.as_widget()
                    .draw(tree, renderer, theme, style, layout, cursor, viewport);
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
            &mut self.parts,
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
    fn lines_end_between_words() {
        let cut = |text| pieces(text).map(str::trim_end).collect::<Vec<_>>();
        assert_eq!(cut("ARGB-Mainboard"), ["ARGB-", "Mainboard"]);
        assert_eq!(cut("Vague arc-en-ciel"), ["Vague", "arc-", "en-", "ciel"]);
        assert_eq!(cut("Z5 DDR5-6000 é"), ["Z5", "DDR5-6000", "é"]);
        assert_eq!(cut("fin-"), ["fin-"]);
        assert!(cut("").is_empty());
    }

    #[test]
    fn a_long_word_gets_a_smaller_size() {
        let sizes = [32.0, 24.0, 16.0];
        let size = |width| size_that_fits(["Regenbogenwelle"], &sizes, Weight::Bold, width);
        let whole = width_of("Regenbogenwelle", 24.0, Weight::Bold);
        assert!((size(whole + 1.0) - 24.0).abs() < 0.1);
        assert!((size(whole - 1.0) - 16.0).abs() < 0.1);
        // Too little room for any: the smallest.
        assert!((size(5.0) - 16.0).abs() < 0.1);
        assert!((size(9999.0) - 32.0).abs() < 0.1);
    }
}
