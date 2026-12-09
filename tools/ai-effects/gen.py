"""Training examples for the TuxRGB effect model: a description (French or
English) and the composition it asks for.

A composition is drawn first (from a theme like "coucher de soleil", or
freely: a base layer, its motion, up to two patterns over it), then said in
words: each layer with its own colours, speed, quantity, size and direction
("des étoiles dorées qui scintillent lentement sur une vague violette",
"rouge statique qui respire"), with fillers, missing accents and typos.
What the text leaves open follows fixed rules (the theme, then defaults of
the layer, then the companions of the colours named), so the model can
learn them. Settings that do not matter for the composition (the colours
of a layer that is not there, the background under a full layer) are not
taught: their label is None.
"""

import random
import unicodedata

import lang_de as DE
import lang_es as ES
from vocab import COLORS, COMPANIONS

LANGS = ["fr", "en", "de", "es"]
LANG_WEIGHTS = [30, 26, 22, 22]

SPEEDS = ["very_slow", "slow", "normal", "fast", "very_fast"]

# --------------------------------------------------------------------------
# Layers in words.
# --------------------------------------------------------------------------

# Base layers: French nouns (word, gender/number, articles), English nouns
# (word, countable singular?).
BASE_NOUNS = {
    "solid": ([("couleur unie", "fs", ["une", "la", ""]), ("couleur fixe", "fs", ["une", ""]),
               ("lumière fixe", "fs", ["une", ""]), ("couleur statique", "fs", ["une", ""]),
               ("éclairage fixe", "ms", ["un", ""]), ("lumière unie", "fs", ["une", ""])],
              [("solid color", True), ("static color", True), ("steady light", True), ("plain color", True),
               ("solid light", True)]),
    "gradient": ([("dégradé", "ms", ["un", "le", ""]), ("fondu", "ms", ["un", ""]),
                  ("dégradé de couleurs", "ms", ["un", ""])],
                 [("gradient", True), ("color gradient", True), ("fade", True), ("blend", True)]),
    "wave": ([("vague", "fs", ["une", ""]), ("vagues", "fp", ["des", ""]), ("ondulation", "fs", ["une", ""]),
              ("ondulations", "fp", ["des", ""])],
             [("wave", True), ("waves", False), ("undulation", True), ("wavy colors", False)]),
    "plasma": ([("plasma", "ms", ["un", "du", ""]), ("nuages", "mp", ["des", ""]),
                ("couleurs liquides", "fp", ["des", ""]), ("fluide", "ms", ["un", ""])],
               [("plasma", False), ("liquid colors", False), ("clouds", False), ("fluid", False)]),
    "flames": ([("flammes", "fp", ["des", ""]), ("feu", "ms", ["un", "du", ""]), ("brasier", "ms", ["un", ""])],
               [("flames", False), ("fire", False), ("blaze", True)]),
    "veils": ([("voiles", "mp", ["des", ""]), ("rideaux de lumière", "mp", ["des", ""]),
               ("voiles de lumière", "mp", ["des", ""]), ("draperies", "fp", ["des", ""])],
              [("veils", False), ("curtains", False), ("curtains of light", False), ("light veils", False)]),
    "ripples": ([("ondes", "fp", ["des", ""]), ("ondes circulaires", "fp", ["des", ""]),
                 ("cercles", "mp", ["des", ""]), ("anneaux", "mp", ["des", ""]),
                 ("ronds dans l'eau", "mp", ["des", ""])],
                [("ripples", False), ("rings", False), ("circles", False), ("circular waves", False)]),
    "spiral": ([("spirale", "fs", ["une", ""]), ("tourbillon", "ms", ["un", ""]), ("vortex", "ms", ["un", ""])],
               [("spiral", True), ("swirl", True), ("vortex", True), ("whirlpool", True)]),
}

OVERLAY_NOUNS = {
    "stars": ([("étoiles", "fp"), ("paillettes", "fp"), ("scintillements", "mp"), ("points brillants", "mp")],
              ["stars", "twinkles", "glitter", "twinkling stars"]),
    "rain": ([("pluie", "fs"), ("gouttes", "fp"), ("gouttes de pluie", "fp"), ("gouttelettes", "fp")],
             ["rain", "raindrops", "drops", "droplets"]),
    "comet": ([("comète", "fs"), ("comètes", "fp"), ("étoile filante", "fs"), ("étoiles filantes", "fp"),
               ("météore", "ms")],
              ["comet", "comets", "shooting star", "shooting stars", "meteor"]),
    "scanner": ([("scanner", "ms"), ("faisceau", "ms"), ("laser", "ms"), ("balayage", "ms"), ("rayon", "ms")],
                ["scanner", "beam", "laser", "sweep", "light bar"]),
    "fireflies": ([("lucioles", "fp"), ("orbes", "mp"), ("feux follets", "mp"), ("particules", "fp"),
                   ("lueurs flottantes", "fp")],
                  ["fireflies", "orbs", "wisps", "floating particles", "glowing particles"]),
    "bubbles": ([("bulles", "fp"), ("bulles de couleur", "fp")], ["bubbles", "color bubbles"]),
    "lightning": ([("éclairs", "mp"), ("foudre", "fs"), ("flashs", "mp")],
                  ["lightning", "lightning bolts", "flashes", "bolts"]),
    "sparks": ([("étincelles", "fp"), ("confettis", "mp"), ("crépitements", "mp"), ("éclats", "mp")],
               ["sparks", "confetti", "sparkles", "glints"]),
}
# Mass nouns in English (no "a").
EN_MASS = {"rain", "glitter", "lightning", "confetti", "fire", "plasma", "fluid"}

# What a pattern does (words only, no setting): singular, plural.
OVERLAY_VERBS = {
    "stars": [("qui scintille", "qui scintillent"), ("qui brille", "qui brillent")],
    "rain": [("qui tombe", "qui tombent"), ("qui ruisselle", "qui ruissellent")],
    "comet": [("qui traverse", "qui traversent"), ("qui file", "qui filent")],
    "scanner": [("qui balaie", "qui balaient"), ("qui va et vient", "qui vont et viennent")],
    "fireflies": [("qui flotte", "qui flottent"), ("qui vole", "qui volent"), ("qui dérive", "qui dérivent")],
    "bubbles": [("qui éclot", "qui éclosent"), ("qui gonfle", "qui gonflent")],
    "lightning": [("qui frappe", "qui frappent"), ("qui jaillit", "qui jaillissent")],
    "sparks": [("qui crépite", "qui crépitent"), ("qui jaillit", "qui jaillissent")],
}
OVERLAY_VERBS_EN = {
    "stars": ["twinkling", "shining", "that twinkle"],
    "rain": ["falling", "pouring down", "that falls"],
    "comet": ["flying across", "streaking by", "zooming past"],
    "scanner": ["sweeping", "going back and forth", "scanning"],
    "fireflies": ["floating", "drifting", "flying around"],
    "bubbles": ["popping", "blooming", "growing"],
    "lightning": ["striking", "flashing"],
    "sparks": ["crackling", "bursting", "flying"],
}

# Motions of the base layer: French (singular, plural) or invariable,
# English; and words for a motion asked for alone.
MOTION_WORDS = {
    "breathe": ([("qui respire", "qui respirent"), "en respiration", ("qui s'allume et s'éteint", "qui s'allument et s'éteignent")],
                ["breathing", "that breathes", "fading in and out", "with a breathing effect"],
                (["respiration", "effet respiration", "lumière qui respire"], ["breathing", "breathing light", "breathe"])),
    "pulse": ([("qui pulse", "qui pulsent"), ("qui palpite", "qui palpitent"), ("qui bat", "qui battent"),
               "comme un battement de cœur", "en pulsation"],
              ["pulsing", "that pulses", "like a heartbeat", "throbbing", "beating"],
              (["pulsation", "battement de cœur", "pulsations"], ["pulse", "heartbeat", "pulsing light"])),
    "flicker": ([("qui vacille", "qui vacillent"), ("qui tremblote", "qui tremblotent"), "comme une bougie",
                 "comme une flamme de bougie"],
                ["flickering", "that flickers", "like a candle", "wavering"],
                (["vacillement", "lumière qui vacille", "scintillement de bougie"], ["flicker", "flickering light", "candle flicker"])),
    "strobe": ([("qui clignote", "qui clignotent"), ("qui flashe", "qui flashent"), "en stroboscope",
                "stroboscopique"],
               ["blinking", "strobing", "flashing", "that blinks", "strobe"],
               (["stroboscope", "clignotement", "strobe"], ["strobe", "strobe light", "blinking light"])),
    "cycle": ([("qui change de couleur", "qui changent de couleur"),
               ("qui passe d'une couleur à l'autre", "qui passent d'une couleur à l'autre"),
               "en cycle de couleurs", ("qui alterne les couleurs", "qui alternent les couleurs")],
              ["color cycling", "that changes color", "shifting colors", "cycling through colors"],
              (["cycle de couleurs", "défilement de couleurs", "changement de couleurs"],
               ["color cycle", "cycling colors", "color shift"])),
}

# "make it blink green": the verb of each motion, and its third person.
EN_MOTION_VERBS = {"breathe": ["breathe", "fade in and out"], "pulse": ["pulse", "beat", "throb"],
                   "flicker": ["flicker", "waver"], "strobe": ["blink", "strobe", "flash"],
                   "cycle": ["cycle through colors", "change color", "shift colors"]}
EN_THIRD = {"fade in and out": "fades in and out", "flash": "flashes", "cycle through colors": "cycles through colors",
            "change color": "changes color", "shift colors": "shifts colors"}

# Speeds: French adverbs, adjectives (forms), English words (adjective?).
SPEED_WORDS = {
    "very_slow": (["très lentement", "tout doucement", "au ralenti", "très doucement"],
                  [("très lent", "très lente", "très lents", "très lentes"), ("ultra lent", "ultra lente", "ultra lents", "ultra lentes")],
                  [("very slow", True), ("very slowly", False), ("super slow", True), ("in slow motion", False),
                   ("barely moving", False)]),
    "slow": (["lentement", "doucement", "tranquillement", "paisiblement"],
             [("lent", "lente", "lents", "lentes"), ("calme", "calme", "calmes", "calmes"),
              ("doux", "douce", "doux", "douces"), ("paisible", "paisible", "paisibles", "paisibles")],
             [("slow", True), ("slowly", False), ("gentle", True), ("gently", False), ("calm", True), ("lazy", True),
              ("soft", True), ("peaceful", True)]),
    "normal": (["à vitesse normale", "à vitesse moyenne"], [],
               [("at normal speed", False), ("at medium speed", False)]),
    "fast": (["rapidement", "vite"],
             [("rapide", "rapide", "rapides", "rapides"), ("énergique", "énergique", "énergiques", "énergiques"),
              ("nerveux", "nerveuse", "nerveux", "nerveuses"), ("dynamique", "dynamique", "dynamiques", "dynamiques")],
             [("fast", True), ("quick", True), ("quickly", False), ("energetic", True), ("lively", True)]),
    "very_fast": (["très vite", "très rapidement", "à toute vitesse", "à fond"],
                  [("très rapide", "très rapide", "très rapides", "très rapides"),
                   ("frénétique", "frénétique", "frénétiques", "frénétiques"),
                   ("déchaîné", "déchaînée", "déchaînés", "déchaînées")],
                  [("very fast", True), ("super fast", True), ("frantic", True), ("insanely fast", True),
                   ("at full speed", False)]),
}
FORM_INDEX = {"ms": 0, "fs": 1, "mp": 2, "fp": 3}

# Quantities of a pattern: French before a plural noun, after a singular
# one (forms); English.
AMOUNT_WORDS = {
    "low": (["quelques", "peu de", "de rares"],
            [("léger", "légère", "légers", "légères"), ("discret", "discrète", "discrets", "discrètes"),
             ("clairsemé", "clairsemée", "clairsemés", "clairsemées")],
            ["a few", "few", "sparse", "a handful of"]),
    "high": (["beaucoup de", "plein de", "des tonnes de", "une multitude de"],
             [("dense", "dense", "denses", "denses"), ("intense", "intense", "intenses", "intenses")],
             ["lots of", "many", "tons of", "plenty of", "a lot of", "dense"]),
}
AMOUNT_AFTER_EN = {"low": ["here and there", "scattered", "sparsely"],
                   "high": ["everywhere", "all over", "in large numbers"]}
# Sizes: French before the noun (forms), English.
SIZE_WORDS = {
    "small": ([("petit", "petite", "petits", "petites"), ("fin", "fine", "fins", "fines"),
               ("minuscule", "minuscule", "minuscules", "minuscules")],
              ["small", "tiny", "thin", "little"]),
    "large": ([("gros", "grosse", "gros", "grosses"), ("grand", "grande", "grands", "grandes"),
               ("énorme", "énorme", "énormes", "énormes")],
              ["big", "large", "huge", "wide", "giant"]),
}
DIRECTION_WORDS = {
    "left_right": (["de gauche à droite", "vers la droite"], ["from left to right", "to the right", "left to right"]),
    "right_left": (["de droite à gauche", "vers la gauche"], ["from right to left", "to the left", "right to left"]),
    "top_bottom": (["de haut en bas", "vers le bas"], ["from top to bottom", "downwards", "top to bottom"]),
    "bottom_top": (["de bas en haut", "vers le haut"], ["from bottom to top", "upwards", "bottom to top"]),
    "diagonal": (["en diagonale"], ["diagonally", "on a diagonal"]),
    "center": (["depuis le centre", "du centre vers l'extérieur", "à partir du milieu"],
               ["from the center", "from the middle", "center out"]),
}
# Layers that have a direction.
BASE_DIRECTIONAL = {"gradient", "wave"}
OVERLAY_DIRECTIONAL = {"rain", "comet", "scanner"}
RAINBOW_FR = (["multicolore", "multicolore", "multicolores", "multicolores"], ["arc-en-ciel", "de toutes les couleurs",
                                                                               "aux couleurs de l'arc-en-ciel"])
RAINBOW_EN = (["rainbow", "multicolor", "colorful"], ["in rainbow colors", "of every color"])

# --------------------------------------------------------------------------
# Defaults.
# --------------------------------------------------------------------------

BASE_DEFAULTS = {
    "solid": ("purple", "magenta", "blue"),
    "gradient": ("magenta", "cyan", "purple"),
    "wave": ("blue", "purple", "cyan"),
    "plasma": ("magenta", "purple", "cyan"),
    "flames": ("orange", "red", "yellow"),
    "veils": ("green", "purple", "turquoise"),
    "ripples": ("cyan", "blue", "purple"),
    "spiral": None,  # the whole spectrum
}
# Bases covering every LED: the background does not show.
COVERING = {"solid", "gradient", "wave", "plasma", "spiral"}
OVERLAY_DEFAULTS = {
    "stars": "warm_white", "rain": "sky_blue", "comet": "cool_white", "scanner": "red",
    "fireflies": "yellow", "bubbles": "pink", "lightning": "cool_white", "sparks": "gold",
}

# --------------------------------------------------------------------------
# Themes: words and the composition they stand for.
# --------------------------------------------------------------------------


def B(kind, pal=None, speed="normal", size="medium", rainbow=False, motion="none"):
    return dict(kind=kind, pal=pal, speed=speed, size=size, rainbow=rainbow, motion=motion)


def O(kind, color, speed="normal", amount="medium", size="medium", rainbow=False):
    return dict(kind=kind, color=color, speed=speed, amount=amount, size=size, rainbow=rainbow)


def T(fr, en, base, overlays=(), bg="night", de=None, es=None):
    return dict(fr=fr, en=en, de=de, es=es, base=base, overlays=list(overlays), bg=bg)


# German and Spanish words of the themes above, in the same order.
DE_ES = [(['Lagerfeuer', 'Kaminfeuer', 'Kamin', 'Waldbrand', 'loderndes Feuer'], ['fogata', 'hoguera', 'chimenea', 'fuego de campamento', 'incendio']),
    (['Lava', 'Vulkan', 'Magma', 'Lavastrom'], ['lava', 'volcán', 'magma', 'río de lava']),
    (['Lavalampe'], ['lámpara de lava']),
    (['Ozean', 'Meer', 'Strand', 'am Meer'], ['océano', 'mar', 'playa', 'orilla del mar']),
    (['Unterwasser', 'Tiefsee', 'unter Wasser', 'Aquarium'], ['bajo el agua', 'fondo marino', 'abismo', 'acuario']),
    (['Wald', 'Dschungel', 'Natur', 'Unterholz'], ['bosque', 'selva', 'naturaleza', 'jungla']),
    (['Nordlicht', 'Nordlichter', 'Polarlicht', 'Aurora'], ['aurora boreal', 'aurora', 'luces del norte', 'auroras polares']),
    (['Sonnenuntergang', 'Abenddämmerung', 'Abendhimmel', 'goldene Stunde'], ['atardecer', 'puesta de sol', 'crepúsculo', 'anochecer']),
    (['Sonnenaufgang', 'Morgendämmerung', 'Morgen'], ['amanecer', 'alba', 'mañana']),
    (['Neon', 'Cyberpunk', 'Neonstadt', 'futuristisch', 'Tokio bei Nacht'], ['neón', 'cyberpunk', 'ciudad de neón', 'futurista', 'tokio de noche']),
    (['Synthwave', 'Retrowave', '80er', 'Retro'], ['synthwave', 'retrowave', 'años 80', 'retro']),
    (['Weihnachten', 'Weihnachtsbaum', 'Tannenbaum', 'Lichterkette'], ['navidad', 'árbol de navidad', 'fiestas navideñas', 'guirnalda']),
    (['Halloween', 'Kürbis', 'gruselig', 'Horror'], ['halloween', 'calabaza', 'terror', 'espeluznante']),
    (['Gewitter', 'Sturm', 'Gewitternacht', 'Unwetter'], ['tormenta', 'tempestad', 'noche de tormenta', 'tormenta eléctrica']),
    (['Weltraum', 'Galaxie', 'Kosmos', 'Sternennebel', 'Universum', 'Milchstraße'], ['espacio', 'galaxia', 'cosmos', 'nebulosa', 'universo', 'vía láctea']),
    (['Sternennacht', 'Sternenhimmel', 'Nachthimmel'], ['noche estrellada', 'cielo estrellado', 'cielo nocturno']),
    (['Regentag', 'Regenschauer', 'Nieselregen', 'Herbstregen'], ['día de lluvia', 'chaparrón', 'llovizna', 'lluvia de otoño']),
    (['Schnee', 'Winter', 'Schneeflocken', 'Schneesturm'], ['nieve', 'invierno', 'copos de nieve', 'ventisca']),
    (['Eis', 'Gletscher', 'Frost', 'gefroren'], ['hielo', 'glaciar', 'escarcha', 'congelado']),
    (['Matrix', 'Hacker', 'Code-Regen', 'digitaler Regen'], ['matrix', 'hacker', 'lluvia de código', 'lluvia digital']),
    (['Polizei', 'Blaulicht', 'Sirene', 'Notfall'], ['policía', 'sirena', 'luces de emergencia', 'emergencia']),
    (['Regenbogen', 'bunt', 'alle Farben', 'RGB', 'Einhorn'], ['arcoíris', 'multicolor', 'todos los colores', 'rgb', 'unicornio']),
    (['Bonbon', 'Pastell', 'Zuckerwatte', 'kawaii'], ['caramelo', 'pastel', 'algodón de azúcar', 'kawaii']),
    (['Kirschblüte', 'Sakura', 'Frühling', 'Blütenblätter'], ['flor de cerezo', 'sakura', 'primavera', 'pétalos']),
    (['Herbst', 'Herbstlaub', 'Herbstwald'], ['otoño', 'hojas de otoño', 'bosque en otoño']),
    (['Wüste', 'Sand', 'Dünen', 'Sahara'], ['desierto', 'arena', 'dunas', 'sahara']),
    (['giftig', 'radioaktiv', 'Säure', 'Gift', 'nuklear'], ['tóxico', 'radiactivo', 'ácido', 'veneno', 'nuclear']),
    (['königlich', 'Luxus', 'elegant', 'edel'], ['real', 'lujo', 'elegante', 'con clase']),
    (['Vampir', 'Blut', 'dämonisch', 'Hölle'], ['vampiro', 'sangre', 'demoníaco', 'infierno']),
    (['Sommernacht', 'Sommerabend', 'Land bei Nacht'], ['noche de verano', 'tarde de verano', 'campo de noche']),
    (['Disco', 'Party', 'Club', 'Rave', 'Tanzfläche'], ['disco', 'fiesta', 'discoteca', 'rave', 'pista de baile']),
    (['Chill', 'Entspannung', 'Lofi', 'Zen', 'Meditation', 'entspannend', 'gemütlich'], ['chill', 'relax', 'lofi', 'zen', 'meditación', 'relajante', 'acogedor']),
    (['Gaming', 'Gamer', 'Adrenalin', 'E-Sport', 'Wettkampf'], ['gaming', 'gamer', 'adrenalina', 'esports', 'competitivo']),
    (['Liebe', 'romantisch', 'Valentinstag', 'Herz'], ['amor', 'romántico', 'san valentín', 'corazón']),
    (['Geist', 'Geheimnis', 'Nebel', 'Dunst', 'mysteriös'], ['fantasma', 'misterio', 'niebla', 'bruma', 'misterioso']),
    (['tropisch', 'Tropenstrand', 'Cocktail', 'Urlaub', 'Sommer'], ['tropical', 'playa tropical', 'cóctel', 'vacaciones', 'verano']),
    (['Sonne', 'sonnig', 'Hitze', 'Sonnenlicht'], ['sol', 'soleado', 'calor', 'luz del sol']),
    (['Mond', 'Mondlicht', 'Mondschein'], ['luna', 'luz de luna', 'lunar']),
    (['elektrisch', 'Elektrizität', 'Tesla', 'Hochspannung'], ['eléctrico', 'electricidad', 'tesla', 'alto voltaje']),
    (['Kerze', 'Kerzenlicht', 'Kerzenschein'], ['vela', 'luz de vela', 'llama de vela']),
    (['Alien', 'außerirdisch', 'UFO', 'Marsmensch'], ['alien', 'extraterrestre', 'ovni', 'marciano']),
    (['Knight Rider', 'Kitt', 'Zylon'], ['el auto fantástico', 'kitt', 'cylon']),
    (['Feuerwerk', 'Silvester', 'Neujahr'], ['fuegos artificiales', 'año nuevo', 'nochevieja']),
    (['hypnotisch', 'Hypnose', 'psychedelisch', 'trippy'], ['hipnótico', 'hipnosis', 'psicodélico', 'alucinante'])]

THEMES = [
    T(["feu de camp", "feu de cheminée", "cheminée", "incendie", "brasier ardent"],
      ["campfire", "fireplace", "bonfire", "wildfire"],
      B("flames", ("orange", "red", "yellow")), [O("sparks", "gold", amount="low")], "deep_red_bg"),
    T(["lave", "volcan", "magma", "coulée de lave"], ["lava", "volcano", "magma", "molten lava"],
      B("plasma", ("red", "orange", "amber"), "slow"), [], "deep_red_bg"),
    T(["lampe à lave"], ["lava lamp"],
      B("plasma", ("orange", "pink", "purple"), "very_slow", "large"), [O("bubbles", "orange", "slow", "low")],
      "deep_purple_bg"),
    T(["océan", "mer", "la mer", "plage", "bord de mer"], ["ocean", "sea", "beach", "seaside"],
      B("wave", ("blue", "cyan", "turquoise"), "slow", "large")),
    T(["fonds marins", "abysses", "sous l'eau", "aquarium"], ["underwater", "deep sea", "abyss", "aquarium"],
      B("veils", ("navy", "turquoise", "cyan"), "slow"), [O("bubbles", "cyan", "slow", "low")]),
    T(["forêt", "jungle", "nature", "sous-bois"], ["forest", "jungle", "nature", "woods"],
      B("plasma", ("dark_green", "green", "lime"), "slow"), [O("fireflies", "yellow", "slow", "low")],
      "deep_green_bg"),
    T(["aurore boréale", "aurore", "lumières du nord", "aurores polaires"],
      ["aurora", "northern lights", "aurora borealis", "polar lights"],
      B("veils", ("green", "purple", "turquoise"), "slow"), [O("stars", "white", "slow", "low")]),
    T(["coucher de soleil", "crépuscule", "soleil couchant", "fin de journée"],
      ["sunset", "dusk", "golden hour", "evening sky"],
      B("gradient", ("orange", "magenta", "purple"), "very_slow")),
    T(["lever de soleil", "aube", "matin"], ["sunrise", "dawn", "morning"],
      B("gradient", ("peach", "gold", "pink"), "very_slow")),
    T(["néon", "cyberpunk", "ville la nuit", "futuriste", "tokyo la nuit"],
      ["neon", "cyberpunk", "neon city", "futuristic", "tokyo at night"],
      B("wave", ("magenta", "cyan", "purple"), "fast"), [O("scanner", "cyan", "fast")]),
    T(["synthwave", "retrowave", "années 80", "rétro"], ["synthwave", "retrowave", "80s", "retro"],
      B("gradient", ("magenta", "purple", "orange"), "slow"), [O("scanner", "pink")], "deep_purple_bg"),
    T(["noël", "sapin de noël", "fêtes de fin d'année", "guirlande"],
      ["christmas", "xmas", "christmas tree", "holiday lights"],
      B("wave", ("red", "green", "gold"), "slow"), [O("stars", "gold")], "dark"),
    T(["halloween", "citrouille", "effrayant", "horreur"], ["halloween", "spooky", "pumpkin", "horror"],
      B("plasma", ("orange", "purple", "lime"), "slow"), [O("lightning", "purple", amount="low")], "dark"),
    T(["orage", "tempête", "nuit d'orage"], ["storm", "thunderstorm", "stormy night"],
      B("none"), [O("lightning", "cool_white"), O("rain", "sky_blue", "fast")]),
    T(["espace", "galaxie", "cosmos", "nébuleuse", "univers", "voie lactée"],
      ["space", "galaxy", "cosmos", "nebula", "universe", "milky way"],
      B("plasma", ("purple", "blue", "magenta"), "very_slow", "large"), [O("stars", "white", "slow")]),
    T(["nuit étoilée", "ciel étoilé", "ciel de nuit"], ["starry night", "starry sky", "night sky"],
      B("none"), [O("stars", "warm_white", "slow")]),
    T(["jour de pluie", "averse", "temps pluvieux", "pluie d'automne"],
      ["rainy day", "shower", "drizzle", "rainy weather"],
      B("none"), [O("rain", "sky_blue")]),
    T(["neige", "hiver", "flocons", "blizzard", "tempête de neige"],
      ["snow", "winter", "snowflakes", "blizzard", "snowstorm"],
      B("none"), [O("rain", "white", "slow", size="small")]),
    T(["glace", "glacier", "banquise", "givre"], ["ice", "glacier", "frost", "frozen"],
      B("plasma", ("ice_blue", "cyan", "white"), "slow"), [O("sparks", "white", amount="low")]),
    T(["matrix", "hacker", "code qui tombe"], ["matrix", "hacker", "code rain", "digital rain"],
      B("none"), [O("rain", "lime", "fast", "high")], "black"),
    T(["police", "gyrophare", "sirène", "urgence"], ["police", "siren", "emergency lights", "cop lights"],
      B("gradient", ("red", "blue", "blue"), "very_fast", motion="strobe")),
    T(["arc-en-ciel", "multicolore", "toutes les couleurs", "rgb", "licorne"],
      ["rainbow", "multicolor", "all the colors", "rgb", "unicorn", "colorful"],
      B("wave", rainbow=True)),
    T(["bonbon", "pastel", "barbe à papa", "kawaii"], ["candy", "pastel", "cotton candy", "kawaii"],
      B("plasma", ("pastel_pink", "lavender", "sky_blue"), "slow"), [O("bubbles", "pastel_pink", amount="low")],
      "deep_purple_bg"),
    T(["cerisier", "sakura", "printemps", "fleurs de cerisier", "pétales"],
      ["cherry blossom", "sakura", "spring", "petals"],
      B("gradient", ("pink", "pastel_pink", "white"), "very_slow"), [O("rain", "pastel_pink", "slow", "low")]),
    T(["automne", "feuilles mortes", "forêt en automne"], ["autumn", "fall", "fall leaves", "autumn forest"],
      B("plasma", ("orange", "amber", "burgundy"), "slow"), [O("rain", "orange", "slow", "low")]),
    T(["désert", "sable", "dunes", "sahara"], ["desert", "sand", "dunes", "sahara"],
      B("gradient", ("amber", "gold", "peach"), "very_slow")),
    T(["toxique", "radioactif", "acide", "poison", "nucléaire"], ["toxic", "radioactive", "acid", "poison", "nuclear"],
      B("plasma", ("lime", "green", "yellow")), [O("bubbles", "lime")], "deep_green_bg"),
    T(["royal", "luxe", "élégant", "chic"], ["royal", "luxury", "elegant", "classy"],
      B("gradient", ("gold", "dark_purple", "warm_white"), "slow"), [O("stars", "gold", amount="low")]),
    T(["vampire", "sang", "démoniaque", "enfer"], ["vampire", "blood", "demonic", "hell"],
      B("solid", ("dark_red", "red", "burgundy"), "slow", motion="pulse"), [O("fireflies", "red", "slow", "low")]),
    T(["nuit d'été", "soirée d'été", "campagne la nuit"], ["summer night", "summer evening", "countryside at night"],
      B("none"), [O("fireflies", "yellow", "slow")], "deep_green_bg"),
    T(["disco", "fête", "soirée", "boîte de nuit", "club", "rave"],
      ["disco", "party", "nightclub", "club", "rave", "dance floor"],
      B("spiral", rainbow=True, speed="fast"), [O("sparks", "white", "fast", "high", rainbow=True)]),
    T(["chill", "détente", "lofi", "zen", "méditation", "relaxant", "apaisant", "cosy"],
      ["chill", "relax", "lofi", "zen", "meditation", "relaxing", "cozy", "soothing"],
      B("gradient", ("lavender", "sky_blue", "pastel_pink"), "very_slow", motion="breathe")),
    T(["gaming", "gamer", "adrénaline", "esport", "compétition"], ["gaming", "gamer", "adrenaline", "esports", "competitive"],
      B("wave", rainbow=True, speed="fast"), [O("comet", "white", "fast")]),
    T(["amour", "romantique", "saint-valentin", "cœur"], ["love", "romantic", "valentine", "valentine's day", "heart"],
      B("solid", ("pink", "magenta", "red"), motion="pulse"), [O("bubbles", "red", amount="low")]),
    T(["fantôme", "mystère", "brume", "brouillard", "mystérieux"], ["ghost", "mystery", "mist", "fog", "mysterious"],
      B("veils", ("cool_white", "lavender", "ice_blue"), "very_slow"), [O("fireflies", "white", "slow", "low")]),
    T(["tropical", "plage tropicale", "cocktail", "vacances", "été"],
      ["tropical", "tropical beach", "cocktail", "vacation", "summer"],
      B("gradient", ("turquoise", "coral", "yellow"))),
    T(["soleil", "solaire", "plein soleil", "chaleur"], ["sun", "solar", "sunny", "heat"],
      B("ripples", ("yellow", "gold", "orange"), "slow"), [], "deep_red_bg"),
    T(["lune", "clair de lune", "lunaire"], ["moon", "moonlight", "lunar"],
      B("solid", ("cool_white", "silver", "ice_blue"), "very_slow", motion="breathe"), [O("stars", "white", amount="low")]),
    T(["électrique", "électricité", "tesla", "haute tension"], ["electric", "electricity", "tesla", "high voltage"],
      B("plasma", ("cyan", "purple", "white"), "fast"), [O("lightning", "cyan")]),
    T(["bougie", "chandelle", "lueur de bougie"], ["candle", "candlelight", "candle flame"],
      B("solid", ("amber", "gold", "warm_white"), motion="flicker")),
    T(["alien", "extraterrestre", "ovni", "martien"], ["alien", "ufo", "extraterrestrial", "martian"],
      B("ripples", ("lime", "cyan", "purple")), [O("scanner", "lime")]),
    T(["k2000", "kitt", "cylon"], ["knight rider", "kitt", "cylon"],
      B("none"), [O("scanner", "red", "fast")], "black"),
    T(["feu d'artifice", "feux d'artifice", "14 juillet", "nouvel an"], ["fireworks", "new year", "fourth of july"],
      B("none"), [O("bubbles", "white", "fast", "high", rainbow=True), O("sparks", "gold")]),
    T(["hypnotique", "hypnose", "psychédélique", "trippant"], ["hypnotic", "psychedelic", "trippy", "mesmerizing"],
      B("spiral", rainbow=True)),
    # 4.4: new themes.
    T(["drapeau français", "drapeau de la france", "bleu blanc rouge", "france"], ["french flag", "france"],
      B("gradient", ("blue", "white", "red"), "very_slow"), [], "dark",
      de=["französische Flagge", "Frankreich"], es=["bandera de francia", "bandera francesa", "francia"]),
    T(["drapeau allemand", "allemagne"], ["german flag", "germany"],
      B("gradient", ("black", "red", "gold"), "very_slow"), [], "dark",
      de=["deutsche Flagge", "Deutschland", "Deutschlandfahne", "schwarz rot gold"],
      es=["bandera de alemania", "bandera alemana", "alemania"]),
    T(["drapeau espagnol", "espagne"], ["spanish flag", "spain"],
      B("gradient", ("red", "yellow", "red"), "very_slow"), [], "dark",
      de=["spanische Flagge", "Spanien"], es=["bandera de españa", "bandera española", "españa"]),
    T(["drapeau italien", "italie"], ["italian flag", "italy"],
      B("gradient", ("green", "white", "red"), "very_slow"), [], "dark",
      de=["italienische Flagge", "Italien"], es=["bandera de italia", "bandera italiana", "italia"]),
    T(["piscine", "eau de piscine", "reflets dans l'eau"], ["swimming pool", "pool", "water reflections"],
      B("ripples", ("cyan", "turquoise", "sky_blue"), "slow"), [], "night",
      de=["Schwimmbad", "Pool", "Wasserspiegelungen"], es=["piscina", "reflejos en el agua", "alberca"]),
    T(["cascade", "chute d'eau"], ["waterfall", "cascade"],
      B("veils", ("cyan", "blue", "white")), [O("rain", "white", "fast", "high")], "night",
      de=["Wasserfall"], es=["cascada", "catarata"]),
    T(["bioluminescence", "plancton lumineux", "mer phosphorescente"], ["bioluminescence", "glowing plankton"],
      B("wave", ("navy", "cyan", "turquoise"), "slow"), [O("fireflies", "cyan", "slow")], "night",
      de=["Biolumineszenz", "leuchtendes Plankton", "Meeresleuchten"], es=["bioluminiscencia", "plancton luminoso"]),
    T(["arcade", "jeux vidéo rétro", "borne d'arcade", "rétrogaming"], ["arcade", "retro gaming", "arcade cabinet"],
      B("wave", ("magenta", "cyan", "yellow"), "fast"), [O("comet", "yellow", "fast")], "dark",
      de=["Arcade", "Retro-Gaming", "Spielhalle"], es=["arcade", "videojuegos retro", "máquina recreativa"]),
    T(["saint-patrick", "irlande", "trèfle"], ["st patrick's day", "ireland", "shamrock"],
      B("wave", ("green", "dark_green", "gold"), "slow"), [O("sparks", "gold", amount="low")], "deep_green_bg",
      de=["St. Patrick's Day", "Irland", "Kleeblatt"], es=["san patricio", "irlanda", "trébol"]),
]

for _t, (_de, _es) in zip(THEMES, DE_ES):
    _t["de"], _t["es"] = _de, _es
assert all(t["de"] and t["es"] for t in THEMES), "every theme in German and Spanish"

# --------------------------------------------------------------------------
# Words.
# --------------------------------------------------------------------------

PREFIX_FR = ["", "", "", "", "je veux", "je voudrais", "fais-moi", "crée", "un effet", "mets-moi", "ambiance",
             "un truc", "donne-moi", "j'aimerais", "un éclairage", "une ambiance", "effet", "un effet avec"]
PREFIX_EN = ["", "", "", "", "i want", "make me", "create", "an effect with", "give me", "something like",
             "a vibe of", "lighting like", "i'd like", "make it"]
SUFFIX_FR = ["", "", "", " stp", " s'il te plaît", " pour mon setup", " pour mon pc", "!", "..."]
SUFFIX_EN = ["", "", "", " please", " for my setup", " for my pc", "!", "..."]

# Colours a person names (background-only ids are named as "dark" / "night").
NAMEABLE = [c for c in COLORS
            if c not in ("deep_purple_bg", "deep_red_bg", "deep_green_bg", "black", "dark", "night")]
BG_NAMEABLE = ["black", "dark", "night", "navy", "dark_purple", "dark_red", "dark_green",
               "burgundy", "deep_purple_bg", "deep_red_bg", "deep_green_bg", "indigo", "brown"]


def fr_color(cid, form="ms"):
    return COLORS[cid][1][form]


def en_color(cid):
    return random.choice(COLORS[cid][2])


def join_fr(items):
    if len(items) == 1:
        return items[0]
    return ", ".join(items[:-1]) + " et " + items[-1]


def join_en(items):
    if len(items) == 1:
        return items[0]
    return ", ".join(items[:-1]) + " and " + items[-1]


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


def de(word, s):
    """"beaucoup de" + "étoiles" → "beaucoup d'étoiles"."""
    if word.endswith(" de") and s[:1] in "aeiouéèêh":
        return word[:-3] + " d'" + s
    return word + " " + s


def plural(form):
    return form in ("mp", "fp")


# --------------------------------------------------------------------------
# A layer in words. `spec`: what is said about it (None = not said).
# --------------------------------------------------------------------------


def fr_layer(noun, form, articles, colors=None, rainbow=False, speed=None, amount=None, size=None,
             direction=None, motion=None, verbs=()):
    fi = FORM_INDEX[form]
    head = random.choice(articles) if articles else random.choice(["des" if plural(form) else
                                                                    ("une" if form == "fs" else "un"), ""])
    pre = ""
    if size:
        pre = random.choice(SIZE_WORDS[size][0])[fi] + " "
    core = pre + noun
    if amount and plural(form) and random.random() < 0.8:
        core = de(random.choice(AMOUNT_WORDS[amount][0]), core)
        head = ""
        amount = None
    parts = [head, core] if head else [core]
    if colors:
        how = random.random()
        if how < 0.75:
            parts.append(join_fr([fr_color(c, form) for c in colors]))
        else:
            parts.append(random.choice(["en ", "de couleur "]) + join_fr([fr_color(c) for c in colors]))
    if rainbow:
        if random.random() < 0.6:
            parts.append(RAINBOW_FR[0][fi])
        else:
            parts.append(random.choice(RAINBOW_FR[1]))
    if amount:
        parts.append(random.choice(AMOUNT_WORDS[amount][1])[fi])
    verb = None
    if motion:
        options = MOTION_WORDS[motion][0]
        m = random.choice(options)
        verb = m[1 if plural(form) else 0] if isinstance(m, tuple) else m
    elif verbs and random.random() < 0.45:
        verb = random.choice(verbs)[1 if plural(form) else 0]
    if speed:
        adverbs, adjectives, _ = SPEED_WORDS[speed]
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
        parts.append(random.choice(DIRECTION_WORDS[direction][0]))
    return " ".join(p for p in parts if p)


def en_layer(noun, countable, colors=None, rainbow=False, speed=None, amount=None, size=None, direction=None,
             motion=None, verbs=()):
    pre = []
    if amount and random.random() < 0.8:
        pre.append(random.choice(AMOUNT_WORDS[amount][2]))
        amount = None
        countable = False
    speed_after = None
    if speed:
        word, adjective = random.choice(SPEED_WORDS[speed][2])
        if adjective and random.random() < 0.6:
            pre.append(word)
        else:
            speed_after = word
    if size:
        pre.append(random.choice(SIZE_WORDS[size][1]))
    if rainbow and random.random() < 0.6:
        pre.append(random.choice(RAINBOW_EN[0]))
        rainbow = False
    if colors:
        if random.random() < 0.8:
            pre.append(join_en([en_color(c) for c in colors]))
        else:
            colors_after = "in " + join_en([en_color(c) for c in colors])
            colors = colors_after
    phrase = " ".join(pre + [noun])
    if countable and random.random() < 0.6:
        phrase = ("an " if phrase[0] in "aeiou" else "a ") + phrase
    parts = [phrase]
    if isinstance(colors, str):
        parts.append(colors)
    if rainbow:
        parts.append(random.choice(RAINBOW_EN[1]))
    if amount:
        parts.append(random.choice(AMOUNT_AFTER_EN[amount]))
    if motion:
        parts.append(random.choice(MOTION_WORDS[motion][1]))
    elif verbs and random.random() < 0.4:
        parts.append(random.choice(verbs))
    if speed_after:
        parts.append(speed_after)
    if direction:
        parts.append(random.choice(DIRECTION_WORDS[direction][1]))
    return " ".join(p for p in parts if p)


# --------------------------------------------------------------------------
# Example.
# --------------------------------------------------------------------------


def pick_colors(k_weights=(5, 4, 3, 1)):
    n = random.choices([0, 1, 2, 3], weights=k_weights)[0]
    return random.sample(NAMEABLE, n)


def maybe(p):
    return random.random() < p


def free_overlay():
    kind = random.choice(list(OVERLAY_NOUNS))
    said = {}
    if maybe(0.55):
        said["colors"] = [random.choice(NAMEABLE)]
    elif maybe(0.08):
        said["rainbow"] = True
    if maybe(0.3):
        said["speed"] = random.choice(SPEEDS)
    if kind not in ("scanner",) and maybe(0.25):
        said["amount"] = random.choice(["low", "high"])
    if maybe(0.15):
        said["size"] = random.choice(["small", "large"])
    if kind in OVERLAY_DIRECTIONAL and maybe(0.25):
        said["direction"] = random.choice(list(DIRECTION_WORDS))
    return kind, said


def free_base(colorless=False):
    kind = random.choice(list(BASE_NOUNS))
    said = {}
    if not colorless:
        if maybe(0.08):
            said["rainbow"] = True
        else:
            cols = pick_colors((3, 4, 3, 1) if kind != "solid" else (3, 6, 0, 0))
            if cols:
                said["colors"] = cols
    if maybe(0.3):
        said["speed"] = random.choice(SPEEDS)
    if kind != "solid" and maybe(0.15):
        said["size"] = random.choice(["small", "large"])
    if kind in BASE_DIRECTIONAL and maybe(0.25):
        said["direction"] = random.choice(list(DIRECTION_WORDS))
    if maybe(0.3 if kind != "solid" else 0.55):
        said["motion"] = random.choice(list(MOTION_WORDS))
    return kind, said


def example():
    """One (text, labels) pair."""
    lang = random.choices(LANGS, weights=LANG_WEIGHTS)[0]
    theme = random.choice(THEMES) if maybe(0.4) else None

    # ---- what is said ------------------------------------------------------
    base_kind, base_said = None, {}
    base_form = "noun"  # "noun", "colors" (colours alone), "motion" (motion alone)
    overlays = []  # [(kind, said)]
    bg_named = None
    loose = {}  # said without a layer (with a theme): colours, speed, rainbow

    if theme:
        r = random.random()
        if r < 0.35:
            pass  # the theme alone
        elif r < 0.55:
            overlays = [free_overlay()]
        elif r < 0.7:
            base_kind, base_said = free_base()
        else:
            cols = pick_colors((0, 5, 3, 1))
            if cols and maybe(0.85):
                loose["colors"] = cols
            if maybe(0.5) or not loose:
                loose["speed"] = random.choice(SPEEDS)
    else:
        r = random.random()
        if r < 0.3:
            base_kind, base_said = free_base()
        elif r < 0.45:
            overlays = [free_overlay()]
        elif r < 0.6:
            base_kind, base_said = free_base()
            overlays = [free_overlay()]
        elif r < 0.72:
            base_kind, base_said = free_base()
            overlays = [free_overlay(), free_overlay()]
        elif r < 0.8:
            overlays = [free_overlay(), free_overlay()]
        elif r < 0.92:
            # Colours alone ("rouge", "bleu et violet qui respire").
            base_form = "colors"
            cols = pick_colors((0, 6, 4, 1))
            base_kind = "solid" if len(cols) == 1 else "gradient"
            base_said = {"colors": cols}
            if maybe(0.4):
                base_said["motion"] = random.choice(list(MOTION_WORDS))
            if maybe(0.25):
                base_said["speed"] = random.choice(SPEEDS)
            if maybe(0.25):
                overlays = [free_overlay()]
        else:
            # A motion alone ("respiration bleue", "stroboscope").
            base_form = "motion"
            base_kind = "solid"
            base_said = {"motion": random.choice(list(MOTION_WORDS))}
            if maybe(0.6):
                base_said["colors"] = [random.choice(NAMEABLE)]
            if maybe(0.3):
                base_said["speed"] = random.choice(SPEEDS)
        while len(overlays) == 2 and overlays[0][0] == overlays[1][0]:
            overlays[1] = free_overlay()
        if (base_kind is None or base_kind not in COVERING) and maybe(0.35):
            bg_named = random.choice(BG_NAMEABLE) if maybe(0.75) else random.choice(NAMEABLE)
    if theme and theme["base"]["kind"] == "none" and maybe(0.25) and base_kind is None:
        bg_named = random.choice(BG_NAMEABLE)

    # ---- the composition ---------------------------------------------------
    comp = {}
    if base_kind is None and theme:
        tb = theme["base"]
        bk = tb["kind"]
        pal = list(tb["pal"]) if tb["pal"] else None
        rainbow = tb["rainbow"]
        speed, size, motion, direction = tb["speed"], tb["size"], tb["motion"], "auto"
        if bk != "none" and "colors" in loose:
            cols = loose["colors"]
            comp_ = COMPANIONS[cols[0]]
            pal = [cols[0], cols[1] if len(cols) > 1 else comp_[0], cols[2] if len(cols) > 2 else comp_[1]]
            rainbow = False
        if bk != "none" and "speed" in loose:
            speed = loose["speed"]
    elif base_kind is None:
        bk = "none"
        pal, rainbow, speed, size, motion, direction = None, False, "normal", "medium", "none", "auto"
    else:
        bk = base_kind
        s = base_said
        rainbow = bool(s.get("rainbow"))
        if s.get("colors"):
            cols = s["colors"]
            comp_ = COMPANIONS[cols[0]]
            pal = [cols[0], cols[1] if len(cols) > 1 else comp_[0], cols[2] if len(cols) > 2 else comp_[1]]
        elif theme and theme["base"]["pal"]:
            pal = list(theme["base"]["pal"])
            rainbow = rainbow or theme["base"]["rainbow"]
        elif theme and theme["base"]["rainbow"]:
            pal, rainbow = None, True
        elif BASE_DEFAULTS[bk] is None:
            pal, rainbow = None, True
        else:
            pal = list(BASE_DEFAULTS[bk])
        if rainbow:
            pal = None
        speed = s.get("speed") or (theme["base"]["speed"] if theme and theme["base"]["kind"] != "none" else "normal")
        size = s.get("size", "medium")
        motion = s.get("motion", "none")
        direction = s.get("direction", "auto")

    comp["base"] = bk
    if bk == "none":
        for k in ("base_c1", "base_c2", "base_c3", "base_rainbow", "base_speed", "base_size", "base_dir"):
            comp[k] = None
        comp["motion"] = "none"
    else:
        comp["base_rainbow"] = "yes" if rainbow else "no"
        if rainbow:
            comp["base_c1"] = comp["base_c2"] = comp["base_c3"] = None
        else:
            comp["base_c1"], comp["base_c2"], comp["base_c3"] = pal
            if bk == "solid":
                comp["base_c2"] = comp["base_c3"] = None
        comp["motion"] = motion
        comp["base_speed"] = speed if (bk != "solid" or motion != "none") else None
        comp["base_size"] = size if bk != "solid" else None
        comp["base_dir"] = direction if bk in BASE_DIRECTIONAL else None

    # Patterns: said ones replace the theme's.
    if overlays:
        ovs = []
        for kind, s in overlays:
            color = None if s.get("rainbow") else (s["colors"][0] if s.get("colors") else
                                                   OVERLAY_DEFAULTS[kind])
            ovs.append(dict(kind=kind, color=color, rainbow=bool(s.get("rainbow")),
                            speed=s.get("speed", "normal"), amount=s.get("amount", "medium"),
                            size=s.get("size", "medium"), direction=s.get("direction", "auto")))
    elif theme:
        ovs = []
        for o in theme["overlays"]:
            ovs.append(dict(kind=o["kind"], color=None if o["rainbow"] else o["color"], rainbow=o["rainbow"],
                            speed=o["speed"], amount=o["amount"], size=o["size"], direction="auto"))
        if theme["base"]["kind"] == "none" and ovs:
            if "colors" in loose:
                ovs[0]["color"], ovs[0]["rainbow"] = loose["colors"][0], False
            if "speed" in loose:
                ovs[0]["speed"] = loose["speed"]
    else:
        ovs = []
    for n in (1, 2):
        o = ovs[n - 1] if len(ovs) >= n else None
        p = f"o{n}"
        if o is None:
            comp[p] = "none"
            for k in ("c", "rainbow", "speed", "amount", "size", "dir"):
                comp[f"{p}_{k}"] = None
            continue
        comp[p] = o["kind"]
        comp[f"{p}_c"] = None if o["rainbow"] else o["color"]
        comp[f"{p}_rainbow"] = "yes" if o["rainbow"] else "no"
        comp[f"{p}_speed"] = o["speed"]
        comp[f"{p}_amount"] = o["amount"] if o["kind"] != "scanner" else None
        comp[f"{p}_size"] = o["size"]
        comp[f"{p}_dir"] = o["direction"] if o["kind"] in OVERLAY_DIRECTIONAL else None

    # Background.
    if bg_named:
        bg = bg_named
    elif theme:
        bg = theme["bg"]
    elif bk in COVERING:
        bg = None
    elif bk != "none":
        bg = COMPANIONS[pal[0]][2] if pal else "night"
    elif ovs:
        bg = COMPANIONS[ovs[0]["color"]][2] if ovs[0]["color"] else "night"
    else:
        bg = "night"
    if bk in COVERING and not bg_named:
        bg = None
    comp["bg"] = bg

    # ---- the words ---------------------------------------------------------
    def contrast(noun_phrase, cols):
        """"des flammes mais en vert", "fire but green"."""
        if lang == "fr":
            return noun_phrase + random.choice([" mais en ", ", mais en ", " mais "]) + \
                join_fr([fr_color(c) for c in cols])
        if lang == "en":
            return noun_phrase + random.choice([" but ", " but in ", ", but "]) + join_en([en_color(c) for c in cols])
        if lang == "es":
            return noun_phrase + random.choice([" pero ", " pero en ", ", pero "]) + ES.join([ES.color(c) for c in cols])
        if maybe(0.5):
            return noun_phrase + random.choice([", aber ", " aber "]) + \
                DE.join([a[1] for a in (DE.color_adj(c) for c in cols)])
        return noun_phrase + random.choice([", aber in ", " aber in "]) + DE.join([DE.color_noun(c) for c in cols])

    def motion_verb(motion, cols):
        """"un truc qui clignote en vert", "make it blink green", "lass es
        grün blinken", "que parpadee en verde"."""
        c = cols[0] if cols else None
        if lang == "fr":
            verbs = [m[0] for m in MOTION_WORDS[motion][0] if isinstance(m, tuple)]
            w = random.choice(["un truc", "quelque chose", "une lumière", "un éclairage"]) + " " + random.choice(verbs)
            return w + (" en " + fr_color(c) if c else "")
        if lang == "en":
            verb = random.choice(EN_MOTION_VERBS[motion])
            if maybe(0.5):
                return "make it " + verb + (" " + en_color(c) if c else "")
            third = EN_THIRD.get(verb, verb + "s")
            return random.choice(["something that ", "a light that "]) + third + (" " + en_color(c) if c else "")
        if lang == "es":
            return random.choice(["que ", "algo que ", "una luz que "]) + ES.MOTION_VERBS[motion] + \
                (" en " + ES.color(c) if c else "")
        bare = DE.color_adj(c)[1] + " " if c else ""
        return random.choice(["lass es ", "es soll ", "Licht, das "]) + bare + DE.MOTION_WORDS[motion][3]

    def base_words(case="nom"):
        s = base_said
        if base_form == "colors":
            cols = s["colors"]
            if lang == "fr":
                how = random.random()
                if how < 0.5:
                    w = join_fr([fr_color(c) for c in cols])
                elif how < 0.75:
                    w = "en " + join_fr([fr_color(c) for c in cols])
                else:
                    w = join_fr([("du " if fr_color(c)[0] not in "aeiouéèêh" else "de l'") + fr_color(c)
                                 for c in cols])
                if base_kind == "solid" and maybe(0.5):
                    w += " " + random.choice(["statique", "fixe", "uni"])
                extra = []
                if s.get("motion"):
                    m = random.choice(MOTION_WORDS[s["motion"]][0])
                    extra.append(m[0] if isinstance(m, tuple) else m)
                if s.get("speed"):
                    extra.append(random.choice(SPEED_WORDS[s["speed"]][0]))
                return " ".join([w] + extra)
            if lang == "es":
                how = random.random()
                if how < 0.6:
                    w = ES.join([ES.color(c) for c in cols])
                elif how < 0.8:
                    w = "en " + ES.join([ES.color(c) for c in cols])
                else:
                    w = "color " + ES.join([ES.color(c) for c in cols])
                if base_kind == "solid" and maybe(0.5):
                    w += " " + random.choice(ES.SOLID_WORDS)[0]
                extra = []
                if s.get("motion"):
                    m = random.choice(ES.MOTION_WORDS[s["motion"]][0])
                    extra.append(m[0] if isinstance(m, tuple) else m)
                if s.get("speed"):
                    extra.append(random.choice(ES.SPEED_WORDS[s["speed"]][0]))
                return " ".join([w] + extra)
            if lang == "de":
                how = random.random()
                nounish = how < 0.65
                if how < 0.45:
                    w = DE.join([DE.color_noun(c) for c in cols])
                elif how < 0.65:
                    w = "in " + DE.join([DE.color_noun(c) for c in cols])
                else:
                    w = DE.join([DE.color_adj(c)[1] for c in cols])
                extra = []
                if base_kind == "solid" and maybe(0.5):
                    solid = random.choice(DE.SOLID_WORDS)
                    if how < 0.45:
                        w = DE.decline(solid, "n") + " " + w
                    else:
                        extra.append(solid)
                if s.get("motion"):
                    parts, phrases, _, _ = DE.MOTION_WORDS[s["motion"]]
                    if how < 0.45 and maybe(0.5) and not w[0].islower():
                        w = DE.decline(random.choice(parts), "n") + " " + w
                    else:
                        extra.append(random.choice(parts + phrases))
                if s.get("speed"):
                    stems, adverbs = DE.SPEED_WORDS[s["speed"]]
                    extra.append(random.choice(stems + adverbs))
                del nounish
                return " ".join([w] + extra)
            w = join_en([en_color(c) for c in cols])
            if base_kind == "solid" and maybe(0.5):
                w = random.choice(["solid", "static", "steady", "plain"]) + " " + w
            extra = []
            if s.get("motion"):
                extra.append(random.choice(MOTION_WORDS[s["motion"]][1]))
            if s.get("speed"):
                extra.append(SPEED_WORDS[s["speed"]][2][0][0])
            return " ".join([w] + extra)
        if base_form == "motion":
            m = s["motion"]
            if maybe(0.25):
                w = motion_verb(m, s.get("colors"))
            elif lang == "de":
                w = random.choice(DE.MOTION_WORDS[m][2])
                if s.get("colors"):
                    c = s["colors"][0]
                    w = (f"{w} in {DE.color_noun(c)}" if maybe(0.5)
                         else f"{DE.color_adj(c)[1]} {random.choice(DE.MOTION_WORDS[m][0])}")
            elif lang == "es":
                w = random.choice(ES.MOTION_WORDS[m][1])
                if s.get("colors"):
                    w = f"{w} {random.choice(['', 'en ', 'de color '])}{ES.color(s['colors'][0])}"
            else:
                w = random.choice(MOTION_WORDS[m][2][0 if lang == "fr" else 1])
                if s.get("colors"):
                    c = s["colors"][0]
                    w = (f"{w} {random.choice(['', 'en '])}{fr_color(c)}" if lang == "fr"
                         else f"{en_color(c)} {w}" if maybe(0.6) else f"{w} in {en_color(c)}")
            if s.get("speed"):
                sp = s["speed"]
                w += " " + (random.choice(SPEED_WORDS[sp][0]) if lang == "fr" else
                            SPEED_WORDS[sp][2][0][0] if lang == "en" else
                            random.choice(ES.SPEED_WORDS[sp][0]) if lang == "es" else
                            random.choice(DE.SPEED_WORDS[sp][0] + DE.SPEED_WORDS[sp][1]))
            return " ".join(w.split())
        cols = s.get("colors")
        but = bool(cols) and maybe(0.08)
        shown = None if but else cols
        if lang == "fr":
            noun, form, arts = random.choice(BASE_NOUNS[base_kind][0])
            w = fr_layer(noun, form, arts, colors=shown, rainbow=s.get("rainbow", False),
                         speed=s.get("speed"), size=s.get("size"), direction=s.get("direction"),
                         motion=s.get("motion"))
        elif lang == "es":
            noun, form, arts = random.choice(ES.BASE_NOUNS[base_kind])
            w = ES.layer(noun, form, arts, colors=shown, rainbow=s.get("rainbow", False),
                         speed=s.get("speed"), size=s.get("size"), direction=s.get("direction"),
                         motion=s.get("motion"))
        elif lang == "de":
            noun, gender = random.choice(DE.BASE_NOUNS[base_kind])
            w = DE.layer(noun, gender, colors=shown, rainbow=s.get("rainbow", False),
                         speed=s.get("speed"), size=s.get("size"), direction=s.get("direction"),
                         motion=s.get("motion"), case=case)
        else:
            noun, countable = random.choice(BASE_NOUNS[base_kind][1])
            w = en_layer(noun, countable, colors=shown, rainbow=s.get("rainbow", False),
                         speed=s.get("speed"), size=s.get("size"), direction=s.get("direction"),
                         motion=s.get("motion"))
        return contrast(w, cols) if but else w

    def overlay_words(kind, s, case="nom"):
        if lang == "fr":
            noun, form = random.choice(OVERLAY_NOUNS[kind][0])
            return fr_layer(noun, form, None, colors=s.get("colors"), rainbow=s.get("rainbow", False),
                            speed=s.get("speed"), amount=s.get("amount"), size=s.get("size"),
                            direction=s.get("direction"), verbs=OVERLAY_VERBS[kind])
        if lang == "es":
            noun, form = random.choice(ES.OVERLAY_NOUNS[kind])
            return ES.layer(noun, form, None, colors=s.get("colors"), rainbow=s.get("rainbow", False),
                            speed=s.get("speed"), amount=s.get("amount"), size=s.get("size"),
                            direction=s.get("direction"), verbs=ES.OVERLAY_VERBS[kind])
        if lang == "de":
            noun, gender = random.choice(DE.OVERLAY_NOUNS[kind])
            return DE.layer(noun, gender, colors=s.get("colors"), rainbow=s.get("rainbow", False),
                            speed=s.get("speed"), amount=s.get("amount"), size=s.get("size"),
                            direction=s.get("direction"), verbs=DE.OVERLAY_VERBS[kind], case=case)
        noun = random.choice(OVERLAY_NOUNS[kind][1])
        countable = noun in ("comet", "shooting star", "meteor", "scanner", "beam", "laser", "sweep", "light bar")
        return en_layer(noun, countable, colors=s.get("colors"), rainbow=s.get("rainbow", False),
                        speed=s.get("speed"), amount=s.get("amount"), size=s.get("size"),
                        direction=s.get("direction"), verbs=OVERLAY_VERBS_EN[kind])

    def bg_words(first=False):
        """The background; `first`: said before the rest ("fond noir, …")."""
        if lang == "fr":
            if first:
                return random.choice(["fond", "sur fond", "un fond"]) + " " + fr_color(bg_named, "ms") + ","
            return random.choice(["sur fond", "sur un fond", "sur un ciel", "avec un fond", "fond"]) + \
                " " + fr_color(bg_named, "ms")
        if lang == "es":
            if first:
                return random.choice(["fondo", "con fondo", "un fondo"]) + " " + ES.color(bg_named, "ms") + ","
            return random.choice(["sobre fondo", "sobre un fondo", "sobre un cielo", "con fondo", "fondo",
                                  "en un fondo"]) + " " + ES.color(bg_named, "ms")
        if lang == "de":
            if first:
                return DE.decline(DE.color_adj(bg_named), "m", "nom", False) + " Hintergrund,"
            return DE.background(bg_named)
        if first:
            return random.choice(["{} background,", "a {} background,", "{} backdrop,"]).format(en_color(bg_named))
        return random.choice(["on a {} background", "over a {} sky", "with a {} background", "on {}",
                              "on a {} backdrop"]).format(en_color(bg_named))

    def theme_words():
        return random.choice(theme[lang])

    def on_top():
        return {"fr": " par-dessus", "en": " on top", "es": " encima", "de": " darüber"}[lang] if maybe(0.12) else ""

    parts = []
    bg_first = bool(bg_named) and maybe(0.2)
    if bg_first:
        parts.append(bg_words(first=True))
    if lang == "de":
        if theme and loose:
            t = theme_words()
            if "colors" in loose:
                cols = loose["colors"]
                t += " in " + DE.join([DE.color_noun(c) for c in cols])
            if "speed" in loose:
                stems, adverbs = DE.SPEED_WORDS[loose["speed"]]
                t += random.choice([" ", ", "]) + random.choice(stems + adverbs)
            parts.append(t)
        elif theme and (base_kind or overlays):
            tmpl = random.choice(["{t} mit {l}", "{l} im {t}-Stil", "{t}, {l}", "{l} wie {t}",
                                  "{t}-Stimmung mit {l}"])
            case = "dat" if "mit {l}" in tmpl else "nom"
            lead = " und ".join(overlay_words(k, s, case) for k, s in overlays) if overlays else base_words(case)
            parts.append(tmpl.format(l=lead, t=theme_words()))
        elif theme:
            parts.append(theme_words())
        elif base_kind and overlays:
            tmpl = random.choice(["{o} über {b}", "{o} auf {b}", "{b} mit {o}", "{b} und {o}", "{b}, {o}",
                                  "{b} + {o}"])
            bcase = "dat" if tmpl in ("{o} über {b}", "{o} auf {b}") else "nom"
            ocase = "dat" if tmpl == "{b} mit {o}" else "nom"
            os_ = [overlay_words(k, s, ocase) for k, s in overlays]
            ov = os_[0] if len(os_) == 1 else f"{os_[0]} und {os_[1]}"
            parts.append(tmpl.format(o=ov + (on_top() if "{b} mit" in tmpl else ""), b=base_words(bcase)))
        elif overlays:
            if len(overlays) == 1:
                parts.append(overlay_words(*overlays[0]))
            else:
                sep = random.choice([" und ", " mit ", ", "])
                first = overlay_words(*overlays[0])
                second = overlay_words(*overlays[1], case="dat" if sep == " mit " else "nom")
                parts.append(first + sep + second)
        elif base_kind:
            parts.append(base_words())
        if bg_named and not bg_first:
            parts.append(bg_words())
        prefix, suffix = random.choice(DE.PREFIX), random.choice(DE.SUFFIX)
    else:
        b = base_words() if base_kind else None
        os_ = [overlay_words(k, s) for k, s in overlays]
        if lang == "fr":
            and_, with_ = " et ", " avec "
            loose_tmpl = None
            theme_tmpls = ["{l} façon {t}", "{l} style {t}", "{t} avec {l}", "{t}, {l}", "{l} ambiance {t}"]
            pair_tmpls = ["{o} sur {b}", "{b} avec {o}", "{b} et {o}", "{b}, {o}", "{b} + {o}"]
        elif lang == "es":
            and_, with_ = " y ", " con "
            theme_tmpls = ["{l} estilo {t}", "{t} con {l}", "{t}, {l}", "{l} ambiente {t}", "{l} tipo {t}"]
            pair_tmpls = ["{o} sobre {b}", "{b} con {o}", "{b} y {o}", "{b}, {o}", "{b} + {o}"]
        else:
            and_, with_ = " and ", " with "
            theme_tmpls = ["{l} {t} style", "{t} with {l}", "{t}, {l}", "{l}, {t} vibe", "{t} style {l}"]
            pair_tmpls = ["{o} over {b}", "{b} with {o}", "{b} and {o}", "{b}, {o}", "{o} on {b}", "{b} + {o}"]
        if theme and loose:
            t = theme_words()
            if lang == "fr":
                if "colors" in loose:
                    t += " " + random.choice(["en ", ""]) + join_fr([fr_color(c) for c in loose["colors"]])
                if "speed" in loose:
                    t += " " + random.choice(SPEED_WORDS[loose["speed"]][0])
            elif lang == "es":
                if "colors" in loose:
                    t += " " + random.choice(["en ", "", "de color "]) + ES.join([ES.color(c) for c in loose["colors"]])
                if "speed" in loose:
                    t += " " + random.choice(ES.SPEED_WORDS[loose["speed"]][0])
            else:
                if "colors" in loose:
                    cols = loose["colors"]
                    t = join_en([en_color(c) for c in cols]) + " " + t if maybe(0.6) else \
                        t + " in " + join_en([en_color(c) for c in cols])
                if "speed" in loose:
                    w, adjective = random.choice(SPEED_WORDS[loose["speed"]][2])
                    t = f"{w} {t}" if adjective and maybe(0.6) else f"{t} {w}"
            parts.append(t)
        elif theme and (b or os_):
            lead = and_.join(os_) if os_ else b
            parts.append(random.choice(theme_tmpls).format(l=lead, t=theme_words()))
        elif theme:
            parts.append(theme_words())
        elif b and os_:
            ov = os_[0] if len(os_) == 1 else f"{os_[0]}{and_}{os_[1]}"
            tmpl = random.choice(pair_tmpls)
            parts.append(tmpl.format(o=ov + (on_top() if tmpl.startswith("{b}") else ""), b=b))
        elif os_:
            parts.append(os_[0] if len(os_) == 1 else random.choice([and_, with_, ", "]).join(os_))
        elif b:
            parts.append(b)
        if bg_named and not bg_first:
            parts.append(bg_words())
        prefix, suffix = {"fr": (PREFIX_FR, SUFFIX_FR), "en": (PREFIX_EN, SUFFIX_EN),
                          "es": (ES.PREFIX, ES.SUFFIX)}[lang]
        prefix, suffix = random.choice(prefix), random.choice(suffix)

    text = " ".join(p for p in [prefix] + parts if p) + suffix
    text = " ".join(text.split())
    if lang == "de" and maybe(0.15):
        text = DE.transliterate(text)
    if maybe(0.3 if lang != "de" else 0.15):
        text = strip_accents(text)
    if maybe(0.25):
        text = text.replace("-", " ")
    if maybe(0.15):
        text = typo(text)
    if lang == "de" and maybe(0.5):
        text = text.lower()
    if maybe(0.2):
        text = text.capitalize()
    elif maybe(0.03):
        text = text.upper()
    return text, comp


if __name__ == "__main__":
    import json
    random.seed(1)
    for _ in range(40):
        t, c = example()
        short = {k: v for k, v in c.items() if v not in (None, "none", "no", "normal", "medium", "auto")}
        print(t, "\n    ", json.dumps(short, ensure_ascii=False))
