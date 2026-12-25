//! The settings of the effects: what each one offers, and what the user
//! chose.

use super::{EffectKind, compose};
use crate::color::{Palette, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Legacy per-effect saturation key (TuxRGB ≤ 1.3); the saturation is now
/// global (0–200 %) and the old value is migrated by the application.
pub const SATURATION_KEY: &str = "saturation";

/// Parameter key of the "Synchroniser avec le thème" switch.
pub const KDE_ACCENT_KEY: &str = "kde_accent";

/// Parameter key of the "Palette Système Harmonieuse" switch.
pub const SYSTEM_PALETTE_KEY: &str = "system_palette";

/// Parameter key of the palette harmony choice.
pub const HARMONY_KEY: &str = "harmony";

/// Keys of a palette of its own (TuxRGB 4.2, AI effects): primary,
/// secondary, tertiary and background colours. When all four are set, the
/// effect's "system palette" is this one instead of the desktop accent's.
pub const CUSTOM_PALETTE_KEYS: [&str; 4] = [
    "palette_primary",
    "palette_secondary",
    "palette_tertiary",
    "palette_background",
];

/// Parameter key of the "per device / whole setup" choice.
pub const SCOPE_KEY: &str = "scope";

pub const HARMONIES: &[&str] = &["Analogue", "Complémentaire", "Triadique"];

pub const SCOPES: &[&str] = &["Chaque appareil", "Tout le setup"];

/// Styles of the "Pochette" effect.
pub const COVER_STYLES: &[&str] = &["Fondu", "Vague", "Dominante"];

/// Parameter key of the "Pochette" switch that lets TuxRGB download a
/// cover a player only gives as a web address.
pub const COVER_ONLINE_KEY: &str = "online";

pub const AUDIO_MODES: &[&str] = &[
    "Spectre sur chaque appareil",
    "Spectre sur le setup",
    "Pulsation",
    "Onde centrale",
    "Flash sur les basses",
];

pub const SENSORS: &[&str] = &[
    "Automatique (par appareil)",
    "Température CPU",
    "Charge CPU",
    "Température GPU",
    "Charge GPU",
    "Mémoire utilisée",
];

/// Built-in GLSL shaders (see the shader renderer); "Personnalisé" loads
/// `~/.config/tuxrgb/shaders/custom.frag`.
pub const SHADER_PRESETS: &[&str] = &[
    "Néon liquide",
    "Tunnel",
    "Nébuleuse",
    "Vagues océan",
    "Personnalisé",
];

pub const DIRECTIONS: &[&str] = &[
    "Gauche → droite",
    "Droite → gauche",
    "Haut → bas",
    "Bas → haut",
    "Diagonale",
    "Depuis le centre",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamKind {
    Color,
    Range { min: f32, max: f32, step: f32 },
    Choice(&'static [&'static str]),
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamDefault {
    Color(Rgb),
    Number(f32),
    Choice(&'static str),
    Toggle(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: ParamKind,
    pub default: ParamDefault,
}

pub(super) const fn color(key: &'static str, label: &'static str, default: Rgb) -> ParamSpec {
    ParamSpec {
        key,
        label,
        kind: ParamKind::Color,
        default: ParamDefault::Color(default),
    }
}

pub(super) const fn range(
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

pub(super) const fn choice(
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

pub(super) const fn toggle(key: &'static str, label: &'static str, default: bool) -> ParamSpec {
    ParamSpec {
        key,
        label,
        kind: ParamKind::Toggle,
        default: ParamDefault::Toggle(default),
    }
}

const SPEED: ParamSpec = range("speed", "Vitesse", 0.05, 3.0, 0.05, 1.0);
const SCALE: ParamSpec = range("scale", "Largeur de vague", 0.2, 4.0, 0.1, 1.0);
const DIRECTION: ParamSpec = choice("direction", "Direction", DIRECTIONS, "Gauche → droite");
/// Static & Breathing: follow the desktop accent colour live.
const KDE_ACCENT: ParamSpec = toggle(KDE_ACCENT_KEY, "Synchroniser avec le thème", false);
/// Multi-colour effects: colours derived from the desktop accent.
const PALETTE: ParamSpec = toggle(SYSTEM_PALETTE_KEY, "Palette Système Harmonieuse", false);
const HARMONY: ParamSpec = choice(HARMONY_KEY, "Harmonie", HARMONIES, "Analogue");
const RAINBOW_TOGGLE: ParamSpec = toggle("rainbow", "Arc-en-ciel", false);
const SCOPE: ParamSpec = choice(SCOPE_KEY, "Portée", SCOPES, "Chaque appareil");

/// See [`EffectKind::params`].
pub(super) fn of(kind: EffectKind) -> &'static [ParamSpec] {
    match kind {
        EffectKind::Static => list![
            KDE_ACCENT,
            color("color", "Couleur", Rgb::new(124, 77, 255)),
        ],
        EffectKind::Breathing => list![
            KDE_ACCENT,
            PALETTE,
            HARMONY,
            color("color", "Couleur", Rgb::new(0, 180, 255)),
            range("speed", "Respirations par minute", 4.0, 60.0, 1.0, 14.0),
            range("floor", "Luminosité minimale", 0.0, 0.8, 0.05, 0.05),
        ],
        EffectKind::RainbowWave => list![SPEED, SCALE, DIRECTION],
        EffectKind::ColorCycle => list![PALETTE, HARMONY, SPEED],
        EffectKind::GradientWave => list![
            PALETTE,
            HARMONY,
            color("color_a", "Couleur A", Rgb::new(255, 0, 128)),
            color("color_b", "Couleur B", Rgb::new(0, 220, 255)),
            SPEED,
            SCALE,
            DIRECTION,
        ],
        EffectKind::Aurora => list![
            PALETTE,
            HARMONY,
            color("color_a", "Voile principal", Rgb::new(0, 255, 160)),
            color("color_b", "Voile secondaire", Rgb::new(120, 60, 255)),
            color("background", "Ciel", Rgb::new(4, 10, 30)),
            range("speed", "Vitesse", 0.05, 2.0, 0.05, 0.4),
        ],
        EffectKind::Starfield => list![
            PALETTE,
            HARMONY,
            color("background", "Fond", Rgb::new(4, 6, 24)),
            color("star", "Étoiles", Rgb::new(255, 244, 214)),
            range("density", "Densité", 0.05, 1.0, 0.05, 0.35),
            range("speed", "Scintillement", 0.1, 3.0, 0.1, 1.0),
            toggle("rainbow", "Étoiles multicolores", false),
        ],
        EffectKind::AudioVisualizer => list![
            choice("mode", "Style", AUDIO_MODES, "Spectre sur chaque appareil"),
            PALETTE,
            HARMONY,
            choice(
                "palette",
                "Couleurs",
                &["Arc-en-ciel", "Dégradé", "Couleur d'accent"],
                "Arc-en-ciel"
            ),
            color("color_a", "Couleur basse", Rgb::new(0, 255, 140)),
            color("color_b", "Couleur haute", Rgb::new(255, 40, 80)),
            range("sensitivity", "Sensibilité", 0.2, 3.0, 0.1, 1.0),
            color("background", "Fond au repos", Rgb::new(6, 4, 18)),
        ],
        EffectKind::ScreenSync => list![
            choice(
                "mode",
                "Correspondance",
                &[
                    "Position sur le canevas",
                    "Bords de l'écran",
                    "Couleur moyenne",
                ],
                "Position sur le canevas"
            ),
            range(
                "saturation",
                "Renfort des couleurs capturées",
                0.5,
                2.5,
                0.1,
                1.3,
            ),
            range("smoothing", "Lissage", 0.0, 0.95, 0.05, 0.5),
            range(
                "black_level",
                "Ignorer les zones sombres",
                0.0,
                0.3,
                0.01,
                0.04,
            ),
        ],
        EffectKind::Plasma => list![
            PALETTE,
            HARMONY,
            range("speed", "Vitesse", 0.05, 2.0, 0.05, 0.5),
            range("scale", "Taille des motifs", 0.3, 3.0, 0.1, 1.0),
        ],
        EffectKind::Fire => list![
            PALETTE,
            HARMONY,
            SCOPE,
            range("speed", "Vitesse", 0.2, 3.0, 0.1, 1.0),
            range("height", "Hauteur des flammes", 0.2, 1.5, 0.05, 0.8),
        ],
        EffectKind::Comet => list![
            PALETTE,
            HARMONY,
            color("color", "Couleur", Rgb::new(120, 220, 255)),
            RAINBOW_TOGGLE,
            color("background", "Fond", Rgb::new(2, 4, 14)),
            SPEED,
            range("tail", "Longueur de la traînée", 0.05, 1.0, 0.05, 0.35),
            DIRECTION,
        ],
        EffectKind::Scanner => list![
            PALETTE,
            HARMONY,
            color("color", "Couleur", Rgb::new(255, 20, 30)),
            color("background", "Fond", Rgb::new(12, 0, 2)),
            SPEED,
            range("width", "Largeur du faisceau", 0.03, 0.5, 0.01, 0.12),
            DIRECTION,
        ],
        EffectKind::Rain => list![
            PALETTE,
            HARMONY,
            color("color", "Gouttes", Rgb::new(60, 170, 255)),
            color("background", "Fond", Rgb::new(0, 3, 12)),
            SPEED,
            range("density", "Densité", 0.1, 1.0, 0.05, 0.5),
        ],
        EffectKind::Bubbles => list![
            PALETTE,
            HARMONY,
            RAINBOW_TOGGLE,
            color("color", "Couleur", Rgb::new(255, 80, 200)),
            color("background", "Fond", Rgb::new(4, 2, 14)),
            SPEED,
            range("count", "Nombre de bulles", 1.0, 10.0, 1.0, 4.0),
            range("width", "Épaisseur", 0.02, 0.3, 0.01, 0.08),
        ],
        EffectKind::Swirl => list![
            PALETTE,
            HARMONY,
            SPEED,
            range("twist", "Torsion", 0.0, 4.0, 0.1, 1.2),
        ],
        EffectKind::Lightning => list![
            PALETTE,
            HARMONY,
            color("color", "Éclairs", Rgb::new(210, 225, 255)),
            color("background", "Ciel", Rgb::new(4, 6, 26)),
            range("rate", "Fréquence", 0.1, 3.0, 0.1, 0.8),
        ],
        EffectKind::Shader => list![
            choice("shader", "Shader", SHADER_PRESETS, "Néon liquide"),
            SPEED,
            range("smoothing", "Lissage", 0.0, 0.9, 0.05, 0.2),
        ],
        EffectKind::HardwareMonitor => list![
            choice("sensor", "Capteur", SENSORS, "Automatique (par appareil)"),
            choice(
                "display",
                "Affichage",
                &["Couleur unie", "Jauge"],
                "Couleur unie"
            ),
            color("cold", "Froid / faible", Rgb::new(0, 200, 120)),
            color("warm", "Moyen", Rgb::new(255, 190, 0)),
            color("hot", "Chaud / élevé", Rgb::new(255, 30, 30)),
            range("temp_low", "Température basse (°C)", 20.0, 70.0, 1.0, 45.0),
            range(
                "temp_high",
                "Température haute (°C)",
                50.0,
                105.0,
                1.0,
                85.0,
            ),
        ],
        EffectKind::Composition => compose::PARAMS,
        EffectKind::CoverArt => list![
            choice("style", "Style", COVER_STYLES, "Fondu"),
            range("speed", "Vitesse", 0.1, 3.0, 0.05, 1.0),
            range("scale", "Taille des motifs", 0.4, 3.0, 0.1, 1.0),
            range("vivid", "Couleurs vives", 0.0, 1.0, 0.05, 0.6),
            range("fade", "Fondu entre deux pochettes (s)", 0.2, 6.0, 0.1, 1.5),
            DIRECTION,
            choice(SCOPE_KEY, "Portée", SCOPES, "Tout le setup"),
            toggle(COVER_ONLINE_KEY, "Télécharger les pochettes en ligne", true),
        ],
    }
}

/// A parameter value as stored in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Toggle(bool),
    Number(f32),
    Color(Rgb),
    Choice(String),
}

impl From<ParamDefault> for ParamValue {
    fn from(d: ParamDefault) -> Self {
        match d {
            ParamDefault::Color(c) => Self::Color(c),
            ParamDefault::Number(n) => Self::Number(n),
            ParamDefault::Choice(s) => Self::Choice(s.to_owned()),
            ParamDefault::Toggle(b) => Self::Toggle(b),
        }
    }
}

/// User values for every effect, keyed by effect then parameter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EffectParams(pub BTreeMap<EffectKind, BTreeMap<String, ParamValue>>);

impl EffectParams {
    pub(super) fn spec(kind: EffectKind, key: &str) -> Option<&'static ParamSpec> {
        kind.params().iter().find(|p| p.key == key)
    }

    fn get(&self, kind: EffectKind, key: &str) -> ParamValue {
        self.0
            .get(&kind)
            .and_then(|m| m.get(key))
            .cloned()
            .or_else(|| Self::spec(kind, key).map(|s| s.default.into()))
            .unwrap_or(ParamValue::Number(0.0))
    }

    pub fn set(&mut self, kind: EffectKind, key: &str, value: ParamValue) {
        self.0
            .entry(kind)
            .or_default()
            .insert(key.to_owned(), value);
    }

    pub fn reset(&mut self, kind: EffectKind) {
        self.0.remove(&kind);
    }

    pub fn value(&self, kind: EffectKind, key: &str) -> ParamValue {
        self.get(kind, key)
    }

    pub fn color(&self, kind: EffectKind, key: &str) -> Rgb {
        match self.get(kind, key) {
            ParamValue::Color(c) => c,
            ParamValue::Choice(s) => Rgb::from_hex(&s).unwrap_or(Rgb::WHITE),
            _ => Rgb::WHITE,
        }
    }

    pub fn number(&self, kind: EffectKind, key: &str) -> f32 {
        let v = match self.get(kind, key) {
            ParamValue::Number(n) => n,
            ParamValue::Toggle(b) => f32::from(u8::from(b)),
            _ => 0.0,
        };
        match Self::spec(kind, key).map(|s| s.kind) {
            Some(ParamKind::Range { min, max, .. }) => v.clamp(min, max),
            _ => v,
        }
    }

    /// The palette of its own of `kind` (see [`CUSTOM_PALETTE_KEYS`]).
    pub fn custom_palette(&self, kind: EffectKind) -> Option<Palette> {
        let m = self.0.get(&kind)?;
        let c = |key: &str| match m.get(key)? {
            ParamValue::Color(c) => Some(*c),
            _ => None,
        };
        Some(Palette {
            primary: c(CUSTOM_PALETTE_KEYS[0])?,
            secondary: c(CUSTOM_PALETTE_KEYS[1])?,
            tertiary: c(CUSTOM_PALETTE_KEYS[2])?,
            background: c(CUSTOM_PALETTE_KEYS[3])?,
        })
    }

    pub fn toggle(&self, kind: EffectKind, key: &str) -> bool {
        matches!(self.get(kind, key), ParamValue::Toggle(true))
    }

    /// Index of the selected choice (0 when unknown). Read for every frame:
    /// no copy of the text.
    pub fn choice(&self, kind: EffectKind, key: &str) -> usize {
        let Some(spec) = Self::spec(kind, key) else {
            return 0;
        };
        let ParamKind::Choice(options) = spec.kind else {
            return 0;
        };
        let selected = match self.0.get(&kind).and_then(|m| m.get(key)) {
            Some(ParamValue::Choice(s)) => s.as_str(),
            Some(_) => return 0,
            None => match spec.default {
                ParamDefault::Choice(s) => s,
                _ => return 0,
            },
        };
        options.iter().position(|o| *o == selected).unwrap_or(0)
    }

    pub fn choice_label(&self, kind: EffectKind, key: &str) -> &'static str {
        match Self::spec(kind, key).map(|s| s.kind) {
            Some(ParamKind::Choice(options)) => {
                options[self.choice(kind, key).min(options.len() - 1)]
            }
            _ => "",
        }
    }
}
