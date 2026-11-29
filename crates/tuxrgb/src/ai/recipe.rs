//! From what the model says to one of TuxRGB's own effects.
//!
//! The model only picks a *recipe*: an effect TuxRGB already has, its
//! colours, a speed, a quantity, a size and a direction. The effect then
//! runs like any other, with exactly its cost: an AI effect is never
//! heavier than the effect it builds on, and never runs anything but the
//! engine's own code.

use super::model::{Model, Prediction};
use serde::{Deserialize, Serialize};
use tuxrgb_core::effects::{CUSTOM_PALETTE_KEYS, DIRECTIONS, SYSTEM_PALETTE_KEY};
use tuxrgb_core::{EffectKind, EffectParams, ParamValue, Rgb};

/// The choices the model made, as names (so a recipe saved by one model
/// still reads with the next).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub kind: String,
    /// Main, second and third colour, background (names and values).
    pub colors: [(String, Rgb); 4],
    pub speed: String,
    pub amount: String,
    pub size: String,
    pub direction: String,
    pub rainbow: bool,
}

/// Small deterministic generator (variants of a recipe).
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

impl Recipe {
    /// The recipe the model gives (`rng`: a variant).
    pub fn from_prediction(model: &Model, p: &Prediction, mut rng: Option<&mut Rng>) -> Self {
        let mut class = |name: &str| -> String {
            let i = model.outputs.iter().position(|o| o.name == name);
            i.map(|i| {
                let k = pick(&p.logits[i], rng.as_deref_mut());
                model.outputs[i].classes[k].clone()
            })
            .unwrap_or_default()
        };
        let kind = class("kind");
        let mut color = |name: &str| {
            let id = class(name);
            let c = model.colors.get(&id).copied().unwrap_or([255, 255, 255]);
            (id, Rgb::new(c[0], c[1], c[2]))
        };
        let colors = [color("c1"), color("c2"), color("c3"), color("bg")];
        Self {
            kind,
            colors,
            speed: class("speed"),
            amount: class("amount"),
            size: class("size"),
            direction: class("direction"),
            rainbow: class("rainbow") == "yes",
        }
    }

    pub fn effect(&self) -> EffectKind {
        match self.kind.as_str() {
            "static" => EffectKind::Static,
            "breathing" => EffectKind::Breathing,
            "aurora" => EffectKind::Aurora,
            "plasma" => EffectKind::Plasma,
            "rainbow_wave" => EffectKind::RainbowWave,
            "color_cycle" => EffectKind::ColorCycle,
            "gradient_wave" => EffectKind::GradientWave,
            "starfield" => EffectKind::Starfield,
            "comet" => EffectKind::Comet,
            "scanner" => EffectKind::Scanner,
            "rain" => EffectKind::Rain,
            "bubbles" => EffectKind::Bubbles,
            "swirl" => EffectKind::Swirl,
            "fire" => EffectKind::Fire,
            "lightning" => EffectKind::Lightning,
            _ => EffectKind::GradientWave,
        }
    }

    fn level(&self, word: &str, levels: &[&str]) -> usize {
        levels
            .iter()
            .position(|l| *l == word)
            .unwrap_or(levels.len() / 2)
    }

    /// Speed, 0 (very slow) to 4 (very fast).
    fn speed(&self) -> usize {
        self.level(
            &self.speed,
            &["very_slow", "slow", "normal", "fast", "very_fast"],
        )
    }

    fn amount(&self) -> usize {
        self.level(&self.amount, &["low", "medium", "high"])
    }

    fn size(&self) -> usize {
        self.level(&self.size, &["small", "medium", "large"])
    }

    /// The effect and its settings.
    pub fn params(&self) -> (EffectKind, EffectParams) {
        let kind = self.effect();
        let mut p = EffectParams::default();
        let mut set = |key: &str, v: ParamValue| p.set(kind, key, v);
        let [c1, c2, c3, bg] = self.colors.clone().map(|(_, c)| c);
        let s = self.speed();
        let a = self.amount();
        let z = self.size();
        let num = |v: f32| ParamValue::Number(v);
        let color = ParamValue::Color;
        // The general "speed" slider (0.05–3) and wave width (0.2–4).
        const SPEED: [f32; 5] = [0.2, 0.5, 1.0, 1.8, 2.8];
        const SCALE: [f32; 3] = [0.5, 1.0, 2.2];
        let direction = match self.direction.as_str() {
            "left_right" => Some(0),
            "right_left" => Some(1),
            "top_bottom" => Some(2),
            "bottom_top" => Some(3),
            "diagonal" => Some(4),
            "center" => Some(5),
            _ => None,
        };
        let set_direction = |set: &mut dyn FnMut(&str, ParamValue)| {
            if let Some(d) = direction {
                set("direction", ParamValue::Choice(DIRECTIONS[d].to_owned()));
            }
        };
        // Effects coloured by a palette only: a palette of its own.
        let palette = |set: &mut dyn FnMut(&str, ParamValue)| {
            set(SYSTEM_PALETTE_KEY, ParamValue::Toggle(true));
            for (key, c) in CUSTOM_PALETTE_KEYS.iter().zip([c1, c2, c3, bg]) {
                set(key, ParamValue::Color(c));
            }
        };
        match kind {
            EffectKind::Static => set("color", color(c1)),
            EffectKind::Breathing => {
                set("color", color(c1));
                set("speed", num([5.0, 9.0, 14.0, 24.0, 40.0][s]));
                set("floor", num([0.0, 0.05, 0.3][2 - a]));
            }
            EffectKind::Aurora => {
                set("color_a", color(c1));
                set("color_b", color(c2));
                set("background", color(bg));
                set("speed", num([0.1, 0.25, 0.45, 0.9, 1.6][s]));
            }
            EffectKind::Plasma => {
                if !self.rainbow {
                    palette(&mut set);
                }
                set("speed", num([0.1, 0.3, 0.5, 1.0, 1.7][s]));
                set("scale", num([0.6, 1.0, 2.0][z]));
            }
            EffectKind::RainbowWave => {
                set("speed", num(SPEED[s]));
                set("scale", num(SCALE[z]));
                set_direction(&mut set);
            }
            EffectKind::ColorCycle => {
                if !self.rainbow {
                    palette(&mut set);
                }
                set("speed", num(SPEED[s]));
            }
            EffectKind::GradientWave => {
                set("color_a", color(c1));
                set("color_b", color(c2));
                set("speed", num(SPEED[s]));
                set("scale", num(SCALE[z]));
                set_direction(&mut set);
            }
            EffectKind::Starfield => {
                set("star", color(c1));
                set("background", color(bg));
                set("rainbow", ParamValue::Toggle(self.rainbow));
                set("density", num([0.15, 0.35, 0.7][a]));
                set("speed", num([0.2, 0.5, 1.0, 1.8, 2.8][s]));
            }
            EffectKind::Comet => {
                set("color", color(c1));
                set("background", color(bg));
                set("rainbow", ParamValue::Toggle(self.rainbow));
                set("speed", num(SPEED[s]));
                set("tail", num([0.15, 0.35, 0.7][a]));
                set_direction(&mut set);
            }
            EffectKind::Scanner => {
                set("color", color(c1));
                set("background", color(bg));
                set("speed", num(SPEED[s]));
                set("width", num([0.06, 0.12, 0.3][z]));
                set_direction(&mut set);
            }
            EffectKind::Rain => {
                set("color", color(c1));
                set("background", color(bg));
                set("speed", num(SPEED[s]));
                set("density", num([0.25, 0.5, 0.85][a]));
            }
            EffectKind::Bubbles => {
                set("color", color(c1));
                set("background", color(bg));
                set("rainbow", ParamValue::Toggle(self.rainbow));
                set("speed", num(SPEED[s]));
                set("count", num([2.0, 4.0, 8.0][a]));
                set("width", num([0.04, 0.08, 0.18][z]));
            }
            EffectKind::Swirl => {
                if !self.rainbow {
                    palette(&mut set);
                }
                set("speed", num(SPEED[s]));
                set("twist", num([0.5, 1.2, 2.5][z]));
            }
            EffectKind::Fire => {
                if !self.rainbow {
                    palette(&mut set);
                }
                set("speed", num([0.4, 0.7, 1.0, 1.7, 2.6][s]));
                set("height", num([0.5, 0.8, 1.2][z]));
            }
            EffectKind::Lightning => {
                set("color", color(c1));
                set("background", color(bg));
                set("rate", num([0.2, 0.5, 0.8, 1.6, 2.8][s.max(a + 1).min(4)]));
            }
            _ => {}
        }
        (kind, p)
    }

    /// Colours for the effect's card in the gallery.
    pub fn thumbnail(&self) -> Vec<Rgb> {
        let kind = self.effect();
        if self.rainbow || kind == EffectKind::RainbowWave {
            return kind.thumbnail().to_vec();
        }
        let [c1, c2, c3, bg] = self.colors.clone().map(|(_, c)| c);
        match kind {
            EffectKind::Static => vec![c1, c1],
            EffectKind::Breathing => vec![bg, c1, bg],
            EffectKind::Starfield | EffectKind::Rain | EffectKind::Lightning => vec![bg, c1, bg],
            EffectKind::Comet | EffectKind::Scanner | EffectKind::Bubbles => vec![bg, c1, c2],
            EffectKind::GradientWave => vec![c1, c2],
            EffectKind::Aurora => vec![bg, c1, c2],
            EffectKind::Fire => vec![c3, c1, bg],
            _ => vec![c1, c2, c3, c1],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(kind: &str) -> Recipe {
        let c = |n: &str, r, g, b| (n.to_owned(), Rgb::new(r, g, b));
        Recipe {
            kind: kind.into(),
            colors: [
                c("gold", 255, 170, 20),
                c("amber", 255, 130, 0),
                c("warm_white", 255, 190, 120),
                c("night", 4, 6, 26),
            ],
            speed: "slow".into(),
            amount: "high".into(),
            size: "large".into(),
            direction: "center".into(),
            rainbow: false,
        }
    }

    #[test]
    fn every_kind_gives_settings_within_range() {
        for kind in [
            "static",
            "breathing",
            "aurora",
            "plasma",
            "rainbow_wave",
            "color_cycle",
            "gradient_wave",
            "starfield",
            "comet",
            "scanner",
            "rain",
            "bubbles",
            "swirl",
            "fire",
            "lightning",
        ] {
            let r = recipe(kind);
            let (effect, params) = r.params();
            assert_ne!(format!("{effect:?}"), "", "{kind}");
            for spec in effect.params() {
                if let tuxrgb_core::ParamKind::Range { min, max, .. } = spec.kind
                    && let ParamValue::Number(v) = params.value(effect, spec.key)
                {
                    assert!(v >= min && v <= max, "{kind}.{} = {v}", spec.key);
                }
            }
            // Never one of the effects that need more than the engine.
            assert!(!matches!(
                effect,
                EffectKind::AudioVisualizer
                    | EffectKind::ScreenSync
                    | EffectKind::Shader
                    | EffectKind::HardwareMonitor
            ));
        }
    }

    #[test]
    fn stars_take_their_colours_and_palette_effects_their_palette() {
        let (k, p) = recipe("starfield").params();
        assert_eq!(k, EffectKind::Starfield);
        assert_eq!(p.color(k, "star"), Rgb::new(255, 170, 20));
        assert_eq!(p.color(k, "background"), Rgb::new(4, 6, 26));
        assert_eq!(p.number(k, "density"), 0.7);
        let (k, p) = recipe("fire").params();
        let pal = k.system_palette(&p, Rgb::new(0, 0, 255));
        assert_eq!(pal.primary, Rgb::new(255, 170, 20));
        assert!(k.uses_system_palette(&p));
        // A rainbow plasma keeps the spectrum.
        let mut r = recipe("plasma");
        r.rainbow = true;
        let (k, p) = r.params();
        assert!(!k.uses_system_palette(&p));
        let (k, p) = recipe("comet").params();
        assert_eq!(p.choice(k, "direction"), 5);
    }

    #[test]
    fn variants_stay_among_the_likely_classes() {
        let logits = [0.0, 5.0, 4.0, -3.0];
        assert_eq!(pick(&logits, None), 1);
        let mut rng = Rng::new(7);
        for _ in 0..200 {
            let i = pick(&logits, Some(&mut rng));
            assert!(i == 1 || i == 2, "{i}");
        }
    }
}
