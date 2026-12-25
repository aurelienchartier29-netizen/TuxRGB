//! Widgets that wrap another one ([`super::motion`], [`super::transition`]):
//! what they only hand over to their content, written once.

use iced::advanced::layout::Layout;

/// Where the content of a wrapper was laid out.
pub fn inner(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .next()
        .expect("a wrapper lays out its content")
}

/// Writes the methods of `Widget` named, for a wrapper whose `content` is its
/// only child: they do what the content does.
macro_rules! as_content {
    ($($method:ident)+) => {
        $($crate::ui::wrap::as_content!(@$method);)+
    };
    (@children) => {
        fn children(&self) -> Vec<iced::advanced::widget::Tree> {
            vec![iced::advanced::widget::Tree::new(&self.content)]
        }
    };
    (@diff) => {
        fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
            tree.diff_children(std::slice::from_ref(&self.content));
        }
    };
    (@size) => {
        fn size(&self) -> iced::Size<iced::Length> {
            self.content.as_widget().size()
        }

        fn size_hint(&self) -> iced::Size<iced::Length> {
            self.content.as_widget().size_hint()
        }
    };
    (@layout) => {
        fn layout(
            &mut self,
            tree: &mut iced::advanced::widget::Tree,
            renderer: &iced::Renderer,
            limits: &iced::advanced::layout::Limits,
        ) -> iced::advanced::layout::Node {
            let child = self
                .content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits);
            iced::advanced::layout::Node::with_children(child.size(), vec![child])
        }
    };
    (@operate) => {
        fn operate(
            &mut self,
            tree: &mut iced::advanced::widget::Tree,
            layout: iced::advanced::Layout<'_>,
            renderer: &iced::Renderer,
            operation: &mut dyn iced::advanced::widget::Operation,
        ) {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                $crate::ui::wrap::inner(layout),
                renderer,
                operation,
            );
        }
    };
    (@mouse_interaction) => {
        fn mouse_interaction(
            &self,
            tree: &iced::advanced::widget::Tree,
            layout: iced::advanced::Layout<'_>,
            cursor: iced::mouse::Cursor,
            viewport: &iced::Rectangle,
            renderer: &iced::Renderer,
        ) -> iced::mouse::Interaction {
            self.content.as_widget().mouse_interaction(
                &tree.children[0],
                $crate::ui::wrap::inner(layout),
                cursor,
                viewport,
                renderer,
            )
        }
    };
    (@overlay) => {
        fn overlay<'b>(
            &'b mut self,
            tree: &'b mut iced::advanced::widget::Tree,
            layout: iced::advanced::Layout<'b>,
            renderer: &iced::Renderer,
            viewport: &iced::Rectangle,
            translation: iced::Vector,
        ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>>
        {
            self.content.as_widget_mut().overlay(
                &mut tree.children[0],
                $crate::ui::wrap::inner(layout),
                renderer,
                viewport,
                translation,
            )
        }
    };
}
pub(crate) use as_content;
