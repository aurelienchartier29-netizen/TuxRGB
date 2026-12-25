//! Spring physics for M3 Expressive motion.
//!
//! Springs keep their velocity when the target changes mid-flight, which is
//! what makes expressive motion feel physical (Bézier tweens restart).
//! The GUI only subscribes to frame events while a spring is moving, so an
//! idle window costs zero CPU.

use super::tokens::SpringSpec;
use std::sync::atomic::{AtomicU32, Ordering};

/// Speed of every interface animation (Réglages → Vitesse des animations):
/// animation clocks run this many times faster than real time.
static TIME_SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0

/// Range of the setting (25 % to 300 %).
pub const SPEED_MIN: f32 = 0.25;
pub const SPEED_MAX: f32 = 3.0;

pub fn set_time_scale(speed: f32) {
    let s = if speed.is_finite() { speed } else { 1.0 };
    TIME_SCALE.store(s.clamp(SPEED_MIN, SPEED_MAX).to_bits(), Ordering::Relaxed);
}

pub fn time_scale() -> f32 {
    f32::from_bits(TIME_SCALE.load(Ordering::Relaxed))
}

/// Longest frame an animation step accounts for: a slower frame moves the
/// animation that far only (no jump).
pub const MAX_FRAME_DT: f32 = 0.1;

/// How long the window's frames take lately (real seconds).
static FRAME_TIME: AtomicU32 = AtomicU32::new((1.0f32 / 60.0).to_bits());

pub fn frame_time() -> f32 {
    f32::from_bits(FRAME_TIME.load(Ordering::Relaxed))
}

/// One more frame of `real` seconds (smoothed).
pub fn note_frame(real: f32) {
    if !real.is_finite() || real <= 0.0 {
        return;
    }
    let t = 0.7 * frame_time() + 0.3 * real.min(0.2);
    FRAME_TIME.store(t.clamp(1.0 / 240.0, 0.2).to_bits(), Ordering::Relaxed);
}

/// Animation time to step between the frame drawn at `last` and the one at
/// `now`. The first frame of an animation (`last` unknown) appears one
/// frame later than the click that started it: it is drawn that far along
/// already, so a heavy frame (a page shown for the first time, a busy
/// computer) never holds an indicator back.
pub fn frame_step(last: Option<std::time::Instant>, now: std::time::Instant) -> f32 {
    let real = last.map_or_else(frame_time, |t| {
        now.saturating_duration_since(t).as_secs_f32()
    });
    scaled(real.min(MAX_FRAME_DT))
}

/// Frame time of an animation at the chosen animation speed.
#[inline]
pub fn scaled(dt: f32) -> f32 {
    dt * time_scale()
}

/// Where a spring released at rest from 0 towards 1 is `t` seconds later.
///
/// The exact solution of the same physics as [`Spring`] (unit mass): the
/// animations driven by a clock rather than frame by frame (page changes,
/// devices arriving, the loading indicator) follow the Material springs
/// too, overshoot included for the expressive spatial ones.
pub fn step_response(t: f32, spec: SpringSpec) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let w = spec.stiffness.sqrt();
    let z = spec.damping;
    if z < 1.0 {
        let wd = w * (1.0 - z * z).sqrt();
        1.0 - (-z * w * t).exp() * ((wd * t).cos() + z * w / wd * (wd * t).sin())
    } else if z == 1.0 {
        1.0 - (-w * t).exp() * (1.0 + w * t)
    } else {
        let s = (z * z - 1.0).sqrt();
        let (r1, r2) = (-w * (z - s), -w * (z + s));
        1.0 + (r2 * (r1 * t).exp() - r1 * (r2 * t).exp()) / (r1 - r2)
    }
}

/// How far from its end ([`step_response`]) the spring can still be, from
/// `t` seconds on: the envelope of its oscillations.
fn step_envelope(t: f32, spec: SpringSpec) -> f32 {
    let w = spec.stiffness.sqrt();
    let z = spec.damping;
    if z < 1.0 {
        (-z * w * t).exp() / (1.0 - z * z).sqrt()
    } else {
        // Without overshoot the distance only shrinks.
        1.0 - step_response(t, spec)
    }
}

/// Seconds until the spring stays within `tolerance` of its end (a
/// fraction of the distance travelled).
pub fn settle_time(spec: SpringSpec, tolerance: f32) -> f32 {
    let mut t = 0.0;
    while t < 5.0 && step_envelope(t, spec) > tolerance {
        t += 0.002;
    }
    t
}

/// Moves a spring (unit mass) `dt` seconds further. Fixed sub-steps keep
/// the stiff ones stable at any frame rate.
fn advance(value: &mut f32, velocity: &mut f32, target: f32, spec: SpringSpec, dt: f32) {
    const STEP: f32 = 1.0 / 480.0;
    let k = spec.stiffness;
    let c = 2.0 * spec.damping * k.sqrt();
    // (At most the longest frame at the highest animation speed.)
    let mut left = dt.clamp(0.0, MAX_FRAME_DT * SPEED_MAX);
    while left > 0.0 {
        let h = left.min(STEP);
        *velocity += (-k * (*value - target) - c * *velocity) * h;
        *value += *velocity * h;
        left -= h;
    }
}

/// The spring of a widget, kept in its state: events move the target, the
/// frames move the value.
#[derive(Clone, Copy, Debug)]
pub struct Follow {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Follow {
    /// At rest.
    pub fn new(value: f32) -> Self {
        Self::released(value, value)
    }

    /// Let go at `from`, heading for `target`.
    pub fn released(from: f32, target: f32) -> Self {
        Self {
            value: from,
            velocity: 0.0,
            target,
        }
    }

    /// Heads for 1 (`on`) or 0.
    pub fn aim(&mut self, on: bool) {
        self.target = f32::from(u8::from(on));
    }

    pub fn moving(&self) -> bool {
        (self.value - self.target).abs() > 0.001 || self.velocity.abs() > 0.01
    }

    pub fn step(&mut self, dt: f32, spec: SpringSpec) {
        if self.moving() {
            advance(&mut self.value, &mut self.velocity, self.target, spec, dt);
        }
        if !self.moving() {
            *self = Self::new(self.target);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    spec: SpringSpec,
    moving: bool,
}

impl Spring {
    pub fn new(value: f32, spec: SpringSpec) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            spec,
            moving: false,
        }
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    /// The value it is heading to.
    #[inline]
    pub fn target(&self) -> f32 {
        self.target
    }

    #[inline]
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    pub fn set_spec(&mut self, spec: SpringSpec) {
        self.spec = spec;
    }

    /// Animates towards `target` (keeps the current velocity).
    pub fn set_target(&mut self, target: f32) {
        if (target - self.target).abs() > f32::EPSILON {
            self.target = target;
            self.moving = true;
        }
    }

    /// Jumps to `value` without animation.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
        self.moving = false;
    }

    /// Restarts from `from` towards `to`.
    pub fn restart(&mut self, from: f32, to: f32) {
        self.value = from;
        self.velocity = 0.0;
        self.target = to;
        self.moving = (from - to).abs() > f32::EPSILON;
    }

    /// Advances the simulation; returns `true` while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.moving {
            return false;
        }
        advance(
            &mut self.value,
            &mut self.velocity,
            self.target,
            self.spec,
            dt,
        );
        let range = 1.0f32.max(self.target.abs());
        if (self.value - self.target).abs() < 0.0005 * range && self.velocity.abs() < 0.005 * range
        {
            self.value = self.target;
            self.velocity = 0.0;
            self.moving = false;
        }
        self.moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::tokens::motion;

    fn settle(mut s: Spring) -> (f32, f32) {
        let mut t = 0.0;
        let mut peak = s.value();
        while s.step(1.0 / 60.0) {
            t += 1.0 / 60.0;
            peak = peak.max(s.value());
            assert!(t < 5.0, "spring never settled");
        }
        (t, peak)
    }

    #[test]
    fn expressive_spatial_overshoots_then_settles() {
        let mut s = Spring::new(0.0, motion::EXPRESSIVE_FAST_SPATIAL);
        s.set_target(1.0);
        let (t, peak) = settle(s);
        assert!(peak > 1.02, "expected overshoot, peak={peak}");
        assert!(t < 1.0, "settle time {t}");
    }

    #[test]
    fn animation_speed_scales_time_and_is_bounded() {
        set_time_scale(10.0);
        assert_eq!(time_scale(), SPEED_MAX);
        set_time_scale(0.0);
        assert_eq!(time_scale(), SPEED_MIN);
        set_time_scale(f32::NAN);
        assert_eq!(time_scale(), 1.0);
        // At 200 % a spring driven by scaled frames settles twice as fast.
        let settle_with = |speed: f32| {
            set_time_scale(speed);
            let mut s = Spring::new(0.0, motion::DEFAULT_EFFECTS);
            s.set_target(1.0);
            let mut frames = 0;
            while s.step(scaled(1.0 / 60.0)) {
                frames += 1;
            }
            frames
        };
        let (normal, fast) = (settle_with(1.0), settle_with(2.0));
        set_time_scale(1.0);
        assert!(
            (fast as f32 - normal as f32 / 2.0).abs() <= 1.5,
            "{normal} / {fast}"
        );
    }

    #[test]
    fn step_response_is_the_simulated_spring() {
        for spec in [
            motion::EXPRESSIVE_FAST_SPATIAL,
            motion::EXPRESSIVE_DEFAULT_SPATIAL,
            motion::STANDARD_DEFAULT_SPATIAL,
            motion::DEFAULT_EFFECTS,
            motion::FAST_EFFECTS,
        ] {
            let mut s = Spring::new(0.0, spec);
            s.set_target(1.0);
            let mut t = 0.0;
            for _ in 0..40 {
                s.step(1.0 / 60.0);
                t += 1.0 / 60.0;
                // The simulation (sub-steps of 1/480 s) runs about half a
                // sub-step ahead and damps a hair more (the stiffest spring
                // peaks at 1.088 instead of 1.095): the same motion within
                // 2 ms and 0.008.
                let (a, b) = (
                    step_response(t - 0.002, spec),
                    step_response(t + 0.002, spec),
                );
                let v = s.value();
                assert!(
                    v >= a.min(b) - 0.008 && v <= a.max(b) + 0.008,
                    "{spec:?} at {t}: {v} not within [{a}, {b}]"
                );
            }
            // Settled for good once the settle time has passed.
            let end = settle_time(spec, 0.001);
            for i in 0..200 {
                let x = step_response(end + i as f32 * 0.005, spec);
                assert!((x - 1.0).abs() <= 0.001, "{spec:?}: {x}");
            }
        }
        // Expressive spatial springs overshoot, effects springs never do.
        let peak = |spec| {
            (1..400)
                .map(|i| step_response(i as f32 * 0.005, spec))
                .fold(0.0, f32::max)
        };
        assert!(peak(motion::EXPRESSIVE_DEFAULT_SPATIAL) > 1.01);
        assert!(peak(motion::DEFAULT_EFFECTS) <= 1.0);
        assert_eq!(step_response(0.0, motion::DEFAULT_EFFECTS), 0.0);
    }

    #[test]
    fn a_widget_spring_ends_at_its_target() {
        for (spec, overshoots) in [
            (motion::DEFAULT_EFFECTS, false),
            (motion::FAST_EFFECTS, false),
            (motion::EXPRESSIVE_FAST_SPATIAL, true),
        ] {
            let mut f = Follow::released(1.0, 0.0);
            assert!(f.moving());
            let mut min: f32 = 1.0;
            for _ in 0..120 {
                f.step(1.0 / 60.0, spec);
                min = min.min(f.value);
            }
            assert!(!f.moving());
            assert_eq!((f.value, f.velocity), (0.0, 0.0));
            assert_eq!(min < -1e-3, overshoots, "{spec:?}: {min}");
        }
        let mut f = Follow::new(0.0);
        f.aim(true);
        assert_eq!(f.target, 1.0);
        f.aim(false);
        assert!(!f.moving());
    }

    #[test]
    fn effects_spring_never_overshoots() {
        let mut s = Spring::new(0.0, motion::FAST_EFFECTS);
        s.set_target(1.0);
        let (t, peak) = settle(s);
        assert!(peak <= 1.0001, "peak={peak}");
        assert!(t < 0.4, "settle time {t}");
    }
}
