//! Background services, running for the whole life of the process (even
//! with no window open):
//!
//! * the effect engine thread,
//! * the OpenRGB bridge (embedded server + SDK client),
//! * the tray icon,
//! * the desktop appearance watcher,
//! * audio / screen capture (only while a reactive effect is active),
//! * the hardware displays (AIO screens, digital displays, 3.1),
//! * the throttled preview feed for the GUI (only while a window is open).
//!
//! It is exposed to iced as a single subscription stream; the GUI talks back
//! through the [`ServiceHandle`] delivered in [`ServiceEvent::Ready`].

use crate::theme::kde::{self, SystemAppearance};
use crate::tray::{self, TrayAction, TrayState};
use iced::futures::{SinkExt, Stream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tuxrgb_capture::CaptureError;
use tuxrgb_capture::audio::AudioCapture;
use tuxrgb_capture::hardware::HardwareMonitor;
use tuxrgb_capture::screen::ScreenCapture;
use tuxrgb_capture::shader::{ShaderRenderer, ShaderSettings};
use tuxrgb_core::engine::{self, EngineCommand, EngineConfig, EngineStats, Frame};
use tuxrgb_core::{EffectKind, Rgb, SharedInputs};
use tuxrgb_openrgb::{BridgeCommand, BridgeConfig, BridgeEvent};

#[derive(Clone)]
pub struct ServiceHandle {
    commands: mpsc::UnboundedSender<ServiceCommand>,
    engine: crossbeam_channel::Sender<EngineCommand>,
    pub stats: Arc<EngineStats>,
}

impl std::fmt::Debug for ServiceHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServiceHandle")
    }
}

impl ServiceHandle {
    pub fn send(&self, cmd: ServiceCommand) {
        let _ = self.commands.send(cmd);
    }

    pub fn engine(&self, cmd: EngineCommand) {
        let _ = self.engine.try_send(cmd);
    }

    pub fn bridge(&self, cmd: BridgeCommand) {
        self.send(ServiceCommand::Bridge(cmd));
    }
}

pub struct StartConfig {
    pub bridge: BridgeConfig,
    pub tray: TrayState,
}

pub enum ServiceCommand {
    Start(Box<StartConfig>),
    Bridge(BridgeCommand),
    /// Enables the ≤30 Hz preview feed (window open).
    SetPreview(bool),
    Tray(TrayState),
    Capture(CaptureRequest),
    /// To the hardware displays thread.
    Displays(crate::displays::Command),
    /// To the fan control thread.
    Fans(crate::fans::Command),
    /// To the game controllers thread (4.6, Linux).
    Controllers(crate::controllers::Command),
    /// Desktop notification (freedesktop): "Open" plus, optionally, the
    /// issue's own action (`(key, label)`, reported back when clicked).
    Notify {
        summary: String,
        body: String,
        action: Option<(String, String)>,
    },
    Shutdown {
        turn_off: bool,
    },
}

/// Which inputs the active effects and the hardware displays need.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureRequest {
    pub audio: bool,
    pub screen: bool,
    /// An effect in use shows the screen, even while the LEDs are off.
    pub screen_effect: bool,
    /// The effect has just been chosen (again): a sharing refused or
    /// stopped before is asked for anew.
    pub chosen: bool,
    pub hardware: bool,
    /// How often the sensors are read (`None`: the default second).
    pub hardware_period: Option<Duration>,
    pub shader: Option<ShaderSettings>,
    pub screencast_token: Option<String>,
    /// What is playing, for the "Pochette" effect (4.7).
    pub media: bool,
    /// Covers only found on the web may be downloaded.
    pub media_online: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CaptureStatus {
    Off,
    Starting,
    Running,
    Failed(String),
    Cancelled,
}

/// A preview frame for the GUI, with the soft canvas background already
/// built from it (off the interface thread) for the given theme darkness.
#[derive(Clone, Debug)]
pub struct PreviewFrame {
    pub frame: Arc<Frame>,
    pub backdrop: Option<(bool, iced::widget::image::Handle)>,
}

#[derive(Clone, Debug)]
pub enum ServiceEvent {
    Ready(ServiceHandle),
    Bridge(BridgeEvent),
    Preview(PreviewFrame),
    Appearance(SystemAppearance),
    Tray(TrayAction),
    TrayAvailable(bool),
    Audio(CaptureStatus),
    Screen(CaptureStatus),
    Shader(CaptureStatus),
    /// What the players play (`None`: nothing, or not watched).
    Media(Option<crate::media::NowPlaying>),
    ScreencastToken(Option<String>),
    /// Every hardware display, as the settings page shows it.
    Displays(Vec<crate::displays::DisplayState>),
    Fans(crate::fans::FansState),
    /// The game controllers connected, as the Manettes page shows them.
    Controllers(Vec<crate::controllers::Controller>),
    /// Every screen went off (`true`) or one came back.
    ScreensOff(bool),
    /// A second launch asked this instance to show itself.
    Activate(crate::instance::ActivateRequest),
    /// SIGTERM / SIGINT / SIGHUP (logout, reboot, `kill`): save and stop.
    Terminate,
    /// The system is about to shut down / sleep: the LEDs are already off.
    PowerDown(PowerKind),
    /// Back from sleep: the LEDs can come back.
    Resumed,
    /// The user clicked a TuxRGB notification (`Some(key)`: its action
    /// button).
    NotificationClicked(Option<String>),
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerKind {
    Shutdown,
    Sleep,
}

/// From the logind watcher to the service loop.
enum PowerEvent {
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
fn end_all_the_same() {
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

/// Longest wait for the hardware displays to get back to their own screens
/// (quit, shutdown).
const DISPLAYS_BUDGET: Duration = Duration::from_millis(300);
/// After a resume, the devices get their colours back at once, and are set
/// up from scratch after this delay: some RGB chips restart after the USB
/// resume and miss the first setup (4.6.2: MSI boards then left part of
/// their LEDs off), and those that lost power need more than their colours
/// (4.7.1: fan hubs back to their own rainbow).
const LATE_REAPPLY: Duration = Duration::from_secs(4);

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

/// Windows: notifications as balloons of the tray icon (shown
/// as toasts by Windows 10/11); a click opens TuxRGB.
#[cfg(windows)]
#[derive(Clone)]
struct Notifier;

#[cfg(windows)]
impl Notifier {
    async fn new(_ev: mpsc::UnboundedSender<ServiceEvent>) -> Option<Self> {
        Some(Self)
    }

    async fn send(&self, summary: &str, body: &str, _action: Option<(String, String)>) {
        crate::tray::notify(summary, body);
    }
}

/// freedesktop notifications: sends them and reports clicks.
#[cfg(target_os = "linux")]
#[derive(Clone)]
struct Notifier {
    proxy: zbus::Proxy<'static>,
    ids: Arc<std::sync::Mutex<Vec<u32>>>,
}

#[cfg(target_os = "linux")]
impl Notifier {
    async fn new(ev: mpsc::UnboundedSender<ServiceEvent>) -> Option<Self> {
        use futures::StreamExt;
        let conn = zbus::Connection::session().await.ok()?;
        let proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )
        .await
        .ok()?;
        let ids = Arc::new(std::sync::Mutex::new(Vec::new()));
        if let Ok(mut clicks) = proxy.receive_signal("ActionInvoked").await {
            let ids = ids.clone();
            tokio::spawn(async move {
                while let Some(m) = clicks.next().await {
                    if let Ok((id, action)) = m.body().deserialize::<(u32, String)>()
                        && ids.lock().map(|v| v.contains(&id)).unwrap_or(false)
                    {
                        let key = action.strip_prefix("fix:").map(str::to_owned);
                        let _ = ev.send(ServiceEvent::NotificationClicked(key));
                    }
                }
            });
        }
        Some(Self { proxy, ids })
    }

    async fn send(&self, summary: &str, body: &str, action: Option<(String, String)>) {
        use std::collections::HashMap;
        use zbus::zvariant::Value;
        let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
        hints.insert("desktop-entry", Value::from(crate::paths::APP_ID));
        hints.insert("urgency", Value::from(1u8));
        let open = crate::i18n::t("Ouvrir TuxRGB");
        let fix = action.map(|(key, label)| (format!("fix:{key}"), label));
        let mut actions = vec!["default", open, "open", open];
        if let Some((key, label)) = &fix {
            actions.push(key);
            actions.push(label);
        }
        let r = self
            .proxy
            .call::<_, _, u32>(
                "Notify",
                &(
                    "TuxRGB",
                    0u32,
                    crate::paths::APP_ID,
                    summary,
                    body,
                    actions,
                    hints,
                    -1i32,
                ),
            )
            .await;
        match r {
            Ok(id) => {
                if let Ok(mut v) = self.ids.lock() {
                    v.push(id);
                }
            }
            Err(e) => tracing::info!("desktop notification not shown: {e}"),
        }
    }
}

/// Minimum spacing of tray (D-Bus) updates.
const TRAY_MIN_INTERVAL: Duration = Duration::from_millis(150);

/// Subscription entry point.
pub fn run() -> impl Stream<Item = ServiceEvent> {
    iced::stream::channel(128, async |mut output| {
        let inputs = SharedInputs::default();
        let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
        let engine = engine::spawn(
            EngineConfig {
                effect: EffectKind::RainbowWave,
                params: Arc::default(),
                brightness: 1.0,
                saturation: 1.0,
                fps: 60,
                accent: Rgb::new(61, 174, 233),
            },
            inputs.clone(),
            vec![Box::new(move |f: &Arc<Frame>| {
                frame_tx.send_replace(f.clone());
            })],
        );

        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<ServiceCommand>();
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<ServiceEvent>();
        let handle = ServiceHandle {
            commands: cmd_tx,
            engine: engine.sender(),
            stats: engine.stats.clone(),
        };
        let _ = output.send(ServiceEvent::Ready(handle)).await;
        // To the interface from a task of its own: one that is busy (or
        // stuck, its desktop going away) never holds this loop back – the
        // LEDs are turned off from here.
        tokio::spawn(async move {
            while let Some(ev) = ev_rx.recv().await {
                if output.send(ev).await.is_err() {
                    return;
                }
            }
        });

        // Second launches (single instance).
        if let Some(mut activations) = crate::instance::take_activations() {
            let ev = ev_tx.clone();
            tokio::spawn(async move {
                while let Some(r) = activations.recv().await {
                    let _ = ev.send(ServiceEvent::Activate(r));
                }
            });
        }

        // Shutdown / sleep (logind; Windows: WM_QUERYENDSESSION and
        // WM_POWERBROADCAST), and the end of the session.
        let (power_tx, mut power_rx) = mpsc::unbounded_channel::<PowerEvent>();

        // Logout / reboot / kill: the LEDs go dark, the configuration is
        // saved and the server stopped cleanly instead of dying mid-write.
        #[cfg(unix)]
        {
            let power = power_tx.clone();
            tokio::spawn(async move {
                use tokio::signal::unix::{SignalKind, signal};
                let (Ok(mut term), Ok(mut int), Ok(mut hup)) = (
                    signal(SignalKind::terminate()),
                    signal(SignalKind::interrupt()),
                    signal(SignalKind::hangup()),
                ) else {
                    return;
                };
                #[cfg(target_os = "linux")]
                crate::comeback::heard();
                tokio::select! {
                    _ = term.recv() => tracing::info!("SIGTERM received"),
                    _ = int.recv() => tracing::info!("SIGINT received"),
                    _ = hup.recv() => tracing::info!("SIGHUP received"),
                }
                let _ = power.send(PowerEvent::Terminate);
            });
        }

        // Windows: Ctrl+C / console closed (when started from a terminal).
        #[cfg(windows)]
        {
            let ev = ev_tx.clone();
            tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    tracing::info!("Ctrl+C received");
                    let _ = ev.send(ServiceEvent::Terminate);
                }
            });
        }

        #[cfg(target_os = "linux")]
        {
            // Screens off / on (KWin DPMS, Mutter, inactivity).
            let (screen_tx, mut screen_rx) = mpsc::unbounded_channel::<bool>();
            crate::screen_watch::spawn(screen_tx);
            let power = power_tx.clone();
            tokio::spawn(async move {
                while let Some(off) = screen_rx.recv().await {
                    let _ = power.send(PowerEvent::Screen(off));
                }
            });
        }
        #[cfg(target_os = "linux")]
        {
            tokio::spawn(logind_watch(power_tx));
            tokio::spawn(crate::mount::until_the_end());
        }
        #[cfg(windows)]
        tokio::spawn(windows_power_watch(power_tx));

        // Desktop appearance (accent colour, dark mode, reduced motion).
        {
            let ev = ev_tx.clone();
            let (app_tx, mut app_rx) = mpsc::unbounded_channel();
            tokio::spawn(kde::watch(app_tx));
            tokio::spawn(async move {
                while let Some(a) = app_rx.recv().await {
                    let _ = ev.send(ServiceEvent::Appearance(a));
                }
            });
        }

        // Preview feed, only active while enabled.
        let (preview_tx, preview_rx) = watch::channel(false);
        tokio::spawn(preview_feed(frame_rx.clone(), preview_rx, ev_tx.clone()));

        // Capture manager.
        let (capture_tx, capture_rx) = mpsc::unbounded_channel();
        let disturbed = Arc::new(tokio::sync::Notify::new());
        tokio::spawn(capture_manager(
            inputs.clone(),
            capture_rx,
            ev_tx.clone(),
            disturbed.clone(),
        ));

        // Hardware displays (they read the same sensor samples).
        let displays = {
            let ev = ev_tx.clone();
            match crate::displays::DisplayService::spawn(inputs.clone(), move |states| {
                let _ = ev.send(ServiceEvent::Displays(states));
            }) {
                Ok(d) => Some(Arc::new(d)),
                Err(e) => {
                    tracing::warn!("hardware displays: {e}");
                    None
                }
            }
        };

        // Fan control (Linux: the root service; Windows: the chip itself).
        let fans = {
            let ev = ev_tx.clone();
            match crate::fans::FanService::spawn(inputs.clone(), move |state| {
                let _ = ev.send(ServiceEvent::Fans(state));
            }) {
                Ok(f) => Some(Arc::new(f)),
                Err(e) => {
                    tracing::warn!("fan control: {e}");
                    None
                }
            }
        };

        // Game controllers: their lights, batteries, connections (Linux).
        let controllers = {
            let ev = ev_tx.clone();
            match crate::controllers::ControllerService::spawn(move |list| {
                let _ = ev.send(ServiceEvent::Controllers(list));
            }) {
                Ok(c) => Some(std::sync::Arc::new(c)),
                Err(e) => {
                    if cfg!(target_os = "linux") {
                        tracing::warn!("game controllers: {e}");
                    }
                    None
                }
            }
        };

        let mut bridge: Option<(
            mpsc::UnboundedSender<BridgeCommand>,
            std::thread::JoinHandle<()>,
        )> = None;
        let mut tray: Option<tray::Handle> = None;
        // The icon joins the tray by itself: a desktop bus that does not
        // answer never holds the LEDs back.
        let (tray_ready, mut tray_arrives) = mpsc::unbounded_channel::<tray::Handle>();
        let mut tray_asked = false;
        // Tray menu / tooltip updates are D-Bus signals: while a slider is
        // dragged they are coalesced (latest state wins, flushed when due).
        let mut tray_pending: Option<tray::TrayState> = None;
        let mut tray_due: Option<tokio::time::Instant> = None;
        let mut screens_off = false;
        // The second setup after a resume (see `LATE_REAPPLY`), dropped if
        // the system goes down again before it.
        let mut late_reapply: Option<tokio::task::JoinHandle<()>> = None;
        let mut tray_sent = tokio::time::Instant::now();
        // Connected with the first notification.
        let notifier: Arc<tokio::sync::OnceCell<Option<Notifier>>> = Arc::default();

        loop {
            tokio::select! {
                Some(arrived) = tray_arrives.recv() => {
                    tray = Some(arrived);
                    // What changed meanwhile.
                    if tray_pending.is_some() {
                        tray_due.get_or_insert(tokio::time::Instant::now());
                    }
                }
                _ = async {
                    match tray_due {
                        Some(t) => tokio::time::sleep_until(t).await,
                        None => std::future::pending().await,
                    }
                } => {
                    tray_due = None;
                    if let (Some(t), Some(state)) = (&tray, tray_pending.take()) {
                        t.update(move |tray| tray.state = state).await;
                        tray_sent = tokio::time::Instant::now();
                    }
                }
                Some(p) = power_rx.recv() => match p {
                    PowerEvent::Terminate => {
                        // The LEDs at once: the interface, which does the
                        // rest, may already be gone with its desktop.
                        let _ = engine.sender().try_send(EngineCommand::SetOutputEnabled {
                            on: false,
                            fade: false,
                        });
                        if let Some((btx, _)) = &bridge {
                            let _ = btx.send(BridgeCommand::Blackout(None));
                        }
                        let _ = ev_tx.send(ServiceEvent::Terminate);
                        #[cfg(target_os = "linux")]
                        end_all_the_same();
                    }
                    PowerEvent::Before { kind, done } => {
                        if let Some(late) = late_reapply.take() {
                            late.abort();
                        }
                        // Immediately: no fade, every device, then confirm.
                        let _ = engine.sender().try_send(EngineCommand::SetOutputEnabled {
                            on: false,
                            fade: false,
                        });
                        // The displays at the same time, within the same
                        // budget (never waited for: the system is not held
                        // by them): dark for sleep, like the LEDs (USB often
                        // stays powered), back to their own screens for a
                        // shutdown.
                        if let Some(d) = displays.clone() {
                            std::thread::spawn(move || match kind {
                                PowerKind::Sleep => d.sleep(DISPLAYS_BUDGET),
                                PowerKind::Shutdown => d.release(DISPLAYS_BUDGET),
                            });
                        }
                        match &bridge {
                            Some((btx, _)) => {
                                let notify = Arc::new(tokio::sync::Notify::new());
                                let budget = power_down_budget();
                                let _ = btx.send(BridgeCommand::Blackout(Some(notify.clone())));
                                tokio::spawn(async move {
                                    let _ = tokio::time::timeout(budget, notify.notified())
                                        .await;
                                    let _ = done.send(());
                                });
                            }
                            None => {
                                let _ = done.send(());
                            }
                        }
                        let _ = ev_tx.send(ServiceEvent::PowerDown(kind));
                    }
                    PowerEvent::Resumed => {
                        if let Some((btx, _)) = &bridge {
                            let _ = btx.send(BridgeCommand::Reapply);
                            let again = btx.clone();
                            if let Some(late) = late_reapply.replace(tokio::spawn(async move {
                                tokio::time::sleep(LATE_REAPPLY).await;
                                let _ = again.send(BridgeCommand::SetUpAgain);
                            })) {
                                late.abort();
                            }
                        }
                        if let Some(d) = &displays {
                            d.send(crate::displays::Command::Wake);
                        }
                        disturbed.notify_one();
                        let _ = ev_tx.send(ServiceEvent::Resumed);
                    }
                    PowerEvent::Screen(off) => {
                        // (Their state is also told at the start.)
                        if off != screens_off {
                            screens_off = off;
                            disturbed.notify_one();
                        }
                        let _ = ev_tx.send(ServiceEvent::ScreensOff(off));
                    }
                },
                cmd = cmd_rx.recv() => {
                    let Some(cmd) = cmd else { break };
                    match cmd {
                        ServiceCommand::Start(start) => {
                            let icon = start.tray;
                            if bridge.is_none() {
                                let (btx, brx) = mpsc::unbounded_channel();
                                let (bev_tx, mut bev_rx) = mpsc::unbounded_channel();
                                let task = match tuxrgb_openrgb::bridge::spawn_thread(
                                    start.bridge,
                                    frame_rx.clone(),
                                    brx,
                                    bev_tx,
                                ) {
                                    Ok(t) => t,
                                    Err(e) => {
                                        tracing::error!("cannot start the OpenRGB bridge thread: {e}");
                                        continue;
                                    }
                                };
                                let ev = ev_tx.clone();
                                tokio::spawn(async move {
                                    while let Some(e) = bev_rx.recv().await {
                                        let _ = ev.send(ServiceEvent::Bridge(e));
                                    }
                                });
                                bridge = Some((btx, task));
                            }
                            if !std::mem::replace(&mut tray_asked, true) {
                                let (ev, ready) = (ev_tx.clone(), tray_ready.clone());
                                tokio::spawn(async move {
                                    if let Some(t) = tray::spawn(icon, ev).await {
                                        let _ = ready.send(t);
                                    }
                                });
                            }
                        }
                        ServiceCommand::Bridge(c) => {
                            if let Some((btx, _)) = &bridge {
                                let _ = btx.send(c);
                            }
                        }
                        ServiceCommand::SetPreview(on) => {
                            let _ = preview_tx.send(on);
                            // The soft full-canvas background of the previews.
                            engine.send(EngineCommand::SetBackdrop(on));
                        }
                        ServiceCommand::Tray(state) => {
                            let now = tokio::time::Instant::now();
                            match &tray {
                                Some(t) if now >= tray_sent + TRAY_MIN_INTERVAL
                                    && tray_due.is_none() =>
                                {
                                    t.update(move |tray| tray.state = state).await;
                                    tray_sent = now;
                                }
                                Some(_) => {
                                    tray_pending = Some(state);
                                    tray_due.get_or_insert(tray_sent + TRAY_MIN_INTERVAL);
                                }
                                // Not in the tray yet.
                                None => tray_pending = Some(state),
                            }
                        }
                        ServiceCommand::Capture(req) => {
                            let _ = capture_tx.send(req);
                        }
                        ServiceCommand::Displays(c) => {
                            if let Some(d) = &displays {
                                d.send(c);
                            }
                        }
                        ServiceCommand::Fans(c) => {
                            if let Some(f) = &fans {
                                f.send(c);
                            }
                        }
                        ServiceCommand::Controllers(c) => {
                            if let Some(pads) = &controllers {
                                pads.send(c);
                            }
                        }
                        ServiceCommand::Notify { summary, body, action } => {
                            // Never hold the service loop on the notification
                            // daemon (D-Bus activation can take seconds).
                            let (notifier, ev) = (notifier.clone(), ev_tx.clone());
                            tokio::spawn(async move {
                                let _ = tokio::time::timeout(Duration::from_secs(10), async {
                                    if let Some(n) =
                                        notifier.get_or_init(|| Notifier::new(ev)).await
                                    {
                                        n.send(&summary, &body, action).await;
                                    }
                                })
                                .await;
                            });
                        }
                        ServiceCommand::Shutdown { turn_off } => {
                            let _ = capture_tx.send(CaptureRequest::default());
                            // The LEDs first, the rest at the same time.
                            let bridge = bridge.take().map(|(btx, task)| {
                                let _ = btx.send(BridgeCommand::Shutdown { turn_off });
                                tokio::task::spawn_blocking(move || task.join())
                            });
                            let displays = displays.clone().map(|d| {
                                tokio::task::spawn_blocking(move || d.release(DISPLAYS_BUDGET))
                            });
                            // Wired controllers TuxRGB drives: back to xpad.
                            let controllers = controllers.clone().map(|c| {
                                tokio::task::spawn_blocking(move || c.release(DISPLAYS_BUDGET))
                            });
                            // Windows: the fans back to the motherboard.
                            let fans = fans.clone().map(|f| {
                                tokio::task::spawn_blocking(move || f.release(DISPLAYS_BUDGET))
                            });
                            if let Some(t) = displays {
                                let _ = t.await;
                            }
                            if let Some(t) = controllers {
                                let _ = t.await;
                            }
                            if let Some(t) = fans {
                                let _ = t.await;
                            }
                            if let Some(t) = bridge {
                                let _ = tokio::time::timeout(Duration::from_secs(5), t).await;
                            }
                            if let Some(t) = tray.take() {
                                let gone = t.shutdown();
                                let _ = tokio::time::timeout(Duration::from_secs(1), gone).await;
                            }
                            let _ = ev_tx.send(ServiceEvent::Stopped);
                        }
                    }
                }
            }
        }
        drop(engine);
    })
}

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

/// Time between two preview frames.
fn preview_period() -> Duration {
    if WINDOW_FOCUSED.load(Ordering::Relaxed) {
        PREVIEW_PERIOD
    } else {
        UNFOCUSED_PERIOD
    }
}

fn clock_ms() -> u64 {
    static ORIGIN: OnceLock<std::time::Instant> = OnceLock::new();
    ORIGIN
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
        + 1
}

/// Called for every redraw of the window. A minimised window, one on
/// another virtual desktop or hidden by the compositor is not redrawn
/// (Wayland sends it no frame callbacks): the preview feed notices and
/// slows down, so nothing is built for a picture nobody sees.
pub fn note_redraw() {
    LAST_REDRAW_MS.store(clock_ms(), Ordering::Relaxed);
}

/// Preview rate while the window is drawn (≤ 30 Hz) and while it is not:
/// a few frames per second keep it current and notice it coming back.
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

async fn preview_feed(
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
                    let dark = crate::ui::backdrop::preview_dark();
                    let backdrop = f.backdrop.as_deref().map(|b| {
                        (dark, crate::ui::backdrop::soften(b, crate::ui::backdrop::strength(dark)))
                    });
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
                        tokio::time::sleep(preview_period()).await;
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

/// A capture that is wanted must run: how often a running one is looked at
/// (it can end by itself: sound server restarted, sharing stopped).
const CAPTURE_CHECK: Duration = Duration::from_secs(1);
/// After a resume, the screens and the sound come back first.
const CAPTURE_AFTER_RESUME: Duration = Duration::from_secs(3);

/// Whether the screen may be shared (again). Once refused in the desktop's
/// picker, or stopped from the desktop, only choosing the effect again asks
/// for it anew: every page shown sends a request, and the picker came back
/// each time (up to 4.7.0). A sleep, or screens that go off (some are then
/// unplugged as far as the desktop knows), can end a sharing too: that one
/// comes back by itself.
#[derive(Debug, Default)]
struct Sharing {
    refused: bool,
    stopped_at: Option<tokio::time::Instant>,
    disturbed_at: Option<tokio::time::Instant>,
}

impl Sharing {
    /// A sharing that ends this close to a sleep or to screens going off or
    /// on was not stopped by the user (the time asleep does not count).
    const CLOSE: Duration = Duration::from_secs(15);

    fn allowed(&self) -> bool {
        !self.refused
    }

    /// The effect was chosen (again).
    fn chosen(&mut self) {
        self.refused = false;
        self.stopped_at = None;
    }

    /// The user closed the picker.
    fn refused(&mut self) {
        self.refused = true;
        self.stopped_at = None;
    }

    /// The desktop ended the sharing. `true`: to be started again.
    fn ended(&mut self, now: tokio::time::Instant) -> bool {
        let disturbed = self
            .disturbed_at
            .is_some_and(|t| now.saturating_duration_since(t) < Self::CLOSE);
        if !disturbed {
            self.refused = true;
            self.stopped_at = Some(now);
        }
        disturbed
    }

    /// The system wakes up, or the screens go off or on.
    fn disturbed(&mut self, now: tokio::time::Instant) {
        self.disturbed_at = Some(now);
        if self
            .stopped_at
            .take()
            .is_some_and(|t| now.saturating_duration_since(t) < Self::CLOSE)
        {
            self.refused = false;
        }
    }
}

/// When a capture that ended by itself, or could not start, is tried again:
/// after 2 seconds, then less and less often.
#[derive(Debug, Default)]
struct Retry {
    tries: u32,
    at: Option<tokio::time::Instant>,
    running_since: Option<tokio::time::Instant>,
}

impl Retry {
    const LONGEST: Duration = Duration::from_secs(60);

    fn running(&mut self) {
        self.at = None;
        self.running_since = Some(tokio::time::Instant::now());
    }

    fn again(&mut self) {
        // It worked for a good while: a new trouble, not the same one.
        if self
            .running_since
            .take()
            .is_some_and(|t| t.elapsed() > Self::LONGEST)
        {
            self.tries = 0;
        }
        let wait = Duration::from_secs(2 << self.tries.min(5)).min(Self::LONGEST);
        self.tries += 1;
        self.at = Some(tokio::time::Instant::now() + wait);
    }

    fn due(&self) -> bool {
        self.at.is_some_and(|t| t <= tokio::time::Instant::now())
    }
}

async fn capture_manager(
    inputs: SharedInputs,
    mut rx: mpsc::UnboundedReceiver<CaptureRequest>,
    ev: mpsc::UnboundedSender<ServiceEvent>,
    disturbed: Arc<tokio::sync::Notify>,
) {
    type ScreenStart = Result<(ScreenCapture, Option<String>), CaptureError>;
    let mut audio: Option<AudioCapture> = None;
    let mut screen: Option<ScreenCapture> = None;
    let mut last = CaptureRequest::default();
    let mut audio_retry = Retry::default();
    let mut screen_retry = Retry::default();
    let mut sharing = Sharing::default();
    // Newest permission to share the screen: never the picker by surprise.
    let mut newest_token: Option<String> = None;
    // The portal may be showing its picker: the start runs on its own so
    // audio, sensors and shaders keep following the requests meanwhile.
    let mut screen_starting: Option<tokio::task::JoinHandle<ScreenStart>> = None;
    let mut want_screen = false;
    let mut hardware: Option<(HardwareMonitor, Duration)> = None;
    let mut shader: Option<(ShaderRenderer, ShaderSettings)> = None;
    let mut media: Option<crate::media::MediaWatch> = None;
    loop {
        let next_try = audio_retry.at.into_iter().chain(screen_retry.at).min();
        let (req, asked) = tokio::select! {
            req = rx.recv() => match req {
                Some(mut req) => {
                    // Only the latest request matters (effects switched
                    // quickly): no start / stop of what is already obsolete.
                    while let Ok(newer) = rx.try_recv() {
                        let chosen = req.chosen;
                        req = newer;
                        req.chosen |= chosen;
                    }
                    if req.screen_effect && (req.chosen || !last.screen_effect) {
                        sharing.chosen();
                    }
                    if req.screencast_token.is_some() {
                        newest_token = req.screencast_token.clone();
                    }
                    (req, true)
                }
                None => break,
            },
            () = tokio::time::sleep(CAPTURE_CHECK), if audio.is_some() || screen.is_some() => {
                if audio.as_ref().is_some_and(AudioCapture::ended)
                    && let Some(a) = audio.take()
                {
                    tracing::warn!("audio capture lost: started again shortly");
                    let _ = tokio::task::spawn_blocking(move || drop(a)).await;
                    inputs.set_audio(None);
                    audio_retry.again();
                    let _ = ev.send(ServiceEvent::Audio(CaptureStatus::Starting));
                }
                if let Some(server_gone) = screen.as_ref().and_then(ScreenCapture::ended)
                    && let Some(s) = screen.take()
                {
                    tracing::warn!(server_gone, "screen capture lost");
                    s.stop().await;
                    inputs.set_screen(None);
                    let silent = newest_token.is_some() || cfg!(windows);
                    let back = server_gone || sharing.ended(tokio::time::Instant::now());
                    let status = if back && silent {
                        screen_retry.again();
                        CaptureStatus::Starting
                    } else {
                        // From the desktop (« stop sharing »): respected.
                        CaptureStatus::Failed(
                            crate::i18n::t("le partage de l'écran s'est arrêté").to_owned(),
                        )
                    };
                    let _ = ev.send(ServiceEvent::Screen(status));
                }
                continue;
            }
            () = async {
                match next_try {
                    Some(t) => tokio::time::sleep_until(t).await,
                    None => std::future::pending().await,
                }
            } => {
                let mut req = last.clone();
                req.screencast_token = newest_token.clone();
                (req, false)
            }
            () = disturbed.notified() => {
                // A sleep can take the screens away, and the sharing with
                // them: whatever is wanted runs again.
                let now = tokio::time::Instant::now();
                let at = now + CAPTURE_AFTER_RESUME;
                sharing.disturbed(now);
                if last.audio && audio.is_none() {
                    audio_retry.at = Some(at);
                }
                if last.screen
                    && screen.is_none()
                    && screen_starting.is_none()
                    && sharing.allowed()
                    && (newest_token.is_some() || cfg!(windows))
                {
                    screen_retry.at = Some(at);
                }
                continue;
            }
            started = async {
                match screen_starting.as_mut() {
                    Some(task) => task.await,
                    None => std::future::pending().await,
                }
            } => {
                screen_starting = None;
                match started {
                    Ok(Ok((s, new_token))) => {
                        if new_token.is_some() {
                            newest_token = new_token.clone();
                        }
                        let _ = ev.send(ServiceEvent::ScreencastToken(new_token));
                        if want_screen {
                            screen_retry.running();
                            screen = Some(s);
                            let _ = ev.send(ServiceEvent::Screen(CaptureStatus::Running));
                        } else {
                            // No longer wanted while the picker was open.
                            s.stop().await;
                            inputs.set_screen(None);
                            let _ = ev.send(ServiceEvent::Screen(CaptureStatus::Off));
                        }
                    }
                    Ok(Err(CaptureError::Cancelled)) => {
                        screen_retry = Retry::default();
                        sharing.refused();
                        let _ = ev.send(ServiceEvent::Screen(CaptureStatus::Cancelled));
                    }
                    Ok(Err(e)) => {
                        // Started again after a loss (the desktop's portal
                        // comes back after PipeWire): a few more tries.
                        if want_screen && (1..6).contains(&screen_retry.tries) {
                            tracing::info!("screen capture: {e}");
                            screen_retry.again();
                        } else {
                            tracing::warn!("screen capture unavailable: {e}");
                            screen_retry = Retry::default();
                            let _ =
                                ev.send(ServiceEvent::Screen(CaptureStatus::Failed(e.to_string())));
                        }
                    }
                    Err(e) => {
                        screen_retry = Retry::default();
                        let _ = ev.send(ServiceEvent::Screen(CaptureStatus::Failed(e.to_string())));
                    }
                }
                continue;
            }
        };
        last = req.clone();
        let (want_audio, token) = (req.audio, req.screencast_token);
        want_screen = req.screen;
        if !want_audio {
            audio_retry = Retry::default();
        }
        if !want_screen {
            screen_retry = Retry::default();
        }
        // Sensors (cheap, no permission); restarted when a display wants
        // them read more or less often.
        let period = req
            .hardware_period
            .unwrap_or(tuxrgb_capture::hardware::PERIOD)
            .max(tuxrgb_capture::hardware::MIN_PERIOD);
        let restart = hardware.as_ref().is_some_and(|(_, p)| *p != period);
        if (!req.hardware || restart)
            && let Some((h, _)) = hardware.take()
        {
            let _ = tokio::task::spawn_blocking(move || drop(h)).await;
        }
        if req.hardware && hardware.is_none() {
            match HardwareMonitor::start(inputs.clone(), period) {
                Ok(h) => hardware = Some((h, period)),
                Err(e) => tracing::warn!("hardware sensors: {e}"),
            }
        }
        // GLSL shader on the GPU.
        match (req.shader, shader.take()) {
            (Some(want), None) => {
                let _ = ev.send(ServiceEvent::Shader(CaptureStatus::Starting));
                let i = inputs.clone();
                let settings = want.clone();
                match tokio::task::spawn_blocking(move || ShaderRenderer::start(i, settings)).await
                {
                    Ok(Ok(r)) => {
                        shader = Some((r, want));
                        let _ = ev.send(ServiceEvent::Shader(CaptureStatus::Running));
                    }
                    Ok(Err(e)) => {
                        let _ = ev.send(ServiceEvent::Shader(CaptureStatus::Failed(e.to_string())));
                    }
                    Err(e) => {
                        let _ = ev.send(ServiceEvent::Shader(CaptureStatus::Failed(e.to_string())));
                    }
                }
            }
            (Some(want), Some((r, current))) => {
                if want != current {
                    match r.update(want.clone()) {
                        Ok(()) => {
                            let _ = ev.send(ServiceEvent::Shader(CaptureStatus::Running));
                            shader = Some((r, want));
                        }
                        Err(e) => {
                            let _ = ev.send(ServiceEvent::Shader(CaptureStatus::Failed(e)));
                            shader = Some((r, current));
                        }
                    }
                } else {
                    shader = Some((r, current));
                }
            }
            (None, Some((r, _))) => {
                let _ = tokio::task::spawn_blocking(move || drop(r)).await;
                let _ = ev.send(ServiceEvent::Shader(CaptureStatus::Off));
            }
            (None, None) => {}
        }
        // Players and their covers.
        match (req.media, media.take()) {
            (true, None) => {
                let ev = ev.clone();
                media = Some(crate::media::MediaWatch::start(
                    inputs.clone(),
                    req.media_online,
                    std::sync::Arc::new(move |now| {
                        let _ = ev.send(ServiceEvent::Media(now));
                    }),
                ));
            }
            (true, Some(m)) => {
                if m.online() != req.media_online {
                    m.set_online(req.media_online);
                }
                media = Some(m);
            }
            (false, Some(m)) => m.stop(),
            (false, None) => {}
        }
        // Audio.
        match (want_audio, audio.is_some()) {
            (true, false) if asked || audio_retry.due() => {
                if asked {
                    let _ = ev.send(ServiceEvent::Audio(CaptureStatus::Starting));
                }
                let i = inputs.clone();
                match tokio::task::spawn_blocking(move || AudioCapture::start(i)).await {
                    Ok(Ok(a)) => {
                        audio = Some(a);
                        audio_retry.running();
                        let _ = ev.send(ServiceEvent::Audio(CaptureStatus::Running));
                    }
                    Ok(Err(e)) => {
                        // Said the first time only: it is tried again until
                        // the sound server is there (a session that starts,
                        // a restart), unless this system has none.
                        let first = asked || audio_retry.tries <= 1;
                        if matches!(e, CaptureError::NoPipeWire) {
                            audio_retry = Retry::default();
                        } else {
                            audio_retry.again();
                        }
                        if first {
                            tracing::warn!("audio capture unavailable: {e}");
                            let _ =
                                ev.send(ServiceEvent::Audio(CaptureStatus::Failed(e.to_string())));
                        }
                    }
                    Err(e) => {
                        let _ = ev.send(ServiceEvent::Audio(CaptureStatus::Failed(e.to_string())));
                    }
                }
            }
            (false, true) => {
                if let Some(a) = audio.take() {
                    let _ = tokio::task::spawn_blocking(move || drop(a)).await;
                }
                inputs.set_audio(None);
                let _ = ev.send(ServiceEvent::Audio(CaptureStatus::Off));
            }
            _ => {}
        }
        // Screen.
        match (want_screen, screen.is_some() || screen_starting.is_some()) {
            (true, false) if (asked && sharing.allowed()) || screen_retry.due() => {
                screen_retry.at = None;
                let _ = ev.send(ServiceEvent::Screen(CaptureStatus::Starting));
                let i = inputs.clone();
                screen_starting = Some(tokio::spawn(ScreenCapture::start(i, token)));
            }
            (false, true) => {
                if let Some(s) = screen.take() {
                    s.stop().await;
                    inputs.set_screen(None);
                    let _ = ev.send(ServiceEvent::Screen(CaptureStatus::Off));
                }
                // A start still waiting for the picker is stopped as soon as
                // it completes (see above).
            }
            _ => {}
        }
    }
    if let Some(task) = screen_starting.take() {
        task.abort();
    }
    if let Some(m) = media.take() {
        m.stop();
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;

    #[test]
    fn a_refused_sharing_waits_for_the_effect_to_be_chosen_again() {
        let start = tokio::time::Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut s = Sharing::default();
        assert!(s.allowed());
        // Refused in the picker: other pages, a sleep, nothing asks again.
        s.refused();
        s.disturbed(at(1));
        assert!(!s.allowed());
        s.chosen();
        assert!(s.allowed());
        // Stopped from the desktop, long after a wake-up.
        assert!(!s.ended(at(100)));
        assert!(!s.allowed());
        // A sleep an hour later changes nothing.
        s.disturbed(at(3700));
        assert!(!s.allowed());
        s.chosen();
        // Ended just after the wake-up: not by the user.
        s.disturbed(at(4000));
        assert!(s.ended(at(4005)));
        assert!(s.allowed());
        // Ended while falling asleep (this clock stops then): neither.
        assert!(!s.ended(at(5000)));
        assert!(!s.allowed());
        s.disturbed(at(5004));
        assert!(s.allowed());
    }

    #[test]
    fn a_lost_capture_is_tried_again_less_and_less_often() {
        use tokio::time::Instant;
        let wait = |r: &Retry| {
            r.at.expect("planned")
                .duration_since(Instant::now())
                .as_secs_f32()
                .round() as u64
        };
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s));
        let mut r = Retry::default();
        assert!(!r.due(), "nothing planned");
        let waits: Vec<u64> = (0..8)
            .map(|_| {
                r.again();
                wait(&r)
            })
            .collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60]);
        assert!(!r.due());
        r.at = Some(Instant::now());
        assert!(r.due());
        r.running();
        assert!(!r.due());
        // It ran for a moment only: the same trouble goes on.
        if let Some(t) = ago(5) {
            r.running_since = Some(t);
            r.again();
            assert_eq!(wait(&r), 60);
        }
        // For a good while: a new one.
        if let Some(t) = ago(300) {
            r.running_since = Some(t);
            r.again();
            assert_eq!(wait(&r), 2);
        }
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};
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
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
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

    /// The inhibitor is held until TuxRGB confirmed the LEDs are off, then
    /// released so the shutdown continues.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_waits_for_the_blackout_then_releases_logind() {
        let _serial = DBUS_TESTS.lock().await;
        let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
        else {
            eprintln!("no dbus-daemon: skipped");
            return;
        };
        let mut addr = String::new();
        {
            let out = daemon.stdout.as_mut().unwrap();
            let mut byte = [0u8; 1];
            while out.read(&mut byte).unwrap_or(0) == 1 && byte[0] != b'\n' {
                addr.push(byte[0] as char);
            }
        }
        // SAFETY: only this test reads the system bus address.
        unsafe { std::env::set_var("DBUS_SYSTEM_BUS_ADDRESS", &addr) };

        let read_end = Arc::new(std::sync::Mutex::new(None));
        let inhibited = Arc::new(AtomicBool::new(false));
        let server = zbus::connection::Builder::address(addr.as_str())
            .unwrap()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at(
                "/org/freedesktop/login1",
                MockLogind {
                    read_end: read_end.clone(),
                    inhibited: inhibited.clone(),
                },
            )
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

        // Still inhibited while the LEDs are being turned off…
        let fd = read_end.lock().unwrap().take().unwrap();
        let mut pipe = std::fs::File::from(fd);
        let reader = tokio::task::spawn_blocking(move || {
            let mut b = [0u8; 1];
            let t = std::time::Instant::now();
            let n = pipe.read(&mut b).unwrap_or(0);
            (n, t.elapsed())
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!reader.is_finished(), "inhibitor released too early");
        // … and released right after the confirmation.
        let _ = done.send(());
        let (n, waited) = tokio::time::timeout(Duration::from_secs(2), reader)
            .await
            .expect("inhibitor released")
            .unwrap();
        assert_eq!(n, 0, "EOF expected on the inhibitor pipe");
        assert!(waited >= Duration::from_millis(250));
        let _ = daemon.kill();
    }

    /// A blackout that never confirms (stuck device, stuck server) still
    /// lets the shutdown go on within the strict budget.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_is_never_held_longer_than_the_budget() {
        let _serial = DBUS_TESTS.lock().await;
        let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
        else {
            eprintln!("no dbus-daemon: skipped");
            return;
        };
        let mut addr = String::new();
        {
            let out = daemon.stdout.as_mut().unwrap();
            let mut byte = [0u8; 1];
            while out.read(&mut byte).unwrap_or(0) == 1 && byte[0] != b'\n' {
                addr.push(byte[0] as char);
            }
        }
        // SAFETY: only this test reads the system bus address.
        unsafe { std::env::set_var("DBUS_SYSTEM_BUS_ADDRESS", &addr) };

        let read_end = Arc::new(std::sync::Mutex::new(None));
        let inhibited = Arc::new(AtomicBool::new(false));
        let server = zbus::connection::Builder::address(addr.as_str())
            .unwrap()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at(
                "/org/freedesktop/login1",
                MockLogind {
                    read_end: read_end.clone(),
                    inhibited: inhibited.clone(),
                },
            )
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

        let fd = read_end.lock().unwrap().take().unwrap();
        let mut pipe = std::fs::File::from(fd);
        let started = std::time::Instant::now();
        let reader = tokio::task::spawn_blocking(move || {
            let mut b = [0u8; 1];
            pipe.read(&mut b).unwrap_or(0)
        });
        let n = tokio::time::timeout(Duration::from_secs(3), reader)
            .await
            .expect("inhibitor released")
            .unwrap();
        let held = started.elapsed();
        assert_eq!(n, 0, "EOF expected on the inhibitor pipe");
        assert!(
            held <= POWER_DOWN_BUDGET + Duration::from_millis(200),
            "shutdown held back for {held:?}"
        );
        drop(done);
        let _ = daemon.kill();
    }
}
