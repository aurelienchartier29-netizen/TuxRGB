# Sécurité

[← Retour au README](../README.md)

* [Protection de la RAM et du matériel](#protection-de-la-ram-et-du-matériel)
* [Programme d'aide Linux (`tuxrgb-helper`)](#programme-daide-linux-tuxrgb-helper)
* [Windows : mode administrateur](#windows--mode-administrateur)
* [Pochettes](#pochettes-effet--pochette--47)
* [Mises à jour](#mises-à-jour)
* [Bibliothèques](#bibliothèques)
* [Limites connues](#limites-connues)

## Protection de la RAM et du matériel

Allumer une barrette de RAM, c'est écrire sur le **SMBus**, le bus qui relie
aussi les puces SPD des barrettes (leur « carte d'identité », lue par le BIOS
au démarrage). Les barrettes abîmées signalées par la communauté OpenRGB
viennent presque toujours de **deux programmes qui parlaient au bus en même
temps** : chaque écriture se fait en plusieurs étapes (choisir un registre,
puis l'écrire), et deux séquences entremêlées peuvent envoyer une valeur au
mauvais endroit. TuxRGB (3.5.1) empile plusieurs protections :

* **Désactivé par défaut** sur une nouvelle installation, en deux
  interrupteurs séparés (Réglages → Accès matériel, et l'assistant) : la
  **RAM**, et les **cartes mères pilotées par le SMBus** (ASRock Polychrome,
  anciennes ASUS Aura et Gigabyte RGB Fusion, EVGA). Les cartes mères
  récentes, en USB, n'en ont pas besoin. Désactivé, aucun détecteur SMBus
  n'est lancé : rien n'est lu ni écrit sur ce bus.
* **Jamais deux programmes à la fois** : tant qu'un autre logiciel RGB est
  ouvert (OpenRGB, liquidctl, i2c-tools sous Linux ; OpenRGB, iCUE,
  Armoury Crate / Aura, MSI Center, Mystic Light, RGB Fusion, SignalRGB sous
  Windows), TuxRGB démarre son moteur **sans** la RAM ni les cartes mères
  SMBus, l'indique par un bandeau, puis les reprend tout seul dès que l'autre
  programme se ferme (vérifié toutes les 5 s).
* **Verrou partagé du bus** toujours activé (`shared_smbus_access`) : sous
  Windows, OpenRGB attend son tour derrière HWiNFO, AIDA64 et les autres
  outils de surveillance qui prennent le même verrou global.
* **Puces sensibles des barrettes hors d'atteinte** (4.7) : le moteur OpenRGB
  de TuxRGB refuse lui-même, au point de passage de toutes ses écritures
  SMBus, ce qui viserait autre chose que l'éclairage d'un module : les
  puces SPD (adresses 0x50 à 0x57),
  les commandes qui les verrouillent (0x30 à 0x35) et les puces
  d'alimentation de la DDR5 (0x48 à 0x4D). Seule exception, le registre qui
  choisit la page à lire, et seulement sur une puce qui répond comme un
  SPD de DDR5. Une erreur d'adresse, une mauvaise détection ou un bug ne
  peuvent donc plus toucher l'identité d'une barrette ; un essai refusé est
  noté dans le journal du moteur (« Write to a memory module refused »).
  Ce n'était pas théorique : la détection de la DDR5 d'OpenRGB peut écrire
  un octet dans le SPD d'une barrette **DDR4** dont le premier octet est
  inhabituel ou mal lu une fois, si le pilote `ee1004` du noyau ne tient pas
  la puce. Correctif `0008`, vérifié sur un bus simulé par
  `third_party/tests/spd-guard.sh`.
* **30 écritures par seconde au plus** sur un appareil SMBus / I2C (RAM,
  cartes mères et cartes graphiques SMBus) : le bus reste libre la plupart du
  temps, pour le firmware et la lecture des SPD. Les animations restent
  fluides.
* « Débloquer l'accès SMBus » (`acpi_enforce_resources=lax`) n'est proposé
  que si la RAM est activée et que le firmware réserve le bus, et il
  l'explique : ce réglage autorise Linux à partager un bus que le firmware
  peut aussi utiliser. En DDR5, le pilote de sonde `spd5118` est écarté pour
  qu'il ne lise pas les puces SPD pendant qu'OpenRGB écrit.
* Ventilateurs : une courbe n'arrête jamais un ventilateur sans point à
  0 % voulu ; tous passent à 100 % dès 90 °C (processeur ou carte
  graphique), quelle que soit la courbe ; une sonde illisible plus de 3 s
  rend le ventilateur au contrôle automatique de la carte mère ; leur état
  d'origine est remis à l'arrêt du service (Linux) ou de TuxRGB (Windows).

## Programme d'aide Linux (`tuxrgb-helper`)

* Seul composant exécuté en root, via Polkit (`pkexec`), le temps d'une
  action. Il n'accepte que des verbes fixes (`install`, `enable-smbus`,
  `enable-fans`, `reset`, `status`), sans aucun autre argument ; aucune
  commande ne passe par un shell.
* Ventilation : `enable-fans` copie le programme d'aide dans
  `/usr/local/libexec/tuxrgb/` et installe `tuxrgb-fans.service`, qu'il
  lance en root (`fan-daemon`). Le service n'écoute que sur
  `/run/tuxrgb/fans.sock`, qui n'appartient qu'à l'utilisateur qui l'a
  activé (0600) ; chaque ligne reçue est vérifiée (identifiants, bornes,
  courbes croissantes) et il n'écrit que dans les fichiers `pwmN` /
  `pwmN_enable` des ventilateurs qu'il a trouvés lui-même. L'état d'origine
  de chaque ventilateur est noté avant toute modification et remis par
  `ExecStopPost=… fan-restore` dès que le service s'arrête, plante ou que le
  système s'éteint. « Réinitialiser les permissions » arrête et supprime
  tout.
* Environnement effacé, `PATH` réduit aux dossiers système (pas de
  `/usr/local`), `umask 022` ; un outil (`udevadm`, `modprobe`,
  `rpm-ostree`, `grubby`…) n'est lancé que s'il appartient à root et n'est
  modifiable par personne d'autre.
* Paramètre noyau : une seule valeur possible, `acpi_enforce_resources=lax`,
  vérifiée par liste blanche et jeu de caractères strict avant tout outil ou
  fichier (testé contre `; rm -rf /`, `$(id)`, `init=/bin/sh`…). La méthode
  est choisie selon le système : `rpm-ostree kargs` (Bazzite, Fedora Atomic),
  `grubby` (Fedora, RHEL, Nobara), `kernelstub` (Pop!_OS),
  `/etc/default/grub` + `update-grub` / `grub-mkconfig` / `grub2-mkconfig`
  (Debian, Ubuntu, Mint, Arch, Gentoo, Void, openSUSE), entrées systemd-boot
  (`/boot/loader/entries/*.conf`, `/etc/kernel/cmdline`, et
  `/etc/sdboot-manage.conf` sur CachyOS et Manjaro, qui réécrivent ces
  entrées à chaque noyau), Limine (`/etc/default/limine` + `limine-update` :
  CachyOS, Omarchy), `/etc/kernel/cmdline` + `sdbootutil` (openSUSE avec
  GRUB2-BLS ou systemd-boot : les mesures d'un disque chiffré suivent),
  rEFInd (`refind_linux.conf`) ; NixOS, les systèmes transactionnels, OSTree
  sans `rpm-ostree` et les images unifiées (UKI) reçoivent les instructions
  exactes. **Rien n'est touché si le contrôleur SMBus a déjà
  son pilote** (accès RAM fonctionnel) ; chaque fichier modifié est
  sauvegardé dans `/var/lib/tuxrgb/boot-backup/` et noté pour
  « Réinitialiser ».
* Une configuration de démarrage n'est jamais laissée à moitié modifiée
  (4.7.1) : si une étape échoue (disque plein, outil du système en erreur),
  tous les fichiers sont remis comme avant et l'erreur de l'outil est
  affichée. Les fichiers de GRUB sont lus comme un shell les lit
  (guillemets, commentaires, plusieurs lignes), et le résultat est vérifié
  dans le menu généré ; avec Limine, la ligne que l'outil va écrire est
  relue avant de l'appliquer : elle doit garder tous ses paramètres
  (`root=`…). Fermer TuxRGB pendant l'opération ne l'interrompt pas.
* Règles udev reçues : taille et longueur de ligne bornées, ASCII, pas de
  caractères de contrôle, clés et affectations sur liste blanche.
* Manettes (4.6) : les voyants (bouton Xbox, HOME, voyants joueur) sont
  réglés par systemd-logind pour la session active, comme le rétroéclairage
  d'un écran : aucune règle ne rend un fichier de `/sys` modifiable. Règles
  ajoutées : l'accès `uaccess` (utilisateur connecté) au hidraw des
  manettes PlayStation en Bluetooth, pour leur barre lumineuse ; et
  seulement si « Piloter avec TuxRGB » est activé (4.6.1), l'accès
  `uaccess` au nœud USB des manettes Xbox de Microsoft (`SUBSYSTEM=="usb"`,
  `ATTR{idVendor}=="045e"`, sept modèles : ni leurs interfaces ni leurs
  nœuds d'entrée) et à `/dev/uinput` pour la manette virtuelle, la même
  règle que celle de Steam (`OPTIONS+="static_node=uinput"`, seule option
  acceptée par le programme d'aide, avec cette seule valeur). TuxRGB ne
  détache que l'interface de la manette tenue par `xpad`
  (`USBDEVFS_DISCONNECT_CLAIM` avec `DISCONNECT_CLAIM_IF_DRIVER`) et la
  rend à `xpad` en quittant (ou au lancement suivant après un plantage).
* Écritures atomiques sans suivre de lien symbolique (`O_EXCL`) ; copie
  temporaire du programme d'aide (AppImage) sous un nom unique, en 0500,
  vérifiée puis supprimée après usage ; l'UID demandeur est journalisé.

## Windows : mode administrateur

Le mode administrateur (nécessaire pour la RAM et les cartes mères SMBus)
démarre TuxRGB avec des droits élevés à chaque ouverture de session, par une
tâche planifiée. Depuis la 3.5.1, aucun programme de l'utilisateur ne peut
en profiter pour lancer son propre code avec ces droits :

* Le mode administrateur n'est accepté que pour un TuxRGB **installé dans
  Program Files** (dossier modifiable seulement par un administrateur), pas
  pour une copie portable dans Téléchargements.
* Avec ces droits, le moteur OpenRGB n'est lancé **que depuis Program
  Files** : la variable `TUXRGB_OPENRGB`, `%LOCALAPPDATA%` et le `PATH` sont
  ignorés. Les variables Qt qui choisissent des modules à charger
  (`QT_PLUGIN_PATH`…) sont retirées, et le moteur démarre dans son propre
  dossier.
* La définition de la tâche est écrite dans un nouveau fichier, puis
  verrouillée en lecture seule pendant que `schtasks` la lit ; le rapport de
  l'action administrateur n'est jamais écrit à travers un fichier existant.
* L'état d'origine des ventilateurs est rangé dans le dossier
  d'installation (supprimé par la désinstallation).
* Les variables de développement (`TUXRGB_DEV_*`) sont ignorées avec ces
  droits.

## Le moteur OpenRGB

* Lancé par TuxRGB pour lui seul, sur `127.0.0.1` (jamais sur le réseau),
  sans connexion automatique à un autre serveur (`--noautoconnect`), avec
  sa propre configuration et sans greffon.
* Depuis la 4.6.2, il n'accepte que TuxRGB : à chaque démarrage, TuxRGB lui
  donne un **jeton aléatoire** (32 octets du générateur du système), et un
  client doit l'envoyer dans son tout premier paquet ; avant cela, rien
  d'autre que l'en-tête de ce paquet n'est lu, et un client sans le bon
  jeton (comparé en temps constant) est déconnecté (correctif `0007`). Les
  autres comptes de la machine, les applications isolées (Flatpak…) et,
  sous Windows, les programmes sans droits administrateur quand TuxRGB est
  en mode administrateur ne peuvent donc plus s'en servir. Le protocole
  d'OpenRGB a eu des failles graves en 2026 (CVE-2026-18794,
  CVE-2026-59682, CVE-2026-59683, corrigées dans OpenRGB 1.0) : son
  analyse de paquets n'est plus joignable par eux. Le jeton passe par
  l'environnement du moteur (lisible par votre compte seulement) et n'est
  jamais écrit dans un journal.
* Un OpenRGB installé à part et choisi dans les réglages (serveur externe)
  ne reçoit pas de jeton : il reste joignable comme il l'a configuré.

## Pochettes (effet « Pochette », 4.7)

L'effet lit ce que les lecteurs publient pour le contrôle multimédia du
bureau : le titre, l'artiste et l'image. Une page web ou un lecteur ne doit
pas pouvoir s'en servir pour autre chose :

* Rien n'est lu tant que l'effet n'est pas utilisé. Titres et images ne
  sortent pas de l'ordinateur et ne sont pas enregistrés.
* **Fichier local** : seulement un fichier ordinaire (ni périphérique, ni
  tube, ni dossier), de 16 Mo au plus.
* **Adresse web** (Spotify ne donne que cela) : l'image est téléchargée à
  l'adresse donnée par le lecteur, en HTTPS seulement ; le HTTP simple n'est
  accepté que vers une adresse du réseau local (serveur de musique), jamais
  quand le lecteur est un navigateur : une page web ne peut pas faire
  interroger un appareil de votre réseau par TuxRGB. L'interrupteur
  « Télécharger les pochettes en ligne » coupe tout téléchargement.
* **Décodage** en Rust pur, dimensions et mémoire limitées ; les titres sont
  ramenés à une ligne, sans caractère de contrôle.

## Mises à jour

* Téléchargées en HTTPS depuis les versions publiées sur GitHub, et
  **refusées sans somme de contrôle SHA-256** publiée à côté (3.5.1 : avant,
  un fichier sans somme était accepté).
* Le certificat du serveur est vérifié avec les autorités de Mozilla. La 4.7.1
  met à jour ces vérifications (RUSTSEC-2026-0381 et 0382) : des autorités
  dont les clés ont fuité étaient encore acceptées, ce qui aurait permis à
  quelqu'un qui contrôle le réseau de se faire passer pour GitHub.
* Windows : l'installateur vérifié est gardé ouvert en lecture seule, puis
  revérifié juste avant d'être lancé : il ne peut pas être remplacé entre la
  vérification et l'installation.

## Bibliothèques

* Avant chaque version, toutes les bibliothèques Rust (`Cargo.lock`) sont
  comparées à la base des failles connues de RustSec :

  ```sh
  cargo install cargo-audit --locked && cargo audit
  ```

  4.7.3 (25 décembre 2026) : aucune faille. Restent six avertissements sans
  effet ici, surtout des bibliothèques signalées comme n'étant plus maintenues
  (`zvariant`, `ttf-parser`…), à remplacer avec les prochaines versions de
  zbus et d'iced.
* Les bibliothèques système copiées dans l'AppImage (Qt, ICU, Mbed TLS…) sont
  celles d'Ubuntu 24.04, avec leurs mises à jour de sécurité au moment de la
  construction.

## Limites connues

* Un programme lancé sous votre compte, sans isolation, a les mêmes droits
  que vous : il peut lire le jeton du moteur OpenRGB comme vos autres
  fichiers et processus.
* Un programme lancé sous votre compte peut, comme vous, régler vos
  ventilateurs (la règle des 90 °C reste appliquée par le service) : c'est
  le même niveau de confiance que vos autres fichiers.
* La sécurité de la RAM dépend aussi du matériel : sur DDR5 et sur les
  cartes mères qui réservent le SMBus, laissez la RAM désactivée si vous
  n'avez pas de barrettes RGB. Ne lancez jamais deux logiciels RGB en
  même temps (TuxRGB le vérifie pour les plus courants, pas pour tous).
* Philips Hue sous Windows : le mode « zones de divertissement » passe par
  Mbed TLS 3.2.1, la version de l'OpenRGB officiel, qui n'est pas la plus
  récente. Elle ne parle qu'à votre pont Hue, sur le réseau de la maison,
  avec une clé que seuls le pont et TuxRGB connaissent.
