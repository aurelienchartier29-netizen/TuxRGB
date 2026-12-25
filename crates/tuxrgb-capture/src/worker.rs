//! A capture thread that is told to stop by a flag.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

/// Runs until it is dropped (stopped, then waited for), or ends by itself.
pub struct Worker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// `work` looks at the flag between two waits, parked: it is woken up to
    /// see it.
    pub fn start(
        name: &str,
        work: impl FnOnce(Arc<AtomicBool>) + Send + 'static,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || work(flag))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// It ended by itself.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Tells it to stop, without waiting for it: it may be stuck in a call of
    /// the system.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn abandon(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread = None;
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn it_stops_at_once_when_dropped() {
        let worker = Worker::start("test", |stop| {
            while !stop.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_secs(10));
            }
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!worker.ended());
        let since = Instant::now();
        drop(worker);
        assert!(since.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_stuck_one_is_left_behind() {
        let worker = Worker::start("test", |_| std::thread::sleep(Duration::from_secs(2))).unwrap();
        let since = Instant::now();
        worker.abandon();
        assert!(since.elapsed() < Duration::from_secs(1));
        let worker = Worker::start("test", |_| {}).unwrap();
        while !worker.ended() {
            assert!(since.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
