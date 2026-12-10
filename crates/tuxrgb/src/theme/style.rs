//! Widget styles implementing M3 Expressive on top of iced.
//!
//! Each function returns a closure capturing the (cheap, `Copy`) colour roles
//! so it can be passed straight to `.style(...)`.

use super::glass::{self, Level};
use super::tokens::shape;
use super::{Roles, mix, with_alpha};
use iced::widget::button as w_button;
use iced::widget::container;
use iced::{Background, Border, Color, Shadow, Theme, Vector, border};

/// M3 state layer opacities.
const HOVER: f32 = 0.08;
const PRESS: f32 = 0.12;

fn layer(base: Color, on: Color, status: w_button::Status) -> Color {
    match status {
        w_button::Status::Hovered => mix(base, on, HOVER),
        w_button::Status::Pressed => mix(base, on, PRESS),
        _ => base,
    }
}

fn disabled_bg(r: &Roles) -> Color {
    with_alpha(r.on_surface, 0.12)
}

fn disabled_fg(r: &Roles) -> Color {
    with_alpha(r.on_surface, 0.38)
}

pub fn elevation(r: &Roles, level: u8) -> Shadow {
    let (y, blur, a) = match level {
        0 => return Shadow::default(),
        1 => (1.0, 3.0, 0.15),
        2 => (2.0, 6.0, 0.18),
        3 => (4.0, 12.0, 0.20),
        _ => (8.0, 24.0, 0.24),
    };
    Shadow {
        color: with_alpha(r.shadow, if r.dark { a * 1.8 } else { a }),
        offset: Vector::new(0.0, y),
        blur_radius: blur,
    }
}

/// Expressive shape morph: pill at rest, squarer while pressed.
fn morph_radius(status: w_button::Status, rest: f32, pressed: f32) -> border::Radius {
    if status == w_button::Status::Pressed {
        pressed.into()
    } else {
        rest.into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Filled,
    Tonal,
    Outlined,
    Text,
    Danger,
}

pub fn button(r: Roles, kind: ButtonKind) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            return glass_button(&r, kind, status);
        }
        let (bg, fg, border_color, shadow) = match kind {
            ButtonKind::Filled => (Some(r.primary), r.on_primary, Color::TRANSPARENT, 0),
            ButtonKind::Tonal => (
                Some(r.secondary_container),
                r.on_secondary_container,
                Color::TRANSPARENT,
                0,
            ),
            ButtonKind::Outlined => (None, r.primary, r.outline_variant, 0),
            ButtonKind::Text => (None, r.primary, Color::TRANSPARENT, 0),
            ButtonKind::Danger => (Some(r.error), r.on_error, Color::TRANSPARENT, 0),
        };
        if status == w_button::Status::Disabled {
            return w_button::Style {
                background: bg.map(|_| Background::Color(disabled_bg(&r))),
                text_color: disabled_fg(&r),
                border: Border {
                    color: if border_color == Color::TRANSPARENT {
                        border_color
                    } else {
                        disabled_bg(&r)
                    },
                    width: if kind == ButtonKind::Outlined {
                        1.0
                    } else {
                        0.0
                    },
                    radius: shape::FULL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let base = bg.unwrap_or(Color::TRANSPARENT);
        let layered = match bg {
            Some(b) => layer(b, fg, status),
            None => match status {
                w_button::Status::Hovered => with_alpha(fg, HOVER),
                w_button::Status::Pressed => with_alpha(fg, PRESS),
                _ => base,
            },
        };
        let level = if status == w_button::Status::Hovered && bg.is_some() {
            shadow + 1
        } else {
            shadow
        };
        w_button::Style {
            background: Some(Background::Color(layered)),
            text_color: fg,
            border: Border {
                color: border_color,
                width: if kind == ButtonKind::Outlined {
                    1.0
                } else {
                    0.0
                },
                radius: morph_radius(status, shape::FULL, shape::MEDIUM),
            },
            shadow: if kind == ButtonKind::Filled && status == w_button::Status::Hovered {
                elevation(&r, 1)
            } else {
                elevation(&r, level)
            },
            snap: true,
        }
    }
}

/// Glass button: a vivid capsule for the main actions, a glass capsule for
/// the others; light, not a shape morph, answers the pointer.
fn glass_button(r: &Roles, kind: ButtonKind, status: w_button::Status) -> w_button::Style {
    use w_button::Status::*;
    let hot = matches!(status, Hovered | Pressed);
    let radius = shape::FULL;
    if status == Disabled {
        return w_button::Style {
            background: match kind {
                ButtonKind::Text => None,
                _ => Some(Background::Color(glass::flat(r, Level::Low))),
            },
            text_color: disabled_fg(r),
            border: match kind {
                ButtonKind::Text => Border::default(),
                _ => glass::border(r, Level::Low, radius),
            },
            shadow: Shadow::default(),
            snap: true,
        };
    }
    match kind {
        ButtonKind::Filled | ButtonKind::Danger => {
            let (color, fg) = if kind == ButtonKind::Danger {
                (r.error, r.on_error)
            } else {
                (r.primary, r.on_primary)
            };
            let color = if status == Hovered {
                mix(color, Color::WHITE, 0.06)
            } else {
                color
            };
            w_button::Style {
                background: Some(glass::accent(color, status == Pressed)),
                text_color: fg,
                border: Border {
                    color: glass::light(r, glass::pick(r, 0.45, 0.30)),
                    width: 1.0,
                    radius: radius.into(),
                },
                shadow: if status == Hovered {
                    glass::glow(color, 1.0)
                } else {
                    glass::glow(color, 0.35)
                },
                snap: true,
            }
        }
        ButtonKind::Tonal | ButtonKind::Outlined => {
            let level = if kind == ButtonKind::Tonal {
                Level::High
            } else {
                Level::Low
            };
            let mut a = glass::veil(r, level);
            if hot {
                a += if status == Pressed { 0.10 } else { 0.06 };
            }
            let sheen = glass::pick(r, 0.10, 0.04);
            w_button::Style {
                background: Some(glass::vertical(
                    glass::white(r, (a + sheen).min(1.0)),
                    glass::white(r, a.min(1.0)),
                )),
                text_color: if kind == ButtonKind::Tonal {
                    r.on_surface
                } else {
                    r.primary
                },
                border: glass::border(r, Level::High, radius),
                shadow: if kind == ButtonKind::Tonal {
                    glass::shadow(r, Level::High)
                } else {
                    Shadow::default()
                },
                snap: true,
            }
        }
        ButtonKind::Text => w_button::Style {
            background: hot.then(|| {
                Background::Color(glass::light(r, if status == Pressed { 0.12 } else { 0.07 }))
            }),
            text_color: r.primary,
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

/// Floating action button (M3 Expressive: 20 dp squircle, 12 dp pressed).
pub fn fab(r: Roles, on: bool) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |theme, status| {
        if g {
            // A glass disc, lit with the accent colour while the LEDs are on.
            let mut s = glass_button(
                &r,
                if on {
                    ButtonKind::Filled
                } else {
                    ButtonKind::Tonal
                },
                status,
            );
            if on && status != w_button::Status::Hovered {
                s.shadow = glass::glow(r.primary, 0.7);
            }
            return s;
        }
        let kind = if on {
            ButtonKind::Filled
        } else {
            ButtonKind::Tonal
        };
        let mut s = button(r, kind)(theme, status);
        s.border.radius = if status == w_button::Status::Pressed {
            shape::MEDIUM.into()
        } else {
            shape::LARGE_INCREASED.into()
        };
        s.shadow = elevation(
            &r,
            if status == w_button::Status::Hovered {
                3
            } else {
                2
            },
        );
        s
    }
}

/// Standard / toggle icon button (40 dp, round → squircle when selected).
pub fn icon_button(
    r: Roles,
    selected: bool,
) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            if selected {
                return glass_button(&r, ButtonKind::Filled, status);
            }
            let hot = matches!(
                status,
                w_button::Status::Hovered | w_button::Status::Pressed
            );
            return w_button::Style {
                background: hot.then(|| Background::Color(glass::flat(&r, Level::High))),
                text_color: if status == w_button::Status::Disabled {
                    disabled_fg(&r)
                } else {
                    r.on_surface_variant
                },
                border: if hot {
                    glass::border(&r, Level::High, shape::FULL)
                } else {
                    Border {
                        radius: shape::FULL.into(),
                        ..Border::default()
                    }
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let (bg, fg) = if selected {
            (r.primary, r.on_primary)
        } else {
            (Color::TRANSPARENT, r.on_surface_variant)
        };
        let bg = if selected {
            layer(bg, fg, status)
        } else {
            match status {
                w_button::Status::Hovered => with_alpha(r.on_surface_variant, HOVER),
                w_button::Status::Pressed => with_alpha(r.on_surface_variant, PRESS),
                _ => bg,
            }
        };
        w_button::Style {
            background: Some(Background::Color(bg)),
            text_color: if status == w_button::Status::Disabled {
                disabled_fg(&r)
            } else {
                fg
            },
            border: Border {
                radius: if selected {
                    shape::MEDIUM.into()
                } else {
                    morph_radius(status, shape::FULL, shape::MEDIUM)
                },
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Navigation rail destination; the indicator pill is drawn by the caller.
pub fn nav_item(r: Roles) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        // Hover / press state layer (faded in by the motion button).
        let layer = match status {
            w_button::Status::Hovered => 0.06,
            w_button::Status::Pressed => 0.1,
            _ => 0.0,
        };
        if g {
            return w_button::Style {
                background: (layer > 0.0).then(|| {
                    Background::Color(glass::light(&r, layer * glass::pick(&r, 4.0, 1.0)))
                }),
                text_color: r.on_surface_variant,
                border: Border {
                    color: if layer > 0.0 {
                        glass::rim(&r, Level::Low)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: shape::LARGE.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }
        w_button::Style {
            background: (layer > 0.0).then(|| Background::Color(with_alpha(r.on_surface, layer))),
            text_color: r.on_surface_variant,
            border: Border {
                radius: shape::LARGE.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Item of a navigation list inside a page (M3 navigation drawer): the
/// selected one on a full secondary-container pill.
pub fn drawer_item(
    r: Roles,
    selected: bool,
) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            let hot = matches!(
                status,
                w_button::Status::Hovered | w_button::Status::Pressed
            );
            return w_button::Style {
                background: if selected {
                    Some(glass::tinted(&r, r.primary, if hot { 1.3 } else { 1.0 }))
                } else {
                    hot.then(|| Background::Color(glass::flat(&r, Level::Mid)))
                },
                text_color: if selected {
                    r.on_surface
                } else {
                    r.on_surface_variant
                },
                border: Border {
                    color: if selected {
                        glass::tinted_rim(&r, r.primary, 1.0)
                    } else if hot {
                        glass::rim(&r, Level::Low)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: shape::FULL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let (bg, fg) = if selected {
            (r.secondary_container, r.on_secondary_container)
        } else {
            (Color::TRANSPARENT, r.on_surface_variant)
        };
        let bg = if selected {
            layer(bg, fg, status)
        } else {
            match status {
                w_button::Status::Hovered => with_alpha(r.on_surface, HOVER),
                w_button::Status::Pressed => with_alpha(r.on_surface, PRESS),
                _ => bg,
            }
        };
        w_button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                radius: shape::FULL.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Filter / selection chip.
pub fn chip(r: Roles, selected: bool) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            let hot = matches!(
                status,
                w_button::Status::Hovered | w_button::Status::Pressed
            );
            return w_button::Style {
                background: Some(if selected {
                    glass::tinted(&r, r.primary, if hot { 1.4 } else { 1.15 })
                } else if hot {
                    Background::Color(glass::flat(&r, Level::High))
                } else {
                    Background::Color(glass::flat(&r, Level::Low))
                }),
                text_color: if selected {
                    r.on_surface
                } else {
                    r.on_surface_variant
                },
                border: Border {
                    color: if selected {
                        glass::tinted_rim(&r, r.primary, 1.0)
                    } else {
                        glass::rim(&r, Level::Mid)
                    },
                    width: 1.0,
                    radius: shape::FULL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let (bg, fg, border_color) = if selected {
            (
                r.secondary_container,
                r.on_secondary_container,
                Color::TRANSPARENT,
            )
        } else {
            (Color::TRANSPARENT, r.on_surface_variant, r.outline_variant)
        };
        let bg = if selected {
            layer(bg, fg, status)
        } else {
            match status {
                w_button::Status::Hovered => with_alpha(r.on_surface_variant, HOVER),
                w_button::Status::Pressed => with_alpha(r.on_surface_variant, PRESS),
                _ => bg,
            }
        };
        w_button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_color,
                width: if selected { 0.0 } else { 1.0 },
                radius: shape::SMALL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Segment of a connected button group (M3 Expressive): outer corners are
/// full, inner corners small; the selected segment becomes a full pill.
pub fn segment(
    r: Roles,
    selected: bool,
    first: bool,
    last: bool,
) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    segment_on(r, selected, first, last, r.surface_container_high)
}

/// [`segment`] on a card already at `surface_container_high`: the
/// unselected options one step higher, so they still show.
pub fn segment_raised(
    r: Roles,
    selected: bool,
    first: bool,
    last: bool,
) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    segment_on(r, selected, first, last, r.surface_container_highest)
}

fn segment_on(
    r: Roles,
    selected: bool,
    first: bool,
    last: bool,
    idle: Color,
) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            // Glass capsules side by side; the selected one lit with the
            // accent colour.
            let hot = matches!(
                status,
                w_button::Status::Hovered | w_button::Status::Pressed
            );
            let inner = shape::SMALL;
            let radius = if selected {
                border::Radius::new(shape::FULL)
            } else {
                border::Radius {
                    top_left: if first { shape::FULL } else { inner },
                    bottom_left: if first { shape::FULL } else { inner },
                    top_right: if last { shape::FULL } else { inner },
                    bottom_right: if last { shape::FULL } else { inner },
                }
            };
            return w_button::Style {
                background: Some(if selected {
                    glass::tinted(&r, r.primary, if hot { 1.6 } else { 1.35 })
                } else if hot {
                    Background::Color(glass::flat(&r, Level::High))
                } else {
                    Background::Color(glass::flat(&r, Level::Low))
                }),
                text_color: if selected {
                    r.on_surface
                } else {
                    r.on_surface_variant
                },
                border: Border {
                    color: if selected {
                        glass::tinted_rim(&r, r.primary, 1.2)
                    } else {
                        glass::rim(&r, Level::Low)
                    },
                    width: 1.0,
                    radius,
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let (bg, fg) = if selected {
            (r.secondary_container, r.on_secondary_container)
        } else {
            (idle, r.on_surface_variant)
        };
        let inner = if status == w_button::Status::Pressed {
            shape::SMALL
        } else {
            shape::EXTRA_SMALL
        };
        let radius = if selected {
            border::Radius::new(shape::FULL)
        } else {
            border::Radius {
                top_left: if first { shape::FULL } else { inner },
                bottom_left: if first { shape::FULL } else { inner },
                top_right: if last { shape::FULL } else { inner },
                bottom_right: if last { shape::FULL } else { inner },
            }
        };
        w_button::Style {
            background: Some(Background::Color(layer(bg, fg, status))),
            text_color: fg,
            border: Border {
                radius,
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Selectable card (effect gallery, device list).
pub fn card_button(
    r: Roles,
    selected: bool,
    morph: f32,
) -> impl Fn(&Theme, w_button::Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            let hot = matches!(
                status,
                w_button::Status::Hovered | w_button::Status::Pressed
            );
            let radius = shape::LARGE + (shape::EXTRA_LARGE_INCREASED - shape::LARGE) * morph;
            return w_button::Style {
                background: Some(if selected {
                    glass::tinted(&r, r.primary, if hot { 1.25 } else { 1.0 })
                } else if hot {
                    glass::fill(&r, Level::High)
                } else {
                    glass::fill(&r, Level::Mid)
                }),
                text_color: r.on_surface,
                border: Border {
                    color: if selected {
                        glass::tinted_rim(&r, r.primary, 1.4)
                    } else {
                        glass::rim(&r, if hot { Level::High } else { Level::Mid })
                    },
                    width: if selected { 1.5 } else { 1.0 },
                    radius: radius.into(),
                },
                shadow: glass::shadow(&r, if hot { Level::Mid } else { Level::Low }),
                snap: true,
            };
        }
        let (bg, fg) = if selected {
            (r.primary_container, r.on_primary_container)
        } else {
            (r.surface_container_high, r.on_surface)
        };
        // Selected cards morph from 16 dp to 32 dp corners (spring driven).
        let radius = shape::LARGE + (shape::EXTRA_LARGE_INCREASED - shape::LARGE) * morph;
        w_button::Style {
            background: Some(Background::Color(layer(bg, fg, status))),
            text_color: fg,
            border: Border {
                color: if selected {
                    with_alpha(r.primary, 0.6)
                } else {
                    Color::TRANSPARENT
                },
                width: if selected { 2.0 } else { 0.0 },
                radius: radius.into(),
            },
            shadow: elevation(
                &r,
                if status == w_button::Status::Hovered {
                    2
                } else {
                    0
                },
            ),
            snap: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // complete M3 surface-container scale
pub enum Surface {
    Lowest,
    Low,
    Default,
    High,
    Highest,
    Primary,
    Secondary,
    Tertiary,
    Error,
    Inverse,
}

/// Rounded container on a surface tone.
pub fn card(r: Roles, surface: Surface, radius: f32) -> impl Fn(&Theme) -> container::Style {
    let g = glass::on();
    move |_| {
        if g {
            return glass_card(&r, surface, radius);
        }
        let (bg, fg) = surface_colors(&r, surface);
        container::Style {
            text_color: Some(fg),
            background: Some(Background::Color(bg)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// A glass surface for each surface tone: neutral tones are veils of
/// increasing strength, coloured tones are tinted glass. Text keeps the
/// neutral "on surface" colours, readable on any tint of the backdrop.
fn glass_card(r: &Roles, surface: Surface, radius: f32) -> container::Style {
    let neutral = |level: Level| container::Style {
        text_color: Some(r.on_surface),
        background: Some(glass::fill(r, level)),
        border: glass::border(r, level, radius),
        shadow: glass::shadow(r, level),
        snap: true,
    };
    let tint = |color: Color| container::Style {
        text_color: Some(r.on_surface),
        background: Some(glass::tinted(r, color, 1.0)),
        border: Border {
            color: glass::tinted_rim(r, color, 1.0),
            width: 1.0,
            radius: radius.into(),
        },
        shadow: glass::shadow(r, Level::Mid),
        snap: true,
    };
    match surface {
        Surface::Lowest | Surface::Low => neutral(Level::Low),
        Surface::Default | Surface::High => neutral(Level::Mid),
        Surface::Highest => neutral(Level::High),
        Surface::Primary => tint(r.primary),
        Surface::Secondary => tint(r.secondary),
        Surface::Tertiary => tint(r.tertiary),
        Surface::Error => tint(r.error),
        Surface::Inverse => container::Style {
            text_color: Some(r.inverse_on_surface),
            background: Some(Background::Color(with_alpha(r.inverse_surface, 0.94))),
            border: Border {
                color: with_alpha(Color::WHITE, 0.14),
                width: 1.0,
                radius: radius.into(),
            },
            shadow: glass::shadow(r, Level::Mid),
            snap: true,
        },
    }
}

/// Colours of a surface tone. Glass: the text colour is the neutral one
/// (see [`glass_card`]), the background an opaque stand-in.
pub fn surface_colors(r: &Roles, s: Surface) -> (Color, Color) {
    if glass::on() {
        let (bg, _) = material_surface_colors(r, s);
        let fg = match s {
            Surface::Inverse => r.inverse_on_surface,
            _ => r.on_surface,
        };
        return (bg, fg);
    }
    material_surface_colors(r, s)
}

fn material_surface_colors(r: &Roles, s: Surface) -> (Color, Color) {
    match s {
        Surface::Lowest => (r.surface_container_lowest, r.on_surface),
        Surface::Low => (r.surface_container_low, r.on_surface),
        Surface::Default => (r.surface_container, r.on_surface),
        Surface::High => (r.surface_container_high, r.on_surface),
        Surface::Highest => (r.surface_container_highest, r.on_surface),
        Surface::Primary => (r.primary_container, r.on_primary_container),
        Surface::Secondary => (r.secondary_container, r.on_secondary_container),
        Surface::Tertiary => (r.tertiary_container, r.on_tertiary_container),
        Surface::Error => (r.error_container, r.on_error_container),
        Surface::Inverse => (r.inverse_surface, r.inverse_on_surface),
    }
}

/// Plain background for the whole window / pages.
pub fn page(r: Roles) -> impl Fn(&Theme) -> container::Style {
    // Glass: the backdrop under the window shows through.
    let g = glass::on();
    move |_| container::Style {
        text_color: Some(r.on_surface),
        background: (!g).then_some(Background::Color(r.surface)),
        ..container::Style::default()
    }
}

/// Navigation rail indicator pill.
pub fn indicator(r: Roles, amount: f32) -> impl Fn(&Theme) -> container::Style {
    let g = glass::on();
    move |_| {
        if g {
            // A drop of tinted glass under the selected destination.
            let a = amount.clamp(0.0, 1.0);
            let bg = match glass::tinted(&r, r.primary, 1.5) {
                Background::Gradient(iced::Gradient::Linear(l)) => {
                    let mut l = l;
                    for stop in l.stops.iter_mut().flatten() {
                        stop.color = with_alpha(stop.color, a);
                    }
                    Background::Gradient(iced::Gradient::Linear(l))
                }
                other => other,
            };
            return container::Style {
                text_color: Some(mix(r.on_surface_variant, r.on_surface, a)),
                background: Some(bg),
                border: Border {
                    color: with_alpha(glass::tinted_rim(&r, r.primary, 1.3), a),
                    width: 1.0,
                    radius: shape::FULL.into(),
                },
                ..container::Style::default()
            };
        }
        material_indicator(&r, amount)
    }
}

fn material_indicator(r: &Roles, amount: f32) -> container::Style {
    container::Style {
        text_color: Some(mix(
            r.on_surface_variant,
            r.on_secondary_container,
            amount.clamp(0.0, 1.0),
        )),
        background: Some(Background::Color(with_alpha(
            r.secondary_container,
            amount.clamp(0.0, 1.0),
        ))),
        border: Border {
            radius: shape::FULL.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// Coloured dot / swatch.
pub fn swatch(
    color: Color,
    ring: Option<Color>,
    radius: f32,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            color: ring.unwrap_or(Color::TRANSPARENT),
            width: if ring.is_some() { 3.0 } else { 0.0 },
            radius: radius.into(),
        },
        ..container::Style::default()
    }
}

/// Gradient thumbnail of an effect.
pub fn gradient_thumb(colors: Vec<Color>, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let mut g = iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2);
        let n = colors.len().max(2) - 1;
        for (i, c) in colors.iter().enumerate().take(8) {
            g = g.add_stop(i as f32 / n as f32, *c);
        }
        container::Style {
            background: Some(Background::Gradient(g.into())),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BREEZE_ACCENT, Roles};
    use super::*;
    use crate::config::SchemeVariant;
    use tuxrgb_core::Rgb;

    fn ok(c: Color) -> bool {
        [c.r, c.g, c.b, c.a].iter().all(|v| (0.0..=1.0).contains(v))
    }

    fn bg_ok(b: &Option<Background>) -> bool {
        match b {
            None => true,
            Some(Background::Color(c)) => ok(*c),
            Some(Background::Gradient(iced::Gradient::Linear(l))) => {
                l.stops.iter().flatten().all(|s| ok(s.color))
            }
        }
    }

    /// The software renderer panics on a colour component out of 0..=1
    /// (4.5 glass, a rounding error at 1.0000001): every colour of the
    /// glass look stays within range, for every accent, palette, theme,
    /// cross-fade, fade-out and transparency.
    #[test]
    fn glass_colours_stay_within_range() {
        use w_button::Status::*;
        let seeds = [
            BREEZE_ACCENT,
            Rgb::new(233, 30, 99),
            Rgb::new(255, 235, 59),
            Rgb::new(255, 255, 255),
            Rgb::new(0, 0, 0),
        ];
        for seed in seeds {
            for variant in SchemeVariant::ALL {
                let dark = Roles::generate(seed, true, variant);
                let light = Roles::generate(seed, false, variant);
                let amoled = Roles::generate_amoled(seed, variant);
                for r in [
                    dark,
                    light,
                    amoled,
                    Roles::lerp(&dark, &light, 0.5),
                    Roles::lerp(&light, &amoled, 0.3),
                    dark.faded(0.37),
                    light.faded(0.0),
                ] {
                    for kind in [
                        ButtonKind::Filled,
                        ButtonKind::Tonal,
                        ButtonKind::Outlined,
                        ButtonKind::Text,
                        ButtonKind::Danger,
                    ] {
                        for status in [Active, Hovered, Pressed, Disabled] {
                            let s = glass_button(&r, kind, status);
                            assert!(bg_ok(&s.background), "{kind:?} {status:?}");
                            assert!(ok(s.text_color) && ok(s.border.color) && ok(s.shadow.color));
                        }
                    }
                    for surface in [
                        Surface::Lowest,
                        Surface::Low,
                        Surface::Default,
                        Surface::High,
                        Surface::Highest,
                        Surface::Primary,
                        Surface::Secondary,
                        Surface::Tertiary,
                        Surface::Error,
                        Surface::Inverse,
                    ] {
                        let s = glass_card(&r, surface, 16.0);
                        assert!(bg_ok(&s.background), "{surface:?}");
                        assert!(ok(s.border.color) && ok(s.shadow.color));
                        assert!(s.text_color.is_none_or(ok));
                    }
                    let sheet = glass::sheet(&r, 28.0);
                    assert!(bg_ok(&sheet.background) && ok(sheet.border.color));
                    let c = glass::Control::make(&r);
                    for col in [
                        c.well,
                        c.well_rim,
                        c.accent,
                        c.knob,
                        c.knob_rim,
                        c.knob_shadow,
                    ] {
                        assert!(ok(col));
                    }
                    for level in [Level::Low, Level::Mid, Level::High] {
                        assert!(ok(glass::rim(&r, level)) && ok(glass::shadow(&r, level).color));
                        for t in [0.0, 0.13, 0.5, 0.77, 1.0] {
                            let a = glass::veil(&r, level);
                            for color in [Color::WHITE, r.primary, r.error, Color::BLACK] {
                                assert!(ok(glass::panel_at(&r, color, a, t)));
                                assert!(ok(glass::panel_at(&r, color, 1.0, t)));
                            }
                        }
                    }
                    for color in [r.primary, r.secondary, r.tertiary, r.error] {
                        assert!(bg_ok(&Some(glass::tinted(&r, color, 1.6))));
                        assert!(ok(glass::tinted_rim(&r, color, 1.4)));
                        assert!(ok(glass::tinted_flat(&r, color, 1.0)));
                        assert!(bg_ok(&Some(glass::accent(color, false))));
                        assert!(bg_ok(&Some(glass::accent(color, true))));
                    }
                }
            }
        }
    }
}
