//! Soft background of the setup canvas: the current effect rendered over the
//! whole canvas by the engine ([`Backdrop`], 48 × 27 cells), turned here into
//! a blurred glow that sits behind the devices.
//!
//! Built once per preview frame (≤ 30 per second, only while a window is
//! open) by the preview feed, off the interface thread, never in `view`
//! (working buffers reused, what only depends on the position computed
//! once): a Gaussian blur of the cells themselves, enlarged ×4 with cubic
//! B-splines – perfectly smooth, and ten times less work than blurring the
//! enlarged picture (4.7) –, then an alpha made of the glow strength, a
//! gentle vignette and a feathered rounded-rectangle edge. Drawn over the
//! plain canvas sheet, the glow stays calm, fades out before the rounded
//! corners (whatever the canvas size and renderer) and the devices drawn on
//! top keep a crisp contrast.

use iced::widget::image::Handle;
use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use tuxrgb_core::engine::Backdrop;

/// Size of the image handed to the GPU (stretched with linear filtering).
pub const OUT_W: usize = 192;
pub const OUT_H: usize = 108;
/// Gaussian blur of the cells: its σ, in cells (the enlargement adds a
/// little of its own: 1.67 in all), and how many cells it looks at on each
/// side.
const SIGMA: f32 = 1.568;
const REACH: usize = 5;
/// Edge of the glow, in output pixels: fully transparent along the border,
/// fully visible `FEATHER` pixels further in, with rounded corners.
const INSET: f32 = 2.0;
const FEATHER: f32 = 9.0;
const CORNER: f32 = 12.0;

/// How much of the effect shows through the canvas colour (glow strength):
/// enough to read the effect, not enough to compete with the LEDs.
pub fn strength(dark: bool) -> f32 {
    if dark { 0.52 } else { 0.42 }
}

/// Darkness of the theme on screen, for glows built off the interface
/// thread (the preview feed); kept current by the app after each update.
static PREVIEW_DARK: AtomicBool = AtomicBool::new(true);

pub fn set_preview_dark(dark: bool) {
    PREVIEW_DARK.store(dark, Ordering::Relaxed);
}

pub fn preview_dark() -> bool {
    PREVIEW_DARK.load(Ordering::Relaxed)
}

/// Builds the blurred RGBA image of `b` (straight alpha), to draw over the
/// canvas sheet.
pub fn soften(b: &Backdrop, strength: f32) -> Handle {
    Handle::from_rgba(OUT_W as u32, OUT_H as u32, soften_rgba(b, strength))
}

/// A colour, padded: four lanes, one instruction.
type Px = [f32; 4];

/// Working buffers of [`soften_rgba`], kept per thread: nothing allocated
/// for a preview frame but the picture itself.
#[derive(Default)]
struct Scratch {
    cells: Vec<Px>,
    blurred: Vec<Px>,
    wide: Vec<Px>,
    /// Alpha of every output pixel for a strength (its bits).
    alpha: Vec<u8>,
    alpha_of: Option<u32>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::default();
}

/// Vignette and rounded-edge factors of every output pixel: they only
/// depend on the position, so they are computed once.
struct Mask {
    vignette: Vec<f32>,
    edge: Vec<f32>,
}

fn mask() -> &'static Mask {
    static MASK: OnceLock<Mask> = OnceLock::new();
    MASK.get_or_init(|| {
        let (ow, oh) = (OUT_W, OUT_H);
        let (hw, hh) = (ow as f32 * 0.5, oh as f32 * 0.5);
        let mut vignette = Vec::with_capacity(ow * oh);
        let mut edge = Vec::with_capacity(ow * oh);
        for y in 0..oh {
            let ny = (y as f32 + 0.5) / oh as f32 * 2.0 - 1.0;
            for x in 0..ow {
                let nx = (x as f32 + 0.5) / ow as f32 * 2.0 - 1.0;
                // 1 in the middle, ~0.7 towards the corners.
                vignette.push(1.0 - 0.3 * smoothstep(0.35, 1.45, (nx * nx + ny * ny).sqrt()));
                // Signed distance to the rounded rectangle inset by INSET.
                let qx = (x as f32 + 0.5 - hw).abs() - (hw - INSET - CORNER);
                let qy = (y as f32 + 0.5 - hh).abs() - (hh - INSET - CORNER);
                let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                let d = outside + qx.max(qy).min(0.0) - CORNER;
                edge.push(smoothstep(0.0, FEATHER, -d));
            }
        }
        Mask { vignette, edge }
    })
}

/// The cells an output pixel is made of along one axis, and how much of
/// each (cubic B-spline, edges repeated).
struct Taps {
    cells: [usize; 4],
    weights: [f32; 4],
}

fn taps(cells: usize, pixels: usize) -> Vec<Taps> {
    let last = cells as isize - 1;
    (0..pixels)
        .map(|i| {
            // Cell centres aligned with the output grid.
            let at = (i as f32 + 0.5) * cells as f32 / pixels as f32 - 0.5;
            let (first, t) = (at.floor(), at - at.floor());
            let u = 1.0 - t;
            Taps {
                cells: std::array::from_fn(|k| {
                    (first as isize - 1 + k as isize).clamp(0, last) as usize
                }),
                weights: [
                    u * u * u / 6.0,
                    (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0,
                    (3.0 * u * u * u - 6.0 * u * u + 4.0) / 6.0,
                    t * t * t / 6.0,
                ],
            }
        })
        .collect()
}

/// What only depends on the size of the backdrop, always the same.
struct Plan {
    width: usize,
    height: usize,
    /// Half of the Gaussian, centre first, total 1.
    kernel: [f32; REACH + 1],
    across: Vec<Taps>,
    down: Vec<Taps>,
}

fn plan(width: usize, height: usize) -> Plan {
    let mut kernel: [f32; REACH + 1] =
        std::array::from_fn(|i| (-((i * i) as f32) / (2.0 * SIGMA * SIGMA)).exp());
    let total = kernel[0] + 2.0 * kernel[1..].iter().sum::<f32>();
    kernel.iter_mut().for_each(|k| *k /= total);
    Plan {
        width,
        height,
        kernel,
        across: taps(width, OUT_W),
        down: taps(height, OUT_H),
    }
}

#[inline]
fn add(sum: &mut Px, p: &Px, weight: f32) {
    for k in 0..4 {
        sum[k] += p[k] * weight;
    }
}

pub fn soften_rgba(b: &Backdrop, strength: f32) -> Vec<u8> {
    static PLAN: OnceLock<Plan> = OnceLock::new();
    let (w, h) = (b.width.max(1), b.height.max(1));
    let shared = PLAN.get_or_init(|| plan(w, h));
    let own;
    let plan = if (shared.width, shared.height) == (w, h) {
        shared
    } else {
        own = plan(w, h);
        &own
    };
    SCRATCH.with(|scratch| soften_into(b, strength, plan, &mut scratch.borrow_mut()))
}

fn soften_into(b: &Backdrop, strength: f32, plan: &Plan, scratch: &mut Scratch) -> Vec<u8> {
    let (w, h) = (plan.width, plan.height);
    let Scratch {
        cells,
        blurred,
        wide,
        alpha,
        alpha_of,
    } = scratch;
    cells.clear();
    if b.colors.len() == w * h {
        cells.extend(
            b.colors
                .iter()
                .map(|c| [f32::from(c.r), f32::from(c.g), f32::from(c.b), 0.0]),
        );
    } else {
        cells.resize(w * h, [0.0; 4]);
    }

    // The blur, along the rows then along the columns.
    let blur = |from: &[Px], to: &mut Vec<Px>, along_rows: bool| {
        let (step, len) = if along_rows { (1, w) } else { (w, h) };
        to.clear();
        to.extend((0..w * h).map(|i| {
            let place = if along_rows { i % w } else { i / w };
            let start = i - place * step;
            let mut sum = [0.0; 4];
            add(&mut sum, &from[i], plan.kernel[0]);
            for (d, k) in plan.kernel.iter().enumerate().skip(1) {
                add(&mut sum, &from[start + place.saturating_sub(d) * step], *k);
                add(&mut sum, &from[start + (place + d).min(len - 1) * step], *k);
            }
            sum
        }));
    };
    blur(cells, blurred, true);
    blur(blurred, cells, false);

    // Enlarged across, then down, straight into the picture.
    wide.clear();
    for line in cells.chunks_exact(w) {
        wide.extend(plan.across.iter().map(|t| {
            let mut sum = [0.0; 4];
            for (cell, weight) in t.cells.iter().zip(t.weights) {
                add(&mut sum, &line[*cell], weight);
            }
            sum
        }));
    }
    // Alpha = strength × vignette × edge.
    if *alpha_of != Some(strength.to_bits()) {
        let mask = mask();
        alpha.clear();
        alpha.extend(
            mask.vignette
                .iter()
                .zip(&mask.edge)
                .map(|(v, e)| (strength * v * e * 255.0 + 0.5) as u8),
        );
        *alpha_of = Some(strength.to_bits());
    }
    let mut out = vec![0u8; OUT_W * OUT_H * 4];
    for ((t, alpha), out) in plan
        .down
        .iter()
        .zip(alpha.chunks_exact(OUT_W))
        .zip(out.chunks_exact_mut(OUT_W * 4))
    {
        let line = |k: usize| wide[t.cells[k] * OUT_W..][..OUT_W].iter();
        let [w0, w1, w2, w3] = t.weights;
        let lines = line(0).zip(line(1)).zip(line(2)).zip(line(3));
        for ((px, a), (((l0, l1), l2), l3)) in out.chunks_exact_mut(4).zip(alpha).zip(lines) {
            let mut c = [0i32; 4];
            for k in 0..4 {
                c[k] = (l0[k] * w0 + l1[k] * w1 + l2[k] * w2 + l3[k] * w3 + 0.5) as i32;
            }
            // (Weighted means of bytes: always within 0..=255.)
            px.copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, *a]);
        }
    }
    out
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuxrgb_core::Rgb;
    use tuxrgb_core::engine::{BACKDROP_H, BACKDROP_W};

    fn backdrop(f: impl Fn(usize, usize) -> Rgb) -> Backdrop {
        let mut colors = Vec::new();
        for y in 0..BACKDROP_H {
            for x in 0..BACKDROP_W {
                colors.push(f(x, y));
            }
        }
        Backdrop {
            width: BACKDROP_W,
            height: BACKDROP_H,
            colors,
        }
    }

    #[test]
    fn uniform_colour_becomes_a_calm_glow_with_soft_edges() {
        let b = backdrop(|_, _| Rgb::new(255, 0, 0));
        let px = soften_rgba(&b, 0.6);
        assert_eq!(px.len(), OUT_W * OUT_H * 4);
        let alpha = |x: usize, y: usize| px[(y * OUT_W + x) * 4 + 3];
        let centre = ((OUT_H / 2) * OUT_W + OUT_W / 2) * 4;
        // The effect colour, at 60 % in the middle.
        assert_eq!(&px[centre..centre + 3], &[255, 0, 0]);
        assert!((150..=155).contains(&px[centre + 3]), "{}", px[centre + 3]);
        // Transparent on the border and in the corners (the rounded sheet
        // shows there), dimmer towards the edges (vignette).
        assert_eq!(alpha(0, OUT_H / 2), 0);
        assert_eq!(alpha(OUT_W / 2, 0), 0);
        assert_eq!(alpha(4, 4), 0);
        assert!(alpha(30, 30) > 0 && alpha(30, 30) < alpha(OUT_W / 2, OUT_H / 2));
    }

    /// One box blur pass along rows (`horizontal`) or columns.
    fn box_pass(
        src: &[[f32; 3]],
        dst: &mut [[f32; 3]],
        w: usize,
        h: usize,
        r: usize,
        horizontal: bool,
    ) {
        let (lines, len) = if horizontal { (h, w) } else { (w, h) };
        let at = |line: usize, i: usize| {
            if horizontal {
                line * w + i
            } else {
                i * w + line
            }
        };
        let n = (2 * r + 1) as f32;
        for line in 0..lines {
            let get = |i: isize| src[at(line, i.clamp(0, len as isize - 1) as usize)];
            let mut sum = [0.0f32; 3];
            for i in -(r as isize)..=(r as isize) {
                let p = get(i);
                for k in 0..3 {
                    sum[k] += p[k];
                }
            }
            for i in 0..len {
                dst[at(line, i)] = [sum[0] / n, sum[1] / n, sum[2] / n];
                let add = get(i as isize + r as isize + 1);
                let sub = get(i as isize - r as isize);
                for k in 0..3 {
                    sum[k] += add[k] - sub[k];
                }
            }
        }
    }

    /// How it was done before 4.7: enlarged first (bilinear), then blurred
    /// at full size in three box passes.
    fn reference(b: &Backdrop, strength: f32) -> Vec<u8> {
        let (w, h) = (b.width.max(1), b.height.max(1));
        let src: Vec<[f32; 3]> = b
            .colors
            .iter()
            .map(|c| [c.r as f32, c.g as f32, c.b as f32])
            .collect();
        let (ow, oh) = (OUT_W, OUT_H);
        let mut img = vec![[0.0f32; 3]; ow * oh];
        for y in 0..oh {
            let fy = ((y as f32 + 0.5) * h as f32 / oh as f32 - 0.5).clamp(0.0, (h - 1) as f32);
            let (y0, ty) = (fy.floor() as usize, fy.fract());
            let y1 = (y0 + 1).min(h - 1);
            for x in 0..ow {
                let fx = ((x as f32 + 0.5) * w as f32 / ow as f32 - 0.5).clamp(0.0, (w - 1) as f32);
                let (x0, tx) = (fx.floor() as usize, fx.fract());
                let x1 = (x0 + 1).min(w - 1);
                let (a, bb, c, d) = (
                    src[y0 * w + x0],
                    src[y0 * w + x1],
                    src[y1 * w + x0],
                    src[y1 * w + x1],
                );
                let px = &mut img[y * ow + x];
                for k in 0..3 {
                    let top = a[k] + (bb[k] - a[k]) * tx;
                    let bot = c[k] + (d[k] - c[k]) * tx;
                    px[k] = top + (bot - top) * ty;
                }
            }
        }
        let mut tmp = vec![[0.0f32; 3]; ow * oh];
        for _ in 0..3 {
            box_pass(&img, &mut tmp, ow, oh, 6, true);
            box_pass(&tmp, &mut img, ow, oh, 6, false);
        }
        let (hw, hh) = (ow as f32 * 0.5, oh as f32 * 0.5);
        let mut out = Vec::with_capacity(ow * oh * 4);
        for y in 0..oh {
            let ny = (y as f32 + 0.5) / oh as f32 * 2.0 - 1.0;
            for x in 0..ow {
                let nx = (x as f32 + 0.5) / ow as f32 * 2.0 - 1.0;
                let v = 1.0 - 0.3 * smoothstep(0.35, 1.45, (nx * nx + ny * ny).sqrt());
                let qx = (x as f32 + 0.5 - hw).abs() - (hw - INSET - CORNER);
                let qy = (y as f32 + 0.5 - hh).abs() - (hh - INSET - CORNER);
                let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                let d = outside + qx.max(qy).min(0.0) - CORNER;
                let edge = smoothstep(0.0, FEATHER, -d);
                let a = strength * v * edge;
                let p = img[y * ow + x];
                for c in p {
                    out.push(c.round().clamp(0.0, 255.0) as u8);
                }
                out.push((a * 255.0).round().clamp(0.0, 255.0) as u8);
            }
        }
        out
    }

    #[test]
    fn it_looks_the_same_as_blurred_at_full_size() {
        let wheel = |x: usize, y: usize| Rgb::from_hsv((x * 2 + y) as f32 / 60.0, 1.0, 1.0);
        let hard = |x: usize, y: usize| {
            if (x / 12 + y / 9).is_multiple_of(2) {
                Rgb::new(255, 30, 0)
            } else {
                Rgb::new(0, 60, 255)
            }
        };
        let dots = |x: usize, y: usize| {
            if x % 11 == 5 && y % 9 == 4 {
                Rgb::WHITE
            } else {
                Rgb::new(10, 10, 40)
            }
        };
        let pictures: [&dyn Fn(usize, usize) -> Rgb; 3] = [&wheel, &hard, &dots];
        for (n, f) in pictures.into_iter().enumerate() {
            let b = backdrop(f);
            let (new, old) = (soften_rgba(&b, 0.5), reference(&b, 0.5));
            let (mut worst, mut total) = (0.0f32, 0.0f32);
            for (px, old) in new.chunks_exact(4).zip(old.chunks_exact(4)) {
                assert!(px[3].abs_diff(old[3]) <= 1, "same edges");
                // As it shows: over the sheet, through the alpha.
                let a = f32::from(px[3]) / 255.0;
                for k in 0..3 {
                    let d = f32::from(px[k].abs_diff(old[k])) * a;
                    worst = worst.max(d);
                    total += d;
                }
            }
            let mean = total / (OUT_W * OUT_H * 3) as f32;
            println!("picture {n}: worst {worst:.2}, mean {mean:.3} of 255");
            assert!(worst < 3.0 && mean < 0.5, "picture {n}: {worst} {mean}");
        }
    }

    #[test]
    fn sharp_edges_are_blurred() {
        // Left half white, right half black.
        let b = backdrop(|x, _| {
            if x < BACKDROP_W / 2 {
                Rgb::WHITE
            } else {
                Rgb::BLACK
            }
        });
        let px = soften_rgba(&b, 1.0);
        let row = OUT_H / 2;
        let at = |x: usize| px[(row * OUT_W + x) * 4];
        let mid = OUT_W / 2;
        // A gradient across the border instead of a step.
        assert!(at(mid - 8) > at(mid) && at(mid) > at(mid + 8));
        assert!(at(mid - 8) < 255 && at(mid + 8) > 0);
    }
}

#[cfg(test)]
mod dump {
    use super::*;
    use tuxrgb_core::Rgb;
    use tuxrgb_core::engine::{BACKDROP_H, BACKDROP_W};

    /// `TUXRGB_DUMP=/path.rgba cargo test -p tuxrgb dump_gradient -- --ignored`
    #[test]
    #[ignore]
    fn dump_gradient() {
        let mut colors = Vec::new();
        for _y in 0..BACKDROP_H {
            for x in 0..BACKDROP_W {
                let t = (x as f32 / BACKDROP_W as f32 * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                colors.push(Rgb::new((255.0 * t) as u8, 0, (200.0 * (1.0 - t)) as u8));
            }
        }
        let b = Backdrop {
            width: BACKDROP_W,
            height: BACKDROP_H,
            colors,
        };
        let px = soften_rgba(&b, 0.62);
        std::fs::write(std::env::var("TUXRGB_DUMP").unwrap(), px).unwrap();
    }
}
