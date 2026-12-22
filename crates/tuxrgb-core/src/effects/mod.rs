//! Lighting effects.
//!
//! Every effect is described declaratively ([`EffectKind::params`]) so the GUI
//! can build its settings panel automatically, and rendered by a pure
//! function of time, parameters and LED positions ([`render`]).

pub mod compose;
mod render;

pub use render::{EffectState, FrameContext, render};

use crate::color::{Harmony, Palette, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
            Self::Static => const { &[Rgb::new(124, 77, 255), Rgb::new(124, 77, 255)] },
            Self::Breathing => {
                const {
                    &[
                        Rgb::new(20, 12, 40),
                        Rgb::new(0, 180, 255),
                        Rgb::new(20, 12, 40),
                    ]
                }
            }
            Self::RainbowWave | Self::ColorCycle => RAINBOW,
            Self::GradientWave => const { &[Rgb::new(255, 0, 128), Rgb::new(0, 220, 255)] },
            Self::Aurora => {
                const {
                    &[
                        Rgb::new(10, 30, 60),
                        Rgb::new(0, 255, 160),
                        Rgb::new(120, 60, 255),
                    ]
                }
            }
            Self::Starfield => {
                const {
                    &[
                        Rgb::new(5, 8, 30),
                        Rgb::new(255, 255, 220),
                        Rgb::new(5, 8, 30),
                    ]
                }
            }
            Self::AudioVisualizer => {
                const {
                    &[
                        Rgb::new(0, 255, 140),
                        Rgb::new(255, 220, 0),
                        Rgb::new(255, 40, 80),
                    ]
                }
            }
            Self::ScreenSync => {
                const {
                    &[
                        Rgb::new(255, 120, 0),
                        Rgb::new(40, 90, 255),
                        Rgb::new(20, 200, 120),
                    ]
                }
            }
            Self::Plasma => {
                const {
                    &[
                        Rgb::new(255, 0, 170),
                        Rgb::new(90, 40, 255),
                        Rgb::new(0, 220, 255),
                        Rgb::new(255, 0, 170),
                    ]
                }
            }
            Self::Fire => {
                const {
                    &[
                        Rgb::new(255, 230, 120),
                        Rgb::new(255, 110, 0),
                        Rgb::new(180, 20, 0),
                        Rgb::new(30, 0, 0),
                    ]
                }
            }
            Self::Comet => {
                const {
                    &[
                        Rgb::new(4, 6, 20),
                        Rgb::new(0, 90, 160),
                        Rgb::new(160, 240, 255),
                    ]
                }
            }
            Self::Scanner => {
                const {
                    &[
                        Rgb::new(20, 0, 0),
                        Rgb::new(255, 20, 30),
                        Rgb::new(20, 0, 0),
                    ]
                }
            }
            Self::Rain => {
                const {
                    &[
                        Rgb::new(10, 40, 90),
                        Rgb::new(0, 4, 16),
                        Rgb::new(60, 170, 255),
                    ]
                }
            }
            Self::Bubbles => {
                const {
                    &[
                        Rgb::new(255, 80, 200),
                        Rgb::new(10, 10, 30),
                        Rgb::new(0, 220, 200),
                    ]
                }
            }
            Self::Swirl => {
                const {
                    &[
                        Rgb::new(255, 59, 48),
                        Rgb::new(10, 132, 255),
                        Rgb::new(52, 199, 89),
                        Rgb::new(255, 204, 0),
                    ]
                }
            }
            Self::Lightning => {
                const {
                    &[
                        Rgb::new(8, 10, 40),
                        Rgb::new(220, 230, 255),
                        Rgb::new(8, 10, 40),
                    ]
                }
            }
            Self::Shader => {
                const {
                    &[
                        Rgb::new(0, 255, 200),
                        Rgb::new(255, 0, 120),
                        Rgb::new(255, 200, 0),
                    ]
                }
            }
            Self::HardwareMonitor => {
                const {
                    &[
                        Rgb::new(0, 200, 120),
                        Rgb::new(255, 190, 0),
                        Rgb::new(255, 40, 40),
                    ]
                }
            }
            Self::Composition => {
                const {
                    &[
                        Rgb::new(20, 60, 255),
                        Rgb::new(140, 40, 255),
                        Rgb::new(255, 190, 120),
                    ]
                }
            }
            Self::CoverArt => {
                const {
                    &[
                        Rgb::new(255, 96, 64),
                        Rgb::new(255, 180, 70),
                        Rgb::new(150, 50, 200),
                        Rgb::new(40, 110, 255),
                    ]
                }
            }
        }
    }

    pub fn params(self) -> &'static [ParamSpec] {
        use ParamKind::*;
        const SPEED: ParamSpec = ParamSpec {
            key: "speed",
            label: "Vitesse",
            kind: Range {
                min: 0.05,
                max: 3.0,
                step: 0.05,
            },
            default: ParamDefault::Number(1.0),
        };
        const SCALE: ParamSpec = ParamSpec {
            key: "scale",
            label: "Largeur de vague",
            kind: Range {
                min: 0.2,
                max: 4.0,
                step: 0.1,
            },
            default: ParamDefault::Number(1.0),
        };
        const DIRECTION: ParamSpec = ParamSpec {
            key: "direction",
            label: "Direction",
            kind: Choice(DIRECTIONS),
            default: ParamDefault::Choice("Gauche → droite"),
        };
        // Static & Breathing: follow the desktop accent colour live.
        const KDE_ACCENT: ParamSpec = ParamSpec {
            key: KDE_ACCENT_KEY,
            label: "Synchroniser avec le thème",
            kind: Toggle,
            default: ParamDefault::Toggle(false),
        };
        // Multi-colour effects: colours derived from the desktop accent.
        const PALETTE: ParamSpec = ParamSpec {
            key: SYSTEM_PALETTE_KEY,
            label: "Palette Système Harmonieuse",
            kind: Toggle,
            default: ParamDefault::Toggle(false),
        };
        const HARMONY: ParamSpec = ParamSpec {
            key: HARMONY_KEY,
            label: "Harmonie",
            kind: Choice(HARMONIES),
            default: ParamDefault::Choice("Analogue"),
        };
        const RAINBOW_TOGGLE: ParamSpec = ParamSpec {
            key: "rainbow",
            label: "Arc-en-ciel",
            kind: Toggle,
            default: ParamDefault::Toggle(false),
        };
        const SCOPE: ParamSpec = ParamSpec {
            key: SCOPE_KEY,
            label: "Portée",
            kind: Choice(SCOPES),
            default: ParamDefault::Choice("Chaque appareil"),
        };
        const fn color(key: &'static str, label: &'static str, c: Rgb) -> ParamSpec {
            ParamSpec {
                key,
                label,
                kind: Color,
                default: ParamDefault::Color(c),
            }
        }
        const fn range(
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
                kind: Range { min, max, step },
                default: ParamDefault::Number(default),
            }
        }
        match self {
            Self::Static => {
                const {
                    &[
                        KDE_ACCENT,
                        color("color", "Couleur", Rgb::new(124, 77, 255)),
                    ]
                }
            }
            Self::Breathing => {
                const {
                    &[
                        KDE_ACCENT,
                        PALETTE,
                        HARMONY,
                        color("color", "Couleur", Rgb::new(0, 180, 255)),
                        range("speed", "Respirations par minute", 4.0, 60.0, 1.0, 14.0),
                        range("floor", "Luminosité minimale", 0.0, 0.8, 0.05, 0.05),
                    ]
                }
            }
            Self::RainbowWave => const { &[SPEED, SCALE, DIRECTION] },
            Self::ColorCycle => const { &[PALETTE, HARMONY, SPEED] },
            Self::GradientWave => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        color("color_a", "Couleur A", Rgb::new(255, 0, 128)),
                        color("color_b", "Couleur B", Rgb::new(0, 220, 255)),
                        SPEED,
                        SCALE,
                        DIRECTION,
                    ]
                }
            }
            Self::Aurora => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        color("color_a", "Voile principal", Rgb::new(0, 255, 160)),
                        color("color_b", "Voile secondaire", Rgb::new(120, 60, 255)),
                        color("background", "Ciel", Rgb::new(4, 10, 30)),
                        range("speed", "Vitesse", 0.05, 2.0, 0.05, 0.4),
                    ]
                }
            }
            Self::Starfield => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        color("background", "Fond", Rgb::new(4, 6, 24)),
                        color("star", "Étoiles", Rgb::new(255, 244, 214)),
                        range("density", "Densité", 0.05, 1.0, 0.05, 0.35),
                        range("speed", "Scintillement", 0.1, 3.0, 0.1, 1.0),
                        ParamSpec {
                            key: "rainbow",
                            label: "Étoiles multicolores",
                            kind: Toggle,
                            default: ParamDefault::Toggle(false),
                        },
                    ]
                }
            }
            Self::AudioVisualizer => {
                const {
                    &[
                        ParamSpec {
                            key: "mode",
                            label: "Style",
                            kind: Choice(AUDIO_MODES),
                            default: ParamDefault::Choice("Spectre sur chaque appareil"),
                        },
                        PALETTE,
                        HARMONY,
                        ParamSpec {
                            key: "palette",
                            label: "Couleurs",
                            kind: Choice(&["Arc-en-ciel", "Dégradé", "Couleur d'accent"]),
                            default: ParamDefault::Choice("Arc-en-ciel"),
                        },
                        color("color_a", "Couleur basse", Rgb::new(0, 255, 140)),
                        color("color_b", "Couleur haute", Rgb::new(255, 40, 80)),
                        range("sensitivity", "Sensibilité", 0.2, 3.0, 0.1, 1.0),
                        color("background", "Fond au repos", Rgb::new(6, 4, 18)),
                    ]
                }
            }
            Self::ScreenSync => {
                const {
                    &[
                        ParamSpec {
                            key: "mode",
                            label: "Correspondance",
                            kind: Choice(&[
                                "Position sur le canevas",
                                "Bords de l'écran",
                                "Couleur moyenne",
                            ]),
                            default: ParamDefault::Choice("Position sur le canevas"),
                        },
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
                    ]
                }
            }
            Self::Plasma => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        range("speed", "Vitesse", 0.05, 2.0, 0.05, 0.5),
                        range("scale", "Taille des motifs", 0.3, 3.0, 0.1, 1.0),
                    ]
                }
            }
            Self::Fire => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        SCOPE,
                        range("speed", "Vitesse", 0.2, 3.0, 0.1, 1.0),
                        range("height", "Hauteur des flammes", 0.2, 1.5, 0.05, 0.8),
                    ]
                }
            }
            Self::Comet => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        color("color", "Couleur", Rgb::new(120, 220, 255)),
                        RAINBOW_TOGGLE,
                        color("background", "Fond", Rgb::new(2, 4, 14)),
                        SPEED,
                        range("tail", "Longueur de la traînée", 0.05, 1.0, 0.05, 0.35),
                        DIRECTION,
                    ]
                }
            }
            Self::Scanner => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        color("color", "Couleur", Rgb::new(255, 20, 30)),
                        color("background", "Fond", Rgb::new(12, 0, 2)),
                        SPEED,
                        range("width", "Largeur du faisceau", 0.03, 0.5, 0.01, 0.12),
                        DIRECTION,
                    ]
                }
            }
            Self::Rain => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        color("color", "Gouttes", Rgb::new(60, 170, 255)),
                        color("background", "Fond", Rgb::new(0, 3, 12)),
                        SPEED,
                        range("density", "Densité", 0.1, 1.0, 0.05, 0.5),
                    ]
                }
            }
            Self::Bubbles => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        RAINBOW_TOGGLE,
                        color("color", "Couleur", Rgb::new(255, 80, 200)),
                        color("background", "Fond", Rgb::new(4, 2, 14)),
                        SPEED,
                        range("count", "Nombre de bulles", 1.0, 10.0, 1.0, 4.0),
                        range("width", "Épaisseur", 0.02, 0.3, 0.01, 0.08),
                    ]
                }
            }
            Self::Swirl => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        SPEED,
                        range("twist", "Torsion", 0.0, 4.0, 0.1, 1.2),
                    ]
                }
            }
            Self::Lightning => {
                const {
                    &[
                        PALETTE,
                        HARMONY,
                        color("color", "Éclairs", Rgb::new(210, 225, 255)),
                        color("background", "Ciel", Rgb::new(4, 6, 26)),
                        range("rate", "Fréquence", 0.1, 3.0, 0.1, 0.8),
                    ]
                }
            }
            Self::Shader => {
                const {
                    &[
                        ParamSpec {
                            key: "shader",
                            label: "Shader",
                            kind: Choice(SHADER_PRESETS),
                            default: ParamDefault::Choice("Néon liquide"),
                        },
                        SPEED,
                        range("smoothing", "Lissage", 0.0, 0.9, 0.05, 0.2),
                    ]
                }
            }
            Self::HardwareMonitor => {
                const {
                    &[
                        ParamSpec {
                            key: "sensor",
                            label: "Capteur",
                            kind: Choice(SENSORS),
                            default: ParamDefault::Choice("Automatique (par appareil)"),
                        },
                        ParamSpec {
                            key: "display",
                            label: "Affichage",
                            kind: Choice(&["Couleur unie", "Jauge"]),
                            default: ParamDefault::Choice("Couleur unie"),
                        },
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
                    ]
                }
            }
            Self::Composition => compose::PARAMS,
            Self::CoverArt => {
                const {
                    &[
                        ParamSpec {
                            key: "style",
                            label: "Style",
                            kind: Choice(COVER_STYLES),
                            default: ParamDefault::Choice("Fondu"),
                        },
                        range("speed", "Vitesse", 0.1, 3.0, 0.05, 1.0),
                        range("scale", "Taille des motifs", 0.4, 3.0, 0.1, 1.0),
                        range("vivid", "Couleurs vives", 0.0, 1.0, 0.05, 0.6),
                        range("fade", "Fondu entre deux pochettes (s)", 0.2, 6.0, 0.1, 1.5),
                        DIRECTION,
                        ParamSpec {
                            key: SCOPE_KEY,
                            label: "Portée",
                            kind: Choice(SCOPES),
                            default: ParamDefault::Choice("Tout le setup"),
                        },
                        ParamSpec {
                            key: COVER_ONLINE_KEY,
                            label: "Télécharger les pochettes en ligne",
                            kind: Toggle,
                            default: ParamDefault::Toggle(true),
                        },
                    ]
                }
            }
        }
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

    /// Accent colour used by the GUI when this effect is active.
    pub fn primary_color(self, params: &EffectParams) -> Option<Rgb> {
        match self {
            Self::Static | Self::Breathing | Self::Comet | Self::Scanner | Self::Rain => {
                Some(params.color(self, "color"))
            }
            Self::GradientWave | Self::Aurora => Some(params.color(self, "color_a")),
            _ => None,
        }
    }
}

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
    fn spec(kind: EffectKind, key: &str) -> Option<&'static ParamSpec> {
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
            ParamValue::Toggle(b) => b as u8 as f32,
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
