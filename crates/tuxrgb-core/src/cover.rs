//! Cover art for the "Pochette" effect (TuxRGB 4.7): the picture a music
//! or video player shows for what it plays – an album cover, a video
//! thumbnail – made into something LEDs can show: a small blurred picture
//! whose colours flow over the setup, and its dominant colours.
//!
//! Pure functions of the picture's pixels: decoding the picture (PNG,
//! JPEG, WebP…) and finding it are the application's business.

use crate::color::Rgb;
use crate::oklab::{self, Lab};

/// Side of the blurred picture the LEDs are coloured from.
pub const COVER_SIZE: usize = 12;
/// Side of the picture the dominant colours are taken from.
const PALETTE_SIZE: usize = 32;
/// Most dominant colours kept.
pub const PALETTE_MAX: usize = 5;

/// A cover, ready for the effect.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverArt {
    /// Changes with each new picture: the effect fades from one to the
    /// next.
    pub id: u64,
    /// [`COVER_SIZE`] × [`COVER_SIZE`] pixels, row by row, sRGB `0..=1`.
    pub pixels: Vec<[f32; 3]>,
    /// Dominant colours, the most present first (at least one).
    pub palette: Vec<Rgb>,
    /// The player plays (`false`: paused).
    pub playing: bool,
}

impl CoverArt {
    /// From an RGBA picture of any size (`rgba`: `width × height × 4`
    /// bytes). Dark bars around the picture (a 16:9 video in a 4:3
    /// thumbnail) are left out, transparent pixels too. `None` for an empty
    /// or fully transparent picture.
    pub fn from_rgba(id: u64, width: usize, height: usize, rgba: &[u8]) -> Option<Self> {
        let bytes = width.checked_mul(height).and_then(|n| n.checked_mul(4))?;
        if bytes == 0 || rgba.len() < bytes {
            return None;
        }
        let area = crop_dark_borders(width, height, rgba);
        let small = area_average(rgba, width, area, PALETTE_SIZE)?;
        let palette = dominant_colours(&small);
        let mut pixels = downscale(&small, PALETTE_SIZE, COVER_SIZE);
        blur(&mut pixels, COVER_SIZE);
        let pixels = pixels
            .into_iter()
            .map(|c| c.map(|v| oklab::linear_to_srgb(v.clamp(0.0, 1.0))))
            .collect();
        Some(Self {
            id,
            pixels,
            palette,
            playing: true,
        })
    }

    /// A stand-in cover made of a few colours, one in each corner (no
    /// cover: the colours of the desktop accent).
    pub fn from_colours(id: u64, colours: &[Rgb]) -> Self {
        let colours = if colours.is_empty() {
            &[Rgb::WHITE][..]
        } else {
            colours
        };
        let corner = |i: usize| colours[i % colours.len()].to_f32();
        let (a, b, c, d) = (corner(0), corner(1), corner(2), corner(3));
        let n = COVER_SIZE as f32 - 1.0;
        let pixels = (0..COVER_SIZE * COVER_SIZE)
            .map(|i| {
                let (x, y) = ((i % COVER_SIZE) as f32 / n, (i / COVER_SIZE) as f32 / n);
                let top = Rgb::mix(a, b, x);
                let bottom = Rgb::mix(c, d, x);
                Rgb::mix(top, bottom, y)
            })
            .collect();
        Self {
            id,
            pixels,
            palette: colours.iter().copied().take(PALETTE_MAX).collect(),
            playing: false,
        }
    }

    /// The blurred picture at `(u, v)`, `0..=1` across it and mirrored
    /// beyond (no seam), bilinear.
    pub fn sample(&self, u: f32, v: f32) -> [f32; 3] {
        sample(&self.pixels, COVER_SIZE, u, v)
    }
}

/// `pixels` (`size` × `size`) at `(u, v)`, mirrored beyond `0..=1`,
/// bilinear.
pub fn sample(pixels: &[[f32; 3]], size: usize, u: f32, v: f32) -> [f32; 3] {
    if pixels.len() < size * size || size == 0 {
        return [0.0; 3];
    }
    let n = (size - 1) as f32;
    let x = mirror(u) * n;
    let y = mirror(v) * n;
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(size - 1), (y0 + 1).min(size - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |x: usize, y: usize| pixels[y * size + x];
    let top = Rgb::mix(at(x0, y0), at(x1, y0), fx);
    let bottom = Rgb::mix(at(x0, y1), at(x1, y1), fx);
    Rgb::mix(top, bottom, fy)
}

/// `t` folded back into `0..=1` (a triangle wave): a picture repeated
/// mirrored has no seam.
#[inline]
fn mirror(t: f32) -> f32 {
    if !t.is_finite() {
        return 0.5;
    }
    let m = t.rem_euclid(2.0);
    if m > 1.0 { 2.0 - m } else { m }
}

/// Picture area in pixels: `x0..x1`, `y0..y1`.
pub type Area = (usize, usize, usize, usize);

/// The picture without the dark bars around it – rows and columns that are
/// (nearly) black all along –, up to a quarter of each side (`rgba`:
/// `width × height × 4` bytes).
pub fn content_area(width: usize, height: usize, rgba: &[u8]) -> Area {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return (0, 0, width, height);
    }
    crop_dark_borders(width, height, rgba)
}

fn crop_dark_borders(width: usize, height: usize, rgba: &[u8]) -> Area {
    let dark = |x: usize, y: usize| {
        let i = (y * width + x) * 4;
        rgba[i + 3] < 16 || rgba[i].max(rgba[i + 1]).max(rgba[i + 2]) <= 24
    };
    // A line is a bar when at most 2 % of it is not dark.
    let bar = |count: usize, len: usize| count * 50 <= len;
    let row =
        |y: usize, x0: usize, x1: usize| bar((x0..x1).filter(|&x| !dark(x, y)).count(), x1 - x0);
    let col =
        |x: usize, y0: usize, y1: usize| bar((y0..y1).filter(|&y| !dark(x, y)).count(), y1 - y0);
    let (mut x0, mut x1, mut y0, mut y1) = (0, width, 0, height);
    while y0 < height / 4 && row(y0, 0, width) {
        y0 += 1;
    }
    while y1 > height - height / 4 && row(y1 - 1, 0, width) {
        y1 -= 1;
    }
    while x0 < width / 4 && col(x0, y0, y1) {
        x0 += 1;
    }
    while x1 > width - width / 4 && col(x1 - 1, y0, y1) {
        x1 -= 1;
    }
    (x0, y0, x1, y1)
}

/// Average colour of each cell of an `n` × `n` grid over `area`, in linear
/// light, transparent pixels left out. `None` when nothing is opaque.
fn area_average(rgba: &[u8], width: usize, area: Area, n: usize) -> Option<Vec<[f32; 3]>> {
    let (x0, y0, x1, y1) = area;
    let (w, h) = (x1 - x0, y1 - y0);
    if w == 0 || h == 0 {
        return None;
    }
    let mut sums = vec![[0.0f32; 4]; n * n];
    // Big pictures: one pixel in `step` along each side is plenty for a
    // 32 × 32 average.
    let step = (w.min(h) / (n * 8)).max(1);
    for y in (y0..y1).step_by(step) {
        let cy = (y - y0) * n / h;
        let line = &rgba[(y * width + x0) * 4..(y * width + x1) * 4];
        for (i, px) in line.chunks_exact(4).enumerate().step_by(step) {
            let a = f32::from(px[3]) / 255.0;
            if a <= 0.0 {
                continue;
            }
            // Decoded through a table: pictures of a few megapixels are
            // averaged in a few milliseconds.
            let [r, g, b] = oklab::decode(px[0], px[1], px[2]);
            let s = &mut sums[cy * n + i * n / w];
            s[0] += r * a;
            s[1] += g * a;
            s[2] += b * a;
            s[3] += a;
        }
    }
    if sums.iter().all(|s| s[3] <= 0.0) {
        return None;
    }
    // Empty cells (transparent): the average of the whole picture.
    let total = sums.iter().fold([0.0f32; 4], |t, s| {
        [t[0] + s[0], t[1] + s[1], t[2] + s[2], t[3] + s[3]]
    });
    let mean = [
        total[0] / total[3],
        total[1] / total[3],
        total[2] / total[3],
    ];
    Some(
        sums.into_iter()
            .map(|s| {
                if s[3] > 0.0 {
                    [s[0] / s[3], s[1] / s[3], s[2] / s[3]]
                } else {
                    mean
                }
            })
            .collect(),
    )
}

/// Box average from `from` × `from` down to `to` × `to` (`from` a multiple
/// of `to` is not needed).
fn downscale(pixels: &[[f32; 3]], from: usize, to: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; to * to];
    let mut counts = vec![0u32; to * to];
    for y in 0..from {
        for x in 0..from {
            let i = (y * to / from) * to + x * to / from;
            let p = pixels[y * from + x];
            for c in 0..3 {
                out[i][c] += p[c];
            }
            counts[i] += 1;
        }
    }
    for (o, n) in out.iter_mut().zip(counts) {
        let n = n.max(1) as f32;
        *o = o.map(|c| c / n);
    }
    out
}

/// A 3 × 3 tent blur (1 2 1), edges mirrored.
fn blur(pixels: &mut [[f32; 3]], size: usize) {
    let src = pixels.to_vec();
    let at = |x: isize, y: isize| {
        let fold = |v: isize| v.clamp(0, size as isize - 1) as usize;
        src[fold(y) * size + fold(x)]
    };
    for y in 0..size as isize {
        for x in 0..size as isize {
            let mut acc = [0.0f32; 3];
            for dy in -1..=1isize {
                for dx in -1..=1isize {
                    let w = ((2 - dx.abs()) * (2 - dy.abs())) as f32;
                    let p = at(x + dx, y + dy);
                    for c in 0..3 {
                        acc[c] += p[c] * w;
                    }
                }
            }
            pixels[y as usize * size + x as usize] = acc.map(|c| c / 16.0);
        }
    }
}

fn lab_distance(a: Lab, b: Lab) -> f32 {
    let (dl, da, db) = (a.l - b.l, a.a - b.a, a.b - b.b);
    (dl * dl + da * da + db * db).sqrt()
}

/// Dominant colours of a picture (linear light): k-means in OKLab, where
/// colourful pixels weigh more than greys (a cover's few vivid colours are
/// what the LEDs should show), close colours merged, the most present
/// first.
fn dominant_colours(pixels: &[[f32; 3]]) -> Vec<Rgb> {
    let labs: Vec<Lab> = pixels
        .iter()
        .map(|&p| oklab::linear_srgb_to_oklab(p))
        .collect();
    let weight = |c: &Lab| {
        let chroma = (c.a * c.a + c.b * c.b).sqrt();
        // Near black counts little: a dark background is not a colour
        // the LEDs can show.
        let light = (c.l / 0.25).clamp(0.05, 1.0);
        (0.2 + chroma * 6.0) * light
    };
    let weights: Vec<f32> = labs.iter().map(weight).collect();
    const K: usize = 6;
    // Deterministic seeding: the heaviest pixel, then each time the one
    // farthest from the chosen ones (weighted).
    let mut centres: Vec<Lab> = Vec::with_capacity(K);
    if let Some((i, _)) = weights.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) {
        centres.push(labs[i]);
    }
    while centres.len() < K {
        let far = labs
            .iter()
            .zip(&weights)
            .map(|(p, w)| {
                let d = centres
                    .iter()
                    .map(|c| lab_distance(*p, *c))
                    .fold(f32::MAX, f32::min);
                d * w
            })
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match far {
            Some((i, d)) if d > 1e-4 => centres.push(labs[i]),
            _ => break,
        }
    }
    let mut mass = vec![0.0f32; centres.len()];
    for _ in 0..10 {
        let mut sums = vec![[0.0f32; 4]; centres.len()];
        for (p, w) in labs.iter().zip(&weights) {
            let k = nearest(&centres, *p);
            let s = &mut sums[k];
            s[0] += p.l * w;
            s[1] += p.a * w;
            s[2] += p.b * w;
            s[3] += w;
        }
        for ((c, s), m) in centres.iter_mut().zip(&sums).zip(mass.iter_mut()) {
            *m = s[3];
            if s[3] > 0.0 {
                *c = Lab {
                    l: s[0] / s[3],
                    a: s[1] / s[3],
                    b: s[2] / s[3],
                };
            }
        }
    }
    // Close colours become one, and so do the lighter and darker shades of
    // one colour (the edges of a shape, blurred by the downscaling): the
    // most vivid shade stands for them.
    let mut clusters: Vec<(Lab, f32)> = centres.into_iter().zip(mass).collect();
    clusters.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut merged: Vec<(Lab, f32)> = Vec::new();
    for (c, m) in clusters {
        if m <= 0.0 {
            continue;
        }
        let same = |k: &Lab| {
            lab_distance(*k, c) < 0.08
                || (chroma(*k) > 0.03
                    && chroma(c) > 0.03
                    && lab_distance(full_bright(*k), full_bright(c)) < 0.08)
        };
        match merged.iter_mut().find(|(k, _)| same(k)) {
            Some((k, km)) => {
                if vividness(c) > vividness(*k) {
                    *k = c;
                }
                *km += m;
            }
            None => merged.push((c, m)),
        }
    }
    merged.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f32 = merged.iter().map(|(_, m)| m).sum();
    let to_rgb = |c: Lab| {
        let [r, g, b] = oklab::oklab_to_linear_srgb(c);
        Rgb::new(oklab::encode(r), oklab::encode(g), oklab::encode(b))
    };
    let mut out: Vec<Rgb> = merged
        .iter()
        .filter(|(_, m)| *m >= total * 0.04)
        .take(PALETTE_MAX)
        .map(|(c, _)| to_rgb(*c))
        .collect();
    if out.is_empty() {
        out.push(merged.first().map_or(Rgb::WHITE, |(c, _)| to_rgb(*c)));
    }
    out
}

fn chroma(c: Lab) -> f32 {
    (c.a * c.a + c.b * c.b).sqrt()
}

/// How lively a shade looks on LEDs: colourful first, then light.
fn vividness(c: Lab) -> f32 {
    chroma(c) + 0.25 * c.l
}

/// The same colour as bright as it goes (its brightest channel full).
fn full_bright(c: Lab) -> Lab {
    let rgb = oklab::oklab_to_linear_srgb(c).map(|v| v.max(0.0));
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    if peak < 1e-3 {
        return c;
    }
    oklab::linear_srgb_to_oklab(rgb.map(|v| v / peak))
}

fn nearest(centres: &[Lab], p: Lab) -> usize {
    centres
        .iter()
        .enumerate()
        .map(|(i, c)| (i, lab_distance(*c, p)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture: left half `a`, right half `b`, with black bars above
    /// and below (a 16:9 frame in a 4:3 thumbnail).
    fn picture(w: usize, h: usize, bars: usize, a: Rgb, b: Rgb) -> Vec<u8> {
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let c = if y < bars || y >= h - bars {
                    Rgb::BLACK
                } else if x < w / 2 {
                    a
                } else {
                    b
                };
                px.extend([c.r, c.g, c.b, 255]);
            }
        }
        px
    }

    fn close(a: Rgb, b: Rgb) -> bool {
        let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
        d(a.r, b.r) <= 12 && d(a.g, b.g) <= 12 && d(a.b, b.b) <= 12
    }

    #[test]
    fn letterbox_bars_are_left_out() {
        let (red, blue) = (Rgb::new(230, 30, 40), Rgb::new(20, 60, 230));
        let px = picture(480, 360, 45, red, blue);
        assert_eq!(crop_dark_borders(480, 360, &px), (0, 45, 480, 315));
        let cover = CoverArt::from_rgba(7, 480, 360, &px).unwrap();
        assert_eq!(cover.id, 7);
        assert_eq!(cover.pixels.len(), COVER_SIZE * COVER_SIZE);
        // No black anywhere: the bars are gone.
        for p in &cover.pixels {
            assert!(p[0].max(p[2]) > 0.3, "{p:?}");
        }
        // Both colours found, nothing else.
        assert_eq!(cover.palette.len(), 2, "{:?}", cover.palette);
        assert!(
            cover.palette.iter().any(|&c| close(c, red)),
            "{:?}",
            cover.palette
        );
        assert!(
            cover.palette.iter().any(|&c| close(c, blue)),
            "{:?}",
            cover.palette
        );
        // Left red, right blue, a blend in the middle.
        let left = Rgb::from_f32(cover.sample(0.0, 0.5)[0], 0.0, 0.0);
        assert!(left.r > 200, "{left:?}");
        let right = cover.sample(1.0, 0.5);
        assert!(right[2] > 0.8 && right[0] < 0.25, "{right:?}");
    }

    #[test]
    fn vivid_colours_outweigh_a_grey_background() {
        // 80 % grey, 20 % orange: the orange comes first.
        let (w, h) = (200, 200);
        let orange = Rgb::new(255, 120, 0);
        let mut px = Vec::new();
        for y in 0..h {
            for _ in 0..w {
                let c = if y < 40 { orange } else { Rgb::new(90, 90, 90) };
                px.extend([c.r, c.g, c.b, 255]);
            }
        }
        let cover = CoverArt::from_rgba(1, w, h, &px).unwrap();
        assert!(close(cover.palette[0], orange), "{:?}", cover.palette);
    }

    #[test]
    fn shades_of_one_colour_are_one_colour() {
        // A dark picture: a teal ring, blurred into the black around it,
        // and a pink bar. Teal comes first, as its brightest shade.
        let (w, h) = (300usize, 300usize);
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - 150.0, y as f32 - 120.0);
                let d = ((dx * dx + dy * dy).sqrt() - 70.0).abs();
                let c = if (250..262).contains(&y) && (30..270).contains(&x) {
                    Rgb::new(255, 0, 150)
                } else if d < 14.0 {
                    Rgb::lerp(Rgb::new(0, 255, 200), Rgb::new(12, 12, 16), d / 14.0)
                } else {
                    Rgb::new(12, 12, 16)
                };
                px.extend([c.r, c.g, c.b, 255]);
            }
        }
        let cover = CoverArt::from_rgba(1, w, h, &px).unwrap();
        let p = &cover.palette;
        let teal = p
            .iter()
            .filter(|c| c.g > 100 && c.b > 80 && c.r < 80)
            .count();
        assert_eq!(teal, 1, "{p:?}");
        assert!(p.iter().any(|c| c.r > 200 && c.g < 60), "{p:?}");
        let first_colour = p.iter().find(|c| c.r.max(c.g).max(c.b) > 60).unwrap();
        assert!(first_colour.g > 150, "teal first among colours: {p:?}");
    }

    #[test]
    fn odd_pictures_never_fail() {
        assert!(CoverArt::from_rgba(1, 0, 0, &[]).is_none());
        assert!(
            CoverArt::from_rgba(1, 4, 4, &[0; 10]).is_none(),
            "short buffer"
        );
        assert!(
            CoverArt::from_rgba(1, 2, 2, &[0; 16]).is_none(),
            "transparent"
        );
        // One pixel, black, white, a thin strip, a huge flat picture.
        for (w, h, c) in [
            (1, 1, Rgb::new(255, 0, 0)),
            (8, 8, Rgb::BLACK),
            (8, 8, Rgb::WHITE),
            (3000, 2, Rgb::new(0, 200, 90)),
            (2, 3000, Rgb::new(0, 200, 90)),
        ] {
            let px: Vec<u8> = (0..w * h).flat_map(|_| [c.r, c.g, c.b, 255]).collect();
            let cover = CoverArt::from_rgba(1, w, h, &px).unwrap();
            assert!(!cover.palette.is_empty());
            for p in &cover.pixels {
                assert!(p.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
            }
            assert!(close(cover.palette[0], c), "{w}×{h}: {:?}", cover.palette);
        }
    }

    #[test]
    fn sampling_mirrors_and_stays_finite() {
        let cover = CoverArt::from_colours(
            3,
            &[
                Rgb::new(255, 0, 0),
                Rgb::new(0, 255, 0),
                Rgb::new(0, 0, 255),
                Rgb::WHITE,
            ],
        );
        assert_eq!(cover.sample(0.0, 0.0), [1.0, 0.0, 0.0]);
        assert_eq!(cover.sample(-1.0, 0.0), cover.sample(1.0, 0.0), "mirrored");
        assert_eq!(cover.sample(2.0, 0.0), cover.sample(0.0, 0.0));
        assert_eq!(cover.sample(0.3, 2.3), cover.sample(0.3, 1.7));
        for v in [f32::NAN, f32::INFINITY, -1e9, 1e9] {
            assert!(cover.sample(v, v).iter().all(|c| c.is_finite()));
        }
        assert_eq!(mirror(0.25), 0.25);
        assert_eq!(mirror(1.25), 0.75);
        assert_eq!(mirror(-0.25), 0.25);
    }
}
