"""What the TuxRGB effect model knows: its outputs (a composition) and the
colours it can name.

A composition is TuxRGB's "Composition" effect: a background, a base layer
(a solid colour, a gradient, waves, plasma, flames, veils, ripples or a
spiral) with a motion (breathing, pulse, flicker, strobe, colour cycle),
and up to two patterns drawn over it (stars, rain, comets, a scanner,
fireflies, bubbles, lightning, sparks), each with its colours, speed,
quantity, size and direction. The model chooses one value per *head*;
`crates/tuxrgb/src/ai/design.rs` turns them into the effect's settings.
The engine draws it like any other effect (no generated code).
"""

# Layers of a composition (in the order of the effect's choices).
BASES = ["none", "solid", "gradient", "wave", "plasma", "flames", "veils", "ripples", "spiral"]
MOTIONS = ["none", "breathe", "pulse", "flicker", "strobe", "cycle"]
OVERLAYS = ["none", "stars", "rain", "comet", "scanner", "fireflies", "bubbles", "lightning", "sparks"]

SPEEDS = ["very_slow", "slow", "normal", "fast", "very_fast"]
AMOUNTS = ["low", "medium", "high"]
SIZES = ["small", "medium", "large"]
DIRECTIONS = ["auto", "left_right", "right_left", "top_bottom", "bottom_top",
              "diagonal", "center"]

# id: (rgb, French forms {ms, fs, mp, fp}, English names). Forms are used
# for agreement ("des étoiles dorées", "un fond doré"); several English
# names are synonyms.
def _inv(word):
    return {"ms": word, "fs": word, "mp": word, "fp": word}


def _adj(ms, fs=None, mp=None, fp=None):
    fs = fs or ms + "e"
    return {"ms": ms, "fs": fs, "mp": mp or ms + "s", "fp": fp or fs + "s"}


COLORS = {
    "red":          ((255, 16, 16),   _adj("rouge", "rouge"), ["red", "crimson", "scarlet"]),
    "dark_red":     ((130, 0, 0),     _inv("rouge foncé"), ["dark red", "deep red", "blood red"]),
    "burgundy":     ((90, 0, 24),     _inv("bordeaux"), ["burgundy", "wine red", "maroon"]),
    "pink":         ((255, 60, 160),  _adj("rose", "rose"), ["pink"]),
    "pastel_pink":  ((255, 150, 200), _inv("rose pâle"), ["pastel pink", "light pink", "baby pink"]),
    "magenta":      ((255, 0, 200),   _adj("magenta", "magenta"), ["magenta", "fuchsia", "hot pink"]),
    "purple":       ((140, 40, 255),  _adj("violet", "violette"), ["purple", "violet"]),
    "dark_purple":  ((60, 0, 140),    _inv("violet foncé"), ["dark purple", "deep purple"]),
    "lavender":     ((175, 135, 255), _inv("lavande"), ["lavender", "lilac"]),
    "indigo":       ((75, 0, 210),    _inv("indigo"), ["indigo"]),
    "blue":         ((20, 60, 255),   _adj("bleu", "bleue"), ["blue"]),
    "navy":         ((8, 14, 70),     _inv("bleu nuit"), ["navy", "navy blue", "midnight blue"]),
    "sky_blue":     ((80, 180, 255),  _inv("bleu ciel"), ["sky blue", "light blue", "baby blue"]),
    "ice_blue":     ((165, 225, 255), _inv("bleu glacier"), ["ice blue", "icy blue", "frost blue"]),
    "cyan":         ((0, 230, 255),   _adj("cyan", "cyan"), ["cyan", "aqua"]),
    "turquoise":    ((0, 220, 185),   _adj("turquoise", "turquoise"), ["turquoise", "teal"]),
    "green":        ((20, 230, 60),   _adj("vert", "verte"), ["green"]),
    "dark_green":   ((0, 95, 30),     _inv("vert foncé"), ["dark green", "forest green", "deep green"]),
    "mint":         ((110, 255, 185), _inv("vert menthe"), ["mint", "mint green"]),
    "lime":         ((165, 255, 0),   _inv("vert citron"), ["lime", "lime green", "toxic green", "neon green"]),
    "yellow":       ((255, 225, 0),   _adj("jaune", "jaune"), ["yellow"]),
    "gold":         ((255, 170, 20),  _adj("doré", "dorée"), ["gold", "golden"]),
    "amber":        ((255, 130, 0),   _inv("ambre"), ["amber"]),
    "orange":       ((255, 85, 0),    _inv("orange"), ["orange"]),
    "coral":        ((255, 90, 70),   _inv("corail"), ["coral", "salmon"]),
    "peach":        ((255, 150, 100), _inv("pêche"), ["peach"]),
    "copper":       ((205, 80, 25),   _adj("cuivré", "cuivrée"), ["copper", "bronze"]),
    "brown":        ((120, 50, 10),   _inv("marron"), ["brown", "chocolate"]),
    "white":        ((255, 255, 255), _adj("blanc", "blanche"), ["white"]),
    "warm_white":   ((255, 190, 120), _inv("blanc chaud"), ["warm white", "soft white"]),
    "cool_white":   ((200, 220, 255), _inv("blanc froid"), ["cool white", "cold white", "daylight"]),
    "silver":       ((175, 185, 205), _adj("argenté", "argentée"), ["silver", "silvery"]),
    "black":        ((0, 0, 0),       _adj("noir", "noire"), ["black"]),
    # Dark backgrounds (night skies, embers): what a "fond sombre" becomes.
    "night":        ((4, 6, 26),      _inv("bleu très sombre"), ["night", "dark blue", "night sky"]),
    "deep_purple_bg": ((22, 0, 42),   _inv("violet sombre"), ["dark violet"]),
    "deep_red_bg":  ((26, 0, 2),      _inv("rouge sombre"), ["dark crimson"]),
    "deep_green_bg": ((0, 20, 8),     _inv("vert sombre"), ["dark forest"]),
    "dark":         ((3, 3, 8),       _adj("sombre", "sombre"), ["dark"]),
}

# For a colour named alone, the companions a palette takes (secondary,
# tertiary) and the background it sits on.
COMPANIONS = {
    "red": ("orange", "pink", "deep_red_bg"),
    "dark_red": ("red", "orange", "deep_red_bg"),
    "burgundy": ("red", "pink", "deep_red_bg"),
    "pink": ("magenta", "pastel_pink", "deep_purple_bg"),
    "pastel_pink": ("lavender", "peach", "deep_purple_bg"),
    "magenta": ("purple", "pink", "deep_purple_bg"),
    "purple": ("magenta", "blue", "deep_purple_bg"),
    "dark_purple": ("purple", "indigo", "deep_purple_bg"),
    "lavender": ("pastel_pink", "sky_blue", "deep_purple_bg"),
    "indigo": ("purple", "blue", "night"),
    "blue": ("cyan", "purple", "night"),
    "navy": ("blue", "sky_blue", "night"),
    "sky_blue": ("cyan", "white", "night"),
    "ice_blue": ("cyan", "white", "night"),
    "cyan": ("blue", "turquoise", "night"),
    "turquoise": ("cyan", "green", "night"),
    "green": ("lime", "turquoise", "deep_green_bg"),
    "dark_green": ("green", "lime", "deep_green_bg"),
    "mint": ("turquoise", "white", "deep_green_bg"),
    "lime": ("green", "yellow", "deep_green_bg"),
    "yellow": ("orange", "white", "dark"),
    "gold": ("amber", "warm_white", "dark"),
    "amber": ("orange", "gold", "deep_red_bg"),
    "orange": ("red", "yellow", "deep_red_bg"),
    "coral": ("pink", "peach", "deep_red_bg"),
    "peach": ("coral", "warm_white", "dark"),
    "copper": ("amber", "gold", "deep_red_bg"),
    "brown": ("copper", "amber", "dark"),
    "white": ("cool_white", "silver", "dark"),
    "warm_white": ("gold", "amber", "dark"),
    "cool_white": ("ice_blue", "white", "night"),
    "silver": ("white", "ice_blue", "dark"),
    "black": ("dark", "night", "black"),
    "night": ("navy", "blue", "night"),
    "deep_purple_bg": ("dark_purple", "purple", "deep_purple_bg"),
    "deep_red_bg": ("dark_red", "red", "deep_red_bg"),
    "deep_green_bg": ("dark_green", "green", "deep_green_bg"),
    "dark": ("night", "navy", "dark"),
}

COLOR_IDS = list(COLORS)

NO_YES = ["no", "yes"]


def _overlay(n):
    return {f"o{n}": OVERLAYS, f"o{n}_c": COLOR_IDS, f"o{n}_rainbow": NO_YES,
            f"o{n}_speed": SPEEDS, f"o{n}_amount": AMOUNTS, f"o{n}_size": SIZES,
            f"o{n}_dir": DIRECTIONS}


HEADS = {
    "bg": COLOR_IDS,
    "base": BASES,
    "base_c1": COLOR_IDS,
    "base_c2": COLOR_IDS,
    "base_c3": COLOR_IDS,
    "base_rainbow": NO_YES,
    "base_speed": SPEEDS,
    "base_size": SIZES,
    "base_dir": DIRECTIONS,
    "motion": MOTIONS,
    **_overlay(1),
    **_overlay(2),
}

# Characters the model reads (lower case); anything else is one unknown
# symbol. Index 0 is padding, 1 unknown.
CHARS = ("abcdefghijklmnopqrstuvwxyz0123456789 .,;:!?'\"-()/&+%#"
         "àâäçéèêëîïôöùûüÿœæñáíóúß¿¡")
MAX_LEN = 160
