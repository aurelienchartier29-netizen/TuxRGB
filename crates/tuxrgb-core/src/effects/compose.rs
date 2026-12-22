//! "Composition" (TuxRGB 4.3): the effect AI effects are made of.
//!
//! A base layer (a solid colour, a gradient, waves, plasma, flames, veils,
//! ripples or a spiral) with a motion (breathing, pulse, flicker, strobe,
//! colour cycle), over a background, and up to two patterns drawn on top
//! (stars, rain, comets, a scanner, fireflies, bubbles, lightning, sparks).
//! The AI picks the layers and their settings; every layer is a small,
//! stateless function of the LED position and the time, like the other
//! effects, and the heaviest layers are bounded (a few fireflies or
//! bubbles, only the nearest ones computed), so a composition costs about
//! what a built-in effect costs.

use super::render::{FrameContext, hash, led_seed, noise2, smoothstep, unit};
use super::{DIRECTIONS, EffectKind, EffectParams, ParamDefault, ParamKind, ParamSpec};
use crate::color::Rgb;
use crate::layout::{LedPoint, SCENE_ASPECT};
use std::f32::consts::{PI, TAU};

const KIND: EffectKind = EffectKind::Composition;

pub const BASES: &[&str] = &[
    "Aucune",
    "Couleur unie",
    "Dégradé",
    "Vagues",
    "Plasma",
    "Flammes",
    "Voiles",
    "Ondes",
    "Spirale",
];
pub const MOTIONS: &[&str] = &[
    "Aucune",
    "Respiration",
    "Pulsation",
    "Vacillement",
    "Stroboscope",
    "Cycle de couleurs",
];
pub const PATTERNS: &[&str] = &[
    "Aucun",
    "Étoiles",
    "Pluie",
    "Comète",
    "Scanner",
    "Lucioles",
    "Bulles",
    "Éclairs",
    "Étincelles",
];
/// Directions of a pattern: "Automatique" is its natural one (rain falls,
/// a comet crosses from left to right), then [`DIRECTIONS`].
pub const PATTERN_DIRECTIONS: &[&str] = &[
    "Automatique",
    "Gauche → droite",
    "Droite → gauche",
    "Haut → bas",
    "Bas → haut",
    "Diagonale",
    "Depuis le centre",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    None,
    Solid,
    Gradient,
    Wave,
    Plasma,
    Flames,
    Veils,
    Ripples,
    Spiral,
}

impl Base {
    fn from_index(i: usize) -> Self {
        [
            Self::None,
            Self::Solid,
            Self::Gradient,
            Self::Wave,
            Self::Plasma,
            Self::Flames,
            Self::Veils,
            Self::Ripples,
            Self::Spiral,
        ]
        .get(i)
        .copied()
        .unwrap_or(Self::None)
    }

    /// Covers every LED: the background does not show.
    pub fn covers(self) -> bool {
        matches!(
            self,
            Self::Solid | Self::Gradient | Self::Wave | Self::Plasma | Self::Spiral
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    None,
    Breathe,
    Pulse,
    Flicker,
    Strobe,
    Cycle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    None,
    Stars,
    Rain,
    Comet,
    Scanner,
    Fireflies,
    Bubbles,
    Lightning,
    Sparks,
}

impl Pattern {
    fn from_index(i: usize) -> Self {
        [
            Self::None,
            Self::Stars,
            Self::Rain,
            Self::Comet,
            Self::Scanner,
            Self::Fireflies,
            Self::Bubbles,
            Self::Lightning,
            Self::Sparks,
        ]
        .get(i)
        .copied()
        .unwrap_or(Self::None)
    }

    fn directional(self) -> bool {
        matches!(self, Self::Rain | Self::Comet | Self::Scanner)
    }
}

const fn color(key: &'static str, label: &'static str, c: Rgb) -> ParamSpec {
    ParamSpec {
        key,
        label,
        kind: ParamKind::Color,
        default: ParamDefault::Color(c),
    }
}

const fn range(
    key: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    step: f32,
    default: f32,
) -> ParamSpec {
    ParamSpec {
        key,
        label,
        kind: ParamKind::Range { min, max, step },
        default: ParamDefault::Number(default),
    }
}

const fn choice(
    key: &'static str,
    label: &'static str,
    options: &'static [&'static str],
    default: &'static str,
) -> ParamSpec {
    ParamSpec {
        key,
        label,
        kind: ParamKind::Choice(options),
        default: ParamDefault::Choice(default),
    }
}

const fn toggle(key: &'static str, label: &'static str) -> ParamSpec {
    ParamSpec {
        key,
        label,
        kind: ParamKind::Toggle,
        default: ParamDefault::Toggle(false),
    }
}

/// Settings of one pattern (`n` = 1 or 2).
macro_rules! pattern_params {
    ($n:literal, $default:literal) => {
        [
            choice(concat!("pattern", $n), "Type", PATTERNS, $default),
            color(
                concat!("pattern", $n, "_color"),
                "Couleur",
                Rgb::new(255, 190, 120),
            ),
            toggle(concat!("pattern", $n, "_rainbow"), "Multicolore"),
            range(
                concat!("pattern", $n, "_speed"),
                "Vitesse",
                0.05,
                3.0,
                0.05,
                1.0,
            ),
            range(
                concat!("pattern", $n, "_amount"),
                "Quantité",
                0.05,
                1.0,
                0.05,
                0.4,
            ),
            range(
                concat!("pattern", $n, "_size"),
                "Taille",
                0.3,
                3.0,
                0.1,
                1.0,
            ),
            choice(
                concat!("pattern", $n, "_direction"),
                "Direction",
                PATTERN_DIRECTIONS,
                "Automatique",
            ),
        ]
    };
}

const BASE_PARAMS: [ParamSpec; 10] = [
    choice("base", "Type", BASES, "Vagues"),
    color("base_a", "Couleur 1", Rgb::new(20, 60, 255)),
    color("base_b", "Couleur 2", Rgb::new(140, 40, 255)),
    color("base_c", "Couleur 3", Rgb::new(0, 230, 255)),
    toggle("base_rainbow", "Arc-en-ciel"),
    range("base_speed", "Vitesse", 0.05, 3.0, 0.05, 1.0),
    range("base_scale", "Taille des motifs", 0.3, 3.0, 0.1, 1.0),
    choice("base_direction", "Direction", DIRECTIONS, "Gauche → droite"),
    choice("motion", "Animation", MOTIONS, "Aucune"),
    range("motion_speed", "Rythme", 0.1, 3.0, 0.05, 1.0),
];
const PATTERN1: [ParamSpec; 7] = pattern_params!("1", "Aucun");
const PATTERN2: [ParamSpec; 7] = pattern_params!("2", "Aucun");

/// The settings of a composition, in the order the page shows them.
pub const PARAMS: &[ParamSpec] = &{
    let mut all = [BASE_PARAMS[0]; 25];
    let mut i = 0;
    while i < 10 {
        all[i] = BASE_PARAMS[i];
        i += 1;
    }
    all[10] = color("background", "Fond", Rgb::new(4, 6, 26));
    let mut j = 0;
    while j < 7 {
        all[11 + j] = PATTERN1[j];
        all[18 + j] = PATTERN2[j];
        j += 1;
    }
    all
};

pub fn base_of(params: &EffectParams) -> Base {
    Base::from_index(params.choice(KIND, "base"))
}

pub fn pattern_of(params: &EffectParams, n: usize) -> Pattern {
    Pattern::from_index(params.choice(KIND, if n == 1 { "pattern1" } else { "pattern2" }))
}

/// Something changes over time: otherwise the engine draws it once (a
/// static colour costs what Static costs).
pub fn moves(params: &EffectParams) -> bool {
    let still_base = match base_of(params) {
        Base::None => true,
        Base::Solid => !params.toggle(KIND, "base_rainbow"),
        _ => false,
    };
    let motion = base_of(params) != Base::None && params.choice(KIND, "motion") != 0;
    !still_base
        || motion
        || pattern_of(params, 1) != Pattern::None
        || pattern_of(params, 2) != Pattern::None
}

/// A heading before this setting on the Effects page.
pub fn section(key: &str) -> Option<&'static str> {
    match key {
        "base" => Some("Base"),
        "background" => Some("Fond"),
        "pattern1" => Some("Motif 1"),
        "pattern2" => Some("Motif 2"),
        _ => None,
    }
}

/// The setting matters for this composition (the page hides the others:
/// the colours of a pattern that is not there, the background under a
/// layer that covers it…).
pub fn shown(params: &EffectParams, key: &str) -> bool {
    let base = base_of(params);
    let base_rainbow = params.toggle(KIND, "base_rainbow");
    if let Some(rest) = key.strip_prefix("pattern") {
        let n = if rest.starts_with('1') { 1 } else { 2 };
        let pattern = pattern_of(params, n);
        let setting = rest.get(1..).unwrap_or_default();
        return match setting {
            "" => n == 1 || pattern_of(params, 1) != Pattern::None || pattern != Pattern::None,
            _ if pattern == Pattern::None => false,
            "_color" => !params.toggle(KIND, &format!("pattern{n}_rainbow")),
            "_amount" => pattern != Pattern::Scanner,
            "_direction" => pattern.directional(),
            _ => true,
        };
    }
    match key {
        "base" => true,
        "background" => !base.covers(),
        _ if base == Base::None => false,
        "base_a" => !base_rainbow,
        "base_b" | "base_c" => !base_rainbow && base != Base::Solid,
        "base_speed" | "base_scale" => base != Base::Solid,
        "base_direction" => matches!(base, Base::Gradient | Base::Wave),
        "motion_speed" => params.choice(KIND, "motion") != 0,
        _ => true,
    }
}

/// Representative colours for the gallery card.
pub fn thumbnail(params: &EffectParams) -> Vec<Rgb> {
    let base = base_of(params);
    let mut out = Vec::new();
    if !base.covers() {
        out.push(params.color(KIND, "background"));
    }
    match base {
        Base::None => {}
        _ if params.toggle(KIND, "base_rainbow") => out.extend([
            Rgb::new(255, 59, 48),
            Rgb::new(52, 199, 89),
            Rgb::new(10, 132, 255),
        ]),
        Base::Solid => out.push(params.color(KIND, "base_a")),
        _ => out.extend(["base_a", "base_b", "base_c"].map(|k| params.color(KIND, k))),
    }
    for n in 1..=2 {
        if pattern_of(params, n) != Pattern::None {
            out.push(if params.toggle(KIND, &format!("pattern{n}_rainbow")) {
                Rgb::new(255, 204, 0)
            } else {
                params.color(KIND, &format!("pattern{n}_color"))
            });
        }
    }
    if out.len() < 2 {
        out.push(out.first().copied().unwrap_or(Rgb::BLACK));
    }
    out
}

// --------------------------------------------------------------------------
// Rendering.
// --------------------------------------------------------------------------

/// Three colours, or the whole spectrum (turned by `hue` for the colour
/// cycle motion: the colours turn once per frame, not every LED).
#[derive(Clone, Copy)]
struct Colors {
    c: [Rgb; 3],
    rainbow: bool,
    hue: f32,
}

impl Colors {
    /// Cyclic: c1 → c2 → c3 → c1.
    fn cyclic(&self, pos: f32) -> Rgb {
        if self.rainbow {
            return Rgb::from_hsv((pos + self.hue).rem_euclid(1.0), 1.0, 1.0);
        }
        let x = pos.rem_euclid(1.0) * 3.0;
        let i = (x as usize).min(2);
        Rgb::lerp(self.c[i], self.c[(i + 1) % 3], smoothstep(x - i as f32))
    }

    /// Back and forth: c1 → c2 → c3 → c2 → c1.
    fn mirrored(&self, pos: f32) -> Rgb {
        let m = 1.0 - (pos.rem_euclid(2.0) - 1.0).abs();
        if self.rainbow {
            return Rgb::from_hsv(m * 0.85 + self.hue, 1.0, 1.0);
        }
        let x = m * 2.0;
        if x < 1.0 {
            Rgb::lerp(self.c[0], self.c[1], smoothstep(x))
        } else {
            Rgb::lerp(self.c[1], self.c[2], smoothstep(x - 1.0))
        }
    }
}

struct PatternLayer {
    kind: Pattern,
    color: Rgb,
    rainbow: bool,
    speed: f32,
    amount: f32,
    size: f32,
    /// Index in [`DIRECTIONS`].
    direction: usize,
    /// What moves, for this frame (computed once, not for every LED):
    /// fireflies, bubbles, lightning strikes (x, y, radius, strength,
    /// colour), raindrops (head, 0, 0, falling?, colour; two per lane),
    /// comet heads (head, 0, 0, 0, colour).
    spots: Vec<(f32, f32, f32, f32, Rgb)>,
}

impl PatternLayer {
    fn read(params: &EffectParams, n: usize, t: f32) -> Option<Self> {
        let kind = pattern_of(params, n);
        if kind == Pattern::None {
            return None;
        }
        let key = |s: &str| format!("pattern{n}_{s}");
        let direction = match params.choice(KIND, &key("direction")) {
            0 => match kind {
                Pattern::Rain => 2,
                _ => 0,
            },
            d => d - 1,
        };
        let mut layer = Self {
            kind,
            color: params.color(KIND, &key("color")),
            rainbow: params.toggle(KIND, &key("rainbow")),
            speed: params.number(KIND, &key("speed")),
            amount: params.number(KIND, &key("amount")),
            size: params.number(KIND, &key("size")),
            direction,
            spots: Vec::new(),
        };
        layer.spots = layer.spots_at(t, n as u32);
        Some(layer)
    }

    fn tint(&self, seed: u32) -> Rgb {
        if self.rainbow {
            Rgb::from_hsv(unit(hash(seed ^ 0x51ed_270b)), 0.85, 1.0)
        } else {
            self.color
        }
    }

    /// The moving things of this frame, computed once for every LED.
    fn spots_at(&self, t: f32, salt: u32) -> Vec<(f32, f32, f32, f32, Rgb)> {
        let salt = salt.wrapping_mul(0x9e37_79b9);
        match self.kind {
            Pattern::Fireflies => {
                let count = 3 + (self.amount * 5.0) as u32;
                let radius = 0.05 * self.size;
                (0..count)
                    .map(|i| {
                        let s = hash(i ^ salt ^ 0x2545_f491);
                        let (a, b, c, d) = (
                            unit(s),
                            unit(hash(s ^ 1)),
                            unit(hash(s ^ 2)),
                            unit(hash(s ^ 3)),
                        );
                        let tt = t * self.speed * 0.25;
                        let x = 0.5
                            + 0.42 * (tt * (0.5 + a) + a * TAU).sin()
                            + 0.08 * (tt * (1.7 + b) + c * TAU).sin();
                        let y = 0.5
                            + 0.4 * (tt * (0.4 + c) + d * TAU).cos()
                            + 0.08 * (tt * (1.3 + d) + b * TAU).cos();
                        let glow =
                            (0.5 + 0.5 * (t * self.speed * (0.6 + b) + a * TAU).sin()).powi(2);
                        (x * SCENE_ASPECT, y, radius, glow, self.tint(s))
                    })
                    .collect()
            }
            Pattern::Bubbles => {
                let count = 1 + (self.amount * 4.0) as u32;
                let speed = self.speed.max(0.05);
                (0..count)
                    .map(|i| {
                        let seed = hash(i.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b ^ salt);
                        let period = (2.2 + unit(seed) * 2.0) / speed;
                        let ti = t + unit(hash(seed ^ 1)) * period;
                        let cycle = (ti / period).floor() as u32;
                        let age = (ti / period).fract();
                        let s2 = hash(seed ^ cycle.wrapping_mul(0x27d4_eb2d));
                        let cx = unit(s2) * SCENE_ASPECT;
                        let cy = unit(hash(s2 ^ 0x1656_67b1));
                        (cx, cy, age * 0.9, (1.0 - age).powf(1.5), self.tint(s2))
                    })
                    .collect()
            }
            Pattern::Rain => {
                let lanes = (10.0 + self.amount * 30.0).ceil() as u32 + 1;
                let trail = 0.22 * self.size;
                let mut drops = Vec::with_capacity(lanes as usize * 2);
                for col in 0..lanes {
                    for drop in 0..2u32 {
                        let seed =
                            hash(col.wrapping_mul(2654) ^ drop.wrapping_mul(0x68e3_1da4) ^ salt);
                        let v = 0.5 + 0.8 * unit(seed);
                        let pos = t * self.speed * 0.55 * v + unit(hash(seed ^ 0x1b56_c4e9));
                        let cycle = pos.floor() as u32;
                        let falling = unit(hash(seed ^ cycle.wrapping_mul(0x2c1b_3c6d)))
                            <= self.amount.max(0.15);
                        let head = pos.fract() * (1.0 + trail + 0.1) - 0.05;
                        drops.push((
                            head,
                            0.0,
                            0.0,
                            falling as u8 as f32,
                            self.tint(seed ^ cycle),
                        ));
                    }
                }
                drops
            }
            Pattern::Comet => {
                let tail = 0.35 * self.size;
                let count = (1 + (self.amount * 1.4) as u32).min(2);
                let travel = 1.0 + tail + 0.1;
                (0..count)
                    .map(|n| {
                        let head = ((t * self.speed * 0.35) + n as f32 / count as f32).fract()
                            * travel
                            - 0.05;
                        (head, 0.0, 0.0, 0.0, self.color)
                    })
                    .collect()
            }
            Pattern::Lightning => {
                let rate = (0.25 + self.amount * 1.5) * self.speed.max(0.1);
                let slot_len = 1.0 / (rate * 2.0);
                let slot = (t / slot_len).floor() as i64;
                [slot - 1, slot]
                    .iter()
                    .filter_map(|&s| {
                        let seed = hash(s as u32 ^ 0x5bd1_e995 ^ salt);
                        if unit(seed) > 0.5 {
                            return None;
                        }
                        let start = s as f32 * slot_len + unit(hash(seed ^ 3)) * slot_len * 0.5;
                        let tau = t - start;
                        if tau < 0.0 {
                            return None;
                        }
                        let env = bump(tau, 0.0, 0.05)
                            + 0.75 * bump(tau, 0.11, 0.07)
                            + 0.4 * bump(tau, 0.22, 0.12);
                        let cx = unit(hash(seed ^ 5)) * SCENE_ASPECT;
                        let w = (0.25 + unit(hash(seed ^ 9)) * 0.6) * self.size;
                        (env > 0.003).then(|| (cx, 0.0, w, env.min(1.0), self.tint(seed)))
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// Colour and coverage (`0..=1`) of this pattern at one LED.
    fn at(&self, p: &LedPoint, i: usize, t: f32) -> (Rgb, f32) {
        match self.kind {
            Pattern::None => (Rgb::BLACK, 0.0),
            Pattern::Stars => {
                let seed = led_seed(p, i) ^ 0x68e3_1da4;
                if unit(seed) > self.amount * 0.9 {
                    return (Rgb::BLACK, 0.0);
                }
                let r2 = unit(hash(seed ^ 0x9e37_79b9));
                let f = 0.25 + r2 * 0.9;
                let s = (t * self.speed * f * TAU + r2 * TAU).sin() * 0.5 + 0.5;
                let sharp = (6.0 / self.size).round().clamp(2.0, 12.0) as i32;
                (self.tint(seed), s.powi(sharp))
            }
            Pattern::Sparks => {
                let seed = if self.size > 1.3 {
                    // Bigger sparks: the LEDs of one cell flash together.
                    let n = 40.0 / self.size;
                    hash(
                        ((p.x * SCENE_ASPECT * n) as u32).wrapping_mul(0x8da6_b343)
                            ^ ((p.y * n) as u32).wrapping_mul(0xd816_3841),
                    )
                } else {
                    led_seed(p, i)
                };
                let pos = t * self.speed * 4.0 + unit(seed) * 7.0;
                let slot = pos.floor() as u32;
                let s = hash(seed ^ slot.wrapping_mul(0x9e37_79b9));
                if unit(s) > self.amount * 0.15 {
                    return (Rgb::BLACK, 0.0);
                }
                let age = pos.fract();
                (
                    Rgb::lerp(self.tint(s), Rgb::WHITE, (1.0 - age).powi(6) * 0.5),
                    (1.0 - age).powi(3),
                )
            }
            Pattern::Rain => {
                let (along, across) = axes(self.direction, p.x, p.y);
                let columns = 10.0 + self.amount * 30.0;
                let col =
                    ((across.clamp(0.0, 1.0) * columns) as usize).min(self.spots.len() / 2 - 1);
                let trail = 0.22 * self.size;
                let mut k = 0.0f32;
                let mut tint = self.color;
                for &(head, _, _, falling, c) in &self.spots[col * 2..col * 2 + 2] {
                    if falling == 0.0 {
                        continue;
                    }
                    let behind = head - along;
                    if (0.0..trail).contains(&behind) {
                        let kk = (1.0 - behind / trail).powi(2);
                        if kk > k {
                            k = kk;
                            tint = c;
                        }
                    } else if (-0.02..0.0).contains(&behind) {
                        k = k.max(1.0 + behind / 0.02);
                    }
                }
                (Rgb::lerp(tint, Rgb::WHITE, k.powi(4) * 0.4), k)
            }
            Pattern::Comet => {
                let (along, _) = axes(self.direction, p.x, p.y);
                let tail = 0.35 * self.size;
                let mut best = (Rgb::BLACK, 0.0f32);
                for (n, &(head, ..)) in self.spots.iter().enumerate() {
                    let behind = head - along;
                    let k = if behind < 0.0 {
                        (1.0 + behind / 0.03).max(0.0).powi(2)
                    } else {
                        let q = (1.0 - behind / tail).max(0.0);
                        q * q
                    };
                    if k > best.1 {
                        let f = (behind / tail).clamp(0.0, 1.0);
                        let c = if self.rainbow {
                            Rgb::from_hsv(t * 0.1 + along * 0.3 + n as f32 * 0.33, 1.0, 1.0)
                        } else {
                            Rgb::lerp(
                                Rgb::lerp(self.color, Rgb::WHITE, 0.35),
                                self.color,
                                f.sqrt(),
                            )
                        };
                        best = (c, k);
                    }
                }
                best
            }
            Pattern::Scanner => {
                let (along, _) = axes(self.direction, p.x, p.y);
                let pos = 0.5 - 0.5 * (t * self.speed * PI * 0.8).cos();
                let x = (along.clamp(0.0, 1.0) - pos) / (0.12 * self.size).max(0.01);
                let k = (-x * x * 2.0).exp();
                let c = if self.rainbow {
                    Rgb::from_hsv(t * 0.07, 1.0, 1.0)
                } else {
                    self.color
                };
                (c, k)
            }
            Pattern::Fireflies => {
                let x = p.x * SCENE_ASPECT;
                let mut best = (Rgb::BLACK, 0.0f32);
                for &(cx, cy, r, glow, c) in &self.spots {
                    // Only the fireflies near this LED.
                    let dx = x - cx;
                    if dx.abs() > 3.0 * r {
                        continue;
                    }
                    let d2 = dx * dx + (p.y - cy).powi(2);
                    let r2 = r * r;
                    if d2 > 9.0 * r2 {
                        continue;
                    }
                    let k = glow * (-d2 / r2).exp();
                    if k > best.1 {
                        best = (c, k);
                    }
                }
                best
            }
            Pattern::Bubbles => {
                let x = p.x * SCENE_ASPECT;
                let width = (0.08 * self.size).max(0.01);
                let mut best = (Rgb::BLACK, 0.0f32);
                for &(cx, cy, radius, fade, c) in &self.spots {
                    // Only the rings that pass near this LED.
                    let (dx, dy) = ((x - cx).abs(), (p.y - cy).abs());
                    let reach = radius + 3.0 * width;
                    if dx > reach || dy > reach {
                        continue;
                    }
                    let dist = (dx * dx + dy * dy).sqrt();
                    let r = (dist - radius) / width;
                    if r.abs() > 3.0 {
                        continue;
                    }
                    let k = (-r * r).exp() * fade;
                    if k > best.1 {
                        best = (c, k);
                    }
                }
                best
            }
            Pattern::Lightning => {
                let x = p.x * SCENE_ASPECT;
                let mut best = (Rgb::BLACK, 0.0f32);
                for &(cx, _, w, env, c) in &self.spots {
                    let d = (x - cx) / w;
                    let k = env * (0.12 + 0.88 * (-d * d).exp());
                    if k > best.1 {
                        best = (Rgb::lerp(c, Rgb::WHITE, 0.4), k);
                    }
                }
                best
            }
        }
    }
}

/// A smooth bump starting at `at`, lasting `len` seconds.
fn bump(t: f32, at: f32, len: f32) -> f32 {
    let x = (t - at) / len;
    if !(0.0..=4.0).contains(&x) {
        return 0.0;
    }
    (x * 4.0).min(1.0) * (-(x - 0.25).max(0.0) * 1.8).exp()
}

/// Position along a direction (`0..=1`, where a pattern goes) and across
/// it (`0..=1`, which lane it is in).
/// `direction`: index in [`DIRECTIONS`] (compared as a number: this runs
/// for every LED).
#[inline]
fn axes(direction: usize, x: f32, y: f32) -> (f32, f32) {
    match direction {
        1 => (1.0 - x, y),
        2 => (y, x),
        3 => (1.0 - y, x),
        4 => ((x + y) * 0.5, (x - y + 1.0) * 0.5),
        5 => {
            let dx = (x - 0.5) * SCENE_ASPECT;
            let dy = y - 0.5;
            ((dx * dx + dy * dy).sqrt(), dy.atan2(dx) / TAU + 0.5)
        }
        _ => (x, y),
    }
}

/// Renders a composition into `out` (one colour per LED in `leds`).
pub fn render(params: &EffectParams, ctx: &FrameContext<'_>, leds: &[LedPoint], out: &mut [Rgb]) {
    let t = ctx.t;
    let base = base_of(params);
    let bg = params.color(KIND, "background");
    let mut colors = Colors {
        c: ["base_a", "base_b", "base_c"].map(|k| params.color(KIND, k)),
        rainbow: params.toggle(KIND, "base_rainbow"),
        hue: 0.0,
    };
    let speed = params.number(KIND, "base_speed");
    let scale = params.number(KIND, "base_scale");
    let direction = params.choice(KIND, "base_direction");
    let motion = [
        Motion::None,
        Motion::Breathe,
        Motion::Pulse,
        Motion::Flicker,
        Motion::Strobe,
        Motion::Cycle,
    ]
    .get(params.choice(KIND, "motion"))
    .copied()
    .unwrap_or(Motion::None);
    let rhythm = params.number(KIND, "motion_speed");
    let patterns: Vec<PatternLayer> = (1..=2)
        .filter_map(|n| PatternLayer::read(params, n, t))
        .collect();

    // The motion of the base: one brightness (or hue turn) for the frame.
    let level = match motion {
        Motion::Breathe => {
            let s = (t * rhythm * 14.0 / 60.0 * PI).sin();
            0.06 + 0.94 * s * s
        }
        Motion::Pulse => {
            let ph = (t * rhythm * 1.1).fract();
            let beat =
                (-((ph - 0.06) / 0.05).powi(2)).exp() + 0.6 * (-((ph - 0.26) / 0.06).powi(2)).exp();
            0.18 + 0.82 * beat.min(1.0)
        }
        Motion::Flicker => {
            let n = 0.6 * noise2(t * rhythm * 7.0, 1.3) + 0.4 * noise2(t * rhythm * 19.0, 7.1);
            0.45 + 0.55 * n
        }
        Motion::Strobe => {
            // At most a few flashes per second.
            let ph = (t * rhythm * 1.2).fract();
            if ph < 0.45 { 1.0 } else { 0.04 }
        }
        Motion::None | Motion::Cycle => 1.0,
    };
    if motion == Motion::Cycle {
        colors.hue = t * rhythm * 0.05;
        colors.c = colors.c.map(|c| c.rotate_hue(colors.hue));
    }
    // The plasma's moving centre, once per frame.
    let tt = t * speed * 0.5;
    let (pcx, pcy) = (
        0.5 + 0.35 * (tt * 0.31).sin(),
        0.5 + 0.35 * (tt * 0.23).cos(),
    );
    let solid = if colors.rainbow {
        Rgb::from_hsv(t * speed * 0.04 + colors.hue, 1.0, 1.0)
    } else {
        colors.c[0]
    };

    for (i, (o, p)) in out.iter_mut().zip(leds).enumerate() {
        let mut c = match base {
            Base::None => bg,
            Base::Solid => solid,
            Base::Gradient => {
                let d = axes(direction, p.x, p.y).0;
                colors.mirrored(d / scale - t * speed * 0.06)
            }
            Base::Wave => {
                let d = axes(direction, p.x, p.y).0;
                colors.cyclic(d / scale - t * speed * 0.25)
            }
            Base::Plasma => {
                let k = 6.0 / scale;
                let x = p.x * SCENE_ASPECT;
                let (dx, dy) = ((p.x - pcx) * SCENE_ASPECT, p.y - pcy);
                let v = (x * k * 0.6 + tt).sin()
                    + (p.y * k + tt * 0.7).sin()
                    + ((x + p.y) * k * 0.45 + tt * 1.3).sin()
                    + ((dx * dx + dy * dy).sqrt() * k * 1.1 - tt).sin();
                colors.cyclic(v / 8.0 + 0.5 + tt * 0.04)
            }
            Base::Flames => {
                let (h, across) = (1.0 - p.v, p.u * 2.0 + p.device as f32 * 3.7);
                // Two octaves of noise (the Fire effect has three and a
                // flicker): leaves room for the patterns drawn over it.
                let (nx, ny) = (across * 2.2 / scale, h * 2.4 - t * speed * 1.7);
                let n = 0.62 * noise2(nx, ny) + 0.38 * noise2(nx * 2.03 + 5.2, ny * 2.03 + 1.3);
                let heat = ((1.0 - h / 0.8) * 0.9 + (n - 0.45) * 1.25).clamp(0.0, 1.0);
                flame(heat, bg, &colors, t)
            }
            Base::Veils => {
                let tv = t * speed * 0.4;
                let x = p.x / scale;
                let c1 =
                    0.5 + 0.5 * (x * 5.1 + tv * 0.9 + (p.y * 3.0 + tv * 0.4).sin() * 1.3).sin();
                let c2 =
                    0.5 + 0.5 * (x * 3.3 - tv * 0.6 + (p.y * 4.0 - tv * 0.3).cos() * 1.7).sin();
                let curtain = (c1 * c1 * c1).clamp(0.0, 1.0);
                let veil = (c2 * c2).clamp(0.0, 1.0) * 0.8;
                let (a, b, hi) = if colors.rainbow {
                    let h = p.x * 0.5 + tv * 0.05 + colors.hue;
                    (
                        Rgb::from_hsv(h, 1.0, 1.0),
                        Rgb::from_hsv(h + 0.33, 1.0, 1.0),
                        Rgb::WHITE,
                    )
                } else {
                    (colors.c[0], colors.c[1], colors.c[2])
                };
                let col = Rgb::lerp(bg, a, curtain);
                let col = Rgb::lerp(col, b, veil * (1.0 - curtain * 0.6));
                Rgb::lerp(col, hi, curtain.powi(4) * 0.45)
            }
            Base::Ripples => {
                let (dx, dy) = ((p.x - 0.5) * SCENE_ASPECT, p.y - 0.5);
                let phase = (dx * dx + dy * dy).sqrt() * 5.0 / scale - t * speed * 0.6;
                let ring = (0.5 + 0.5 * (phase * TAU).sin()).powi(3);
                Rgb::lerp(bg, colors.cyclic(phase.floor() / 3.0 + phase * 0.05), ring)
            }
            Base::Spiral => {
                let (dx, dy) = ((p.x - 0.5) * SCENE_ASPECT, p.y - 0.5);
                let angle = dy.atan2(dx) / TAU;
                let dist = (dx * dx + dy * dy).sqrt();
                colors.cyclic(angle + dist * 1.2 / scale - t * speed * 0.2)
            }
        };
        if base != Base::None && level < 1.0 {
            c = if base.covers() {
                c.scale(level)
            } else {
                Rgb::lerp(bg, c, level)
            };
        }
        for layer in &patterns {
            let (pc, k) = layer.at(p, i, t);
            if k > 0.002 {
                c = Rgb::lerp(c, pc, k.min(1.0));
            }
        }
        *o = c;
    }
}

/// Heat → background → second colour → main colour → third colour →
/// near white (or the spectrum).
fn flame(heat: f32, bg: Rgb, colors: &Colors, t: f32) -> Rgb {
    let stops: [Rgb; 5] = if colors.rainbow {
        let h = t * 0.03;
        [
            bg,
            Rgb::from_hsv(h, 1.0, 0.8),
            Rgb::from_hsv(h + 0.15, 1.0, 1.0),
            Rgb::from_hsv(h + 0.3, 0.8, 1.0),
            Rgb::WHITE,
        ]
    } else {
        [
            bg,
            colors.c[1],
            colors.c[0],
            colors.c[2],
            Rgb::lerp(colors.c[2], Rgb::WHITE, 0.6),
        ]
    };
    let x = heat * 4.0;
    let i = (x as usize).min(3);
    Rgb::lerp(stops[i], stops[i + 1], x - i as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::ParamValue;

    fn leds() -> Vec<LedPoint> {
        (0..400)
            .map(|i| {
                let (x, y) = ((i % 40) as f32 / 39.0, (i / 40) as f32 / 9.0);
                LedPoint {
                    device: i / 100,
                    led: i % 100,
                    x,
                    y,
                    u: x,
                    v: y,
                    rx: 0.01,
                    ry: 0.01,
                }
            })
            .collect()
    }

    fn set(p: &mut EffectParams, key: &str, v: &str) {
        p.set(KIND, key, ParamValue::Choice(v.to_owned()));
    }

    #[test]
    fn the_settings_are_complete_and_distinct() {
        assert_eq!(PARAMS.len(), 25);
        let mut keys: Vec<_> = PARAMS.iter().map(|s| s.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 25);
        assert!(PARAMS.iter().any(|s| s.key == "pattern2_direction"));
    }

    #[test]
    fn every_layer_renders_within_range() {
        let leds = leds();
        let mut out = vec![Rgb::BLACK; leds.len()];
        for (b, base) in BASES.iter().enumerate() {
            for (m, motion) in MOTIONS.iter().enumerate() {
                let pattern = PATTERNS[(b + m) % PATTERNS.len()];
                let mut p = EffectParams::default();
                set(&mut p, "base", base);
                set(&mut p, "motion", motion);
                set(&mut p, "pattern1", pattern);
                set(
                    &mut p,
                    "pattern2",
                    PATTERNS[(b * 3 + m + 1) % PATTERNS.len()],
                );
                p.set(KIND, "base_rainbow", ParamValue::Toggle(m % 2 == 1));
                for t in [0.0, 0.7, 3.3, 41.9] {
                    render(
                        &p,
                        &FrameContext::basic(t, 1.0 / 30.0, Rgb::WHITE),
                        &leds,
                        &mut out,
                    );
                }
            }
        }
    }

    #[test]
    fn a_static_colour_that_breathes_breathes() {
        let leds = leds();
        let mut out = vec![Rgb::BLACK; leds.len()];
        let mut p = EffectParams::default();
        set(&mut p, "base", "Couleur unie");
        p.set(KIND, "base_a", ParamValue::Color(Rgb::new(255, 0, 0)));
        let mut levels = Vec::new();
        for motion in ["Aucune", "Respiration"] {
            set(&mut p, "motion", motion);
            let mut seen = Vec::new();
            for f in 0..120 {
                render(
                    &p,
                    &FrameContext::basic(f as f32 * 0.05, 0.05, Rgb::WHITE),
                    &leds,
                    &mut out,
                );
                assert!(out.iter().all(|c| *c == out[0]), "uniform");
                assert_eq!((out[0].g, out[0].b), (0, 0), "still red");
                seen.push(out[0].r);
            }
            levels.push((*seen.iter().min().unwrap(), *seen.iter().max().unwrap()));
        }
        assert_eq!(levels[0], (255, 255), "steady without a motion");
        assert!(
            levels[1].0 < 40 && levels[1].1 > 240,
            "breathes: {:?}",
            levels[1]
        );
    }

    #[test]
    fn patterns_draw_over_the_base() {
        let leds = leds();
        let mut out = vec![Rgb::BLACK; leds.len()];
        let mut p = EffectParams::default();
        set(&mut p, "base", "Aucune");
        p.set(KIND, "background", ParamValue::Color(Rgb::new(0, 0, 40)));
        set(&mut p, "pattern1", "Étoiles");
        p.set(
            KIND,
            "pattern1_color",
            ParamValue::Color(Rgb::new(255, 200, 0)),
        );
        p.set(KIND, "pattern1_amount", ParamValue::Number(1.0));
        let mut lit = 0;
        for f in 0..30 {
            render(
                &p,
                &FrameContext::basic(f as f32 * 0.1, 0.1, Rgb::WHITE),
                &leds,
                &mut out,
            );
            lit += out.iter().filter(|c| c.r > 200 && c.g > 150).count();
            assert!(out.iter().all(|c| c.b <= 40), "nothing but gold over navy");
        }
        assert!(lit > 100, "stars shine ({lit})");
    }

    /// The heaviest compositions cost about what the heaviest built-in
    /// effects cost. Timing: run on its own in release,
    /// `cargo test --release -p tuxrgb-core cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cost_is_that_of_a_built_in_effect() {
        use std::time::Instant;
        let leds: Vec<LedPoint> = (0..3000)
            .map(|i| {
                let (x, y) = ((i % 100) as f32 / 99.0, (i / 100) as f32 / 29.0);
                LedPoint {
                    device: i / 300,
                    led: i % 300,
                    x,
                    y,
                    u: x,
                    v: y,
                    rx: 0.01,
                    ry: 0.01,
                }
            })
            .collect();
        let mut out = vec![Rgb::BLACK; leds.len()];
        // The best of several runs: other programs only ever slow it down.
        let time = |f: &mut dyn FnMut(f32)| {
            (0..8)
                .map(|run| {
                    let start = Instant::now();
                    for frame in 0..40 {
                        f((run * 40 + frame) as f32 / 60.0);
                    }
                    start.elapsed().as_secs_f64() * 1000.0 / 40.0
                })
                .fold(f64::MAX, f64::min)
        };
        let mut worst_builtin = (0.0f64, "");
        for kind in EffectKind::ALL {
            if kind.requirements().audio
                || kind.requirements().screen
                || kind.requirements().shader
                || kind.requirements().hardware
            {
                continue;
            }
            let mut p = EffectParams::default();
            if kind == EffectKind::Bubbles {
                p.set(kind, "count", ParamValue::Number(10.0));
            }
            let mut state = super::super::EffectState::default();
            let ms = time(&mut |t| {
                super::super::render(
                    kind,
                    &p,
                    &mut state,
                    &FrameContext::basic(t, 1.0 / 60.0, Rgb::WHITE),
                    &leds,
                    &mut out,
                )
            });
            println!("{:<20} {ms:.3} ms", kind.name());
            if ms > worst_builtin.0 {
                worst_builtin = (ms, kind.name());
            }
        }
        let mut worst = 0.0f64;
        for base in BASES {
            for (a, b) in [
                ("Lucioles", "Bulles"),
                ("Pluie", "Comète"),
                ("Étincelles", "Éclairs"),
                ("Étoiles", "Lucioles"),
            ] {
                let mut p = EffectParams::default();
                set(&mut p, "base", base);
                set(&mut p, "motion", "Vacillement");
                set(&mut p, "pattern1", a);
                set(&mut p, "pattern2", b);
                for n in 1..=2 {
                    p.set(KIND, &format!("pattern{n}_amount"), ParamValue::Number(1.0));
                    p.set(KIND, &format!("pattern{n}_size"), ParamValue::Number(3.0));
                }
                let ms = time(&mut |t| {
                    render(
                        &p,
                        &FrameContext::basic(t, 1.0 / 60.0, Rgb::WHITE),
                        &leds,
                        &mut out,
                    )
                });
                println!("{base:<14} + {a} + {b}: {ms:.3} ms");
                worst = worst.max(ms);
            }
        }
        println!(
            "heaviest built-in: {} {:.3} ms, heaviest composition {worst:.3} ms",
            worst_builtin.1, worst_builtin.0
        );
        // About the same (timings of a busy machine vary by ±15 %).
        assert!(
            worst < worst_builtin.0 * 1.25,
            "{worst} vs {}",
            worst_builtin.0
        );
    }

    /// A still composition is drawn once, like Static (4.3: it was drawn
    /// 60 times a second).
    #[test]
    fn only_moving_compositions_animate() {
        let mut p = EffectParams::default();
        set(&mut p, "base", "Couleur unie");
        assert!(!moves(&p));
        assert!(!KIND.requirements_with(&p).animated);
        set(&mut p, "motion", "Respiration");
        assert!(moves(&p));
        set(&mut p, "motion", "Aucune");
        p.set(KIND, "base_rainbow", ParamValue::Toggle(true));
        assert!(moves(&p), "a rainbow solid colour turns");
        p.set(KIND, "base_rainbow", ParamValue::Toggle(false));
        set(&mut p, "pattern2", "Étoiles");
        assert!(moves(&p));
        set(&mut p, "pattern2", "Aucun");
        set(&mut p, "base", "Aucune");
        set(&mut p, "motion", "Respiration");
        assert!(!moves(&p), "no base: nothing breathes");
        for base in [
            "Dégradé",
            "Vagues",
            "Plasma",
            "Flammes",
            "Voiles",
            "Ondes",
            "Spirale",
        ] {
            set(&mut p, "base", base);
            assert!(moves(&p), "{base}");
            assert!(KIND.requirements_with(&p).animated);
        }
    }

    #[test]
    fn hidden_settings_follow_the_layers() {
        let mut p = EffectParams::default();
        set(&mut p, "base", "Couleur unie");
        assert!(shown(&p, "base_a"));
        assert!(!shown(&p, "base_b"));
        assert!(!shown(&p, "background"));
        assert!(!shown(&p, "motion_speed"));
        assert!(shown(&p, "pattern1"));
        assert!(!shown(&p, "pattern1_color"));
        assert!(!shown(&p, "pattern2"), "a second pattern after a first one");
        set(&mut p, "base", "Flammes");
        set(&mut p, "motion", "Respiration");
        set(&mut p, "pattern1", "Pluie");
        assert!(shown(&p, "background") && shown(&p, "motion_speed"));
        assert!(shown(&p, "pattern1_direction") && shown(&p, "pattern2"));
        p.set(KIND, "pattern1_rainbow", ParamValue::Toggle(true));
        assert!(!shown(&p, "pattern1_color"));
    }
}
