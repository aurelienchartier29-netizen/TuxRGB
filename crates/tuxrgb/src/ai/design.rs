//! From what the model says to a composition (TuxRGB 4.3).
//!
//! The model chooses the layers of TuxRGB's "Composition" effect: a base
//! (solid, gradient, waves, plasma, flames, veils, ripples, spiral) with its
//! colours, speed, size, direction and motion, the background, and up to
//! two patterns over it with their own colour, speed, quantity, size and
//! direction. The result is the settings of that effect: the engine draws
//! it with its own code, like any effect, and the person can change every
//! setting afterwards.

use super::model::{Model, Prediction};
use tuxrgb_core::effects::DIRECTIONS;
use tuxrgb_core::effects::compose::{BASES, MOTIONS, PATTERN_DIRECTIONS, PATTERNS};
use tuxrgb_core::{EffectKind, EffectParams, ParamValue, Rgb};

const KIND: EffectKind = EffectKind::Composition;

/// The model's classes, in the order of the effect's choices
/// ([`BASES`], [`MOTIONS`], [`PATTERNS`]).
const MODEL_BASES: [&str; 9] = [
    "none", "solid", "gradient", "wave", "plasma", "flames", "veils", "ripples", "spiral",
];
const MODEL_MOTIONS: [&str; 6] = ["none", "breathe", "pulse", "flicker", "strobe", "cycle"];
const MODEL_PATTERNS: [&str; 9] = [
    "none",
    "stars",
    "rain",
    "comet",
    "scanner",
    "fireflies",
    "bubbles",
    "lightning",
    "sparks",
];
const MODEL_DIRECTIONS: [&str; 6] = [
    "left_right",
    "right_left",
    "top_bottom",
    "bottom_top",
    "diagonal",
    "center",
];

/// Small deterministic generator (variants of a description).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15 | 1)
    }

    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The class of an output: the most likely one, or (`rng`) one drawn among
/// the likely ones (at least a quarter as likely as the best), so a
/// variant stays faithful to the description.
fn pick(logits: &[f32], rng: Option<&mut Rng>) -> usize {
    let best = logits
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(i, _)| i);
    let Some(rng) = rng else {
        return best;
    };
    let top = logits[best];
    let weights: Vec<f32> = logits
        .iter()
        .map(|l| {
            let p = (l - top).exp();
            if p >= 0.25 { p } else { 0.0 }
        })
        .collect();
    let total: f32 = weights.iter().sum();
    let mut r = rng.unit() * total;
    for (i, w) in weights.iter().enumerate() {
        if *w > 0.0 && r < *w {
            return i;
        }
        r -= w;
    }
    best
}

/// Reads the classes the model chose.
struct Reader<'a> {
    model: &'a Model,
    p: &'a Prediction,
    rng: Option<&'a mut Rng>,
}

impl Reader<'_> {
    fn class(&mut self, name: &str) -> String {
        let Some(i) = self.model.outputs.iter().position(|o| o.name == name) else {
            return String::new();
        };
        let k = pick(&self.p.logits[i], self.rng.as_deref_mut());
        self.model.outputs[i].classes[k].clone()
    }

    fn color(&mut self, name: &str) -> Rgb {
        let id = self.class(name);
        let c = self
            .model
            .colors
            .get(&id)
            .copied()
            .unwrap_or([255, 255, 255]);
        Rgb::new(c[0], c[1], c[2])
    }

    /// The most likely class that is not "none" (a description that names
    /// neither a base nor a pattern still gets a base).
    fn best_but_none(&self, name: &str) -> String {
        let Some(i) = self.model.outputs.iter().position(|o| o.name == name) else {
            return String::new();
        };
        let classes = &self.model.outputs[i].classes;
        self.p.logits[i]
            .iter()
            .enumerate()
            .filter(|(k, _)| classes[*k] != "none")
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(k, _)| classes[k].clone())
            .unwrap_or_default()
    }
}

fn level(word: &str, values: [f32; 5]) -> f32 {
    let i = ["very_slow", "slow", "normal", "fast", "very_fast"]
        .iter()
        .position(|w| *w == word)
        .unwrap_or(2);
    values[i]
}

fn size(word: &str) -> f32 {
    match word {
        "small" => 0.6,
        "large" => 1.8,
        _ => 1.0,
    }
}

fn amount(word: &str) -> f32 {
    match word {
        "low" => 0.15,
        "high" => 0.8,
        _ => 0.4,
    }
}

fn choice(list: &[&'static str], model_list: &[&str], class: &str) -> ParamValue {
    let i = model_list.iter().position(|c| *c == class).unwrap_or(0);
    ParamValue::Choice(list[i.min(list.len() - 1)].to_owned())
}

/// The settings of the composition the model describes (`rng`: a variant).
pub fn composition(model: &Model, p: &Prediction, rng: Option<&mut Rng>) -> EffectParams {
    let mut r = Reader { model, p, rng };
    let mut out = EffectParams::default();
    let mut set = |key: &str, v: ParamValue| out.set(KIND, key, v);

    let mut base = r.class("base");
    // The patterns there are, with the model output they come from.
    let mut patterns: Vec<(String, u8)> = [(r.class("o1"), 1), (r.class("o2"), 2)]
        .into_iter()
        .filter(|(p, _)| p != "none")
        .collect();
    // The same pattern twice is never what was asked (the model learnt
    // two different ones): the second goes.
    patterns.dedup_by(|a, b| a.0 == b.0);
    if base == "none" && patterns.is_empty() {
        base = r.best_but_none("base");
    }

    set("base", choice(BASES, &MODEL_BASES, &base));
    for (key, head) in [
        ("base_a", "base_c1"),
        ("base_b", "base_c2"),
        ("base_c", "base_c3"),
    ] {
        let c = r.color(head);
        set(key, ParamValue::Color(c));
    }
    set(
        "base_rainbow",
        ParamValue::Toggle(r.class("base_rainbow") == "yes"),
    );
    let speed = r.class("base_speed");
    set(
        "base_speed",
        ParamValue::Number(level(&speed, [0.3, 0.6, 1.0, 1.7, 2.6])),
    );
    set(
        "motion_speed",
        ParamValue::Number(level(&speed, [0.4, 0.7, 1.0, 1.6, 2.4])),
    );
    let scale = r.class("base_size");
    set("base_scale", ParamValue::Number(size(&scale)));
    let direction = r.class("base_dir");
    let d = MODEL_DIRECTIONS
        .iter()
        .position(|c| *c == direction)
        .unwrap_or(0);
    set(
        "base_direction",
        ParamValue::Choice(DIRECTIONS[d].to_owned()),
    );
    let motion = r.class("motion");
    set("motion", choice(MOTIONS, &MODEL_MOTIONS, &motion));
    // Under a base that covers everything the background never shows (the
    // model is not taught one there): a night blue if the base changes.
    let background = r.color("bg");
    let covers = matches!(
        base.as_str(),
        "solid" | "gradient" | "wave" | "plasma" | "spiral"
    );
    set(
        "background",
        ParamValue::Color(if covers {
            Rgb::new(4, 6, 26)
        } else {
            background
        }),
    );

    for n in ["pattern1", "pattern2"] {
        set(n, ParamValue::Choice(PATTERNS[0].to_owned()));
    }
    for (n, (pattern, from)) in patterns.iter().enumerate() {
        let n = n + 1;
        let key = |s: &str| format!("pattern{n}{s}");
        let head = |s: &str| format!("o{from}{s}");
        set(&key(""), choice(PATTERNS, &MODEL_PATTERNS, pattern));
        set(&key("_color"), ParamValue::Color(r.color(&head("_c"))));
        set(
            &key("_rainbow"),
            ParamValue::Toggle(r.class(&head("_rainbow")) == "yes"),
        );
        let speed = r.class(&head("_speed"));
        set(
            &key("_speed"),
            ParamValue::Number(level(&speed, [0.3, 0.6, 1.0, 1.7, 2.6])),
        );
        set(
            &key("_amount"),
            ParamValue::Number(amount(&r.class(&head("_amount")))),
        );
        set(
            &key("_size"),
            ParamValue::Number(size(&r.class(&head("_size")))),
        );
        let direction = r.class(&head("_dir"));
        let d = MODEL_DIRECTIONS
            .iter()
            .position(|c| *c == direction)
            .map_or(0, |d| d + 1);
        set(
            &key("_direction"),
            ParamValue::Choice(PATTERN_DIRECTIONS[d].to_owned()),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_classes_follow_the_effect_choices() {
        assert_eq!(MODEL_BASES.len(), BASES.len());
        assert_eq!(MODEL_MOTIONS.len(), MOTIONS.len());
        assert_eq!(MODEL_PATTERNS.len(), PATTERNS.len());
        assert_eq!(MODEL_DIRECTIONS.len(), DIRECTIONS.len());
        assert_eq!(PATTERN_DIRECTIONS.len(), DIRECTIONS.len() + 1);
    }

    #[test]
    fn variants_stay_among_the_likely_classes() {
        let logits = [0.0, 5.0, 4.5, -3.0];
        let mut rng = Rng::new(7);
        for _ in 0..200 {
            let k = pick(&logits, Some(&mut rng));
            assert!(k == 1 || k == 2, "{k}");
        }
        assert_eq!(pick(&logits, None), 1);
    }
}
