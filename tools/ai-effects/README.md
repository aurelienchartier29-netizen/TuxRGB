# Modèle des effets IA

Le modèle qui transforme une description (« des étoiles dorées sur fond bleu
nuit qui scintillent lentement ») en effet TuxRGB. Il est entraîné ici, puis
livré compressé dans l'application
(`crates/tuxrgb/assets/ai/effect-model.txai.z`).

| Fichier | Rôle |
|---|---|
| `vocab.py` | ce que le modèle sait produire : effets, couleurs (avec leurs noms français et anglais), vitesses, quantités, tailles, directions |
| `gen.py` | exemples d'entraînement : une description (français ou anglais, avec fautes et accents manquants) et la recette qu'elle demande |
| `train.py` | le modèle, son entraînement (JAX, sur processeur), l'export `model.txai` et `parity.json` |
| `parity.json` | quelques descriptions avec ce que le modèle exporté calcule : le test Rust `built_in_model_matches_the_training` vérifie que l'application calcule la même chose |

## Le modèle

Un petit transformer de caractères (3 couches, dimension 96, 263 000
paramètres) : pour chaque élément de la recette (effet, trois couleurs, fond,
vitesse, quantité, taille, direction, arc-en-ciel), une requête apprise
regarde la partie du texte qui en parle, puis choisit une valeur. Poids en
int8 (une échelle par colonne) : environ 300 Ko, 280 Ko une fois compressé.

Il ne produit jamais de code : la recette règle un des effets de TuxRGB
(`crates/tuxrgb/src/ai/recipe.rs`), donc un effet IA coûte exactement ce que
coûte cet effet. L'application le charge seulement pendant la création d'un
effet (quelques millisecondes), puis le libère.

## Réentraîner

```sh
python3 -m venv venv && venv/bin/pip install jax optax numpy
cd tools/ai-effects
../../venv/bin/python train.py 8000        # environ une heure sur 2 cœurs
python3 -c "import zlib; open('../../crates/tuxrgb/assets/ai/effect-model.txai.z','wb').write(zlib.compress(open('model.txai','rb').read(), 9))"
cargo test --release -p tuxrgb ai::        # dont la parité avec parity.json
```

Les données sont entièrement synthétiques (`gen.py`) : aucune donnée
d'utilisateur, aucun modèle extérieur.
