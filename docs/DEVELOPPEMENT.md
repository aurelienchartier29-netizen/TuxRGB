# Développement

[← Retour au README](../README.md)

## Architecture

```
┌──────────────────────── processus tuxrgb (Rust) ────────────────────────┐
│ GUI iced 0.14 (Wayland)  ◄── abonnement « services » (tokio) ──┐        │
│  pages · canevas · thème M3  │  ├─ portail Settings / kdeglobals (accent)│
│  ressorts à 60 i/s seulement │  ├─ tray ksni (StatusNotifierItem)       │
│  pendant les animations      │  ├─ captures PipeWire (si effet réactif)  │
│                              │  ├─ afficheurs (thread, USB HID)          │
│                              │  └─ flux d'aperçu ≤ 30 i/s (fenêtre ouverte)
│ moteur d'effets (thread) ── tick fixe si animé, endormi si statique ───┐ │
│   └─ Arc<Frame> ─► watch ─► pont OpenRGB (thread + runtime dédié) ───┐ │ │
└─────────────────────────────────────────────────────────────────────┼─┼─┘
                       SDK OpenRGB v6, 127.0.0.1:6743 (privé)         │
┌──────────────── openrgb --server (OpenRGB 1.1+, embarqué) ──────────▼──┐
│ détection SMBus/I2C · HID · USB · série · réseau → vos périphériques    │
└─────────────────────────────────────────────────────────────────────────┘
```

* **Aperçu immersif** : fenêtre ouverte, le moteur évalue aussi l'effet sur
  une grille de 48 × 27 points couvrant tout le canevas (son propre état,
  même luminosité, saturation et fondus que les LED). L'interface en fait
  une image floutée (flou gaussien des 1 296 points eux-mêmes, puis
  agrandissement ×4 par B-splines cubiques, bords adoucis ; 4.7 : le même
  rendu, à moins de 2/255 près, que l'agrandissement puis les trois flous
  d'avant, pour cinq fois moins de calcul) placée sous les appareils. Les
  LED du canevas sont des « quads » arrondis que le GPU dessine lui-même,
  dans leur propre couche ; les appareils et la grille ne sont dessinés
  qu'une fois (`ui/canvas.rs`, `RigCache`). Rien n'est calculé dans la zone
  de notification.
* **Pochette** (4.7) : `media/` suit les lecteurs tant qu'un effet en a
  besoin. Linux (`mpris.rs`) : signaux `PropertiesChanged` et
  `NameOwnerChanged` des noms `org.mpris.MediaPlayer2.*` (règle `arg0ns`),
  sans interrogation régulière sauf une vérification toutes les 20 s ;
  Windows (`smtc.rs`) : `GlobalSystemMediaTransportControlsSessionManager`,
  lu une fois par seconde. Le lecteur suivi est celui qui joue, le dernier
  lancé d'abord. L'image (limites et règles dans
  [SECURITE.md](SECURITE.md)) devient `tuxrgb_core::cover::CoverArt` : 12 ×
  12 points adoucis, sans les bandes noires des vidéos, et jusqu'à cinq
  couleurs dominantes (k-moyennes en OKLab). `effects/render.rs` déforme et
  tourne ce dégradé sur le canevas, en lumière linéaire, avec un fondu
  entre deux pochettes ; un `CoverState` par groupe de LED, aucune
  allocation par image.
* **Horloge des effets** (4.7) : changer la vitesse ne fait plus sauter
  l'animation (`EffectClock` accumule le temps à la vitesse en cours), et
  elle repart dans un fondu toutes les quatre heures : au-delà, la précision
  du temps en virgule flottante sur 32 bits rendait les effets saccadés
  après plusieurs jours sans redémarrage, et figeait le shader GLSL au bout
  d'une douzaine de jours.
* **Coins arrondis** (4.7, `ui/corners.rs`) : la fenêtre est transparente
  et une dernière passe du GPU efface ses quatre coins (rayon de Breeze,
  5 px). Seulement si le compositeur mélange vraiment la surface : le mode
  choisi par wgpu est lu dans le journal d'iced ; sinon, ou en rendu
  logiciel, coins droits.
* **Réactivité des curseurs** : la saturation est appliquée telle quelle et
  la luminosité lissée dans le moteur (constante de temps 35 ms : la première
  image bouge déjà, ~95 % en 0,1 s) au lieu de relancer un fondu à chaque
  pas ; un curseur qui bouge fait rendre une image tout de suite, sans
  attendre le prochain tic (au plus deux fois la cadence) ; les commandes en
  rafale sont appliquées d'un coup avant chaque image ; côté OpenRGB, la dernière
  image gagne toujours (envoi groupé), et la couleur d'un appareil SMBus
  retenue par la limite de 10 écritures/s est envoyée dès qu'elle est due ;
  les mises à jour D-Bus de la zone de notification sont regroupées (au plus
  une toutes les 150 ms, la dernière valeur toujours envoyée).
* **Moteur d'effets** (`tuxrgb-core`) : rendu en espace « canevas » 16:9,
  cadence fixe (30–120 i/s) avec échéance absolue, **0 réveil pour un effet
  statique** (renvoi de maintien toutes les 10 s, et le moteur se rendort dès
  la fin d'un fondu). Saturation (0–200 %, Okhsv : teinte et valeur
  perceptuelles conservées, courbe douce sans écrêtage au-delà de 100 %,
  mémorisée par couleur) puis luminosité appliquées en logiciel sur chaque
  LED ; fondus en virgule flottante (sinus entrée/sortie)
  depuis ce que les LED affichent, y compris au milieu d'un autre fondu.
  Mesuré en debug : < 0,1 ms par image pour ~300 LED.
* **Plugins OpenRGB, en natif** : les fonctions des plugins *Effects*,
  *Visual Map* et *Hardware Sync* sont réimplémentées en Rust dans TuxRGB
  (leurs sources ne sont pas embarquées) : effets avancés, shaders GLSL
  (convention Shadertoy, `~/.config/tuxrgb/shaders/custom.frag`, rendus par
  wgpu en 128×72 puis échantillonnés à la position de chaque LED), carte
  visuelle (rotation, miroir, poignée de redimensionnement, zone d'écran par
  LED) et moniteur matériel (hwmon `k10temp`/`coretemp`/`amdgpu`,
  `/proc/stat`, `/proc/meminfo`, `nvidia-smi`).
* **Peu de réveils** (4.7.3) : le moteur attend l'image suivante avec sa
  propre alarme (`tuxrgb_core::alarm` : `futex` sous Linux, minuterie haute
  résolution sous Windows) ; les couleurs de tous les appareils partent en
  un seul envoi par image, et leurs accusés de réception sont lus ensemble
  (`SO_RCVLOWAT` sous Linux) ; le serveur lit d'un coup ce qui est arrivé et
  ne renvoie plus à TuxRGB les couleurs qu'il vient de recevoir (correctif
  `0010`). Un appareil lent n'attend personne et ne retient personne.
* **Pont OpenRGB** (`tuxrgb-openrgb`) : trouve le binaire embarqué, le lance
  en `--server --noautoconnect` avec sa propre configuration
  (`~/.config/tuxrgb/openrgb`, n'interfère pas avec un OpenRGB installé),
  `PR_SET_PDEATHSIG` pour qu'il ne survive jamais à TuxRGB, met chaque
  contrôleur en mode *Direct*, n'envoie que les appareils dont les couleurs
  ont changé, se reconnecte et redémarre le serveur si besoin. Un serveur
  OpenRGB externe (port 6742) peut être choisi dans les réglages. Les
  appareils laissés à leur **effet matériel** reçoivent leur mode une fois,
  puis plus aucune couleur (sauf le noir à l'extinction). Les **lumières
  réseau** (WLED, Philips Hue et WiZ, Govee, LIFX, Nanoleaf, Yeelight,
  Elgato, TP-Link Kasa) sont écrites dans les réglages du serveur privé
  (`DDPDevices`, `PhilipsHueDevices`, `GoveeDevices`… de son
  `OpenRGB.json`, le reste du fichier conservé) avant son lancement, avec
  les détecteurs SMBus de la RAM et des cartes mères (`Detectors`, coupés
  tant que l'utilisateur ne les active pas ; liste vérifiée contre les
  sources d'OpenRGB par un test). La recherche (`network::discover`) parle
  le protocole de chaque marque : mDNS en « legacy unicast » (WLED, Elgato,
  Hue, Nanoleaf), scan multicast Govee, `GetService` LIFX, recherche SSDP
  Yeelight, diffusion WiZ et Kasa. Les contrôleurs lents ont un intervalle
  minimal entre deux mises à jour (`network::min_interval`).
* **Ventilateurs par connecteur** (`tuxrgb-core::lighting`) : un connecteur
  divisé en ventilateurs (parts égales, tailles propres à chacun, ou segments
  d'OpenRGB) ; chaque ventilateur est un élément du canevas (anneau de LED
  dans son propre rectangle, rotation et miroir à lui) qui reste dans son
  appareil, à l'endroit des LED du connecteur, tant qu'il n'a pas été
  déplacé.
* **Effets par composant** (`tuxrgb-core::engine`) : les LED d'un même
  appareil qui jouent le même effet propre forment un groupe, rendu à part
  avec son propre état et sa propre horloge, sur leurs positions étirées sur
  leur propre boîte (une vague traverse le ventilateur ou le clavier
  concerné) ; l'effet global continue sans être réinitialisé quand on règle
  un composant. Les entrées (son, écran, capteurs) suivent les besoins de
  l'effet global et de tous les effets propres.
* **Rotation libre** (`tuxrgb-core::layout`) : chaque élément garde son
  rectangle d'origine et un angle quelconque ; LED, zones, ventilateurs
  ancrés, détection au pointeur et poignées sont calculés dans le repère de
  l'élément, en proportions physiques (un carré reste un carré à 45°). Les
  dispositions enregistrées par la 3.0 (quarts de tour) sont converties.
* **Afficheurs** (`crates/tuxrgb/src/displays`) : un thread trouve les
  écrans (`/dev/hidraw*` via sysfs sous Linux, API HID sous Windows, sans
  hidapi ni libusb), lit les mêmes capteurs que le moteur, dessine les écrans
  couleur en logiciel (tiny-skia + Roboto Flex) et envoie à chacun ce qu'il
  affiche à sa cadence. Protocoles réimplémentés d'après liquidctl (Kraken :
  commandes HID et images en bulk USB via usbfs), deepcool-digital-linux
  (rapports HID de 64 octets) et OpenLinkHub (Corsair : flux JPEG en
  rapports de 1024 octets) ; la séquence du Kraken Z est vérifiée octet par
  octet contre celle des tests de liquidctl. Les règles udev installées par
  l'assistant donnent l'accès à ces appareils à l'utilisateur connecté.
* **Manettes** (`crates/tuxrgb/src/controllers`, 4.6, Linux) : un thread lit
  sysfs (périphériques d'entrée avec le bouton `BTN_SOUTH`, hors
  `/sys/devices/virtual`, puis les LED, la batterie et la version du
  firmware de leur périphérique parent) et ne se réveille que sur un
  événement du noyau (socket netlink `NETLINK_KOBJECT_UEVENT`, groupe 1 ;
  relecture toutes les 15 s seulement quand la page est affichée). La
  luminosité d'une LED est écrite dans sysfs si le fichier est modifiable,
  sinon par systemd-logind (`Session.SetBrightness` sur la session de
  l'appelant) : aucune règle udev ni permission pour les autres
  utilisateurs. Les réglages sont réappliqués à chaque connexion (xone remet
  le bouton Xbox à 20/50). Les règles d'accès ajoutent le hidraw Bluetooth
  des manettes PlayStation (`KERNELS=="0005:054C:…"`, uaccess) pour la barre
  lumineuse pilotée par OpenRGB. `controllers::sysfs::demo_tree` fabrique un
  faux sysfs (tests, visite des captures).
* **Manettes Xbox en USB** (`controllers/gip`, 4.6.1) : `xpad` n'expose pas
  le voyant du bouton Xbox et le remet à 20/50 à chaque ouverture ; sur
  demande (« Piloter avec TuxRGB »), TuxRGB prend l'interface GIP
  (classe ff/47/d0) à `xpad` par usbfs (`USBDEVFS_DISCONNECT_CLAIM`, si le
  pilote est `xpad`) et la pilote dans un thread : 4 URB interrupt en
  entrée et 4 en sortie, `poll` sur le nœud usbfs, la manette virtuelle et
  un eventfd. `gip/mod.rs` porte la séquence de démarrage, les paquets
  (voyant `0x0a`, vibrations `0x09`, accusé du bouton Xbox) et la lecture
  des rapports de `xpad.c` (modèles, bouton Partage, palettes Elite) ;
  `gip/uinput.rs` crée une manette virtuelle avec le nom, `phys`, les
  identifiants et les capacités (`capabilities/{ev,key,abs,ff}`) de celle de
  `xpad`, lus avant de la prendre, pour que SDL et Steam la reconnaissent,
  et mélange les effets de vibration comme `ff-memless` ; `gip/usbfs.rs`
  contient les structures et ioctl (vérifiées contre les en-têtes du
  noyau). À l'arrêt : interface relâchée puis `USBDEVFS_CONNECT` (xpad la
  reprend) ; au démarrage, les interfaces GIP Microsoft restées sans pilote
  sont rendues à `xpad`. Le service teste tout cela avec un faux pilote
  (`service::tests`).
* **Fenêtre fermée = zéro GUI** : fermer la fenêtre détruit la surface
  wgpu/Wayland ; le processus reste dans la zone de notification avec le
  moteur et le pont uniquement.
* **GPU basse consommation** par défaut (`WGPU_POWER_PREF=low`) pour ne pas
  réveiller la carte graphique dédiée des portables ; rendu logiciel
  tiny-skia disponible (`--software-render`).
* **Les mêmes couleurs avec les deux rendus** (4.7.3, `theme/light.rs`) : le
  GPU mélange les couleurs en lumière linéaire, avec des dégradés adoucis à
  chaque bout ; tiny-skia mélange les valeurs sRGB en ligne droite, et
  assombrissait le sélecteur de couleur, les halos et les voiles. Les
  opacités (`with_alpha`) et les dégradés (`light::ramp`) sont donc donnés
  au rendu logiciel tels qu'il en tire le résultat du GPU. Une fenêtre que
  le GPU n'a pas su ouvrir passe par le rendu logiciel **une fois** ; après
  deux échecs de suite, le réglage change (`gpu_guard.rs`).
* **Rendu logiciel sans à-coups** (4.7.3) : tiny-skia redessine chaque
  endroit qui a changé, avec tout ce qui s'y trouve. Les LED du canevas ont
  donc une couche à elles, redessinée d'un bloc et non LED par LED, et son
  fond est gardé en image (`ui/canvas.rs`) ; aucune surface n'y a d'ombre
  (`light::shadow`), car une ombre repeinte à chaque image finissait en
  noir ; l'aperçu ralentit pour laisser au fil de l'interface la moitié de
  son temps (`services/preview.rs`). Essai :
  `new_colours_are_one_place_to_draw_again` (`app/fits.rs`).

### Mesures

Build release 4.7.3, cinq appareils de démonstration d'OpenRGB (160 LED),
effet « Vague arc-en-ciel », machine virtuelle à deux cœurs sans GPU (Vulkan
logiciel lavapipe, le cas le plus lourd). « % » : part d'un cœur ; entre
parenthèses, la 4.7.2 mesurée le même jour :

| Situation | TuxRGB (RSS) | OpenRGB embarqué (RSS) | Processeur |
|---|---|---|---|
| Zone de notification, démarré sans fenêtre (`--minimized`) | 19 Mo ; 10 Mo après une minute de repos | 29 Mo | TuxRGB 0,9 % (1,4), OpenRGB 1,2 % (2,5) ; 950 réveils par seconde (1 600) |
| Zone de notification, après avoir fermé la fenêtre | environ 60 Mo (Vulkan logiciel) ; 10 à 15 Mo (tiny-skia) | 29 Mo | idem |
| Fenêtre ouverte, 1320 × 860 | 190 Mo, dont environ 130 Mo pour le Vulkan logiciel (LLVM, mémoire « GPU » émulée) | 29 Mo | 6,4 % (7), hors GPU émulé, à 30 images par seconde |
| Fenêtre ouverte, rendu logiciel (tiny-skia) | 39 Mo | 29 Mo | Material : 54 % pour 23 images par seconde (94 % pour 6) ; Verre : 52 % pour 11 (100 % pour 1,4) |

Un effet statique ne réveille pas le moteur (0 % CPU). Avec un vrai GPU,
la mémoire de la fenêtre dépend surtout du pilote Mesa/NVIDIA chargé (la
mémoire vidéo n'est pas comptée). Fenêtre fermée (`memory.rs`, 4.6.2) :
`malloc_trim`, puis `MADV_PAGEOUT` sur les projections en lecture seule de
fichiers (le code de l'interface et du pilote graphique, que le système ne
décharge pas), et de nouveau toutes les dix minutes ; au plus deux arènes
malloc et quatre threads tokio. La visite des captures (`--screenshot-tour`)
journalise la mémoire fenêtre ouverte, puis dans la zone de notification.

### Arborescence

```
Cargo.toml                    workspace (profil release : LTO, codegen-units=1, strip)
crates/
  tuxrgb/                     application (GUI, services, tray, thème, privilèges)
    src/app/                  état, messages, logique (architecture Elm) : mod.rs (état, aiguillage des messages),
                              message.rs, types.rs, puis un fichier par sujet (lights.rs, devices.rs, effects.rs,
                              look.rs, access.rs, windowing.rs, updates.rs…) ; tour.rs : visite des captures
    src/services/             services d'arrière-plan exposés en abonnement iced : mod.rs (démarrage, commandes),
                              captures.rs (son, écran, capteurs, shaders, lecteurs), preview.rs (images de la fenêtre),
                              power.rs (fin de session, veille, écrans éteints), notify.rs (notifications)
    src/gpu_guard.rs          rendu logiciel quand la fenêtre n'a pas pu s'ouvrir avec le GPU
    src/tray/, src/instance/  icône de notification, une seule copie de TuxRGB (Linux ; Windows : src/win/)
    src/fans/                 ventilation : mod.rs (réglages, page), linux.rs (client du service),
                              windows.rs (contrôleur, processus de garde)
    src/mount.rs              fichiers de l'AppImage gardés jusqu'à la fin de TuxRGB (portée systemd à part)
    src/comeback.rs           fin de session, retour après un plantage du bureau
    src/screen_watch.rs       écrans allumés / éteints (KWin DPMS, Mutter, connecteurs DRM, ext-idle-notify)
    src/media/                effet « Pochette » : lecteurs (mpris.rs, smtc.rs sous Windows), lecture et décodage des images
    src/displays/             afficheurs : hardware_display.rs (modèles, réglages), hid.rs, usb.rs,
                              deepcool.rs, kraken.rs, corsair.rs, render.rs (dessin des écrans)
    src/controllers/          manettes (Linux) : sysfs.rs (détection, LED, faux sysfs), service.rs (thread,
                              réglages, suivi de l'éclairage), uevent.rs (événements du noyau)
    src/theme/                tokens M3 Expressive, ressorts (motion.rs), couleurs HCT, styles (style.rs, glass.rs),
                              thème du système (kde.rs, windows.rs), mêmes couleurs avec les deux rendus (light.rs)
    src/ui/                   accueil, effets, appareils, afficheurs, ventilation (fans.rs, fan_curve.rs), manettes, réglages, crédits, assistant, canevas, sélecteur de couleur,
                              motion (boutons, curseurs, interrupteurs), transition (fondus, dépliage, défilement fluide),
                              backdrop (fond flouté de l'aperçu), corners (coins de la fenêtre),
                              wrap (ce qu'un élément qui en contient un autre lui laisse faire)
    src/privileges/           diagnostic + lancement pkexec du programme d'aide (Windows : *_windows.rs)
    src/update.rs             mises à jour depuis les releases GitHub (AppImage, installateur Windows)
    src/ai/                   effets IA : modèle intégré (assets/ai, compressé), inférence (model.rs),
                              choix du modèle → effet « Composition » (design.rs) ; whats_new.rs : « Quoi de neuf »
    src/win/                  Windows : fenêtre système, tray Win32, mode administrateur…
    build.rs                  Windows : icône, version et manifeste liés à tuxrgb.exe
  tuxrgb-core/                modèle, canevas, effets, moteur multithread (sans dépendance GUI)
    src/effects/params.rs     réglages de chaque effet, valeurs choisies
    src/effects/compose.rs    effet « Composition » des effets IA : base, animation, deux motifs
    src/cover.rs              pochette → dégradé et couleurs dominantes
  tuxrgb-openrgb/             superviseur du serveur OpenRGB + client SDK v6 + règles udev
    src/bridge/               le pont : mod.rs (serveur, connexion), session.rs (une connexion, du premier relevé
                              des appareils à sa fin), devices.rs (contrôleurs et leurs modes), colors.rs (envoi des
                              couleurs, extinction), trouble.rs (serveur qui plante ou ne répond plus)
    src/network/              lumières réseau : recherche, appairage, réglages d'OpenRGB
  tuxrgb-capture/             capture audio PipeWire + FFT, capture d'écran portail + PipeWire
                              (Windows : WASAPI, GDI, compteurs système, superio.rs : contrôleurs de ventilateurs)
    src/worker.rs             fil de capture : départ, fin, abandon s'il ne répond plus
  tuxrgb-helper/              programme d'aide root (std uniquement, install|enable-smbus|enable-fans|reset|status),
                              service de ventilation (fand.rs, fancurve.rs, hwmon.rs)
vendor/openrgb2/              client SDK openrgb2 0.4.1 + correctif de compatibilité OpenRGB 1.0
third_party/openrgb/          sources complètes d'OpenRGB 1.1+ (master), avec les correctifs de patches/
                              (threads des contrôleurs réveillés à la demande au lieu d'une
                              vérification toutes les millisecondes, écritures vers les barrettes
                              refusées…) ; tests/spd-guard.sh : cette protection sur un bus simulé
data/                         .desktop, metainfo AppStream, action Polkit, icônes, règles udev de référence
packaging/                    build-appimage.sh, AppRun, run-tuxrgb.sh, flatpak/ (manifest, cargo-sources.json),
                              windows/ (installateur NSIS, icône .ico, manifeste, installateur PawnIO signé dans vendor/)
dist/                         lanceur Bazzite/Aurora (les binaires sont dans les releases GitHub)
scripts/                      génération des icônes, de la liste des licences, de l'archive, traductions,
                              windows/ (compilation Windows depuis Linux)
tools/ai-effects/             données, entraînement et export du modèle des effets IA (Python, JAX)
```

## Compiler

```sh
# Fedora
sudo dnf install rust cargo clang pipewire-devel qt6-qtbase-devel qt6-linguist hidapi-devel libusb1-devel mbedtls-devel patchelf
# Debian / Ubuntu 24.04+
sudo apt install cargo clang libpipewire-0.3-dev qt6-base-dev qt6-l10n-tools libhidapi-dev libusb-1.0-0-dev libmbedtls-dev patchelf

cargo build --release                         # tuxrgb + tuxrgb-helper
cargo test --workspace                        # environ 400 tests unitaires et d'intégration
cargo clippy --workspace --all-targets        # aucune remarque (règles dans Cargo.toml)
python3 scripts/i18n-check.py                 # textes sans traduction (--unused : traductions de rien)
TUXRGB_OPENRGB=/chemin/openrgb \
  cargo test -p tuxrgb-openrgb -- --ignored --test-threads=1   # bout en bout avec un vrai serveur OpenRGB
bash third_party/tests/spd-guard.sh           # protection des barrettes, sur un bus SMBus simulé
```

Tests d'endurance (4.7.1), courts par défaut dans `cargo test`, à allonger
par des variables : `TUXRGB_MONKEY_STEPS=60000` (et `TUXRGB_MONKEY_SEED`)
clique, tape et envoie des messages au hasard sur les vraies pages
(`crates/tuxrgb/src/monkey.rs`) et dans le moteur d'effets
(`crates/tuxrgb-core/tests/engine_monkey.rs`) ; `TUXRGB_STARTS=150`,
`TUXRGB_UPDATES=12000` et `TUXRGB_RESCANS=400` répètent les départs du moteur
OpenRGB, les envois de couleurs et les détections (tests `--ignored`), à
lancer avec le processeur occupé : c'est ainsi que se montrent les défauts de
synchronisation (correctif `0009`).

Place des textes (4.7.3) : `every_text_has_its_room`
(`crates/tuxrgb/src/app/fits.rs`) dessine environ 130 états de l'application
(chaque page, chaque effet, chaque réglage, chaque problème signalé, de vrais
noms d'appareils) dans les quatre langues, à la plus petite taille de la
fenêtre et à la taille habituelle, et refuse un texte coupé, écrasé ou posé
sur un autre. `TUXRGB_FITS_SHOTS=dossier` garde une image des pages en défaut
(et de celles dont le nom contient `TUXRGB_FITS_OF`) ;
`TUXRGB_FITS_FONT="Noto Sans"` mesure avec la police d'un bureau. Un texte qui
manque de place : `crates/tuxrgb/src/ui/room.rs` (un réglage passe sous son
texte, un titre rapetisse) et `.wrap()` pour une rangée de boutons.

Fin de session (4.7.2) : `sudo python3 scripts/end-of-session.py
TuxRGB-….AppImage 10` rejoue la fermeture de session de KDE Plasma avec un
vrai `systemd --user`, l'AppImage lancée par l'autostart et une fausse lampe
WLED : les LED doivent être noires, TuxRGB terminé sans erreur et plus aucun
programme en route. À lancer sur chaque AppImage avant de la publier : ce
défaut ne se voit ni avec `cargo run` ni en envoyant SIGTERM à TuxRGB seul,
parce que systemd l'envoie à **tout** le groupe, le programme qui tient le
montage de l'AppImage compris.

Pendant le développement, `TUXRGB_OPENRGB=/chemin/vers/openrgb cargo run`
utilise un OpenRGB compilé à part. `tuxrgb --screenshot-tour dossier/`
capture chaque page en PNG (documentation, tests visuels).

### AppImage

```sh
packaging/appimage/build-appimage.sh                     # compile aussi OpenRGB (third_party/openrgb)
OPENRGB_BIN=/chemin/openrgb packaging/appimage/build-appimage.sh   # réutilise un binaire
```

Le script compile TuxRGB, le programme d'aide **lié statiquement** (il tourne
en root sur n'importe quelle distribution, et depuis l'AppImage il est copié
dans `$XDG_RUNTIME_DIR/tuxrgb/` car root ne peut pas lire un montage FUSE),
embarque OpenRGB avec ses bibliothèques Qt 6/hidapi/libusb/mbedtls
(`RUNPATH=$ORIGIN/lib`, aucune variable `LD_LIBRARY_PATH` exportée), et
n'utilise **jamais** ses propres Wayland, Vulkan/GL, PipeWire ni glibc : ce
sont ceux du système. Une copie de la bibliothèque de PipeWire
(`usr/lib/tuxrgb/fallback`) n'est prêtée par `AppRun` qu'à un système qui n'en
a pas du tout, où l'éditeur de liens refuserait sinon de lancer TuxRGB ; TuxRGB
retire aussitôt ce dossier de son environnement.

### Flatpak

```sh
flatpak-builder --user --install --force-clean build-flatpak packaging/flatpak/io.github.tuxrgb.TuxRGB.yml
flatpak run io.github.tuxrgb.TuxRGB
```

À lire **avant toute soumission à Flathub** : [`packaging/flatpak/README.md`](../packaging/flatpak/README.md)
(identifiant `io.github.tuxrgb.TuxRGB` et dépôt GitHub correspondant,
politique Flathub interdisant les manifestes écrits ou assistés par IA,
permission `org.freedesktop.Flatpak` nécessaire à l'assistant d'accès matériel).

### Windows

L'installateur se construit depuis Linux (ou WSL), par compilation croisée :

```sh
# mingw-w64 (posix) + nsis + cmake + ninja
bash scripts/windows/build-windows.sh    # → dist/TuxRGB-<version>-Windows-Setup.exe
```

La première fois, `build-windows.sh` compile aussi OpenRGB pour Windows
avec les correctifs de `third_party/patches`
(`scripts/windows/build-openrgb-windows.sh` : Qt 5.15 et Mbed TLS depuis
leurs sources, puis OpenRGB, environ une heure ; ensuite réutilisé depuis
`build/openrgb-windows/`). Détails dans `third_party/README.md`.

Sous Windows, pour modifier le code et l'essayer, Rust (rustup) suffit :
`cargo build --release -p tuxrgb` ; TuxRGB utilise alors l'OpenRGB d'une
version installée.
