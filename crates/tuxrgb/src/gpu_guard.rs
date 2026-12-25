//! What became of the last window drawn by the graphics card.
//!
//! A graphics driver can take the whole process down while the window is
//! being created. A note on the disk says that a window is being created; a
//! start that finds it knows that the previous one died there, and draws in
//! software: TuxRGB can always be opened.
//!
//! One death proves little (a power cut, a computer turned off at that very
//! moment): the graphics card gets another chance at the following start.
//! The software renderer becomes the setting after two failures in a row
//! (4.7.3; it used to after one, for good).

use crate::paths;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Failures in a row after which the graphics card is left alone.
const ENOUGH: u32 = 2;

/// Failures in a row, up to this start.
static FAILURES: AtomicU32 = AtomicU32::new(0);
/// The previous start died with its window being created.
static DIED: AtomicBool = AtomicBool::new(false);

/// The note, as left by the previous start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Note {
    /// A window was being created, after that many failures.
    Opening(u32),
    /// That many failures; the start that wrote it drew in software.
    Failed(u32),
}

impl Note {
    fn read(path: &Path) -> Option<Self> {
        let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
        let mut words = text.split_whitespace();
        let kind = words.next();
        let failures = words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        Some(match kind {
            Some("failed") => Self::Failed(failures),
            // (4.7.2 and earlier wrote a sentence; a power cut leaves an
            // empty file.)
            _ => Self::Opening(failures),
        })
    }

    fn write(self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = match self {
            Self::Opening(n) => format!("opening {n}\n"),
            Self::Failed(n) => format!("failed {n}\n"),
        };
        if let Err(e) = std::fs::write(path, text) {
            tracing::debug!("{}: {e}", path.display());
        }
    }
}

/// Failures in a row, and whether the previous start was one.
fn after(note: Option<Note>) -> (u32, bool) {
    match note {
        None => (0, false),
        Some(Note::Failed(n)) => (n, false),
        Some(Note::Opening(n)) => (n.saturating_add(1), true),
    }
}

/// Reads the note of the previous start: did it die creating its window?
/// Changes nothing on the disk – this process may only be a second launch,
/// or hand over to the administrator's one.
pub fn previous_start_died() -> bool {
    let (failures, died) = after(Note::read(&paths::paths().gpu_marker));
    FAILURES.store(failures, Ordering::Relaxed);
    DIED.store(died, Ordering::Relaxed);
    died
}

/// What this start, drawn in software because the previous one died, does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Software this time; the graphics card is tried again next time.
    ThisTime,
    /// Too many failures in a row: software from now on.
    FromNowOn,
}

/// Called once by the instance that stays, before its window opens.
pub fn decide() -> Option<Decision> {
    DIED.swap(false, Ordering::Relaxed)
        .then(|| decide_on(&paths::paths().gpu_marker, FAILURES.load(Ordering::Relaxed)))
}

fn decide_on(path: &Path, failures: u32) -> Decision {
    if failures >= ENOUGH {
        let _ = std::fs::remove_file(path);
        Decision::FromNowOn
    } else {
        Note::Failed(failures).write(path);
        Decision::ThisTime
    }
}

/// A window is about to be created with the graphics card.
pub fn window_opening() {
    Note::Opening(FAILURES.load(Ordering::Relaxed)).write(&paths::paths().gpu_marker);
}

/// It has drawn for a while, or TuxRGB quits normally: no failure.
pub fn window_fine() {
    if !crate::theme::light::software() {
        FAILURES.store(0, Ordering::Relaxed);
        let _ = std::fs::remove_file(&paths::paths().gpu_marker);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A start: `renderer works`, and what the user sees.
    fn start(path: &Path, works: bool) -> (&'static str, Option<Decision>) {
        let (failures, died) = after(Note::read(path));
        if died {
            return ("software", Some(decide_on(path, failures)));
        }
        Note::Opening(failures).write(path);
        if works {
            std::fs::remove_file(path).unwrap();
        }
        ("gpu", None)
    }

    #[test]
    fn one_accident_is_forgiven() {
        let dir = std::env::temp_dir().join(format!("tuxrgb-guard-{}", std::process::id()));
        let note = dir.join("one");
        assert_eq!(start(&note, true), ("gpu", None));
        // Turned off at the wrong moment.
        assert_eq!(start(&note, false), ("gpu", None));
        assert_eq!(start(&note, true), ("software", Some(Decision::ThisTime)));
        // The next one draws with the graphics card again, and all is
        // forgotten.
        assert_eq!(start(&note, true), ("gpu", None));
        assert!(!note.exists());
        assert_eq!(start(&note, false), ("gpu", None));
        assert_eq!(start(&note, true), ("software", Some(Decision::ThisTime)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_driver_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("tuxrgb-guard2-{}", std::process::id()));
        let note = dir.join("two");
        assert_eq!(start(&note, false), ("gpu", None));
        assert_eq!(start(&note, false), ("software", Some(Decision::ThisTime)));
        assert_eq!(start(&note, false), ("gpu", None));
        assert_eq!(start(&note, false), ("software", Some(Decision::FromNowOn)));
        assert!(!note.exists(), "the setting takes over");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notes_of_other_versions_and_torn_ones() {
        let dir = std::env::temp_dir().join(format!("tuxrgb-guard3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let note = dir.join("three");
        for (text, want) in [
            (&b"gpu window being created\n"[..], Note::Opening(0)),
            (b"", Note::Opening(0)),
            (b"\xff\xfe\x00", Note::Opening(0)),
            (b"opening 1\n", Note::Opening(1)),
            (b"failed 1\n", Note::Failed(1)),
            (b"failed", Note::Failed(0)),
        ] {
            std::fs::write(&note, text).unwrap();
            assert_eq!(Note::read(&note), Some(want), "{text:?}");
        }
        assert_eq!(after(Some(Note::Opening(u32::MAX))), (u32::MAX, true));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Note::read(&note), None);
    }
}
