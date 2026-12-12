"""German words for `gen.py`: a layer of a composition said in German.

German puts the adjectives before the noun, declined for its gender
(m, f, n, pl), its case (a base after "über", "auf" or "mit" is in the
dative) and whether an article comes first: "ein goldener Komet",
"goldene Sterne", "über einer atmenden blauen Welle", "auf schwarzem
Hintergrund". Colours can also follow as nouns ("Flammen in Lila und
Rosa"). Some colour words never decline ("lila", "rosa", "orange").
"""

import random


def D(stem):
    return ("d", stem)


def I(word):
    return ("i", word)


# id → (adjectives, nouns). Several = synonyms.
COLORS = {
    "red": ([D("rot")], ["Rot"]),
    "dark_red": ([D("dunkelrot"), D("blutrot"), D("tiefrot")], ["Dunkelrot", "Blutrot"]),
    "burgundy": ([D("weinrot"), D("bordeauxrot"), I("bordeaux")], ["Bordeaux", "Weinrot"]),
    "pink": ([D("pink"), I("rosa"), I("pink")], ["Pink", "Rosa"]),
    "pastel_pink": ([I("zartrosa"), I("hellrosa"), I("babyrosa"), I("pastellrosa")],
                    ["Zartrosa", "Hellrosa", "Pastellrosa"]),
    "magenta": ([I("magenta"), I("fuchsia")], ["Magenta", "Fuchsia"]),
    "purple": ([I("lila"), D("violett")], ["Lila", "Violett"]),
    "dark_purple": ([I("dunkellila"), D("dunkelviolett")], ["Dunkellila", "Dunkelviolett"]),
    "lavender": ([D("lavendelfarben"), I("flieder"), D("fliederfarben")], ["Lavendel", "Flieder"]),
    "indigo": ([I("indigo"), D("indigoblau")], ["Indigo"]),
    "blue": ([D("blau")], ["Blau"]),
    "navy": ([D("dunkelblau"), D("marineblau"), D("nachtblau")], ["Dunkelblau", "Marineblau", "Nachtblau"]),
    "sky_blue": ([D("himmelblau"), D("hellblau"), D("babyblau")], ["Himmelblau", "Hellblau"]),
    "ice_blue": ([D("eisblau"), D("gletscherblau")], ["Eisblau"]),
    "cyan": ([I("cyan"), D("cyanfarben"), D("aquablau")], ["Cyan", "Aqua"]),
    "turquoise": ([D("türkis"), D("türkisfarben"), D("blaugrün")], ["Türkis", "Petrol"]),
    "green": ([D("grün")], ["Grün"]),
    "dark_green": ([D("dunkelgrün"), D("waldgrün"), D("tannengrün")], ["Dunkelgrün", "Waldgrün"]),
    "mint": ([D("mintgrün"), I("mint")], ["Mint", "Mintgrün"]),
    "lime": ([D("limettengrün"), D("giftgrün"), D("neongrün"), D("hellgrün")],
             ["Limettengrün", "Neongrün", "Giftgrün"]),
    "yellow": ([D("gelb")], ["Gelb"]),
    "gold": ([D("golden"), D("goldfarben"), I("gold")], ["Gold"]),
    "amber": ([D("bernsteinfarben"), I("amber")], ["Bernstein", "Amber"]),
    "orange": ([I("orange"), D("orangefarben"), D("orangen")], ["Orange"]),
    "coral": ([D("korallenrot"), D("lachsfarben"), D("korallenfarben")], ["Koralle", "Lachs", "Korallenrot"]),
    "peach": ([D("pfirsichfarben"), D("apricotfarben")], ["Pfirsich", "Apricot"]),
    "copper": ([D("kupfern"), D("kupferfarben"), D("bronzefarben")], ["Kupfer", "Bronze"]),
    "brown": ([D("braun"), D("schokobraun")], ["Braun", "Schokobraun"]),
    "white": ([D("weiß")], ["Weiß"]),
    "warm_white": ([D("warmweiß")], ["Warmweiß"]),
    "cool_white": ([D("kaltweiß"), D("tageslichtweiß")], ["Kaltweiß", "Tageslicht"]),
    "silver": ([D("silbern"), D("silberfarben"), I("silber")], ["Silber"]),
    "black": ([D("schwarz")], ["Schwarz"]),
    "night": ([D("tiefdunkelblau")], ["Nacht", "Nachthimmel", "tiefes Dunkelblau"]),
    "deep_purple_bg": ([D("tiefviolett")], ["tiefes Violett", "Tiefviolett"]),
    "deep_red_bg": ([D("tiefdunkelrot")], ["tiefes Dunkelrot"]),
    "deep_green_bg": ([D("tiefdunkelgrün")], ["tiefes Dunkelgrün"]),
    "dark": ([D("dunkel")], ["Dunkel", "Dunkelheit"]),
}

ENDINGS = {
    # (case, article?) → gender → ending
    ("nom", False): {"m": "er", "f": "e", "n": "es", "pl": "e"},
    ("nom", True): {"m": "er", "f": "e", "n": "es", "pl": "en"},
    ("dat", False): {"m": "em", "f": "er", "n": "em", "pl": "en"},
    ("dat", True): {"m": "en", "f": "en", "n": "en", "pl": "en"},
}
ARTICLES = {"nom": {"m": "ein", "f": "eine", "n": "ein"}, "dat": {"m": "einem", "f": "einer", "n": "einem"}}


def decline(adj, gender, case="nom", article=False):
    """("d", "rot") → "rote", "roter", "rotem"…; ("i", "lila") → "lila".
    `adj` may also be a plain stem string (declinable). A multi-word stem
    declines its last word ("sehr langsam" → "sehr langsame")."""
    if isinstance(adj, str):
        adj = ("d", adj)
    kind, word = adj
    if kind == "i":
        return word
    head, _, last = word.rpartition(" ")
    end = ENDINGS[(case, article)][gender]
    if last.endswith("el"):
        last = last[:-2] + "l"  # dunkel → dunkle
    out = last + end
    return (head + " " + out) if head else out


def color_adj(cid):
    return random.choice(COLORS[cid][0])


def color_noun(cid):
    return random.choice(COLORS[cid][1])


def join(items, word="und"):
    if len(items) == 1:
        return items[0]
    return ", ".join(items[:-1]) + f" {word} " + items[-1]


BASE_NOUNS = {
    "solid": [("Licht", "n"), ("Dauerlicht", "n"), ("Farbe", "f"), ("Beleuchtung", "f"), ("Grundfarbe", "f")],
    "gradient": [("Farbverlauf", "m"), ("Verlauf", "m"), ("Farbübergang", "m"), ("Übergang", "m")],
    "wave": [("Welle", "f"), ("Wellen", "pl"), ("Wellenbewegung", "f"), ("Wogen", "pl")],
    "plasma": [("Plasma", "n"), ("Wolken", "pl"), ("Farbwolken", "pl"), ("Fluid", "n")],
    "flames": [("Flammen", "pl"), ("Feuer", "n"), ("Flamme", "f")],
    "veils": [("Schleier", "pl"), ("Lichtvorhänge", "pl"), ("Lichtschleier", "pl"), ("Vorhänge", "pl")],
    "ripples": [("Kreise", "pl"), ("Ringe", "pl"), ("Wellenringe", "pl"), ("Kreiswellen", "pl")],
    "spiral": [("Spirale", "f"), ("Strudel", "m"), ("Wirbel", "m"), ("Vortex", "m")],
}

OVERLAY_NOUNS = {
    "stars": [("Sterne", "pl"), ("Glitzer", "m"), ("Lichtpunkte", "pl"), ("Sternchen", "pl")],
    "rain": [("Regen", "m"), ("Tropfen", "pl"), ("Regentropfen", "pl")],
    "comet": [("Komet", "m"), ("Kometen", "pl"), ("Sternschnuppe", "f"), ("Sternschnuppen", "pl"),
              ("Meteor", "m"), ("Meteore", "pl")],
    "scanner": [("Scanner", "m"), ("Lichtstrahl", "m"), ("Laser", "m"), ("Lichtbalken", "m"), ("Strahl", "m")],
    "fireflies": [("Glühwürmchen", "pl"), ("Lichtkugeln", "pl"), ("Irrlichter", "pl"), ("Partikel", "pl")],
    "bubbles": [("Blasen", "pl"), ("Seifenblasen", "pl"), ("Bläschen", "pl")],
    "lightning": [("Blitze", "pl"), ("Blitz", "m"), ("Blitzschläge", "pl")],
    "sparks": [("Funken", "pl"), ("Konfetti", "n"), ("Glitzerfunken", "pl")],
}

# What a pattern does, as a participle before the noun ("funkelnde Sterne").
OVERLAY_VERBS = {
    "stars": ["funkelnd", "leuchtend", "glitzernd"],
    "rain": ["fallend", "prasselnd", "rieselnd"],
    "comet": ["fliegend", "vorbeiziehend", "rasend"],
    "scanner": ["schwenkend", "wandernd"],
    "fireflies": ["schwebend", "tanzend", "fliegend"],
    "bubbles": ["aufsteigend", "platzend", "wachsend"],
    "lightning": ["zuckend", "einschlagend"],
    "sparks": ["sprühend", "knisternd", "springend"],
}

# Motions: participles (declined before the noun, bare after it), phrases
# after the noun, the motion alone, and the verb ("lass es grün blinken").
MOTION_WORDS = {
    "breathe": (["atmend"], ["mit Atemeffekt", "im Atemrhythmus", "an und aus schwellend"],
                ["Atmen", "Atemeffekt", "atmendes Licht"], "atmen"),
    "pulse": (["pulsierend", "pochend", "schlagend"], ["wie ein Herzschlag", "im Herzschlag-Takt",
                                                        "wie ein schlagendes Herz"],
              ["Puls", "Herzschlag", "Pulsieren"], "pulsieren"),
    "flicker": (["flackernd", "flimmernd"], ["wie eine Kerze", "wie Kerzenlicht"],
                ["Flackern", "Kerzenflackern", "flackerndes Licht"], "flackern"),
    "strobe": (["blinkend", "stroboskopartig"], ["im Stroboskop-Takt", "als Stroboskop", "im Blinktakt"],
               ["Stroboskop", "Blinken", "Strobo", "Blinklicht"], "blinken"),
    "cycle": (["farbwechselnd"], ["mit Farbwechsel", "durch alle Farben wechselnd", "die Farbe wechselnd"],
              ["Farbwechsel", "Farbzyklus", "wechselnde Farben"], "die Farbe wechseln"),
}

SPEED_WORDS = {
    # (adjective stems, extra adverbs)
    "very_slow": (["sehr langsam", "ganz langsam", "superlangsam"], ["in Zeitlupe", "kaum bewegt"]),
    "slow": (["langsam", "sanft", "ruhig", "gemächlich"], []),
    "normal": ([], ["mit normaler Geschwindigkeit", "in normalem Tempo"]),
    "fast": (["schnell", "flott", "lebhaft", "energisch"], []),
    "very_fast": (["sehr schnell", "rasend schnell", "superschnell", "hektisch"],
                  ["mit voller Geschwindigkeit", "blitzschnell"]),
}

AMOUNT_WORDS = {
    "low": (["ein paar", "wenige", "einige", "vereinzelte"], ["hier und da", "vereinzelt"]),
    "high": (["viele", "jede Menge", "massenhaft", "unzählige", "überall"], ["überall", "in Massen"]),
}

SIZE_WORDS = {"small": ["klein", "winzig", "fein"], "large": ["groß", "riesig", "breit"]}

DIRECTION_WORDS = {
    "left_right": ["von links nach rechts", "nach rechts"],
    "right_left": ["von rechts nach links", "nach links"],
    "top_bottom": ["von oben nach unten", "nach unten", "abwärts"],
    "bottom_top": ["von unten nach oben", "nach oben", "aufwärts"],
    "diagonal": ["diagonal", "schräg"],
    "center": ["von der Mitte aus", "aus der Mitte", "vom Zentrum nach außen"],
}

RAINBOW = ([D("bunt"), D("mehrfarbig"), D("regenbogenfarben")],
           ["in Regenbogenfarben", "in allen Farben", "in allen Regenbogenfarben"])

PREFIX = ["", "", "", "", "ich möchte", "ich will", "mach mir", "erstelle", "ein Effekt mit", "gib mir",
          "so etwas wie", "Stimmung:", "Beleuchtung wie", "kannst du", "ich hätte gern", "mach"]
SUFFIX = ["", "", "", " bitte", " für mein Setup", " für meinen PC", "!", "..."]
SOLID_WORDS = ["statisch", "fest", "einfarbig", "konstant", "durchgehend"]


def noun_phrase(noun, gender, case="nom", pre=(), article=None):
    """Adjectives (already chosen, undeclined) + noun, with or without
    an article. `pre`: list of adjective specs."""
    if article is None:
        article = gender != "pl" and random.random() < 0.55
    words = [decline(a, gender, case, article) for a in pre]
    out = " ".join(words + [noun])
    if article:
        out = ARTICLES[case][gender] + " " + out
    return out


def layer(noun, gender, colors=None, rainbow=False, speed=None, amount=None, size=None, direction=None,
          motion=None, verbs=(), case="nom"):
    """A layer in German: modifiers before the noun, the rest after it."""
    pre = []
    lead = ""
    article = None
    after = []
    if amount and random.random() < 0.8 and gender == "pl":
        lead = random.choice(AMOUNT_WORDS[amount][0])
        article = False
        amount = None
    if speed:
        stems, adverbs = SPEED_WORDS[speed]
        if stems and random.random() < 0.6:
            pre.append(random.choice(stems))
        else:
            after.append(random.choice(stems + adverbs))
    if motion:
        parts, phrases, _, _ = MOTION_WORDS[motion]
        r = random.random()
        if r < 0.45:
            pre.append(random.choice(parts))
        elif r < 0.75:
            after.append(random.choice(phrases))
        else:
            after.append(random.choice(parts))
    elif verbs and random.random() < 0.35:
        pre.append(random.choice(verbs))
    if size:
        pre.append(random.choice(SIZE_WORDS[size]))
    if rainbow:
        r = random.random()
        if r < 0.4:
            pre.append(random.choice(RAINBOW[0]))
        elif r < 0.6:
            noun = "Regenbogen" + noun.lower()
        else:
            after.append(random.choice(RAINBOW[1]))
    color_after = None
    if colors:
        r = random.random()
        if r < 0.7:
            adjs = [color_adj(c) for c in colors]
            if len(adjs) == 2 and all(a[0] == "d" for a in adjs) and random.random() < 0.3:
                # "eine rot-weiße Welle"
                pre.append(("d", adjs[0][1] + "-" + adjs[1][1]))
            else:
                pre.append(("join", adjs))
        else:
            color_after = "in " + join([color_noun(c) for c in colors])
    if amount:
        after.append(random.choice(AMOUNT_WORDS[amount][1]))
    if direction:
        after.append(random.choice(DIRECTION_WORDS[direction]))
    if article is None:
        article = gender != "pl" and random.random() < 0.55
    words = []
    for a in pre:
        if isinstance(a, tuple) and a[0] == "join":
            words.append(join([decline(x, gender, case, article) for x in a[1]]))
        else:
            words.append(decline(a, gender, case, article))
    phrase = " ".join(words + [noun])
    if article:
        phrase = ARTICLES[case][gender] + " " + phrase
    if lead:
        phrase = lead + " " + phrase
    parts = [phrase]
    if color_after:
        parts.append(color_after)
    parts += after
    return " ".join(p for p in parts if p)


def background(cid):
    """"auf schwarzem Hintergrund", "vor einem nachtblauen Himmel"."""
    r = random.random()
    if r < 0.12:
        return "Hintergrund " + color_noun(cid)
    if r < 0.22:
        return decline(color_adj(cid), "m", "nom", False) + " Hintergrund"
    noun = random.choice(["Hintergrund", "Hintergrund", "Hintergrund", "Himmel"])
    prep = random.choice(["auf", "vor", "mit", "über"]) if noun == "Hintergrund" else random.choice(["vor", "unter",
                                                                                                    "an"])
    article = random.random() < 0.4
    adj = decline(color_adj(cid), "m", "dat", article)
    return f"{prep} {'einem ' if article else ''}{adj} {noun}"


def transliterate(s):
    """How German is typed without umlauts: ä → ae, ß → ss."""
    for a, b in (("ä", "ae"), ("ö", "oe"), ("ü", "ue"), ("Ä", "Ae"), ("Ö", "Oe"), ("Ü", "Ue"), ("ß", "ss")):
        s = s.replace(a, b)
    return s
