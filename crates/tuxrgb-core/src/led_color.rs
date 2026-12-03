//! Colours of the LEDs as on the screen.
//!
//! A screen and an RGB LED do not turn the same three numbers into the same
//! light:
//!
//! * a screen follows the sRGB curve: a value of 50 % gives about a fifth of
//!   the light. An LED is driven by PWM, linearly: 50 % gives half of the
//!   light. Every mixed colour then gets far too much of its weaker
//!   channels on the LEDs – a pink of the interface (much red, a little blue)
//!   comes out purple, a pastel comes out washed out;
//! * the three LED dies are not balanced like a screen's white: green and
//!   blue are much more efficient than red, so the "white" of most ARGB
//!   hardware is cold, and every colour leans that way.
//!
//! [`LedCalibration`] undoes both before the colours leave TuxRGB for the
//! hardware: each channel goes through the screen's curve (the gamma) and is
//! then weighted by the white balance. The interface keeps showing the
//! colours as they are meant; the LEDs now show the same ones.
//!
//! The brightness slider keeps its feel (see
//! [`LedCalibration::level_exponent`]).

use crate::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Gamma of the screens (sRGB is close to a 2.2 power).
pub const DEFAULT_GAMMA: f32 = 2.2;
/// White balance of typical ARGB LEDs: green and blue toned down (between
/// neutral and FastLED's `TypicalLEDStrip` correction).
pub const DEFAULT_WHITE: [f32; 3] = [1.0, 0.80, 0.90];
pub const GAMMA_RANGE: std::ops::RangeInclusive<f32> = 1.0..=3.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LedCalibration {
    /// Correct the colours. Off: the values go to the LEDs as they are
    /// (TuxRGB 3.1.2 and earlier).
    pub enabled: bool,
    /// Curve applied to each channel, [`GAMMA_RANGE`].
    pub gamma: f32,
    /// Weight of red, green and blue, `0..=1` each: every device without
    /// its own white below.
    pub white: [f32; 3],
    /// Devices whose LEDs have another white (RAM and case fans rarely
    /// share the same LEDs), by device key ([`crate::DeviceKey`]).
    pub devices: BTreeMap<String, [f32; 3]>,
    /// The RAM sticks are set together (the interface writes the same white
    /// to each).
    pub link_ram: bool,
}

impl Default for LedCalibration {
    fn default() -> Self {
        Self {
            enabled: true,
            gamma: DEFAULT_GAMMA,
            white: DEFAULT_WHITE,
            devices: BTreeMap::new(),
            link_ram: true,
        }
    }
}

/// A white brought back into `0..=1`.
fn clean_white(w: [f32; 3]) -> [f32; 3] {
    w.map(|v| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            1.0
        }
    })
}

impl LedCalibration {
    /// Values brought back into range (a hand-edited configuration).
    pub fn sanitized(&self) -> Self {
        let gamma = if self.gamma.is_finite() {
            self.gamma.clamp(*GAMMA_RANGE.start(), *GAMMA_RANGE.end())
        } else {
            DEFAULT_GAMMA
        };
        Self {
            enabled: self.enabled,
            gamma,
            white: clean_white(self.white),
            devices: self
                .devices
                .iter()
                .take(256)
                .map(|(k, w)| (k.clone(), clean_white(*w)))
                .collect(),
            link_ram: self.link_ram,
        }
    }

    /// White of a device (its own, or the common one).
    pub fn white_of(&self, device_key: &str) -> [f32; 3] {
        self.devices
            .get(device_key)
            .copied()
            .map_or(self.white, clean_white)
    }

    /// Gamma in force (1 when the correction is off).
    pub fn effective_gamma(&self) -> f32 {
        if !self.enabled {
            1.0
        } else if self.gamma.is_finite() {
            self.gamma.clamp(*GAMMA_RANGE.start(), *GAMMA_RANGE.end())
        } else {
            DEFAULT_GAMMA
        }
    }

    /// Exponent of the brightness slider so that the light of the LEDs
    /// stays the square of the slider (see `engine::perceived_level`)
    /// whatever the gamma: the colours are scaled before the curve, which
    /// raises the scale to the gamma.
    pub fn level_exponent(&self) -> f32 {
        2.0 / self.effective_gamma()
    }

    /// What the colours go through on their way to the hardware (devices
    /// without a white of their own).
    pub fn grade(&self) -> LedGrade {
        self.grade_with(self.white)
    }

    /// The same for one device.
    pub fn grade_of(&self, device_key: &str) -> LedGrade {
        self.grade_with(self.white_of(device_key))
    }

    fn grade_with(&self, white: [f32; 3]) -> LedGrade {
        let gamma = self.effective_gamma();
        let white = if self.enabled {
            clean_white(white)
        } else {
            [1.0; 3]
        };
        let mut table = [[0f32; 256]; 3];
        for (ch, t) in table.iter_mut().enumerate() {
            for (v, out) in t.iter_mut().enumerate() {
                *out = (v as f32 / 255.0).powf(gamma) * white[ch] * 255.0;
            }
        }
        LedGrade {
            table,
            gamma,
            white,
        }
    }
}

/// How far above its exact value the rounding may take a weak channel (see
/// [`LedGrade::apply`]).
const WEAK_STEP: f32 = 1.25;

/// Brightness, curve and white balance of the LED colours, in one step.
///
/// The colours arrive at full brightness with the frame's level beside them
/// ([`crate::engine::Frame::level`]). Done in 8 bits one after the other,
/// the dimming and the curve round each channel on its own: at low
/// brightness a weak channel drops to 0 at one step of the slider and comes
/// back at the next, and the colour flickers between close hues (a white
/// going magenta, a pink going red). Here the brightest channel is rounded
/// first, and the two others keep their exact share of it: a colour only
/// gets darker when the slider moves, never another hue.
#[derive(Clone, Debug, PartialEq)]
pub struct LedGrade {
    /// Light of each channel value at full brightness, `0..=255`.
    table: [[f32; 256]; 3],
    gamma: f32,
    /// The white balance in `table` (`[1; 3]` without correction): the
    /// light of a channel divided by it is the light a screen would give.
    white: [f32; 3],
}

impl Default for LedGrade {
    fn default() -> Self {
        LedCalibration {
            enabled: false,
            ..LedCalibration::default()
        }
        .grade()
    }
}

impl LedGrade {
    /// Factor on the light for a frame `level` (the colours are dimmed
    /// before the curve: the curve raises the level to its gamma).
    pub fn scale(&self, level: f32) -> f32 {
        if level.is_finite() {
            level.clamp(0.0, 1.0).powf(self.gamma)
        } else {
            1.0
        }
    }

    /// `c` (full brightness) as sent to the LEDs at `scale`.
    #[inline]
    pub fn apply(&self, c: Rgb, scale: f32) -> Rgb {
        let f = [
            self.table[0][c.r as usize],
            self.table[1][c.g as usize],
            self.table[2][c.b as usize],
        ];
        let max = f[0].max(f[1]).max(f[2]);
        if max <= 0.0 {
            return Rgb::BLACK;
        }
        let top = (max * scale + 0.5).floor().min(255.0);
        if top <= 0.0 {
            return Rgb::BLACK;
        }
        let k = top / max;
        let weak = self.weak(f);
        let q = |i: usize| {
            let v = f[i];
            let x = v * k;
            // Ties (a share of exactly x.5) always round up: the same colour
            // one step brighter never loses a step on another channel.
            let n = (x + 0.5 + 1e-3).floor();
            // A weak channel ([`Self::weak`]) takes its next step only once
            // that step is no more than a quarter above its exact value.
            // Rounded up from half a step, its first step doubled its share
            // at low brightness: the colour washed out at one level of the
            // slider and came back at the next, again and again. Each
            // channel still only follows its exact value, so a fade only
            // ever gets darker.
            let n = if weak[i] && n > x * WEAK_STEP + 1e-4 {
                x.floor()
            } else {
                n
            };
            n.clamp(0.0, 255.0) as u8
        };
        Rgb::new(q(0), q(1), q(2))
    }

    /// The channels under half the brightest one in the colour itself, white
    /// balance undone (a grey has none, whatever the white of its LEDs).
    fn weak(&self, f: [f32; 3]) -> [bool; 3] {
        let own = std::array::from_fn::<f32, 3, _>(|i| {
            if self.white[i] > 0.0 {
                f[i] / self.white[i]
            } else {
                0.0
            }
        });
        let max = own[0].max(own[1]).max(own[2]);
        own.map(|v| v < 0.5 * max)
    }

    /// `c` at `scale` for one LED of a group whose lights blend into one
    /// (the ring of a fan, a strip, the bar of a RAM stick), `t` being that
    /// LED's own threshold, `0..1` (see [`blend_thresholds`]).
    ///
    /// In 8 bits, the weaker channels of a dim or pale colour are only a
    /// few steps: rounded the same way on every LED of a fan, a pale blue
    /// jumped from bluish white to vivid blue in one step of the saturation
    /// or brightness slider, and stayed there over a long stretch of it.
    /// Here each LED rounds every channel at its own threshold: over the
    /// group, each channel gives its exact light, and a slider that moves
    /// changes one LED after the other instead of all of them at once.
    /// Each LED still only gets darker when the brightness goes down.
    #[inline]
    pub fn apply_dithered(&self, c: Rgb, scale: f32, t: f32) -> Rgb {
        let scale = if scale.is_finite() {
            scale.clamp(0.0, 1.0)
        } else {
            1.0
        };
        // Never a full step: a value that is a whole number (an exact
        // 204 of the table may come out as 203.99998) stays itself, and
        // black stays black.
        let t = if t.is_finite() {
            t.clamp(0.0, 0.998) + 1e-3
        } else {
            0.5
        };
        let q = |v: f32| (v * scale + t).floor().clamp(0.0, 255.0) as u8;
        Rgb::new(
            q(self.table[0][c.r as usize]),
            q(self.table[1][c.g as usize]),
            q(self.table[2][c.b as usize]),
        )
    }

    /// `c` at `scale` for an LED with the threshold `t` of
    /// [`blend_thresholds`] (none: an LED on its own, [`Self::apply`]).
    #[inline]
    pub fn apply_at(&self, c: Rgb, scale: f32, t: Option<f32>) -> Rgb {
        match t {
            Some(t) => self.apply_dithered(c, scale, t),
            None => self.apply(c, scale),
        }
    }
}

/// Fewest LEDs in a zone for them to share their rounding (see
/// [`LedGrade::apply_dithered`]): below, a mouse logo and its wheel, the
/// two cups of a headset would each show their own tint.
const BLEND_MIN_LEDS: usize = 4;

/// Threshold of the `i`-th LED of a group (golden ratio sequence: any run
/// of consecutive LEDs, a fan of a chain of fans, gets thresholds spread
/// evenly over `0..1`). The first one rounds to the nearest.
#[inline]
pub fn blend_threshold(i: usize) -> f32 {
    const PHI: f64 = 0.618_033_988_749_894_9;
    (0.5 + i as f64 * PHI).fract() as f32
}

/// Threshold of each LED of a device for [`LedGrade::apply_at`], in LED
/// order (`None`: no LED shares its rounding).
///
/// Only the LEDs whose lights blend into one: the rings, strips and bars
/// of fans, coolers, LED strips, RAM, graphics cards, motherboards, cases
/// and mouse mats, at least [`BLEND_MIN_LEDS`] in a zone. Keys of a
/// keyboard, the few LEDs of a mouse or a headset, a light bulb, are seen
/// one by one: each keeps the same rounding as its neighbours.
pub fn blend_thresholds(
    kind: crate::DeviceKind,
    zones: impl IntoIterator<Item = (crate::ZoneKind, usize)>,
) -> Option<Box<[Option<f32>]>> {
    use crate::{DeviceKind as D, ZoneKind as Z};
    if !matches!(
        kind,
        D::Motherboard
            | D::Dram
            | D::Gpu
            | D::Cooler
            | D::LedStrip
            | D::Case
            | D::MouseMat
            | D::Storage
    ) {
        return None;
    }
    let mut out = Vec::new();
    let mut any = false;
    for (zone, n) in zones {
        let blend = n >= BLEND_MIN_LEDS && matches!(zone, Z::Linear | Z::Ring);
        any |= blend;
        out.extend((0..n).map(|i| blend.then(|| blend_threshold(i))));
    }
    any.then(|| out.into_boxed_slice())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::perceived_level;

    fn full(c: &LedCalibration, rgb: Rgb) -> Rgb {
        c.grade().apply(rgb, 1.0)
    }

    #[test]
    fn off_changes_nothing() {
        let c = LedCalibration {
            enabled: false,
            ..LedCalibration::default()
        };
        for v in [0u8, 1, 80, 128, 255] {
            assert_eq!(full(&c, Rgb::new(v, v, v)), Rgb::new(v, v, v));
        }
        assert_eq!(full(&c, Rgb::new(230, 80, 106)), Rgb::new(230, 80, 106));
        assert_eq!(c.level_exponent(), 2.0);
        // Without correction: a plain dimming.
        let g = c.grade();
        assert_eq!(
            g.apply(Rgb::new(200, 100, 0), g.scale(0.5)),
            Rgb::new(100, 50, 0)
        );
    }

    #[test]
    fn pink_of_the_interface_stays_pink() {
        // An accent pink: much red, a little green and blue.
        let pink = Rgb::new(230, 80, 106);
        let neutral = LedCalibration {
            white: [1.0; 3],
            ..LedCalibration::default()
        };
        let out = full(&neutral, pink);
        // Raw, blue was 46 % of red (purple on LEDs); as light on a
        // screen it is ~18 %: the LEDs now get that.
        let ratio = out.b as f32 / out.r as f32;
        assert!((0.15..0.21).contains(&ratio), "{out:?}");
        assert!(out.g < 25, "{out:?}");
    }

    #[test]
    fn ends_and_white_balance() {
        let c = LedCalibration::default();
        assert_eq!(full(&c, Rgb::BLACK), Rgb::BLACK);
        // Full white goes through the white balance only.
        assert_eq!(full(&c, Rgb::WHITE), Rgb::new(255, 204, 230));
        // Monotonic on every channel.
        let mut prev = Rgb::BLACK;
        for v in 0..=255u8 {
            let o = full(&c, Rgb::new(v, v, v));
            assert!(o.r >= prev.r && o.g >= prev.g && o.b >= prev.b);
            prev = o;
        }
    }

    /// Lowering the brightness only darkens a colour: no channel comes back
    /// up, and the hue stays (no white turning magenta at low light).
    #[test]
    fn lowering_the_brightness_never_changes_the_hue() {
        let c = LedCalibration::default();
        let g = c.grade();
        for colour in [
            Rgb::WHITE,
            Rgb::new(230, 80, 106),
            Rgb::new(61, 174, 233),
            Rgb::new(255, 128, 0),
        ] {
            let ideal = g.apply(colour, 1.0);
            let mut prev = ideal;
            for i in (0..=1000).rev() {
                let level = perceived_level(i as f32 / 1000.0, c.level_exponent());
                let now = g.apply(colour, g.scale(level));
                assert!(
                    now.r <= prev.r && now.g <= prev.g && now.b <= prev.b,
                    "{colour:?}: {prev:?} -> {now:?}"
                );
                prev = now;
            }
            assert_eq!(prev, Rgb::BLACK);
        }
        // White stays white down to the last step (independent rounding
        // gave (1, 0, 1), magenta).
        for i in 1..=60 {
            let level = perceived_level(i as f32 / 1000.0, c.level_exponent());
            let w = g.apply(Rgb::WHITE, g.scale(level));
            assert!(w == Rgb::BLACK || (w.g > 0 && w.b > 0), "{w:?} at {i}");
        }
    }

    /// Lowering the brightness never washes a colour out at one level and
    /// brings it back at the next: a weak channel's first step, rounded up
    /// from half a step, doubled its share at the bottom of the slider.
    #[test]
    fn dimming_never_washes_a_colour_out() {
        let chroma = |g: &LedGrade, v: [f32; 3]| {
            let lab = crate::oklab::linear_srgb_to_oklab(std::array::from_fn(|i| {
                v[i] / (255.0 * g.white[i])
            }));
            lab.a.hypot(lab.b)
        };
        for white in [DEFAULT_WHITE, [1.0, 0.6, 0.85], [0.9, 1.0, 0.7]] {
            let c = LedCalibration {
                white,
                ..LedCalibration::default()
            };
            let g = c.grade();
            let mut washed = Vec::new();
            for hue in (0..360).step_by(10) {
                for sat in [0.5f32, 0.7, 0.85, 0.95] {
                    let h = hue as f32 / 60.0;
                    let x = sat * (1.0 - (h % 2.0 - 1.0).abs());
                    let (r, gg, b) = match h as u32 {
                        0 => (sat, x, 0.0),
                        1 => (x, sat, 0.0),
                        2 => (0.0, sat, x),
                        3 => (0.0, x, sat),
                        4 => (x, 0.0, sat),
                        _ => (sat, 0.0, x),
                    };
                    let byte = |v: f32| ((v + 1.0 - sat) * 255.0).round() as u8;
                    let colour = Rgb::new(byte(r), byte(gg), byte(b));
                    let f = [
                        g.table[0][colour.r as usize],
                        g.table[1][colour.g as usize],
                        g.table[2][colour.b as usize],
                    ];
                    let max = f[0].max(f[1]).max(f[2]);
                    // Every level of the 40 lowest steps of the brightest
                    // channel, as the slider goes down.
                    for top in (1..=40).rev() {
                        let scale = top as f32 / max;
                        let exact = chroma(&g, f.map(|v| v * scale));
                        if exact < 0.02 {
                            continue;
                        }
                        let shown = g.apply(colour, scale);
                        let shown = chroma(&g, [shown.r as f32, shown.g as f32, shown.b as f32]);
                        if shown < 0.85 * exact {
                            washed.push((colour, top));
                        }
                    }
                }
            }
            assert!(washed.len() <= 3, "{white:?}: {} {washed:?}", washed.len());
        }
    }

    /// A grey has no weak channel, whatever the white of its LEDs: with a
    /// low blue weight, it does not turn yellow at the bottom of the slider.
    #[test]
    fn greys_keep_their_white_at_the_bottom() {
        let c = LedCalibration {
            white: [1.0, 0.8, 0.35],
            ..LedCalibration::default()
        };
        let g = c.grade();
        for v in [255u8, 128, 40] {
            let grey = Rgb::new(v, v, v);
            let max = g.table[0][v as usize];
            for top in 1..=12 {
                let scale = top as f32 / max;
                let shown = g.apply(grey, scale);
                let blue = 0.35 * top as f32;
                let nearest = (blue + 0.5 + 1e-3).floor() as u8;
                assert_eq!(shown.b, nearest, "{grey:?} at {top}: {shown:?}");
            }
        }
    }

    /// Exact light of each channel of `c` at `scale` (before rounding).
    fn exact(g: &LedGrade, c: Rgb, scale: f32) -> [f32; 3] {
        [
            g.table[0][c.r as usize] * scale,
            g.table[1][c.g as usize] * scale,
            g.table[2][c.b as usize] * scale,
        ]
    }

    /// Mean of each channel over `n` LEDs sharing their rounding.
    fn ring(g: &LedGrade, c: Rgb, scale: f32, n: usize) -> [f32; 3] {
        let mut sum = [0f32; 3];
        for i in 0..n {
            let o = g.apply_dithered(c, scale, blend_threshold(i));
            for (s, v) in sum.iter_mut().zip([o.r, o.g, o.b]) {
                *s += v as f32;
            }
        }
        sum.map(|s| s / n as f32)
    }

    fn test_colours() -> Vec<Rgb> {
        vec![
            Rgb::WHITE,
            Rgb::new(124, 77, 255),
            Rgb::new(175, 220, 255),
            Rgb::new(133, 203, 255),
            Rgb::new(194, 188, 255),
            Rgb::new(255, 129, 112),
            Rgb::new(230, 80, 106),
            Rgb::new(255, 128, 0),
            Rgb::new(61, 174, 233),
            Rgb::new(90, 255, 140),
        ]
    }

    /// The LEDs of a fan ring, together, give each channel its exact
    /// light, where rounding them all the same way was off by up to a
    /// whole step (a pale colour at low brightness: its weak channels are
    /// only a few steps).
    #[test]
    fn a_ring_of_leds_gives_the_exact_light() {
        for enabled in [true, false] {
            let c = LedCalibration {
                enabled,
                ..LedCalibration::default()
            };
            let g = c.grade();
            for colour in test_colours() {
                for n in [8usize, 12, 16, 36] {
                    let (mut worst, mut worst_plain) = (0f32, 0f32);
                    for i in 1..=100 {
                        let scale = g.scale(perceived_level(i as f32 / 100.0, c.level_exponent()));
                        let want = exact(&g, colour, scale);
                        let got = ring(&g, colour, scale, n);
                        let plain = g.apply(colour, scale);
                        for ch in 0..3 {
                            worst = worst.max((got[ch] - want[ch]).abs());
                            let p = [plain.r, plain.g, plain.b][ch] as f32;
                            worst_plain = worst_plain.max((p - want[ch]).abs());
                        }
                    }
                    let bound = if n >= 12 { 0.17 } else { 0.25 };
                    assert!(
                        worst <= bound,
                        "{colour:?} ×{n} (correction {enabled}): {worst} (plain {worst_plain})"
                    );
                }
            }
        }
    }

    /// The user's case: a pale blue at 35 % brightness through the whole
    /// saturation slider. Rounded the same way on the whole fan, it jumped
    /// between a few far-apart mixes; shared, the fan moves a little at
    /// each step.
    #[test]
    fn the_saturation_slider_moves_a_fan_smoothly() {
        let c = LedCalibration::default();
        let g = c.grade();
        for base in [
            Rgb::new(124, 77, 255),
            Rgb::new(0, 170, 255),
            Rgb::new(70, 160, 255),
        ] {
            // Down to a handful of steps on the brightest channel.
            for top in [3.0f32, 5.0, 10.0, 28.0] {
                let f = [
                    g.table[0][base.r as usize],
                    g.table[1][base.g as usize],
                    g.table[2][base.b as usize],
                ];
                let scale = top / f[0].max(f[1]).max(f[2]);
                // How much further than the exact colour the fan moves
                // between two steps of the slider.
                let mut prev: Option<([f32; 3], [f32; 3], [f32; 3])> = None;
                let (mut jump, mut jump_plain) = (0f32, 0f32);
                for s in 10..=130 {
                    let sat = crate::oklab::saturate(base.r, base.g, base.b, s as f32 / 100.0);
                    let colour = Rgb::new(sat[0], sat[1], sat[2]);
                    let shared = ring(&g, colour, scale, 12);
                    let p = g.apply(colour, scale);
                    let plain = [p.r as f32, p.g as f32, p.b as f32];
                    let want = exact(&g, colour, scale);
                    if let Some((ps, pp, pw)) = prev {
                        for ch in 0..3 {
                            let moved = (want[ch] - pw[ch]).abs();
                            jump = jump.max((shared[ch] - ps[ch]).abs() - moved);
                            jump_plain = jump_plain.max((plain[ch] - pp[ch]).abs() - moved);
                        }
                    }
                    for ch in 0..3 {
                        assert!(
                            (shared[ch] - want[ch]).abs() <= 0.17,
                            "{base:?} top {top} sat {s}: {shared:?} vs {want:?}"
                        );
                    }
                    prev = Some((shared, plain, want));
                }
                // Up to a whole step more on every LED at once, before; now
                // a third of one at most.
                assert!(
                    jump <= 0.34,
                    "{base:?} top {top}: {jump} (plain {jump_plain})"
                );
                assert!(jump_plain >= 0.5, "{base:?} top {top}: plain {jump_plain}");
            }
        }
    }

    /// Every LED of a ring only gets darker when the brightness goes down,
    /// channel by channel, down to black.
    #[test]
    fn a_shared_led_only_gets_darker() {
        let c = LedCalibration::default();
        let g = c.grade();
        for colour in test_colours() {
            for i in 0..12 {
                let t = blend_threshold(i);
                let mut prev = g.apply_dithered(colour, 1.0, t);
                for step in (0..=1000).rev() {
                    let level = perceived_level(step as f32 / 1000.0, c.level_exponent());
                    let now = g.apply_dithered(colour, g.scale(level), t);
                    assert!(
                        now.r <= prev.r && now.g <= prev.g && now.b <= prev.b,
                        "{colour:?} LED {i}: {prev:?} -> {now:?}"
                    );
                    prev = now;
                }
                assert_eq!(prev, Rgb::BLACK);
            }
        }
    }

    #[test]
    fn sharing_keeps_black_and_whole_values() {
        let off = LedCalibration {
            enabled: false,
            ..LedCalibration::default()
        }
        .grade();
        let on = LedCalibration::default().grade();
        for i in 0..40 {
            let t = blend_threshold(i);
            assert_eq!(on.apply_dithered(Rgb::BLACK, 0.7, t), Rgb::BLACK);
            assert_eq!(on.apply_dithered(Rgb::WHITE, 0.0, t), Rgb::BLACK);
            // Without correction, full brightness: the colour itself.
            for c in test_colours() {
                assert_eq!(off.apply_dithered(c, 1.0, t), c);
            }
            // Full white: only the half step of blue (229.5) is shared.
            let w = on.apply_dithered(Rgb::WHITE, 1.0, t);
            assert!(
                w.r == 255 && w.g == 204 && (229..=230).contains(&w.b),
                "{w:?}"
            );
        }
        assert_eq!(
            on.apply_at(Rgb::WHITE, 1.0, None),
            on.apply(Rgb::WHITE, 1.0)
        );
    }

    #[test]
    fn only_leds_that_blend_share_their_rounding() {
        use crate::{DeviceKind as D, ZoneKind as Z};
        // A fan hub: a ring of 12, a single logo LED.
        let fan = blend_thresholds(D::Cooler, [(Z::Ring, 12), (Z::Single, 1)]).unwrap();
        assert_eq!(fan.len(), 13);
        assert!(fan[..12].iter().all(Option::is_some) && fan[12].is_none());
        assert_eq!(fan[0], Some(0.5));
        // An ARGB header of a motherboard with two short zones and a strip.
        let mb = blend_thresholds(D::Motherboard, [(Z::Linear, 2), (Z::Linear, 30)]).unwrap();
        assert!(mb[..2].iter().all(Option::is_none) && mb[2..].iter().all(Option::is_some));
        // Seen one by one: keys, a mouse, a headset; or nothing to blend.
        assert!(blend_thresholds(D::Keyboard, [(Z::Matrix, 104)]).is_none());
        assert!(blend_thresholds(D::Keyboard, [(Z::Linear, 104)]).is_none());
        assert!(blend_thresholds(D::Mouse, [(Z::Linear, 8)]).is_none());
        assert!(blend_thresholds(D::Headset, [(Z::Linear, 2)]).is_none());
        assert!(blend_thresholds(D::Dram, [(Z::Linear, 3)]).is_none());
        assert!(blend_thresholds(D::Gpu, [(Z::Matrix, 64)]).is_none());
        // Any run of LEDs (one fan of a chain) has its thresholds spread
        // over 0..1.
        for start in [0usize, 7, 12, 25] {
            let mut t: Vec<f32> = (start..start + 8).map(blend_threshold).collect();
            t.sort_by(f32::total_cmp);
            let gaps = t
                .windows(2)
                .map(|w| w[1] - w[0])
                .fold(t[0] + 1.0 - t[7], f32::max);
            assert!(gaps < 0.25, "{start}: {t:?}");
        }
    }

    #[test]
    fn brightness_keeps_its_feel() {
        // Slider at 50 %: the light must stay 25 % of full (as before).
        let c = LedCalibration {
            white: [1.0; 3],
            ..LedCalibration::default()
        };
        let g = c.grade();
        let level = perceived_level(0.5, c.level_exponent());
        let light = g.apply(Rgb::WHITE, g.scale(level)).r as f32 / 255.0;
        assert!((light - 0.25).abs() < 0.01, "{light}");
    }

    #[test]
    fn nonsense_is_cleaned() {
        let c = LedCalibration {
            enabled: true,
            gamma: f32::NAN,
            white: [2.0, -1.0, 0.5],
            devices: [("ram".to_owned(), [f32::NAN, 3.0, 0.2])].into(),
            link_ram: true,
        }
        .sanitized();
        assert_eq!(c.gamma, DEFAULT_GAMMA);
        assert_eq!(c.white, [1.0, 0.0, 0.5]);
        assert_eq!(c.devices["ram"], [1.0, 1.0, 0.2]);
    }

    #[test]
    fn each_device_can_have_its_own_white() {
        let mut c = LedCalibration::default();
        c.devices.insert("ram".into(), [0.9, 1.0, 0.7]);
        assert_eq!(c.white_of("ram"), [0.9, 1.0, 0.7]);
        assert_eq!(c.white_of("case"), DEFAULT_WHITE);
        assert_eq!(
            c.grade_of("ram").apply(Rgb::WHITE, 1.0),
            Rgb::new(230, 255, 179)
        );
        assert_eq!(
            c.grade_of("case").apply(Rgb::WHITE, 1.0),
            Rgb::new(255, 204, 230)
        );
        // Correction off: no white balance at all.
        c.enabled = false;
        assert_eq!(c.grade_of("ram").apply(Rgb::WHITE, 1.0), Rgb::WHITE);
        // Older configurations: no devices, RAM linked.
        let old: LedCalibration =
            serde_json::from_str(r#"{"enabled":true,"gamma":2.2,"white":[1,0.8,0.9]}"#).unwrap();
        assert!(old.devices.is_empty() && old.link_ram);
    }
}
