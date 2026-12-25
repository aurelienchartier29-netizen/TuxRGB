//! The end of the session, sleep, and the screens that go off: what happens
//! to the computer, told to the services in time to turn the LEDs off.

use super::ServiceEvent;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerKind {
    Shutdown,
    Sleep,
}

/// What the watchers of this file say to the services.
pub(super) enum PowerEvent {
    /// Turn everything off, then answer on `done` (releases the inhibitor).
    Before {
        kind: PowerKind,
        done: tokio::sync::oneshot::Sender<()>,
    },
    Resumed,
    /// Every screen off (`true`) or one back on.
    Screen(bool),
    /// TuxRGB is told to stop (SIGTERM…: the session ends).
    #[cfg_attr(windows, allow(dead_code))]
    Terminate,
}

/// Longest time TuxRGB holds a shutdown, restart, logout or sleep back:
/// the blackout's own strict limit plus a margin for the messages. Never
/// noticeable, whatever the hardware (see `BLACKOUT_BUDGET`).
pub const POWER_DOWN_BUDGET: Duration = Duration::from_millis(500);
/// The same while the devices are being looked for (the seconds after a
/// resume, a start): the ones known are gone, and the new ones would stay
/// lit once the computer is off. A little less than what logind and Windows
/// allow (5 s).
const POWER_DOWN_LOOKING: Duration = Duration::from_millis(4300);

/// The one of the two that fits now.
pub fn power_down_budget() -> Duration {
    if tuxrgb_openrgb::bridge::looking_for_devices() {
        POWER_DOWN_LOOKING
    } else {
        POWER_DOWN_BUDGET
    }
}

/// Longest time TuxRGB stays once it was told to stop: a window stuck with
/// its desktop does not hold the end of the session back. (More than the
/// window's own limit, see `App::begin_quit_with`.)
#[cfg(target_os = "linux")]
const STUCK: Duration = Duration::from_secs(8);

/// TuxRGB was told to stop: it does, whatever happens to its window. (A
/// thread of its own: the services are gone before a window that waits for
/// a desktop that does not answer any more.)
#[cfg(target_os = "linux")]
pub(super) fn end_all_the_same() {
    let _ = std::thread::Builder::new()
        .name("tuxrgb-end".into())
        .stack_size(64 * 1024)
        .spawn(|| {
            std::thread::sleep(STUCK);
            tracing::warn!("the window does not end: TuxRGB stops all the same");
            // SAFETY: ends the process as it is (its engine ends with it):
            // what the libraries of a stuck window do at a normal end could
            // wait as well.
            unsafe { libc::_exit(0) };
        });
}

/// Starts every watcher of this system.
#[cfg(target_os = "linux")]
pub(super) fn watch(
    power: mpsc::UnboundedSender<PowerEvent>,
    _: mpsc::UnboundedSender<ServiceEvent>,
) {
    tokio::spawn(signals(power.clone()));
    // Screens off / on (KWin DPMS, Mutter, inactivity).
    let (screens, mut changes) = mpsc::unbounded_channel::<bool>();
    crate::screen_watch::spawn(screens);
    let told = power.clone();
    tokio::spawn(async move {
        while let Some(off) = changes.recv().await {
            let _ = told.send(PowerEvent::Screen(off));
        }
    });
    tokio::spawn(logind_watch(power));
    tokio::spawn(crate::mount::until_the_end());
}

/// Starts every watcher of this system.
#[cfg(windows)]
pub(super) fn watch(
    power: mpsc::UnboundedSender<PowerEvent>,
    ev: mpsc::UnboundedSender<ServiceEvent>,
) {
    // Ctrl+C / console closed (when started from a terminal).
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::info!("Ctrl+C received");
            let _ = ev.send(ServiceEvent::Terminate);
        }
    });
    tokio::spawn(windows_power_watch(power));
}

/// Logout / reboot / kill: the LEDs go dark, the configuration is saved and
/// the server stopped cleanly instead of dying mid-write.
#[cfg(target_os = "linux")]
async fn signals(power: mpsc::UnboundedSender<PowerEvent>) {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int), Ok(mut hup)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
        signal(SignalKind::hangup()),
    ) else {
        return;
    };
    crate::comeback::heard();
    tokio::select! {
        _ = term.recv() => tracing::info!("SIGTERM received"),
        _ = int.recv() => tracing::info!("SIGINT received"),
        _ = hup.recv() => tracing::info!("SIGHUP received"),
    }
    let _ = power.send(PowerEvent::Terminate);
}

/// Holds a logind "delay" inhibitor so the system waits (at most
/// [`POWER_DOWN_BUDGET`], logind would allow 5 s) for TuxRGB to turn the
/// LEDs off before it shuts down or sleeps, and reports resume. Without
/// logind (containers, some init systems) it simply does nothing.
#[cfg(target_os = "linux")]
async fn logind_watch(power: mpsc::UnboundedSender<PowerEvent>) {
    use futures::StreamExt;
    let Ok(conn) = zbus::Connection::system().await else {
        tracing::info!("no system bus: no shutdown / sleep integration");
        return;
    };
    let proxy = match zbus::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await
    {
        Ok(p) => p,
        Err(e) => {
            tracing::info!("logind unavailable ({e}): no shutdown / sleep integration");
            return;
        }
    };
    let inhibit = || async {
        proxy
            .call::<_, _, zbus::zvariant::OwnedFd>(
                "Inhibit",
                &(
                    "shutdown:sleep",
                    "TuxRGB",
                    "Extinction de l'éclairage RGB",
                    "delay",
                ),
            )
            .await
    };
    let (Ok(mut shutdown), Ok(mut sleep)) = (
        proxy.receive_signal("PrepareForShutdown").await,
        proxy.receive_signal("PrepareForSleep").await,
    ) else {
        return;
    };
    let mut lock = match inhibit().await {
        Ok(fd) => Some(fd),
        Err(e) => {
            tracing::warn!("logind inhibitor refused: {e}");
            None
        }
    };
    tracing::info!(
        inhibitor = lock.is_some(),
        "logind shutdown / sleep integration active"
    );
    loop {
        let (kind, start) = tokio::select! {
            Some(m) = shutdown.next() => (PowerKind::Shutdown, m.body().deserialize::<bool>().unwrap_or(true)),
            Some(m) = sleep.next() => (PowerKind::Sleep, m.body().deserialize::<bool>().unwrap_or(true)),
            else => return,
        };
        if start {
            tracing::info!(?kind, "system going down: turning the LEDs off");
            let (tx, rx) = tokio::sync::oneshot::channel();
            let started = std::time::Instant::now();
            if kind == PowerKind::Shutdown {
                // The desktop that goes away from here on does not come back.
                crate::comeback::leaving();
            }
            let budget = power_down_budget();
            let _ = power.send(PowerEvent::Before { kind, done: tx });
            let _ = tokio::time::timeout(budget + Duration::from_millis(50), rx).await;
            tracing::info!(
                ms = started.elapsed().as_millis() as u64,
                "LEDs off: system released"
            );
            // Releasing the inhibitor lets logind continue.
            drop(lock.take());
        } else {
            if kind == PowerKind::Sleep {
                tracing::info!("resumed from sleep");
                let _ = power.send(PowerEvent::Resumed);
            } else {
                // A shutdown that was cancelled: the LEDs come back too.
                tracing::info!("shutdown cancelled");
                crate::comeback::staying();
                let _ = power.send(PowerEvent::Resumed);
            }
            // Ready for the next shutdown or sleep.
            if lock.is_none() {
                lock = match inhibit().await {
                    Ok(fd) => Some(fd),
                    Err(e) => {
                        tracing::warn!("logind inhibitor refused: {e}");
                        None
                    }
                };
            }
        }
    }
}

/// Windows: `WM_QUERYENDSESSION` / `WM_POWERBROADCAST` of the
/// hidden window (`win::host`), turned into the same events as logind's:
/// the window procedure holds Windows back until the LEDs are dark.
#[cfg(windows)]
async fn windows_power_watch(power: mpsc::UnboundedSender<PowerEvent>) {
    use crate::win::host::{self, PowerSignal};
    let (tx, mut rx) = mpsc::unbounded_channel();
    host::set_power_sink(tx);
    let ready = tokio::task::spawn_blocking(|| host::hwnd().is_some())
        .await
        .unwrap_or(false);
    if !ready {
        tracing::info!("no Windows integration window: no shutdown / sleep integration");
        return;
    }
    tracing::info!("Windows shutdown / sleep integration active");
    while let Some(signal) = rx.recv().await {
        let (kind, answer) = match signal {
            PowerSignal::EndSession(answer) => (PowerKind::Shutdown, answer),
            PowerSignal::Suspend(answer) => (PowerKind::Sleep, answer),
            PowerSignal::EndSessionCancelled | PowerSignal::Resumed => {
                let _ = power.send(PowerEvent::Resumed);
                continue;
            }
            PowerSignal::Display(on) => {
                let _ = power.send(PowerEvent::Screen(!on));
                continue;
            }
        };
        let (done, wait) = tokio::sync::oneshot::channel();
        let budget = power_down_budget();
        let _ = power.send(PowerEvent::Before { kind, done });
        let _ = tokio::time::timeout(budget, wait).await;
        let _ = answer.send(());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A fake logind on a private bus: hands out a pipe as the inhibitor.
    struct MockLogind {
        read_end: Arc<std::sync::Mutex<Option<OwnedFd>>>,
        inhibited: Arc<AtomicBool>,
    }

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl MockLogind {
        fn inhibit(
            &self,
            what: &str,
            _who: &str,
            _why: &str,
            mode: &str,
        ) -> zbus::zvariant::OwnedFd {
            assert_eq!(what, "shutdown:sleep");
            assert_eq!(mode, "delay");
            let mut fds = [0; 2];
            // SAFETY: two descriptors, written to a buffer of that size.
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
            // SAFETY: just made, and owned by nothing else.
            let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
            *self.read_end.lock().unwrap() = Some(r);
            self.inhibited.store(true, Ordering::SeqCst);
            zbus::zvariant::OwnedFd::from(w)
        }

        #[zbus(signal)]
        async fn prepare_for_shutdown(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            start: bool,
        ) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn prepare_for_sleep(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            start: bool,
        ) -> zbus::Result<()>;
    }

    /// The logind tests point the system bus at their own daemon (a
    /// process-wide variable): one at a time.
    static DBUS_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// A shutdown announced by a fake logind that TuxRGB watches.
    struct Announced {
        daemon: std::process::Child,
        _server: zbus::Connection,
        /// The inhibitor TuxRGB holds, seen from logind: read to its end once
        /// TuxRGB lets go.
        inhibitor: std::fs::File,
        /// Tells the watcher that the LEDs are off.
        done: Option<tokio::sync::oneshot::Sender<()>>,
    }

    impl Drop for Announced {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    /// `None`: no dbus-daemon here.
    async fn announce_a_shutdown() -> Option<Announced> {
        let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
        else {
            eprintln!("no dbus-daemon: skipped");
            return None;
        };
        let mut addr = String::new();
        {
            let out = daemon.stdout.as_mut().unwrap();
            let mut byte = [0u8; 1];
            while out.read(&mut byte).unwrap_or(0) == 1 && byte[0] != b'\n' {
                addr.push(byte[0] as char);
            }
        }
        // SAFETY: only these tests read the system bus address.
        unsafe { std::env::set_var("DBUS_SYSTEM_BUS_ADDRESS", &addr) };

        let read_end = Arc::new(std::sync::Mutex::new(None));
        let inhibited = Arc::new(AtomicBool::new(false));
        let logind = MockLogind {
            read_end: read_end.clone(),
            inhibited: inhibited.clone(),
        };
        let server = zbus::connection::Builder::address(addr.as_str())
            .unwrap()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at("/org/freedesktop/login1", logind)
            .unwrap()
            .build()
            .await
            .expect("mock logind");

        let (power_tx, mut power_rx) = mpsc::unbounded_channel();
        tokio::spawn(logind_watch(power_tx));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !inhibited.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(inhibited.load(Ordering::SeqCst), "no inhibitor taken");
        tokio::time::sleep(Duration::from_millis(100)).await;

        let iface = server
            .object_server()
            .interface::<_, MockLogind>("/org/freedesktop/login1")
            .await
            .unwrap();
        MockLogind::prepare_for_shutdown(iface.signal_emitter(), true)
            .await
            .unwrap();
        let ev = tokio::time::timeout(Duration::from_secs(3), power_rx.recv())
            .await
            .expect("power event")
            .expect("channel open");
        let PowerEvent::Before { kind, done } = ev else {
            panic!("expected PowerEvent::Before");
        };
        assert_eq!(kind, PowerKind::Shutdown);
        let inhibitor = read_end.lock().unwrap().take().unwrap().into();
        Some(Announced {
            daemon,
            _server: server,
            inhibitor,
            done: Some(done),
        })
    }

    /// Waits for TuxRGB to let go of the inhibitor; how long it took.
    fn released(inhibitor: &std::fs::File) -> tokio::task::JoinHandle<Duration> {
        let mut pipe = inhibitor.try_clone().unwrap();
        tokio::task::spawn_blocking(move || {
            let since = std::time::Instant::now();
            assert_eq!(pipe.read(&mut [0u8; 1]).unwrap_or(0), 0, "EOF expected");
            since.elapsed()
        })
    }

    /// The inhibitor is held until TuxRGB confirmed the LEDs are off, then
    /// released so the shutdown continues.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_waits_for_the_blackout_then_releases_logind() {
        let _serial = DBUS_TESTS.lock().await;
        let Some(mut announced) = announce_a_shutdown().await else {
            return;
        };
        // Still inhibited while the LEDs are being turned off…
        let reader = released(&announced.inhibitor);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!reader.is_finished(), "inhibitor released too early");
        // … and released right after the confirmation.
        let _ = announced.done.take().unwrap().send(());
        let waited = tokio::time::timeout(Duration::from_secs(2), reader)
            .await
            .expect("inhibitor released")
            .unwrap();
        assert!(waited >= Duration::from_millis(250));
    }

    /// A blackout that never confirms (stuck device, stuck server) still
    /// lets the shutdown go on within the strict budget.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_is_never_held_longer_than_the_budget() {
        let _serial = DBUS_TESTS.lock().await;
        let Some(announced) = announce_a_shutdown().await else {
            return;
        };
        let held = tokio::time::timeout(Duration::from_secs(3), released(&announced.inhibitor))
            .await
            .expect("inhibitor released")
            .unwrap();
        assert!(
            held <= POWER_DOWN_BUDGET + Duration::from_millis(200),
            "shutdown held back for {held:?}"
        );
    }
}
