//! Choice of the interface's look (4.5): two cards, each with a miniature
//! of TuxRGB drawn in its look (whatever the look on screen), on the
//! welcome screen of the setup wizard and in Settings → Appearance.

use super::motion::button;
use super::widgets::{icon, icon_filled, muted, title_medium};
use crate::app::{App, Message};
use crate::config::UiStyle;
use crate::theme::glass::{self, Level};
use crate::theme::style;
use crate::theme::tokens::space;
use crate::theme::{Roles, with_alpha};
use iced::widget::{Space, column, container, row, stack};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Vector};

/// Size of a miniature.
const MINI_W: f32 = 236.0;
const MINI_H: f32 = 132.0;

/// A rounded block of colour.
fn block<'a>(w: f32, h: f32, bg: Background, border: Border) -> Element<'a, Message> {
    container(Space::new().width(w).height(h))
        .style(move |_| container::Style {
            background: Some(bg),
            border,
            ..container::Style::default()
        })
        .into()
}

fn round(radius: f32) -> Border {
    Border {
        radius: radius.into(),
        ..Border::default()
    }
}

/// Material miniature: rail with its indicator, a card with a slider, a
/// filled button and a switch, in solid tones.
fn material(r: &Roles) -> Element<'static, Message> {
    let dot = |a: f32| {
        block(
            8.0,
            8.0,
            Background::Color(with_alpha(r.on_surface_variant, a)),
            round(4.0),
        )
    };
    let rail = column![
        block(
            20.0,
            11.0,
            Background::Color(r.secondary_container),
            round(5.5)
        ),
        dot(0.55),
        dot(0.55),
        dot(0.55),
    ]
    .spacing(9.0)
    .align_x(Alignment::Center)
    .width(Length::Fixed(34.0));
    let line = |w: f32, a: f32| {
        block(
            w,
            6.0,
            Background::Color(with_alpha(r.on_surface, a)),
            round(3.0),
        )
    };
    let slider = row![
        block(70.0, 7.0, Background::Color(r.primary), round(3.5)),
        block(3.0, 13.0, Background::Color(r.primary), round(1.5)),
        block(
            48.0,
            7.0,
            Background::Color(r.secondary_container),
            round(3.5)
        ),
    ]
    .spacing(3.0)
    .align_y(Alignment::Center);
    let switch = container(block(
        10.0,
        10.0,
        Background::Color(r.on_primary),
        round(5.0),
    ))
    .padding(Padding {
        left: 12.0,
        top: 2.0,
        bottom: 2.0,
        right: 2.0,
    })
    .style({
        let c = r.primary;
        move |_| container::Style {
            background: Some(Background::Color(c)),
            border: round(7.0),
            ..container::Style::default()
        }
    });
    let card = container(
        column![
            line(64.0, 0.75),
            slider,
            row![
                block(44.0, 14.0, Background::Color(r.primary), round(7.0)),
                Space::new().width(Length::Fill),
                switch,
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10.0),
    )
    .padding(10.0)
    .width(Length::Fill)
    .style({
        let c = r.surface_container_high;
        move |_| container::Style {
            background: Some(Background::Color(c)),
            border: round(10.0),
            ..container::Style::default()
        }
    });
    let content = row![
        container(rail).padding(Padding {
            top: 12.0,
            ..Padding::ZERO
        }),
        column![line(70.0, 0.85), card].spacing(9.0),
    ]
    .spacing(4.0);
    container(content)
        .padding(Padding {
            top: 10.0,
            right: 10.0,
            bottom: 10.0,
            left: 2.0,
        })
        .width(Length::Fixed(MINI_W))
        .height(Length::Fixed(MINI_H))
        .style({
            let c = r.surface;
            let rim = r.outline_variant;
            move |_| container::Style {
                background: Some(Background::Color(c)),
                border: Border {
                    color: rim,
                    width: 1.0,
                    radius: 12.0.into(),
                },
                ..container::Style::default()
            }
        })
        .into()
}

/// Glass miniature: the same layout on the glowing backdrop, in glass.
fn glass_mini(app: &App, r: &Roles) -> Element<'static, Message> {
    let r = *r;
    let dot = |a: f32| {
        block(
            8.0,
            8.0,
            Background::Color(with_alpha(r.on_surface_variant, a)),
            round(4.0),
        )
    };
    let rail = column![
        block(
            20.0,
            11.0,
            glass::tinted(&r, r.primary, 1.5),
            Border {
                color: glass::tinted_rim(&r, r.primary, 1.3),
                width: 1.0,
                radius: 5.5.into(),
            }
        ),
        dot(0.55),
        dot(0.55),
        dot(0.55),
    ]
    .spacing(9.0)
    .align_x(Alignment::Center)
    .width(Length::Fixed(34.0));
    let line = |w: f32, a: f32| {
        block(
            w,
            6.0,
            Background::Color(with_alpha(r.on_surface, a)),
            round(3.0),
        )
    };
    let knob = |d: f32| {
        container(Space::new().width(d).height(d)).style(move |_| container::Style {
            background: Some(Background::Color(Color::WHITE)),
            border: round(d / 2.0),
            shadow: Shadow {
                color: with_alpha(Color::BLACK, 0.35),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 3.0,
            },
            ..container::Style::default()
        })
    };
    let well = crate::theme::mix(
        glass::shade(&r, 0.09),
        glass::light(&r, 0.14),
        glass::darkness(&r),
    );
    let slider = row![
        block(72.0, 5.0, glass::accent(r.primary, false), round(2.5)),
        knob(13.0),
        block(48.0, 5.0, Background::Color(well), round(2.5)),
    ]
    .spacing(0.0)
    .align_y(Alignment::Center);
    let switch = container(knob(10.0))
        .padding(Padding {
            left: 12.0,
            top: 2.0,
            bottom: 2.0,
            right: 2.0,
        })
        .style(move |_| container::Style {
            background: Some(glass::accent(r.primary, false)),
            border: round(7.0),
            ..container::Style::default()
        });
    let card = container(
        column![
            line(64.0, 0.75),
            slider,
            row![
                block(
                    44.0,
                    14.0,
                    glass::accent(r.primary, false),
                    Border {
                        color: glass::light(&r, 0.3),
                        width: 1.0,
                        radius: 7.0.into(),
                    }
                ),
                Space::new().width(Length::Fill),
                switch,
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10.0),
    )
    .padding(10.0)
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(glass::fill(&r, Level::Mid)),
        border: glass::border(&r, Level::Mid, 10.0),
        ..container::Style::default()
    });
    let content = container(
        row![
            container(rail).padding(Padding {
                top: 12.0,
                ..Padding::ZERO
            }),
            column![line(70.0, 0.85), card].spacing(9.0),
        ]
        .spacing(4.0),
    )
    .padding(Padding {
        top: 10.0,
        right: 10.0,
        bottom: 10.0,
        left: 2.0,
    })
    .width(Length::Fixed(MINI_W))
    .height(Length::Fixed(MINI_H));
    let backdrop: Element<'static, Message> = match &app.glass_backdrop {
        Some((_, handle)) => iced::widget::image(handle.clone())
            .width(Length::Fixed(MINI_W))
            .height(Length::Fixed(MINI_H))
            .content_fit(iced::ContentFit::Fill)
            .border_radius(12.0)
            .into(),
        None => block(
            MINI_W,
            MINI_H,
            Background::Color(glass::backdrop::base(&r)),
            round(12.0),
        ),
    };
    let rim =
        container(Space::new().width(MINI_W).height(MINI_H)).style(move |_| container::Style {
            border: glass::border(&r, Level::Mid, 12.0),
            ..container::Style::default()
        });
    stack![backdrop, content, rim].into()
}

/// The two cards; a click switches the look at once (whole-window fade).
pub fn picker(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let current = app.config.appearance.style;
    let card = |s: UiStyle| -> Element<'_, Message> {
        let selected = s == current;
        let (mini, text) = match s {
            UiStyle::Material => (
                material(r),
                "Formes expressives et couleurs pleines, d'après Material 3.",
            ),
            UiStyle::Glass => (
                glass_mini(app, r),
                "Panneaux translucides sur un halo de votre couleur d'accent.",
            ),
        };
        let mark = if selected {
            icon_filled(super::icons::CHECK_CIRCLE, 20.0).color(r.primary)
        } else {
            icon(super::icons::RADIO_BUTTON_UNCHECKED, 20.0).color(r.on_surface_variant)
        };
        button(
            column![
                mini,
                row![mark, title_medium(s.label())]
                    .spacing(space::S)
                    .align_y(Alignment::Center),
                muted(text, r).size(13.0),
            ]
            .spacing(space::S)
            .width(Length::Fixed(MINI_W)),
        )
        .padding(space::M)
        .style(style::card_button(
            *r,
            selected,
            if selected { 1.0 } else { 0.0 },
        ))
        .on_press(Message::SetUiStyle(s))
        .into()
    };
    iced::widget::Row::with_children(UiStyle::ALL.map(card))
        .spacing(space::L)
        .into()
}
