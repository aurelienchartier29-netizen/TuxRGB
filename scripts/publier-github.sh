#!/usr/bin/env bash
# Publie TuxRGB sur GitHub en une seule commande :
#   1. installe l'outil GitHub (gh) s'il manque,
#   2. connecte ce terminal à votre compte GitHub (une fois, via le navigateur),
#   3. configure Git (nom + adresse e-mail privée « noreply » de GitHub),
#   4. crée le dépôt s'il n'existe pas, sa description, ses sujets et son lien,
#   5. met les liens du projet (README, métadonnées) à l'adresse de votre dépôt,
#   6. envoie tout le code source,
#   7. publie la release vX.Y.Z : l'AppImage Linux et l'installateur Windows
#      dans la même release (c'est là que TuxRGB cherche ses mises à jour).
#
# Utilisation (depuis le dossier où sont les fichiers téléchargés, ou depuis
# le dossier du projet) :
#   bash publier-github.sh            # dépôt « TuxRGB »
#   bash publier-github.sh MonDepot   # autre nom de dépôt
#
# Relancer le script ne casse rien : il met à jour ce qui existe déjà.
set -euo pipefail

REPO_NAME="${1:-TuxRGB}"
DESCRIPTION="Tout l'éclairage RGB du PC, la ventilation et les afficheurs, dans une seule application pour Linux (Wayland) et Windows. OpenRGB intégré, rien d'autre à installer."
TOPICS=(rgb openrgb linux windows wayland kde-plasma gnome rust iced appimage argb lighting fan-control material-design wled philips-hue govee nanoleaf)

bleu() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }
ok() { printf '\033[1;32m✔ %s\033[0m\n' "$*"; }
erreur() { printf '\033[1;31m✘ %s\033[0m\n' "$*" >&2; exit 1; }

# ---------------------------------------------------------------------------
# 0. Trouver le projet (et décompresser l'archive si besoin)
# ---------------------------------------------------------------------------
bleu "Recherche du projet TuxRGB"
DL="${XDG_DOWNLOAD_DIR:-$HOME/Téléchargements}"
[ -d "$DL" ] || DL="$HOME/Downloads"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

PROJECT=""
# L'archive la plus récente téléchargée (les navigateurs renomment les
# téléchargements répétés : « …zip(1).part00 », « …zip (1).part00 »).
NEWEST=""
for d in "$PWD" "$HERE" "$DL"; do
  for f in "$d"/TuxRGB_FullProject*part00 "$d"/TuxRGB_FullProject*.zip; do
    [ -f "$f" ] || continue
    if [ -z "$NEWEST" ] || [ "$f" -nt "$NEWEST" ]; then
      NEWEST="$f"
    fi
  done
done

if [ -n "$NEWEST" ]; then
  PARTS_DIR="$(cd "$(dirname "$NEWEST")" && pwd)"
  cd "$PARTS_DIR"
  ZIP="$PARTS_DIR/.TuxRGB_FullProject-publication.zip"
  case "$NEWEST" in
    *part00)
      PREFIX="${NEWEST%part00}"
      for n in 01 02; do
        [ -f "${PREFIX}part$n" ] || erreur "Il manque ${PREFIX##*/}part$n à côté de ${NEWEST##*/} : téléchargez toutes les parties (.part00, .part01…)."
      done
      # Les parties de cette livraison seulement : une partie restée d'une
      # livraison précédente (qui en avait plus, téléchargée plus d'une
      # heure avant .part00) n'est pas ajoutée au bout de l'archive.
      : > "$ZIP"
      for p in "${PREFIX}"part[0-9][0-9]; do
        [ -f "$p" ] || continue
        if [ $(( $(stat -c %Y "$NEWEST") - $(stat -c %Y "$p") )) -gt 3600 ]; then
          echo "Partie ignorée (d'une livraison précédente) : ${p##*/}"
          continue
        fi
        cat "$p" >> "$ZIP"
      done ;;
    *) cp "$NEWEST" "$ZIP" ;;
  esac
  unzip -tq "$ZIP" >/dev/null || erreur "Archive incomplète ou abîmée (${NEWEST##*/}) : retéléchargez toutes les parties (.part00, .part01…)."
  ok "Archive : ${NEWEST##*/} ($(date -r "$NEWEST" '+%d/%m/%Y %H:%M'))"
  # Même dossier qu'avant : un dépôt Git déjà présent y est conservé.
  TARGET="$PARTS_DIR/TuxRGB-2.0.2"
  # Liste des fichiers de l'archive : ceux qui n'y sont plus (renommés ou
  # supprimés dans la nouvelle version) seront retirés du dépôt à l'étape 6.
  ARCHIVE_LIST="$(mktemp)"
  unzip -Z1 "$ZIP" > "$ARCHIVE_LIST"
  unzip -oq "$ZIP" -d "$TARGET"
  rm -f "$ZIP"
  PROJECT="$TARGET/TuxRGB"
else
  for candidate in "$PWD" "$HERE/.." "$HERE"; do
    if [ -f "$candidate/Cargo.toml" ] && [ -d "$candidate/crates/tuxrgb" ]; then
      PROJECT="$(cd "$candidate" && pwd)"
      break
    fi
  done
  [ -n "$PROJECT" ] || erreur "Archive TuxRGB introuvable : placez ce script à côté de TuxRGB_FullProject.zip.part00, .part01… (ou dans le dossier du projet)."
fi
cd "$PROJECT"
VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
APPIMAGE="dist/TuxRGB-$VERSION-x86_64.AppImage"
[ -f "$APPIMAGE" ] || erreur "$APPIMAGE introuvable dans $PROJECT."
ok "Projet : $PROJECT (version $VERSION)"

# ---------------------------------------------------------------------------
# 1. Outil GitHub (gh)
# ---------------------------------------------------------------------------
bleu "Outil GitHub (gh)"
export PATH="$HOME/.local/bin:$PATH"
if ! command -v gh >/dev/null 2>&1; then
  if command -v brew >/dev/null 2>&1; then
    brew install gh
  else
    # Sans Homebrew : la version officielle, dans ~/.local/bin (rien à
    # installer dans le système, compatible Bazzite / Silverblue).
    command -v curl >/dev/null 2>&1 || erreur "curl est nécessaire pour télécharger gh."
    url="$(curl -fsSL https://api.github.com/repos/cli/cli/releases/latest |
      grep -o 'https://[^"]*linux_amd64\.tar\.gz' | head -1)"
    [ -n "$url" ] || erreur "Impossible de trouver le téléchargement de gh."
    tmp="$(mktemp -d)"
    curl -fsSL "$url" | tar -xz -C "$tmp"
    mkdir -p "$HOME/.local/bin"
    install -m 755 "$tmp"/gh_*/bin/gh "$HOME/.local/bin/gh"
    rm -rf "$tmp"
  fi
fi
ok "$(gh --version | head -1)"

# ---------------------------------------------------------------------------
# 2. Connexion au compte GitHub
# ---------------------------------------------------------------------------
bleu "Connexion à GitHub"
if ! gh auth status --hostname github.com >/dev/null 2>&1; then
  echo "Un code va s'afficher : copiez-le, puis validez-le dans le navigateur qui s'ouvre."
  gh auth login --hostname github.com --git-protocol https --web --scopes "repo,workflow"
fi
gh auth setup-git --hostname github.com
LOGIN="$(gh api user --jq .login)"
USER_ID="$(gh api user --jq .id)"
ok "Connecté en tant que $LOGIN"

# ---------------------------------------------------------------------------
# 3. Identité Git (adresse privée de GitHub : votre e-mail reste caché)
# ---------------------------------------------------------------------------
bleu "Identité Git"
if [ -z "$(git config --global user.name || true)" ]; then
  NAME="$(gh api user --jq '.name // .login')"
  git config --global user.name "${NAME:-$LOGIN}"
fi
if [ -z "$(git config --global user.email || true)" ]; then
  git config --global user.email "$USER_ID+$LOGIN@users.noreply.github.com"
fi
git config --global init.defaultBranch main
ok "$(git config --global user.name) <$(git config --global user.email)>"

# ---------------------------------------------------------------------------
# 4. Dépôt GitHub
# ---------------------------------------------------------------------------
REPO="$LOGIN/$REPO_NAME"
URL="https://github.com/$REPO"
bleu "Dépôt $URL"
if ! gh repo view "$REPO" >/dev/null 2>&1; then
  gh repo create "$REPO" --public --description "$DESCRIPTION"
  ok "Dépôt créé"
else
  ok "Dépôt existant"
fi
topic_args=()
for t in "${TOPICS[@]}"; do topic_args+=(--add-topic "$t"); done
gh repo edit "$REPO" \
  --description "$DESCRIPTION" \
  --homepage "$URL/releases/latest" \
  --enable-issues \
  "${topic_args[@]}" >/dev/null
ok "Description, sujets et lien de téléchargement configurés"

# ---------------------------------------------------------------------------
# 5. Liens du projet vers votre dépôt
# ---------------------------------------------------------------------------
bleu "Liens du projet"
sed -i "s#https://github.com/tuxrgb/TuxRGB#$URL#g" Cargo.toml data/io.github.tuxrgb.TuxRGB.metainfo.xml
sed -i "s#https://github.com/[A-Za-z0-9_.-]*/TuxRGB#$URL#g" packaging/windows/tuxrgb.nsi packaging/windows/LIRE-MOI-Windows.txt crates/tuxrgb/src/update.rs
sed -i "s#https://api.github.com/repos/[A-Za-z0-9_.-]*/TuxRGB/#https://api.github.com/repos/$REPO/#g" crates/tuxrgb/src/update.rs
sed -i "s#https://raw.githubusercontent.com/tuxrgb/TuxRGB/#https://raw.githubusercontent.com/$REPO/#g" data/io.github.tuxrgb.TuxRGB.metainfo.xml
if grep -q "depuis la page \*\*Releases\*\* du dépôt GitHub" README.md; then
  sed -i "s#depuis la page \*\*Releases\*\* du dépôt GitHub#depuis la page [**Releases**]($URL/releases/latest) du dépôt GitHub#" README.md
fi
ok "README, Cargo.toml et métadonnées pointent vers $URL"

# ---------------------------------------------------------------------------
# 6. Code source
# ---------------------------------------------------------------------------
bleu "Envoi du code source"
[ -d .git ] || git init -q
git checkout -q -B main
# Les AppImage et installateurs vont dans les releases, jamais dans le dépôt.
git rm -r -q --cached --ignore-unmatch 'dist/*.AppImage' 'dist/*.AppImage.sha256' \
  'dist/*.exe' 'dist/*.exe.sha256' >/dev/null
if [ -n "${ARCHIVE_LIST:-}" ] && [ -s "$ARCHIVE_LIST" ]; then
  git ls-files -z | while IFS= read -r -d '' f; do
    if ! grep -qxF "TuxRGB/$f" "$ARCHIVE_LIST"; then
      git rm -q --cached -- "$f" && rm -f -- "$f"
      echo "Retiré (plus dans le projet) : $f"
    fi
  done
  rm -f "$ARCHIVE_LIST"
fi
git add -A
if git diff --cached --quiet; then
  ok "Rien de nouveau à enregistrer"
else
  # Claude (Anthropic) a écrit une grande partie de TuxRGB avec Aurélien :
  # GitHub l'affiche comme co-auteur de chaque mise à jour.
  git commit -q -m "TuxRGB $VERSION – mise à jour du $(date '+%d/%m/%Y %H:%M')" \
    -m "Co-Authored-By: Claude <noreply@anthropic.com>"
  ok "Modifications enregistrées (TuxRGB $VERSION)"
fi
if git remote get-url origin >/dev/null 2>&1; then
  git remote set-url origin "$URL.git"
else
  git remote add origin "$URL.git"
fi
if ! git push -u origin main 2>/tmp/tuxrgb-push.log; then
  cat /tmp/tuxrgb-push.log >&2
  echo
  echo "GitHub contient déjà un historique différent (par exemple un README créé sur le site)."
  read -r -p "Le remplacer par cette version du projet ? [o/N] " answer
  case "$answer" in
    o|O|oui|Oui|y|Y) git push -u origin main --force ;;
    *) erreur "Envoi annulé : rien n'a été modifié sur GitHub." ;;
  esac
fi
ok "Code en ligne : $URL"

# ---------------------------------------------------------------------------
# 7. Release : Linux et Windows ensemble
# ---------------------------------------------------------------------------
TAG="v$VERSION"
WIN_SETUP="dist/TuxRGB-$VERSION-Windows-Setup.exe"
bleu "Release $TAG"
NOTES="$(mktemp)"
{
  echo "## TuxRGB $VERSION"
  echo
  if [ -f "$WIN_SETUP" ]; then
    echo "Éclairage RGB pour Linux et Windows : Material 3 Expressive, moteur OpenRGB intégré (rien d'autre à installer)."
  else
    # Version pour Linux seulement (4.6) : ses notes disent où est celle de Windows.
    echo "Éclairage RGB pour Linux : Material 3 Expressive, moteur OpenRGB intégré (rien d'autre à installer)."
  fi
  echo
  # Notes propres à la version (docs/notes-de-version/X.Y.Z.md), si présentes.
  if [ -f "docs/notes-de-version/$VERSION.md" ]; then
    cat "docs/notes-de-version/$VERSION.md"
    echo
  fi
  cat <<EOF
---

## 🐧 Linux – \`TuxRGB-$VERSION-x86_64.AppImage\`
1. Téléchargez \`TuxRGB-$VERSION-x86_64.AppImage\` ci-dessous
2. Dans un terminal :
   \`\`\`bash
   chmod +x TuxRGB-$VERSION-x86_64.AppImage
   ./TuxRGB-$VERSION-x86_64.AppImage
   \`\`\`
   Ou intégrez-la au menu avec Gear Lever (préinstallé sur Bazzite).

Nécessite une session Wayland et glibc ≥ 2.39 (Fedora 40+, Bazzite, Aurora, Ubuntu 24.04+, Debian 13, Arch, openSUSE Tumbleweed…).

Vérification : \`sha256sum -c TuxRGB-$VERSION-x86_64.AppImage.sha256\`
EOF
  if [ -f "$WIN_SETUP" ]; then
    cat <<EOF

## 🪟 Windows 10 / 11 – \`TuxRGB-$VERSION-Windows-Setup.exe\`
1. Téléchargez \`TuxRGB-$VERSION-Windows-Setup.exe\` ci-dessous
2. Double-cliquez dessus et suivez l'installateur : OpenRGB 1.1 et le pilote PawnIO sont inclus, rien n'est téléchargé
3. Windows SmartScreen peut afficher « Windows a protégé votre ordinateur » (installateur non signé) : **Informations complémentaires → Exécuter quand même**

Une version précédente est déjà installée (comme la 2.0.4 bêta) ? Installez simplement par-dessus : les réglages sont conservés.

Vérification (PowerShell) : \`Get-FileHash TuxRGB-$VERSION-Windows-Setup.exe\` doit donner la valeur du fichier \`.sha256\`.
EOF
  fi
  cat <<EOF

### Mises à jour
Depuis la 2.0.5, TuxRGB se met à jour tout seul : **Réglages → Mises à jour → Rechercher** (ou automatiquement au démarrage). Sur Linux l'AppImage est remplacée, sur Windows l'installateur s'exécute puis relance TuxRGB ; chaque téléchargement est vérifié (SHA-256).
EOF
} > "$NOTES"
FILES=("$APPIMAGE")
[ -f "$APPIMAGE.sha256" ] && FILES+=("$APPIMAGE.sha256")
[ -f "$WIN_SETUP" ] && FILES+=("$WIN_SETUP")
[ -f "$WIN_SETUP.sha256" ] && FILES+=("$WIN_SETUP.sha256")
TITLE="TuxRGB $VERSION"
[ -f "$WIN_SETUP" ] && TITLE="TuxRGB $VERSION (Linux + Windows)"
if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  # Même version republiée (correctifs) : l'étiquette suit le code qui a
  # produit les nouveaux fichiers, qui remplacent les anciens.
  git tag -f "$TAG" HEAD >/dev/null
  git push -q -f origin "refs/tags/$TAG"
  gh release upload "$TAG" "${FILES[@]}" --repo "$REPO" --clobber
  gh release edit "$TAG" --repo "$REPO" --title "$TITLE" --notes-file "$NOTES" --draft=false --latest
  ok "Release $TAG mise à jour (fichiers remplacés)"
else
  gh release create "$TAG" "${FILES[@]}" --repo "$REPO" --target main \
    --title "$TITLE" --notes-file "$NOTES" --latest
  ok "Release $TAG publiée"
fi
rm -f "$NOTES"

# Brouillons de release abandonnés (créés à la main sur le site).
DRAFTS="$(gh release list --repo "$REPO" --json tagName,isDraft --jq '.[] | select(.isDraft) | .tagName' || true)"
if [ -n "$DRAFTS" ]; then
  echo "Brouillons de release trouvés : $(echo "$DRAFTS" | tr '\n' ' ')"
  read -r -p "Les supprimer ? [o/N] " answer
  case "$answer" in
    o|O|oui|Oui|y|Y)
      while read -r d; do [ -n "$d" ] && gh release delete "$d" --repo "$REPO" --yes; done <<<"$DRAFTS"
      ok "Brouillons supprimés" ;;
  esac
fi

bleu "Terminé"
echo "  Dépôt   : $URL"
echo "  AppImage : $URL/releases/latest"
if [ -f "$WIN_SETUP" ]; then
  echo "  Windows  : $URL/releases/latest (TuxRGB-$VERSION-Windows-Setup.exe)"
fi
