//! The interface's font: one family, for every weight (4.7).
//!
//! The text library always asks for "Open Sans" and, for each weight its
//! face does not announce, takes any other family that has exactly that
//! one: titles in FreeSans, in monospace or with serifs, next to labels in
//! Open Sans. Two cases:
//!
//! * the family is not installed: the desktop's usual one is used instead;
//! * it is installed without that weight – above all as a variable font,
//!   one file that has them all but is listed as "Regular" –: the closest
//!   face is listed again under each weight the interface uses. A variable
//!   font is then drawn at the real weight.
//!
//! A system without any usual text font gets TuxRGB's own (4.7.1).
//!
//! (The families of Windows: see `win::configure_fonts`.)

use crate::displays::render;
use iced::advanced::graphics::text::cosmic_text::fontdb::{
    Database, FaceInfo, Family, Query, Source, Stretch, Style, Weight,
};
use std::sync::Arc;

/// TuxRGB's own family.
const OWN: &str = "Roboto Flex";

/// GNOME's own families, first there.
#[cfg(not(windows))]
const GNOME: &[&str] = &["Adwaita Sans", "Cantarell", "Ubuntu Sans", "Ubuntu"];
/// Then KDE's and most distributions', in fontconfig's order.
#[cfg(not(windows))]
const SANS: &[&str] = &[
    "Noto Sans",
    "Inter",
    "Adwaita Sans",
    "Cantarell",
    "Ubuntu Sans",
    "Ubuntu",
    "Roboto",
    "DejaVu Sans",
    "Liberation Sans",
    "Arimo",
    "FreeSans",
    "Nimbus Sans",
];

/// The weights of the interface.
const WEIGHTS: [Weight; 4] = [
    Weight::NORMAL,
    Weight::MEDIUM,
    Weight::SEMIBOLD,
    Weight::BOLD,
];

#[cfg(any(test, not(windows)))]
fn installed(db: &Database, name: &str) -> bool {
    db.faces()
        .any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)))
}

/// TuxRGB's own family, for a system without any usual text font: a new
/// Arch or Void with the font of a terminal or of icons only, or none at
/// all. The pages had another font in each place there, or no text. Already
/// in the program for the hardware displays, it has every sign of the
/// interface, in all its languages.
pub fn own(db: &mut Database) -> &'static str {
    for font in [render::TEXT, render::BOLD] {
        db.load_font_source(Source::Binary(Arc::new(font)));
    }
    db.set_sans_serif_family(OWN);
    complete(db, OWN);
    codes_too(db, OWN);
    OWN
}

/// The codes of the colours and the licences are in monospace: in the
/// interface's `family` where no such font is installed, rather than
/// invisible.
fn codes_too(db: &mut Database, family: &str) {
    if !db.faces().any(|f| f.monospaced) {
        db.set_monospace_family(family);
    }
}

/// Before the first window is drawn; reads the fonts, so not at the start
/// of a TuxRGB that stays in the tray.
#[cfg(not(windows))]
pub fn settle() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        let Ok(mut fonts) = iced::advanced::graphics::text::font_system().write() else {
            return;
        };
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let db = fonts.raw().db_mut();
        let wanted = db.family_name(&Family::SansSerif).to_owned();
        let found = choose(&wanted, &desktop, |name| installed(db, name));
        if found.is_none() && !installed(db, &wanted) {
            let family = own(db);
            tracing::info!(family, "interface font: no usual one here, TuxRGB's own");
            return;
        }
        if let Some(name) = found {
            db.set_sans_serif_family(name);
        }
        let family = found.unwrap_or(&wanted);
        let added = complete(db, family);
        codes_too(db, family);
        tracing::info!(family, added = ?added.map(|w| w.0), "interface font");
    });
}

/// This family for the interface, if it is there (the check of the texts'
/// room: every desktop has its own).
#[cfg(test)]
pub fn use_family(db: &mut Database, family: &str) {
    assert!(installed(db, family), "{family} is not installed");
    db.set_sans_serif_family(family);
    complete(db, family);
}

/// Lists the closest upright face of `family` under each weight it lacks
/// (0: nothing to add).
fn complete(db: &mut Database, family: &str) -> [Weight; 4] {
    WEIGHTS.map(|weight| {
        let closest = db.query(&Query {
            families: &[Family::Name(family)],
            weight,
            stretch: Stretch::Normal,
            style: Style::Normal,
        });
        match closest.and_then(|id| db.face(id)) {
            Some(face) if face.weight != weight => {
                let face = FaceInfo {
                    weight,
                    ..face.clone()
                };
                db.push_face_info(face);
                weight
            }
            _ => Weight(0),
        }
    })
}

/// Another family for `wanted`; `None` when it is installed, or when
/// nothing known is.
#[cfg(not(windows))]
fn choose(wanted: &str, desktop: &str, installed: impl Fn(&str) -> bool) -> Option<&'static str> {
    if installed(wanted) {
        return None;
    }
    let gnome = desktop.split(':').any(|d| d.eq_ignore_ascii_case("GNOME"));
    let first = if gnome { GNOME } else { &[] };
    first
        .iter()
        .chain(SANS)
        .copied()
        .find(|name| installed(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::graphics::text::cosmic_text::fontdb::{ID, Language};

    /// A database of made-up faces.
    fn database(faces: &[(&str, u16)]) -> Database {
        let mut db = Database::new();
        for (family, weight) in faces {
            db.push_face_info(FaceInfo {
                id: ID::dummy(),
                source: Source::File(format!("/fonts/{family}-{weight}.ttf").into()),
                index: 0,
                families: vec![((*family).into(), Language::English_UnitedStates)],
                post_script_name: format!("{family}-{weight}"),
                style: Style::Normal,
                weight: Weight(*weight),
                stretch: Stretch::Normal,
                monospaced: false,
            });
        }
        db
    }

    /// The faces of `family` with exactly `weight`.
    fn faces(db: &Database, family: &str, weight: u16) -> Vec<String> {
        db.faces()
            .filter(|f| f.weight.0 == weight && f.families[0].0 == family)
            .map(|f| f.post_script_name.clone())
            .collect()
    }

    #[test]
    fn a_family_gets_every_weight_from_its_own_faces() {
        // A variable font (listed as Regular), next to FreeSans, whose bold
        // says it is a semi-bold.
        let mut db = database(&[("Open Sans", 400), ("FreeSans", 400), ("FreeSans", 600)]);
        assert_eq!(
            complete(&mut db, "Open Sans").map(|w| w.0),
            [0, 500, 600, 700]
        );
        for weight in [400, 500, 600, 700] {
            assert_eq!(
                faces(&db, "Open Sans", weight),
                ["Open Sans-400"],
                "{weight}"
            );
        }
        assert_eq!(complete(&mut db, "Open Sans").map(|w| w.0), [0; 4], "done");
        // Regular and Bold files: medium from the first, semi-bold from the
        // second.
        let mut db = database(&[("Noto Sans", 400), ("Noto Sans", 700)]);
        assert_eq!(
            complete(&mut db, "Noto Sans").map(|w| w.0),
            [0, 500, 600, 0]
        );
        assert_eq!(faces(&db, "Noto Sans", 500), ["Noto Sans-400"]);
        assert_eq!(faces(&db, "Noto Sans", 600), ["Noto Sans-700"]);
        // Complete already, or not there at all: left alone.
        let mut db = database(&[
            ("Inter", 400),
            ("Inter", 500),
            ("Inter", 600),
            ("Inter", 700),
        ]);
        assert_eq!(complete(&mut db, "Inter").map(|w| w.0), [0; 4]);
        assert_eq!(complete(&mut db, "Missing").map(|w| w.0), [0; 4]);
        assert_eq!(db.len(), 4);
    }

    #[test]
    fn a_system_without_a_text_font_gets_tuxrgbs_own() {
        // A terminal's font and icons.
        let mut db = database(&[("JetBrainsMono Nerd Font", 400), ("Font Awesome", 900)]);
        let family = own(&mut db);
        assert!(installed(&db, family));
        assert_eq!(db.family_name(&Family::SansSerif), family);
        // (No font said it is monospaced, not even the terminal's.)
        assert_eq!(db.family_name(&Family::Monospace), family);
        // One face for each weight of the interface: the light ones from
        // the text cut, the others from the bold one.
        for (weight, cut) in [(400, 460), (500, 460), (600, 720), (700, 720)] {
            let names: Vec<_> = db
                .faces()
                .filter(|f| f.weight.0 == weight && f.families[0].0 == family)
                .map(|f| f.id)
                .collect();
            assert_eq!(names.len(), 1, "{weight}");
            let shown = db
                .with_face_data(names[0], |data, _| data.len())
                .expect("its data");
            let expected = if cut == 460 {
                render::TEXT
            } else {
                render::BOLD
            };
            assert_eq!(shown, expected.len(), "{weight}");
        }
    }

    #[test]
    fn a_monospaced_font_is_kept_for_the_codes() {
        let mut db = database(&[("Noto Sans", 400), ("Noto Sans Mono", 400)]);
        let mono = db.faces().nth(1).unwrap().clone();
        db.push_face_info(FaceInfo {
            monospaced: true,
            ..mono
        });
        db.set_monospace_family("Noto Sans Mono");
        codes_too(&mut db, "Noto Sans");
        assert_eq!(db.family_name(&Family::Monospace), "Noto Sans Mono");
    }

    /// Every sign of the interface is in it, in every language.
    #[test]
    fn tuxrgbs_own_font_lacks_no_sign() {
        use ab_glyph::{Font, FontRef};
        // (The last ones are on the keys of the LED editor's keyboard.)
        let signs = tuxrgb_core::i18n::signs().into_iter().chain("←↑↓↵".chars());
        let fonts = [render::TEXT, render::BOLD].map(|f| FontRef::try_from_slice(f).unwrap());
        let missing: String = signs
            .filter(|c| fonts.iter().any(|f| f.glyph_id(*c).0 == 0))
            .collect();
        assert_eq!(missing, "");
    }

    #[cfg(not(windows))]
    #[test]
    fn a_missing_family_is_replaced_by_the_desktops() {
        let arch = |n: &str| matches!(n, "DejaVu Sans" | "DejaVu Sans Mono" | "DejaVu Serif");
        assert_eq!(choose("Open Sans", "sway", arch), Some("DejaVu Sans"));
        assert_eq!(choose("DejaVu Sans", "", arch), None, "installed: kept");
        assert_eq!(choose("Open Sans", "KDE", |_| false), None, "none better");
        let fedora = |n: &str| matches!(n, "Noto Sans" | "Adwaita Sans" | "Cantarell");
        assert_eq!(choose("Open Sans", "KDE", fedora), Some("Noto Sans"));
        assert_eq!(choose("Open Sans", "GNOME", fedora), Some("Adwaita Sans"));
        let ubuntu = |n: &str| matches!(n, "Noto Sans" | "Ubuntu Sans");
        assert_eq!(
            choose("Open Sans", "ubuntu:GNOME", ubuntu),
            Some("Ubuntu Sans")
        );
    }
}
