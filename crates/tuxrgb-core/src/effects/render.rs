//! Effect renderers. Pure functions of time, parameters and LED positions;
//! the only state kept between frames is smoothing for reactive effects.

use super::{DIRECTIONS, EffectKind, EffectParams, SCOPE_KEY};
use crate::color::{Harmony, Palette, Rgb, SaturationCache};
use crate::cover::{COVER_SIZE, CoverArt};
use crate::device::DeviceKind;
use crate::layout::{LedPoint, SCENE_ASPECT};
use crate::signal::{AudioSpectrum, HardwareSample, ScreenFrame};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Per-frame inputs.
pub struct FrameContext<'a> {
    /// Seconds since the effect started.
    pub t: f32,
    /// Seconds since the previous frame.
    pub dt: f32,
    pub audio: Option<&'a AudioSpectrum>,
    pub screen: Option<&'a ScreenFrame>,
    /// Latest frame of the GLSL shader renderer.
    pub shader: Option<&'a ScreenFrame>,
    pub hardware: Option<&'a HardwareSample>,
    /// Cover art of what is playing ("Pochette").
    pub cover: Option<&'a Arc<CoverArt>>,
    /// Accent colour of the desktop (KDE, GNOME, COSMIC…).
    pub accent: Rgb,
    /// Kind of each scene device (index = [`LedPoint::device`]).
    pub device_kinds: &'a [DeviceKind],
}

#[cfg(test)]
impl FrameContext<'_> {
    /// A context without any reactive input.
    pub fn basic(t: f32, dt: f32, accent: Rgb) -> Self {
        Self {
            t,
            dt,
            audio: None,
            screen: None,
            shader: None,
            hardware: None,
            cover: None,
            accent,
            device_kinds: &[],
        }
    }
}

/// Mutable state carried across frames (smoothing buffers).
#[derive(Default)]
pub struct EffectState {
    smoothed: Vec<[f32; 3]>,
    audio_env: Vec<f32>,
    pulse: f32,
    flash: f32,
    flash_index: usize,
    /// Smoothed sensor values (see [`SENSOR_COUNT`]).
    sensors: [Option<f32>; SENSOR_COUNT],
    /// "Pochette": the covers shown.
    cover: CoverState,
    /// Screen sync: what the LEDs go towards.
    screen: ScreenTargets,
}

/// Colours of the LEDs for the last captured frame: worked out once per
/// frame of the screen (thirty a second at most, none while it is still),
/// not once per frame of the LEDs.
#[derive(Default)]
struct ScreenTargets {
    /// Frame, settings and LED positions they were worked out from.
    of: Option<(std::time::Instant, [u32; 3], u64)>,
    colours: Vec<[f32; 3]>,
    /// A picture repeats its colours (flat areas, still parts).
    saturation: Option<SaturationCache>,
}

impl EffectState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Renders `kind` into `out` (one colour per LED in `leds`).
pub fn render(
    kind: EffectKind,
    params: &EffectParams,
    state: &mut EffectState,
    ctx: &FrameContext<'_>,
    leds: &[LedPoint],
    out: &mut [Rgb],
) {
    debug_assert_eq!(leds.len(), out.len());
    let palette = kind
        .uses_system_palette(params)
        .then(|| kind.system_palette(params, ctx.accent));
    let t = ctx.t;
    match kind {
        EffectKind::Static => {
            out.fill(kind.main_color(params, ctx.accent));
        }
        EffectKind::Breathing => {
            let bpm = params.number(kind, "speed");
            let floor = params.number(kind, "floor");
            // Smooth "sine squared" curve with a short hold at the bottom,
            // which reads more natural than a raw sine.
            let cycles = t * bpm / 60.0;
            let phase = cycles.fract();
            let s = (phase * PI).sin();
            let k = floor + (1.0 - floor) * s * s;
            let c = match &palette {
                // Multi-tint: each breath takes the next palette colour,
                // changed while the LEDs are at their darkest.
                Some(p) => {
                    let cols = p.colors();
                    let i = cycles.floor().max(0.0) as usize % 3;
                    let prev = cols[(i + 2) % 3];
                    Rgb::lerp(prev, cols[i], smoothstep(phase / 0.12))
                }
                None => kind.main_color(params, ctx.accent),
            };
            out.fill(c.scale(k));
        }
        EffectKind::RainbowWave => {
            let speed = params.number(kind, "speed");
            let scale = params.number(kind, "scale");
            let dir = Direction::chosen(kind, params);
            for (o, p) in out.iter_mut().zip(leds) {
                let d = dir.distance(p.x, p.y);
                *o = Rgb::from_hsv(d / scale - t * speed * 0.25, 1.0, 1.0);
            }
        }
        EffectKind::ColorCycle => {
            let speed = params.number(kind, "speed");
            let pos = t * speed * 0.08;
            out.fill(match &palette {
                Some(p) => p.cyclic(pos),
                None => Rgb::from_hsv(pos, 1.0, 1.0),
            });
        }
        EffectKind::GradientWave => {
            let a = params.color(kind, "color_a");
            let b = params.color(kind, "color_b");
            let speed = params.number(kind, "speed");
            let scale = params.number(kind, "scale");
            let dir = Direction::chosen(kind, params);
            for (o, p) in out.iter_mut().zip(leds) {
                let d = dir.distance(p.x, p.y);
                let pos = d / scale - t * speed * 0.25;
                *o = match &palette {
                    Some(pal) => pal.cyclic(pos),
                    None => Rgb::lerp(a, b, 0.5 + 0.5 * (TAU * pos).sin()),
                };
            }
        }
        EffectKind::Aurora => {
            let (a, b, bg) = match &palette {
                Some(p) => (p.primary, p.tertiary, p.background),
                None => (
                    params.color(kind, "color_a"),
                    params.color(kind, "color_b"),
                    params.color(kind, "background"),
                ),
            };
            let t = t * params.number(kind, "speed");
            for (o, p) in out.iter_mut().zip(leds) {
                // Two slowly drifting curtains built from layered sines.
                let c1 =
                    0.5 + 0.5 * (p.x * 5.1 + t * 0.9 + (p.y * 3.0 + t * 0.4).sin() * 1.3).sin();
                let c2 =
                    0.5 + 0.5 * (p.x * 3.3 - t * 0.6 + (p.y * 4.0 - t * 0.3).cos() * 1.7).sin();
                let curtain = (c1 * c1 * c1).clamp(0.0, 1.0);
                let veil = (c2 * c2).clamp(0.0, 1.0) * 0.8;
                let col = Rgb::lerp(bg, a, curtain);
                *o = Rgb::lerp(col, b, veil * (1.0 - curtain * 0.6));
            }
        }
        EffectKind::Starfield => {
            let bg = palette.map_or_else(|| params.color(kind, "background"), |p| p.background);
            let star = params.color(kind, "star");
            let density = params.number(kind, "density");
            let speed = params.number(kind, "speed");
            let rainbow = params.toggle(kind, "rainbow");
            for (i, (o, p)) in out.iter_mut().zip(leds).enumerate() {
                let seed = led_seed(p, i);
                let r1 = unit(seed);
                let r2 = unit(hash(seed ^ 0x9e37_79b9));
                if r1 > density {
                    *o = bg;
                    continue;
                }
                let f = 0.25 + r2 * 0.9;
                let phase = r2 * TAU;
                let s = ((t * speed * f * TAU + phase).sin() * 0.5 + 0.5).powf(6.0);
                let c = match &palette {
                    Some(pal) => Rgb::lerp(pal.colors()[(seed % 3) as usize], Rgb::WHITE, 0.25),
                    None if rainbow => Rgb::from_hsv(unit(hash(seed ^ 0x51ed_270b)), 0.6, 1.0),
                    None => star,
                };
                *o = Rgb::lerp(bg, c, s);
            }
        }
        EffectKind::Plasma => {
            let speed = params.number(kind, "speed");
            let k = 6.0 / params.number(kind, "scale");
            let tt = t * speed;
            let cx = 0.5 + 0.35 * (tt * 0.31).sin();
            let cy = 0.5 + 0.35 * (tt * 0.23).cos();
            for (o, p) in out.iter_mut().zip(leds) {
                let x = p.x * SCENE_ASPECT;
                let y = p.y;
                let dx = (p.x - cx) * SCENE_ASPECT;
                let dy = p.y - cy;
                let v = (x * k * 0.6 + tt).sin()
                    + (y * k + tt * 0.7).sin()
                    + ((x + y) * k * 0.45 + tt * 1.3).sin()
                    + ((dx * dx + dy * dy).sqrt() * k * 1.1 - tt).sin();
                let pos = v / 8.0 + 0.5 + tt * 0.04;
                *o = match &palette {
                    Some(pal) => pal.cyclic(pos),
                    None => Rgb::from_hsv(pos, 1.0, 1.0),
                };
            }
        }
        EffectKind::Fire => {
            let speed = params.number(kind, "speed");
            let height = params.number(kind, "height");
            let stops = fire_stops(palette.as_ref());
            let per_device = params.choice(kind, SCOPE_KEY) == 0;
            for (o, p) in out.iter_mut().zip(leds) {
                // Height above the bottom: of the device, or of the setup.
                let (h, across) = if per_device {
                    (1.0 - p.v, p.u * 2.0 + p.device as f32 * 3.7)
                } else {
                    (1.0 - p.y, p.x * SCENE_ASPECT * 2.5)
                };
                let n = fbm(across * 2.2, h * 2.4 - t * speed * 1.7);
                let flicker = noise2(across * 5.0 + 11.0, t * speed * 6.0);
                let heat = ((1.0 - h / height.max(0.05)) * 0.9
                    + (n - 0.45) * 1.1
                    + (flicker - 0.5) * 0.25)
                    .clamp(0.0, 1.0);
                *o = fire_ramp(heat, &stops);
            }
        }
        EffectKind::Comet => {
            let speed = params.number(kind, "speed");
            let tail = params.number(kind, "tail");
            let dir = Direction::chosen(kind, params);
            let base = params.color(kind, "color");
            let bg = palette.map_or_else(|| params.color(kind, "background"), |p| p.background);
            let rainbow = params.toggle(kind, "rainbow");
            let travel = 1.0 + tail + 0.1;
            let head = (t * speed * 0.35).fract() * travel - 0.05;
            for (o, p) in out.iter_mut().zip(leds) {
                let d = dir.distance(p.x, p.y);
                let behind = head - d;
                let k = if behind < 0.0 {
                    (1.0 + behind / 0.03).max(0.0).powi(2)
                } else {
                    (1.0 - behind / tail).max(0.0).powf(2.2)
                };
                let f = (behind / tail).clamp(0.0, 1.0);
                let col = match &palette {
                    Some(pal) => {
                        Rgb::lerp(Rgb::lerp(pal.primary, Rgb::WHITE, 0.3), pal.tertiary, f)
                    }
                    None if rainbow => Rgb::from_hsv(t * 0.1 + d * 0.3, 1.0, 1.0),
                    None => Rgb::lerp(Rgb::lerp(base, Rgb::WHITE, 0.35), base, f.sqrt()),
                };
                *o = Rgb::lerp(bg, col, k);
            }
        }
        EffectKind::Scanner => {
            let speed = params.number(kind, "speed");
            let width = params.number(kind, "width");
            let dir = Direction::chosen(kind, params);
            let (core, edge, bg) = match &palette {
                Some(p) => (p.primary, p.tertiary, p.background),
                None => {
                    let c = params.color(kind, "color");
                    (c, c, params.color(kind, "background"))
                }
            };
            let pos = 0.5 - 0.5 * (t * speed * PI * 0.8).cos();
            for (o, p) in out.iter_mut().zip(leds) {
                let d = dir.distance(p.x, p.y).clamp(0.0, 1.0);
                let x = (d - pos) / width.max(0.01);
                let k = (-x * x * 2.0).exp();
                *o = Rgb::lerp(bg, Rgb::lerp(edge, core, k), k);
            }
        }
        EffectKind::Rain => {
            let speed = params.number(kind, "speed");
            let density = params.number(kind, "density");
            let base = params.color(kind, "color");
            let bg = palette.map_or_else(|| params.color(kind, "background"), |p| p.background);
            let columns = 10.0 + density * 36.0;
            for (o, p) in out.iter_mut().zip(leds) {
                let col = (p.x * columns).floor() as u32;
                let mut k = 0.0f32;
                let mut colour_index = 0usize;
                for drop in 0..2u32 {
                    let seed = hash(col.wrapping_mul(2654) ^ drop.wrapping_mul(0x68e3_1da4));
                    let v = 0.5 + 0.8 * unit(seed);
                    let pos = t * speed * 0.55 * v + unit(hash(seed ^ 0x1b56_c4e9));
                    let cycle = pos.floor() as u32;
                    if unit(hash(seed ^ cycle.wrapping_mul(0x2c1b_3c6d))) > density {
                        continue;
                    }
                    let yd = pos.fract() * 1.5 - 0.25;
                    let behind = yd - p.y;
                    let trail = 0.22;
                    if (0.0..trail).contains(&behind) {
                        let kk = (1.0 - behind / trail).powi(2);
                        if kk > k {
                            k = kk;
                            colour_index = (col + cycle) as usize % 3;
                        }
                    } else if (-0.02..0.0).contains(&behind) {
                        k = k.max(1.0 + behind / 0.02);
                    }
                }
                let c = match &palette {
                    Some(pal) => pal.colors()[colour_index],
                    None => base,
                };
                let c = Rgb::lerp(c, Rgb::WHITE, k.powi(4) * 0.4);
                *o = Rgb::lerp(bg, c, k);
            }
        }
        EffectKind::Bubbles => {
            let speed = params.number(kind, "speed").max(0.05);
            let count = params.number(kind, "count").round().max(1.0) as u32;
            let width = params.number(kind, "width");
            let base = params.color(kind, "color");
            let rainbow = params.toggle(kind, "rainbow");
            let bg = palette.map_or_else(|| params.color(kind, "background"), |p| p.background);
            let bubbles: Vec<(f32, f32, f32, f32, Rgb)> = (0..count)
                .map(|i| {
                    let seed = hash(i.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b);
                    let period = (2.2 + unit(seed) * 2.0) / speed;
                    let ti = t + unit(hash(seed ^ 1)) * period;
                    let cycle = (ti / period).floor() as u32;
                    let age = (ti / period).fract();
                    let s2 = hash(seed ^ cycle.wrapping_mul(0x27d4_eb2d));
                    let cx = unit(s2) * SCENE_ASPECT;
                    let cy = unit(hash(s2 ^ 0x1656_67b1));
                    let col = match &palette {
                        Some(pal) => pal.colors()[(i + cycle) as usize % 3],
                        None if rainbow => Rgb::from_hsv(unit(hash(s2 ^ 7)), 0.9, 1.0),
                        None => base,
                    };
                    (cx, cy, age * 0.9, (1.0 - age).powf(1.5), col)
                })
                .collect();
            for (o, p) in out.iter_mut().zip(leds) {
                let x = p.x * SCENE_ASPECT;
                let mut acc = bg.to_f32();
                for &(cx, cy, radius, fade, col) in &bubbles {
                    let dist = ((x - cx).powi(2) + (p.y - cy).powi(2)).sqrt();
                    let r = (dist - radius) / width.max(0.01);
                    let k = (-r * r).exp() * fade;
                    let c = col.to_f32();
                    for ch in 0..3 {
                        acc[ch] += c[ch] * k;
                    }
                }
                *o = Rgb::from_f32(acc[0], acc[1], acc[2]);
            }
        }
        EffectKind::Swirl => {
            let speed = params.number(kind, "speed");
            let twist = params.number(kind, "twist");
            for (o, p) in out.iter_mut().zip(leds) {
                let dx = (p.x - 0.5) * SCENE_ASPECT;
                let dy = p.y - 0.5;
                let angle = dy.atan2(dx) / TAU;
                let dist = (dx * dx + dy * dy).sqrt();
                let pos = angle + dist * twist - t * speed * 0.2;
                *o = match &palette {
                    Some(pal) => pal.cyclic(pos),
                    None => Rgb::from_hsv(pos, 1.0, 1.0),
                };
            }
        }
        EffectKind::Lightning => {
            let rate = params.number(kind, "rate").max(0.05);
            let (flash, bg) = match &palette {
                Some(p) => (Rgb::lerp(p.primary, Rgb::WHITE, 0.55), p.background),
                None => (
                    params.color(kind, "color"),
                    params.color(kind, "background"),
                ),
            };
            let slot_len = 1.0 / (rate * 2.0);
            let slot = (t / slot_len).floor() as i64;
            // Strikes of this slot and the previous one (they can overlap).
            let strikes: Vec<(f32, f32, f32)> = [slot - 1, slot]
                .iter()
                .filter_map(|&s| {
                    let seed = hash(s as u32 ^ 0x5bd1_e995);
                    if unit(seed) > 0.5 {
                        return None;
                    }
                    let start = s as f32 * slot_len + unit(hash(seed ^ 3)) * slot_len * 0.5;
                    let tau = t - start;
                    if tau < 0.0 {
                        return None;
                    }
                    // Double flash then a fast decay, like a real stroke.
                    let env = pulse(tau, 0.0, 0.05)
                        + 0.75 * pulse(tau, 0.11, 0.07)
                        + 0.4 * pulse(tau, 0.22, 0.12);
                    let cx = unit(hash(seed ^ 5)) * SCENE_ASPECT;
                    let w = 0.25 + unit(hash(seed ^ 9)) * 0.6;
                    (env > 0.003).then_some((cx, w, env.min(1.0)))
                })
                .collect();
            for (o, p) in out.iter_mut().zip(leds) {
                let x = p.x * SCENE_ASPECT;
                let mut k = 0.0f32;
                for &(cx, w, env) in &strikes {
                    let d = (x - cx) / w;
                    k = k.max(env * (0.12 + 0.88 * (-d * d).exp()));
                }
                *o = Rgb::lerp(bg, flash, k);
            }
        }
        EffectKind::AudioVisualizer => render_audio(kind, params, state, ctx, leds, out),
        EffectKind::ScreenSync => render_screen(kind, params, state, ctx, leds, out),
        EffectKind::Shader => render_shader(kind, params, state, ctx, leds, out),
        EffectKind::HardwareMonitor => render_hardware(kind, params, state, ctx, leds, out),
        EffectKind::Composition => super::compose::render(params, ctx, leds, out),
        EffectKind::CoverArt => render_cover(kind, params, state, ctx, leds, out),
    }
}

/// Where an effect goes (see [`DIRECTIONS`]).
#[derive(Clone, Copy)]
enum Direction {
    Right,
    Left,
    Down,
    Up,
    Diagonal,
    Outwards,
}

impl Direction {
    fn chosen(kind: EffectKind, params: &EffectParams) -> Self {
        let name = DIRECTIONS.get(params.choice(kind, "direction"));
        match name.copied().unwrap_or("") {
            "Droite → gauche" => Self::Left,
            "Haut → bas" => Self::Down,
            "Bas → haut" => Self::Up,
            "Diagonale" => Self::Diagonal,
            "Depuis le centre" => Self::Outwards,
            _ => Self::Right,
        }
    }

    /// Distance along it, roughly `0..=1`.
    fn distance(self, x: f32, y: f32) -> f32 {
        match self {
            Self::Right => x,
            Self::Left => 1.0 - x,
            Self::Down => y,
            Self::Up => 1.0 - y,
            Self::Diagonal => (x + y) * 0.5,
            Self::Outwards => {
                let dx = (x - 0.5) * SCENE_ASPECT;
                let dy = y - 0.5;
                (dx * dx + dy * dy).sqrt()
            }
        }
    }
}

/// Black → red → orange → yellow → white, or the system palette.
fn fire_stops(palette: Option<&Palette>) -> [Rgb; 5] {
    match palette {
        Some(p) => [
            Rgb::BLACK,
            p.primary.scale(0.55),
            p.primary,
            p.tertiary,
            Rgb::lerp(p.tertiary, Rgb::WHITE, 0.6),
        ],
        None => [
            Rgb::BLACK,
            Rgb::new(170, 16, 0),
            Rgb::new(255, 96, 0),
            Rgb::new(255, 196, 48),
            Rgb::new(255, 240, 190),
        ],
    }
}

fn fire_ramp(heat: f32, stops: &[Rgb; 5]) -> Rgb {
    const POS: [f32; 5] = [0.0, 0.32, 0.58, 0.84, 1.0];
    let h = heat.clamp(0.0, 1.0);
    for i in 1..5 {
        if h <= POS[i] {
            let f = (h - POS[i - 1]) / (POS[i] - POS[i - 1]);
            return Rgb::lerp(stops[i - 1], stops[i], f);
        }
    }
    stops[4]
}

/// Bounds of each device's LEDs in device-local coordinates.
#[derive(Clone, Copy)]
struct Bounds {
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
}

impl Bounds {
    const EMPTY: Bounds = Bounds {
        u0: f32::MAX,
        u1: f32::MIN,
        v0: f32::MAX,
        v1: f32::MIN,
    };
    fn du(&self) -> f32 {
        (self.u1 - self.u0).max(0.0)
    }
    fn dv(&self) -> f32 {
        (self.v1 - self.v0).max(0.0)
    }
    fn nu(&self, u: f32) -> f32 {
        if self.du() < 1e-3 {
            0.5
        } else {
            (u - self.u0) / self.du()
        }
    }
    fn nv(&self, v: f32) -> f32 {
        if self.dv() < 1e-3 {
            0.5
        } else {
            (v - self.v0) / self.dv()
        }
    }
}

fn device_bounds(leds: &[LedPoint]) -> Vec<Bounds> {
    let n = leds.iter().map(|p| p.device + 1).max().unwrap_or(0);
    let mut b = vec![Bounds::EMPTY; n];
    for p in leds {
        let d = &mut b[p.device];
        d.u0 = d.u0.min(p.u);
        d.u1 = d.u1.max(p.u);
        d.v0 = d.v0.min(p.v);
        d.v1 = d.v1.max(p.v);
    }
    b
}

/// How one device shows a level (per-device spectrum, gauges).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// Rows and columns: bars along `u`, height along `v`.
    Grid,
    /// A single row: bars along `u`, the level is the brightness.
    Row,
    /// A single column (RAM stick, vertical strip): a VU meter.
    Column,
    /// One LED / one point.
    Dot,
}

fn shape_of(b: &Bounds) -> Shape {
    match (b.du() > 0.05, b.dv() > 0.05) {
        (true, true) if b.dv() > b.du() * 1.6 => Shape::Column,
        (true, true) => Shape::Grid,
        (true, false) => Shape::Row,
        (false, true) => Shape::Column,
        (false, false) => Shape::Dot,
    }
}

fn render_audio(
    kind: EffectKind,
    params: &EffectParams,
    state: &mut EffectState,
    ctx: &FrameContext<'_>,
    leds: &[LedPoint],
    out: &mut [Rgb],
) {
    let palette = kind
        .uses_system_palette(params)
        .then(|| kind.system_palette(params, ctx.accent));
    let bg = palette.map_or_else(|| params.color(kind, "background"), |p| p.background);
    let lo = params.color(kind, "color_a");
    let hi = params.color(kind, "color_b");
    let sensitivity = params.number(kind, "sensitivity");
    let mode = params.choice(kind, "mode");
    let colours = params.choice(kind, "palette");
    let empty = AudioSpectrum::default();
    let audio = ctx.audio.unwrap_or(&empty);
    // Stale data (capture stopped): fade to the background.
    let stale = ctx.audio.is_none() || audio.captured_at.elapsed().as_secs_f32() > 0.5;

    if state.audio_env.len() != leds.len() {
        state.audio_env = vec![0.0; leds.len()];
    }
    let colour_at = |x: f32| -> Rgb {
        match (&palette, colours) {
            (Some(p), _) => p.gradient(x),
            (None, 0) => Rgb::from_hsv(0.66 - x * 0.66, 1.0, 1.0),
            (None, 1) => Rgb::lerp(lo, hi, x),
            (None, _) => ctx.accent,
        }
    };
    // Attack fast, release slow (per LED envelope), frame-rate independent.
    let attack = 1.0 - (-ctx.dt * 45.0).exp();
    let release = 1.0 - (-ctx.dt * 7.0).exp();
    let target_pulse = if stale {
        0.0
    } else {
        (audio.bass * sensitivity).clamp(0.0, 1.0)
    };
    let k = if target_pulse > state.pulse {
        attack
    } else {
        release
    };
    state.pulse += (target_pulse - state.pulse) * k;
    // Beat flash.
    if !stale && audio.beat && state.flash < 0.6 {
        state.flash = 1.0;
        state.flash_index = state.flash_index.wrapping_add(1);
    }
    state.flash *= (-ctx.dt * 7.0).exp();

    let bounds = if mode == 0 {
        device_bounds(leds)
    } else {
        Vec::new()
    };
    let level_of = |band: f32| (audio.sample(band) * sensitivity).clamp(0.0, 1.0);
    // Soft edge of a bar: fully lit below the level, glow just above.
    let bar = |height: f32, level: f32| {
        if height <= level {
            1.0
        } else {
            ((level - height) * 6.0 + 1.0).clamp(0.0, 1.0) * 0.35
        }
    };

    for (i, (o, p)) in out.iter_mut().zip(leds).enumerate() {
        let (target, col) = if stale {
            (0.0, colour_at(p.x))
        } else {
            match mode {
                // Every device shows the whole spectrum, whatever its place
                // on the canvas: nothing is ever left dark.
                0 => {
                    let b = bounds.get(p.device).copied().unwrap_or(Bounds::EMPTY);
                    match shape_of(&b) {
                        Shape::Grid => {
                            let band = b.nu(p.u);
                            let height = 1.0 - b.nv(p.v);
                            (bar(height, level_of(band)), colour_at(band))
                        }
                        Shape::Row => {
                            let band = b.nu(p.u);
                            (level_of(band), colour_at(band))
                        }
                        Shape::Column => {
                            // Side-by-side sticks take neighbouring bands,
                            // like an equaliser.
                            let band = p.x.clamp(0.0, 1.0);
                            let height = 1.0 - b.nv(p.v);
                            let level = level_of(band).max(audio.level * sensitivity * 0.6);
                            (bar(height, level.min(1.0)), colour_at(height))
                        }
                        Shape::Dot => (state.pulse, colour_at(audio.mid.clamp(0.0, 1.0))),
                    }
                }
                // Spectrum across the canvas: x picks the band, y the height.
                1 => (bar(1.0 - p.y, level_of(p.x)), colour_at(p.x)),
                // Pulse: the whole setup breathes with the bass.
                2 => (state.pulse, colour_at(audio.mid.clamp(0.0, 1.0))),
                // Centre wave: louder → wider from the centre.
                3 => {
                    let dx = (p.x - 0.5).abs() * 2.0;
                    let level = (audio.level * sensitivity * 1.4).clamp(0.0, 1.0);
                    let v = if dx <= level {
                        1.0 - dx / level.max(1e-3) * 0.5
                    } else {
                        0.0
                    };
                    (v, colour_at(dx))
                }
                // Flash on every bass hit, next colour each time.
                _ => {
                    let c = match &palette {
                        Some(pal) => pal.colors()[state.flash_index % 3],
                        None if colours == 0 => {
                            Rgb::from_hsv(state.flash_index as f32 * 0.17, 1.0, 1.0)
                        }
                        None => colour_at((state.flash_index % 2) as f32),
                    };
                    (state.flash.max(state.pulse * 0.25), c)
                }
            }
        };
        let env = &mut state.audio_env[i];
        let k = if target > *env { attack } else { release };
        *env += (target - *env) * k;
        *o = Rgb::lerp(bg, col, *env);
    }
}

fn render_screen(
    kind: EffectKind,
    params: &EffectParams,
    state: &mut EffectState,
    ctx: &FrameContext<'_>,
    leds: &[LedPoint],
    out: &mut [Rgb],
) {
    let mode = params.choice(kind, "mode");
    let sat = params.number(kind, "saturation");
    let smoothing = params.number(kind, "smoothing");
    let black = params.number(kind, "black_level");
    if state.smoothed.len() != leds.len() {
        state.smoothed = vec![[0.0; 3]; leds.len()];
    }
    let Some(frame) = ctx.screen else {
        // No frame yet (portal dialog still open): gentle idle glow.
        let k = 0.5 + 0.5 * (ctx.t * 2.0).sin();
        out.fill(Rgb::new(20, 20, 40).scale(0.4 + 0.6 * k));
        return;
    };
    let targets = &mut state.screen;
    let of = (
        frame.captured_at,
        [mode as u32, sat.to_bits(), black.to_bits()],
        places(leds),
    );
    if targets.of != Some(of) {
        let memo = targets.saturation.get_or_insert_default();
        let mut finish = |c: Rgb| memo.saturate(crush_blacks(c, black), sat).to_f32();
        targets.colours.clear();
        if mode == 2 {
            let average = finish(frame.average(0.0, 0.0, 1.0, 1.0));
            targets.colours.resize(leds.len(), average);
        } else {
            targets.colours.extend(leds.iter().map(|p| {
                finish(if mode == 1 {
                    // Project the LED to the closest screen edge and
                    // average a strip.
                    let (ex, ey, horizontal) = nearest_edge(p.x, p.y);
                    if horizontal {
                        frame.average_area(ex, ey, p.rx.max(0.02), 0.04)
                    } else {
                        frame.average_area(ex, ey, 0.025, p.ry.max(0.035))
                    }
                } else {
                    // Exactly the part of the screen this LED covers on the
                    // canvas.
                    frame.average_area(p.x, p.y, p.rx.max(0.012), p.ry.max(0.02))
                })
            }));
        }
        targets.of = Some(of);
    }
    let alpha = smoothing_alpha(smoothing, ctx.dt);
    for ((o, s), target) in out
        .iter_mut()
        .zip(&mut state.smoothed)
        .zip(&targets.colours)
    {
        for c in 0..3 {
            s[c] += (target[c] - s[c]) * alpha;
        }
        *o = Rgb::from_f32(s[0], s[1], s[2]);
    }
}

/// A number that changes when a LED moves on the canvas.
fn places(leds: &[LedPoint]) -> u64 {
    leds.iter().fold(leds.len() as u64, |h, p| {
        let (xy, size) = (
            u64::from(p.x.to_bits()) << 32 | u64::from(p.y.to_bits()),
            u64::from(p.rx.to_bits()) << 32 | u64::from(p.ry.to_bits()),
        );
        (h.rotate_left(5) ^ xy)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(5)
            ^ size
    })
}

fn render_shader(
    kind: EffectKind,
    params: &EffectParams,
    state: &mut EffectState,
    ctx: &FrameContext<'_>,
    leds: &[LedPoint],
    out: &mut [Rgb],
) {
    let smoothing = params.number(kind, "smoothing");
    if state.smoothed.len() != leds.len() {
        state.smoothed = vec![[0.0; 3]; leds.len()];
    }
    let Some(frame) = ctx.shader else {
        // Shader still compiling / no GPU: soft breathing placeholder.
        let k = 0.5 + 0.5 * (ctx.t * 1.5).sin();
        out.fill(Rgb::new(10, 30, 40).scale(0.5 + 0.5 * k));
        return;
    };
    let alpha = smoothing_alpha(smoothing, ctx.dt);
    for (i, (o, p)) in out.iter_mut().zip(leds).enumerate() {
        let target = frame
            .average_area(p.x, p.y, p.rx.min(0.05), p.ry.min(0.08))
            .to_f32();
        let s = &mut state.smoothed[i];
        for c in 0..3 {
            s[c] += (target[c] - s[c]) * alpha;
        }
        *o = Rgb::from_f32(s[0], s[1], s[2]);
    }
}

/// "Pochette": the cover shown and the one it fades from.
#[derive(Default)]
struct CoverState {
    current: Option<ShownCover>,
    previous: Option<ShownCover>,
    /// How far the fade from `previous` is, `0..=1`.
    fade: f32,
    /// Without a cover: a stand-in in the desktop colours, and the accent
    /// it was made from.
    stand_in: Option<(Rgb, Arc<CoverArt>)>,
}

/// A cover with its colours made livelier for the LEDs.
struct ShownCover {
    id: u64,
    vivid: f32,
    source: Arc<CoverArt>,
    pixels: Vec<[f32; 3]>,
    /// The dominant colour, bright.
    main: [f32; 3],
    /// The dominant colours in hue order, blended into a loop of
    /// [`WHEEL`] steps (the wave).
    wheel: Vec<[f32; 3]>,
}

const WHEEL: usize = 96;

/// Ids of the stand-in covers: never those of a real cover (counted up
/// from 1 by the application).
const STAND_IN_ID: u64 = 1 << 63;

impl ShownCover {
    /// Covers are made for screens: on LEDs, a dark one would barely glow
    /// and soft tints would look washed out.
    ///
    /// * The brightest part of the picture goes up to full brightness, and
    ///   the darker ones follow, closer to it than they were.
    /// * What is (nearly) black gets a dim glow of the dominant colour: no
    ///   LED stays off.
    /// * `vivid`: `0` keeps the colours as they are, `1` = 200 %.
    fn new(source: Arc<CoverArt>, vivid: f32) -> Self {
        let at_level = |c: [f32; 3], to: f32| {
            let k = to / level(c).max(1e-4);
            Rgb::from_f32(c[0] * k, c[1] * k, c[2] * k)
                .saturate(1.0 + vivid)
                .to_f32()
        };
        let colours: Vec<[f32; 3]> = source
            .palette
            .iter()
            .map(|c| c.to_f32())
            .filter(|c| !is_black(*c))
            .collect();
        // A black cover glows a soft white.
        let (main, glow) = match colours.first() {
            Some(c) => (at_level(*c, 0.95), 0.22),
            None => ([0.45, 0.45, 0.48], 0.8),
        };
        let glow = main.map(|c| c * glow);
        // At most five times brighter: beyond, only the grain of the
        // picture would show.
        let peak = source
            .pixels
            .iter()
            .map(|p| level(*p))
            .fold(0.2f32, f32::max);
        let pixels = source
            .pixels
            .iter()
            .map(|&p| {
                let v = (level(p) / peak).clamp(0.0, 1.0);
                let lit = at_level(p, 0.95 * v.powf(0.7));
                Rgb::mix(glow, lit, smoothstep(v / 0.25))
            })
            .collect();
        let brightest = colours.iter().map(|c| level(*c)).fold(0.0f32, f32::max);
        let mut loop_of: Vec<[f32; 3]> = colours
            .iter()
            .map(|c| at_level(*c, 0.95 * (level(*c) / brightest).sqrt()))
            .collect();
        loop_of.sort_by(|a, b| hue(*a).total_cmp(&hue(*b)));
        if loop_of.len() < 2 {
            // A single colour still flows: between bright and dim.
            loop_of = vec![main, main.map(|c| c * 0.55)];
        }
        Self {
            id: source.id,
            vivid,
            source,
            pixels,
            main,
            wheel: (0..WHEEL)
                .map(|i| blend_loop(&loop_of, i as f32 / WHEEL as f32))
                .collect(),
        }
    }

    /// The loop of dominant colours, `pos` going round it once per unit.
    fn wheel(&self, pos: f32) -> [f32; 3] {
        let p = pos.rem_euclid(1.0) * WHEEL as f32;
        let i = (p as usize).min(WHEEL - 1);
        Rgb::mix(self.wheel[i], self.wheel[(i + 1) % WHEEL], p - i as f32)
    }
}

/// Brightness of a colour: its highest channel.
fn level(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2])
}

/// A dominant colour that LEDs would show as nothing: black, or a grey so
/// dark that only its grain would be left once made bright.
fn is_black(c: [f32; 3]) -> bool {
    let max = level(c);
    let min = c[0].min(c[1]).min(c[2]);
    max < 0.08 || (max < 0.25 && max - min < 0.35 * max)
}

/// HSV hue of a colour, `0..1` (greys: 0).
fn hue(c: [f32; 3]) -> f32 {
    Rgb::from_f32(c[0], c[1], c[2]).to_hsv().0
}

/// `colours` as a loop, each one blending into the next, `pos` in `0..1`.
/// Mixed as light (linear), like two lamps crossfading: green to red goes
/// through yellow, not through brown.
fn blend_loop(colours: &[[f32; 3]], pos: f32) -> [f32; 3] {
    use crate::oklab::{linear_to_srgb, srgb_to_linear};
    let n = colours.len();
    let p = pos.clamp(0.0, 1.0) * n as f32;
    let i = (p as usize).min(n - 1);
    let a = colours[i].map(srgb_to_linear);
    let b = colours[(i + 1) % n].map(srgb_to_linear);
    Rgb::mix(a, b, smoothstep(p - i as f32)).map(linear_to_srgb)
}

/// The stand-in cover for this accent colour (no player, or no picture).
fn stand_in(state: &mut CoverState, accent: Rgb) -> Arc<CoverArt> {
    if let Some((a, c)) = &state.stand_in
        && *a == accent
    {
        return c.clone();
    }
    let p = Palette::from_accent(accent, Harmony::Analogous);
    let light = Rgb::lerp(p.tertiary, Rgb::WHITE, 0.2);
    let id =
        STAND_IN_ID | u64::from(accent.r) << 16 | u64::from(accent.g) << 8 | u64::from(accent.b);
    let cover = Arc::new(CoverArt::from_colours(
        id,
        &[p.primary, p.secondary, p.tertiary, light],
    ));
    state.stand_in = Some((accent, cover.clone()));
    cover
}

fn render_cover(
    kind: EffectKind,
    params: &EffectParams,
    state: &mut EffectState,
    ctx: &FrameContext<'_>,
    leds: &[LedPoint],
    out: &mut [Rgb],
) {
    let style = params.choice(kind, "style");
    let speed = params.number(kind, "speed");
    let scale = params.number(kind, "scale").max(0.05);
    let vivid = params.number(kind, "vivid");
    let fade_time = params.number(kind, "fade").max(0.05);
    let dir = Direction::chosen(kind, params);
    let per_device = params.choice(kind, SCOPE_KEY) == 0;
    let cs = &mut state.cover;

    // The cover to show: the player's, or one in the desktop colours.
    let target = match ctx.cover {
        Some(c) => c.clone(),
        None => stand_in(cs, ctx.accent),
    };
    match cs.current.as_ref().map(|c| (c.id == target.id, c.vivid)) {
        Some((true, shown)) => {
            // Same picture: only the settings may have changed.
            if (shown - vivid).abs() > 1e-3 {
                if let Some(cur) = cs.current.take() {
                    cs.current = Some(ShownCover::new(cur.source, vivid));
                }
                if let Some(prev) = cs.previous.take() {
                    cs.previous = Some(ShownCover::new(prev.source, vivid));
                }
            }
        }
        Some((false, _)) => {
            // A new cover: fade from what is on the LEDs now.
            cs.previous = cs.current.take();
            cs.current = Some(ShownCover::new(target, vivid));
            cs.fade = 0.0;
        }
        None => {
            cs.current = Some(ShownCover::new(target, vivid));
            cs.fade = 1.0;
        }
    }
    cs.fade = (cs.fade + ctx.dt.max(0.0) / fade_time).min(1.0);
    if cs.fade >= 1.0 {
        cs.previous = None;
    }
    let Some(current) = &cs.current else {
        return;
    };
    let previous = cs.previous.as_ref();
    let mix = smoothstep(cs.fade);
    let tt = ctx.t * speed;

    match style {
        // One colour for the whole setup: the dominant one, glowing softly
        // (mixing it with another colour would turn it grey).
        2 => {
            let mut c = current.main;
            if let Some(prev) = previous {
                c = Rgb::mix(prev.main, c, mix);
            }
            let glow = 0.86 + 0.14 * (0.5 + 0.5 * (tt * 0.6).cos());
            out.fill(Rgb::from_f32(c[0] * glow, c[1] * glow, c[2] * glow));
        }
        // The dominant colours flowing across the setup.
        1 => {
            for (o, p) in out.iter_mut().zip(leds) {
                let d = if per_device {
                    dir.distance(p.u, p.v)
                } else {
                    dir.distance(p.x, p.y)
                };
                let pos = d / scale * 0.5 - tt * 0.08;
                let mut c = current.wheel(pos);
                if let Some(prev) = previous {
                    c = Rgb::mix(prev.wheel(pos), c, mix);
                }
                *o = Rgb::from_f32(c[0], c[1], c[2]);
            }
        }
        // The blurred cover itself, turning slowly and flowing like a
        // liquid, two layers turning opposite ways (Apple Music's
        // animated background).
        _ => {
            let (s1, c1) = (tt * 0.11).sin_cos();
            let (s2, c2) = (-tt * 0.07 + 2.1).sin_cos();
            let zoom = 0.55 / scale;
            for (o, p) in out.iter_mut().zip(leds) {
                let (x, y, phase) = if per_device {
                    (p.u - 0.5, p.v - 0.5, p.device as f32 * 1.73)
                } else {
                    ((p.x - 0.5) * SCENE_ASPECT, p.y - 0.5, 0.0)
                };
                let (qx, qy) = (x * zoom, y * zoom);
                // Liquid flow: each axis pushed by a wave of the other.
                let wx = 0.17 * (qy * 3.1 + tt * 0.43 + phase).sin();
                let wy = 0.17 * (qx * 2.7 - tt * 0.37 + phase).sin();
                let (ax, ay) = (qx + wx, qy + wy);
                let (u1, v1) = (0.5 + ax * c1 - ay * s1, 0.5 + ax * s1 + ay * c1);
                let (bx, by) = (qx * 0.7 - wy + phase * 0.13, qy * 0.7 + wx);
                let (u2, v2) = (0.5 + bx * c2 - by * s2, 0.5 + bx * s2 + by * c2);
                let shade = |c: &ShownCover| {
                    let a = crate::cover::sample(&c.pixels, COVER_SIZE, u1, v1);
                    let b = crate::cover::sample(&c.pixels, COVER_SIZE, u2, v2);
                    Rgb::mix(a, b, 0.38)
                };
                let mut c = shade(current);
                if let Some(prev) = previous {
                    c = Rgb::mix(shade(prev), c, mix);
                }
                *o = Rgb::from_f32(c[0], c[1], c[2]);
            }
        }
    }
}

/// Number of sensors tracked by [`render_hardware`].
const SENSOR_COUNT: usize = 5;
const CPU_TEMP: usize = 0;
const CPU_LOAD: usize = 1;
const GPU_TEMP: usize = 2;
const GPU_LOAD: usize = 3;
const MEM_USED: usize = 4;

fn render_hardware(
    kind: EffectKind,
    params: &EffectParams,
    state: &mut EffectState,
    ctx: &FrameContext<'_>,
    leds: &[LedPoint],
    out: &mut [Rgb],
) {
    let low = params.number(kind, "temp_low");
    let high = params.number(kind, "temp_high").max(low + 1.0);
    let cold = params.color(kind, "cold");
    let warm = params.color(kind, "warm");
    let hot = params.color(kind, "hot");
    let gauge = params.choice(kind, "display") == 1;
    let sensor = params.choice(kind, "sensor");

    // Normalised, smoothed readings (colours glide instead of jumping).
    let temp = |c: Option<f32>| c.map(|c| ((c - low) / (high - low)).clamp(0.0, 1.0));
    let raw: [Option<f32>; SENSOR_COUNT] = match ctx.hardware {
        Some(h) => [
            temp(h.cpu_temp),
            h.cpu_load,
            temp(h.gpu_temp),
            h.gpu_load,
            h.mem_used,
        ],
        None => [None; SENSOR_COUNT],
    };
    let k = 1.0 - (-ctx.dt * 2.5).exp();
    for (s, r) in state.sensors.iter_mut().zip(raw) {
        *s = match (*s, r) {
            (Some(old), Some(new)) => Some(old + (new.clamp(0.0, 1.0) - old) * k),
            (None, Some(new)) => Some(new.clamp(0.0, 1.0)),
            (old, None) => old,
        };
    }
    // First sensor of the chain that has a reading.
    let read =
        |chain: &[usize]| -> f32 { chain.iter().find_map(|&j| state.sensors[j]).unwrap_or(0.0) };
    // A sensor chosen by hand: the closest one that exists if it is missing.
    let chosen = |i: usize| -> &'static [usize] {
        match i {
            CPU_TEMP => &[CPU_TEMP, CPU_LOAD],
            CPU_LOAD => &[CPU_LOAD, CPU_TEMP],
            GPU_TEMP => &[GPU_TEMP, GPU_LOAD, CPU_TEMP, CPU_LOAD],
            GPU_LOAD => &[GPU_LOAD, GPU_TEMP, CPU_LOAD, CPU_TEMP],
            _ => &[MEM_USED, CPU_LOAD, CPU_TEMP],
        }
    };
    let auto = |kind: Option<&DeviceKind>| -> &'static [usize] { auto_sensors(kind) };
    let gradient = |v: f32| {
        if v < 0.5 {
            Rgb::lerp(cold, warm, v * 2.0)
        } else {
            Rgb::lerp(warm, hot, v * 2.0 - 1.0)
        }
    };
    let bounds = if gauge {
        device_bounds(leds)
    } else {
        Vec::new()
    };
    for (o, p) in out.iter_mut().zip(leds) {
        let chain = match sensor {
            0 => auto(ctx.device_kinds.get(p.device)),
            n => chosen((n - 1).min(SENSOR_COUNT - 1)),
        };
        let v = read(chain);
        if gauge {
            let b = bounds.get(p.device).copied().unwrap_or(Bounds::EMPTY);
            let pos = match shape_of(&b) {
                Shape::Column => 1.0 - b.nv(p.v),
                Shape::Dot => 0.0,
                _ => b.nu(p.u),
            };
            let lit = ((v - pos) * 12.0 + 0.5).clamp(0.0, 1.0);
            *o = Rgb::lerp(gradient(pos).scale(0.06), gradient(pos.min(v)), lit);
        } else {
            *o = gradient(v);
        }
    }
}

/// "Automatique (par appareil)": the device's own sensor when it has one
/// (graphics card, memory), then the CPU temperature, then the CPU load.
/// Devices without a sensor of their own – keyboard, mouse, mouse mat,
/// headset, fans, strips, motherboard… – follow the CPU temperature (the CPU
/// load when no temperature can be read).
fn auto_sensors(kind: Option<&DeviceKind>) -> &'static [usize] {
    match kind {
        Some(DeviceKind::Gpu) => &[GPU_TEMP, GPU_LOAD, CPU_TEMP, CPU_LOAD],
        Some(DeviceKind::Dram) => &[MEM_USED, CPU_TEMP, CPU_LOAD],
        _ => &[CPU_TEMP, CPU_LOAD],
    }
}

/// Exponential smoothing independent from the frame rate.
fn smoothing_alpha(smoothing: f32, dt: f32) -> f32 {
    if smoothing <= 0.0 {
        1.0
    } else {
        1.0 - smoothing.powf(dt * 30.0)
    }
}

/// Maps `0..black` to black and rescales the rest (dark scenes stay dark
/// instead of glowing grey).
fn crush_blacks(c: Rgb, black: f32) -> Rgb {
    if black <= 0.0 {
        return c;
    }
    let [r, g, b] = c.to_f32();
    let f = |x: f32| ((x - black) / (1.0 - black)).max(0.0);
    Rgb::from_f32(f(r), f(g), f(b))
}

/// Closest screen edge: `(x, y, horizontal_edge)`.
fn nearest_edge(x: f32, y: f32) -> (f32, f32, bool) {
    let d = [
        (x * SCENE_ASPECT, 0),
        ((1.0 - x) * SCENE_ASPECT, 1),
        (y, 2),
        (1.0 - y, 3),
    ];
    let (_, side) = d
        .iter()
        .copied()
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or((0.0, 0));
    match side {
        0 => (0.02, y, false),
        1 => (0.98, y, false),
        2 => (x, 0.03, true),
        _ => (x, 0.97, true),
    }
}

#[inline]
pub(super) fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A smooth bump starting at `at`, lasting `len` seconds.
#[inline]
pub(super) fn pulse(t: f32, at: f32, len: f32) -> f32 {
    let x = (t - at) / len;
    if !(0.0..=4.0).contains(&x) {
        return 0.0;
    }
    // Fast rise, exponential decay.
    (x * 4.0).min(1.0) * (-(x - 0.25).max(0.0) * 1.8).exp()
}

#[inline]
pub(super) fn led_seed(p: &LedPoint, i: usize) -> u32 {
    hash(p.device as u32 * 7919 + p.led as u32 * 104_729 + i as u32)
}

#[inline]
pub(super) fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
pub(super) fn unit(x: u32) -> f32 {
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth value noise, `0..=1`.
pub(super) fn noise2(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (xf, yf) = (x - xi, y - yi);
    let (i, j) = (xi as i32, yi as i32);
    let h = |a: i32, b: i32| {
        unit(hash(
            (a as u32).wrapping_mul(0x8da6_b343) ^ (b as u32).wrapping_mul(0xd816_3841),
        ))
    };
    let sx = xf * xf * (3.0 - 2.0 * xf);
    let sy = yf * yf * (3.0 - 2.0 * yf);
    let top = h(i, j) + (h(i + 1, j) - h(i, j)) * sx;
    let bottom = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * sx;
    top + (bottom - top) * sy
}

/// Three octaves of [`noise2`].
fn fbm(x: f32, y: f32) -> f32 {
    0.5 * noise2(x, y)
        + 0.3 * noise2(x * 2.03 + 5.2, y * 2.03 + 1.3)
        + 0.2 * noise2(x * 4.01 + 1.7, y * 4.01 + 9.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::demo_devices;
    use crate::effects::{KDE_ACCENT_KEY, ParamValue, SYSTEM_PALETTE_KEY};
    use crate::layout::Scene;

    fn scene_leds() -> (Vec<LedPoint>, Vec<DeviceKind>) {
        let scene = Scene::build(&demo_devices(), &Default::default(), &Default::default());
        (
            scene.led_points(),
            scene.devices.iter().map(|d| d.info.kind).collect(),
        )
    }

    /// Automatic sensor: peripherals without a sensor follow the CPU
    /// temperature, or the CPU load when the temperature is unknown; GPU and
    /// RAM use their own sensor, and the CPU when it is missing.
    #[test]
    fn hardware_monitor_auto_falls_back_to_the_cpu() {
        let kind = EffectKind::HardwareMonitor;
        let params = EffectParams::default();
        let kinds = [
            DeviceKind::Keyboard,
            DeviceKind::Mouse,
            DeviceKind::MouseMat,
            DeviceKind::Headset,
            DeviceKind::Gpu,
            DeviceKind::Dram,
            DeviceKind::Motherboard,
        ];
        let leds: Vec<LedPoint> = (0..kinds.len())
            .map(|d| LedPoint {
                device: d,
                led: 0,
                x: 0.5,
                y: 0.5,
                u: 0.5,
                v: 0.5,
                rx: 0.01,
                ry: 0.01,
            })
            .collect();
        let low = params.number(kind, "temp_low");
        let high = params.number(kind, "temp_high");
        let run = |hw: HardwareSample| {
            let mut state = EffectState::default();
            let ctx = FrameContext {
                hardware: Some(&hw),
                device_kinds: &kinds,
                ..FrameContext::basic(0.0, 1.0 / 60.0, Rgb::WHITE)
            };
            let mut out = vec![Rgb::BLACK; leds.len()];
            render(kind, &params, &mut state, &ctx, &leds, &mut out);
            out
        };
        let sample = |cpu_temp, cpu_load, gpu_temp, gpu_load, mem_used| HardwareSample {
            cpu_temp,
            cpu_load,
            gpu_temp,
            gpu_load,
            mem_used,
            ..HardwareSample::default()
        };
        let cold = params.color(kind, "cold");
        let hot = params.color(kind, "hot");
        // Hot CPU, idle CPU load, cold GPU, little memory used.
        let out = run(sample(
            Some(high),
            Some(0.0),
            Some(low),
            Some(0.0),
            Some(0.0),
        ));
        for (d, c) in out.iter().enumerate() {
            let expected = match kinds[d] {
                DeviceKind::Gpu | DeviceKind::Dram => cold,
                _ => hot,
            };
            assert_eq!(*c, expected, "{:?}", kinds[d]);
        }
        // No CPU temperature: the CPU load (here at 100 %) takes over.
        let out = run(sample(None, Some(1.0), Some(low), Some(0.0), Some(0.0)));
        for (d, c) in out.iter().enumerate().take(4) {
            assert_eq!(*c, hot, "{:?}", kinds[d]);
        }
        // A GPU and RAM without readings follow the CPU temperature too.
        let out = run(sample(Some(high), Some(0.0), None, None, None));
        assert!(out.iter().all(|c| *c == hot), "{out:?}");
    }

    #[test]
    fn every_effect_renders_without_panicking() {
        let (leds, kinds) = scene_leds();
        let audio = AudioSpectrum {
            bands: [0.6; crate::signal::AUDIO_BANDS],
            bass: 0.8,
            mid: 0.4,
            treble: 0.2,
            level: 0.5,
            beat: true,
            captured_at: std::time::Instant::now(),
        };
        let screen = ScreenFrame {
            width: 4,
            height: 2,
            pixels: vec![Rgb::new(200, 10, 10); 8],
            captured_at: std::time::Instant::now(),
        };
        let hw = HardwareSample {
            cpu_temp: Some(70.0),
            cpu_load: Some(0.5),
            gpu_temp: None,
            gpu_load: Some(0.9),
            mem_used: Some(0.4),
            ..HardwareSample::default()
        };
        let cover = Arc::new(CoverArt::from_colours(
            1,
            &[Rgb::new(255, 80, 0), Rgb::new(0, 90, 255)],
        ));
        for palette in [false, true] {
            let mut params = EffectParams::default();
            for kind in EffectKind::ALL {
                if kind.supports_system_palette() {
                    params.set(kind, SYSTEM_PALETTE_KEY, ParamValue::Toggle(palette));
                }
            }
            for kind in EffectKind::ALL {
                let mut state = EffectState::default();
                let mut out = vec![Rgb::BLACK; leds.len()];
                for frame in 0..30 {
                    let ctx = FrameContext {
                        t: frame as f32 / 7.0,
                        dt: 1.0 / 60.0,
                        audio: Some(&audio),
                        screen: Some(&screen),
                        shader: Some(&screen),
                        hardware: Some(&hw),
                        cover: Some(&cover),
                        accent: Rgb::new(61, 174, 233),
                        device_kinds: &kinds,
                    };
                    render(kind, &params, &mut state, &ctx, &leds, &mut out);
                }
            }
        }
    }

    /// A cover with a colour in each corner.
    fn cover(id: u64, colours: &[Rgb]) -> Arc<CoverArt> {
        let mut c = CoverArt::from_colours(id, colours);
        c.playing = true;
        Arc::new(c)
    }

    fn show(
        params: &EffectParams,
        state: &mut EffectState,
        cover: Option<&Arc<CoverArt>>,
        (t, dt): (f32, f32),
        leds: &[LedPoint],
    ) -> Vec<Rgb> {
        let ctx = FrameContext {
            cover,
            ..FrameContext::basic(t, dt, Rgb::new(61, 174, 233))
        };
        let mut out = vec![Rgb::BLACK; leds.len()];
        render(EffectKind::CoverArt, params, state, &ctx, leds, &mut out);
        out
    }

    #[test]
    fn covers_fade_into_each_other() {
        let (leds, _) = scene_leds();
        let params = EffectParams::default();
        let mut state = EffectState::default();
        let red = cover(1, &[Rgb::new(255, 0, 0)]);
        let blue = cover(2, &[Rgb::new(0, 0, 255)]);
        let mean = |out: &[Rgb]| {
            let n = out.len() as f32;
            let sum = |f: fn(&Rgb) -> u8| out.iter().map(|c| f32::from(f(c))).sum::<f32>() / n;
            (sum(|c| c.r), sum(|c| c.b))
        };
        let dt = 1.0 / 60.0;
        let first = mean(&show(&params, &mut state, Some(&red), (0.0, dt), &leds));
        assert!(first.0 > 200.0 && first.1 < 5.0, "at once: {first:?}");
        // The next cover: neither jumps nor stops half-way.
        let mut last = first;
        for frame in 1..=120 {
            let out = show(
                &params,
                &mut state,
                Some(&blue),
                (frame as f32 * dt, dt),
                &leds,
            );
            let now = mean(&out);
            assert!(
                (now.0 - last.0).abs() < 8.0,
                "frame {frame}: {last:?} → {now:?}"
            );
            assert!(
                now.0 <= last.0 + 1.0 && now.1 >= last.1 - 1.0,
                "frame {frame}"
            );
            last = now;
        }
        assert!(last.0 < 5.0 && last.1 > 200.0, "done after 1.5 s: {last:?}");
        assert!(state.cover.previous.is_none(), "the old one is freed");
        // Nothing plays any more: towards the desktop colours, softly too.
        let out = show(&params, &mut state, None, (2.0, dt), &leds);
        assert!((mean(&out).1 - last.1).abs() < 8.0);
    }

    #[test]
    fn no_led_stays_off_on_a_dark_cover() {
        let (leds, _) = scene_leds();
        for colours in [
            // Nearly black with a little teal, all black, a faint grey.
            vec![Rgb::new(10, 10, 14), Rgb::new(0, 90, 80), Rgb::new(8, 8, 8)],
            vec![Rgb::BLACK],
            vec![Rgb::new(12, 12, 12), Rgb::new(20, 20, 20)],
        ] {
            for style in super::super::COVER_STYLES {
                let mut params = EffectParams::default();
                params.set(
                    EffectKind::CoverArt,
                    "style",
                    ParamValue::Choice((*style).to_owned()),
                );
                let mut state = EffectState::default();
                let c = cover(1, &colours);
                for frame in 0..40 {
                    let t = frame as f32 * 0.5;
                    let out = show(&params, &mut state, Some(&c), (t, 0.02), &leds);
                    let darkest = out.iter().map(|c| c.r.max(c.g).max(c.b)).min().unwrap();
                    assert!(darkest >= 25, "{style} {colours:?} at {t} s: {darkest}");
                }
            }
        }
    }

    #[test]
    fn audio_reaches_every_device() {
        let (leds, kinds) = scene_leds();
        let audio = AudioSpectrum {
            bands: [0.7; crate::signal::AUDIO_BANDS],
            bass: 0.7,
            mid: 0.7,
            treble: 0.7,
            level: 0.7,
            beat: false,
            captured_at: std::time::Instant::now(),
        };
        let params = EffectParams::default();
        let mut state = EffectState::default();
        let mut out = vec![Rgb::BLACK; leds.len()];
        for frame in 0..60 {
            let ctx = FrameContext {
                audio: Some(&audio),
                device_kinds: &kinds,
                ..FrameContext::basic(frame as f32 / 60.0, 1.0 / 60.0, Rgb::WHITE)
            };
            render(
                EffectKind::AudioVisualizer,
                &params,
                &mut state,
                &ctx,
                &leds,
                &mut out,
            );
        }
        let bg = params.color(EffectKind::AudioVisualizer, "background");
        let n_devices = leds.iter().map(|p| p.device).max().unwrap() + 1;
        for d in 0..n_devices {
            let lit = leds
                .iter()
                .zip(&out)
                .filter(|(p, c)| p.device == d && **c != bg)
                .count();
            assert!(lit > 0, "device {d} stays dark with music playing");
        }
    }

    #[test]
    fn screen_sync_samples_the_led_area() {
        let (leds, kinds) = scene_leds();
        // Left half red, right half blue.
        let (w, h) = (32, 18);
        let pixels = (0..w * h)
            .map(|i| {
                if (i % w) < w / 2 {
                    Rgb::new(255, 0, 0)
                } else {
                    Rgb::new(0, 0, 255)
                }
            })
            .collect();
        let screen = ScreenFrame {
            width: w,
            height: h,
            pixels,
            captured_at: std::time::Instant::now(),
        };
        let mut params = EffectParams::default();
        params.set(EffectKind::ScreenSync, "smoothing", ParamValue::Number(0.0));
        let mut out = vec![Rgb::BLACK; leds.len()];
        let ctx = FrameContext {
            screen: Some(&screen),
            device_kinds: &kinds,
            ..FrameContext::basic(0.0, 1.0 / 60.0, Rgb::WHITE)
        };
        render(
            EffectKind::ScreenSync,
            &params,
            &mut EffectState::default(),
            &ctx,
            &leds,
            &mut out,
        );
        for (p, c) in leds.iter().zip(&out) {
            if p.x + p.rx.max(0.012) < 0.48 {
                assert!(c.r > 200 && c.b < 30, "{p:?} {c:?}");
            } else if p.x - p.rx.max(0.012) > 0.52 {
                assert!(c.b > 200 && c.r < 30, "{p:?} {c:?}");
            }
        }
    }

    #[test]
    fn screen_sync_works_out_each_frame_once() {
        let (mut leds, _) = scene_leds();
        let kind = EffectKind::ScreenSync;
        let mut params = EffectParams::default();
        params.set(kind, "smoothing", ParamValue::Number(0.0));
        let frame = |c: Rgb| ScreenFrame {
            width: 2,
            height: 1,
            pixels: vec![c, Rgb::new(0, 0, 255)],
            captured_at: std::time::Instant::now(),
        };
        let mut state = EffectState::default();
        let mut run = |params: &EffectParams, leds: &[LedPoint], f: &ScreenFrame| {
            let ctx = FrameContext {
                screen: Some(f),
                ..FrameContext::basic(0.0, 1.0 / 60.0, Rgb::WHITE)
            };
            let mut out = vec![Rgb::BLACK; leds.len()];
            render(kind, params, &mut state, &ctx, leds, &mut out);
            let mut fresh = vec![Rgb::BLACK; leds.len()];
            render(
                kind,
                params,
                &mut EffectState::default(),
                &ctx,
                leds,
                &mut fresh,
            );
            assert_eq!(out, fresh, "same as without what was kept");
            out
        };
        let red = frame(Rgb::new(200, 40, 40));
        let first = run(&params, &leds, &red);
        assert_eq!(run(&params, &leds, &red), first);
        // Another frame, another setting, a device moved: worked out again.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let green = run(&params, &leds, &frame(Rgb::new(40, 200, 40)));
        assert_ne!(green, first);
        params.set(kind, "saturation", ParamValue::Number(2.5));
        assert_ne!(run(&params, &leds, &red), first);
        params.set(kind, "saturation", ParamValue::Number(1.3));
        assert_eq!(run(&params, &leds, &red), first);
        for p in &mut leds {
            p.x = 1.0 - p.x;
        }
        assert_ne!(run(&params, &leds, &red), first);
    }

    #[test]
    fn static_is_uniform() {
        let (leds, _) = scene_leds();
        let mut out = vec![Rgb::BLACK; leds.len()];
        let ctx = FrameContext::basic(0.0, 0.016, Rgb::WHITE);
        render(
            EffectKind::Static,
            &EffectParams::default(),
            &mut EffectState::default(),
            &ctx,
            &leds,
            &mut out,
        );
        assert!(out.iter().all(|c| *c == out[0]));
    }

    #[test]
    fn static_follows_kde_accent_when_synchronised() {
        let (leds, _) = scene_leds();
        let mut out = vec![Rgb::BLACK; leds.len()];
        let accent = Rgb::new(61, 174, 233);
        let ctx = FrameContext::basic(0.0, 0.016, accent);
        let mut params = EffectParams::default();
        params.set(EffectKind::Static, KDE_ACCENT_KEY, ParamValue::Toggle(true));
        render(
            EffectKind::Static,
            &params,
            &mut EffectState::default(),
            &ctx,
            &leds,
            &mut out,
        );
        assert!(out.iter().all(|c| *c == accent));
    }

    #[test]
    fn system_palette_uses_the_accent_as_dominant_colour() {
        let (leds, _) = scene_leds();
        let accent = Rgb::new(233, 84, 32);
        let mut params = EffectParams::default();
        params.set(
            EffectKind::ColorCycle,
            SYSTEM_PALETTE_KEY,
            ParamValue::Toggle(true),
        );
        let mut out = vec![Rgb::BLACK; leds.len()];
        render(
            EffectKind::ColorCycle,
            &params,
            &mut EffectState::default(),
            &FrameContext::basic(0.0, 0.016, accent),
            &leds,
            &mut out,
        );
        assert!(out.iter().all(|c| *c == accent));
    }

    #[test]
    fn noise_is_bounded() {
        for i in 0..500 {
            let x = i as f32 * 0.37 - 40.0;
            let n = fbm(x, x * 0.7 + 3.0);
            assert!((0.0..=1.0).contains(&n));
        }
    }
}
