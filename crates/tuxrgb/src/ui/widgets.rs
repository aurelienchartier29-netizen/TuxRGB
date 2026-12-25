//! Reusable M3 Expressive building blocks.

use super::motion::{Slider, button};
use super::room::{SENTENCE, beside, size_that_fits, widest_word};
use crate::app::Message;
use crate::i18n::Txt;
use crate::theme::Roles;
use crate::theme::style::{self, ButtonKind, Place, Surface};
use crate::theme::tokens::{shape, space, typescale};
use iced::font::Weight;
use iced::widget::{Column, Row, Space, column, container, row, text};
use iced::{Alignment, Element, Font, Length, Padding};

pub const SYMBOLS: Font = Font::with_name("TuxRGB Symbols");
pub const SYMBOLS_FILL: Font = Font::with_name("TuxRGB Symbols Fill");

pub fn weight(w: Weight) -> Font {
    Font {
        weight: w,
        ..Font::DEFAULT
    }
}

pub fn icon<'a>(glyph: char, size: f32) -> text::Text<'a> {
    text(glyph.to_string())
        .font(SYMBOLS)
        .size(size)
        .line_height(1.0)
}

pub fn icon_filled<'a>(glyph: char, size: f32) -> text::Text<'a> {
    text(glyph.to_string())
        .font(SYMBOLS_FILL)
        .size(size)
        .line_height(1.0)
}

pub fn display<'a>(s: impl Txt<'a>) -> text::Text<'a> {
    text(s.tr())
        .size(typescale::DISPLAY_SMALL)
        .font(weight(Weight::Bold))
}

/// Page title: M3 Expressive "headline large emphasized".
pub fn headline<'a>(s: impl Txt<'a>) -> text::Text<'a> {
    text(s.tr())
        .size(typescale::HEADLINE_LARGE)
        .font(weight(Weight::Bold))
}

pub fn title<'a>(s: impl Txt<'a>) -> text::Text<'a> {
    text(s.tr())
        .size(typescale::TITLE_LARGE)
        .font(weight(Weight::Semibold))
}

pub fn title_medium<'a>(s: impl Txt<'a>) -> text::Text<'a> {
    text(s.tr())
        .size(typescale::TITLE_MEDIUM)
        .font(weight(Weight::Semibold))
}

pub fn body<'a>(s: impl Txt<'a>) -> text::Text<'a> {
    text(s.tr()).size(typescale::BODY_MEDIUM)
}

pub fn label<'a>(s: impl Txt<'a>) -> text::Text<'a> {
    text(s.tr())
        .size(typescale::LABEL_LARGE)
        .font(weight(Weight::Medium))
}

pub fn small<'a>(s: impl Txt<'a>) -> text::Text<'a> {
    text(s.tr()).size(typescale::BODY_SMALL)
}

pub fn muted<'a>(s: impl Txt<'a>, r: &Roles) -> text::Text<'a> {
    let c = r.on_surface_variant;
    text(s.tr()).size(typescale::BODY_MEDIUM).color(c)
}

/// Button with a leading icon (M3 Expressive: pill, morphs when pressed).
pub fn icon_label_button<'a>(
    glyph: char,
    caption: &'a str,
    kind: ButtonKind,
    r: &Roles,
    on_press: Option<Message>,
) -> super::motion::MotionButton<'a, Message> {
    button(
        row![icon(glyph, 20.0), label(caption)]
            .spacing(space::S)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([10.0, 24.0]))
    .style(style::button(*r, kind))
    .on_press_maybe(on_press)
}

pub fn text_button<'a>(
    caption: &'a str,
    kind: ButtonKind,
    r: &Roles,
    on_press: Option<Message>,
) -> super::motion::MotionButton<'a, Message> {
    button(label(caption))
        .padding(Padding::from([10.0, 24.0]))
        .style(style::button(*r, kind))
        .on_press_maybe(on_press)
}

pub fn round_icon_button<'a>(
    glyph: char,
    r: &Roles,
    selected: bool,
    on_press: Option<Message>,
) -> super::motion::MotionButton<'a, Message> {
    button(
        container(chosen_icon(glyph, 22.0, selected))
            .center_x(Length::Fixed(24.0))
            .center_y(Length::Fixed(24.0)),
    )
    .padding(8)
    .style(style::icon_button(*r, selected))
    .on_press_maybe(on_press)
}

/// An icon, filled once it is the chosen one.
fn chosen_icon<'a>(glyph: char, size: f32, chosen: bool) -> text::Text<'a> {
    if chosen {
        icon_filled(glyph, size)
    } else {
        icon(glyph, size)
    }
}

/// The buttons of a connected group (M3 Expressive), one for each option:
/// its value, and its content, which knows whether it is the selected one.
/// `raised`: see [`style::segment`].
fn connected<'a, T: Copy + PartialEq + 'a>(
    options: impl ExactSizeIterator<Item = (T, impl FnOnce(bool) -> Element<'a, Message>)>,
    selected: Option<T>,
    padding: [f32; 2],
    raised: bool,
    r: &Roles,
    on_select: impl Fn(T) -> Message,
) -> Row<'a, Message> {
    let n = options.len();
    let mut items = row![].spacing(space::XXS);
    for (i, (value, content)) in options.enumerate() {
        let is_sel = selected == Some(value);
        items = items.push(
            button(content(is_sel))
                .padding(Padding::from(padding))
                .style(style::segment(*r, is_sel, Place::of(i, n), raised))
                .on_press(on_select(value)),
        );
    }
    items
}

/// Connected button group (M3 Expressive segmented control), on two lines
/// where one is not enough.
pub fn segmented<'a, T: Copy + PartialEq + 'a>(
    options: &[(T, &'a str)],
    selected: T,
    r: &Roles,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    let options = options.iter().map(|&(value, caption)| {
        let content = move |is_sel: bool| {
            if is_sel {
                row![icon(crate::ui::icons::CHECK, 18.0), label(caption)]
                    .spacing(space::XS)
                    .align_y(Alignment::Center)
                    .into()
            } else {
                label(caption).into()
            }
        };
        (value, content)
    });
    connected(options, Some(selected), [8.0, 16.0], false, r, on_select)
        .wrap()
        .vertical_spacing(space::XXS)
        .into()
}

/// Buttons one after the other, on several lines where one is not enough.
pub fn buttons<'a>(
    buttons: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    Row::with_children(buttons)
        .spacing(space::S)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(space::S)
        .into()
}

/// What each of the options that share `width` equally has for its caption.
fn share(width: f32, options: usize, padding: f32) -> f32 {
    let n = options as f32;
    (width - (n - 1.0) * space::XXS) / n - 2.0 * padding
}

/// M3 Expressive connected button group whose options share the width
/// equally, an icon above each label: every choice stays readable in a
/// narrow panel. `None`: no option selected (mixed values). Made for a
/// card at `surface_container_high`.
pub fn choice_row<'a, T: Copy + PartialEq + 'a, const N: usize>(
    options: [(T, char, &'a str); N],
    selected: Option<T>,
    r: &Roles,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    const SIZES: [f32; 3] = [typescale::LABEL_MEDIUM, 11.0, 10.0];
    let r = *r;
    let captions = options.map(|(_, _, caption)| crate::i18n::t(caption));
    iced::widget::responsive(move |place| {
        let room = share(place.width, N, space::XS);
        let size = size_that_fits(captions, &SIZES, Weight::Semibold, room);
        let options = options.iter().map(|&(value, glyph, caption)| {
            let content = move |is_sel: bool| {
                let strength = if is_sel {
                    Weight::Semibold
                } else {
                    Weight::Medium
                };
                let caption = text(caption.tr()).size(size).font(weight(strength));
                column![chosen_icon(glyph, 20.0, is_sel), caption]
                    .spacing(space::XXS)
                    .align_x(Alignment::Center)
                    .width(Length::Fill)
                    .into()
            };
            (value, content)
        });
        let padding = [space::S, space::XS];
        connected(options, selected, padding, true, &r, &on_select)
            .width(Length::Fill)
            .into()
    })
    .height(Length::Shrink)
    .into()
}

/// Tabs of a panel (M3 Expressive connected button group): equal widths,
/// icon and label side by side (the label alone, then a smaller one, where
/// there is little room).
pub fn tabs<'a, T: Copy + PartialEq + 'a>(
    options: Vec<(T, char, &'a str)>,
    selected: T,
    r: &Roles,
    on_select: impl Fn(T) -> Message + Copy + 'a,
) -> Element<'a, Message> {
    const ICON: f32 = 18.0;
    const SIZES: [f32; 2] = [typescale::LABEL_LARGE, typescale::LABEL_MEDIUM];
    let r = *r;
    iced::widget::responsive(move |place| {
        let room = share(place.width, options.len(), space::S);
        let captions = options
            .iter()
            .map(|(_, _, caption)| crate::i18n::t(caption));
        let widest = widest_word(captions.clone(), SIZES[0], Weight::Medium);
        let icons = widest + ICON + space::XS <= room;
        let size = size_that_fits(captions, &SIZES, Weight::Medium, room);
        let tabs = options.iter().map(|&(value, glyph, caption)| {
            let content = move |is_sel: bool| {
                let caption = label(caption).size(size);
                let line = if icons {
                    row![chosen_icon(glyph, ICON, is_sel), caption]
                } else {
                    row![caption]
                };
                container(line.spacing(space::XS).align_y(Alignment::Center))
                    .center_x(Length::Fill)
                    .into()
            };
            (value, content)
        });
        connected(tabs, Some(selected), [10.0, space::S], false, &r, on_select)
            .width(Length::Fill)
            .into()
    })
    .height(Length::Shrink)
    .into()
}

/// A slider with its value beside it.
pub fn valued_slider<'a>(
    slider: Slider<'a, Message>,
    width: Length,
    r: &Roles,
) -> Element<'a, Message> {
    let value = text(slider.text())
        .size(14.0)
        .color(r.on_surface_variant)
        .width(Length::Fixed(52.0))
        .align_x(iced::alignment::Horizontal::Right);
    row![container(slider.height(40.0)).width(width), value]
        .spacing(space::S)
        .align_y(Alignment::Center)
        .into()
}

/// The cards of a page, scrolled, with some notes under them.
pub fn scrolled_cards<'a>(
    cards: Column<'a, Message>,
    notes: impl Into<Element<'a, Message>>,
    id: &'static str,
    r: &Roles,
) -> Element<'a, Message> {
    let notes = container(notes).padding(Padding::from([0.0, space::S]));
    let all = cards.push(notes).push(Space::new().height(space::XL));
    let content = container(all).padding(Padding {
        right: space::M,
        ..Padding::ZERO
    });
    let list = iced::widget::scrollable(content)
        .id(id)
        .height(Length::Fill);
    super::transition::smooth_scroll(list, r)
}

/// A settings row: title + supporting text on the left, control on the
/// right (or under the text, where there is little room).
pub fn setting_row<'a>(
    glyph: char,
    heading: impl Txt<'a>,
    supporting: impl Txt<'a>,
    control: impl Into<Element<'a, Message>>,
    r: &Roles,
) -> Element<'a, Message> {
    let glyph = icon(glyph, 24.0).color(r.on_surface_variant);
    status_row(glyph, heading, supporting, control, r)
}

/// A settings row with an icon of its own.
pub fn status_row<'a>(
    glyph: text::Text<'a>,
    heading: impl Txt<'a>,
    supporting: impl Txt<'a>,
    control: impl Into<Element<'a, Message>>,
    r: &Roles,
) -> Element<'a, Message> {
    row![
        container(glyph)
            .center_x(Length::Fixed(40.0))
            .center_y(Length::Fixed(40.0)),
        beside(
            column![
                title_medium(heading),
                muted(supporting, r).size(typescale::BODY_SMALL)
            ]
            .spacing(space::XXS),
            SENTENCE,
            control,
            space::L,
        ),
    ]
    .spacing(space::L)
    .align_y(Alignment::Center)
    .padding(Padding::from([space::M, 0.0]))
    .into()
}

/// M3 switch with a spring-animated thumb (see `ui::motion`).
pub fn switch<'a>(on: bool, r: &Roles, f: impl Fn(bool) -> Message + 'a) -> Element<'a, Message> {
    super::motion::switch(
        on,
        super::motion::SwitchColors {
            track_on: r.primary,
            track_off: r.surface_container_highest,
            outline_off: r.outline,
            thumb_on: r.on_primary,
            thumb_off: r.outline,
            icon_on: r.on_primary_container,
            state_layer: crate::theme::with_alpha(r.on_surface, 0.10),
            glass: crate::theme::glass::Control::of(r),
        },
        f,
    )
    .into()
}

/// Section header inside a page.
pub fn section<'a>(glyph: char, heading: &'a str, r: &Roles) -> Element<'a, Message> {
    row![
        icon_filled(glyph, 22.0).color(r.primary),
        title_medium(heading).color(r.primary)
    ]
    .spacing(space::S)
    .align_y(Alignment::Center)
    .into()
}

/// Small rounded label (status chip, counters).
pub fn badge<'a>(
    content: impl Into<Element<'a, Message>>,
    r: &Roles,
    surface: Surface,
) -> Element<'a, Message> {
    container(content)
        .padding(Padding::from([4.0, 12.0]))
        .style(style::card(*r, surface, shape::FULL))
        .into()
}

pub fn status_dot<'a>(color: iced::Color) -> Element<'a, Message> {
    container(Space::new().width(10).height(10))
        .style(style::swatch(color, None, 5.0))
        .into()
}

pub fn hfill<'a>() -> Element<'a, Message> {
    Space::new().width(Length::Fill).into()
}

/// A coloured surface whose colours ease into their new values when it
/// changes (status cards): a motion button without action, whose disabled
/// look follows the style like any other button state.
pub fn animated_surface<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    r: &Roles,
    surface: Surface,
    radius: f32,
    padding: impl Into<iced::Padding>,
) -> Element<'a, Message> {
    let (bg, fg) = style::surface_colors(r, surface);
    // Glass: the card of that surface, as a button style.
    let glass = crate::theme::glass::on().then(|| {
        let card = style::card(*r, surface, radius)(&iced::Theme::Dark);
        iced::widget::button::Style {
            background: card.background,
            text_color: card.text_color.unwrap_or(fg),
            border: card.border,
            shadow: card.shadow,
            snap: true,
        }
    });
    button(content)
        .width(Length::Fill)
        .padding(padding)
        .style(move |_, _| {
            if let Some(g) = glass {
                return g;
            }
            iced::widget::button::Style {
                background: Some(iced::Background::Color(bg)),
                text_color: fg,
                border: iced::Border {
                    radius: radius.into(),
                    ..iced::Border::default()
                },
                ..Default::default()
            }
        })
        .into()
}
