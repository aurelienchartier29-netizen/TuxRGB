//! A server that crashes, or runs and says nothing.

use std::time::{Duration, Instant};

/// What went wrong with the embedded server, to start it again when that
/// helps and less and less often when it does not.
#[derive(Default)]
pub(super) struct Trouble {
    /// Times it ended by itself lately, and the last one.
    crashes: u32,
    last_crash: Option<Instant>,
    /// Since when it has been running without a proof that it works.
    silent_since: Option<Instant>,
    /// Times it was started again for that lately, and the last one.
    restarts: u32,
    last_restart: Option<Instant>,
}

/// Seconds before the server that ended by itself is started again: the
/// first time, the second, and so on (the last one from then on).
const CRASH_WAITS: [u64; 6] = [1, 3, 10, 30, 120, 300];
/// Longest silence of a server that runs (doubled after each restart, up to
/// sixteen times).
const SILENCE: Duration = Duration::from_secs(45);
/// A session this long means the server works.
const HEALTHY: Duration = Duration::from_secs(60);
/// Trouble older than this is forgotten.
const FORGOTTEN: Duration = Duration::from_secs(30 * 60);

impl Trouble {
    fn old(at: Option<Instant>) -> bool {
        at.is_none_or(|t| t.elapsed() > FORGOTTEN)
    }

    /// The server ended by itself: how long to wait before the next start.
    pub fn crashed(&mut self) -> Duration {
        if Self::old(self.last_crash) {
            self.crashes = 0;
        }
        let wait = CRASH_WAITS[(self.crashes as usize).min(CRASH_WAITS.len() - 1)];
        self.crashes += 1;
        self.last_crash = Some(Instant::now());
        self.silent_since = None;
        Duration::from_secs(wait)
    }

    /// A new server: its own time to answer.
    pub fn started(&mut self) {
        self.silent_since = None;
    }

    /// A session of this length was lost.
    pub fn session_ended(&mut self, length: Duration) {
        if length >= HEALTHY {
            self.silent_since = None;
        }
    }

    /// Asked again and again while a running server gives no working
    /// session: `true` when it is time to start it again.
    pub fn silent_too_long(&mut self) -> bool {
        let since = *self.silent_since.get_or_insert_with(Instant::now);
        if Self::old(self.last_restart) {
            self.restarts = 0;
        }
        if since.elapsed() < SILENCE * (1 << self.restarts.min(4)) {
            return false;
        }
        self.restarts += 1;
        self.last_restart = Some(Instant::now());
        self.silent_since = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine that crashes at every start is not started in a loop; one
    /// that crashed long ago is started again at once.
    #[test]
    fn a_crashing_engine_is_started_less_and_less_often() {
        let mut t = Trouble::default();
        let waits: Vec<u64> = (0..8).map(|_| t.crashed().as_secs()).collect();
        assert_eq!(waits, [1, 3, 10, 30, 120, 300, 300, 300]);
        if let Some(long_ago) = Instant::now().checked_sub(FORGOTTEN * 2) {
            t.last_crash = Some(long_ago);
            assert_eq!(t.crashed().as_secs(), 1);
        }
    }

    #[test]
    fn a_silent_engine_is_started_again() {
        let mut t = Trouble::default();
        assert!(!t.silent_too_long(), "the clock starts");
        let ago = |s: u64| Instant::now().checked_sub(Duration::from_secs(s));
        let (Some(a), Some(b)) = (ago(50), ago(100)) else {
            return; // a machine that just started
        };
        t.silent_since = Some(a);
        assert!(t.silent_too_long());
        // Twice as long the next time.
        assert!(!t.silent_too_long());
        t.silent_since = Some(a);
        assert!(!t.silent_too_long());
        t.silent_since = Some(b);
        assert!(t.silent_too_long());
        // A session that lasted clears it, a short one does not.
        t.silent_since = Some(b);
        t.session_ended(Duration::from_secs(5));
        assert_eq!(t.silent_since, Some(b));
        t.session_ended(HEALTHY);
        assert_eq!(t.silent_since, None);
    }
}
