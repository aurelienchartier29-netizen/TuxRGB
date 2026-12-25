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
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn language() -> Lang {
    let current = CURRENT.load(Ordering::Relaxed);
    Lang::ALL[usize::from(current) % Lang::ALL.len()]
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

type Entries = &'static [(&'static str, &'static str)];

/// The translations of a language (none for French, the source).
fn entries(lang: Lang) -> Entries {
    match lang {
        Lang::Fr => &[],
        Lang::En => en::ENTRIES,
        Lang::De => de::ENTRIES,
        Lang::Es => es::ENTRIES,
    }
}

/// Translates a French source string into the current language.
#[inline]
pub fn tr(s: &str) -> &str {
    tr_in(language(), s)
}

/// Translates into a given language. Its dictionary is made at its first use.
fn tr_in(lang: Lang, s: &str) -> &str {
    static MADE: [OnceLock<HashMap<&str, &str>>; Lang::ALL.len()] =
        [const { OnceLock::new() }; Lang::ALL.len()];
    MADE[lang as usize]
        .get_or_init(|| match lang {
            Lang::Fr => typeset_french(),
            _ => entries(lang).iter().copied().collect(),
        })
        .get(s)
        .copied()
        .unwrap_or(s)
}

/// The French texts that are not shown quite as they are in the source (all
/// of them are keys of the other languages): see [`typeset`].
fn typeset_french() -> HashMap<&'static str, &'static str> {
    let texts = entries(Lang::En).iter().map(|(fr, _)| *fr);
    texts
        .filter_map(|fr| Some((fr, &*typeset(fr)?.leak())))
        .collect()
}

/// French puts a space before « : ; ! ? % ° » and inside its quotation
/// marks: one where a line never ends, or a wrapped text would start a line
/// with them. `None` if there is nothing to change.
fn typeset(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut done = 0;
    for (i, _) in s.match_indices(' ') {
        let next = s[i + 1..].chars().next();
        if s[..i].ends_with('«') || matches!(next, Some('»' | ':' | ';' | '!' | '?' | '%' | '°'))
        {
            out.push_str(&s[done..i]);
            out.push(NO_BREAK_SPACE);
            done = i + 1;
        }
    }
    (done > 0).then(|| out + &s[done..])
}

const NO_BREAK_SPACE: char = '\u{a0}';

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

/// Every sign the interface is written with, in all its languages (tests of
/// the fonts).
pub fn signs() -> std::collections::BTreeSet<char> {
    Lang::ALL
        .into_iter()
        .flat_map(entries)
        .flat_map(|(french, other)| french.chars().chain(other.chars()))
        .filter(|c| !c.is_control())
        .chain([NO_BREAK_SPACE])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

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

    /// Every language translates the same strings, once, with a place for
    /// each value.
    #[test]
    fn dictionaries_are_complete() {
        let french = |lang| -> Vec<&str> { entries(lang).iter().map(|(fr, _)| *fr).collect() };
        let expected: HashSet<_> = french(Lang::En).into_iter().collect();
        for (lang, still) in [
            (Lang::En, "Static"),
            (Lang::De, "Statisch"),
            (Lang::Es, "Estático"),
        ] {
            let keys = french(lang);
            let known: HashSet<_> = keys.iter().copied().collect();
            assert_eq!(known.len(), keys.len(), "a key twice: {lang:?}");
            let odd: Vec<_> = known.symmetric_difference(&expected).collect();
            assert!(odd.is_empty(), "not in {lang:?} and in English: {odd:?}");
            for (fr, text) in entries(lang) {
                assert!(!text.is_empty(), "empty translation for {fr}");
                let places = |s: &str| s.matches("{}").count();
                assert_eq!(places(fr), places(text), "placeholders: {fr} → {text}");
            }
            assert_eq!(tr_in(lang, "Statique"), still);
            assert_eq!(tr_in(lang, "pas au dictionnaire"), "pas au dictionnaire");
        }
        assert_eq!(tr_in(Lang::Fr, "Statique"), "Statique");
    }

    #[test]
    fn french_signs_stay_with_their_word() {
        assert_eq!(
            typeset("Dans « Appareils » : 20 % à 45 °C, prêt ? Oui !").as_deref(),
            Some(
                "Dans «\u{a0}Appareils\u{a0}»\u{a0}: 20\u{a0}% à 45\u{a0}°C, prêt\u{a0}? \
                 Oui\u{a0}!"
            )
        );
        assert_eq!(typeset("Statique, sans rien"), None);
        // Every text the interface shows, and the values it is filled with.
        for (fr, _) in entries(Lang::En) {
            let shown = tr_in(Lang::Fr, fr);
            assert_eq!(shown.replace(NO_BREAK_SPACE, " "), *fr);
            for sign in ["« ", " »", " :", " ;", " !", " ?", " %"] {
                assert!(!shown.contains(sign), "{shown}");
            }
        }
    }

    #[test]
    fn languages_go_through_the_setting() {
        // (As numbers: the setting itself is shared with the other tests.)
        for lang in Lang::ALL {
            assert_eq!(Lang::ALL[lang as usize], lang);
        }
    }
}
