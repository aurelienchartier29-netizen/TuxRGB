//! "Quoi de neuf" (4.2): after an update, a card on the home page with the
//! highlights of the new version, once. Not after a first installation
//! (the setup wizard shows the essentials), nor for a version without
//! highlights here.

use crate::ui::icons;

pub struct Item {
    pub glyph: char,
    pub title: &'static str,
    pub text: &'static str,
}

/// The version as its highlights are keyed: major.minor ("4.2").
pub fn version_key() -> String {
    let v = env!("CARGO_PKG_VERSION");
    v.split('.').take(2).collect::<Vec<_>>().join(".")
}

const COVER_ART: Item = Item {
    glyph: icons::ALBUM,
    title: "Les couleurs de votre musique",
    text: "Nouvel effet « Pochette » : la pochette de l'album ou la miniature de la vidéo en cours \
           (Spotify, YouTube, VLC…) devient un dégradé animé sur vos LED.",
};
const CORNERS: Item = Item {
    glyph: icons::ROUNDED_CORNER,
    title: "Des coins arrondis",
    text: "La fenêtre a la forme de celles de KDE Plasma. Des coins droits si vous préférez : \
           Réglages → Apparence.",
};
const SAFER: Item = Item {
    glyph: icons::SHIELD,
    title: "Plus sûr et plus léger",
    text: "Le moteur refuse toute écriture vers les puces d'identité (SPD) de vos barrettes de \
           RAM, et l'aperçu en direct demande bien moins de processeur.",
};

/// Highlights of a version (French source strings, translated on display).
pub fn items(version: &str) -> &'static [Item] {
    match version {
        "4.2" => &[
            Item {
                glyph: icons::AUTO_AWESOME,
                title: "Effets créés par l'IA",
                text: "Effets → Créer avec l'IA : décrivez une ambiance, TuxRGB crée l'effet. Un \
                       modèle dédié, intégré, tout en local.",
            },
            Item {
                glyph: icons::PALETTE,
                title: "Vos effets dans la galerie",
                text: "Comme les autres : réglages, renommer, régénérer, supprimer, et appareil \
                       par appareil.",
            },
            Item {
                glyph: icons::SPEED,
                title: "Sans coût en plus",
                text: "L'IA ne tourne que pendant la création ; l'effet utilise ensuite le moteur \
                       habituel.",
            },
        ],
        "4.3" => &[
            Item {
                glyph: icons::AUTO_AWESOME,
                title: "Des effets vraiment nouveaux",
                text: "L'IA assemble maintenant ses propres effets : une base, son animation et \
                       jusqu'à deux motifs par-dessus. « rouge statique qui respire », « des \
                       étoiles dorées sur une vague bleue »…",
            },
            Item {
                glyph: icons::TUNE,
                title: "Chaque calque se règle",
                text: "Base, fond, motif 1 et motif 2 : couleurs, vitesse, quantité, taille, \
                       direction. Seuls les réglages utiles s'affichent.",
            },
            Item {
                glyph: icons::SPEED,
                title: "Toujours léger",
                text: "Tout reste en local, et un effet composé coûte à peu près ce que coûte un \
                       effet intégré.",
            },
        ],
        "4.4" => &[
            Item {
                glyph: icons::TRANSLATE,
                title: "En allemand et en espagnol",
                text: "TuxRGB parle maintenant français, anglais, allemand et espagnol (Réglages → \
                       Apparence → Langue). Merci à LinuxUnix80 pour la traduction allemande.",
            },
            Item {
                glyph: icons::AUTO_AWESOME,
                title: "L'IA comprend votre langue",
                text: "Décrivez un effet en français, anglais, allemand ou espagnol : « Lagerfeuer \
                       », « estrellas doradas sobre una ola azul »…",
            },
            Item {
                glyph: icons::SPEED,
                title: "Une IA plus fine",
                text: "Un modèle plus grand, entraîné plus longtemps : des phrases plus naturelles \
                       (« des flammes mais en vert ») et de nouveaux thèmes : drapeaux, piscine, \
                       cascade, arcade…",
            },
        ],
        "4.5" => &[
            Item {
                glyph: icons::OPACITY,
                title: "Nouveau style « Verre »",
                text: "Des panneaux translucides sur un halo de votre couleur d'accent (Réglages → \
                       Apparence). Les mêmes pages et fonctions, changées en direct.",
            },
            Item {
                glyph: icons::BLUR_ON,
                title: "Transparence réglable",
                text: "De faible (verre dépoli) à très forte (verre clair), appliquée en douceur. \
                       Material reste le style par défaut.",
            },
            Item {
                glyph: icons::ANIMATION,
                title: "Toujours fluide",
                text: "Fondus de page, panneaux, interrupteurs et curseurs : les mêmes animations \
                       dans les deux styles, sans coût en plus au repos.",
            },
        ],
        "4.6" => &[
            Item {
                glyph: icons::SPORTS_ESPORTS,
                title: "Nouvelle page Manettes",
                text: "Les manettes Xbox, PlayStation et Nintendo connectées, avec leur connexion, \
                       leur batterie et leur firmware. Elles apparaissent d'elles-mêmes.",
            },
            Item {
                glyph: icons::LIGHTBULB,
                title: "Le voyant du bouton Xbox",
                text: "Son intensité, comme dans l'application Accessoires Xbox : en USB, TuxRGB \
                       pilote la manette lui-même. Sur les manettes Switch : le voyant HOME et les \
                       voyants joueur.",
            },
            Item {
                glyph: icons::SYSTEM_UPDATE_ALT,
                title: "Firmware à jour",
                text: "La version de chaque manette quand le pilote la donne, et l'outil officiel \
                       pour la mettre à jour.",
            },
        ],
        // (On Windows the system draws the window, corners included.)
        "4.7" if cfg!(windows) => &[COVER_ART, SAFER],
        "4.7" => &[COVER_ART, CORNERS, SAFER],
        _ => &[],
    }
}

/// The card is due: an update to a version with highlights, not seen yet.
pub fn due(seen: Option<&str>, onboarded: bool) -> bool {
    let key = version_key();
    onboarded && seen != Some(key.as_str()) && !items(&key).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_once_after_an_update_only() {
        let key = version_key();
        if items(&key).is_empty() {
            return;
        }
        assert!(due(None, true), "update from a version without the card");
        assert!(due(Some("4.1"), true));
        assert!(!due(Some(&key), true), "already seen");
        assert!(!due(None, false), "first installation");
    }
}
