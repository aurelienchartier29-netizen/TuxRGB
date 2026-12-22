//! Interface translations.
//!
//! TuxRGB is written in French: every user-facing string in the source is
//! the French text, which is also the lookup key (like gettext msgids).
//! [`tr`] returns the translation for the current language, or the French
//! original when there is none, so a missing entry never shows an empty
//! label. Formatted strings use positional `{}` placeholders and go through
//! [`fill`] (see the `trf!` macro of the application).
//!
//! The language is detected from the environment (`LC_ALL`, then
//! `LC_MESSAGES`, `LANG`, `LANGUAGE`) and can be forced in the settings; it
//! is a process-wide setting read lock-free on every lookup.

mod de;
mod en;
mod es;

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Fr,
    En,
    De,
    Es,
}

impl Lang {
    pub const ALL: [Lang; 4] = [Lang::Fr, Lang::En, Lang::De, Lang::Es];

    /// Name of the language in that language (for the settings).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Fr => "Français",
            Lang::En => "English",
            Lang::De => "Deutsch",
            Lang::Es => "Español",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
            Lang::De => "de",
            Lang::Es => "es",
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set_language(lang: Lang) {
    CURRENT.store(
        match lang {
            Lang::Fr => 0,
            Lang::En => 1,
            Lang::De => 2,
            Lang::Es => 3,
        },
        Ordering::Relaxed,
    );
}

pub fn language() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::De,
        3 => Lang::Es,
        _ => Lang::Fr,
    }
}

/// Language of the user session. French, German and Spanish locales
/// (`fr_FR`, `de_AT`, `es_MX.UTF-8`…) give that language; anything else
/// gives English, the most widely understood fallback.
pub fn system_language() -> Lang {
    // Windows: the locale variables are normally unset; the
    // display language of Windows decides, unless one of them is set.
    #[cfg(windows)]
    if ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"]
        .iter()
        .all(|k| std::env::var(k).map_or(true, |v| v.is_empty()))
    {
        return windows_ui_language();
    }
    language_from_env(|k| std::env::var(k).ok())
}

/// Display language of Windows (`GetUserDefaultUILanguage`): every variant
/// of French, German and Spanish (France, Canada, Austria, Mexico…).
#[cfg(windows)]
fn windows_ui_language() -> Lang {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    const LANG_FRENCH: u16 = 0x0c;
    const LANG_GERMAN: u16 = 0x07;
    const LANG_SPANISH: u16 = 0x0a;
    // SAFETY: no arguments, returns a LANGID.
    let langid = unsafe { GetUserDefaultUILanguage() };
    match langid & 0x3ff {
        LANG_FRENCH => Lang::Fr,
        LANG_GERMAN => Lang::De,
        LANG_SPANISH => Lang::Es,
        _ => Lang::En,
    }
}

/// Testable core of [`system_language`].
pub fn language_from_env(get: impl Fn(&str) -> Option<String>) -> Lang {
    // POSIX precedence; LANGUAGE is a priority list ("fr:en_US").
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(v) = get(key).filter(|v| !v.is_empty()) {
            if v == "C" || v == "POSIX" || v.starts_with("C.") {
                // An explicit "C" locale: check LANGUAGE before giving up.
                break;
            }
            return from_tag(&v);
        }
    }
    get("LANGUAGE")
        .and_then(|list| list.split(':').find(|t| !t.is_empty()).map(from_tag))
        .unwrap_or(Lang::En)
}

fn from_tag(tag: &str) -> Lang {
    let t = tag.trim().to_ascii_lowercase();
    if t.starts_with("fr") {
        Lang::Fr
    } else if t.starts_with("de") {
        Lang::De
    } else if t.starts_with("es") {
        Lang::Es
    } else {
        Lang::En
    }
}

fn german() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| de::ENTRIES.iter().copied().collect())
}

/// German, falling back to English, then to the French original.
fn to_german(s: &str) -> &str {
    german()
        .get(s)
        .copied()
        .or_else(|| english().get(s).copied())
        .unwrap_or(s)
}

fn spanish() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| es::ENTRIES.iter().copied().collect())
}

/// Spanish, falling back to English, then to the French original.
fn to_spanish(s: &str) -> &str {
    spanish()
        .get(s)
        .copied()
        .or_else(|| english().get(s).copied())
        .unwrap_or(s)
}

fn english() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| en::ENTRIES.iter().copied().collect())
}

/// Translates a French source string into the current language.
#[inline]
pub fn tr(s: &str) -> &str {
    match language() {
        Lang::Fr => s,
        Lang::En => english().get(s).copied().unwrap_or(s),
        Lang::De => to_german(s),
        Lang::Es => to_spanish(s),
    }
}

/// Translates into a given language (tray, tests).
pub fn tr_in(lang: Lang, s: &str) -> &str {
    match lang {
        Lang::Fr => s,
        Lang::En => english().get(s).copied().unwrap_or(s),
        Lang::De => to_german(s),
        Lang::Es => to_spanish(s),
    }
}

/// Replaces each `{}` of an (already translated) template by the next
/// argument. `{{` / `}}` are literal braces.
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16 * args.len());
    let mut args = args.iter();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '{' if chars.peek() == Some(&'}') => {
                chars.next();
                if let Some(a) = args.next() {
                    let _ = write!(out, "{a}");
                }
            }
            c => out.push(c),
        }
    }
    if matches!(language(), Lang::En | Lang::De) {
        singular_led(&mut out);
    }
    out
}

/// English plural: "{} LEDs" filled with exactly 1 reads "1 LED".
fn singular_led(s: &mut String) {
    let mut from = 0;
    while let Some(i) = s[from..].find("1 LEDs").map(|i| i + from) {
        let lone = i == 0 || !s.as_bytes()[i - 1].is_ascii_digit();
        let end = i + "1 LEDs".len();
        let word_end = s
            .as_bytes()
            .get(end)
            .is_none_or(|b| !b.is_ascii_alphanumeric());
        if lone && word_end {
            s.remove(end - 1);
        }
        from = end - 1;
    }
}

/// Every French key that has an English translation (tooling and tests).
pub fn english_keys() -> impl Iterator<Item = &'static str> {
    en::ENTRIES.iter().map(|(k, _)| *k)
}

/// Every sign the interface is written with, in all its languages (tests of
/// the fonts).
pub fn signs() -> std::collections::BTreeSet<char> {
    [en::ENTRIES, de::ENTRIES, es::ENTRIES]
        .into_iter()
        .flatten()
        .flat_map(|(french, other)| french.chars().chain(other.chars()))
        .filter(|c| !c.is_control())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            pairs
                .iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn detects_the_session_language() {
        assert_eq!(language_from_env(env(&[("LANG", "fr_FR.UTF-8")])), Lang::Fr);
        assert_eq!(language_from_env(env(&[("LANG", "en_US.UTF-8")])), Lang::En);
        assert_eq!(language_from_env(env(&[("LANG", "de_DE.UTF-8")])), Lang::De);
        assert_eq!(language_from_env(env(&[("LANG", "es_ES.UTF-8")])), Lang::Es);
        assert_eq!(language_from_env(env(&[("LANG", "es_MX.UTF-8")])), Lang::Es);
        assert_eq!(language_from_env(env(&[("LANG", "it_IT.UTF-8")])), Lang::En);
        // LC_ALL wins over LANG, LC_MESSAGES over LANG.
        assert_eq!(
            language_from_env(env(&[("LC_ALL", "en_GB.UTF-8"), ("LANG", "fr_FR.UTF-8")])),
            Lang::En
        );
        assert_eq!(
            language_from_env(env(&[("LC_MESSAGES", "fr_CA.UTF-8"), ("LANG", "en_US")])),
            Lang::Fr
        );
        // "C" falls back to LANGUAGE.
        assert_eq!(
            language_from_env(env(&[("LANG", "C.UTF-8"), ("LANGUAGE", "fr:en")])),
            Lang::Fr
        );
        assert_eq!(language_from_env(env(&[])), Lang::En);
    }

    #[test]
    fn one_led_is_singular_in_english() {
        let mut s = "Single LED · 1 LEDs, 11 LEDs, 21 LEDs, 1 LEDs".to_owned();
        singular_led(&mut s);
        assert_eq!(s, "Single LED · 1 LED, 11 LEDs, 21 LEDs, 1 LED");
        let mut s = "1 LEDstrip".to_owned();
        singular_led(&mut s);
        assert_eq!(s, "1 LEDstrip");
    }

    #[test]
    fn fills_placeholders() {
        assert_eq!(fill("{} LED sur {}", &[&3, &"RAM"]), "3 LED sur RAM");
        assert_eq!(fill("{{x}} {}", &[&1]), "{x} 1");
        assert_eq!(fill("{} et {}", &[&1]), "1 et ");
    }

    #[test]
    fn german_dictionary_is_consistent() {
        let mut seen = std::collections::HashSet::new();
        for (fr, de) in de::ENTRIES {
            assert!(seen.insert(*fr), "duplicate key: {fr}");
            assert!(!de.is_empty(), "empty translation for {fr}");
            assert_eq!(
                fr.matches("{}").count(),
                de.matches("{}").count(),
                "placeholder count differs: {fr} → {de}"
            );
        }
        assert_eq!(tr_in(Lang::De, "Statique"), "Statisch");
        assert_eq!(
            tr_in(Lang::De, "pas dans le dictionnaire"),
            "pas dans le dictionnaire"
        );
    }

    #[test]
    fn spanish_dictionary_is_consistent() {
        let mut seen = std::collections::HashSet::new();
        for (fr, es) in es::ENTRIES {
            assert!(seen.insert(*fr), "duplicate key: {fr}");
            assert!(!es.is_empty(), "empty translation for {fr}");
            assert_eq!(
                fr.matches("{}").count(),
                es.matches("{}").count(),
                "placeholder count differs: {fr} → {es}"
            );
        }
        assert_eq!(tr_in(Lang::Es, "Statique"), "Estático");
        assert_eq!(
            tr_in(Lang::Es, "pas dans le dictionnaire"),
            "pas dans le dictionnaire"
        );
    }

    /// German and Spanish translate every string English does: nothing
    /// falls back to English unseen.
    #[test]
    fn every_language_is_complete() {
        let de: std::collections::HashSet<_> = de::ENTRIES.iter().map(|(fr, _)| *fr).collect();
        let es: std::collections::HashSet<_> = es::ENTRIES.iter().map(|(fr, _)| *fr).collect();
        for (fr, _) in en::ENTRIES {
            assert!(de.contains(fr), "missing in German: {fr}");
            assert!(es.contains(fr), "missing in Spanish: {fr}");
        }
    }

    #[test]
    fn english_dictionary_is_consistent() {
        let mut seen = std::collections::HashSet::new();
        for (fr, en) in en::ENTRIES {
            assert!(seen.insert(*fr), "duplicate key: {fr}");
            assert!(!en.is_empty(), "empty translation for {fr}");
            assert_eq!(
                fr.matches("{}").count(),
                en.matches("{}").count(),
                "placeholder count differs: {fr} → {en}"
            );
        }
        assert_eq!(tr_in(Lang::En, "Statique"), "Static");
        assert_eq!(tr_in(Lang::Fr, "Statique"), "Statique");
        assert_eq!(
            tr_in(Lang::En, "pas dans le dictionnaire"),
            "pas dans le dictionnaire"
        );
    }
}
