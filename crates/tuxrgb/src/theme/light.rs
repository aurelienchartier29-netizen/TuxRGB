//! The same colours whichever renderer draws the window (4.7.3).
//!
//! The GPU renderer mixes colours in linear light and eases between the
//! stops of a gradient. The software one (the setting, a virtual machine, a
//! computer without a usable graphics driver) mixes the sRGB values as they
//! are, in straight lines: given the same colours, it showed the colour
//! picker up to 80 levels out of 255 darker, and a dull glow behind the
//! devices. The look of the GPU renderer is the reference; the functions
//! here return what makes the software renderer show the same, and change
//! nothing for the GPU.

use super::Roles;
use iced::advanced::widget::Tree;
use iced::advanced::{Layout, Widget, layout, renderer};
use iced::{Color, Length, Rectangle, Shadow, Size, Vector};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use tuxrgb_core::oklab::{linear_to_srgb, srgb_to_linear};

const UNKNOWN: u8 = 0;
const GPU: u8 = 1;
const SOFTWARE: u8 = 2;

#[cfg(not(test))]
static RENDERER: AtomicU8 = AtomicU8::new(UNKNOWN);
// (Tests run side by side, each with its own renderer.)
#[cfg(test)]
thread_local! {
    static RENDERER: &'static AtomicU8 = Box::leak(Box::new(AtomicU8::new(UNKNOWN)));
}

fn renderer() -> &'static AtomicU8 {
    #[cfg(not(test))]
    return &RENDERER;
    #[cfg(test)]
    RENDERER.with(|r| *r)
}

/// The software renderer draws the window: asked for at start-up, or seen
/// drawing ([`drawn_by`]).
pub fn software() -> bool {
    match renderer().load(Ordering::Relaxed) {
        UNKNOWN => std::env::var("ICED_BACKEND").as_deref() == Ok("tiny-skia"),
        kind => kind == SOFTWARE,
    }
}

/// Called with the renderer that draws ([`Probe`]): iced takes the software
/// one by itself when no GPU can show the window.
pub(crate) fn drawn_by(drawing: &iced::Renderer) {
    let kind = if matches!(drawing, iced::Renderer::Secondary(_)) {
        SOFTWARE
    } else {
        GPU
    };
    renderer().store(kind, Ordering::Relaxed);
}

/// A widget that takes no room and only looks at the renderer.
pub struct Probe;

impl<Message, Theme> Widget<Message, Theme, iced::Renderer> for Probe {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::ZERO)
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        _: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: iced::mouse::Cursor,
        _: &Rectangle,
    ) {
        drawn_by(renderer);
    }
}

/// Lightness (sRGB, the bits of a float) of what most translucent colours
/// lie on: the surfaces of the theme.
static BEHIND: AtomicU32 = AtomicU32::new(0);

/// The view is about to be built with these roles.
pub fn set_theme(r: &Roles) {
    BEHIND.store(lightness(r.surface_container).to_bits(), Ordering::Relaxed);
}

pub fn lightness(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

/// Opacity `a` of `color`, for the renderer in use.
pub fn opacity(color: Color, a: f32) -> f32 {
    if !software() || a <= 0.0 || a >= 1.0 {
        return a;
    }
    straight_alpha(
        lightness(color),
        a,
        f32::from_bits(BEHIND.load(Ordering::Relaxed)),
    )
}

/// The opacity which, mixing sRGB values, shows `color` over `behind`
/// (lightnesses) as the opacity `a` does in linear light.
fn straight_alpha(color: f32, a: f32, behind: f32) -> f32 {
    if (color - behind).abs() < 0.02 {
        return a;
    }
    let (c, b) = (srgb_to_linear(color), srgb_to_linear(behind));
    let shown = linear_to_srgb(b + (c - b) * a);
    ((shown - behind) / (color - behind)).clamp(0.0, 1.0)
}

/// The soft shadow of a surface, `down` px under it. None for the software
/// renderer: it paints a shadow whole wherever a piece of the window is
/// drawn again, over the one already there. In the glass look, whose panels
/// all have one, the live preview soon had black all around it. (It also
/// painted it under the translucent panels, which the GPU does not.)
pub fn shadow(color: Color, down: f32, blur_radius: f32) -> Shadow {
    if software() {
        return Shadow::default();
    }
    Shadow {
        color,
        offset: Vector::new(0.0, down),
        blur_radius,
    }
}

/// Where the eight stops of a software gradient follow the curve of the GPU
/// the closest: within two levels out of 255 from white to black, five at
/// worst between any two colours.
const EASED: [f32; 8] = [0.0, 0.1575, 0.3325, 0.515, 0.6925, 0.8475, 0.9875, 1.0];

/// Stops of a gradient from one opaque colour to another.
pub fn ramp(from: Color, to: Color) -> Vec<(f32, Color)> {
    if software() {
        eased_ramp(from, to)
    } else {
        vec![(0.0, from), (1.0, to)]
    }
}

fn eased_ramp(from: Color, to: Color) -> Vec<(f32, Color)> {
    // The curve is steep on its dark side: the close stops go there.
    let to_the_dark = lightness(from) >= lightness(to);
    (0..EASED.len())
        .map(|i| {
            let t = if to_the_dark {
                EASED[i]
            } else {
                1.0 - EASED[EASED.len() - 1 - i]
            };
            (t, eased(from, to, t))
        })
        .collect()
}

/// Stops of a black shadow going from none to full.
pub fn shadow_ramp() -> Vec<(f32, Color)> {
    if software() {
        EASED
            .iter()
            .map(|&t| {
                // What is left of the light under the shadow.
                let left = eased(Color::WHITE, Color::BLACK, t).r;
                (t, Color::from_rgba(0.0, 0.0, 0.0, 1.0 - left))
            })
            .collect()
    } else {
        vec![(0.0, Color::TRANSPARENT), (1.0, Color::BLACK)]
    }
}

/// Stops of a gradient through several opaque colours, evenly spaced (eight
/// stops at most: what iced draws).
pub fn ramp_through(colors: &[Color]) -> Vec<(f32, Color)> {
    let colors = &colors[..colors.len().min(8)];
    let [first, .., last] = colors else {
        return colors.iter().map(|c| (0.0, *c)).collect();
    };
    if colors.len() == 2 {
        return ramp(*first, *last);
    }
    let spans = colors.len() - 1;
    // In software, stops in between as far as there are some left.
    let steps = if software() { 7 / spans } else { 1 };
    let mut stops = Vec::with_capacity(spans * steps + 1);
    for (i, pair) in colors.windows(2).enumerate() {
        stops.push((i as f32 / spans as f32, pair[0]));
        for k in 1..steps {
            let t = k as f32 / steps as f32;
            stops.push(((i as f32 + t) / spans as f32, eased(pair[0], pair[1], t)));
        }
    }
    stops.push((1.0, *last));
    stops
}

/// What the GPU shows `t` of the way between two stops: an ease in and out,
/// in linear light.
fn eased(from: Color, to: Color, t: f32) -> Color {
    let k = t * t * (3.0 - 2.0 * t);
    let mix = |a: f32, b: f32| {
        let (a, b) = (srgb_to_linear(a), srgb_to_linear(b));
        linear_to_srgb(a + (b - a) * k).clamp(0.0, 1.0)
    };
    Color::from_rgb(mix(from.r, to.r), mix(from.g, to.g), mix(from.b, to.b))
}

/// Prepares a picture (straight alpha RGBA) drawn over the plain colour
/// `under`: the software renderer then shows, pixel by pixel, what the GPU
/// would.
pub fn picture_over(rgba: &mut [u8], under: tuxrgb_core::Rgb) {
    let light: [f32; 256] = std::array::from_fn(|v| srgb_to_linear(v as f32 / 255.0));
    // (Fine enough for the darkest colours: half a level at most.)
    const FINE: usize = 4096;
    static SHOWN: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let shown = SHOWN.get_or_init(|| {
        (0..=FINE)
            .map(|i| linear_to_srgb(i as f32 / FINE as f32) * 255.0)
            .collect()
    });
    let under = [under.r, under.g, under.b];
    for px in rgba.chunks_exact_mut(4) {
        let a = f32::from(px[3]) / 255.0;
        if a <= 0.0 {
            continue;
        }
        let want: [f32; 3] = std::array::from_fn(|k| {
            let l = light[usize::from(px[k])] * a + light[usize::from(under[k])] * (1.0 - a);
            shown[(l * FINE as f32 + 0.5) as usize]
        });
        // The least opacity a colour within range reaches it with.
        let alpha = (0..3)
            .map(|k| {
                let (w, u) = (want[k], f32::from(under[k]));
                if w > u {
                    (w - u) / (255.0 - u)
                } else {
                    (u - w) / u.max(1.0)
                }
            })
            .fold(a, f32::max)
            .min(1.0);
        for k in 0..3 {
            let u = f32::from(under[k]);
            px[k] = (u + (want[k] - u) / alpha + 0.5).clamp(0.0, 255.0) as u8;
        }
        px[3] = (alpha * 255.0 + 0.5) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuxrgb_core::Rgb;

    /// What the software renderer shows `t` of the way along `stops`.
    fn straight(stops: &[(f32, Color)], t: f32) -> [f32; 4] {
        let i = stops.partition_point(|s| s.0 < t).clamp(1, stops.len() - 1);
        let ((t0, a), (t1, b)) = (stops[i - 1], stops[i]);
        let k = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
        let l = |x: f32, y: f32| x + (y - x) * k;
        [l(a.r, b.r), l(a.g, b.g), l(a.b, b.b), l(a.a, b.a)]
    }

    #[test]
    fn a_software_gradient_follows_the_gpu() {
        for (from, to, levels) in [
            (Color::WHITE, Color::BLACK, 2.5),
            (Color::WHITE, Color::from_rgb(1.0, 0.0, 0.5), 2.5),
            (Color::WHITE, Color::from_rgb(0.0, 1.0, 0.0), 2.5),
            (Color::BLACK, Color::from_rgb(0.2, 0.6, 1.0), 5.0),
        ] {
            let stops = eased_ramp(from, to);
            assert_eq!(stops.len(), 8);
            assert_eq!((stops[0].0, stops[7].0), (0.0, 1.0));
            for i in 0..=1000 {
                let t = i as f32 / 1000.0;
                let (want, got) = (eased(from, to, t), straight(&stops, t));
                for (w, g) in [want.r, want.g, want.b].into_iter().zip(got) {
                    assert!((w - g).abs() * 255.0 < levels, "{t}: {want:?} {got:?}");
                }
            }
        }
    }

    #[test]
    fn opacities_match_what_linear_light_shows() {
        // A white veil at 20 % over a dark surface: far more visible in
        // linear light.
        let a = straight_alpha(1.0, 0.2, 0.1);
        assert!((0.40..0.48).contains(&a), "{a}");
        // Dark ink over a light surface: less.
        let a = straight_alpha(0.1, 0.38, 0.95);
        assert!((0.18..0.25).contains(&a), "{a}");
        // The ends, and a colour over itself.
        assert_eq!(straight_alpha(1.0, 0.0, 0.1), 0.0);
        assert!((straight_alpha(1.0, 1.0, 0.1) - 1.0).abs() < 1e-5);
        assert_eq!(straight_alpha(0.5, 0.3, 0.5), 0.3);
        // Never out of range, never backwards.
        for behind in [0.0, 0.1, 0.5, 0.95, 1.0] {
            for color in [0.0, 0.3, 0.7, 1.0] {
                let mut last = 0.0;
                for i in 0..=100 {
                    let a = straight_alpha(color, i as f32 / 100.0, behind);
                    assert!((0.0..=1.0).contains(&a) && a >= last - 1e-5);
                    last = a;
                }
            }
        }
    }

    #[test]
    fn a_picture_looks_as_on_the_gpu() {
        for under in [Rgb::new(9, 15, 20), Rgb::new(255, 255, 255), Rgb::BLACK] {
            for color in [
                Rgb::new(255, 0, 0),
                Rgb::new(40, 200, 90),
                Rgb::new(12, 12, 12),
                Rgb::WHITE,
            ] {
                for a in [0u8, 1, 20, 110, 133, 255] {
                    let mut px = [color.r, color.g, color.b, a];
                    picture_over(&mut px, under);
                    let (a, b) = (f32::from(a) / 255.0, f32::from(px[3]) / 255.0);
                    for (k, (c, u)) in [(color.r, under.r), (color.g, under.g), (color.b, under.b)]
                        .into_iter()
                        .enumerate()
                    {
                        let lin = |v: u8| srgb_to_linear(f32::from(v) / 255.0);
                        let gpu = linear_to_srgb(lin(c) * a + lin(u) * (1.0 - a)) * 255.0;
                        let soft = f32::from(px[k]) * b + f32::from(u) * (1.0 - b);
                        assert!((gpu - soft).abs() < 1.6, "{color:?} {a} {gpu} {soft}");
                    }
                }
            }
        }
    }

    #[test]
    fn several_colours_keep_their_places() {
        let c = |v: f32| Color::from_rgb(v, 1.0 - v, 0.5);
        assert!(ramp_through(&[]).is_empty());
        assert_eq!(ramp_through(&[c(0.2)]).len(), 1);
        for n in 2..=10 {
            let colors: Vec<_> = (0..n).map(|i| c(i as f32 / 10.0)).collect();
            let stops = ramp_through(&colors);
            assert!(stops.len() <= 8 && stops.windows(2).all(|w| w[0].0 < w[1].0));
            assert_eq!((stops[0].0, stops[stops.len() - 1].0), (0.0, 1.0));
        }
    }
}
