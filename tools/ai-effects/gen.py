"""Training examples for the TuxRGB effect model: a description (French or
English) and the recipe it asks for.

Descriptions are assembled from themes ("coucher de soleil", "cyberpunk"),
motions ("des étoiles qui scintillent"), colours bound to what they colour
("étoiles dorées sur fond bleu nuit"), speeds, quantities, sizes and
directions, with fillers, missing accents and typos. The recipe follows
fixed rules from what the text says, so the model learns those rules; what
the text leaves open comes from the theme, then from the colours named.
"""

import random
import unicodedata

from vocab import COLORS, COMPANIONS

# --------------------------------------------------------------------------
# Themes: words, effects they suit, palette (c1, c2, c3, background), pace.
# --------------------------------------------------------------------------

def T(fr, en, kinds, pal, speed="normal", amount="medium", size="medium", rainbow=False):
    return dict(fr=fr, en=en, kinds=kinds, pal=pal, speed=speed, amount=amount,
                size=size, rainbow=rainbow)


THEMES = [
    T(["feu", "un feu de cheminée", "brasier", "incendie", "feu de camp"],
      ["fire", "campfire", "fireplace", "blaze", "bonfire"],
      ["fire"], ("orange", "red", "yellow", "deep_red_bg")),
    T(["lave", "volcan", "magma", "coulée de lave"], ["lava", "volcano", "magma", "molten lava"],
      ["plasma", "fire"], ("red", "orange", "amber", "deep_red_bg"), "slow"),
    T(["océan", "mer", "la mer", "plage", "vagues de l'océan"], ["ocean", "sea", "beach", "ocean waves"],
      ["gradient_wave", "aurora", "plasma"], ("blue", "cyan", "turquoise", "night"), "slow"),
    T(["fonds marins", "abysses", "sous l'eau", "sous-marin", "aquarium"],
      ["underwater", "deep sea", "abyss", "aquarium"],
      ["bubbles", "aurora"], ("navy", "turquoise", "cyan", "night"), "slow"),
    T(["forêt", "jungle", "nature", "feuillage", "sous-bois"], ["forest", "jungle", "nature", "leaves", "woods"],
      ["aurora", "plasma", "breathing"], ("dark_green", "green", "lime", "deep_green_bg"), "slow"),
    T(["aurore boréale", "aurore", "lumières du nord", "aurores polaires"],
      ["aurora", "northern lights", "aurora borealis", "polar lights"],
      ["aurora"], ("green", "purple", "turquoise", "night"), "slow"),
    T(["coucher de soleil", "crépuscule", "soleil couchant", "fin de journée"],
      ["sunset", "dusk", "golden hour", "evening sky"],
      ["gradient_wave", "aurora", "plasma"], ("orange", "magenta", "purple", "deep_purple_bg"), "slow"),
    T(["lever de soleil", "aube", "matin"], ["sunrise", "dawn", "morning"],
      ["gradient_wave", "aurora", "breathing"], ("peach", "gold", "pink", "night"), "slow"),
    T(["néon", "cyberpunk", "ville la nuit", "futuriste", "tokyo la nuit"],
      ["neon", "cyberpunk", "neon city", "futuristic", "tokyo at night"],
      ["gradient_wave", "plasma", "scanner", "swirl"], ("magenta", "cyan", "purple", "night")),
    T(["synthwave", "retrowave", "années 80", "rétro"], ["synthwave", "retrowave", "80s", "retro"],
      ["gradient_wave", "plasma", "scanner"], ("magenta", "purple", "orange", "deep_purple_bg")),
    T(["noël", "sapin de noël", "fêtes de fin d'année", "guirlande"],
      ["christmas", "xmas", "christmas tree", "holiday lights"],
      ["starfield", "color_cycle", "gradient_wave"], ("red", "green", "gold", "dark")),
    T(["halloween", "citrouille", "effrayant", "horreur"], ["halloween", "spooky", "pumpkin", "horror"],
      ["breathing", "lightning", "fire"], ("orange", "purple", "lime", "dark")),
    T(["orage", "tempête", "nuit d'orage"], ["storm", "thunderstorm", "stormy night"],
      ["lightning"], ("cool_white", "ice_blue", "purple", "night")),
    T(["espace", "galaxie", "cosmos", "nébuleuse", "univers", "voie lactée"],
      ["space", "galaxy", "cosmos", "nebula", "universe", "milky way"],
      ["starfield", "plasma", "aurora"], ("white", "purple", "blue", "night"), "slow"),
    T(["nuit étoilée", "ciel étoilé", "ciel de nuit"], ["starry night", "starry sky", "night sky"],
      ["starfield"], ("warm_white", "gold", "white", "night"), "slow"),
    T(["pluie", "averse", "jour de pluie", "pluie d'automne"], ["rain", "rainy day", "shower", "drizzle"],
      ["rain"], ("sky_blue", "blue", "cyan", "night")),
    T(["neige", "hiver", "flocons", "blizzard", "tempête de neige"],
      ["snow", "winter", "snowflakes", "blizzard", "snowstorm"],
      ["rain", "starfield"], ("white", "ice_blue", "cool_white", "night"), "slow"),
    T(["glace", "glacier", "banquise", "givre", "gelé"], ["ice", "glacier", "frost", "frozen"],
      ["aurora", "breathing", "gradient_wave"], ("ice_blue", "cyan", "white", "night"), "slow"),
    T(["matrix", "hacker", "code qui tombe"], ["matrix", "hacker", "code rain", "digital rain"],
      ["rain"], ("lime", "green", "dark_green", "black")),
    T(["police", "gyrophare", "sirène", "urgence"], ["police", "siren", "emergency lights", "cop lights"],
      ["color_cycle", "scanner"], ("red", "blue", "blue", "black"), "very_fast"),
    T(["arc-en-ciel", "multicolore", "toutes les couleurs", "rgb", "licorne"],
      ["rainbow", "multicolor", "all the colors", "rgb", "unicorn", "colorful"],
      ["rainbow_wave", "color_cycle", "swirl"], ("red", "green", "blue", "dark"), rainbow=True),
    T(["bonbon", "pastel", "barbe à papa", "kawaii", "douceur"],
      ["candy", "pastel", "cotton candy", "kawaii", "sweet"],
      ["gradient_wave", "plasma", "bubbles"], ("pastel_pink", "lavender", "sky_blue", "deep_purple_bg"), "slow"),
    T(["cerisier", "sakura", "printemps", "fleurs", "pétales"],
      ["cherry blossom", "sakura", "spring", "flowers", "petals"],
      ["starfield", "rain", "bubbles", "aurora"], ("pink", "pastel_pink", "white", "deep_purple_bg"), "slow"),
    T(["automne", "feuilles mortes", "forêt en automne"], ["autumn", "fall", "fall leaves", "autumn forest"],
      ["gradient_wave", "rain", "plasma"], ("orange", "amber", "burgundy", "deep_red_bg"), "slow"),
    T(["désert", "sable", "dunes", "sahara"], ["desert", "sand", "dunes", "sahara"],
      ["gradient_wave", "aurora"], ("amber", "gold", "peach", "deep_red_bg"), "very_slow"),
    T(["toxique", "radioactif", "acide", "poison", "nucléaire"],
      ["toxic", "radioactive", "acid", "poison", "nuclear"],
      ["plasma", "bubbles", "breathing"], ("lime", "green", "yellow", "deep_green_bg")),
    T(["royal", "luxe", "élégant", "chic", "or et violet"], ["royal", "luxury", "elegant", "classy", "fancy"],
      ["gradient_wave", "breathing", "starfield"], ("gold", "dark_purple", "warm_white", "deep_purple_bg"), "slow"),
    T(["vampire", "sang", "démoniaque", "enfer", "diabolique"], ["vampire", "blood", "demonic", "hell", "evil"],
      ["breathing", "fire", "plasma"], ("dark_red", "red", "burgundy", "black"), "slow"),
    T(["lucioles", "feux follets", "nuit d'été"], ["fireflies", "will-o'-the-wisps", "summer night"],
      ["starfield"], ("lime", "yellow", "gold", "deep_green_bg"), "slow", "low"),
    T(["disco", "fête", "soirée", "boîte de nuit", "club", "rave"],
      ["disco", "party", "nightclub", "club", "rave", "dance floor"],
      ["color_cycle", "bubbles", "swirl", "lightning", "scanner"], ("magenta", "cyan", "yellow", "dark"),
      "fast", "high", rainbow=True),
    T(["chill", "détente", "lofi", "zen", "méditation", "relaxant", "apaisant", "cocooning", "cosy"],
      ["chill", "relax", "lofi", "zen", "meditation", "relaxing", "cozy", "soothing"],
      ["breathing", "aurora", "gradient_wave"], ("lavender", "sky_blue", "pastel_pink", "deep_purple_bg"), "very_slow"),
    T(["gaming", "gamer", "énergie", "adrénaline", "esport", "compétition"],
      ["gaming", "gamer", "energy", "adrenaline", "esports", "competitive"],
      ["swirl", "scanner", "comet", "rainbow_wave"], ("red", "cyan", "purple", "dark"), "fast"),
    T(["cœur", "battement de cœur", "amour", "romantique", "saint-valentin"],
      ["heartbeat", "love", "romantic", "valentine", "valentine's day"],
      ["breathing"], ("red", "pink", "magenta", "deep_red_bg")),
    T(["fantôme", "mystère", "brume", "brouillard", "mystérieux"], ["ghost", "mystery", "mist", "fog", "mysterious"],
      ["aurora", "breathing"], ("cool_white", "lavender", "ice_blue", "night"), "very_slow"),
    T(["tropical", "été", "plage tropicale", "cocktail", "vacances"],
      ["tropical", "summer", "tropical beach", "cocktail", "vacation"],
      ["gradient_wave", "plasma"], ("turquoise", "coral", "yellow", "night")),
    T(["soleil", "solaire", "plein soleil", "chaleur"], ["sun", "solar", "sunny", "heat"],
      ["breathing", "plasma"], ("yellow", "gold", "orange", "deep_red_bg"), "slow"),
    T(["lune", "clair de lune", "lunaire"], ["moon", "moonlight", "lunar"],
      ["breathing", "starfield"], ("cool_white", "silver", "ice_blue", "night"), "very_slow"),
    T(["électrique", "électricité", "tesla", "haute tension"], ["electric", "electricity", "tesla", "high voltage"],
      ["lightning", "plasma"], ("cyan", "purple", "white", "night"), "fast"),
    T(["bougie", "chandelle", "lueur de bougie"], ["candle", "candlelight", "candle flame"],
      ["fire", "breathing"], ("warm_white", "amber", "gold", "dark"), "slow", "medium", "small"),
    T(["lampe à lave"], ["lava lamp"], ["plasma"], ("orange", "pink", "purple", "deep_purple_bg"), "very_slow", "medium", "large"),
    T(["alien", "extraterrestre", "ovni", "martien"], ["alien", "ufo", "extraterrestrial", "martian"],
      ["scanner", "plasma"], ("lime", "cyan", "purple", "night")),
]

# --------------------------------------------------------------------------
# Motions: words that ask for an effect, and what its colours colour.
# --------------------------------------------------------------------------

KIND_WORDS = {
    "static": (["fixe", "statique", "unie", "couleur unie", "sans animation", "immobile"],
               ["static", "solid", "solid color", "still", "steady", "no animation"]),
    "breathing": (["respiration", "qui respire", "pulsation", "qui pulse", "battement", "qui palpite", "qui clignote doucement"],
                  ["breathing", "that breathes", "pulse", "pulsing", "pulsating", "fading in and out"]),
    "aurora": (["voiles de lumière", "rideaux de lumière", "voiles"], ["light curtains", "curtains of light", "veils"]),
    "plasma": (["plasma", "liquide", "fluide", "lave liquide", "comme un liquide"], ["plasma", "liquid", "fluid", "flowing like liquid"]),
    "rainbow_wave": (["vague arc-en-ciel"], ["rainbow wave"]),
    "color_cycle": (["cycle de couleurs", "qui change de couleur", "qui alterne", "défilement de couleurs", "qui passe d'une couleur à l'autre"],
                    ["color cycle", "cycling colors", "changing colors", "color shifting", "alternating"]),
    "gradient_wave": (["vague", "vagues", "dégradé", "dégradé qui ondule", "onde", "qui ondule"],
                      ["wave", "waves", "gradient", "flowing gradient", "wavy"]),
    "starfield": (["étoiles", "scintillement", "qui scintille", "paillettes", "étincelles", "constellation"],
                  ["stars", "twinkling", "twinkle", "sparkles", "glitter", "sparkling"]),
    "comet": (["comète", "étoile filante", "traînée", "météore"], ["comet", "shooting star", "trail", "meteor"]),
    "scanner": (["scanner", "balayage", "qui balaie", "laser", "faisceau", "k2000", "va-et-vient"],
                ["scanner", "sweep", "sweeping", "laser", "beam", "knight rider", "back and forth"]),
    "rain": (["pluie", "gouttes", "qui tombe", "qui coule", "cascade"], ["rain", "drops", "falling", "dripping", "raindrops"]),
    "bubbles": (["bulles", "ondes", "cercles", "ronds dans l'eau"], ["bubbles", "ripples", "circles", "rings"]),
    "swirl": (["tourbillon", "spirale", "qui tourne", "rotation", "vortex"], ["swirl", "spiral", "spinning", "rotating", "vortex"]),
    "fire": (["flammes", "feu", "qui brûle"], ["flames", "fire", "burning"]),
    "lightning": (["éclairs", "flashs", "foudre", "stroboscope"], ["lightning", "flashes", "strobe", "thunder"]),
}

# What the main colour colours, per effect: (French noun, gender/number), English.
SUBJECTS = {
    "starfield": ([("étoiles", "fp"), ("étincelles", "fp"), ("paillettes", "fp")], ["stars", "sparkles", "glitter"]),
    "rain": ([("gouttes", "fp"), ("pluie", "fs")], ["drops", "raindrops", "rain"]),
    "comet": ([("comète", "fs"), ("traînée", "fs")], ["comet", "trail"]),
    "scanner": ([("faisceau", "ms"), ("laser", "ms")], ["beam", "laser"]),
    "bubbles": ([("bulles", "fp"), ("ondes", "fp")], ["bubbles", "ripples"]),
    "lightning": ([("éclairs", "mp")], ["lightning", "flashes", "bolts"]),
    "fire": ([("flammes", "fp"), ("feu", "ms")], ["flames", "fire"]),
    "aurora": ([("voiles", "mp"), ("aurore", "fs")], ["curtains", "aurora"]),
    "breathing": ([("lumière", "fs"), ("lueur", "fs")], ["light", "glow"]),
    "static": ([("lumière", "fs"), ("couleur", "fs")], ["light", "color"]),
}
BACKGROUNDS_FR = [("fond", "ms"), ("ciel", "ms")]
BACKGROUNDS_EN = ["background", "sky", "backdrop"]
# Effects whose background colour is a setting of their own.
HAS_BG = {"aurora", "starfield", "comet", "scanner", "rain", "bubbles", "lightning",
          "plasma", "swirl", "fire", "color_cycle", "gradient_wave", "breathing"}

# Defaults of an effect asked for without theme nor colour.
KIND_DEFAULTS = {
    "static": ("purple", "magenta", "blue", "dark"),
    "breathing": ("sky_blue", "blue", "cyan", "night"),
    "aurora": ("green", "purple", "turquoise", "night"),
    "plasma": ("magenta", "purple", "cyan", "night"),
    "rainbow_wave": ("red", "green", "blue", "dark"),
    "color_cycle": ("red", "green", "blue", "dark"),
    "gradient_wave": ("magenta", "cyan", "purple", "night"),
    "starfield": ("warm_white", "gold", "white", "night"),
    "comet": ("sky_blue", "cyan", "white", "night"),
    "scanner": ("red", "orange", "pink", "deep_red_bg"),
    "rain": ("sky_blue", "blue", "cyan", "night"),
    "bubbles": ("pink", "magenta", "cyan", "deep_purple_bg"),
    "swirl": ("red", "green", "blue", "dark"),
    "fire": ("orange", "red", "yellow", "deep_red_bg"),
    "lightning": ("cool_white", "ice_blue", "purple", "night"),
}
# Without colours, these play the whole spectrum.
RAINBOW_BY_DEFAULT = {"rainbow_wave", "color_cycle", "swirl"}

# --------------------------------------------------------------------------
# Modifiers.
# --------------------------------------------------------------------------

SPEED_WORDS = {
    "very_slow": (["très lentement", "très lent", "tout doucement", "ultra lent", "presque immobile", "au ralenti",
                   "très doux", "très calme"],
                  ["very slowly", "very slow", "super slow", "barely moving", "in slow motion", "very calm",
                   "very soft"]),
    "slow": (["lent", "lentement", "doucement", "paisible", "tranquille", "posé", "calme", "doux", "apaisé"],
             ["slow", "slowly", "gently", "gentle", "peaceful", "lazy", "calm", "soft", "serene"]),
    "normal": (["à vitesse normale", "à vitesse moyenne"], ["at normal speed", "medium speed"]),
    "fast": (["rapide", "vite", "rapidement", "énergique", "dynamique", "nerveux"],
             ["fast", "quick", "quickly", "energetic", "dynamic", "lively"]),
    "very_fast": (["très rapide", "très vite", "ultra rapide", "frénétique", "à toute vitesse", "déchaîné"],
                  ["very fast", "super fast", "frantic", "hyper", "insanely fast", "at full speed"]),
}
# Before a noun ("quelques étoiles") / alone ("discret").
AMOUNT_WORDS = {
    "low": ((["quelques", "peu de", "de rares"], ["discret", "léger", "clairsemé", "subtil"]),
            (["a few", "few", "sparse"], ["subtle", "light", "sparse", "minimal"])),
    "high": ((["beaucoup de", "plein de", "des tonnes de", "énormément de"], ["dense", "intense", "chargé", "foisonnant"]),
             (["lots of", "many", "tons of", "plenty of"], ["dense", "intense", "busy", "packed"])),
}
SIZE_WORDS = {
    "small": (["fin", "fine", "petit", "petite", "étroit", "serré"], ["thin", "small", "tiny", "narrow", "tight"]),
    "large": (["large", "grand", "grande", "gros", "énorme", "ample"], ["wide", "large", "big", "huge", "broad"]),
}
DIRECTION_WORDS = {
    "left_right": (["de gauche à droite", "vers la droite"], ["from left to right", "to the right", "left to right"]),
    "right_left": (["de droite à gauche", "vers la gauche"], ["from right to left", "to the left", "right to left"]),
    "top_bottom": (["de haut en bas", "vers le bas", "qui descend"], ["from top to bottom", "downwards", "going down"]),
    "bottom_top": (["de bas en haut", "vers le haut", "qui monte"], ["from bottom to top", "upwards", "rising"]),
    "diagonal": (["en diagonale"], ["diagonally", "diagonal"]),
    "center": (["depuis le centre", "du centre vers l'extérieur", "qui part du milieu"],
               ["from the center", "from the middle", "center out"]),
}
DIRECTIONAL = {"rainbow_wave", "gradient_wave", "comet", "scanner"}
RAINBOW_WORDS = (["multicolore", "arc-en-ciel", "de toutes les couleurs", "aux couleurs de l'arc-en-ciel"],
                 ["multicolor", "rainbow", "of every color", "colorful"])

PREFIX_FR = ["", "", "", "je veux", "je voudrais", "fais-moi", "crée", "un effet", "mets-moi", "ambiance",
             "style", "un truc", "donne-moi", "j'aimerais", "un éclairage", "une ambiance", "effet"]
PREFIX_EN = ["", "", "", "i want", "make me", "create", "an effect with", "give me", "something like",
             "a vibe of", "lighting like", "i'd like", "set", "make it"]
SUFFIX_FR = ["", "", "", " stp", " s'il te plaît", " pour mon setup", " pour mon pc", "!", "..."]
SUFFIX_EN = ["", "", "", " please", " for my setup", " for my pc", "!", "..."]

# --------------------------------------------------------------------------


def fr_color(cid, form="ms"):
    return COLORS[cid][1][form]


def en_color(cid):
    return random.choice(COLORS[cid][2])


# Colours a person names (backgrounds-only ids are named as "dark" / "night").
NAMEABLE = [c for c in COLORS
            if c not in ("deep_purple_bg", "deep_red_bg", "deep_green_bg", "black", "dark", "night")]
BG_NAMEABLE = ["black", "dark", "night", "navy", "dark_purple", "dark_red", "dark_green",
               "burgundy", "deep_purple_bg", "deep_red_bg", "deep_green_bg", "indigo", "brown"]


def strip_accents(s):
    return "".join(c for c in unicodedata.normalize("NFD", s) if unicodedata.category(c) != "Mn")


def typo(s):
    if len(s) < 6:
        return s
    i = random.randrange(1, len(s) - 2)
    r = random.random()
    if r < 0.4:
        return s[:i] + s[i + 1] + s[i] + s[i + 2:]
    if r < 0.7:
        return s[:i] + s[i + 1:]
    return s[:i] + s[i] + s[i:]


def join_fr(items):
    if len(items) == 1:
        return items[0]
    return ", ".join(items[:-1]) + " et " + items[-1]


def join_en(items):
    if len(items) == 1:
        return items[0]
    return ", ".join(items[:-1]) + " and " + items[-1]


def example():
    """One (text, recipe) pair."""
    fr = random.random() < 0.6
    lang = 0 if fr else 1
    theme = random.choice(THEMES) if random.random() < 0.55 else None
    # The effect: named by a motion word, or left to the theme / colours.
    kind_named = random.random() < (0.45 if theme else 0.7)
    kind = random.choice(list(KIND_WORDS)) if kind_named else None
    # Colours named: none, one, two or three, sometimes a background.
    n_colors = random.choices([0, 1, 2, 3], weights=[4, 4, 3, 1] if theme else [1, 5, 4, 2])[0]
    named = random.sample(NAMEABLE, n_colors)
    bg_named = random.choice(BG_NAMEABLE) if random.random() < (0.3 if n_colors else 0.15) else None
    rainbow_word = not named and random.random() < 0.08

    # ---- recipe ------------------------------------------------------------
    if kind is None:
        if theme:
            kind = random.choice(theme["kinds"])
        elif n_colors <= 1 and not rainbow_word:
            kind = random.choices(["static", "breathing"], weights=[3, 2])[0]
        else:
            kind = random.choices(["gradient_wave", "color_cycle", "plasma"], weights=[3, 1, 1])[0]
    rainbow = rainbow_word or (theme is not None and theme["rainbow"] and not named)
    if not named and not theme and kind in RAINBOW_BY_DEFAULT:
        rainbow = True
    if named:
        rainbow = rainbow_word
    if kind == "rainbow_wave" and named and not rainbow:
        kind = "gradient_wave"
    if kind == "gradient_wave" and rainbow:
        kind = "rainbow_wave"

    if named:
        comp = COMPANIONS[named[0]]
        pal = [named[0],
               named[1] if len(named) > 1 else comp[0],
               named[2] if len(named) > 2 else comp[1],
               comp[2]]
    elif theme:
        pal = list(theme["pal"])
    else:
        pal = list(KIND_DEFAULTS[kind])
    if bg_named:
        pal[3] = bg_named
    if rainbow:
        pal = ["red", "green", "blue", bg_named or "dark"]

    speed = theme["speed"] if theme else "normal"
    speed_word = None
    if random.random() < 0.4:
        speed = random.choice(list(SPEED_WORDS))
        speed_word = speed
    amount = theme["amount"] if theme else "medium"
    amount_word = None
    if random.random() < 0.15:
        amount = random.choice(list(AMOUNT_WORDS))
        amount_word = amount
    size = theme["size"] if theme else "medium"
    size_word = None
    if random.random() < 0.12:
        size = random.choice(list(SIZE_WORDS))
        size_word = size
    direction = "auto"
    if kind in DIRECTIONAL and random.random() < 0.25:
        direction = random.choice(list(DIRECTION_WORDS))

    # ---- text --------------------------------------------------------------
    parts = []
    subject = SUBJECTS.get(kind)
    if fr:
        if theme:
            parts.append(random.choice(theme["fr"]))
        if kind_named:
            if subject and named and random.random() < 0.7:
                noun, form = random.choice(subject[0])
                art = {"fp": "des", "mp": "des", "fs": "une", "ms": "un"}[form]
                cols = [fr_color(c, form) for c in named]
                if amount_word and form in ("fp", "mp"):
                    q = random.choice(AMOUNT_WORDS[amount_word][0][0])
                    if q.endswith(" de") and noun[0] in "aeiouéèêh":
                        q = q[:-3] + " d'"
                        parts.append(f"{q}{noun} {join_fr(cols)}")
                    else:
                        parts.append(f"{q} {noun} {join_fr(cols)}")
                    amount_word = None
                else:
                    parts.append(f"{random.choice([art, '', ''])} {noun} {join_fr(cols)}".strip())
                named_done = True
            else:
                parts.append(random.choice(KIND_WORDS[kind][0]))
                named_done = False
        else:
            named_done = False
        if named and not named_done:
            how = random.random()
            if how < 0.4:
                parts.append("en " + join_fr([fr_color(c) for c in named]))
            elif how < 0.7:
                parts.append(join_fr([fr_color(c) for c in named]))
            else:
                parts.append(join_fr(["du " + fr_color(c) if not fr_color(c)[0] in "aeiouéèêh" else "de l'" + fr_color(c)
                                      for c in named]))
        if rainbow_word:
            parts.append(random.choice(RAINBOW_WORDS[0]))
        if bg_named:
            noun, form = random.choice(BACKGROUNDS_FR)
            parts.append(random.choice(["sur", "sur un", "avec un", ""]).strip() + f" {noun} {fr_color(bg_named, form)}")
        if speed_word:
            parts.append(random.choice(SPEED_WORDS[speed_word][0]))
        if amount_word:
            parts.append(random.choice(AMOUNT_WORDS[amount_word][0][1]))
        if size_word:
            parts.append(random.choice(SIZE_WORDS[size_word][0]))
        if direction != "auto":
            parts.append(random.choice(DIRECTION_WORDS[direction][0]))
        prefix, suffix = random.choice(PREFIX_FR), random.choice(SUFFIX_FR)
    else:
        if theme:
            parts.append(random.choice(theme["en"]))
        if kind_named:
            if subject and named and random.random() < 0.7:
                q = ""
                if amount_word:
                    q = random.choice(AMOUNT_WORDS[amount_word][1][0]) + " "
                    amount_word = None
                parts.append(f"{q}{join_en([en_color(c) for c in named])} {random.choice(subject[1])}")
                named_done = True
            else:
                parts.append(random.choice(KIND_WORDS[kind][1]))
                named_done = False
        else:
            named_done = False
        if named and not named_done:
            how = random.random()
            if how < 0.4:
                parts.append("in " + join_en([en_color(c) for c in named]))
            else:
                parts.insert(0, join_en([en_color(c) for c in named]))
        if rainbow_word:
            parts.append(random.choice(RAINBOW_WORDS[1]))
        if bg_named:
            parts.append(random.choice(["on a", "on", "with a", "over a"]) +
                         f" {en_color(bg_named)} {random.choice(BACKGROUNDS_EN)}")
        if speed_word:
            w = random.choice(SPEED_WORDS[speed_word][1])
            # An adjective also goes before the rest ("calm ocean").
            if random.random() < 0.4 and not w.endswith("ly") and not w.startswith(("at ", "in ", "barely")):
                parts.insert(0, w)
            else:
                parts.append(w)
        if amount_word:
            parts.append(random.choice(AMOUNT_WORDS[amount_word][1][1]))
        if size_word:
            parts.append(random.choice(SIZE_WORDS[size_word][1]))
        if direction != "auto":
            parts.append(random.choice(DIRECTION_WORDS[direction][1]))
        prefix, suffix = random.choice(PREFIX_EN), random.choice(SUFFIX_EN)

    if not parts:
        parts.append(random.choice(KIND_WORDS[kind][lang]))
    text = " ".join(p for p in [prefix] + parts if p) + suffix
    text = " ".join(text.split())
    r = random.random()
    if r < 0.3:
        text = strip_accents(text)
    if random.random() < 0.25:
        text = text.replace("-", " ")  # "arc en ciel"
    if random.random() < 0.15:
        text = typo(text)
    if random.random() < 0.2:
        text = text.capitalize()
    elif random.random() < 0.03:
        text = text.upper()

    recipe = {
        "kind": kind, "c1": pal[0], "c2": pal[1], "c3": pal[2], "bg": pal[3],
        "speed": speed, "amount": amount, "size": size, "direction": direction,
        "rainbow": "yes" if rainbow else "no",
    }
    return text, recipe


if __name__ == "__main__":
    random.seed(1)
    for _ in range(40):
        t, r = example()
        print(f"{t!r:70} {r['kind']:13} {r['c1']:10} {r['c2']:10} {r['c3']:10} {r['bg']:12} {r['speed']:9} {r['direction']} {r['rainbow']}")
