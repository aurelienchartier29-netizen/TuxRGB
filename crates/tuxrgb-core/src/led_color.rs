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
        // Ties (a share of exactly x.5) always round up: the same colour one
        // step brighter never loses a step on another channel.
        let q = |x: f32| (x * k + 0.5 + 1e-3).floor().clamp(0.0, 255.0) as u8;
        Rgb::new(q(f[0]), q(f[1]), q(f[2]))
    }

    /// `c` as sent to the LEDs at `scale`, in a frame that holds still
    /// ([`crate::engine::Frame::still`]).
    ///
    /// In 8 bits the weaker channels of a dim or pale colour are only a few
    /// steps, and rounding them one by one ([`Self::apply`]) can lean the
    /// hue to one side: a pale red at low brightness given one step of
    /// green too many turns orange, one of blue too many turns pink. Here
    /// the brightest channel is rounded as in `apply`, and the two others
    /// take whichever of their two nearest steps keeps the colour closest
    /// to the one intended, the hue counting most (OKLab, as the LEDs show
    /// it once their white balance is undone).
    ///
    /// Not for colours in motion: from one step of a fade to the next, the
    /// best steps can change, and a fade must only ever get darker.
    pub fn apply_still(&self, c: Rgb, scale: f32) -> Rgb {
        let plain = self.apply(c, scale);
        let f = [
            self.table[0][c.r as usize],
            self.table[1][c.g as usize],
            self.table[2][c.b as usize],
        ];
        let max = f[0].max(f[1]).max(f[2]);
        let top = match plain.r.max(plain.g).max(plain.b) {
            0 => return plain,
            t => t as f32,
        };
        let k = top / max;
        let exact = f.map(|v| v * k);
        let brightest = (0..3).fold(0, |m, i| if f[i] > f[m] { i } else { m });
        // As a screen would show it, in OKLab.
        let lab = |v: [f32; 3]| {
            crate::oklab::linear_srgb_to_oklab(std::array::from_fn(|i| {
                if self.white[i] > 0.0 {
                    v[i] / (255.0 * self.white[i])
                } else {
                    0.0
                }
            }))
        };
        let goal = lab(exact);
        let goal_c = goal.a.hypot(goal.b);
        let error = |q: [f32; 3]| {
            let o = lab(q);
            let dl = o.l - goal.l;
            let dc = o.a.hypot(o.b) - goal_c;
            let dh2 = ((o.a - goal.a).powi(2) + (o.b - goal.b).powi(2) - dc * dc).max(0.0);
            dl * dl + dc * dc + 9.0 * dh2
        };
        let steps = |i: usize| -> [f32; 2] {
            if i == brightest {
                [top; 2]
            } else {
                let v = exact[i].clamp(0.0, 255.0);
                [v.floor(), v.ceil()]
            }
        };
        let plain_f = [plain.r as f32, plain.g as f32, plain.b as f32];
        let (mut best, mut best_e) = (plain_f, error(plain_f));
        for r in steps(0) {
            for g in steps(1) {
                for b in steps(2) {
                    let q = [r, g, b];
                    // Only a better colour replaces the usual rounding.
                    let e = error(q);
                    if e < best_e - 1e-9 {
                        (best, best_e) = (q, e);
                    }
                }
            }
        }
        Rgb::new(best[0] as u8, best[1] as u8, best[2] as u8)
    }

    /// [`Self::apply_still`] for a frame that holds still, [`Self::apply`]
    /// otherwise.
    #[inline]
    pub fn paint(&self, c: Rgb, scale: f32, still: bool) -> Rgb {
        if still {
            self.apply_still(c, scale)
        } else {
            self.apply(c, scale)
        }
    }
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

    /// Hue of what the LEDs show, white balance undone (OKLab, degrees),
    /// next to that of the exact colour.
    fn hue_error(g: &LedGrade, c: Rgb, scale: f32, shown: Rgb) -> f32 {
        let f = [
            g.table[0][c.r as usize],
            g.table[1][c.g as usize],
            g.table[2][c.b as usize],
        ];
        let hue = |v: [f32; 3]| {
            let lab = crate::oklab::linear_srgb_to_oklab(std::array::from_fn(|i| {
                v[i] / (255.0 * g.white[i])
            }));
            (lab.b.atan2(lab.a), lab.a.hypot(lab.b))
        };
        let (h0, c0) = hue(f.map(|v| v * scale));
        let (h1, c1) = hue([shown.r as f32, shown.g as f32, shown.b as f32]);
        if c0 < 0.02 || c1 < 1e-4 {
            return 0.0;
        }
        let d = (h1 - h0).to_degrees();
        ((d + 540.0) % 360.0 - 180.0).abs()
    }

    /// A pale red (the saturation slider below 100 %) at a low brightness:
    /// rounded one channel at a time it went orange at one brightness and
    /// pink at the next; holding still, it keeps its hue.
    #[test]
    fn a_still_colour_keeps_its_hue_at_low_brightness() {
        let c = LedCalibration::default();
        let g = c.grade();
        let pale_reds = [
            Rgb::new(255, 87, 70),
            Rgb::new(255, 129, 112),
            Rgb::new(255, 167, 153),
        ];
        let mut worst = (0f32, 0f32);
        let (mut plain_off, mut still_off) = (0, 0);
        for red in pale_reds {
            for i in 30..=100 {
                let scale = g.scale(perceived_level(i as f32 / 100.0, c.level_exponent()));
                let plain = hue_error(&g, red, scale, g.apply(red, scale));
                let still = hue_error(&g, red, scale, g.apply_still(red, scale));
                worst = (worst.0.max(plain), worst.1.max(still));
                plain_off += (plain > 2.0) as u32;
                still_off += (still > 2.0) as u32;
            }
        }
        // Half as many visible hue errors (> 2°), and smaller ones.
        assert!(worst.1 < 3.5 && worst.1 < worst.0, "{worst:?}");
        assert!(still_off * 2 <= plain_off, "{plain_off} -> {still_off}");
    }

    #[test]
    fn holding_still_is_never_further_from_the_colour() {
        let c = LedCalibration::default();
        let g = c.grade();
        let (mut plain_off, mut still_off) = (0, 0);
        for hue in (0..360).step_by(7) {
            for sat in [0.3f32, 0.5, 0.7, 0.9, 1.0] {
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
                for i in (20..=100).step_by(4) {
                    let scale = g.scale(perceived_level(i as f32 / 100.0, c.level_exponent()));
                    let plain = g.apply(colour, scale);
                    let still = g.apply_still(colour, scale);
                    // Same brightest channel, the others one step at most.
                    let top = |c: Rgb| c.r.max(c.g).max(c.b);
                    assert_eq!(top(plain), top(still), "{colour:?} at {i}");
                    for (p, s) in [(plain.r, still.r), (plain.g, still.g), (plain.b, still.b)] {
                        assert!(p.abs_diff(s) <= 1, "{colour:?} at {i}: {plain:?} {still:?}");
                    }
                    let (hp, hs) = (
                        hue_error(&g, colour, scale, plain),
                        hue_error(&g, colour, scale, still),
                    );
                    plain_off += (hp > 3.0) as u32;
                    still_off += (hs > 3.0) as u32;
                }
            }
        }
        // A third fewer visible hue errors (> 3°) at 20 % brightness and above.
        assert!(still_off * 3 <= plain_off * 2, "{plain_off} -> {still_off}");
        // White stays white down to the last step.
        for i in 1..=60 {
            let level = perceived_level(i as f32 / 1000.0, c.level_exponent());
            let w = g.apply_still(Rgb::WHITE, g.scale(level));
            assert!(w == Rgb::BLACK || (w.g > 0 && w.b > 0), "{w:?} at {i}");
        }
        // Pure colours, black: as before.
        for c in [Rgb::new(255, 0, 0), Rgb::new(0, 255, 0), Rgb::BLACK] {
            assert_eq!(g.apply_still(c, 0.3), g.apply(c, 0.3));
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
