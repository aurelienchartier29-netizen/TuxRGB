//! The glass look (4.5): the same pages, controls and colour roles as
//! Material 3 Expressive, drawn as translucent glass over a soft glow of
//! the accent colour.
//!
//! * Window: the backdrop ([`backdrop`]), a deep (dark) or pale (light)
//!   background with three wide, soft halos of the primary, secondary and
//!   tertiary colours. A small still image stretched over the window:
//!   built once per theme, nothing redrawn while the interface is idle.
//! * Panels and controls: a light veil of white (more opaque in the light
//!   theme) with a slight sheen from the top, a hairline rim of light and
//!   a soft shadow ([`pane`]). The backdrop is calm enough for the veil to
//!   read as frosted glass without a real blur.
//! * Accent controls: a vivid gradient of the primary colour with a rim of
//!   light ([`accent`]).
//!
//! The look is read when the views are built ([`on`]); the app switches it
//! behind the fade-through of a whole-window transition, so one frame never
//! mixes both looks.

use super::{Roles, mix, with_alpha};
use iced::gradient::Linear;
use iced::{Background, Border, Color, Radians, Shadow, Vector};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static GLASS: AtomicBool = AtomicBool::new(false);

/// The interface is drawn in glass.
pub fn on() -> bool {
    GLASS.load(Ordering::Relaxed)
}

pub fn set(glass: bool) {
    GLASS.store(glass, Ordering::Relaxed);
}

/// Transparency of the glass, 0 (frosted, nearly opaque) to 1 (clear);
/// 0.5 by default. The app animates it (a spring) when the setting moves.
static TRANSPARENCY: AtomicU32 = AtomicU32::new(0x3F00_0000); // 0.5

pub fn transparency() -> f32 {
    f32::from_bits(TRANSPARENCY.load(Ordering::Relaxed))
}

pub fn set_transparency(t: f32) {
    TRANSPARENCY.store(t.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

/// How far a glass surface stands out from what is under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Large areas (page sections, lists): barely there.
    Low,
    /// Cards and panels.
    Mid,
    /// Controls and elements on a card.
    High,
}

const WHITE: Color = Color::WHITE;
const BLACK: Color = Color::BLACK;

/// How much of a glass surface shows: 1, or less while a whole component
/// fades (see [`Roles::faded`]: the roles carry the fade in their alpha).
fn shown(r: &Roles) -> f32 {
    r.on_surface.a
}

fn lum(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

/// How dark the theme is, 0 (light) to 1 (dark), read from the background:
/// continuous while the theme cross-fades, so the glass follows the fade
/// instead of jumping half-way.
pub fn darkness(r: &Roles) -> f32 {
    ((0.75 - lum(r.surface)) / 0.6).clamp(0.0, 1.0)
}

/// A value of the light theme, of the dark theme, or in between.
pub fn pick(r: &Roles, light: f32, dark: f32) -> f32 {
    light + (dark - light) * darkness(r)
}

/// The GPU renderer blends in linear light: a veil of white at 6 % over a
/// near-black background shows far more than the same veil blended in
/// sRGB (the software renderer, and what the eye expects from a design).
fn linear_blending() -> bool {
    static LINEAR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LINEAR.get_or_init(|| std::env::var("ICED_BACKEND").as_deref() != Ok("tiny-skia"))
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Alpha giving, once blended by the renderer, what `color` at `a` gives
/// blended in sRGB over the theme's background (the design value).
fn alpha_for(r: &Roles, color: Color, a: f32) -> f32 {
    if !linear_blending() {
        return a;
    }
    let b = pick(r, 0.90, 0.07);
    let c = lum(color);
    let (lb, lc) = (to_linear(b), to_linear(c));
    if (lc - lb).abs() < 0.02 {
        return a;
    }
    let want = to_linear(b + (c - b) * a.clamp(0.0, 1.0));
    ((want - lb) / (lc - lb)).clamp(0.0, 1.0)
}

/// Every component within 0..=1: the software renderer refuses (panics
/// on) a colour a rounding error puts at 1.0000001.
pub fn clean(c: Color) -> Color {
    let f = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    Color {
        r: f(c.r),
        g: f(c.g),
        b: f(c.b),
        a: f(c.a),
    }
}

/// `color` at the design opacity `a` (sRGB), faded with the component:
/// rims, wells, hover layers.
fn paint(r: &Roles, color: Color, a: f32) -> Color {
    let color = clean(Color { a: 1.0, ..color });
    clean(with_alpha(color, alpha_for(r, color, a) * shown(r)))
}

/// Colour of the frost that makes the glass less transparent: the panel
/// tone of the Material scheme (deep grey in the dark theme, white in the
/// light one).
fn frost_color(r: &Roles) -> Color {
    let opaque = |c: Color| Color { a: 1.0, ..c };
    mix(
        opaque(r.surface_container_lowest),
        opaque(r.surface_container),
        darkness(r),
    )
}

/// A glass panel layer: `color` at the design opacity `a` over the frost
/// of the transparency setting, as one colour (sRGB design values, then
/// converted for the renderer). Transparency 0.5 is the plain veil; lower,
/// frost builds up under it (up to nearly opaque); higher, the veil thins
/// out (clear glass, its rim still drawn).
fn panel(r: &Roles, color: Color, a: f32) -> Color {
    panel_at(r, color, a, transparency())
}

/// [`panel`] at the transparency `t`.
pub(crate) fn panel_at(r: &Roles, color: Color, a: f32, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let frost_a = if t < 0.5 { (0.5 - t) / 0.5 * 0.84 } else { 0.0 };
    let scale = if t > 0.5 {
        1.0 - (t - 0.5) / 0.5 * 0.7
    } else {
        1.0
    };
    let va = (a * scale).clamp(0.0, 1.0);
    let total = 1.0 - (1.0 - frost_a) * (1.0 - va);
    if total < 1e-4 {
        return Color::TRANSPARENT;
    }
    let f = frost_color(r);
    // (Clamped: rounding can give a hair more than 1.)
    let k = |fc: f32, vc: f32| ((fc * frost_a * (1.0 - va) + vc * va) / total).clamp(0.0, 1.0);
    let c = Color::from_rgb(k(f.r, color.r), k(f.g, color.g), k(f.b, color.b));
    paint(r, c, total)
}

/// Design opacity (sRGB) of the white veil of a level.
fn veil_design(r: &Roles, level: Level) -> f32 {
    match level {
        Level::Low => pick(r, 0.40, 0.035),
        Level::Mid => pick(r, 0.55, 0.06),
        Level::High => pick(r, 0.75, 0.10),
    }
}

/// Design opacity (sRGB) of the white veil of a level, at the default
/// transparency.
pub fn veil(r: &Roles, level: Level) -> f32 {
    veil_design(r, level)
}

/// Vertical gradient from `top` to `bottom`.
pub fn vertical(top: Color, bottom: Color) -> Background {
    Background::Gradient(
        Linear::new(Radians(std::f32::consts::PI))
            .add_stop(0.0, clean(top))
            .add_stop(1.0, clean(bottom))
            .into(),
    )
}

/// Fill of a glass surface: the white veil, a little brighter at the top.
pub fn fill(r: &Roles, level: Level) -> Background {
    let a = veil_design(r, level);
    let sheen = pick(r, 0.15, 0.03);
    vertical(panel(r, WHITE, (a + sheen).min(1.0)), panel(r, WHITE, a))
}

/// Flat colour equivalent of [`fill`] (its lower part): state layers, and
/// what the transitions fade into.
pub fn flat(r: &Roles, level: Level) -> Color {
    panel(r, WHITE, veil_design(r, level))
}

/// A glass panel of the design opacity `a` (buttons, fields).
pub fn white(r: &Roles, a: f32) -> Color {
    panel(r, WHITE, a)
}

/// A light veil at the design opacity `a`, with no frost (hover layers).
pub fn light(r: &Roles, a: f32) -> Color {
    paint(r, WHITE, a)
}

/// A black veil at the design opacity `a` (wells in the light theme).
pub fn shade(r: &Roles, a: f32) -> Color {
    paint(r, BLACK, a)
}

/// Glass look of the switch and slider tracks and knobs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    /// Track of a switch that is off, inactive part of a slider.
    pub well: Color,
    pub well_rim: Color,
    /// Track of a switch that is on, active part of a slider.
    pub accent: Color,
    /// The knob: a drop of white glass with a soft shadow.
    pub knob: Color,
    pub knob_rim: Color,
    pub knob_shadow: Color,
}

impl Control {
    /// The glass control colours, in the glass look only.
    pub fn of(r: &Roles) -> Option<Self> {
        on().then(|| Self::make(r))
    }

    pub(crate) fn make(r: &Roles) -> Self {
        {
            // A light well in the dark theme, a dark one in the light theme,
            // crossing over while the theme fades.
            let d = darkness(r);
            let well = mix(shade(r, 0.09), light(r, 0.14), d);
            let well_rim = mix(shade(r, 0.06), light(r, 0.12), d);
            Self {
                well,
                well_rim,
                accent: r.primary,
                knob: with_alpha(WHITE, shown(r)),
                knob_rim: with_alpha(WHITE, 0.9 * shown(r)),
                knob_shadow: with_alpha(BLACK, pick(r, 0.22, 0.45) * shown(r)),
            }
        }
    }
}

/// Hairline rim of light around a glass surface.
pub fn rim(r: &Roles, level: Level) -> Color {
    let a = match level {
        Level::Low => pick(r, 0.65, 0.07),
        Level::Mid => pick(r, 0.85, 0.11),
        Level::High => pick(r, 0.95, 0.17),
    };
    paint(r, WHITE, a)
}

/// Soft shadow under a glass surface (none for the large, low areas: they
/// lie on the backdrop).
pub fn shadow(r: &Roles, level: Level) -> Shadow {
    let (a, y, blur) = match level {
        Level::Low => return Shadow::default(),
        Level::Mid => (pick(r, 0.07, 0.28), 6.0, 22.0),
        Level::High => (pick(r, 0.10, 0.30), 3.0, 10.0),
    };
    Shadow {
        color: with_alpha(BLACK, a * shown(r)),
        offset: Vector::new(0.0, y),
        blur_radius: blur,
    }
}

/// Border of a glass surface with a radius.
pub fn border(r: &Roles, level: Level, radius: impl Into<iced::border::Radius>) -> Border {
    Border {
        color: rim(r, level),
        width: 1.0,
        radius: radius.into(),
    }
}

/// Thick glass (dialogs): nearly opaque, so that what is under the scrim
/// never competes with the text, with the rim and sheen of the others.
pub fn sheet(r: &Roles, radius: f32) -> iced::widget::container::Style {
    let base = Color {
        a: 0.94 * shown(r),
        ..r.surface_container_high
    };
    let top = Color {
        a: base.a,
        ..mix(
            Color {
                a: 1.0,
                ..r.surface_container_high
            },
            WHITE,
            pick(r, 0.3, 0.04),
        )
    };
    iced::widget::container::Style {
        text_color: Some(r.on_surface),
        background: Some(vertical(top, base)),
        border: border(r, Level::High, radius),
        shadow: Shadow {
            color: with_alpha(BLACK, pick(r, 0.18, 0.5) * shown(r)),
            offset: Vector::new(0.0, 12.0),
            blur_radius: 40.0,
        },
        snap: true,
    }
}

/// Glass tinted with a colour (selected items, coloured cards): the
/// colour shows through the veil, its rim catches the light.
pub fn tinted(r: &Roles, color: Color, strength: f32) -> Background {
    let (c, a) = tint(r, color, strength);
    let top = mix(c, WHITE, pick(r, 0.20, 0.07));
    vertical(panel(r, top, (a + 0.03).min(1.0)), panel(r, c, a))
}

/// Colour and design opacity of a tinted glass: in the dark theme the
/// colour alone, in the light one the white veil with the colour in it.
fn tint(r: &Roles, color: Color, strength: f32) -> (Color, f32) {
    let color = Color { a: 1.0, ..color };
    let d = darkness(r);
    let a_dark = (0.22 * strength).min(1.0);
    let a_tint = (0.16 * strength).min(1.0);
    let a_light = 0.55 + 0.45 * a_tint;
    let c_light = mix(WHITE, color, a_tint / a_light);
    (mix(c_light, color, d), a_light + (a_dark - a_light) * d)
}

/// Flat colour of [`tinted`] (half-way down its sheen).
pub fn tinted_flat(r: &Roles, color: Color, strength: f32) -> Color {
    let (c, a) = tint(r, color, strength);
    let mid = mix(c, WHITE, pick(r, 0.10, 0.035));
    panel(r, mid, (a + 0.015).min(1.0))
}

/// Rim of a tinted glass surface.
pub fn tinted_rim(r: &Roles, color: Color, strength: f32) -> Color {
    let a = (pick(r, 0.55, 0.50) * strength).min(1.0);
    let c = mix(Color { a: 1.0, ..color }, WHITE, pick(r, 0.0, 0.30));
    paint(r, c, a)
}

/// Vivid accent surface (filled buttons, the power button on): a gradient
/// of `color`, lighter at the top.
pub fn accent(color: Color, pressed: bool) -> Background {
    let (top, bottom) = if pressed {
        (mix(color, BLACK, 0.04), mix(color, BLACK, 0.14))
    } else {
        (mix(color, WHITE, 0.18), color)
    };
    // `vertical` keeps the components within range.
    vertical(top, bottom)
}

/// Glow of an accent surface under the pointer.
pub fn glow(color: Color, strength: f32) -> Shadow {
    Shadow {
        color: clean(with_alpha(color, 0.45 * strength.clamp(0.0, 1.0))),
        offset: Vector::new(0.0, 2.0),
        blur_radius: 14.0,
    }
}

/// The roles of the view being built (see [`set_view_roles`]). The views
/// are built on the interface thread only: never contended.
static VIEW_ROLES: std::sync::Mutex<Option<Roles>> = std::sync::Mutex::new(None);

/// The roles the view is built with, for the transition wrappers that only
/// receive a colour (set at the start of each view).
pub fn set_view_roles(r: Roles) {
    if let Ok(mut v) = VIEW_ROLES.lock() {
        *v = Some(r);
    }
}

pub fn view_roles() -> Option<Roles> {
    VIEW_ROLES.lock().ok().and_then(|v| *v)
}

/// What a transition veil fades into on a surface of the colour `under`
/// (a role colour of `r`): the glass layer of that surface, flat, or none
/// on the page itself (the backdrop alone).
pub fn layer_under(r: &Roles, under: Color) -> Option<Color> {
    let same = |c: Color| {
        (c.r - under.r).abs() < 0.002
            && (c.g - under.g).abs() < 0.002
            && (c.b - under.b).abs() < 0.002
    };
    if same(r.surface) {
        None
    } else if same(r.primary_container) {
        Some(tinted_flat(r, r.primary, 1.0))
    } else if same(r.secondary_container) {
        Some(tinted_flat(r, r.secondary, 1.0))
    } else if same(r.tertiary_container) {
        Some(tinted_flat(r, r.tertiary, 1.0))
    } else if same(r.error_container) {
        Some(tinted_flat(r, r.error, 1.0))
    } else if same(r.surface_container_lowest) || same(r.surface_container_low) {
        Some(flat(r, Level::Low))
    } else if same(r.surface_container_highest) {
        Some(flat(r, Level::High))
    } else {
        Some(flat(r, Level::Mid))
    }
}

/// Window background of the glass look: `base`, with three soft halos.
pub mod backdrop {
    use super::super::Roles;
    use iced::Color;
    use iced::widget::image::Handle;

    /// Small: the halos have no detail, the GPU stretches it smoothly.
    pub const W: usize = 192;
    pub const H: usize = 120;

    /// Colours the backdrop is made of (rebuilt only when they change).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Key {
        base: [u8; 3],
        halos: [[u8; 3]; 3],
        /// Darkness of the theme, 0..=255 (continuous during a fade).
        dark: u8,
    }

    fn rgb8(c: Color) -> [u8; 3] {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(c.r), q(c.g), q(c.b)]
    }

    /// Background colour of the glass look: deeper than the Material
    /// surface in the dark themes (black stays black), a little greyer in
    /// the light theme so that white glass stands out from it.
    pub fn base(r: &Roles) -> Color {
        let opaque = |c: Color| Color { a: 1.0, ..c };
        let dark = super::mix(opaque(r.surface), Color::BLACK, 0.45);
        let light = super::mix(opaque(r.surface), opaque(r.surface_container_highest), 0.55);
        super::mix(light, dark, super::darkness(r))
    }

    pub fn key(r: &Roles) -> Key {
        let opaque = |c: Color| Color { a: 1.0, ..c };
        Key {
            base: rgb8(base(r)),
            // The container tones: deep colours in the dark themes, pastel
            // ones in the light theme.
            halos: [
                rgb8(opaque(r.primary_container)),
                rgb8(opaque(r.tertiary_container)),
                rgb8(opaque(r.secondary_container)),
            ],
            dark: (super::darkness(r) * 255.0).round() as u8,
        }
    }

    /// One halo: centre and radius in window fractions (x over the width,
    /// radius over the diagonal), strength in the dark and light themes.
    struct Halo {
        x: f32,
        y: f32,
        radius: f32,
        dark: f32,
        light: f32,
    }

    const HALOS: [Halo; 3] = [
        // Primary, top left, behind the navigation and the page title.
        Halo {
            x: 0.10,
            y: 0.0,
            radius: 0.60,
            dark: 0.85,
            light: 0.80,
        },
        // Tertiary, bottom right.
        Halo {
            x: 0.95,
            y: 1.0,
            radius: 0.62,
            dark: 0.70,
            light: 0.65,
        },
        // Secondary, a faint light across the middle right.
        Halo {
            x: 0.68,
            y: 0.30,
            radius: 0.42,
            dark: 0.30,
            light: 0.35,
        },
    ];

    /// RGBA pixels of the backdrop for `key` (opaque). Mixed in sRGB, as
    /// the eye sees it: a halo fades out evenly.
    pub fn pixels(key: &Key) -> Vec<u8> {
        let f = |v: u8| v as f32 / 255.0;
        let srgb = |c: f32| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let base = key.base.map(f);
        let halos: Vec<([f32; 3], &Halo)> = key
            .halos
            .iter()
            .zip(HALOS.iter())
            .map(|(c, h)| (c.map(f), h))
            .collect();
        // Aspect of a typical window: halos stay round on screen.
        let aspect = 1.6_f32;
        let diag = (aspect * aspect + 1.0).sqrt();
        let mut out = Vec::with_capacity(W * H * 4);
        for j in 0..H {
            let y = (j as f32 + 0.5) / H as f32;
            for i in 0..W {
                let x = (i as f32 + 0.5) / W as f32;
                let mut px = base;
                for (c, h) in &halos {
                    let dx = (x - h.x) * aspect;
                    let dy = y - h.y;
                    let d = (dx * dx + dy * dy).sqrt() / (h.radius * diag);
                    if d < 1.0 {
                        // Smooth falloff, no edge.
                        let dk = key.dark as f32 / 255.0;
                        let f = (1.0 - d * d).powi(2) * (h.light + (h.dark - h.light) * dk);
                        for k in 0..3 {
                            px[k] += (c[k] - px[k]) * f;
                        }
                    }
                }
                out.extend_from_slice(&[srgb(px[0]), srgb(px[1]), srgb(px[2]), 255]);
            }
        }
        out
    }

    pub fn image(key: &Key) -> Handle {
        Handle::from_rgba(W as u32, H as u32, pixels(key))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BREEZE_ACCENT, Roles};
    use super::*;
    use crate::config::SchemeVariant;

    /// (iced checks the components too, in this kind of build.)
    #[test]
    fn colours_stay_in_range_at_every_transparency() {
        for dark in [false, true] {
            let r = Roles::generate(BREEZE_ACCENT, dark, SchemeVariant::Vibrant);
            for color in [WHITE, BLACK, r.primary, r.surface, r.error] {
                for t in 0..=100 {
                    for a in 0..=100 {
                        let c = panel_at(&r, color, a as f32 / 100.0, t as f32 / 100.0);
                        for v in [c.r, c.g, c.b, c.a] {
                            assert!((0.0..=1.0).contains(&v), "{color:?} {a} {t}: {c:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_backdrop_is_calm_and_follows_the_theme() {
        for dark in [false, true] {
            let r = Roles::generate(BREEZE_ACCENT, dark, SchemeVariant::Vibrant);
            let px = backdrop::pixels(&backdrop::key(&r));
            assert_eq!(px.len(), backdrop::W * backdrop::H * 4);
            let lum = |i: usize| {
                (px[i * 4] as f32 * 0.2126
                    + px[i * 4 + 1] as f32 * 0.7152
                    + px[i * 4 + 2] as f32 * 0.0722)
                    / 255.0
            };
            let n = backdrop::W * backdrop::H;
            let (min, max) = (0..n)
                .map(lum)
                .fold((1.0f32, 0.0f32), |(a, b), l| (a.min(l), b.max(l)));
            if dark {
                // Deep everywhere: light text stays readable on any part.
                assert!(max < 0.35, "{max}");
            } else {
                // Pale everywhere: dark text stays readable.
                assert!(min > 0.6, "{min}");
            }
            // The halos show.
            assert!(max - min > 0.03, "{min} {max}");
            // Neighbouring pixels are close: no visible step once stretched.
            for j in 0..backdrop::H {
                for i in 1..backdrop::W {
                    let a = lum(j * backdrop::W + i);
                    let b = lum(j * backdrop::W + i - 1);
                    assert!((a - b).abs() < 0.02);
                }
            }
        }
    }

    #[test]
    fn text_stays_readable_on_glass() {
        fn contrast(a: Color, b: Color) -> f32 {
            let l = |c: Color| super::super::from_iced(c).luminance() + 0.05;
            let (la, lb) = (l(a), l(b));
            la.max(lb) / la.min(lb)
        }
        // A glass card over the brightest part of the backdrop.
        for dark in [false, true] {
            for seed in [
                BREEZE_ACCENT,
                tuxrgb_core::Rgb::new(233, 30, 99),
                tuxrgb_core::Rgb::new(255, 235, 59),
            ] {
                let r = Roles::generate(seed, dark, SchemeVariant::Vibrant);
                let px = backdrop::pixels(&backdrop::key(&r));
                let brightest = px
                    .chunks(4)
                    .map(|p| Color::from_rgb8(p[0], p[1], p[2]))
                    .max_by(|a, b| {
                        let l = |c: &Color| c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722;
                        l(a).total_cmp(&l(b))
                    })
                    .unwrap();
                let darkest = px
                    .chunks(4)
                    .map(|p| Color::from_rgb8(p[0], p[1], p[2]))
                    .min_by(|a, b| {
                        let l = |c: &Color| c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722;
                        l(a).total_cmp(&l(b))
                    })
                    .unwrap();
                for under in [brightest, darkest] {
                    for level in [Level::Low, Level::Mid, Level::High] {
                        let glass = mix(under, Color::WHITE, veil(&r, level));
                        assert!(contrast(r.on_surface, glass) >= 4.5, "{dark} {level:?}");
                        assert!(
                            contrast(r.on_surface_variant, glass) >= 3.0,
                            "{dark} {level:?}"
                        );
                    }
                }
            }
        }
    }
}
