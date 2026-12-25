//! AI effects (TuxRGB 4.2): describe an effect, TuxRGB makes it.
//!
//! Everything is local. The model is built into TuxRGB, compressed
//! (`assets/ai/effect-model.txai.z`, a few hundred kilobytes): switching
//! the feature on decompresses it next to the user data, switching it off
//! deletes that copy. No download, no web site, no connection needed.
//!
//! It runs only while an effect is being created: loaded from that file,
//! asked once, dropped. Since 4.3 what it gives is a composition: the
//! layers of TuxRGB's "Composition" effect (a base and its motion, up to
//! two patterns over it, their colours, speeds, quantities, sizes and
//! directions; see [`design`]). The engine draws it with its own code, at
//! about the cost of a built-in effect. The model was trained for this
//! alone, in French, English, German and Spanish, by `tools/ai-effects`
//! (data, training and export are there).

mod design;
mod model;

pub use design::Rng;
pub use model::Model;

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
    write_copy(&bytes)?;
    Ok(bytes.len() as u64)
}

fn write_copy(bytes: &[u8]) -> Result<()> {
    let path = &crate::paths::paths().ai_model;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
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

/// The built-in model. Its decompressed copy is checked on the way: a copy
/// that is not this model (damaged, missing, or left by an older TuxRGB:
/// the 4.2 model reads fine but has other outputs, and would make empty
/// compositions) is written again.
fn load() -> Result<Model> {
    let bytes = decompress()?;
    let model = Model::parse(&bytes)?;
    let path = &crate::paths::paths().ai_model;
    if std::fs::read(path).ok().as_deref() != Some(bytes.as_slice()) {
        tracing::info!("AI model copy missing, damaged or from an older TuxRGB: replaced");
        if let Err(e) = write_copy(&bytes) {
            tracing::warn!("AI model copy not written: {e:#}");
        }
    }
    Ok(model)
}

/// An effect made by the AI, kept in the configuration and shown in the
/// gallery like the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiEffect {
    pub id: u32,
    pub name: String,
    /// The description it was made from.
    pub prompt: String,
    /// The effect it plays (a composition; 4.2 effects play a built-in
    /// effect) and its settings, changed like any effect's.
    pub kind: EffectKind,
    pub params: EffectParams,
    /// The settings the AI gave ("Rétablir"). Not known for the effects
    /// of 4.2, which kept a recipe instead (ignored since).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<EffectParams>,
}

/// Makes an effect from `prompt` (`variant`: another take on the same
/// description, 0 = the most likely one). Loads the model, asks it, drops
/// it.
pub fn generate(prompt: &str, variant: u64) -> Result<(EffectKind, EffectParams)> {
    let model = load()?;
    let prediction = model.predict(prompt).context("empty description")?;
    let mut rng = Rng::new(variant);
    let params = design::composition(&model, &prediction, (variant != 0).then_some(&mut rng));
    Ok((EffectKind::Composition, params))
}

/// What an AI effect is made of, for its card and panel ("Vagues ·
/// Respiration + Étoiles"; the effect it builds on for those of 4.2), in
/// the interface's language.
pub fn summary(kind: EffectKind, params: &EffectParams) -> String {
    use crate::i18n::t;
    use tuxrgb_core::effects::compose::{Base, Pattern, base_of, pattern_of};
    if kind != EffectKind::Composition {
        return t(kind.name()).to_owned();
    }
    let mut parts = Vec::new();
    if base_of(params) != Base::None {
        let mut base = t(params.choice_label(kind, "base")).to_owned();
        if params.choice(kind, "motion") != 0 {
            base = format!("{base} · {}", t(params.choice_label(kind, "motion")));
        }
        parts.push(base);
    }
    for n in [1, 2] {
        if pattern_of(params, n) != Pattern::None {
            parts.push(t(params.choice_label(kind, &format!("pattern{n}"))).to_owned());
        }
    }
    parts.join(" + ")
}

/// Colours for the gallery card of an AI effect.
pub fn thumbnail(ai: &AiEffect) -> Vec<tuxrgb_core::Rgb> {
    use tuxrgb_core::{ParamKind, Rgb};
    if ai.kind == EffectKind::Composition {
        return tuxrgb_core::effects::compose::thumbnail(&ai.params);
    }
    let colours: Vec<Rgb> = ai
        .kind
        .params()
        .iter()
        .filter(|s| matches!(s.kind, ParamKind::Color))
        .map(|s| ai.params.color(ai.kind, s.key))
        .collect();
    if colours.len() >= 2 {
        colours
    } else {
        ai.kind.thumbnail().to_vec()
    }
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
    "ich möchte",
    "ich will",
    "ich hätte gern",
    "mach mir",
    "mach",
    "erstelle",
    "gib mir",
    "ein effekt mit",
    "so etwas wie",
    "quiero",
    "me gustaría",
    "hazme",
    "crea",
    "dame",
    "pon",
    "un efecto con",
    "un efecto de",
    "un efecto",
    "algo como",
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
        // The lower-case copy can differ in length from the text (a rare
        // letter whose lower case is longer or shorter): stop rather than
        // cut inside a character.
        let Some(rest) = s.get(f.len()..) else {
            break;
        };
        s = rest.trim_start_matches([' ', ':', ',']).to_owned();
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
pub fn surprise(seed: u64, lang: tuxrgb_core::i18n::Lang) -> String {
    use tuxrgb_core::i18n::Lang;
    const FR: &[&str] = &[
        "des étoiles dorées sur une vague bleu nuit qui respire",
        "rouge statique qui respire",
        "pluie cyan sur un plasma violet",
        "des flammes bleues avec des étincelles dorées",
        "aurore boréale avec quelques lucioles",
        "un dégradé rose et orange qui pulse avec des étoiles filantes",
        "des ondes turquoise et des bulles blanches",
        "une spirale arc-en-ciel rapide avec des éclairs",
        "voiles violets sur fond noir avec des paillettes",
        "un scanner rouge sur des vagues sombres",
        "des lucioles jaunes et de la pluie verte sur fond vert sombre",
        "un plasma rose et bleu lent qui change de couleur",
        "orage violet",
        "neige qui tombe doucement",
        "un feu de camp",
        "comète blanche de gauche à droite sur un ciel étoilé",
    ];
    const EN: &[&str] = &[
        "golden stars over a breathing navy wave",
        "static red that breathes",
        "cyan rain over purple plasma",
        "blue flames with golden sparks",
        "northern lights with a few fireflies",
        "a pulsing pink and orange gradient with shooting stars",
        "teal ripples and white bubbles",
        "a fast rainbow spiral with lightning",
        "purple veils on black with glitter",
        "a red scanner over dark waves",
        "yellow fireflies and green rain on a dark forest background",
        "slow pink and blue plasma cycling through colors",
        "purple thunderstorm",
        "snow falling gently",
        "a campfire",
        "a white comet from left to right over a starry sky",
    ];
    const DE: &[&str] = &[
        "goldene Sterne über einer atmenden dunkelblauen Welle",
        "statisches Rot, das atmet",
        "cyanfarbener Regen über lila Plasma",
        "blaue Flammen mit goldenen Funken",
        "Nordlicht mit ein paar Glühwürmchen",
        "ein pulsierender Farbverlauf in Pink und Orange mit Sternschnuppen",
        "türkise Kreise und weiße Blasen",
        "eine schnelle Regenbogenspirale mit Blitzen",
        "lila Schleier auf schwarzem Hintergrund mit Glitzer",
        "ein roter Scanner über dunklen Wellen",
        "gelbe Glühwürmchen und grüner Regen auf dunkelgrünem Hintergrund",
        "langsames Plasma in Pink und Blau mit Farbwechsel",
        "violettes Gewitter",
        "sanft fallender weißer Schnee",
        "ein Lagerfeuer",
        "ein weißer Komet von links nach rechts über einem Sternenhimmel",
    ];
    const ES: &[&str] = &[
        "estrellas doradas sobre una ola azul marino que respira",
        "rojo estático que respira",
        "lluvia cian sobre un plasma morado",
        "llamas azules con chispas doradas",
        "aurora boreal con unas pocas luciérnagas",
        "un degradado rosa y naranja que late con estrellas fugaces",
        "ondas turquesa y burbujas blancas",
        "una espiral arcoíris rápida con relámpagos",
        "velos morados sobre fondo negro con purpurina",
        "un escáner rojo sobre olas oscuras",
        "unas luciérnagas amarillas y una lluvia verde sobre fondo verde oscuro",
        "un plasma rosa y azul lento que cambia de color",
        "tormenta morada",
        "nieve que cae suavemente",
        "una fogata",
        "un cometa blanco de izquierda a derecha sobre un cielo estrellado",
    ];
    let list = match lang {
        Lang::Fr => FR,
        Lang::En => EN,
        Lang::De => DE,
        Lang::Es => ES,
    };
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
        assert_eq!(name_from("ich möchte goldene Sterne"), "Goldene Sterne");
        assert_eq!(name_from("quiero estrellas doradas"), "Estrellas doradas");
        assert_eq!(
            name_from("des étoiles dorées sur fond bleu nuit qui scintillent lentement"),
            "Des étoiles dorées sur fond bleu…"
        );
        assert_eq!(name_from("  "), "");
    }

    /// The built-in model computes what the training computed (the logits
    /// `train.py` saved for a few descriptions), and every description
    /// gives a composition with something in it.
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
            let params = design::composition(&model, &p, None);
            use tuxrgb_core::effects::compose::{Base, Pattern, base_of, pattern_of};
            assert!(
                base_of(&params) != Base::None || pattern_of(&params, 1) != Pattern::None,
                "{text}: an empty composition"
            );
        }
        assert!(model.predict("").is_none());
    }

    /// The AI effects of 4.2 (a recipe over a built-in effect) still load
    /// and play: the recipe is ignored, the effect and settings kept.
    #[test]
    fn effects_of_4_2_still_load() {
        let json = r##"{"id":3,"name":"Feu violet","prompt":"feu violet et rose",
            "recipe":{"kind":"fire","colors":[["purple","#8c28ff"],["pink","#ff3ca0"],
            ["blue","#143cff"],["night","#04061a"]],"speed":"normal","amount":"medium",
            "size":"medium","direction":"auto","rainbow":false},
            "kind":"Fire","params":{"Fire":{"system_palette":true}}}"##;
        let ai: AiEffect = serde_json::from_str(json).unwrap();
        assert_eq!(ai.kind, EffectKind::Fire);
        assert!(ai.original.is_none());
        assert!(thumbnail(&ai).len() >= 2);
        assert!(!serde_json::to_string(&ai).unwrap().contains("recipe"));
    }

    #[test]
    fn a_generation_is_fast() {
        let model = Model::parse(&decompress().unwrap()).unwrap();
        let t = std::time::Instant::now();
        for _ in 0..10 {
            model.predict("des étoiles dorées sur fond bleu nuit qui scintillent lentement");
        }
        // Release build: a few milliseconds each. Without optimisations, a
        // hundred times slower.
        let limit = if cfg!(debug_assertions) { 60 } else { 1 };
        assert!(t.elapsed() < std::time::Duration::from_secs(limit));
    }
}
