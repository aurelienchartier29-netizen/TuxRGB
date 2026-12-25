//! The frames shown in the window: no more often than it draws them, fewer
//! where drawing them is a lot of work, and none at all while there is no
//! window.

use super::{PreviewFrame, ServiceEvent};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tuxrgb_core::engine::Frame;

/// Time of the last redraw of the window, in milliseconds since
/// [`clock_ms`]'s origin (0: never). See [`note_redraw`].
static LAST_REDRAW_MS: AtomicU64 = AtomicU64::new(0);
/// The window has the keyboard focus (the user is in TuxRGB).
static WINDOW_FOCUSED: AtomicBool = AtomicBool::new(true);

/// The window gained or lost the focus: without it (a game in front, even
/// one that covers it – Windows keeps drawing covered windows), the preview
/// is shown 10 times a second instead of 30.
pub fn set_window_focused(on: bool) {
    WINDOW_FOCUSED.store(on, Ordering::Relaxed);
}

/// How much of its time the interface thread was at work during the last
/// second, in thousandths (0: nothing new). See [`note_work`].
static BUSY: AtomicU32 = AtomicU32::new(0);

/// Called by the interface thread for every preview frame it receives.
/// Without the graphics card, drawing the window takes that thread nearly
/// all of its time: the preview slows down to leave it half (4.7.3).
pub fn note_work() {
    thread_local! {
        /// When this second began, and the processor time used until then.
        static SINCE: Cell<Option<(Instant, Duration)>> = const { Cell::new(None) };
    }
    let (now, used) = (Instant::now(), thread_time());
    if let Some((then, before)) = SINCE.get() {
        let elapsed = now.duration_since(then);
        if elapsed < Duration::from_secs(1) {
            return;
        }
        // (Not the time since the window was last open.)
        if elapsed < Duration::from_secs(3) {
            let share = used.saturating_sub(before).as_secs_f32() / elapsed.as_secs_f32();
            BUSY.store((share * 1000.0) as u32, Ordering::Relaxed);
        }
    }
    SINCE.set(Some((now, used)));
}

/// Processor time this thread has used.
fn thread_time() -> Duration {
    #[cfg(target_os = "linux")]
    {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the clock of this thread, read into a buffer of its own.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut t) };
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let [mut made, mut gone, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the pseudo handle of this thread, and four buffers.
        let _ = unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &raw mut made,
                &raw mut gone,
                &raw mut kernel,
                &raw mut user,
            )
        };
        // (In units of 100 ns.)
        let units = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        Duration::from_nanos((units(kernel) + units(user)) * 100)
    }
}

/// The time between two preview frames, once the interface thread has been
/// at work `busy` thousandths of the last second: longer if that is more
/// than half of it, down to 30 frames a second again if it is less.
fn pace(period: Duration, busy: u32) -> Duration {
    let half = busy as f32 / 500.0;
    period
        .mul_f32(half.clamp(0.5, 2.0))
        .clamp(PREVIEW_PERIOD, HIDDEN_PERIOD)
}

fn clock_ms() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Called for every redraw of the window. A minimised window, one on
/// another virtual desktop or hidden by the compositor is not redrawn
/// (Wayland sends it no frame callbacks): the preview feed notices and
/// slows down, so nothing is built for a picture nobody sees.
pub fn note_redraw() {
    LAST_REDRAW_MS.store(clock_ms(), Ordering::Relaxed);
}

/// Preview rate while the window is drawn (≤ 30 Hz, see [`pace`]) and while
/// it is not: a few frames per second keep it current and notice it coming
/// back.
const PREVIEW_PERIOD: Duration = Duration::from_millis(33);
const HIDDEN_PERIOD: Duration = Duration::from_millis(250);
const UNFOCUSED_PERIOD: Duration = Duration::from_millis(100);

/// Notices a window that stopped drawing: a visible window redraws right
/// after each preview frame, a hidden one never does.
const UNDRAWN_AFTER_MS: u64 = 1000;

#[derive(Default)]
struct DrawWatch {
    /// When the oldest frame not yet followed by a redraw was sent (0: none).
    pending_since: u64,
}

impl DrawWatch {
    /// A frame was just sent at `now`; `last_redraw` is the time of the
    /// window's last redraw. `true` once frames have gone without any redraw
    /// for a second: a window that draws slowly (software rendering on a
    /// busy machine) still redraws within that time, a hidden one does not.
    fn on_send(&mut self, now: u64, last_redraw: u64) -> bool {
        if self.pending_since == 0 || last_redraw >= self.pending_since {
            self.pending_since = now;
        }
        now.saturating_sub(self.pending_since) >= UNDRAWN_AFTER_MS
            && last_redraw < self.pending_since
    }

    /// The window drew again since frames started piling up.
    fn drawn_again(&self, last_redraw: u64) -> bool {
        last_redraw >= self.pending_since
    }
}

pub(super) async fn feed(
    mut frames: watch::Receiver<Arc<Frame>>,
    mut enabled: watch::Receiver<bool>,
    ev: mpsc::UnboundedSender<ServiceEvent>,
) {
    loop {
        // Sleep until a window wants the preview.
        if enabled.wait_for(|on| *on).await.is_err() {
            return;
        }
        frames.mark_changed();
        let mut last_seq = None;
        let mut watch = DrawWatch::default();
        let mut was_hidden = false;
        let mut period = PREVIEW_PERIOD;
        loop {
            tokio::select! {
                changed = frames.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let f = frames.borrow_and_update().clone();
                    // The engine's keep-alive republishes the same frame:
                    // nothing new to show.
                    if last_seq == Some(f.seq) {
                        continue;
                    }
                    last_seq = Some(f.seq);
                    // The canvas glow, built here rather than on the
                    // interface thread (same image, see `ui::backdrop`).
                    let sheet = crate::ui::backdrop::sheet();
                    let backdrop = f
                        .backdrop
                        .as_deref()
                        .map(|b| (sheet, crate::ui::backdrop::soften(b, sheet)));
                    if ev
                        .send(ServiceEvent::Preview(PreviewFrame { frame: f, backdrop }))
                        .is_err()
                    {
                        return;
                    }
                    let hidden = watch.on_send(clock_ms(), LAST_REDRAW_MS.load(Ordering::Relaxed));
                    if hidden != was_hidden {
                        was_hidden = hidden;
                        tracing::debug!(hidden, "preview: window drawn state changed");
                        // Minimised: what the drawing freed goes back to
                        // the system (glibc keeps it otherwise).
                        if hidden {
                            let _ = crate::memory::release_unused();
                        }
                    }
                    if hidden {
                        // Next frame in a moment, or as soon as the window
                        // draws again (shown, or a long frame is over).
                        let until = tokio::time::Instant::now() + HIDDEN_PERIOD;
                        while tokio::time::Instant::now() < until
                            && !watch.drawn_again(LAST_REDRAW_MS.load(Ordering::Relaxed))
                        {
                            tokio::time::sleep(PREVIEW_PERIOD).await;
                        }
                    } else {
                        match BUSY.swap(0, Ordering::Relaxed) {
                            0 => {}
                            busy => period = pace(period, busy),
                        }
                        let focused = WINDOW_FOCUSED.load(Ordering::Relaxed);
                        let least = if focused { PREVIEW_PERIOD } else { UNFOCUSED_PERIOD };
                        tokio::time::sleep(period.max(least)).await;
                    }
                }
                changed = enabled.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if !*enabled.borrow() {
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window whose every frame takes this many milliseconds to draw:
    /// the share of its time the interface thread works once the rate of
    /// the preview has settled, and that rate.
    fn settled(drawing: f32) -> (f32, f32) {
        let mut period = PREVIEW_PERIOD;
        let share = |period: Duration| (drawing / (period.as_secs_f32() * 1000.0)).min(1.0);
        for _ in 0..12 {
            period = pace(period, (share(period) * 1000.0) as u32);
        }
        (share(period), 1.0 / period.as_secs_f32())
    }

    #[test]
    fn a_window_slow_to_draw_leaves_its_thread_half_of_its_time() {
        // The graphics card: always 30 frames a second.
        for drawing in [0.5, 2.0, 10.0, 16.0] {
            let (_, rate) = settled(drawing);
            assert!(rate > 30.0, "{drawing} ms: {rate} frames a second");
        }
        // The processor: fewer, and half of its time at most.
        for drawing in [20.0, 28.0, 60.0, 110.0] {
            let (share, rate) = settled(drawing);
            assert!((0.45..0.56).contains(&share), "{drawing} ms: {share}");
            assert!(rate < 30.0 && rate > 4.0, "{drawing} ms: {rate}");
        }
        // It goes back to 30 as soon as there is less to draw.
        let mut period = HIDDEN_PERIOD;
        for _ in 0..4 {
            period = pace(period, 20);
        }
        assert_eq!(period, PREVIEW_PERIOD);
    }

    #[test]
    fn the_time_of_a_thread_is_its_own() {
        let before = thread_time();
        std::thread::sleep(Duration::from_millis(60));
        let asleep = thread_time() - before;
        assert!(asleep < Duration::from_millis(40), "{asleep:?}");
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(150) {
            std::hint::spin_loop();
        }
        assert!(thread_time() > before + asleep, "it counts");
    }

    #[test]
    fn hidden_only_when_frames_stop_being_drawn() {
        let mut w = DrawWatch::default();
        // Visible: every frame is drawn ~10 ms after being sent.
        let mut redraw = 0;
        for i in 0..20u64 {
            let now = 1000 + i * 33;
            assert!(!w.on_send(now, redraw), "frame {i}");
            redraw = now + 10;
        }
        // Drawn slowly (one redraw every 400 ms): still visible.
        let start = 2000;
        for i in 0..30u64 {
            let now = start + i * 33;
            let drawn = start + (i * 33) / 400 * 400;
            assert!(!w.on_send(now, drawn.max(redraw)), "slow frame {i}");
        }
        redraw = start + 29 * 33;
        // Minimised: no more redraws. Hidden after ~1 s of frames.
        let first = start + 30 * 33;
        let hidden: Vec<bool> = (0..40u64)
            .map(|i| w.on_send(first + i * 33, redraw))
            .collect();
        assert!(hidden[..30].iter().all(|h| !*h), "{hidden:?}");
        assert!(hidden[31..].iter().all(|h| *h), "{hidden:?}");
        assert!(!w.drawn_again(redraw));
        assert!(w.drawn_again(first + 40 * 33));
        // Shown again: the next frame after a redraw counts as visible.
        let back = first + 40 * 33 + 400;
        assert!(!w.on_send(back, back - 5));
        // A static effect, nothing sent for a long time, then animated
        // again: visible straight away.
        assert!(!w.on_send(back + 60_000, back + 10));
        assert!(!w.on_send(back + 60_033, back + 60_010));
    }
}
