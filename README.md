<p align="center">
  <img src="assets/tuxrgb-256.png" width="128" alt="TuxRGB">
</p>

<h1 align="center">TuxRGB</h1>

<p align="center">
  <b>Tout l'éclairage RGB de votre PC, dans une seule application.</b><br>
  Linux (Wayland) et Windows · Material 3 Expressive ou Verre · moteur OpenRGB intégré
</p>

<p align="center">
  <a href="https://github.com/aurelienchartier29-netizen/TuxRGB/releases/latest"><img src="https://img.shields.io/github/v/release/aurelienchartier29-netizen/TuxRGB?label=version&color=7c4dff" alt="Version"></a>
  <a href="https://github.com/aurelienchartier29-netizen/TuxRGB/releases"><img src="https://img.shields.io/github/downloads/aurelienchartier29-netizen/TuxRGB/total?label=t%C3%A9l%C3%A9chargements&color=2e7d32" alt="Téléchargements"></a>
  <img src="https://img.shields.io/badge/Linux-Wayland-1e88e5?logo=linux&logoColor=white" alt="Linux">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4" alt="Windows">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-GPL--2.0--or--later-e53935" alt="Licence GPL-2.0-or-later"></a>
  <a href="#développé-avec-claude"><img src="https://img.shields.io/badge/d%C3%A9velopp%C3%A9%20avec-Claude%20(IA)-d97757" alt="Développé avec Claude (IA)"></a>
</p>

<p align="center">
  <a href="https://github.com/aurelienchartier29-netizen/TuxRGB/releases/latest"><b>Télécharger</b></a> ·
  <a href="docs/INSTALLATION.md">Installation</a> ·
  <a href="docs/FONCTIONNALITES.md">Fonctionnalités</a> ·
  <a href="docs/DEPANNAGE.md">Dépannage</a> ·
  <a href="#english">English</a>
</p>

![TuxRGB](docs/screenshots/02-home.png)

## Ce que fait TuxRGB

- **Tout le matériel RGB** : carte mère, RAM, carte graphique, ventilateurs
  ARGB, watercooling, claviers, souris, bandes LED. Tout ce que gère
  OpenRGB 1.1+, qui est embarqué : rien d'autre à installer.
- **Lumières de la maison** : WLED, Philips Hue et WiZ, Govee, LIFX,
  Nanoleaf, Yeelight, Elgato et TP-Link Kasa, trouvées d'une seule
  recherche sur le réseau et éclairées comme le reste du PC.
- **Prudent par défaut** : l'éclairage de la RAM (et des cartes mères sur
  SMBus) ne s'active qu'à votre demande, avec un avertissement clair, et le
  moteur refuse toute écriture vers les puces SPD des barrettes.
- **LED par LED** : chaque touche du clavier, chaque LED d'une bande ou d'un
  ventilateur peut garder sa propre couleur, peinte à la souris, pendant que
  le reste suit l'effet.
- **Plug & Play** : un périphérique branché pendant que TuxRGB tourne
  s'allume aussitôt avec l'effet en cours.
- **Un canevas à l'image de votre PC** : chaque appareil, chaque canal d'un
  contrôleur (Nollie, hub de ventilateurs) et chaque ventilateur est placé
  et tourné là où il se trouve. Une vague traverse
  vraiment le boîtier, et la synchro écran donne à chaque LED la couleur de
  la zone d'écran qu'elle couvre.
- **20 effets** (aurore, plasma, feu, comète, visualiseur audio, synchro
  écran, moniteur matériel, shaders GLSL…), un effet global ou un effet
  propre par composant, et des fondus partout.
- **Les couleurs de votre musique** (4.7) : la pochette de l'album ou la
  miniature de la vidéo en cours (Spotify, YouTube, VLC…) devient un
  dégradé animé sur vos LED, comme l'arrière-plan d'Apple Music.
- **Effets créés par l'IA** : décrivez une ambiance (« des étoiles dorées sur
  une vague bleu nuit qui respire »), l'IA assemble un nouvel effet : une base,
  son animation et jusqu'à deux motifs par-dessus, chaque calque réglable. Un
  petit modèle dédié, intégré à l'application, qui tourne sur votre PC : rien à
  télécharger, rien n'est envoyé, et il ne s'active que si vous le voulez.
- **Les couleurs du bureau** : accent de KDE Plasma, GNOME, COSMIC ou Windows
  suivi en direct, palette harmonieuse, et des LED réglées pour montrer les
  mêmes couleurs que l'écran.
- **Ventilation** : chaque ventilateur de la carte mère à vitesse fixe ou sur
  une courbe (processeur, carte graphique, carte mère), avec des règles de
  sécurité.
- **Afficheurs** : écrans NZXT Kraken et Corsair, afficheurs numériques
  DeepCool (températures, charge, heure, texte ou image), qui s'éteignent
  avec les LED.
- **Manettes** (Linux, 4.6) : les manettes Xbox, PlayStation et Nintendo
  connectées avec leur batterie et leur firmware, l'intensité du voyant du
  bouton Xbox (en USB, TuxRGB pilote la manette lui-même ; adaptateur sans
  fil : pilote xone), le voyant HOME et les voyants joueur des manettes
  Switch, et l'outil officiel pour les mettre à jour.
- **Discret** : vit dans la zone de notification (environ 15 Mo de RAM),
  éteint les LED avec l'écran, à la mise en veille et à l'arrêt, et se met à
  jour tout seul.

Toutes les fonctionnalités, en détail : [Fonctionnalités](docs/FONCTIONNALITES.md).

## Installation

| | |
|---|---|
| **Linux** | Téléchargez `TuxRGB-…-x86_64.AppImage` dans les [Releases](https://github.com/aurelienchartier29-netizen/TuxRGB/releases/latest), rendez-le exécutable (`chmod +x`) et lancez-le. Rien à compiler, idéal aussi sur Bazzite, Aurora ou Fedora Atomic. Session Wayland et glibc ≥ 2.39. |
| **Windows 10 / 11** | Téléchargez et lancez `TuxRGB-…-Windows-Setup.exe` depuis les [Releases](https://github.com/aurelienchartier29-netizen/TuxRGB/releases/latest) : l'installateur s'occupe d'OpenRGB, du pilote PawnIO et du mode administrateur. |

Au premier lancement, un assistant vérifie le système et configure l'accès au
matériel en une seule fois (mot de passe administrateur), de façon
réversible. Détails : [Installation](docs/INSTALLATION.md) ·
[Windows](docs/WINDOWS.md) · [Sécurité](docs/SECURITE.md).

## Captures

| Pochette de la musique en cours | Appareils et canevas | Ventilation |
|---|---|---|
| ![Pochette](docs/screenshots/28-effects-cover.png) | ![Appareils](docs/screenshots/07-devices.png) | ![Ventilation](docs/screenshots/15-fans.png) |
| **Afficheurs** | **Ventilateurs par connecteur** | **Réglages** |
| ![Afficheurs](docs/screenshots/14-displays.png) | ![Ventilateurs par connecteur](docs/screenshots/10-devices-fans.png) | ![Réglages](docs/screenshots/08-settings.png) |

Toutes les captures : [Fonctionnalités](docs/FONCTIONNALITES.md#captures).

## Documentation

- [Installation et premier lancement](docs/INSTALLATION.md)
- [TuxRGB pour Windows](docs/WINDOWS.md)
- [Fonctionnalités](docs/FONCTIONNALITES.md)
- [Dépannage](docs/DEPANNAGE.md)
- [Sécurité et protection de la RAM](docs/SECURITE.md)
- [Développement : architecture et compilation](docs/DEVELOPPEMENT.md)
- [Notes de version](docs/notes-de-version/)

Un problème, une idée ? Ouvrez une [issue](https://github.com/aurelienchartier29-netizen/TuxRGB/issues) ; le rapport matériel
(Réglages → Accès matériel → « Copier le rapport matériel ») aide beaucoup.

## Développé avec Claude

TuxRGB est développé par Aurélien avec l'aide de
[Claude](https://www.anthropic.com/claude), l'assistant IA d'Anthropic : une
grande partie du code, de la documentation et des traductions a été écrite
avec lui. Les commits publiés le mentionnent comme co-auteur.

## Licences

* TuxRGB : **GPL-2.0-or-later** (`LICENSE`).
* Icônes : Material Symbols Rounded (Apache-2.0, Google), sous-ensemble dans
  `crates/tuxrgb/assets/fonts`.
* OpenRGB 1.1+ (embarqué, processus séparé) : GPL-2.0-or-later, sources dans
  `third_party/openrgb` (voir `third_party/README.md`). Qt 6 : LGPL-3.0.
* `openrgb2` (client SDK, lié au binaire) est publié sous « GPL-2.0 » sans
  mention « or later » dans ses métadonnées, alors que quelques dépendances
  Rust de l'interface (winit, ab_glyph…) sont sous Apache-2.0 seule, une
  combinaison que la FSF juge incompatible avec la GPLv2 seule. À clarifier
  avec l'auteur d'openrgb2 (une autorisation « or later » suffit) avant une
  diffusion large.
* Liste complète : application → Réglages → **Crédits & licences**, et
  `CREDITS.md`.

TuxRGB n'est affilié ni à WhirlwindFX (SignalRGB) ni au projet OpenRGB. Le
manchot de l'icône est Tux, de Larry Ewing (lewing@isc.tamu.edu), créé avec The GIMP,
placé sur un fond RGB.

## English

TuxRGB drives all the RGB lighting of a PC from one application, on Linux
(native Wayland) and Windows 10 / 11: motherboard, RAM, graphics card, ARGB
fans, AIO coolers, keyboards, mice and LED strips, plus network lights
(WLED, Philips Hue and WiZ, Govee, LIFX, Nanoleaf, Yeelight, Elgato, TP-Link
Kasa) found with one search. The OpenRGB 1.1+ engine is built in, so there is
nothing else to install. It also controls fan speeds (fixed or curves) and
the screens of NZXT Kraken, Corsair and DeepCool coolers and cases, and
(on Linux) shows game controllers with their battery and firmware, the Xbox
button light (over USB TuxRGB drives the controller itself; xone driver with
the wireless adapter) and the HOME and player lights of Switch
controllers. The "Cover art" effect (4.7) turns the album cover or the video
thumbnail of what is playing (Spotify, YouTube, VLC…) into a moving gradient
on your LEDs. Every key of a keyboard, every LED of a strip or fan can keep a colour of its own,
painted with the mouse, while the rest follows the effect. A device plugged
in while it runs lights up at once, and the channels of a controller (Nollie,
fan hubs) are placed one by one on the canvas. Describe a mood ("golden
stars over a breathing navy wave") and a small AI model built for TuxRGB
puts a new effect together (a base, its motion, patterns over it), entirely
on your PC and only if you switch it on.
RAM lighting, which writes on the memory bus, is only turned on when you ask,
and the engine refuses any write to the SPD chips of the modules.

TuxRGB is developed by Aurélien with the help of
[Claude](https://www.anthropic.com/claude), Anthropic's AI assistant: much of
the code, documentation and translations was written with it, and the
published commits list it as a co-author.

The interface speaks English, French, German and Spanish (it follows the system language).
Download the AppImage (Linux) or the installer (Windows) from the
[Releases](https://github.com/aurelienchartier29-netizen/TuxRGB/releases/latest) page; a first-run wizard sets up hardware
access. The documentation of this repository is in French; questions and
reports in English are welcome in the [issues](https://github.com/aurelienchartier29-netizen/TuxRGB/issues).
