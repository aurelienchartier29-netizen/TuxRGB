//! A thread that sleeps until a given time, or until it is called.
//!
//! What the effect engine waits with between two images. A channel's own
//! `recv_timeout` spins, then yields the processor several times before it
//! sleeps, twice per image, for nothing; and on Windows every ordinary wait
//! ends on a tick of the system clock, 64 times a second: at 60 images a
//! second, one in sixteen came 15 ms late (until 4.7.3).

use std::sync::Arc;
use std::time::Instant;

#[cfg(not(windows))]
#[derive(Default)]
struct Bell {
    rung: std::sync::Mutex<bool>,
    heard: std::sync::Condvar,
}

#[cfg(not(windows))]
impl Bell {
    fn ring(&self) {
        *crate::signal::lock(&self.rung) = true;
        self.heard.notify_one();
    }

    fn wait_until(&self, time: Instant) {
        let left = time.saturating_duration_since(Instant::now());
        let (mut rung, _) = self
            .heard
            .wait_timeout_while(crate::signal::lock(&self.rung), left, |rung| !*rung)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *rung = false;
    }
}

/// Windows: an event, and a timer of its own precision (Windows 10 1803 and
/// later; the clock of the system otherwise).
#[cfg(windows)]
struct Bell {
    event: *mut core::ffi::c_void,
    timer: *mut core::ffi::c_void,
}

#[cfg(windows)]
mod kernel32 {
    use core::ffi::c_void;
    pub const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x2;
    /// `SYNCHRONIZE | TIMER_MODIFY_STATE`.
    pub const TIMER_ACCESS: u32 = 0x0010_0000 | 0x2;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateEventW(
            security: *const c_void,
            manual_reset: i32,
            initial: i32,
            name: *const u16,
        ) -> *mut c_void;
        pub fn SetEvent(event: *mut c_void) -> i32;
        pub fn CreateWaitableTimerExW(
            security: *const c_void,
            name: *const u16,
            flags: u32,
            access: u32,
        ) -> *mut c_void;
        pub fn SetWaitableTimer(
            timer: *mut c_void,
            due: *const i64,
            period: i32,
            routine: *const c_void,
            argument: *const c_void,
            resume: i32,
        ) -> i32;
        pub fn WaitForMultipleObjects(
            count: u32,
            handles: *const *mut c_void,
            all: i32,
            milliseconds: u32,
        ) -> u32;
        pub fn CloseHandle(handle: *mut c_void) -> i32;
    }
}

// SAFETY: kernel handles, usable from any thread.
#[cfg(windows)]
unsafe impl Send for Bell {}
// SAFETY: the same; `SetEvent` may be called from several threads at once,
// and only the thread that waits touches the timer.
#[cfg(windows)]
unsafe impl Sync for Bell {}

#[cfg(windows)]
impl Default for Bell {
    fn default() -> Self {
        use core::ptr::null;
        // SAFETY: plain creations, no name, no security attributes. A null
        // handle (never seen) is handled by the waits below.
        unsafe {
            Self {
                event: kernel32::CreateEventW(null(), 0, 0, null()),
                timer: kernel32::CreateWaitableTimerExW(
                    null(),
                    null(),
                    kernel32::CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    kernel32::TIMER_ACCESS,
                ),
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Bell {
    fn drop(&mut self) {
        for handle in [self.event, self.timer] {
            if !handle.is_null() {
                // SAFETY: our own handle, closed once.
                unsafe { kernel32::CloseHandle(handle) };
            }
        }
    }
}

#[cfg(windows)]
impl Bell {
    fn ring(&self) {
        // SAFETY: our own event (a null one is refused).
        unsafe { kernel32::SetEvent(self.event) };
    }

    fn wait_until(&self, time: Instant) {
        let left = time.saturating_duration_since(Instant::now());
        // In tenths of a microsecond, negative: from now on. (Never early.)
        let due = -i64::try_from(left.as_nanos() / 100 + 1).unwrap_or(i64::MAX);
        // SAFETY: our own timer, a valid pointer, no routine.
        let precise = !self.timer.is_null()
            && unsafe {
                kernel32::SetWaitableTimer(
                    self.timer,
                    &raw const due,
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                )
            } != 0;
        let handles = [self.event, self.timer];
        // The timer ends the wait, its own limit is a safety net.
        let limit = u32::try_from(left.as_millis()).unwrap_or(u32::MAX - 100) + 1;
        let (count, limit) = if precise { (2, limit + 50) } else { (1, limit) };
        // SAFETY: `count` valid handles.
        let ended = unsafe { kernel32::WaitForMultipleObjects(count, handles.as_ptr(), 0, limit) };
        if ended == u32::MAX {
            // Never without a pause, whatever went wrong.
            std::thread::sleep(left.min(std::time::Duration::from_millis(10)));
        }
    }
}

/// Shared between the thread that sleeps and those that call it.
#[derive(Clone, Default)]
pub struct Alarm(Arc<Bell>);

impl Alarm {
    /// Ends the wait of the thread that sleeps, or its next one.
    pub fn ring(&self) {
        self.0.ring();
    }

    /// Sleeps until `time`, or until the alarm rings (one thread only).
    pub fn wait_until(&self, time: Instant) {
        self.0.wait_until(time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn it_ends_on_time() {
        let alarm = Alarm::default();
        // (In the past: at once.)
        alarm.wait_until(Instant::now());
        let mut late: Vec<Duration> = (0..30)
            .map(|_| {
                let time = Instant::now() + Duration::from_millis(7);
                alarm.wait_until(time);
                assert!(Instant::now() >= time, "too early");
                time.elapsed()
            })
            .collect();
        late.sort();
        // (The median: another program may hold the processor for a while.)
        assert!(late[15] < Duration::from_millis(4), "{late:?}");
    }

    #[test]
    fn a_ring_ends_the_wait_or_the_next_one() {
        let alarm = Alarm::default();
        let far = Duration::from_secs(20);
        alarm.ring();
        let since = Instant::now();
        alarm.wait_until(since + far);
        assert!(since.elapsed() < Duration::from_secs(5));
        let caller = alarm.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            caller.ring();
        });
        let since = Instant::now();
        alarm.wait_until(since + far);
        assert!((0.04..5.0).contains(&since.elapsed().as_secs_f32()));
        thread.join().unwrap();
        // Heard once.
        let since = Instant::now();
        alarm.wait_until(since + Duration::from_millis(20));
        assert!(since.elapsed() >= Duration::from_millis(20));
    }
}
