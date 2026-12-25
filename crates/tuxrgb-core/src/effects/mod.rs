//! Lighting effects.
//!
//! Every effect is described declaratively ([`EffectKind::params`]) so the GUI
//! can build its settings panel automatically, and rendered by a pure
//! function of time, parameters and LED positions ([`render`]).

/// A constant list (its items are made by functions).
macro_rules! list {
    ($($item:expr),* $(,)?) => {
        const { &[$($item),*] }
    };
}

pub mod compose;
mod params;
mod render;

pub use params::*;
pub use render::{EffectState, FrameContext, render};

use crate::color::{Harmony, Palette, Rgb};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EffectKind {
    Static,
    Breathing,
    RainbowWave,
    ColorCycle,
    GradientWave,
    Aurora,
    Starfield,
    AudioVisualizer,
    ScreenSync,
    // TuxRGB 2.0 – native versions of the OpenRGB Effects / Hardware Sync
    // plugin effects.
    Plasma,
    Fire,
    Comet,
    Scanner,
    Rain,
    Bubbles,
    Swirl,
    Lightning,
    Shader,
    HardwareMonitor,
    /// TuxRGB 4.3: layers put together by the AI (see [`compose`]). Not in
    /// [`EffectKind::ALL`]: it is reached through an AI effect.
    Composition,
    /// TuxRGB 4.7: the colours of the cover art of the music or video
    /// playing, in an animated blend (see [`crate::cover`]).
    CoverArt,
}

/// What an effect needs from the engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Requirements {
    /// Must be re-rendered every frame.
    pub animated: bool,
    pub audio: bool,
    pub screen: bool,
    /// CPU / GPU / RAM sensors (Hardware Sync).
    pub hardware: bool,
    /// GPU-rendered GLSL shader frame.
    pub shader: bool,
    /// Cover art of what is playing (MPRIS players, Windows media
    /// sessions).
    pub media: bool,
}

impl Requirements {
    /// Everything `other` needs too.
    pub fn merge(&mut self, other: Requirements) {
        self.animated |= other.animated;
        self.audio |= other.audio;
        self.screen |= other.screen;
        self.hardware |= other.hardware;
        self.shader |= other.shader;
        self.media |= other.media;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Ambient,
    Animated,
    Reactive,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ambient => "Ambiance",
            Self::Animated => "Animés",
            Self::Reactive => "Réactifs",
        }
    }
}

const ANIMATED: Requirements = Requirements {
    animated: true,
    audio: false,
    screen: false,
    hardware: false,
    shader: false,
    media: false,
};

impl EffectKind {
    pub const ALL: [EffectKind; 20] = [
        EffectKind::Static,
        EffectKind::Breathing,
        EffectKind::Aurora,
        EffectKind::Plasma,
        EffectKind::RainbowWave,
        EffectKind::ColorCycle,
        EffectKind::GradientWave,
        EffectKind::Starfield,
        EffectKind::Comet,
        EffectKind::Scanner,
        EffectKind::Rain,
        EffectKind::Bubbles,
        EffectKind::Swirl,
        EffectKind::Fire,
        EffectKind::Lightning,
        EffectKind::Shader,
        EffectKind::AudioVisualizer,
        EffectKind::CoverArt,
        EffectKind::ScreenSync,
        EffectKind::HardwareMonitor,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Static => "Statique",
            Self::Breathing => "Respiration",
            Self::RainbowWave => "Vague arc-en-ciel",
            Self::ColorCycle => "Cycle de couleurs",
            Self::GradientWave => "Vague dégradée",
            Self::Aurora => "Aurore",
            Self::Starfield => "Ciel étoilé",
            Self::AudioVisualizer => "Visualiseur audio",
            Self::ScreenSync => "Synchro écran",
            Self::Plasma => "Plasma",
            Self::Fire => "Feu",
            Self::Comet => "Comète",
            Self::Scanner => "Scanner",
            Self::Rain => "Pluie",
            Self::Bubbles => "Bulles",
            Self::Swirl => "Tourbillon",
            Self::Lightning => "Orage",
            Self::Shader => "Shader GLSL",
            Self::HardwareMonitor => "Moniteur matériel",
            Self::Composition => "Composition",
            Self::CoverArt => "Pochette",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Static => "Une couleur unie sur tout le setup.",
            Self::Breathing => "La couleur s'allume et s'éteint en douceur.",
            Self::RainbowWave => "Un arc-en-ciel qui traverse physiquement votre setup.",
            Self::ColorCycle => "Tout le setup parcourt le spectre à l'unisson.",
            Self::GradientWave => "Des couleurs qui ondulent les unes vers les autres.",
            Self::Aurora => "Des voiles lumineux lents, façon aurore boréale.",
            Self::Starfield => "Des étoiles qui scintillent sur un fond nocturne.",
            #[cfg(not(windows))]
            Self::AudioVisualizer => "Réagit à la musique jouée par le PC (PipeWire).",
            #[cfg(windows)]
            Self::AudioVisualizer => "Réagit à la musique jouée par le PC (WASAPI).",
            Self::ScreenSync => "Chaque LED reprend la zone de l'écran qu'elle occupe.",
            Self::Plasma => "Un champ de couleurs liquide qui ondule lentement.",
            Self::Fire => "Des flammes qui montent depuis le bas de chaque appareil.",
            Self::Comet => "Une comète et sa traînée traversent le setup.",
            Self::Scanner => "Un faisceau qui balaie le setup d'un bord à l'autre.",
            Self::Rain => "Des gouttes qui tombent à travers tout le setup.",
            Self::Bubbles => "Des ondes circulaires qui éclosent un peu partout.",
            Self::Swirl => "Les couleurs tournent autour du centre du setup.",
            Self::Lightning => "Des éclairs aléatoires sur un ciel d'orage.",
            Self::Shader => "Un shader GLSL rendu par la carte graphique.",
            Self::HardwareMonitor => "La température et la charge du PC en couleurs.",
            Self::Composition => "Une base, son animation et des motifs assemblés par l'IA.",
            Self::CoverArt => {
                "Les couleurs de la pochette de la musique ou de la vidéo en cours, en fondu animé."
            }
        }
    }

    pub fn category(self) -> Category {
        match self {
            Self::Static | Self::Breathing | Self::Aurora | Self::Plasma => Category::Ambient,
            Self::AudioVisualizer | Self::ScreenSync | Self::HardwareMonitor | Self::CoverArt => {
                Category::Reactive
            }
            _ => Category::Animated,
        }
    }

    pub fn requirements(self) -> Requirements {
        match self {
            Self::Static => Requirements::default(),
            Self::AudioVisualizer => Requirements {
                audio: true,
                ..ANIMATED
            },
            Self::ScreenSync => Requirements {
                screen: true,
                ..ANIMATED
            },
            Self::HardwareMonitor => Requirements {
                hardware: true,
                ..ANIMATED
            },
            Self::Shader => Requirements {
                shader: true,
                ..ANIMATED
            },
            Self::CoverArt => Requirements {
                media: true,
                ..ANIMATED
            },
            _ => ANIMATED,
        }
    }

    /// [`EffectKind::requirements`] for these settings: a composition that
    /// does not move (a solid colour or the background alone, no motion,
    /// no pattern) is drawn once, like Static.
    pub fn requirements_with(self, params: &EffectParams) -> Requirements {
        match self {
            Self::Composition if !compose::moves(params) => Requirements::default(),
            _ => self.requirements(),
        }
    }

    /// The setting that is the speed of the whole animation: its position is
    /// `time × speed`.
    fn speed_key(self) -> Option<&'static str> {
        match self {
            Self::Breathing
            | Self::RainbowWave
            | Self::ColorCycle
            | Self::GradientWave
            | Self::Aurora
            | Self::Starfield
            | Self::Plasma
            | Self::Fire
            | Self::Comet
            | Self::Scanner
            | Self::Rain
            | Self::Bubbles
            | Self::Swirl
            | Self::CoverArt => Some("speed"),
            Self::Lightning => Some("rate"),
            // Still, driven by an input, with a clock of its own (Shader) or
            // with several speeds (Composition).
            Self::Static
            | Self::AudioVisualizer
            | Self::ScreenSync
            | Self::HardwareMonitor
            | Self::Shader
            | Self::Composition => None,
        }
    }

    /// How fast these settings play the animation, compared with the
    /// effect's default speed (`1`).
    pub fn pace(self, params: &EffectParams) -> f32 {
        let Some(key) = self.speed_key() else {
            return 1.0;
        };
        match EffectParams::spec(self, key).map(|s| s.default) {
            Some(ParamDefault::Number(d)) if d > 0.0 => (params.number(self, key) / d).max(1e-3),
            _ => 1.0,
        }
    }

    /// Representative colours for the effect thumbnail in the gallery.
    pub fn thumbnail(self) -> &'static [Rgb] {
        const RAINBOW: &[Rgb] = &[
            Rgb::new(255, 59, 48),
            Rgb::new(255, 204, 0),
            Rgb::new(52, 199, 89),
            Rgb::new(0, 199, 190),
            Rgb::new(10, 132, 255),
            Rgb::new(191, 90, 242),
        ];
        match self {
            Self::Static => list![Rgb::new(124, 77, 255), Rgb::new(124, 77, 255)],
            Self::Breathing => list![
                Rgb::new(20, 12, 40),
                Rgb::new(0, 180, 255),
                Rgb::new(20, 12, 40),
            ],
            Self::RainbowWave | Self::ColorCycle => RAINBOW,
            Self::GradientWave => list![Rgb::new(255, 0, 128), Rgb::new(0, 220, 255)],
            Self::Aurora => list![
                Rgb::new(10, 30, 60),
                Rgb::new(0, 255, 160),
                Rgb::new(120, 60, 255),
            ],
            Self::Starfield => list![
                Rgb::new(5, 8, 30),
                Rgb::new(255, 255, 220),
                Rgb::new(5, 8, 30),
            ],
            Self::AudioVisualizer => list![
                Rgb::new(0, 255, 140),
                Rgb::new(255, 220, 0),
                Rgb::new(255, 40, 80),
            ],
            Self::ScreenSync => list![
                Rgb::new(255, 120, 0),
                Rgb::new(40, 90, 255),
                Rgb::new(20, 200, 120),
            ],
            Self::Plasma => list![
                Rgb::new(255, 0, 170),
                Rgb::new(90, 40, 255),
                Rgb::new(0, 220, 255),
                Rgb::new(255, 0, 170),
            ],
            Self::Fire => list![
                Rgb::new(255, 230, 120),
                Rgb::new(255, 110, 0),
                Rgb::new(180, 20, 0),
                Rgb::new(30, 0, 0),
            ],
            Self::Comet => list![
                Rgb::new(4, 6, 20),
                Rgb::new(0, 90, 160),
                Rgb::new(160, 240, 255),
            ],
            Self::Scanner => list![
                Rgb::new(20, 0, 0),
                Rgb::new(255, 20, 30),
                Rgb::new(20, 0, 0),
            ],
            Self::Rain => list![
                Rgb::new(10, 40, 90),
                Rgb::new(0, 4, 16),
                Rgb::new(60, 170, 255),
            ],
            Self::Bubbles => list![
                Rgb::new(255, 80, 200),
                Rgb::new(10, 10, 30),
                Rgb::new(0, 220, 200),
            ],
            Self::Swirl => list![
                Rgb::new(255, 59, 48),
                Rgb::new(10, 132, 255),
                Rgb::new(52, 199, 89),
                Rgb::new(255, 204, 0),
            ],
            Self::Lightning => list![
                Rgb::new(8, 10, 40),
                Rgb::new(220, 230, 255),
                Rgb::new(8, 10, 40),
            ],
            Self::Shader => list![
                Rgb::new(0, 255, 200),
                Rgb::new(255, 0, 120),
                Rgb::new(255, 200, 0),
            ],
            Self::HardwareMonitor => list![
                Rgb::new(0, 200, 120),
                Rgb::new(255, 190, 0),
                Rgb::new(255, 40, 40),
            ],
            Self::Composition => list![
                Rgb::new(20, 60, 255),
                Rgb::new(140, 40, 255),
                Rgb::new(255, 190, 120),
            ],
            Self::CoverArt => list![
                Rgb::new(255, 96, 64),
                Rgb::new(255, 180, 70),
                Rgb::new(150, 50, 200),
                Rgb::new(40, 110, 255),
            ],
        }
    }

    /// The settings of the effect, in the order its page shows them.
    pub fn params(self) -> &'static [ParamSpec] {
        params::of(self)
    }

    /// A heading the Effects page shows before this setting (the layers of
    /// a composition).
    pub fn section(self, key: &str) -> Option<&'static str> {
        match self {
            Self::Composition => compose::section(key),
            _ => None,
        }
    }

    /// The setting matters with these values: a composition hides the
    /// settings of the layers it does not have.
    pub fn shown(self, params: &EffectParams, key: &str) -> bool {
        match self {
            Self::Composition => compose::shown(params, key),
            // Pochette: the direction is the wave's, one colour for the
            // whole setup has no size nor scope.
            Self::CoverArt => match (params.choice(self, "style"), key) {
                (1, _) => true,
                (_, "direction") => false,
                (2, "scale" | SCOPE_KEY) => false,
                _ => true,
            },
            _ => true,
        }
    }

    /// The effect can follow the desktop accent colour (single colour).
    pub fn supports_kde_accent(self) -> bool {
        matches!(self, Self::Static | Self::Breathing)
    }

    /// The effect can use the "Palette Système Harmonieuse".
    pub fn supports_system_palette(self) -> bool {
        self.params().iter().any(|p| p.key == SYSTEM_PALETTE_KEY)
    }

    /// The palette is enabled for this effect.
    pub fn uses_system_palette(self, params: &EffectParams) -> bool {
        self.supports_system_palette() && params.toggle(self, SYSTEM_PALETTE_KEY)
    }

    /// Parameters replaced by the desktop colours while the system palette
    /// (or the accent synchronisation) is enabled: the GUI shows them as
    /// "provided by the system" instead of a picker.
    pub fn overridden(self, params: &EffectParams, key: &str) -> bool {
        let palette = self.uses_system_palette(params);
        let accent = self.supports_kde_accent() && params.toggle(self, KDE_ACCENT_KEY);
        match key {
            "color" if self.supports_kde_accent() => accent || palette,
            "color" | "color_a" | "color_b" | "background" | "star" => palette,
            "rainbow" => palette,
            "palette" => palette,
            HARMONY_KEY => !palette,
            _ => false,
        }
    }

    /// The system palette of this effect, from the desktop accent, or the
    /// palette of its own an AI effect carries (see [`CUSTOM_PALETTE_KEYS`]).
    pub fn system_palette(self, params: &EffectParams, accent: Rgb) -> Palette {
        if let Some(p) = params.custom_palette(self) {
            return p;
        }
        let harmony = match params.choice(self, HARMONY_KEY) {
            1 => Harmony::Complementary,
            2 => Harmony::Triadic,
            _ => Harmony::Analogous,
        };
        Palette::from_accent(accent, harmony)
    }

    /// Colour of Static / Breathing: the chosen colour or the desktop
    /// accent. Saturation and brightness are applied later, globally, by
    /// the engine.
    pub fn main_color(self, params: &EffectParams, accent: Rgb) -> Rgb {
        if self.supports_kde_accent() && params.toggle(self, KDE_ACCENT_KEY) {
            accent
        } else {
            params.color(self, "color")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_returned() {
        let p = EffectParams::default();
        assert_eq!(p.color(EffectKind::Static, "color"), Rgb::new(124, 77, 255));
        assert_eq!(p.number(EffectKind::Breathing, "speed"), 14.0);
        assert_eq!(p.choice(EffectKind::RainbowWave, "direction"), 0);
    }

    #[test]
    fn values_roundtrip_through_toml() {
        let mut p = EffectParams::default();
        p.set(
            EffectKind::Static,
            "color",
            ParamValue::Color(Rgb::new(1, 2, 3)),
        );
        p.set(EffectKind::RainbowWave, "speed", ParamValue::Number(2.5));
        p.set(
            EffectKind::RainbowWave,
            "direction",
            ParamValue::Choice("Diagonale".into()),
        );
        p.set(EffectKind::Starfield, "rainbow", ParamValue::Toggle(true));

        #[derive(Serialize, Deserialize)]
        struct Wrapper {
            params: EffectParams,
        }
        let s = toml::to_string(&Wrapper { params: p.clone() }).unwrap();
        let back: Wrapper = toml::from_str(&s).unwrap();
        assert_eq!(back.params, p);
        assert_eq!(back.params.choice(EffectKind::RainbowWave, "direction"), 4);
    }

    #[test]
    fn a_palette_of_its_own_replaces_the_accent() {
        let mut p = EffectParams::default();
        p.set(
            EffectKind::Plasma,
            SYSTEM_PALETTE_KEY,
            ParamValue::Toggle(true),
        );
        let accent = Rgb::new(61, 174, 233);
        let from_accent = EffectKind::Plasma.system_palette(&p, accent);
        let own = [
            Rgb::new(255, 0, 0),
            Rgb::new(0, 255, 0),
            Rgb::new(0, 0, 255),
            Rgb::new(1, 2, 3),
        ];
        // Three of four: still the accent's.
        for (k, c) in CUSTOM_PALETTE_KEYS.iter().zip(own).take(3) {
            p.set(EffectKind::Plasma, k, ParamValue::Color(c));
        }
        assert_eq!(EffectKind::Plasma.system_palette(&p, accent), from_accent);
        p.set(
            EffectKind::Plasma,
            CUSTOM_PALETTE_KEYS[3],
            ParamValue::Color(own[3]),
        );
        let pal = EffectKind::Plasma.system_palette(&p, accent);
        assert_eq!(
            [pal.primary, pal.secondary, pal.tertiary, pal.background],
            own
        );
        // Another effect keeps the accent's.
        assert!(p.custom_palette(EffectKind::Swirl).is_none());
    }

    #[test]
    fn every_effect_has_valid_defaults() {
        for kind in EffectKind::ALL {
            for spec in kind.params() {
                if let (ParamKind::Choice(opts), ParamDefault::Choice(d)) =
                    (spec.kind, spec.default)
                {
                    assert!(opts.contains(&d), "{kind:?}.{}", spec.key);
                }
            }
        }
    }
}
