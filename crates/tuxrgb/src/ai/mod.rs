//! AI effects (TuxRGB 4.2): describe an effect, TuxRGB makes it.
//!
//! Everything is local. The model is built into TuxRGB, compressed
//! (`assets/ai/effect-model.txai.z`, a few hundred kilobytes): switching
//! the feature on decompresses it next to the user data, switching it off
//! deletes that copy. No download, no web site, no connection needed.
//!
//! It runs only while an effect is being created: loaded from that file,
//! asked once, dropped. What it gives is a [`Recipe`] over one of TuxRGB's
//! own effects, so an AI effect then costs exactly what that effect costs.
//! The model was trained for this alone, in French and English, by
//! `tools/ai-effects` (data, training and export are there).

mod model;
mod recipe;

pub use model::Model;
pub use recipe::{Recipe, Rng};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use tuxrgb_core::{EffectKind, EffectParams};

/// The model, as built into TuxRGB (zlib).
const COMPRESSED: &[u8] = include_bytes!("../../assets/ai/effect-model.txai.z");

/// Size of the built-in model once decompressed, in bytes (worked out
/// once).
pub fn model_size() -> u64 {
    static SIZE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| decompress().map_or(0, |b| b.len() as u64))
}

/// Size of the compressed copy built into TuxRGB, in bytes.
pub fn compressed_size() -> u64 {
    COMPRESSED.len() as u64
}

fn decompress() -> Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(COMPRESSED)
        .read_to_end(&mut out)
        .context("decompressing the AI effect model")?;
    Ok(out)
}

/// The model is switched on (decompressed).
pub fn installed() -> bool {
    crate::paths::paths().ai_model.is_file()
}

/// Switches the feature on: the built-in model, decompressed and checked.
pub fn install() -> Result<u64> {
    let bytes = decompress()?;
    Model::parse(&bytes)?;
    let path = &crate::paths::paths().ai_model;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(bytes.len() as u64)
}

/// Switches the feature off: the decompressed copy is deleted (the effects
/// already made stay, they no longer need the model).
pub fn uninstall() -> Result<()> {
    let path = &crate::paths::paths().ai_model;
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::remove_dir(dir);
            }
            Ok(())
        }
    }
}

/// The model, read from its decompressed copy (decompressed again if it
/// was damaged).
fn load() -> Result<Model> {
    let path = &crate::paths::paths().ai_model;
    match std::fs::read(path)
        .map_err(anyhow::Error::from)
        .and_then(|b| Model::parse(&b))
    {
        Ok(m) => Ok(m),
        Err(e) => {
            tracing::warn!("AI model unreadable ({e:#}), decompressed again");
            install()?;
            Model::parse(&std::fs::read(path)?)
        }
    }
}

/// An effect made by the AI, kept in the configuration and shown in the
/// gallery like the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiEffect {
    pub id: u32,
    pub name: String,
    /// The description it was made from.
    pub prompt: String,
    pub recipe: Recipe,
    /// The effect it plays and its settings (changed like any effect's).
    pub kind: EffectKind,
    pub params: EffectParams,
}

/// Makes an effect from `prompt` (`variant`: another take on the same
/// description, 0 = the most likely one). Loads the model, asks it, drops
/// it.
pub fn generate(prompt: &str, variant: u64) -> Result<(Recipe, EffectKind, EffectParams)> {
    let model = load()?;
    let prediction = model.predict(prompt).context("empty description")?;
    let mut rng = Rng::new(variant);
    let recipe = Recipe::from_prediction(&model, &prediction, (variant != 0).then_some(&mut rng));
    let (kind, params) = recipe.params();
    Ok((recipe, kind, params))
}

/// Words that ask rather than describe, left out of an effect's name.
const FILLERS: &[&str] = &[
    "je veux",
    "je voudrais",
    "j'aimerais",
    "fais-moi",
    "fais moi",
    "crée",
    "cree",
    "mets-moi",
    "mets moi",
    "donne-moi",
    "donne moi",
    "un effet",
    "une ambiance",
    "ambiance",
    "effet",
    "i want",
    "i'd like",
    "make me",
    "create",
    "give me",
    "an effect with",
    "an effect",
    "a vibe of",
    "something like",
];

/// A short name for an effect, from its description: the request words
/// dropped, a capital letter, at most 32 characters (cut between words).
pub fn name_from(prompt: &str) -> String {
    let mut s = prompt
        .trim()
        .trim_end_matches(['!', '.', '?'])
        .trim()
        .to_owned();
    loop {
        let lower = s.to_lowercase();
        let Some(f) = FILLERS
            .iter()
            .find(|f| lower.starts_with(*f) && lower[f.len()..].starts_with([' ', ':', ',']))
        else {
            break;
        };
        s = s[f.len()..].trim_start_matches([' ', ':', ',']).to_owned();
    }
    if s.chars().count() > 32 {
        let mut cut = String::new();
        for w in s.split_whitespace() {
            if cut.chars().count() + w.chars().count() + 1 > 32 {
                break;
            }
            if !cut.is_empty() {
                cut.push(' ');
            }
            cut.push_str(w);
        }
        s = if cut.is_empty() {
            s.chars().take(32).collect()
        } else {
            cut + "…"
        };
    }
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Ideas for "Surprise me", in the interface's language.
pub fn surprise(seed: u64, english: bool) -> String {
    const FR: &[&str] = &[
        "des étoiles dorées sur fond bleu nuit qui scintillent lentement",
        "un feu violet et rose",
        "aurore boréale verte et turquoise très lente",
        "pluie cyan style matrix",
        "coucher de soleil doux",
        "cyberpunk rapide en magenta et cyan",
        "océan calme",
        "lucioles dans la forêt",
        "orage violet",
        "bulles roses sur fond violet sombre",
        "comète blanche de gauche à droite",
        "lave qui coule lentement",
        "ambiance zen lavande",
        "laser rouge façon k2000",
        "tourbillon arc-en-ciel rapide",
        "neige qui tombe doucement",
    ];
    const EN: &[&str] = &[
        "golden stars twinkling slowly on a navy sky",
        "purple and pink fire",
        "very slow green and teal northern lights",
        "cyan matrix rain",
        "soft sunset",
        "fast magenta and cyan cyberpunk",
        "calm ocean",
        "fireflies in the forest",
        "purple thunderstorm",
        "pink bubbles on a dark violet background",
        "white comet from left to right",
        "slowly flowing lava",
        "zen lavender vibe",
        "red knight rider laser",
        "fast rainbow swirl",
        "gently falling snow",
    ];
    let list = if english { EN } else { FR };
    list[(seed as usize) % list.len()].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_drop_the_request_words() {
        assert_eq!(
            name_from("fais-moi un effet coucher de soleil !"),
            "Coucher de soleil"
        );
        assert_eq!(name_from("make me golden stars"), "Golden stars");
        assert_eq!(
            name_from("des étoiles dorées sur fond bleu nuit qui scintillent lentement"),
            "Des étoiles dorées sur fond bleu…"
        );
        assert_eq!(name_from("  "), "");
    }

    /// The built-in model computes what the training computed (the logits
    /// `train.py` saved for a few descriptions), and every description
    /// gives a playable recipe.
    #[test]
    fn built_in_model_matches_the_training() {
        let model = Model::parse(&decompress().unwrap()).unwrap();
        let parity: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../../tools/ai-effects/parity.json")).unwrap();
        assert!(!parity.is_empty());
        for case in &parity {
            let text = case["text"].as_str().unwrap();
            let p = model.predict(text).unwrap();
            for (i, o) in model.outputs.iter().enumerate() {
                let want: Vec<f32> = case["logits"][&o.name]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap() as f32)
                    .collect();
                assert_eq!(want.len(), p.logits[i].len());
                for (a, b) in p.logits[i].iter().zip(&want) {
                    assert!((a - b).abs() < 2e-3, "{text} / {}: {a} vs {b}", o.name);
                }
            }
            let r = Recipe::from_prediction(&model, &p, None);
            let (kind, _) = r.params();
            assert!(kind.params().iter().all(|s| !s.key.is_empty()));
        }
        assert!(model.predict("").is_none());
    }

    #[test]
    fn a_generation_is_fast() {
        let model = Model::parse(&decompress().unwrap()).unwrap();
        let t = std::time::Instant::now();
        for _ in 0..10 {
            model.predict("des étoiles dorées sur fond bleu nuit qui scintillent lentement");
        }
        // Release build: a few milliseconds each (debug is much slower).
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
    }
}
