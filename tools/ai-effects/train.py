"""Trains the TuxRGB effect model and exports it for the application.

    python3 train.py [steps]          (CPU, JAX; about four hours on 2 cores)

A checkpoint (`checkpoint.pkl`) is saved every 500 steps; run the same
command again to resume from it.

Output: `model.txai` (quantised weights + vocabulary, read by
`crates/tuxrgb/src/ai`) and `parity.json` (prompts with the logits the
exported model gives, for the Rust test that checks it computes the same).

Model: characters → embedding + position → 6 pre-norm transformer layers →
for each output, a learned query pools the characters by attention (the
colour of the first pattern looks at "étoiles dorées", the background at
"fond bleu nuit") → a linear layer over that output's classes.
"""

import json
import math
import os
import pickle
import random
import struct
import sys
import time
import unicodedata

import jax
import jax.numpy as jnp
import numpy as np
import optax

import gen
from vocab import CHARS, COLORS, HEADS, MAX_LEN

D, LAYERS, NHEADS, FFN = 128, 6, 4, 256
HEAD_NAMES = list(HEADS)
CHAR_INDEX = {c: i + 2 for i, c in enumerate(CHARS)}


def encode(text):
    text = unicodedata.normalize("NFC", text).lower()
    ids = [CHAR_INDEX.get(c, 1) for c in text][:MAX_LEN]
    return ids


def batchify(texts, length):
    x = np.zeros((len(texts), length), np.int32)
    for i, t in enumerate(texts):
        ids = encode(t)[:length]
        x[i, : len(ids)] = ids
    return x


# --------------------------------------------------------------------------
# Model
# --------------------------------------------------------------------------

def init(key):
    keys = iter(jax.random.split(key, 128))

    def dense(n_in, n_out):
        return {"w": jax.random.normal(next(keys), (n_in, n_out)) * math.sqrt(1.0 / n_in),
                "b": jnp.zeros((n_out,))}

    p = {
        "tok": jax.random.normal(next(keys), (len(CHARS) + 2, D)) * 0.1,
        "pos": jax.random.normal(next(keys), (MAX_LEN, D)) * 0.02,
        "layers": [],
        "ln_f": {"g": jnp.ones((D,)), "b": jnp.zeros((D,))},
        "heads": {},
    }
    for _ in range(LAYERS):
        p["layers"].append({
            "ln1": {"g": jnp.ones((D,)), "b": jnp.zeros((D,))},
            "qkv": dense(D, 3 * D),
            "out": dense(D, D),
            "ln2": {"g": jnp.ones((D,)), "b": jnp.zeros((D,))},
            "ff1": dense(D, FFN),
            "ff2": dense(FFN, D),
        })
    for name in HEAD_NAMES:
        p["heads"][name] = {
            "query": jax.random.normal(next(keys), (D,)) * 0.1,
            "proj": dense(D, len(HEADS[name])),
        }
    return p


def layer_norm(x, ln):
    m = x.mean(-1, keepdims=True)
    v = ((x - m) ** 2).mean(-1, keepdims=True)
    return (x - m) / jnp.sqrt(v + 1e-5) * ln["g"] + ln["b"]


def forward(p, x):
    """x: [B, L] ids → {head: logits [B, C]}."""
    b, length = x.shape
    mask = x > 0  # [B, L]
    h = p["tok"][x] + p["pos"][:length]
    neg = jnp.where(mask, 0.0, -1e9)[:, None, None, :]
    dk = D // NHEADS
    for lp in p["layers"]:
        y = layer_norm(h, lp["ln1"])
        qkv = y @ lp["qkv"]["w"] + lp["qkv"]["b"]
        q, k, v = jnp.split(qkv, 3, axis=-1)
        q = q.reshape(b, length, NHEADS, dk).transpose(0, 2, 1, 3)
        k = k.reshape(b, length, NHEADS, dk).transpose(0, 2, 1, 3)
        v = v.reshape(b, length, NHEADS, dk).transpose(0, 2, 1, 3)
        att = jax.nn.softmax(q @ k.transpose(0, 1, 3, 2) / math.sqrt(dk) + neg, axis=-1)
        o = (att @ v).transpose(0, 2, 1, 3).reshape(b, length, D)
        h = h + o @ lp["out"]["w"] + lp["out"]["b"]
        y = layer_norm(h, lp["ln2"])
        h = h + jax.nn.gelu(y @ lp["ff1"]["w"] + lp["ff1"]["b"], approximate=False) @ lp["ff2"]["w"] + lp["ff2"]["b"]
    h = layer_norm(h, p["ln_f"])
    out = {}
    for name in HEAD_NAMES:
        hp = p["heads"][name]
        scores = (h @ hp["query"]) / math.sqrt(D) + jnp.where(mask, 0.0, -1e9)
        w = jax.nn.softmax(scores, axis=-1)
        pooled = (w[..., None] * h).sum(1)
        out[name] = pooled @ hp["proj"]["w"] + hp["proj"]["b"]
    return out


def loss_fn(p, x, y):
    """Cross-entropy of every head, over the examples where it matters
    (label -1: a setting the composition does not use)."""
    logits = forward(p, x)
    total = 0.0
    for i, name in enumerate(HEAD_NAMES):
        n = len(HEADS[name])
        valid = (y[:, i] >= 0).astype(jnp.float32)
        target = optax.smooth_labels(jax.nn.one_hot(jnp.maximum(y[:, i], 0), n), 0.03)
        ce = optax.softmax_cross_entropy(logits[name], target)
        total = total + (ce * valid).sum() / jnp.maximum(valid.sum(), 1.0)
    return total


# --------------------------------------------------------------------------
# Data
# --------------------------------------------------------------------------

def labels(comp):
    return [-1 if comp[name] is None else HEADS[name].index(comp[name]) for name in HEAD_NAMES]


BUCKETS = (48, 96, MAX_LEN)


def make_batches(n, batch, seed):
    random.seed(seed)
    by_bucket = {b: [] for b in BUCKETS}
    for _ in range(n):
        t, r = gen.example()
        size = len(encode(t))
        bucket = next(b for b in BUCKETS if size <= b)
        by_bucket[bucket].append((t, labels(r)))
    batches = []
    for length, items in by_bucket.items():
        for i in range(0, len(items) - batch + 1, batch):
            chunk = items[i: i + batch]
            batches.append((batchify([t for t, _ in chunk], length),
                            np.array([l for _, l in chunk], np.int32)))
    random.shuffle(batches)
    return batches


# --------------------------------------------------------------------------
# Export
# --------------------------------------------------------------------------

def flatten(p):
    """Tensors in the order the Rust side reads them."""
    out = [("tok", p["tok"]), ("pos", p["pos"])]
    for i, lp in enumerate(p["layers"]):
        for part in ("ln1", "qkv", "out", "ln2", "ff1", "ff2"):
            for k, v in lp[part].items():
                out.append((f"l{i}.{part}.{k}", v))
    out += [("ln_f.g", p["ln_f"]["g"]), ("ln_f.b", p["ln_f"]["b"])]
    for name in HEAD_NAMES:
        hp = p["heads"][name]
        out += [(f"h.{name}.query", hp["query"]), (f"h.{name}.w", hp["proj"]["w"]),
                (f"h.{name}.b", hp["proj"]["b"])]
    return out


def quantize(p):
    """Matrices to int8 (one scale per output column), the rest kept as f32.
    Returns the bytes and the dequantised parameters (what Rust computes)."""
    blobs, meta = [], []
    deq = {}
    for name, t in flatten(p):
        a = np.asarray(t, np.float32)
        if a.ndim == 2 and a.size >= 1024:
            scale = np.abs(a).max(axis=0) / 127.0
            scale[scale == 0] = 1.0
            q = np.clip(np.round(a / scale), -127, 127).astype(np.int8)
            blobs.append(scale.astype("<f4").tobytes() + q.tobytes())
            meta.append({"name": name, "shape": list(a.shape), "dtype": "i8"})
            deq[name] = q.astype(np.float32) * scale
        else:
            blobs.append(a.astype("<f4").tobytes())
            meta.append({"name": name, "shape": list(a.shape), "dtype": "f32"})
            deq[name] = a
    return b"".join(blobs), meta, deq


def unflatten(deq, p):
    q = {"tok": deq["tok"], "pos": deq["pos"], "layers": [],
         "ln_f": {"g": deq["ln_f.g"], "b": deq["ln_f.b"]}, "heads": {}}
    for i in range(LAYERS):
        lp = {}
        for part in ("ln1", "qkv", "out", "ln2", "ff1", "ff2"):
            keys = ("g", "b") if part.startswith("ln") else ("w", "b")
            lp[part] = {k: deq[f"l{i}.{part}.{k}"] for k in keys}
        q["layers"].append(lp)
    for name in HEAD_NAMES:
        q["heads"][name] = {"query": deq[f"h.{name}.query"],
                            "proj": {"w": deq[f"h.{name}.w"], "b": deq[f"h.{name}.b"]}}
    return q


def export(p, path):
    blob, meta, deq = quantize(p)
    header = {
        "format": 1,
        "dims": {"d": D, "layers": LAYERS, "heads": NHEADS, "ffn": FFN, "max_len": MAX_LEN},
        "chars": CHARS,
        "outputs": [{"name": n, "classes": HEADS[n]} for n in HEAD_NAMES],
        "colors": {k: list(v[0]) for k, v in COLORS.items()},
        "tensors": meta,
    }
    hb = json.dumps(header, ensure_ascii=False).encode()
    with open(path, "wb") as f:
        f.write(b"TXAI" + struct.pack("<I", len(hb)) + hb + blob)
    return unflatten(deq, p)


PARITY_PROMPTS = [
    "des étoiles dorées sur fond bleu nuit qui scintillent lentement",
    "rouge statique qui respire",
    "pluie cyan sur une vague violette",
    "feu bleu avec des étincelles",
    "rainbow wave from left to right",
    "Aurore boréale",
    "golden fireflies over slow green plasma",
    "zen",
    "red and blue police lights very fast",
    "Noël",
    "goldene Sterne über einer atmenden dunkelblauen Welle",
    "Lagerfeuer",
    "estrellas doradas sobre una ola azul marino que respira",
    "lluvia verde sobre fondo negro",
]


def evaluate(p, n=4000, seed=999):
    random.seed(seed)
    items = [gen.example() for _ in range(n)]
    correct = np.zeros(len(HEAD_NAMES))
    count = np.zeros(len(HEAD_NAMES))
    for i in range(0, n, 250):
        chunk = items[i: i + 250]
        x = batchify([t for t, _ in chunk], MAX_LEN)
        y = np.array([labels(r) for _, r in chunk])
        out = forward(p, jnp.asarray(x))
        for j, name in enumerate(HEAD_NAMES):
            valid = y[:, j] >= 0
            correct[j] += ((np.asarray(out[name]).argmax(-1) == y[:, j]) & valid).sum()
            count[j] += valid.sum()
    return {name: round(float(c) / max(k, 1), 3) for name, c, k in zip(HEAD_NAMES, correct, count)}


def main():
    steps = int(sys.argv[1]) if len(sys.argv) > 1 else 6000
    batch = 128
    p = init(jax.random.PRNGKey(0))
    n_params = sum(int(np.prod(np.shape(t))) for _, t in flatten(p))
    print(f"parameters: {n_params}", flush=True)
    warmup = min(800, steps // 4)
    # The printed loss is that of one batch, and batches are grouped by
    # length (long descriptions carry more settings): it jumps between about
    # 20 and 37 for a long time before falling. The evaluation every 2000
    # steps is the one to follow.
    sched = optax.warmup_cosine_decay_schedule(0.0, 6e-4, warmup, max(steps, warmup + 1), 3e-5)
    opt = optax.chain(optax.clip_by_global_norm(1.0), optax.adamw(sched, weight_decay=0.01))
    state = opt.init(p)

    @jax.jit
    def step(p, state, x, y):
        loss, g = jax.value_and_grad(loss_fn)(p, x, y)
        upd, state = opt.update(g, state, p)
        return optax.apply_updates(p, upd), state, loss

    done, seed, t0 = 0, 0, time.time()
    if os.path.exists("checkpoint.pkl"):
        with open("checkpoint.pkl", "rb") as f:
            p, state, done, seed = pickle.load(f)
        print(f"resumed at step {done}", flush=True)
    while done < steps:
        for x, y in make_batches(40000, batch, seed):
            p, state, loss = step(p, state, jnp.asarray(x), jnp.asarray(y))
            done += 1
            if done % 200 == 0:
                print(f"step {done} loss {float(loss):.3f} ({time.time() - t0:.0f} s)", flush=True)
            if done % 2000 == 0:
                print("eval", evaluate(p, 2000), flush=True)
            if done >= steps:
                break
        seed += 1
        # Saved between passes over the data: a resumed run makes the same
        # passes as an uninterrupted one.
        with open("checkpoint.tmp", "wb") as f:
            pickle.dump((jax.device_get(p), jax.device_get(state), done, seed), f)
        os.replace("checkpoint.tmp", "checkpoint.pkl")
    print("eval float", evaluate(p), flush=True)
    q = export(p, "model.txai")
    print("eval int8 ", evaluate(q), flush=True)
    x = batchify(PARITY_PROMPTS, MAX_LEN)
    out = forward(q, jnp.asarray(x))
    parity = []
    for i, text in enumerate(PARITY_PROMPTS):
        parity.append({"text": text,
                       "logits": {n: [round(float(v), 5) for v in np.asarray(out[n][i])] for n in HEAD_NAMES}})
        print(text, "→", {n: HEADS[n][int(np.asarray(out[n][i]).argmax())] for n in HEAD_NAMES})
    with open("parity.json", "w") as f:
        json.dump(parity, f, ensure_ascii=False)


if __name__ == "__main__":
    main()
