//! Material 3 Expressive theming driven by the desktop accent colour.
//!
//! The KDE Plasma accent (via the freedesktop Settings portal, falling back
//! to `kdeglobals`) seeds a Material dynamic colour scheme (HCT, "Expressive"
//! variant by default). Theme changes cross-fade with an effects spring.

pub mod appearance;
pub mod glass;
// Windows build: the same interface, fed by the registry / WinRT.
#[cfg_attr(windows, path = "windows.rs")]
pub mod kde;
pub mod light;
pub mod motion;
pub mod style;
pub mod tokens;

use crate::config::SchemeVariant;
use iced::Color;
use material_colors::color::Rgb as McRgb;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::scheme::Scheme;
use tuxrgb_core::Rgb;

/// Default seed when the desktop exposes no accent colour (KDE Breeze blue).
pub const BREEZE_ACCENT: Rgb = Rgb::new(61, 174, 233);

/// The colours of the interface, each named once.
macro_rules! roles {
    ($($material:ident)*; $($own:ident)*) => {
        /// Material colour roles used by TuxRGB.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Roles {
            pub dark: bool,
            $(pub $material: Color,)*
            $(pub $own: Color,)*
        }

        impl Roles {
            /// Those of a Material scheme, and TuxRGB's own.
            fn of(dark: bool, scheme: &Scheme, $($own: Color),*) -> Self {
                Self { dark, $($material: c(scheme.$material),)* $($own,)* }
            }

            /// Every colour of `a`, with the same one of `b`, through `f`.
            fn both(a: &Self, b: &Self, dark: bool, f: impl Fn(Color, Color) -> Color) -> Self {
                Self {
                    dark,
                    $($material: f(a.$material, b.$material),)*
                    $($own: f(a.$own, b.$own),)*
                }
            }
        }
    };
}

roles! {
    primary on_primary primary_container on_primary_container secondary on_secondary
    secondary_container on_secondary_container tertiary on_tertiary tertiary_container
    on_tertiary_container error on_error error_container on_error_container surface
    surface_dim surface_bright surface_container_lowest surface_container_low
    surface_container surface_container_high surface_container_highest on_surface
    on_surface_variant outline outline_variant inverse_surface inverse_on_surface
    inverse_primary scrim shadow;
    success warning
}

fn c(rgb: McRgb) -> Color {
    Color::from_rgb8(rgb.red, rgb.green, rgb.blue)
}

impl Roles {
    pub fn generate(seed: Rgb, dark: bool, variant: SchemeVariant) -> Self {
        Self::build(seed, dark, variant, false)
    }

    /// AMOLED: the dark scheme on pure black. The window background is
    /// black (pixels off on an OLED screen); cards and fields keep a faint
    /// tint of the accent, a few tones above black, so they stay visible.
    pub fn generate_amoled(seed: Rgb, variant: SchemeVariant) -> Self {
        Self::build(seed, true, variant, true)
    }

    fn build(seed: Rgb, dark: bool, variant: SchemeVariant, black: bool) -> Self {
        let variant = match variant {
            SchemeVariant::Expressive => Variant::Expressive,
            SchemeVariant::TonalSpot => Variant::TonalSpot,
            SchemeVariant::Vibrant => Variant::Vibrant,
            SchemeVariant::Fidelity => Variant::Fidelity,
            SchemeVariant::Neutral => Variant::Neutral,
        };
        let dynamic = DynamicScheme::by_variant(
            McRgb::new(seed.r, seed.g, seed.b),
            &variant,
            dark,
            Some(0.0),
        );
        let neutral = dynamic.neutral_palette;
        let s: Scheme = dynamic.into();
        let (success, warning) = if dark {
            (
                Color::from_rgb8(0x8b, 0xd8, 0x8f),
                Color::from_rgb8(0xf5, 0xc5, 0x6b),
            )
        } else {
            (
                Color::from_rgb8(0x1b, 0x6c, 0x2f),
                Color::from_rgb8(0x7a, 0x59, 0x00),
            )
        };
        let mut roles = Self::of(dark, &s, success, warning);
        if black {
            let tone = |t: i32| c(neutral.tone(t));
            roles.surface = Color::BLACK;
            roles.surface_dim = Color::BLACK;
            roles.surface_container_lowest = Color::BLACK;
            roles.surface_container_low = tone(4);
            roles.surface_container = tone(6);
            roles.surface_container_high = tone(10);
            roles.surface_container_highest = tone(14);
            roles.surface_bright = tone(18);
            roles.scrim = Color::BLACK;
        }
        roles
    }

    /// Every colour with its alpha multiplied by `alpha`: whole components
    /// (dialogs) fade in and out for real, text and icons included.
    pub fn faded(&self, alpha: f32) -> Roles {
        let alpha = alpha.clamp(0.0, 1.0);
        Self::both(self, self, self.dark, |c, _| faded(c, alpha))
    }

    /// Per-role linear interpolation, for theme cross-fades.
    pub fn lerp(a: &Roles, b: &Roles, t: f32) -> Roles {
        let t = t.clamp(0.0, 1.0);
        let dark = if t < 0.5 { a.dark } else { b.dark };
        Self::both(a, b, dark, |x, y| mix(x, y, t))
    }

    /// iced theme carrying the palette for widgets without a custom style.
    pub fn iced_theme(&self) -> iced::Theme {
        iced::Theme::custom(
            if self.dark {
                "TuxRGB sombre"
            } else {
                "TuxRGB clair"
            },
            iced::theme::Palette {
                background: self.surface,
                text: self.on_surface,
                primary: self.primary,
                success: self.success,
                warning: self.warning,
                danger: self.error,
            },
        )
    }
}

/// Mixes two colours (`t` = 0 → `a`).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// `c` at opacity `a`, the same on both renderers (multiplied: a colour that
/// is already fading keeps fading, see [`Roles::faded`]).
pub fn with_alpha(c: Color, a: f32) -> Color {
    faded(c, light::opacity(c, a))
}

/// `c` with its opacity multiplied by `a` as it is: fades, and the values of
/// the glass, converted on their own.
pub fn faded(c: Color, a: f32) -> Color {
    Color { a: c.a * a, ..c }
}

pub fn to_iced(c: Rgb) -> Color {
    Color::from_rgb8(c.r, c.g, c.b)
}

pub fn from_iced(c: Color) -> Rgb {
    Rgb::from_f32(c.r, c.g, c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let la = from_iced(a).luminance() + 0.05;
        let lb = from_iced(b).luminance() + 0.05;
        la.max(lb) / la.min(lb)
    }

    #[test]
    fn generated_roles_are_readable() {
        for dark in [false, true] {
            for seed in [BREEZE_ACCENT, Rgb::new(233, 30, 99), Rgb::new(255, 235, 59)] {
                let r = Roles::generate(seed, dark, SchemeVariant::Expressive);
                assert!(contrast(r.on_surface, r.surface) >= 4.5);
                assert!(contrast(r.on_primary, r.primary) >= 3.0);
                assert!(contrast(r.on_primary_container, r.primary_container) >= 4.5);
                assert_eq!(r.dark, dark);
            }
        }
    }

    #[test]
    fn amoled_is_black_and_readable() {
        for seed in [BREEZE_ACCENT, Rgb::new(233, 30, 99), Rgb::new(255, 235, 59)] {
            let r = Roles::generate_amoled(seed, SchemeVariant::Expressive);
            assert!(r.dark);
            assert_eq!(from_iced(r.surface), Rgb::new(0, 0, 0));
            // Cards stand out from the background, darkest first.
            let l = |c: Color| from_iced(c).luminance();
            assert!(l(r.surface_container_low) > l(r.surface));
            assert!(l(r.surface_container) > l(r.surface_container_low));
            assert!(l(r.surface_container_high) > l(r.surface_container));
            assert!(l(r.surface_container_highest) > l(r.surface_container_high));
            // Still darker than the regular dark theme.
            let d = Roles::generate(seed, true, SchemeVariant::Expressive);
            assert!(l(r.surface_container) < l(d.surface_container));
            for bg in [r.surface, r.surface_container_highest] {
                assert!(contrast(r.on_surface, bg) >= 7.0);
                assert!(contrast(r.on_surface_variant, bg) >= 4.5);
            }
            assert!(contrast(r.primary, r.surface) >= 4.5);
        }
    }
}
