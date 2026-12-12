# Modèle des effets IA

Le modèle qui transforme une description (« des étoiles dorées sur une vague
bleu nuit qui respire ») en effet TuxRGB. Il est entraîné ici, puis livré
compressé dans l'application (`crates/tuxrgb/assets/ai/effect-model.txai.z`).

| Fichier | Rôle |
|---|---|
| `vocab.py` | ce que le modèle sait produire : les calques d'une composition (base, animation, motifs), les couleurs (avec leurs noms français et anglais), vitesses, quantités, tailles, directions |
| `lang_de.py`, `lang_es.py` | l'allemand et l'espagnol (4.4) : couleurs, noms des calques, accords (genre, nombre, cas en allemand), tournures |
| `gen.py` | exemples d'entraînement : une composition tirée au hasard (ou un thème), dite en français, anglais, allemand ou espagnol, chaque calque avec ses mots (fautes, accents ou trémas manquants compris) |
| `train.py` | le modèle, son entraînement (JAX, sur processeur), l'export `model.txai` et `parity.json` |
| `parity.json` | quelques descriptions avec ce que le modèle exporté calcule : le test Rust `built_in_model_matches_the_training` vérifie que l'application calcule la même chose |
| `realtest.py` | le score d'un modèle sur des descriptions écrites à la main dans les quatre langues (pas par `gen.py`) : `python3 realtest.py model.txai -v` |

## Le modèle

Un petit transformer de caractères (6 couches, dimension 128, 870 000
paramètres depuis la 4.4) : pour chacune des 24 sorties (la base, ses trois couleurs, sa
vitesse, sa taille, sa direction, son animation, le fond, puis pour chacun
des deux motifs son type, sa couleur, sa vitesse, sa quantité, sa taille et
sa direction), une requête apprise regarde la partie du texte qui en parle,
puis choisit une valeur. Poids en int8 (une échelle par colonne) :
environ 950 Ko, 890 Ko une fois compressé.

Les réglages qui ne comptent pas pour une composition (les couleurs d'un
motif absent, le fond sous une base qui couvre tout) ne sont pas appris :
leur erreur n'entre pas dans l'entraînement.

Il ne produit jamais de code : ses choix deviennent les réglages de l'effet
« Composition » de TuxRGB (`crates/tuxrgb/src/ai/design.rs`,
`crates/tuxrgb-core/src/effects/compose.rs`), dessiné par le moteur comme
les autres. L'application charge le modèle seulement pendant la création
d'un effet (quelques millisecondes), puis le libère.

## Réentraîner

```sh
python3 -m venv venv && venv/bin/pip install jax optax numpy
cd tools/ai-effects
../../venv/bin/python train.py 16000       # environ quatre heures sur 2 cœurs
python3 -c "import zlib; open('../../crates/tuxrgb/assets/ai/effect-model.txai.z','wb').write(zlib.compress(open('model.txai','rb').read(), 9))"
cargo test --release -p tuxrgb ai::        # dont la parité avec parity.json
```

Un point de reprise (`checkpoint.pkl`) est enregistré au fil de
l'entraînement : relancer la même commande reprend là où il s'est arrêté.

Les données sont entièrement synthétiques (`gen.py`) : aucune donnée
d'utilisateur, aucun modèle extérieur.
