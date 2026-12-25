//! Widget styles implementing M3 Expressive on top of iced.
//!
//! Each function returns a closure capturing the (cheap, `Copy`) colour roles
//! so it can be passed straight to `.style(...)`.

use super::glass::{self, Level};
use super::tokens::shape;
use super::{Roles, faded, light, mix, with_alpha};
use iced::border::Radius;
use iced::widget::button as w_button;
use iced::widget::button::Status;
use iced::widget::container;
use iced::{Background, Border, Color, Shadow, Theme};

/// M3 state layer opacities.
const HOVER: f32 = 0.08;
const PRESS: f32 = 0.12;

fn layer(base: Color, on: Color, status: Status) -> Color {
    match status {
        Status::Hovered => mix(base, on, HOVER),
        Status::Pressed => mix(base, on, PRESS),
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
    light::shadow(
        with_alpha(r.shadow, if r.dark { a * 1.8 } else { a }),
        y,
        blur,
    )
}

/// Expressive shape morph: pill at rest, squarer while pressed.
fn morph_radius(status: Status, rest: f32, pressed: f32) -> Radius {
    if status == Status::Pressed {
        pressed.into()
    } else {
        rest.into()
    }
}

/// The pointer is over it, or presses it.
fn hot(status: Status) -> bool {
    matches!(status, Status::Hovered | Status::Pressed)
}

/// Background of a control under the pointer: its own colour, or nothing,
/// under a layer of the colour of its content.
fn state_layer(bg: Option<Color>, content: Color, status: Status) -> Color {
    match (bg, status) {
        (Some(bg), _) => layer(bg, content, status),
        (None, Status::Hovered) => with_alpha(content, HOVER),
        (None, Status::Pressed) => with_alpha(content, PRESS),
        (None, _) => Color::TRANSPARENT,
    }
}

fn rounded(radius: impl Into<Radius>) -> Border {
    Border {
        radius: radius.into(),
        ..Border::default()
    }
}

fn outlined(color: Color, width: f32, radius: impl Into<Radius>) -> Border {
    Border {
        color,
        width,
        radius: radius.into(),
    }
}

/// A control that lies flat on its surface.
fn flat(background: Option<Background>, text_color: Color, border: Border) -> w_button::Style {
    w_button::Style {
        background,
        text_color,
        border,
        shadow: Shadow::default(),
        snap: true,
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

pub fn button(r: Roles, kind: ButtonKind) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            return glass_button(&r, kind, status);
        }
        let (bg, fg) = match kind {
            ButtonKind::Filled => (Some(r.primary), r.on_primary),
            ButtonKind::Tonal => (Some(r.secondary_container), r.on_secondary_container),
            ButtonKind::Outlined | ButtonKind::Text => (None, r.primary),
            ButtonKind::Danger => (Some(r.error), r.on_error),
        };
        let (line, width) = if kind == ButtonKind::Outlined {
            (r.outline_variant, 1.0)
        } else {
            (Color::TRANSPARENT, 0.0)
        };
        if status == Status::Disabled {
            let bg = disabled_bg(&r);
            let line = if width > 0.0 { bg } else { line };
            return flat(
                (!matches!(kind, ButtonKind::Outlined | ButtonKind::Text)).then_some(bg.into()),
                disabled_fg(&r),
                outlined(line, width, shape::FULL),
            );
        }
        let lifted = status == Status::Hovered && bg.is_some();
        w_button::Style {
            shadow: elevation(&r, u8::from(lifted)),
            ..flat(
                Some(state_layer(bg, fg, status).into()),
                fg,
                outlined(
                    line,
                    width,
                    morph_radius(status, shape::FULL, shape::MEDIUM),
                ),
            )
        }
    }
}

/// Glass button: a vivid capsule for the main actions, a glass capsule for
/// the others; light, not a shape morph, answers the pointer.
fn glass_button(r: &Roles, kind: ButtonKind, status: Status) -> w_button::Style {
    let radius = shape::FULL;
    if status == Status::Disabled {
        let (background, border) = match kind {
            ButtonKind::Text => (None, Border::default()),
            _ => (
                Some(glass::flat(r, Level::Low).into()),
                glass::border(r, Level::Low, radius),
            ),
        };
        return flat(background, disabled_fg(r), border);
    }
    let pressed = status == Status::Pressed;
    match kind {
        ButtonKind::Filled | ButtonKind::Danger => {
            let (color, fg) = if kind == ButtonKind::Danger {
                (r.error, r.on_error)
            } else {
                (r.primary, r.on_primary)
            };
            let (color, glow) = if status == Status::Hovered {
                (mix(color, Color::WHITE, 0.06), 1.0)
            } else {
                (color, 0.35)
            };
            let rim = glass::light(r, glass::pick(r, 0.45, 0.30));
            w_button::Style {
                shadow: glass::glow(color, glow),
                ..flat(
                    Some(glass::accent(color, pressed)),
                    fg,
                    outlined(rim, 1.0, radius),
                )
            }
        }
        ButtonKind::Tonal | ButtonKind::Outlined => {
            let (level, fg, shadow) = if kind == ButtonKind::Tonal {
                (Level::High, r.on_surface, glass::shadow(r, Level::High))
            } else {
                (Level::Low, r.primary, Shadow::default())
            };
            let lit = match status {
                Status::Pressed => 0.10,
                Status::Hovered => 0.06,
                _ => 0.0,
            };
            let a = glass::veil(r, level) + lit;
            let sheen = glass::pick(r, 0.10, 0.04);
            let fill = glass::vertical(
                glass::white(r, (a + sheen).min(1.0)),
                glass::white(r, a.min(1.0)),
            );
            w_button::Style {
                shadow,
                ..flat(Some(fill), fg, glass::border(r, Level::High, radius))
            }
        }
        ButtonKind::Text => {
            let lit = glass::light(r, if pressed { 0.12 } else { 0.07 });
            flat(
                hot(status).then_some(lit.into()),
                r.primary,
                rounded(radius),
            )
        }
    }
}

/// Floating action button (M3 Expressive: 20 dp squircle, 12 dp pressed).
pub fn fab(r: Roles, on: bool) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    let kind = if on {
        ButtonKind::Filled
    } else {
        ButtonKind::Tonal
    };
    move |theme, status| {
        let mut s = button(r, kind)(theme, status);
        let hovered = status == Status::Hovered;
        if g {
            // A glass disc, lit with the accent colour while the LEDs are on.
            if on && !hovered {
                s.shadow = glass::glow(r.primary, 0.7);
            }
            return s;
        }
        s.border.radius = if status == Status::Pressed {
            shape::MEDIUM.into()
        } else {
            shape::LARGE_INCREASED.into()
        };
        s.shadow = elevation(&r, if hovered { 3 } else { 2 });
        s
    }
}

/// Standard / toggle icon button (40 dp, round → squircle when selected).
pub fn icon_button(r: Roles, selected: bool) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g && selected {
            return glass_button(&r, ButtonKind::Filled, status);
        }
        let (bg, fg) = if selected {
            (Some(r.primary), r.on_primary)
        } else {
            (None, r.on_surface_variant)
        };
        let ink = if status == Status::Disabled {
            disabled_fg(&r)
        } else {
            fg
        };
        if g {
            return if hot(status) {
                let fill = glass::flat(&r, Level::High);
                let border = glass::border(&r, Level::High, shape::FULL);
                flat(Some(fill.into()), ink, border)
            } else {
                flat(None, ink, rounded(shape::FULL))
            };
        }
        let radius = if selected {
            shape::MEDIUM.into()
        } else {
            morph_radius(status, shape::FULL, shape::MEDIUM)
        };
        let fill = state_layer(bg, fg, status);
        flat(Some(fill.into()), ink, rounded(radius))
    }
}

/// Navigation rail destination; the indicator pill is drawn by the caller.
pub fn nav_item(r: Roles) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        // Hover / press state layer (faded in by the motion button).
        let lit = match status {
            Status::Hovered => 0.06,
            Status::Pressed => 0.1,
            _ => 0.0,
        };
        let shown = lit > 0.0;
        if g {
            let fill = glass::light(&r, lit * glass::pick(&r, 4.0, 1.0));
            let rim = if shown {
                glass::rim(&r, Level::Low)
            } else {
                Color::TRANSPARENT
            };
            return flat(
                shown.then_some(fill.into()),
                r.on_surface_variant,
                outlined(rim, 1.0, shape::LARGE),
            );
        }
        flat(
            shown.then_some(with_alpha(r.on_surface, lit).into()),
            r.on_surface_variant,
            rounded(shape::LARGE),
        )
    }
}

/// Item of a navigation list inside a page (M3 navigation drawer): the
/// selected one on a full secondary-container pill.
pub fn drawer_item(r: Roles, selected: bool) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        let hot = hot(status);
        if g {
            let (fill, fg, rim) = if selected {
                (
                    Some(glass::tinted(&r, r.primary, if hot { 1.3 } else { 1.0 })),
                    r.on_surface,
                    glass::tinted_rim(&r, r.primary, 1.0),
                )
            } else if hot {
                (
                    Some(glass::flat(&r, Level::Mid).into()),
                    r.on_surface_variant,
                    glass::rim(&r, Level::Low),
                )
            } else {
                (None, r.on_surface_variant, Color::TRANSPARENT)
            };
            return flat(fill, fg, outlined(rim, 1.0, shape::FULL));
        }
        let (fill, fg) = if selected {
            let fg = r.on_secondary_container;
            (layer(r.secondary_container, fg, status), fg)
        } else {
            (
                state_layer(None, r.on_surface, status),
                r.on_surface_variant,
            )
        };
        flat(Some(fill.into()), fg, rounded(shape::FULL))
    }
}

/// Fill and content colour of a glass choice (chip, segment): lit with the
/// accent colour once `selected`, the more the pointer is on it.
fn glass_choice(r: &Roles, selected: bool, hot: bool, tint: [f32; 2]) -> (Background, Color) {
    if selected {
        let strength = tint[usize::from(hot)];
        (glass::tinted(r, r.primary, strength), r.on_surface)
    } else {
        let level = if hot { Level::High } else { Level::Low };
        (glass::flat(r, level).into(), r.on_surface_variant)
    }
}

/// Filter / selection chip.
pub fn chip(r: Roles, selected: bool) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        if g {
            let (fill, fg) = glass_choice(&r, selected, hot(status), [1.15, 1.4]);
            let rim = if selected {
                glass::tinted_rim(&r, r.primary, 1.0)
            } else {
                glass::rim(&r, Level::Mid)
            };
            return flat(Some(fill), fg, outlined(rim, 1.0, shape::FULL));
        }
        let (bg, fg, border) = if selected {
            (
                Some(r.secondary_container),
                r.on_secondary_container,
                rounded(shape::SMALL),
            )
        } else {
            (
                None,
                r.on_surface_variant,
                outlined(r.outline_variant, 1.0, shape::SMALL),
            )
        };
        flat(Some(state_layer(bg, fg, status).into()), fg, border)
    }
}

/// Where a segment stands in its group.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub first: bool,
    pub last: bool,
}

impl Place {
    /// The `i`th of `n`.
    pub fn of(i: usize, n: usize) -> Self {
        Self {
            first: i == 0,
            last: i + 1 == n,
        }
    }

    /// Full outer corners, `inner` ones on the sides that touch.
    fn corners(self, inner: f32) -> Radius {
        let left = if self.first { shape::FULL } else { inner };
        let right = if self.last { shape::FULL } else { inner };
        Radius {
            top_left: left,
            bottom_left: left,
            top_right: right,
            bottom_right: right,
        }
    }
}

/// Segment of a connected button group (M3 Expressive): outer corners are
/// full, inner corners small; the selected segment becomes a full pill.
/// `raised`: on a card already at `surface_container_high`, the unselected
/// ones are one step higher, so they still show.
pub fn segment(
    r: Roles,
    selected: bool,
    place: Place,
    raised: bool,
) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    let idle = if raised {
        r.surface_container_highest
    } else {
        r.surface_container_high
    };
    move |_, status| {
        let corners = |inner| {
            if selected {
                Radius::new(shape::FULL)
            } else {
                place.corners(inner)
            }
        };
        if g {
            // Glass capsules side by side; the selected one lit with the
            // accent colour.
            let (fill, fg) = glass_choice(&r, selected, hot(status), [1.35, 1.6]);
            let rim = if selected {
                glass::tinted_rim(&r, r.primary, 1.2)
            } else {
                glass::rim(&r, Level::Low)
            };
            return flat(Some(fill), fg, outlined(rim, 1.0, corners(shape::SMALL)));
        }
        let (bg, fg) = if selected {
            (r.secondary_container, r.on_secondary_container)
        } else {
            (idle, r.on_surface_variant)
        };
        let inner = if status == Status::Pressed {
            shape::SMALL
        } else {
            shape::EXTRA_SMALL
        };
        flat(
            Some(layer(bg, fg, status).into()),
            fg,
            rounded(corners(inner)),
        )
    }
}

/// Selectable card (effect gallery, device list).
pub fn card_button(
    r: Roles,
    selected: bool,
    morph: f32,
) -> impl Fn(&Theme, Status) -> w_button::Style {
    let g = glass::on();
    move |_, status| {
        // Selected cards morph from 16 dp to 32 dp corners (spring driven).
        let radius = shape::LARGE + (shape::EXTRA_LARGE_INCREASED - shape::LARGE) * morph;
        if g {
            let hot = hot(status);
            let level = if hot { Level::High } else { Level::Mid };
            let (fill, rim, width) = if selected {
                (
                    glass::tinted(&r, r.primary, if hot { 1.25 } else { 1.0 }),
                    glass::tinted_rim(&r, r.primary, 1.4),
                    1.5,
                )
            } else {
                (glass::fill(&r, level), glass::rim(&r, level), 1.0)
            };
            return w_button::Style {
                shadow: glass::shadow(&r, if hot { Level::Mid } else { Level::Low }),
                ..flat(Some(fill), r.on_surface, outlined(rim, width, radius))
            };
        }
        let (bg, fg, border) = if selected {
            (
                r.primary_container,
                r.on_primary_container,
                outlined(with_alpha(r.primary, 0.6), 2.0, radius),
            )
        } else {
            (r.surface_container_high, r.on_surface, rounded(radius))
        };
        let lift = if status == Status::Hovered { 2 } else { 0 };
        w_button::Style {
            shadow: elevation(&r, lift),
            ..flat(Some(layer(bg, fg, status).into()), fg, border)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
            background: Some(bg.into()),
            border: rounded(radius),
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
        border: outlined(glass::tinted_rim(r, color, 1.0), 1.0, radius),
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
            border: outlined(with_alpha(Color::WHITE, 0.14), 1.0, radius),
            shadow: glass::shadow(r, Level::Mid),
            snap: true,
        },
    }
}

/// Colours of a surface tone. Glass: the text colour is the neutral one
/// (see [`glass_card`]), the background an opaque stand-in.
pub fn surface_colors(r: &Roles, s: Surface) -> (Color, Color) {
    let (bg, fg) = match s {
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
    };
    if glass::on() && s != Surface::Inverse {
        return (bg, r.on_surface);
    }
    (bg, fg)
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
    let a = amount.clamp(0.0, 1.0);
    move |_| {
        let (ink, fill, border) = if g {
            // A drop of tinted glass under the selected destination.
            let rim = faded(glass::tinted_rim(&r, r.primary, 1.3), a);
            (
                r.on_surface,
                glass::fading(glass::tinted(&r, r.primary, 1.5), a),
                outlined(rim, 1.0, shape::FULL),
            )
        } else {
            (
                r.on_secondary_container,
                with_alpha(r.secondary_container, a).into(),
                rounded(shape::FULL),
            )
        };
        container::Style {
            text_color: Some(mix(r.on_surface_variant, ink, a)),
            background: Some(fill),
            border,
            ..container::Style::default()
        }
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
        border: ring.map_or_else(|| rounded(radius), |c| outlined(c, 3.0, radius)),
        ..container::Style::default()
    }
}

/// Gradient thumbnail of an effect.
pub fn gradient_thumb(
    colors: &[Color],
    radius: f32,
) -> impl Fn(&Theme) -> container::Style + use<> {
    let gradient = super::light::ramp_through(colors).into_iter().fold(
        iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2),
        |g, (at, color)| g.add_stop(at, color),
    );
    move |_| container::Style {
        background: Some(Background::Gradient(gradient.into())),
        border: rounded(radius),
        ..container::Style::default()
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
        use Status::*;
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
