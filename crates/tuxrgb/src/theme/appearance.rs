//! What the desktop says of its looks, and following its changes. How it is
//! asked depends on the system: `kde.rs` (every Linux desktop), `windows.rs`.

use std::future::Future;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tuxrgb_core::Rgb;

#[derive(Clone, Debug, PartialEq)]
pub struct SystemAppearance {
    /// `None` = the desktop has no preference.
    pub dark: Option<bool>,
    pub accent: Option<Rgb>,
    pub reduced_motion: bool,
    pub source: &'static str,
}

impl Default for SystemAppearance {
    fn default() -> Self {
        Self {
            dark: None,
            accent: None,
            reduced_motion: false,
            source: "défaut",
        }
    }
}

/// Sends the appearance, then again each time it changed. `dirty` says that
/// it may have: a change comes as a burst of signals (Plasma also rewrites
/// its files meanwhile), gathered for a moment and read once.
pub async fn follow<R>(
    read: impl Fn() -> R,
    mut dirty: UnboundedReceiver<()>,
    tx: UnboundedSender<SystemAppearance>,
) where
    R: Future<Output = SystemAppearance>,
{
    let mut last = read().await;
    let _ = tx.send(last.clone());
    while dirty.recv().await.is_some() {
        tokio::time::sleep(Duration::from_millis(150)).await;
        while dirty.try_recv().is_ok() {}
        let now = read().await;
        if now != last {
            last = now.clone();
            let _ = tx.send(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A burst of signals is one read, and only a real change is sent.
    #[tokio::test]
    async fn a_burst_is_read_once() {
        let (dirty_tx, dirty_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let reads = std::sync::Arc::new(AtomicU32::new(0));
        let accent = std::sync::Arc::new(AtomicU32::new(1));
        let (r, a) = (reads.clone(), accent.clone());
        let read = move || {
            r.fetch_add(1, Ordering::Relaxed);
            let red = a.load(Ordering::Relaxed) as u8;
            std::future::ready(SystemAppearance {
                accent: Some(Rgb::new(red, 0, 0)),
                ..SystemAppearance::default()
            })
        };
        let task = tokio::spawn(follow(read, dirty_rx, tx));
        assert_eq!(rx.recv().await.unwrap().accent, Some(Rgb::new(1, 0, 0)));
        accent.store(2, Ordering::Relaxed);
        for _ in 0..20 {
            dirty_tx.send(()).unwrap();
        }
        assert_eq!(rx.recv().await.unwrap().accent, Some(Rgb::new(2, 0, 0)));
        assert_eq!(reads.load(Ordering::Relaxed), 2);
        // Signals, but nothing new.
        dirty_tx.send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(reads.load(Ordering::Relaxed), 3);
        assert!(rx.try_recv().is_err());
        drop(dirty_tx);
        task.await.unwrap();
    }
}
