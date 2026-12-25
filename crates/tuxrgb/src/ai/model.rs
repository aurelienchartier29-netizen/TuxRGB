//! The AI effect model: reading `effect-model.txai` and running it.
//!
//! Produced by `tools/ai-effects/train.py`, which documents the network:
//! characters → embedding + position → pre-norm transformer layers → for
//! each output, a learned query pools the characters by attention → a
//! linear layer over that output's classes. About 355 000 weights, stored
//! as int8 (one scale per output column) and expanded to f32 here: a few
//! milliseconds per description on any processor, nothing in between.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
struct Header {
    format: u32,
    dims: Dims,
    chars: String,
    outputs: Vec<Output>,
    colors: HashMap<String, [u8; 3]>,
    tensors: Vec<TensorMeta>,
}

#[derive(Deserialize, Clone, Copy)]
struct Dims {
    d: usize,
    layers: usize,
    heads: usize,
    ffn: usize,
    max_len: usize,
}

#[derive(Deserialize, Clone)]
pub struct Output {
    pub name: String,
    pub classes: Vec<String>,
}

#[derive(Deserialize)]
struct TensorMeta {
    name: String,
    shape: Vec<usize>,
    dtype: String,
}

struct Dense {
    /// `[n_in][n_out]`, row-major.
    w: Vec<f32>,
    b: Vec<f32>,
    n_out: usize,
}

struct Norm {
    g: Vec<f32>,
    b: Vec<f32>,
}

struct Layer {
    ln1: Norm,
    qkv: Dense,
    out: Dense,
    ln2: Norm,
    ff1: Dense,
    ff2: Dense,
}

struct Head {
    query: Vec<f32>,
    proj: Dense,
}

pub struct Model {
    dims: Dims,
    chars: HashMap<char, usize>,
    tok: Vec<f32>,
    pos: Vec<f32>,
    layers: Vec<Layer>,
    ln_f: Norm,
    heads: Vec<Head>,
    pub outputs: Vec<Output>,
    pub colors: HashMap<String, [u8; 3]>,
}

/// What the model says about one description: the logits of each output.
#[derive(Clone, Debug)]
pub struct Prediction {
    pub logits: Vec<Vec<f32>>,
}

impl Model {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 8 || &bytes[..4] != b"TXAI" {
            bail!("not a TuxRGB effect model");
        }
        let hlen = u32::from_le_bytes(bytes[4..8].try_into()?) as usize;
        let header: Header =
            serde_json::from_slice(bytes.get(8..8 + hlen).context("truncated model header")?)?;
        if header.format != 1 {
            bail!("unknown model format {}", header.format);
        }
        let mut data = &bytes[8 + hlen..];
        let mut tensors: HashMap<String, (Vec<usize>, Vec<f32>)> = HashMap::new();
        for t in &header.tensors {
            let n: usize = t.shape.iter().product();
            let values = match t.dtype.as_str() {
                "f32" => {
                    let raw = take(&mut data, n * 4)?;
                    raw.chunks_exact(4)
                        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect::<Vec<_>>()
                }
                "i8" => {
                    let [rows, cols] = t.shape[..] else {
                        bail!("int8 tensor {} is not a matrix", t.name);
                    };
                    let scales: Vec<f32> = take(&mut data, cols * 4)?
                        .chunks_exact(4)
                        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect();
                    let q = take(&mut data, rows * cols)?;
                    q.iter()
                        .enumerate()
                        .map(|(i, v)| f32::from(*v as i8) * scales[i % cols])
                        .collect()
                }
                other => bail!("unknown tensor type {other}"),
            };
            tensors.insert(t.name.clone(), (t.shape.clone(), values));
        }
        if !data.is_empty() {
            bail!("{} unexpected bytes after the weights", data.len());
        }
        let mut get = |name: &str| -> Result<Vec<f32>> {
            tensors
                .remove(name)
                .map(|(_, v)| v)
                .with_context(|| format!("missing tensor {name}"))
        };
        let dense = |get: &mut dyn FnMut(&str) -> Result<Vec<f32>>, name: &str| -> Result<Dense> {
            let w = get(&format!("{name}.w"))?;
            let b = get(&format!("{name}.b"))?;
            Ok(Dense {
                n_out: b.len(),
                w,
                b,
            })
        };
        let norm = |get: &mut dyn FnMut(&str) -> Result<Vec<f32>>, name: &str| -> Result<Norm> {
            Ok(Norm {
                g: get(&format!("{name}.g"))?,
                b: get(&format!("{name}.b"))?,
            })
        };
        let tok = get("tok")?;
        let pos = get("pos")?;
        let mut layers = Vec::new();
        for i in 0..header.dims.layers {
            layers.push(Layer {
                ln1: norm(&mut get, &format!("l{i}.ln1"))?,
                qkv: dense(&mut get, &format!("l{i}.qkv"))?,
                out: dense(&mut get, &format!("l{i}.out"))?,
                ln2: norm(&mut get, &format!("l{i}.ln2"))?,
                ff1: dense(&mut get, &format!("l{i}.ff1"))?,
                ff2: dense(&mut get, &format!("l{i}.ff2"))?,
            });
        }
        let ln_f = norm(&mut get, "ln_f")?;
        let mut heads = Vec::new();
        for o in &header.outputs {
            let proj = dense(&mut get, &format!("h.{}", o.name))?;
            if proj.n_out != o.classes.len() {
                bail!(
                    "output {} has {} classes, {} weights",
                    o.name,
                    o.classes.len(),
                    proj.n_out
                );
            }
            heads.push(Head {
                query: get(&format!("h.{}.query", o.name))?,
                proj,
            });
        }
        let d = header.dims.d;
        if layers
            .iter()
            .any(|l| l.ff1.n_out != header.dims.ffn || l.qkv.n_out != 3 * d)
        {
            bail!("layer sizes do not match the header");
        }
        if tok.len() != (header.chars.chars().count() + 2) * d
            || pos.len() != header.dims.max_len * d
        {
            bail!("embedding sizes do not match the header");
        }
        Ok(Self {
            dims: header.dims,
            chars: header
                .chars
                .chars()
                .enumerate()
                .map(|(i, c)| (c, i + 2))
                .collect(),
            tok,
            pos,
            layers,
            ln_f,
            heads,
            outputs: header.outputs,
            colors: header.colors,
        })
    }

    /// Character ids of a description (as the training did: lower case,
    /// unknown symbols as 1, at most `max_len`).
    fn encode(&self, text: &str) -> Vec<usize> {
        text.chars()
            .flat_map(char::to_lowercase)
            .map(|c| self.chars.get(&c).copied().unwrap_or(1))
            .take(self.dims.max_len)
            .collect()
    }

    /// Runs the network on `text` (`None`: nothing to read).
    pub fn predict(&self, text: &str) -> Option<Prediction> {
        let ids = self.encode(text.trim());
        let n = ids.len();
        if n == 0 {
            return None;
        }
        let Dims { d, heads, .. } = self.dims;
        let dk = d / heads;
        let mut h = vec![0f32; n * d];
        for (i, id) in ids.iter().enumerate() {
            for j in 0..d {
                h[i * d + j] = self.tok[id * d + j] + self.pos[i * d + j];
            }
        }
        let scale = 1.0 / (dk as f32).sqrt();
        for l in &self.layers {
            let y = layer_norm(&h, d, &l.ln1);
            let qkv = l.qkv.apply(&y, d);
            let mut o = vec![0f32; n * d];
            let mut att = vec![0f32; n];
            for hh in 0..heads {
                let (qo, ko, vo) = (hh * dk, d + hh * dk, 2 * d + hh * dk);
                for i in 0..n {
                    let q = &qkv[i * 3 * d + qo..i * 3 * d + qo + dk];
                    for (j, a) in att.iter_mut().enumerate() {
                        let k = &qkv[j * 3 * d + ko..j * 3 * d + ko + dk];
                        *a = dot(q, k) * scale;
                    }
                    softmax(&mut att);
                    let out = &mut o[i * d + hh * dk..i * d + hh * dk + dk];
                    for (j, a) in att.iter().enumerate() {
                        let v = &qkv[j * 3 * d + vo..j * 3 * d + vo + dk];
                        for (x, vv) in out.iter_mut().zip(v) {
                            *x += a * vv;
                        }
                    }
                }
            }
            let o = l.out.apply(&o, d);
            for (x, v) in h.iter_mut().zip(&o) {
                *x += v;
            }
            let y = layer_norm(&h, d, &l.ln2);
            let mut f = l.ff1.apply(&y, d);
            for x in &mut f {
                *x = gelu(*x);
            }
            let f = l.ff2.apply(&f, l.ff1.n_out);
            for (x, v) in h.iter_mut().zip(&f) {
                *x += v;
            }
        }
        let h = layer_norm(&h, d, &self.ln_f);
        let pool_scale = 1.0 / (d as f32).sqrt();
        let logits = self
            .heads
            .iter()
            .map(|head| {
                let mut w: Vec<f32> = (0..n)
                    .map(|i| dot(&h[i * d..i * d + d], &head.query) * pool_scale)
                    .collect();
                softmax(&mut w);
                let mut pooled = vec![0f32; d];
                for (i, wi) in w.iter().enumerate() {
                    for (p, x) in pooled.iter_mut().zip(&h[i * d..i * d + d]) {
                        *p += wi * x;
                    }
                }
                head.proj.apply(&pooled, d)
            })
            .collect();
        Some(Prediction { logits })
    }
}

fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if data.len() < n {
        bail!("truncated model");
    }
    let (a, b) = data.split_at(n);
    *data = b;
    Ok(a)
}

impl Dense {
    /// `x` (`rows × n_in`) times the weights, plus the bias.
    fn apply(&self, x: &[f32], n_in: usize) -> Vec<f32> {
        let rows = x.len() / n_in;
        let mut out = Vec::with_capacity(rows * self.n_out);
        for r in 0..rows {
            let mut acc = self.b.clone();
            for (i, xi) in x[r * n_in..(r + 1) * n_in].iter().enumerate() {
                let w = &self.w[i * self.n_out..(i + 1) * self.n_out];
                for (a, wi) in acc.iter_mut().zip(w) {
                    *a += xi * wi;
                }
            }
            out.extend(acc);
        }
        out
    }
}

fn layer_norm(x: &[f32], d: usize, ln: &Norm) -> Vec<f32> {
    let mut out = Vec::with_capacity(x.len());
    for row in x.chunks_exact(d) {
        let m = row.iter().sum::<f32>() / d as f32;
        let v = row.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / d as f32;
        let inv = 1.0 / (v + 1e-5).sqrt();
        out.extend(
            row.iter()
                .zip(ln.g.iter().zip(&ln.b))
                .map(|(x, (g, b))| (x - m) * inv * g + b),
        );
    }
    out
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn softmax(x: &mut [f32]) {
    let m = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for v in x.iter_mut() {
        *v = (*v - m).exp();
        sum += *v;
    }
    for v in x.iter_mut() {
        *v /= sum;
    }
}

/// Exact GELU, `x · Φ(x)` (the training uses the erf form).
fn gelu(x: f32) -> f32 {
    0.5 * x * (1.0 + erf(x / std::f32::consts::SQRT_2))
}

/// erf with an absolute error under 1.2e-7 (the Chebyshev fit of erfc
/// from Numerical Recipes, `erfcc`).
fn erf(x: f32) -> f32 {
    let x = f64::from(x);
    let t = 1.0 / (1.0 + 0.5 * x.abs());
    let y = t
        * (-x * x - 1.265_512_23
            + t * (1.000_023_68
                + t * (0.374_091_96
                    + t * (0.096_784_18
                        + t * (-0.186_288_06
                            + t * (0.278_868_07
                                + t * (-1.135_203_98
                                    + t * (1.488_515_87
                                        + t * (-0.822_152_23 + t * 0.170_872_77)))))))))
            .exp();
    (if x >= 0.0 { 1.0 - y } else { y - 1.0 }) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erf_matches_known_values() {
        for (x, e) in [
            (0.0, 0.0),
            (0.5, 0.520_499_9),
            (1.0, 0.842_700_8),
            (-2.0, -0.995_322_3),
        ] {
            assert!((erf(x) - e).abs() < 1e-6, "{x}: {}", erf(x));
        }
    }

    #[test]
    fn rejects_what_is_not_a_model() {
        assert!(Model::parse(b"nope").is_err());
        assert!(Model::parse(b"TXAI\x05\x00\x00\x00{}").is_err());
    }
}
