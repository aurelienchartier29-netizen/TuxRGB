"""Spanish words for `gen.py`: a layer of a composition said in Spanish.

Spanish works like French here: the colour and the other adjectives come
after the noun and agree with it (gender and number: forms ms, fs, mp,
fp), patterns take a relative clause ("estrellas doradas que brillan
lentamente"), a quantity comes before a plural noun ("muchas burbujas").
"""

import random

FI = {"ms": 0, "fs": 1, "mp": 2, "fp": 3}


def _adj(ms, fs=None, mp=None, fp=None):
    """Forms of an adjective: rojo → roja, rojos, rojas; azul → azules."""
    if fs is None:
        fs = ms[:-1] + "a" if ms.endswith("o") else ms
    if mp is None:
        mp = ms + "s" if ms[-1] in "aeiouáéó" else ms + "es"
    if fp is None:
        fp = fs + "s" if fs[-1] in "aeiouáéó" else fs + "es"
    return (ms, fs, mp, fp)


def _inv(word):
    return (word, word, word, word)


# id → forms of each way to say it (several = synonyms).
COLORS = {
    "red": [_adj("rojo"), _adj("rojo")],
    "dark_red": [_inv("rojo oscuro"), _inv("rojo intenso"), _inv("rojo sangre")],
    "burgundy": [_inv("burdeos"), _adj("granate"), _inv("rojo vino")],
    "pink": [_inv("rosa"), _adj("rosado"), _inv("rosa")],
    "pastel_pink": [_inv("rosa pastel"), _inv("rosa claro"), _inv("rosa bebé")],
    "magenta": [_inv("magenta"), _inv("fucsia")],
    "purple": [_adj("morado"), _inv("violeta"), _adj("púrpura", "púrpura", "púrpuras", "púrpuras")],
    "dark_purple": [_inv("morado oscuro"), _inv("violeta oscuro"), _inv("púrpura oscuro")],
    "lavender": [_inv("lavanda"), _inv("lila")],
    "indigo": [_inv("índigo"), _inv("añil")],
    "blue": [_adj("azul"), _adj("azul")],
    "navy": [_inv("azul marino"), _inv("azul noche"), _inv("azul medianoche")],
    "sky_blue": [_inv("azul cielo"), _adj("celeste"), _inv("azul claro")],
    "ice_blue": [_inv("azul hielo"), _inv("azul glaciar")],
    "cyan": [_inv("cian"), _inv("aguamarina")],
    "turquoise": [_inv("turquesa"), _inv("verde azulado")],
    "green": [_adj("verde"), _adj("verde")],
    "dark_green": [_inv("verde oscuro"), _inv("verde bosque")],
    "mint": [_inv("verde menta"), _inv("menta")],
    "lime": [_inv("verde lima"), _inv("lima"), _inv("verde neón"), _inv("verde tóxico")],
    "yellow": [_adj("amarillo"), _adj("amarillo")],
    "gold": [_adj("dorado"), _inv("oro")],
    "amber": [_inv("ámbar")],
    "orange": [_inv("naranja"), _adj("anaranjado"), _adj("naranja", "naranja", "naranjas", "naranjas")],
    "coral": [_inv("coral"), _inv("salmón")],
    "peach": [_inv("melocotón"), _inv("durazno")],
    "copper": [_adj("cobrizo"), _inv("cobre"), _inv("bronce")],
    "brown": [_adj("marrón", "marrón", "marrones", "marrones"), _inv("café"), _inv("chocolate")],
    "white": [_adj("blanco"), _adj("blanco")],
    "warm_white": [_inv("blanco cálido"), _inv("blanco suave")],
    "cool_white": [_inv("blanco frío"), _inv("luz de día")],
    "silver": [_adj("plateado"), _inv("plata")],
    "black": [_adj("negro")],
    "night": [_inv("azul muy oscuro"), _inv("noche"), _inv("cielo nocturno")],
    "deep_purple_bg": [_inv("morado muy oscuro"), _inv("violeta muy oscuro")],
    "deep_red_bg": [_inv("rojo muy oscuro"), _inv("carmesí oscuro")],
    "deep_green_bg": [_inv("verde muy oscuro"), _inv("bosque oscuro")],
    "dark": [_adj("oscuro"), _inv("oscuridad")],
}


def color(cid, form="ms"):
    return random.choice(COLORS[cid])[FI[form]]


def join(items):
    if len(items) == 1:
        return items[0]
    return ", ".join(items[:-1]) + " y " + items[-1]


BASE_NOUNS = {
    "solid": [("color sólido", "ms", ["un", ""]), ("color fijo", "ms", ["un", ""]), ("luz fija", "fs", ["una", ""]),
              ("color estático", "ms", ["un", ""]), ("luz continua", "fs", ["una", ""]),
              ("color liso", "ms", ["un", ""])],
    "gradient": [("degradado", "ms", ["un", "el", ""]), ("degradado de colores", "ms", ["un", ""]),
                 ("difuminado", "ms", ["un", ""]), ("transición de colores", "fs", ["una", ""])],
    "wave": [("ola", "fs", ["una", ""]), ("olas", "fp", ["unas", ""]), ("ondulación", "fs", ["una", ""]),
             ("oleaje", "ms", ["un", ""])],
    "plasma": [("plasma", "ms", ["un", ""]), ("nubes", "fp", ["unas", ""]), ("colores líquidos", "mp", [""]),
               ("fluido", "ms", ["un", ""])],
    "flames": [("llamas", "fp", ["unas", ""]), ("fuego", "ms", ["un", ""]), ("llamarada", "fs", ["una", ""])],
    "veils": [("velos", "mp", ["unos", ""]), ("cortinas de luz", "fp", ["unas", ""]),
              ("velos de luz", "mp", ["unos", ""])],
    "ripples": [("ondas", "fp", ["unas", ""]), ("ondas circulares", "fp", ["unas", ""]),
                ("círculos", "mp", ["unos", ""]), ("anillos", "mp", ["unos", ""])],
    "spiral": [("espiral", "fs", ["una", ""]), ("remolino", "ms", ["un", ""]), ("vórtice", "ms", ["un", ""]),
               ("torbellino", "ms", ["un", ""])],
}

OVERLAY_NOUNS = {
    "stars": [("estrellas", "fp"), ("purpurina", "fs"), ("destellos", "mp"), ("puntos brillantes", "mp")],
    "rain": [("lluvia", "fs"), ("gotas", "fp"), ("gotas de lluvia", "fp"), ("gotitas", "fp")],
    "comet": [("cometa", "ms"), ("cometas", "mp"), ("estrella fugaz", "fs"), ("estrellas fugaces", "fp"),
              ("meteoro", "ms"), ("meteoros", "mp")],
    "scanner": [("escáner", "ms"), ("haz", "ms"), ("láser", "ms"), ("barrido", "ms"), ("barra de luz", "fs")],
    "fireflies": [("luciérnagas", "fp"), ("orbes", "mp"), ("partículas", "fp"), ("luces flotantes", "fp"),
                  ("fuegos fatuos", "mp")],
    "bubbles": [("burbujas", "fp"), ("burbujas de colores", "fp")],
    "lightning": [("relámpagos", "mp"), ("rayos", "mp"), ("centellas", "fp")],
    "sparks": [("chispas", "fp"), ("confeti", "ms"), ("chispazos", "mp")],
}

OVERLAY_VERBS = {
    "stars": [("que brilla", "que brillan"), ("que centellea", "que centellean")],
    "rain": [("que cae", "que caen"), ("que gotea", "que gotean")],
    "comet": [("que cruza", "que cruzan"), ("que pasa", "que pasan"), ("que vuela", "que vuelan")],
    "scanner": [("que barre", "que barren"), ("que va y viene", "que van y vienen")],
    "fireflies": [("que flota", "que flotan"), ("que vuela", "que vuelan"), ("que revolotea", "que revolotean")],
    "bubbles": [("que aparece", "que aparecen"), ("que crece", "que crecen"), ("que estalla", "que estallan")],
    "lightning": [("que cae", "que caen"), ("que golpea", "que golpean")],
    "sparks": [("que chisporrotea", "que chisporrotean"), ("que salta", "que saltan")],
}

# Motion: relative clauses (singular, plural) or invariable words; words
# for the motion alone.
MOTION_WORDS = {
    "breathe": ([("que respira", "que respiran"), "en respiración",
                 ("que se enciende y se apaga", "que se encienden y se apagan")],
                ["respiración", "efecto respiración", "luz que respira"]),
    "pulse": ([("que late", "que laten"), ("que pulsa", "que pulsan"), "como un latido", "como un corazón",
               ("que palpita", "que palpitan")],
              ["pulso", "latido", "pulsación", "latido de corazón"]),
    "flicker": ([("que titila", "que titilan"), ("que tiembla", "que tiemblan"), "como una vela",
                 "como la llama de una vela"],
                ["titileo", "luz de vela", "parpadeo de vela"]),
    "strobe": ([("que parpadea", "que parpadean"), ("parpadeante", "parpadeantes"), ("que destella", "que destellan"),
                "en estroboscopio", ("intermitente", "intermitentes")],
               ["estroboscopio", "parpadeo", "luz estroboscópica", "estrobo"]),
    "cycle": ([("que cambia de color", "que cambian de color"), "en ciclo de colores",
               ("que alterna los colores", "que alternan los colores"),
               ("que pasa por todos los colores", "que pasan por todos los colores")],
              ["ciclo de colores", "cambio de colores", "colores cambiantes"]),
}
# "que parpadee en verde": a motion asked for with a verb.
MOTION_VERBS = {"breathe": "respire", "pulse": "late", "flicker": "titile", "strobe": "parpadee",
                "cycle": "cambie de color"}

SPEED_WORDS = {
    "very_slow": (["muy lentamente", "muy despacio", "a cámara lenta", "muy suavemente"],
                  [_adj("muy lento"), _adj("lentísimo")]),
    "slow": (["lentamente", "despacio", "suavemente", "tranquilamente"],
             [_adj("lento"), _adj("suave"), _adj("tranquilo"), _adj("calmado")]),
    "normal": (["a velocidad normal", "a velocidad media"], []),
    "fast": (["rápidamente", "rápido", "deprisa"],
             [_adj("rápido"), _adj("enérgico"), _adj("dinámico"), _adj("veloz", "veloz", "veloces", "veloces")]),
    "very_fast": (["muy rápido", "a toda velocidad", "rapidísimo", "muy deprisa"],
                  [_adj("muy rápido"), _adj("frenético"), _adj("rapidísimo")]),
}

# Quantities: before the noun (masculine, feminine), after it (forms).
AMOUNT_WORDS = {
    "low": ((["unos pocos", "algunos", "pocos"], ["unas pocas", "algunas", "pocas"]),
            [_adj("escaso"), _adj("discreto"), _adj("disperso")]),
    "high": ((["muchos", "un montón de", "montones de", "muchísimos"],
              ["muchas", "un montón de", "montones de", "muchísimas"]),
             [_adj("denso"), _adj("intenso"), _adj("abundante")]),
}
AMOUNT_AFTER = {"low": ["aquí y allá", "de vez en cuando"], "high": ["por todas partes", "por todos lados"]}

SIZE_WORDS = {
    "small": [_adj("pequeño"), _adj("diminuto"), _adj("fino")],
    "large": [_adj("grande", "grande", "grandes", "grandes"), _adj("enorme", "enorme", "enormes", "enormes"),
              _adj("gigante", "gigante", "gigantes", "gigantes")],
}

DIRECTION_WORDS = {
    "left_right": ["de izquierda a derecha", "hacia la derecha"],
    "right_left": ["de derecha a izquierda", "hacia la izquierda"],
    "top_bottom": ["de arriba abajo", "hacia abajo", "de arriba a abajo"],
    "bottom_top": ["de abajo arriba", "hacia arriba", "de abajo hacia arriba"],
    "diagonal": ["en diagonal"],
    "center": ["desde el centro", "del centro hacia fuera", "desde el medio"],
}

RAINBOW = (_adj("multicolor", "multicolor", "multicolores", "multicolores"),
           ["arcoíris", "de todos los colores", "con los colores del arcoíris", "arco iris"])

PREFIX = ["", "", "", "", "quiero", "me gustaría", "hazme", "crea", "un efecto", "pon", "ambiente", "dame",
          "un efecto con", "algo como", "una iluminación", "puedes hacer", "quiero un efecto de"]
SUFFIX = ["", "", "", " por favor", " porfa", " para mi setup", " para mi pc", "!", "..."]
SOLID_WORDS = [_adj("estático"), _adj("fijo"), _adj("sólido"), _adj("liso")]


def plural(form):
    return form in ("mp", "fp")


def layer(noun, form, articles, colors=None, rainbow=False, speed=None, amount=None, size=None,
          direction=None, motion=None, verbs=()):
    """A layer in Spanish (see `gen.fr_layer`, same order)."""
    fi = FI[form]
    if articles:
        head = random.choice(articles)
    else:
        head = random.choice([{"ms": "un", "fs": "una", "mp": "unos", "fp": "unas"}[form], ""])
    core = noun
    size_after = None
    if size:
        w = random.choice(SIZE_WORDS[size])[fi]
        if random.random() < 0.3:
            core = w + " " + core  # "pequeñas estrellas"
        else:
            size_after = w
    if amount and plural(form) and random.random() < 0.8:
        words = AMOUNT_WORDS[amount][0][1 if form == "fp" else 0]
        core = random.choice(words) + " " + core
        head = ""
        amount = None
    parts = [head, core] if head else [core]
    if size_after:
        parts.append(size_after)
    if colors:
        if random.random() < 0.75:
            parts.append(join([color(c, form) for c in colors]))
        else:
            parts.append(random.choice(["en ", "de color "]) + join([color(c) for c in colors]))
    if rainbow:
        if random.random() < 0.5:
            parts.append(RAINBOW[0][fi])
        else:
            parts.append(random.choice(RAINBOW[1]))
    if amount:
        if random.random() < 0.5:
            parts.append(random.choice(AMOUNT_WORDS[amount][1])[fi])
        else:
            parts.append(random.choice(AMOUNT_AFTER[amount]))
    verb = None
    if motion:
        m = random.choice(MOTION_WORDS[motion][0])
        verb = m[1 if plural(form) else 0] if isinstance(m, tuple) else m
    elif verbs and random.random() < 0.45:
        verb = random.choice(verbs)[1 if plural(form) else 0]
    if speed:
        adverbs, adjectives = SPEED_WORDS[speed]
        if verb and (random.random() < 0.75 or not adjectives):
            parts.append(verb)
            parts.append(random.choice(adverbs))
            verb = None
        elif adjectives and random.random() < 0.7:
            parts.append(random.choice(adjectives)[fi])
        else:
            parts.append(random.choice(adverbs))
    if verb:
        parts.append(verb)
    if direction:
        parts.append(random.choice(DIRECTION_WORDS[direction]))
    return " ".join(p for p in parts if p)
