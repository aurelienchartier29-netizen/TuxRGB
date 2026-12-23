"""How well a model understands descriptions written by hand (not by
`gen.py`), in the four languages of TuxRGB.

    python3 realtest.py [model.txai or effect-model.txai.z]

Each description comes with what it must give: the base layer and its
first colour, its motion, speed or direction, the patterns over it (as a
set, each with its colour when the text names one), the background. Only
what is listed is checked. Prints the score per language and the misses.
"""

import json
import struct
import sys
import zlib

import numpy as np

# (lang, text, expected). Keys: base, c1 (base colour; a list = any of),
# rainbow, motion, speed (base), dir (base), o (patterns: {kind: colour or
# None}, exact set), odir (direction of the first pattern), bg.
CASES = [
    # ---------------------------------------------------------------- français
    ("fr", "des étoiles dorées sur une vague bleu nuit qui respire",
     dict(base="wave", c1="navy", motion="breathe", o={"stars": "gold"})),
    ("fr", "tu peux me faire un feu de camp ?", dict(base="flames", c1="orange", o={"sparks": "gold"})),
    ("fr", "rouge qui respire", dict(base="solid", c1="red", motion="breathe", o={})),
    ("fr", "pluie verte sur fond noir", dict(base="none", o={"rain": "green"}, bg="black")),
    ("fr", "un plasma violet et rose très lent", dict(base="plasma", c1="purple", speed="very_slow", o={})),
    ("fr", "aurore boréale", dict(base="veils", c1="green")),
    ("fr", "des éclairs violets et de la pluie bleue",
     dict(base="none", o={"lightning": "purple", "rain": "blue"})),
    ("fr", "dégradé orange et rose de gauche à droite", dict(base="gradient", c1="orange", dir="left_right")),
    ("fr", "lucioles jaunes dans une forêt", dict(base="plasma", c1="dark_green", o={"fireflies": "yellow"})),
    ("fr", "stroboscope blanc rapide", dict(base="solid", c1="white", motion="strobe", speed="fast")),
    ("fr", "beaucoup de bulles roses sur un dégradé bleu ciel",
     dict(base="gradient", c1="sky_blue", o={"bubbles": "pink"})),
    ("fr", "spirale arc-en-ciel", dict(base="spiral", rainbow="yes")),
    ("fr", "comète blanche qui traverse de droite à gauche",
     dict(base="none", o={"comet": "white"}, odir="right_left")),
    ("fr", "ambiance cyberpunk", dict(base="wave", c1="magenta", o={"scanner": "cyan"})),
    ("fr", "noel", dict(base="wave", c1="red", o={"stars": "gold"})),
    ("fr", "un scanner rouge façon k2000", dict(base="none", o={"scanner": "red"})),
    ("fr", "des ondes turquoise qui pulsent", dict(base="ripples", c1="turquoise", motion="pulse")),
    ("fr", "voiles violets avec quelques étincelles dorées",
     dict(base="veils", c1="purple", o={"sparks": "gold"})),
    ("fr", "je veux du vert menthe statique", dict(base="solid", c1="mint", o={})),
    ("fr", "orage", dict(base="none", o={"lightning": None, "rain": None})),
    ("fr", "flammes bleues avec des étincelles blanches",
     dict(base="flames", c1="blue", o={"sparks": "white"})),
    ("fr", "coucher de soleil", dict(base="gradient", c1="orange")),
    ("fr", "petites étoiles blanches qui scintillent lentement sur fond violet sombre",
     dict(base="none", o={"stars": "white"}, bg="deep_purple_bg")),
    ("fr", "lave en fusion", dict(base="plasma", c1="red")),
    ("fr", "zen", dict(base="gradient", motion="breathe")),
    ("fr", "des vagues cyan et violettes qui changent de couleur",
     dict(base="wave", c1="cyan", motion="cycle")),
    ("fr", "neige qui tombe doucement", dict(base="none", o={"rain": "white"})),
    ("fr", "des cerlces oranges", dict(base="ripples", c1="orange")),
    ("fr", "un gros laser vert de haut en bas", dict(base="none", o={"scanner": "green"})),
    ("fr", "halloween", dict(base="plasma", c1="orange")),
    # ----------------------------------------------------------------- english
    ("en", "golden stars over a breathing navy wave",
     dict(base="wave", c1="navy", motion="breathe", o={"stars": "gold"})),
    ("en", "campfire", dict(base="flames", c1="orange", o={"sparks": "gold"})),
    ("en", "can you make a slow purple plasma", dict(base="plasma", c1="purple", speed="slow", o={})),
    ("en", "green rain on black", dict(base="none", o={"rain": "green"}, bg="black")),
    ("en", "red police lights", dict(base="gradient", c1="red", motion="strobe")),
    ("en", "northern lights with a few fireflies", dict(base="veils", c1="green", o={"fireflies": None})),
    ("en", "pink and orange gradient pulsing", dict(base="gradient", c1="pink", motion="pulse")),
    ("en", "fast rainbow spiral with lightning",
     dict(base="spiral", rainbow="yes", speed="fast", o={"lightning": None})),
    ("en", "teal ripples and white bubbles", dict(base="ripples", c1="turquoise", o={"bubbles": "white"})),
    ("en", "cyan rain over purple plasma", dict(base="plasma", c1="purple", o={"rain": "cyan"})),
    ("en", "a white comet from left to right", dict(base="none", o={"comet": "white"}, odir="left_right")),
    ("en", "static blue", dict(base="solid", c1="blue", o={})),
    ("en", "blinking red", dict(base="solid", c1="red", motion="strobe")),
    ("en", "ocean", dict(base="wave", c1="blue")),
    ("en", "lava lamp", dict(base="plasma", c1="orange", o={"bubbles": None})),
    ("en", "deep space with lots of stars", dict(base="plasma", c1="purple", o={"stars": None})),
    ("en", "matrix", dict(base="none", o={"rain": "lime"}, bg="black")),
    ("en", "sunset vibes", dict(base="gradient", c1="orange")),
    ("en", "candle", dict(base="solid", c1="amber", motion="flicker")),
    ("en", "lime bubbles on a dark background", dict(base="none", o={"bubbles": "lime"}, bg="dark")),
    ("en", "very fast strobe", dict(base="solid", motion="strobe", speed="very_fast")),
    ("en", "a gentle blue and purple wave from top to bottom",
     dict(base="wave", c1="blue", speed="slow", dir="top_bottom")),
    ("en", "pastel cotton candy", dict(base="plasma", c1="pastel_pink")),
    ("en", "flames in purple and pink", dict(base="flames", c1="purple")),
    ("en", "sparks everywhere", dict(base="none", o={"sparks": None})),
    ("en", "christmas", dict(base="wave", c1="red", o={"stars": "gold"})),
    ("en", "Thunderstorm", dict(base="none", o={"lightning": None, "rain": None})),
    ("en", "i want golden fireflies floating over a dark green background",
     dict(base="none", o={"fireflies": "gold"}, bg="dark_green")),
    ("en", "hypnotic", dict(base="spiral", rainbow="yes")),
    ("en", "slow yellow scanner", dict(base="none", o={"scanner": "yellow"})),
    # ----------------------------------------------------------------- deutsch
    ("de", "goldene Sterne über einer atmenden dunkelblauen Welle",
     dict(base="wave", c1="navy", motion="breathe", o={"stars": "gold"})),
    ("de", "Lagerfeuer", dict(base="flames", c1="orange", o={"sparks": "gold"})),
    ("de", "langsames lila Plasma", dict(base="plasma", c1="purple", speed="slow", o={})),
    ("de", "grüner Regen auf schwarzem Hintergrund", dict(base="none", o={"rain": "green"}, bg="black")),
    ("de", "rot pulsierend", dict(base="solid", c1="red", motion="pulse")),
    ("de", "Nordlichter", dict(base="veils", c1="green")),
    ("de", "ein Farbverlauf in Pink und Orange", dict(base="gradient", c1="pink")),
    ("de", "schnelle Spirale in Regenbogenfarben mit Blitzen",
     dict(base="spiral", rainbow="yes", speed="fast", o={"lightning": None})),
    ("de", "türkise Kreise und weiße Blasen", dict(base="ripples", c1="turquoise", o={"bubbles": "white"})),
    ("de", "cyanfarbener Regen über violettem Plasma", dict(base="plasma", c1="purple", o={"rain": "cyan"})),
    ("de", "ein weißer Komet von links nach rechts", dict(base="none", o={"comet": "white"}, odir="left_right")),
    ("de", "statisches Blau", dict(base="solid", c1="blue", o={})),
    ("de", "blinkendes Rot", dict(base="solid", c1="red", motion="strobe")),
    ("de", "Ozean", dict(base="wave", c1="blue")),
    ("de", "Lavalampe", dict(base="plasma", c1="orange", o={"bubbles": None})),
    ("de", "Weltraum mit vielen Sternen", dict(base="plasma", c1="purple", o={"stars": None})),
    ("de", "Matrix", dict(base="none", o={"rain": "lime"}, bg="black")),
    ("de", "Sonnenuntergang", dict(base="gradient", c1="orange")),
    ("de", "Kerze", dict(base="solid", c1="amber", motion="flicker")),
    ("de", "limettengrüne Blasen auf dunklem Hintergrund", dict(base="none", o={"bubbles": "lime"}, bg="dark")),
    ("de", "sehr schnelles Stroboskop", dict(base="solid", motion="strobe", speed="very_fast")),
    ("de", "eine sanfte blaue und lila Welle von oben nach unten",
     dict(base="wave", c1="blue", speed="slow", dir="top_bottom")),
    ("de", "Zuckerwatte", dict(base="plasma", c1="pastel_pink")),
    ("de", "Flammen in Lila und Rosa", dict(base="flames", c1="purple")),
    ("de", "überall Funken", dict(base="none", o={"sparks": None})),
    ("de", "Weihnachten", dict(base="wave", c1="red", o={"stars": "gold"})),
    ("de", "Gewitter", dict(base="none", o={"lightning": None, "rain": None})),
    ("de", "ich möchte goldene Glühwürmchen auf dunkelgrünem Hintergrund",
     dict(base="none", o={"fireflies": "gold"}, bg="dark_green")),
    ("de", "hypnotisch", dict(base="spiral", rainbow="yes")),
    ("de", "langsamer gelber Scanner", dict(base="none", o={"scanner": "yellow"})),
    # ----------------------------------------------------------------- español
    ("es", "estrellas doradas sobre una ola azul marino que respira",
     dict(base="wave", c1="navy", motion="breathe", o={"stars": "gold"})),
    ("es", "fogata", dict(base="flames", c1="orange", o={"sparks": "gold"})),
    ("es", "un plasma morado lento", dict(base="plasma", c1="purple", speed="slow", o={})),
    ("es", "lluvia verde sobre fondo negro", dict(base="none", o={"rain": "green"}, bg="black")),
    ("es", "rojo que late", dict(base="solid", c1="red", motion="pulse")),
    ("es", "aurora boreal", dict(base="veils", c1="green")),
    ("es", "degradado rosa y naranja de izquierda a derecha", dict(base="gradient", c1="pink", dir="left_right")),
    ("es", "espiral arcoíris rápida con relámpagos",
     dict(base="spiral", rainbow="yes", speed="fast", o={"lightning": None})),
    ("es", "ondas turquesa y burbujas blancas", dict(base="ripples", c1="turquoise", o={"bubbles": "white"})),
    ("es", "lluvia cian sobre plasma violeta", dict(base="plasma", c1="purple", o={"rain": "cyan"})),
    ("es", "un cometa blanco de izquierda a derecha", dict(base="none", o={"comet": "white"}, odir="left_right")),
    ("es", "azul estático", dict(base="solid", c1="blue", o={})),
    ("es", "rojo parpadeante", dict(base="solid", c1="red", motion="strobe")),
    ("es", "océano", dict(base="wave", c1="blue")),
    ("es", "lámpara de lava", dict(base="plasma", c1="orange", o={"bubbles": None})),
    ("es", "espacio con muchas estrellas", dict(base="plasma", c1="purple", o={"stars": None})),
    ("es", "matrix", dict(base="none", o={"rain": "lime"}, bg="black")),
    ("es", "atardecer", dict(base="gradient", c1="orange")),
    ("es", "vela", dict(base="solid", c1="amber", motion="flicker")),
    ("es", "burbujas verde lima sobre fondo oscuro", dict(base="none", o={"bubbles": "lime"}, bg="dark")),
    ("es", "estroboscopio muy rápido", dict(base="solid", motion="strobe", speed="very_fast")),
    ("es", "una ola suave azul y morada de arriba abajo",
     dict(base="wave", c1="blue", speed="slow", dir="top_bottom")),
    ("es", "algodón de azúcar", dict(base="plasma", c1="pastel_pink")),
    ("es", "llamas moradas y rosas", dict(base="flames", c1="purple")),
    ("es", "chispas por todas partes", dict(base="none", o={"sparks": None})),
    ("es", "navidad", dict(base="wave", c1="red", o={"stars": "gold"})),
    ("es", "tormenta", dict(base="none", o={"lightning": None, "rain": None})),
    ("es", "quiero luciérnagas doradas sobre fondo verde oscuro",
     dict(base="none", o={"fireflies": "gold"}, bg="dark_green")),
    ("es", "hipnótico", dict(base="spiral", rainbow="yes")),
    ("es", "escáner amarillo lento", dict(base="none", o={"scanner": "yellow"})),
    # ------------------------------------------------- harder, more natural
    ("fr", "j'aimerais une ambiance calme avec des vagues bleues et violettes qui bougent lentement, et quelques étoiles blanches par-dessus",
     dict(base="wave", c1="blue", speed="slow", o={"stars": "white"})),
    ("fr", "fond noir, pluie rouge rapide et éclairs blancs",
     dict(base="none", o={"rain": "red", "lightning": "white"}, bg="black")),
    ("fr", "un truc qui clignote en vert", dict(base="solid", c1="green", motion="strobe")),
    ("fr", "mets du violet qui bat comme un cœur", dict(base="solid", c1="purple", motion="pulse")),
    ("fr", "des flammes mais en vert", dict(base="flames", c1="green")),
    ("fr", "un ciel de nuit avec des étoiles dorées qui brillent", dict(base="none", o={"stars": "gold"})),
    ("fr", "je veux que ça tourne en spirale rose et violette", dict(base="spiral", c1="pink")),
    ("fr", "une vague qui va de droite à gauche en rouge et blanc",
     dict(base="wave", c1="red", dir="right_left")),
    ("fr", "océan avec des bulles blanches", dict(base="wave", c1="blue", o={"bubbles": "white"})),
    ("fr", "un dégradé rouge et bleu qui change de couleur lentement",
     dict(base="gradient", c1="red", motion="cycle")),
    ("fr", "lumière blanc chaud fixe", dict(base="solid", c1="warm_white")),
    ("fr", "météores oranges qui tombent vite sur fond bleu nuit",
     dict(base="none", o={"comet": "orange"}, bg="navy")),
    ("fr", "des anneaux verts", dict(base="ripples", c1="green")),
    ("fr", "éclairs bleus sur fond violet foncé", dict(base="none", o={"lightning": "blue"}, bg="dark_purple")),
    ("fr", "rose pâle qui respire doucement", dict(base="solid", c1="pastel_pink", motion="breathe")),
    ("en", "something calm: slow blue and purple waves with a few white stars on top",
     dict(base="wave", c1="blue", speed="slow", o={"stars": "white"})),
    ("en", "black background, fast red rain and white lightning",
     dict(base="none", o={"rain": "red", "lightning": "white"}, bg="black")),
    ("en", "make it blink green", dict(base="solid", c1="green", motion="strobe")),
    ("en", "purple that beats like a heart", dict(base="solid", c1="purple", motion="pulse")),
    ("en", "fire but green", dict(base="flames", c1="green")),
    ("en", "night sky with golden stars shining", dict(base="none", o={"stars": "gold"})),
    ("en", "a spinning pink and purple vortex", dict(base="spiral", c1="pink")),
    ("en", "a red and white wave going right to left", dict(base="wave", c1="red", dir="right_left")),
    ("en", "ocean with white bubbles", dict(base="wave", c1="blue", o={"bubbles": "white"})),
    ("en", "a red and blue gradient slowly cycling through colors",
     dict(base="gradient", c1="red", motion="cycle")),
    ("en", "steady warm white light", dict(base="solid", c1="warm_white")),
    ("en", "orange meteors falling fast on a navy sky", dict(base="none", o={"comet": "orange"}, bg="navy")),
    ("en", "green rings", dict(base="ripples", c1="green")),
    ("en", "blue lightning on a dark purple background",
     dict(base="none", o={"lightning": "blue"}, bg="dark_purple")),
    ("en", "soft pastel pink breathing", dict(base="solid", c1="pastel_pink", motion="breathe")),
    ("de", "etwas Ruhiges: langsame blaue und lila Wellen mit ein paar weißen Sternen darüber",
     dict(base="wave", c1="blue", speed="slow", o={"stars": "white"})),
    ("de", "schwarzer Hintergrund, schneller roter Regen und weiße Blitze",
     dict(base="none", o={"rain": "red", "lightning": "white"}, bg="black")),
    ("de", "grün blinkend", dict(base="solid", c1="green", motion="strobe")),
    ("de", "Lila, das wie ein Herz schlägt", dict(base="solid", c1="purple", motion="pulse")),
    ("de", "Feuer, aber grün", dict(base="flames", c1="green")),
    ("de", "Nachthimmel mit leuchtenden goldenen Sternen", dict(base="none", o={"stars": "gold"})),
    ("de", "ein Strudel in Pink und Lila", dict(base="spiral", c1="pink")),
    ("de", "eine rot-weiße Welle von rechts nach links", dict(base="wave", c1="red", dir="right_left")),
    ("de", "Meer mit weißen Blasen", dict(base="wave", c1="blue", o={"bubbles": "white"})),
    ("de", "warmweißes, ruhiges Licht", dict(base="solid", c1="warm_white")),
    ("de", "orange Meteore, die schnell über einen nachtblauen Himmel fallen",
     dict(base="none", o={"comet": "orange"}, bg="navy")),
    ("de", "grüne Ringe", dict(base="ripples", c1="green")),
    ("de", "zartrosa atmend", dict(base="solid", c1="pastel_pink", motion="breathe")),
    ("es", "algo tranquilo: olas azules y moradas lentas con unas pocas estrellas blancas encima",
     dict(base="wave", c1="blue", speed="slow", o={"stars": "white"})),
    ("es", "fondo negro, lluvia roja rápida y relámpagos blancos",
     dict(base="none", o={"rain": "red", "lightning": "white"}, bg="black")),
    ("es", "que parpadee en verde", dict(base="solid", c1="green", motion="strobe")),
    ("es", "morado que late como un corazón", dict(base="solid", c1="purple", motion="pulse")),
    ("es", "fuego pero verde", dict(base="flames", c1="green")),
    ("es", "cielo nocturno con estrellas doradas que brillan", dict(base="none", o={"stars": "gold"})),
    ("es", "un remolino rosa y morado", dict(base="spiral", c1="pink")),
    ("es", "una ola roja y blanca de derecha a izquierda", dict(base="wave", c1="red", dir="right_left")),
    ("es", "mar con burbujas blancas", dict(base="wave", c1="blue", o={"bubbles": "white"})),
    ("es", "luz blanca cálida fija", dict(base="solid", c1="warm_white")),
    ("es", "meteoros naranjas que caen rápido sobre un cielo azul marino",
     dict(base="none", o={"comet": "orange"}, bg="navy")),
    ("es", "anillos verdes", dict(base="ripples", c1="green")),
    ("es", "rosa pastel que respira suavemente", dict(base="solid", c1="pastel_pink", motion="breathe")),
    # ------------------------------------------------------ 4.4 themes (new)
    ("fr", "drapeau français", dict(base="gradient", c1="blue")),
    ("en", "italian flag", dict(base="gradient", c1="green")),
    ("de", "deutsche Flagge", dict(base="gradient", c1="black")),
    ("es", "bandera de españa", dict(base="gradient", c1="red")),
    ("fr", "une piscine", dict(base="ripples", c1="cyan")),
    ("en", "waterfall", dict(base="veils", c1="cyan", o={"rain": "white"})),
    ("de", "Wasserfall", dict(base="veils", c1="cyan", o={"rain": "white"})),
    ("es", "piscina", dict(base="ripples", c1="cyan")),
    ("fr", "bioluminescence", dict(base="wave", c1="navy", o={"fireflies": "cyan"})),
    ("en", "arcade", dict(base="wave", c1="magenta", o={"comet": "yellow"})),
    ("de", "Irland", dict(base="wave", c1="green")),
    ("es", "bioluminiscencia", dict(base="wave", c1="navy", o={"fireflies": "cyan"})),
]


def load(path):
    raw = open(path, "rb").read()
    if path.endswith(".z"):
        raw = zlib.decompress(raw)
    assert raw[:4] == b"TXAI"
    n = struct.unpack("<I", raw[4:8])[0]
    header = json.loads(raw[8:8 + n])
    off = 8 + n
    tensors = {}
    for t in header["tensors"]:
        shape = t["shape"]
        size = int(np.prod(shape))
        if t["dtype"] == "i8":
            cols = shape[-1]
            scale = np.frombuffer(raw, "<f4", cols, off)
            off += 4 * cols
            q = np.frombuffer(raw, np.int8, size, off).reshape(shape)
            off += size
            tensors[t["name"]] = q.astype(np.float32) * scale
        else:
            tensors[t["name"]] = np.frombuffer(raw, "<f4", size, off).reshape(shape).copy()
            off += 4 * size
    return header, tensors


def predict(header, t, text):
    import unicodedata
    from math import erf, sqrt
    dims = header["dims"]
    d, layers, nh, max_len = dims["d"], dims["layers"], dims["heads"], dims["max_len"]
    index = {c: i + 2 for i, c in enumerate(header["chars"])}
    text = unicodedata.normalize("NFC", text).lower()
    ids = [index.get(c, 1) for c in text][:max_len]
    if not ids:
        return None
    h = t["tok"][ids] + t["pos"][: len(ids)]
    dk = d // nh
    verf = np.vectorize(erf)

    def ln(x, g, b):
        m = x.mean(-1, keepdims=True)
        v = ((x - m) ** 2).mean(-1, keepdims=True)
        return (x - m) / np.sqrt(v + 1e-5) * g + b

    for i in range(layers):
        y = ln(h, t[f"l{i}.ln1.g"], t[f"l{i}.ln1.b"])
        qkv = y @ t[f"l{i}.qkv.w"] + t[f"l{i}.qkv.b"]
        q, k, v = np.split(qkv, 3, axis=-1)
        q = q.reshape(-1, nh, dk).transpose(1, 0, 2)
        k = k.reshape(-1, nh, dk).transpose(1, 0, 2)
        v = v.reshape(-1, nh, dk).transpose(1, 0, 2)
        a = q @ k.transpose(0, 2, 1) / sqrt(dk)
        a = np.exp(a - a.max(-1, keepdims=True))
        a /= a.sum(-1, keepdims=True)
        o = (a @ v).transpose(1, 0, 2).reshape(-1, d)
        h = h + o @ t[f"l{i}.out.w"] + t[f"l{i}.out.b"]
        y = ln(h, t[f"l{i}.ln2.g"], t[f"l{i}.ln2.b"])
        z = y @ t[f"l{i}.ff1.w"] + t[f"l{i}.ff1.b"]
        z = 0.5 * z * (1 + verf(z / sqrt(2)))
        h = h + z @ t[f"l{i}.ff2.w"] + t[f"l{i}.ff2.b"]
    h = ln(h, t["ln_f.g"], t["ln_f.b"])
    out = {}
    for o in header["outputs"]:
        n = o["name"]
        s = h @ t[f"h.{n}.query"] / sqrt(d)
        w = np.exp(s - s.max())
        w /= w.sum()
        pooled = (w[:, None] * h).sum(0)
        logits = pooled @ t[f"h.{n}.w"] + t[f"h.{n}.b"]
        out[n] = o["classes"][int(logits.argmax())]
    return out


def check(p, exp):
    """List of (check, ok, got)."""
    res = []
    if "base" in exp:
        res.append(("base", p["base"] == exp["base"], p["base"]))
    if "c1" in exp:
        want = exp["c1"] if isinstance(exp["c1"], list) else [exp["c1"]]
        res.append(("c1", p["base_c1"] in want and p["base_rainbow"] == "no", p["base_c1"]))
    if "rainbow" in exp:
        res.append(("rainbow", p["base_rainbow"] == exp["rainbow"], p["base_rainbow"]))
    if "motion" in exp:
        res.append(("motion", p["motion"] == exp["motion"], p["motion"]))
    if "speed" in exp:
        res.append(("speed", p["base_speed"] == exp["speed"], p["base_speed"]))
    if "dir" in exp:
        res.append(("dir", p["base_dir"] == exp["dir"], p["base_dir"]))
    if "o" in exp:
        got = {p[f"o{n}"]: (None if p[f"o{n}_rainbow"] == "yes" else p[f"o{n}_c"])
               for n in (1, 2) if p[f"o{n}"] != "none"}
        res.append(("patterns", set(got) == set(exp["o"]), sorted(got)))
        for kind, col in exp["o"].items():
            if col is not None and kind in got:
                res.append((f"{kind} colour", got[kind] == col, got[kind]))
    if "odir" in exp:
        res.append(("pattern dir", p["o1_dir"] == exp["odir"], p["o1_dir"]))
    if "bg" in exp:
        res.append(("bg", p["bg"] == exp["bg"], p["bg"]))
    return res


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "model.txai"
    header, t = load(path)
    by_lang = {}
    misses = []
    for lang, text, exp in CASES:
        p = predict(header, t, text)
        res = check(p, exp)
        ok = all(r[1] for r in res)
        s = by_lang.setdefault(lang, [0, 0, 0, 0])
        s[0] += ok
        s[1] += 1
        s[2] += sum(r[1] for r in res)
        s[3] += len(res)
        if not ok:
            misses.append((lang, text, [(r[0], r[2]) for r in res if not r[1]]))
    tot = [sum(v[i] for v in by_lang.values()) for i in range(4)]
    for lang, (a, n, c, k) in by_lang.items():
        print(f"{lang}: {a}/{n} descriptions entirely right, {c}/{k} checks ({100 * c / k:.0f} %)")
    print(f"all: {tot[0]}/{tot[1]} descriptions, {tot[2]}/{tot[3]} checks ({100 * tot[2] / tot[3]:.0f} %)")
    if "-v" in sys.argv:
        for m in misses:
            print("  miss", m)


if __name__ == "__main__":
    main()
