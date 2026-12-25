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

mod captures;
mod notify;
mod power;
mod preview;

pub use power::{PowerKind, power_down_budget};
pub use preview::{note_redraw, note_work, set_window_focused};

use crate::controllers::ControllerService;
use crate::displays::DisplayService;
use crate::fans::FanService;
use crate::theme::appearance::SystemAppearance;
use crate::theme::kde;
use crate::tray::{self, TrayAction, TrayState};
use iced::futures::{SinkExt, Stream};
use notify::Notifier;
use power::PowerEvent;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, OnceCell, mpsc, watch};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::Instant;
use tuxrgb_capture::shader::ShaderSettings;
use tuxrgb_core::engine::{
    self, EngineCommand, EngineConfig, EngineHandle, EngineSender, EngineStats, Frame,
};
use tuxrgb_core::{EffectKind, Rgb, SharedInputs};
use tuxrgb_openrgb::{BridgeCommand, BridgeConfig, BridgeEvent};

#[derive(Clone)]
pub struct ServiceHandle {
    commands: mpsc::UnboundedSender<ServiceCommand>,
    engine: EngineSender,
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
        self.engine.send(cmd);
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
/// built from it (off the interface thread) for the given sheet.
#[derive(Clone, Debug)]
pub struct PreviewFrame {
    pub frame: Arc<Frame>,
    pub backdrop: Option<(crate::ui::backdrop::Sheet, iced::widget::image::Handle)>,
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

/// Asks a service's thread for something that takes a moment (`command`,
/// built around the reply), and waits for it: `false` if it was not done
/// within `budget`. A device that hangs never delays a shutdown.
pub fn ask<C>(
    service: &crossbeam_channel::Sender<C>,
    budget: Duration,
    command: impl FnOnce(crossbeam_channel::Sender<()>) -> C,
) -> bool {
    let deadline = std::time::Instant::now() + budget;
    let (done, wait) = crossbeam_channel::bounded(1);
    service.send_deadline(command(done), deadline).is_ok() && wait.recv_deadline(deadline).is_ok()
}

/// Waits until `at`; for ever without one.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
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

/// Minimum spacing of tray (D-Bus) updates.
const TRAY_MIN_INTERVAL: Duration = Duration::from_millis(150);

/// Subscription entry point.
pub fn run() -> impl Stream<Item = ServiceEvent> {
    iced::stream::channel(128, async |mut output| {
        let inputs = SharedInputs::default();
        let (frame_tx, frames) = watch::channel(Arc::new(Frame::default()));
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
        let (command_tx, commands) = mpsc::unbounded_channel();
        let handle = ServiceHandle {
            commands: command_tx,
            engine: engine.sender(),
            stats: engine.stats.clone(),
        };
        let _ = output.send(ServiceEvent::Ready(handle)).await;
        // To the interface from a task of its own: one that is busy (or
        // stuck, its desktop going away) never holds these services back –
        // the LEDs are turned off from here.
        let (ev, mut events) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                if output.send(event).await.is_err() {
                    return;
                }
            }
        });
        Services::start(engine, inputs, frames, ev)
            .live(commands)
            .await;
    })
}

/// Hands what a watcher says over to the interface.
fn forward<T: Send + 'static>(
    mut from: mpsc::UnboundedReceiver<T>,
    ev: &mpsc::UnboundedSender<ServiceEvent>,
    event: fn(T) -> ServiceEvent,
) {
    let ev = ev.clone();
    tokio::spawn(async move {
        while let Some(said) = from.recv().await {
            let _ = ev.send(event(said));
        }
    });
}

/// A part that could not start, or that this system does not have: the rest
/// goes on without it.
fn started<T>(what: &str, service: std::io::Result<T>) -> Option<Arc<T>> {
    match service {
        Ok(service) => Some(Arc::new(service)),
        Err(e) => {
            if e.kind() != std::io::ErrorKind::Unsupported {
                tracing::warn!("{what}: {e}");
            }
            None
        }
    }
}

/// The OpenRGB bridge: where it takes its orders, and its thread.
type Bridge = (
    mpsc::UnboundedSender<BridgeCommand>,
    std::thread::JoinHandle<()>,
);

struct Services {
    ev: mpsc::UnboundedSender<ServiceEvent>,
    engine: EngineHandle,
    frames: watch::Receiver<Arc<Frame>>,
    bridge: Option<Bridge>,
    tray: Tray,
    /// The preview feed, on while a window is open.
    preview: watch::Sender<bool>,
    captures: mpsc::UnboundedSender<CaptureRequest>,
    /// The captures may have to start again (see `Captures::run`).
    disturbed: Arc<Notify>,
    displays: Option<Arc<DisplayService>>,
    fans: Option<Arc<FanService>>,
    controllers: Option<Arc<ControllerService>>,
    power: mpsc::UnboundedReceiver<PowerEvent>,
    screens_off: bool,
    /// The second setup after a resume (see [`LATE_REAPPLY`]), dropped if the
    /// system goes down again before it.
    late_reapply: Option<JoinHandle<()>>,
    /// Connected with the first notification.
    notifier: Arc<OnceCell<Option<Notifier>>>,
}

impl Services {
    fn start(
        engine: EngineHandle,
        inputs: SharedInputs,
        frames: watch::Receiver<Arc<Frame>>,
        ev: mpsc::UnboundedSender<ServiceEvent>,
    ) -> Self {
        // Second launches (single instance).
        if let Some(activations) = crate::instance::take_activations() {
            forward(activations, &ev, ServiceEvent::Activate);
        }
        // Shutdown, sleep, end of the session, screens off.
        let (power_tx, power) = mpsc::unbounded_channel();
        power::watch(power_tx, ev.clone());
        // Desktop appearance (accent colour, dark mode, reduced motion).
        let (appearance, changes) = mpsc::unbounded_channel();
        tokio::spawn(kde::watch(appearance));
        forward(changes, &ev, ServiceEvent::Appearance);
        let (preview, wanted) = watch::channel(false);
        tokio::spawn(preview::feed(frames.clone(), wanted, ev.clone()));
        let (captures, requests) = mpsc::unbounded_channel();
        let disturbed = Arc::new(Notify::new());
        let manager = captures::Captures::new(inputs.clone(), ev.clone());
        tokio::spawn(manager.run(requests, disturbed.clone()));
        // Hardware displays (they read the same sensor samples).
        let told = ev.clone();
        let displays = DisplayService::spawn(inputs.clone(), move |states| {
            let _ = told.send(ServiceEvent::Displays(states));
        });
        // Fan control (Linux: the root service; Windows: the chip itself).
        let told = ev.clone();
        let fans = FanService::spawn(inputs, move |state| {
            let _ = told.send(ServiceEvent::Fans(state));
        });
        // Game controllers: their lights, batteries, connections (Linux).
        let told = ev.clone();
        let controllers = ControllerService::spawn(move |list| {
            let _ = told.send(ServiceEvent::Controllers(list));
        });
        Self {
            engine,
            frames,
            bridge: None,
            tray: Tray::new(),
            preview,
            captures,
            disturbed,
            displays: started("hardware displays", displays),
            fans: started("fan control", fans),
            controllers: started("game controllers", controllers),
            power,
            screens_off: false,
            late_reapply: None,
            notifier: Arc::default(),
            ev,
        }
    }

    async fn live(mut self, mut commands: mpsc::UnboundedReceiver<ServiceCommand>) {
        loop {
            tokio::select! {
                Some(icon) = self.tray.arrives.recv() => self.tray.arrived(icon),
                () = until(self.tray.due) => self.tray.flush().await,
                Some(event) = self.power.recv() => self.on_power(event),
                command = commands.recv() => match command {
                    Some(command) => self.on_command(command).await,
                    None => break,
                },
            }
        }
    }

    fn say(&self, event: ServiceEvent) {
        let _ = self.ev.send(event);
    }

    fn to_bridge(&self, command: BridgeCommand) {
        if let Some((bridge, _)) = &self.bridge {
            let _ = bridge.send(command);
        }
    }

    /// The effects at once, without a fade.
    fn dark(&self) {
        self.engine.send(EngineCommand::SetOutputEnabled {
            on: false,
            fade: false,
        });
    }

    fn on_power(&mut self, event: PowerEvent) {
        match event {
            PowerEvent::Terminate => {
                // The LEDs at once: the interface, which does the rest, may
                // already be gone with its desktop.
                self.dark();
                self.to_bridge(BridgeCommand::Blackout(None));
                self.say(ServiceEvent::Terminate);
                #[cfg(target_os = "linux")]
                power::end_all_the_same();
            }
            PowerEvent::Before { kind, done } => {
                if let Some(late) = self.late_reapply.take() {
                    late.abort();
                }
                // Immediately: every device, then confirm.
                self.dark();
                // The displays at the same time, within the same budget
                // (never waited for: the system is not held by them): dark
                // for sleep, like the LEDs (USB often stays powered), back to
                // their own screens for a shutdown.
                if let Some(d) = self.displays.clone() {
                    std::thread::spawn(move || match kind {
                        PowerKind::Sleep => d.sleep(DISPLAYS_BUDGET),
                        PowerKind::Shutdown => d.release(DISPLAYS_BUDGET),
                    });
                }
                if self.bridge.is_some() {
                    let dark = Arc::new(Notify::new());
                    let budget = power_down_budget();
                    self.to_bridge(BridgeCommand::Blackout(Some(dark.clone())));
                    tokio::spawn(async move {
                        let _ = tokio::time::timeout(budget, dark.notified()).await;
                        let _ = done.send(());
                    });
                } else {
                    let _ = done.send(());
                }
                self.say(ServiceEvent::PowerDown(kind));
            }
            PowerEvent::Resumed => {
                if let Some((bridge, _)) = &self.bridge {
                    let _ = bridge.send(BridgeCommand::Reapply);
                    let bridge = bridge.clone();
                    let late = tokio::spawn(async move {
                        tokio::time::sleep(LATE_REAPPLY).await;
                        let _ = bridge.send(BridgeCommand::SetUpAgain);
                    });
                    if let Some(before) = self.late_reapply.replace(late) {
                        before.abort();
                    }
                }
                if let Some(d) = &self.displays {
                    d.send(crate::displays::Command::Wake);
                }
                self.disturbed.notify_one();
                self.say(ServiceEvent::Resumed);
            }
            PowerEvent::Screen(off) => {
                // (Their state is also told at the start.)
                if std::mem::replace(&mut self.screens_off, off) != off {
                    self.disturbed.notify_one();
                }
                self.say(ServiceEvent::ScreensOff(off));
            }
        }
    }

    async fn on_command(&mut self, command: ServiceCommand) {
        match command {
            ServiceCommand::Start(start) => {
                if self.bridge.is_none() {
                    self.start_bridge(start.bridge);
                }
                self.tray.ask(start.tray, &self.ev);
            }
            ServiceCommand::Bridge(c) => self.to_bridge(c),
            ServiceCommand::SetPreview(on) => {
                let _ = self.preview.send(on);
                // The soft full-canvas background of the previews.
                self.engine.send(EngineCommand::SetBackdrop(on));
            }
            ServiceCommand::Tray(state) => self.tray.show(state).await,
            ServiceCommand::Capture(request) => {
                let _ = self.captures.send(request);
            }
            ServiceCommand::Displays(c) => {
                if let Some(d) = &self.displays {
                    d.send(c);
                }
            }
            ServiceCommand::Fans(c) => {
                if let Some(f) = &self.fans {
                    f.send(c);
                }
            }
            ServiceCommand::Controllers(c) => {
                if let Some(pads) = &self.controllers {
                    pads.send(c);
                }
            }
            ServiceCommand::Notify {
                summary,
                body,
                action,
            } => {
                // Never hold the services on the notification daemon (D-Bus
                // activation can take seconds).
                let (notifier, ev) = (self.notifier.clone(), self.ev.clone());
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(10), async {
                        if let Some(n) = notifier.get_or_init(|| Notifier::new(ev)).await {
                            n.send(&summary, &body, action).await;
                        }
                    })
                    .await;
                });
            }
            ServiceCommand::Shutdown { turn_off } => self.shut_down(turn_off).await,
        }
    }

    fn start_bridge(&mut self, config: BridgeConfig) {
        let (commands, orders) = mpsc::unbounded_channel();
        let (says, said) = mpsc::unbounded_channel();
        let frames = self.frames.clone();
        match tuxrgb_openrgb::bridge::spawn_thread(config, frames, orders, says) {
            Ok(thread) => {
                forward(said, &self.ev, ServiceEvent::Bridge);
                self.bridge = Some((commands, thread));
            }
            Err(e) => tracing::error!("cannot start the OpenRGB bridge thread: {e}"),
        }
    }

    /// The LEDs first, the rest at the same time.
    async fn shut_down(&mut self, turn_off: bool) {
        let _ = self.captures.send(CaptureRequest::default());
        self.to_bridge(BridgeCommand::Shutdown { turn_off });
        let bridge = self
            .bridge
            .take()
            .map(|(_, thread)| spawn_blocking(move || thread.join()));
        let mut released = tokio::task::JoinSet::new();
        if let Some(d) = self.displays.clone() {
            released.spawn_blocking(move || d.release(DISPLAYS_BUDGET));
        }
        // Wired controllers TuxRGB drives: back to xpad.
        if let Some(c) = self.controllers.clone() {
            released.spawn_blocking(move || c.release(DISPLAYS_BUDGET));
        }
        // Windows: the fans back to the motherboard.
        if let Some(f) = self.fans.clone() {
            released.spawn_blocking(move || f.release(DISPLAYS_BUDGET));
        }
        while released.join_next().await.is_some() {}
        if let Some(thread) = bridge {
            let _ = tokio::time::timeout(Duration::from_secs(5), thread).await;
        }
        self.tray.leave().await;
        self.say(ServiceEvent::Stopped);
    }
}

/// The icon in the notification area. It joins the tray by itself: a desktop
/// bus that does not answer never holds the LEDs back.
///
/// Its updates (menu, tooltip) are D-Bus signals: while a slider is dragged
/// they are gathered, the latest state goes when the next one is due.
struct Tray {
    icon: Option<tray::Handle>,
    asked: bool,
    ready: mpsc::UnboundedSender<tray::Handle>,
    arrives: mpsc::UnboundedReceiver<tray::Handle>,
    pending: Option<TrayState>,
    due: Option<Instant>,
    sent: Instant,
}

impl Tray {
    fn new() -> Self {
        let (ready, arrives) = mpsc::unbounded_channel();
        Self {
            icon: None,
            asked: false,
            ready,
            arrives,
            pending: None,
            due: None,
            sent: Instant::now(),
        }
    }

    fn ask(&mut self, state: TrayState, ev: &mpsc::UnboundedSender<ServiceEvent>) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        let (ev, ready) = (ev.clone(), self.ready.clone());
        tokio::spawn(async move {
            if let Some(icon) = tray::spawn(state, ev).await {
                let _ = ready.send(icon);
            }
        });
    }

    fn arrived(&mut self, icon: tray::Handle) {
        self.icon = Some(icon);
        // What changed meanwhile.
        if self.pending.is_some() {
            self.due.get_or_insert_with(Instant::now);
        }
    }

    async fn show(&mut self, state: TrayState) {
        self.pending = Some(state);
        if self.icon.is_some() {
            let due = *self.due.get_or_insert(self.sent + TRAY_MIN_INTERVAL);
            if due <= Instant::now() {
                self.flush().await;
            }
        }
    }

    async fn flush(&mut self) {
        self.due = None;
        if let Some(icon) = &self.icon
            && let Some(state) = self.pending.take()
        {
            icon.update(move |tray| tray.state = state).await;
            self.sent = Instant::now();
        }
    }

    async fn leave(&mut self) {
        if let Some(icon) = self.icon.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), icon.shutdown()).await;
        }
    }
}
