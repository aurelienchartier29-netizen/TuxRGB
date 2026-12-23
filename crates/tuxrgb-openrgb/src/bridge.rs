//! Async bridge between the effect engine and the OpenRGB SDK server.

pub use crate::detectors::SmbusLighting;
use crate::locate::{self, Origin};
use crate::server::{self, EmbeddedServer};
use futures::FutureExt;
use openrgb2::{
    ColorMode, Controller, ControllerGroup, DeviceType, LedPipe, ModeData, OpenRgbClient, PipeAck,
    ZoneType,
};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tuxrgb_core::engine::Frame;
use tuxrgb_core::led_color::LedGrade;
use tuxrgb_core::{DeviceInfo, DeviceKey, DeviceKind, MatrixMap, Rgb, ZoneInfo, ZoneKind};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ServerMode {
    /// Private server shipped with TuxRGB (default, zero dependency).
    Embedded,
    /// Connect to an OpenRGB server started elsewhere (e.g. a system service).
    External { host: String, port: u16 },
}

#[derive(Clone, Debug)]
pub struct BridgeConfig {
    pub mode: ServerMode,
    /// TuxRGB's private OpenRGB configuration directory.
    pub openrgb_config_dir: PathBuf,
    pub log_path: PathBuf,
    pub client_name: String,
    pub disabled: BTreeSet<DeviceKey>,
    /// Devices left to one of their own (hardware) effects, by mode name:
    /// TuxRGB sets that mode once and sends them no colours (until the
    /// blackout of a shutdown, which still turns them off).
    pub hardware_modes: BTreeMap<DeviceKey, String>,
    /// Network lights, written into the embedded server's settings before
    /// it starts (see [`crate::network`]).
    pub network: crate::network::NetworkLights,
    /// RAM and SMBus motherboards detected (see [`crate::detectors`]):
    /// off unless the user turned them on, and left alone while another
    /// program uses the bus (see [`crate::conflicts`]).
    pub smbus: SmbusLighting,
    /// Colour correction of the LEDs (gamma, white balance), applied to
    /// every colour written to the hardware; the frames themselves keep the
    /// colours as shown in the interface.
    pub calibration: tuxrgb_core::led_color::LedCalibration,
    /// Brightness of each device (4.1), `0..=1` like the global slider and
    /// on top of it; a device not listed is at 100 %.
    pub device_brightness: BTreeMap<DeviceKey, f32>,
    /// While a game runs (see [`crate::game`]), I2C / SMBus controllers keep
    /// their colour and the others are written at most 30 times a second.
    pub game_mode: bool,
    /// State, not a setting: a game was seen running (kept from one session
    /// to the next; start with `false`).
    pub game_running: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BridgeStatus {
    Starting,
    /// No OpenRGB binary could be found (should not happen with the AppImage).
    NoServerBinary,
    /// Server running, hardware detection in progress.
    Detecting {
        seconds: u32,
    },
    Connected {
        devices: usize,
        controllable: usize,
        protocol: u32,
        server: String,
    },
    Reconnecting(String),
    Error(String),
    /// The embedded server cannot start: the system lacks this library
    /// (the dynamic loader's error, e.g. `libOpenGL.so.0`).
    MissingLibrary(String),
    Stopped,
}

impl BridgeStatus {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }
}

#[derive(Clone, Debug)]
pub enum BridgeEvent {
    Status(BridgeStatus),
    Devices(Vec<DeviceInfo>),
    /// Programs using the system SMBus while the RAM / SMBus motherboard
    /// lighting is on: those are left alone until they close (empty: none).
    SmbusBlocked(Vec<String>),
    /// A game started (`true`) or ended: the I2C / SMBus controllers are
    /// left alone meanwhile (see [`BridgeConfig::game_mode`]).
    Game(bool),
}

#[derive(Clone, Debug)]
pub enum BridgeCommand {
    /// Ask OpenRGB to re-run hardware detection.
    Rescan,
    /// Drop the connection (and restart the embedded server).
    Restart,
    SetDisabled(BTreeSet<DeviceKey>),
    /// See [`BridgeConfig::hardware_modes`].
    SetHardwareModes(BTreeMap<DeviceKey, String>),
    /// New network lights: the embedded server restarts with them.
    SetNetwork(Box<crate::network::NetworkLights>),
    /// See [`BridgeConfig::smbus`]: the embedded server restarts.
    SetSmbusLighting(SmbusLighting),
    SetMode(ServerMode),
    /// Sets the number of LEDs of resizable zones (ARGB headers / channels),
    /// then reloads the devices once. OpenRGB stores the sizes in its
    /// configuration, so they survive restarts.
    ResizeZones(Vec<ZoneResize>),
    /// Turn every managed LED off, then stop.
    Shutdown {
        turn_off: bool,
    },
    /// Turn every managed LED off right now and keep running (system
    /// shutdown, sleep, logout); `done` is notified once written.
    Blackout(Option<Arc<tokio::sync::Notify>>),
    /// Re-enter direct mode on every device and resend the current frame
    /// (after resume from sleep: some controllers reset themselves).
    Reapply,
    /// A few seconds after a resume (4.7.1): every device set up from
    /// scratch, as when the computer starts. Asleep, the controllers inside
    /// the case have no power; what a fan hub is told once, when it is
    /// detected (its fans, its LED counts, "listen to the computer"), is
    /// lost with it, and the mode and the colours alone do not bring it
    /// back. (An OpenRGB of the user's own is left as it is: [`Reapply`].)
    ///
    /// [`Reapply`]: BridgeCommand::Reapply
    SetUpAgain,
    /// See [`BridgeConfig::calibration`]: the current frame is written again
    /// with it at once.
    SetCalibration(tuxrgb_core::led_color::LedCalibration),
    /// See [`BridgeConfig::device_brightness`]: written at once, like the
    /// calibration.
    SetDeviceBrightness(BTreeMap<DeviceKey, f32>),
    /// See [`BridgeConfig::game_mode`].
    SetGameMode(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneResize {
    pub device: DeviceKey,
    pub zone: usize,
    pub leds: usize,
}

type Events = mpsc::UnboundedSender<BridgeEvent>;

/// Event sink shared by the bridge loops.
struct Emitter(Events);

impl Emitter {
    fn emit(&self, e: BridgeEvent) {
        let _ = self.0.send(e);
    }
}

/// Starts the bridge on a dedicated I/O thread ("tuxrgb-openrgb") with its
/// own single-threaded Tokio runtime: device I/O never competes with the GUI
/// executor, and a stuck device cannot freeze the interface.
pub fn spawn_thread(
    config: BridgeConfig,
    frames: watch::Receiver<Arc<Frame>>,
    commands: mpsc::UnboundedReceiver<BridgeCommand>,
    events: Events,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let running = Running::start();
    std::thread::Builder::new()
        .name("tuxrgb-openrgb".into())
        .spawn(move || {
            let _running = running;
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = events.send(BridgeEvent::Status(BridgeStatus::Error(e.to_string())));
                    return;
                }
            };
            rt.block_on(run(config, frames, commands, events));
        })
}

/// Bridge threads still running (see [`wait_stopped`]).
static RUNNING: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());

/// The engine starts, or looks for the devices.
static LOOKING: AtomicBool = AtomicBool::new(false);

/// `true` while the devices are not all known (the engine starts, or looks
/// for them again after a resume): a blackout is confirmed once they are
/// found and dark, which takes longer than usual.
pub fn looking_for_devices() -> bool {
    LOOKING.load(Ordering::Relaxed)
}

/// A blackout, kept from one session of the engine to the next. Sent while
/// the devices were looked for – the few seconds after a resume, a change of
/// the settings, a start –, it reached controllers that were gone already,
/// and the new ones kept their colours once the computer was off (4.7.1).
#[derive(Default)]
struct Night {
    /// After a blackout (sleep, shutdown) the LEDs stay dark until the
    /// resume (`Reapply`): a frame the engine rendered just before it turned
    /// its output off may reach the bridge after the blackout and must not
    /// light a device again while the system goes down.
    dark: bool,
    /// To be told once every device is dark.
    waiting: Vec<Arc<tokio::sync::Notify>>,
    /// TuxRGB was told to stop: once every device is dark, or at this time.
    stop_at: Option<Instant>,
}

impl Night {
    fn falls(&mut self, tell: Option<Arc<tokio::sync::Notify>>) {
        self.dark = true;
        self.waiting.extend(tell);
    }

    /// Every device is dark, or none is driven.
    fn told(&mut self) {
        for n in self.waiting.drain(..) {
            n.notify_one();
        }
    }

    /// TuxRGB stops, once the devices that are still being looked for are
    /// dark too.
    fn last(&mut self) {
        self.falls(None);
        self.stop_at = Some(Instant::now() + LAST_DEVICES);
    }

    /// The system is back.
    fn over(&mut self) {
        self.dark = false;
        self.told();
    }
}

/// Longest time TuxRGB stays after it was told to stop, for the devices that
/// are still being looked for: they go dark as they are found. (Less than
/// what a session manager gives its programs.)
const LAST_DEVICES: Duration = Duration::from_secs(4);

/// One running bridge thread, counted until it ends (even by a panic).
struct Running;

impl Running {
    fn start() -> Self {
        *RUNNING.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut n = RUNNING.0.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        RUNNING.1.notify_all();
    }
}

/// Waits, at most `timeout`, until every bridge thread has ended: its LEDs
/// turned off if TuxRGB went away without a word (see [`run`]) and its
/// OpenRGB server stopped. `true` if none is left.
///
/// For the end of the process: once the window's event loop is over (a
/// normal quit, or a compositor that went away first at a logout or a
/// shutdown), the process would otherwise exit right away and take the
/// bridge thread with it, the LEDs left on.
pub fn wait_stopped(timeout: Duration) -> bool {
    let n = RUNNING.0.lock().unwrap_or_else(|e| e.into_inner());
    if *n > 0 {
        tracing::info!(bridges = *n, "waiting for the LEDs to be turned off");
    }
    let (n, _) = RUNNING
        .1
        .wait_timeout_while(n, timeout, |n| *n > 0)
        .unwrap_or_else(|e| e.into_inner());
    *n == 0
}

/// Runs until [`BridgeCommand::Shutdown`] or until every sender is dropped
/// (TuxRGB going away without a word: the LEDs are turned off first).
pub async fn run(
    mut config: BridgeConfig,
    mut frames: watch::Receiver<Arc<Frame>>,
    mut commands: mpsc::UnboundedReceiver<BridgeCommand>,
    events: Events,
) {
    let mut server: Option<EmbeddedServer> = None;
    let mut trouble = Trouble::default();
    let mut night = Night::default();
    let send = Emitter(events);
    send.emit(BridgeEvent::Status(BridgeStatus::Starting));

    'outer: loop {
        if night.stop_at.is_some_and(|t| Instant::now() >= t) {
            break 'outer;
        }
        LOOKING.store(true, Ordering::Relaxed);
        // 1. Make sure a server exists.
        let (host, port, server_label) = match &config.mode {
            ServerMode::External { host, port } => {
                (host.clone(), *port, format!("externe {host}:{port}"))
            }
            ServerMode::Embedded => {
                let alive = server.as_mut().map(|s| s.is_running()).unwrap_or(false);
                if !alive {
                    if let Some(old) = server.take() {
                        // It ended by itself. Started again at once the first
                        // time, then less and less often: every start looks
                        // for the hardware again.
                        let tail = old.log_tail(8);
                        drop(old);
                        let wait = trouble.crashed();
                        tracing::warn!(
                            again_in = wait.as_secs(),
                            "embedded OpenRGB server exited:\n{tail}"
                        );
                        send.emit(BridgeEvent::Status(BridgeStatus::Error(format!(
                            "Le moteur OpenRGB s'est arrêté.\n{tail}"
                        ))));
                        if night.stop_at.is_some()
                            || pause(&mut config, &mut night, &mut commands, wait).await
                                == Pause::Stop
                        {
                            break 'outer;
                        }
                    }
                    // Another program on the SMBus: RAM and SMBus
                    // motherboards left alone for now.
                    let blockers = if config.smbus.any() {
                        crate::conflicts::smbus_users(None)
                    } else {
                        Vec::new()
                    };
                    if !blockers.is_empty() {
                        tracing::warn!(
                            ?blockers,
                            "another program uses the SMBus: RAM and SMBus motherboards left alone"
                        );
                    }
                    send.emit(BridgeEvent::SmbusBlocked(
                        blockers.iter().map(|b| (*b).to_owned()).collect(),
                    ));
                    let smbus = if blockers.is_empty() {
                        config.smbus
                    } else {
                        SmbusLighting::OFF
                    };
                    SMBUS_BLOCKED.store(!blockers.is_empty(), Ordering::Relaxed);
                    match spawn_embedded(&config, smbus) {
                        Ok(s) => {
                            SERVER_PID.store(s.pid(), Ordering::Relaxed);
                            trouble.started();
                            server = Some(s)
                        }
                        Err(status) => {
                            send.emit(BridgeEvent::Status(status));
                            LOOKING.store(false, Ordering::Relaxed);
                            night.told();
                            if night.stop_at.is_some() {
                                break 'outer;
                            }
                            // Wait for a command (e.g. Restart after the user
                            // fixed something) or retry every 30 s.
                            match tokio::time::timeout(Duration::from_secs(30), commands.recv())
                                .await
                            {
                                Ok(Some(BridgeCommand::Shutdown { .. })) | Ok(None) => break 'outer,
                                Ok(Some(c)) => absorb_while_stopped(&mut config, &mut night, c),
                                Err(_) => {}
                            }
                            continue 'outer;
                        }
                    }
                }
                let s = server.as_ref().expect("server just ensured");
                let origin = if s.binary.starts_with("/usr/bin") {
                    "système"
                } else {
                    "embarqué"
                };
                (
                    "127.0.0.1".to_owned(),
                    s.port,
                    format!("{} {origin}", crate::OPENRGB_LABEL),
                )
            }
        };

        // 2. Connect (the server opens its port while detection still runs).
        // TuxRGB's own server accepts only clients that send its token
        // (4.6.2); a separately installed server gets none.
        let token = match &config.mode {
            ServerMode::Embedded => server.as_ref().and_then(|s| s.token.clone()),
            ServerMode::External { .. } => None,
        };
        let started = Instant::now();
        let mut shown_seconds = None;
        let client = loop {
            let addr = (host.as_str(), port);
            match tokio::time::timeout(
                Duration::from_secs(3),
                OpenRgbClient::connect_to_with_token(addr, 6, token.as_deref()),
            )
            .await
            {
                Ok(Ok(c)) => break c,
                Ok(Err(e)) => tracing::debug!("connect: {e}"),
                Err(_) => tracing::debug!("connect: timeout"),
            }
            if let Some(s) = server.as_mut()
                && !s.is_running()
            {
                let tail = s.log_tail(6);
                // A library missing on the system: trying again every 3 s
                // changes nothing, the user has to install it.
                if let Some(lib) = crate::server::missing_library(&tail) {
                    tracing::warn!(%lib, "OpenRGB cannot start: library missing on this system");
                    send.emit(BridgeEvent::Status(BridgeStatus::MissingLibrary(lib)));
                    server = None;
                    LOOKING.store(false, Ordering::Relaxed);
                    night.told();
                    if night.stop_at.is_some() {
                        break 'outer;
                    }
                    let cmd = tokio::time::timeout(Duration::from_secs(60), commands.recv()).await;
                    match cmd {
                        Ok(None) | Ok(Some(BridgeCommand::Shutdown { .. })) => break 'outer,
                        Ok(Some(c)) => {
                            absorb_while_stopped(&mut config, &mut night, c);
                        }
                        Err(_) => {}
                    }
                    continue 'outer;
                }
                // (Said, and started again, above.)
                continue 'outer;
            }
            if server.is_some() && trouble.silent_too_long() {
                tracing::warn!("OpenRGB runs but does not answer: starting it again");
                server = None;
                continue 'outer;
            }
            let seconds = started.elapsed().as_secs() as u32;
            if shown_seconds != Some(seconds) {
                shown_seconds = Some(seconds);
                send.emit(BridgeEvent::Status(BridgeStatus::Detecting { seconds }));
            }
            tokio::select! {
                // The embedded server opens its port within a few hundred
                // milliseconds: retry quickly at first (the LEDs light up
                // sooner at login), then calmly.
                _ = tokio::time::sleep(if started.elapsed() < Duration::from_secs(3) {
                    Duration::from_millis(100)
                } else {
                    Duration::from_millis(500)
                }) => {}
                _ = deferred(night.stop_at) => break 'outer,
                cmd = commands.recv(), if night.stop_at.is_none() => match cmd {
                    // The LEDs may be lit since before (the engine was
                    // started again, for a new setting): it is waited for.
                    None | Some(BridgeCommand::Shutdown { turn_off: true }) => {
                        night.last();
                    }
                    Some(BridgeCommand::Shutdown { turn_off: false }) => break 'outer,
                    Some(BridgeCommand::Restart) => { server = None; continue 'outer; }
                    Some(BridgeCommand::SetMode(m)) => { config.mode = m; server = None; continue 'outer; }
                    Some(BridgeCommand::SetDisabled(d)) => config.disabled = d,
                    Some(BridgeCommand::SetHardwareModes(h)) => config.hardware_modes = h,
                    Some(BridgeCommand::SetCalibration(c)) => config.calibration = c,
                    Some(BridgeCommand::SetDeviceBrightness(b)) => config.device_brightness = b,
                    Some(BridgeCommand::SetGameMode(on)) => config.game_mode = on,
                    Some(BridgeCommand::SetNetwork(n)) => {
                        let changed = *n != config.network;
                        config.network = *n;
                        if changed && matches!(config.mode, ServerMode::Embedded) {
                            server = None;
                            continue 'outer;
                        }
                    }
                    Some(BridgeCommand::SetSmbusLighting(on)) => {
                        let changed = on != config.smbus;
                        config.smbus = on;
                        if changed && matches!(config.mode, ServerMode::Embedded) {
                            server = None;
                            continue 'outer;
                        }
                    }
                    Some(BridgeCommand::Blackout(done)) => night.falls(done),
                    Some(BridgeCommand::Reapply) => night.over(),
                    Some(BridgeCommand::Rescan)
                    | Some(BridgeCommand::ResizeZones(_))
                    | Some(BridgeCommand::SetUpAgain) => {}
                },
            }
        };

        // 3. Session.
        let connected = Instant::now();
        let outcome = AssertUnwindSafe(session(
            client,
            Endpoint {
                addr: (host.as_str(), port),
                token: token.as_deref(),
                label: &server_label,
            },
            &mut config,
            &mut frames,
            &mut commands,
            &send,
            &mut night,
        ))
        .catch_unwind()
        .await;
        match outcome {
            Ok(SessionEnd::Shutdown) => break 'outer,
            Ok(SessionEnd::Restart) => {
                server = None;
            }
            Ok(SessionEnd::Lost(reason)) => {
                tracing::warn!("OpenRGB connection lost: {reason}");
                send.emit(BridgeEvent::Status(BridgeStatus::Reconnecting(reason)));
                trouble.session_ended(connected.elapsed());
                if server.is_some() && trouble.silent_too_long() {
                    tracing::warn!("OpenRGB runs but no session works: starting it again");
                    server = None;
                }
                if night.stop_at.is_some() {
                    continue 'outer;
                }
                match pause(
                    &mut config,
                    &mut night,
                    &mut commands,
                    Duration::from_secs(1),
                )
                .await
                {
                    Pause::Stop => break 'outer,
                    Pause::Again => server = None,
                    Pause::Over => {}
                }
            }
            Err(_) => {
                tracing::error!("panic inside the OpenRGB session, restarting it");
                send.emit(BridgeEvent::Status(BridgeStatus::Reconnecting(
                    "erreur interne du client SDK".into(),
                )));
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
    LOOKING.store(false, Ordering::Relaxed);
    night.told();
    drop(server);
    send.emit(BridgeEvent::Status(BridgeStatus::Stopped));
}

/// What went wrong with the embedded server, to start it again when that
/// helps and less and less often when it does not.
#[derive(Default)]
struct Trouble {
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
    fn crashed(&mut self) -> Duration {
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
    fn started(&mut self) {
        self.silent_since = None;
    }

    /// A session of this length was lost.
    fn session_ended(&mut self, length: Duration) {
        if length >= HEALTHY {
            self.silent_since = None;
        }
    }

    /// Asked again and again while a running server gives no working
    /// session: `true` when it is time to start it again.
    fn silent_too_long(&mut self) -> bool {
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

/// How a [`pause`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pause {
    /// The time is over.
    Over,
    /// Something that may help the engine (the user asks for it, other
    /// lights, without the SMBus…): to be started again now.
    Again,
    /// TuxRGB stops.
    Stop,
}

/// Waits without an engine, the commands still read.
async fn pause(
    config: &mut BridgeConfig,
    night: &mut Night,
    commands: &mut mpsc::UnboundedReceiver<BridgeCommand>,
    wait: Duration,
) -> Pause {
    let until = tokio::time::Instant::now() + wait;
    LOOKING.store(false, Ordering::Relaxed);
    night.told();
    loop {
        match tokio::time::timeout_at(until, commands.recv()).await {
            Ok(None | Some(BridgeCommand::Shutdown { .. })) => return Pause::Stop,
            Ok(Some(c)) => {
                let helps = matches!(
                    c,
                    BridgeCommand::Restart
                        | BridgeCommand::Rescan
                        | BridgeCommand::SetMode(_)
                        | BridgeCommand::SetNetwork(_)
                        | BridgeCommand::SetSmbusLighting(_)
                );
                absorb_while_stopped(config, night, c);
                if helps {
                    return Pause::Again;
                }
            }
            Err(_) => return Pause::Over,
        }
    }
}

/// A command received while no engine runs (it could not start): settings
/// are kept for the next start; a blackout is answered at once (no LED is
/// driven, the system must not wait) and kept as well.
fn absorb_while_stopped(config: &mut BridgeConfig, night: &mut Night, cmd: BridgeCommand) {
    match cmd {
        BridgeCommand::SetMode(m) => config.mode = m,
        BridgeCommand::SetDisabled(d) => config.disabled = d,
        BridgeCommand::SetHardwareModes(h) => config.hardware_modes = h,
        BridgeCommand::SetNetwork(n) => config.network = *n,
        BridgeCommand::SetSmbusLighting(on) => config.smbus = on,
        BridgeCommand::SetCalibration(c) => config.calibration = c,
        BridgeCommand::SetDeviceBrightness(b) => config.device_brightness = b,
        BridgeCommand::SetGameMode(on) => config.game_mode = on,
        BridgeCommand::Blackout(done) => {
            night.falls(done);
            night.told();
        }
        BridgeCommand::Reapply => night.over(),
        _ => {}
    }
}

/// The embedded server was started without its SMBus detectors because
/// another program used the bus (see [`crate::conflicts`]).
static SMBUS_BLOCKED: AtomicBool = AtomicBool::new(false);
/// Process id of the embedded server (not a program to warn about).
static SERVER_PID: AtomicU32 = AtomicU32::new(0);

fn spawn_embedded(
    config: &BridgeConfig,
    smbus: SmbusLighting,
) -> Result<EmbeddedServer, BridgeStatus> {
    let Some(found) = locate::find_openrgb() else {
        return Err(BridgeStatus::NoServerBinary);
    };
    // Network lights and the SMBus detectors: OpenRGB reads them from its
    // settings at start-up.
    match crate::network::write_settings(&config.openrgb_config_dir, &config.network, smbus) {
        Ok(true) => tracing::info!(
            network_lights = config.network.len(),
            ?smbus,
            "OpenRGB settings written"
        ),
        Ok(false) => {}
        Err(e) => tracing::warn!("cannot write the OpenRGB settings: {e}"),
    }
    if found.origin == Origin::System {
        tracing::info!(
            "bundled OpenRGB not found, using system binary {}",
            found.path.display()
        );
    }
    let port = server::pick_port(crate::EMBEDDED_PORT);
    EmbeddedServer::spawn(
        &found.path,
        port,
        &config.openrgb_config_dir,
        &config.log_path,
    )
    .map_err(|e| BridgeStatus::Error(format!("Impossible de démarrer OpenRGB : {e}")))
}

enum SessionEnd {
    Shutdown,
    Restart,
    Lost(String),
}

/// How a managed controller receives TuxRGB's colours.
enum Drive {
    /// Direct / Custom / per-LED Static mode: one colour per LED, every frame.
    PerLed,
    /// Mode with a single, mode-wide colour (e.g. "Static" on simple RAM or
    /// fan controllers): the average colour of the device is written to the
    /// mode, at most every [`MODE_COLOR_INTERVAL`].
    ModeColor {
        mode: ModeData,
        last: Option<Instant>,
    },
}

/// Strict time limit of a blackout (system shutdown, restart, sleep,
/// logout, quitting): every managed LED is sent black at once, and what is
/// not confirmed by then is left to the server – the system is never held
/// back longer than this.
pub const BLACKOUT_BUDGET: Duration = Duration::from_millis(400);

/// Every managed LED to black, through the colour connection when there is
/// one, within [`BLACKOUT_BUDGET`].
async fn black_all(managed: &mut Managed, pipeline: Option<&mut Pipeline>) {
    match pipeline {
        Some(p) => blackout_pipe(managed, p, BLACKOUT_BUDGET).await,
        None => blackout(managed, BLACKOUT_BUDGET).await,
    }
}

/// Every managed LED to black without the colour connection (SDK < 6, no
/// acknowledges): one request after the other on the SDK connection, each
/// bounded, all of them within `budget`.
async fn blackout(managed: &Managed, budget: Duration) {
    let started = Instant::now();
    let deadline = started + budget;
    for c in managed.group.iter() {
        let id = c.id() as u32;
        let hardware = managed.hardware.contains_key(&id);
        if !managed.active.contains_key(&id) && !hardware {
            continue;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            tracing::warn!("blackout time limit reached, remaining devices skipped");
            break;
        }
        let off = async {
            if hardware {
                c.set_controllable_mode().await?;
            }
            c.turn_off_leds().await
        };
        let _ = tokio::time::timeout(left.min(Duration::from_millis(150)), off).await;
    }
    tracing::info!(
        ms = started.elapsed().as_millis() as u64,
        "all LEDs turned off"
    );
}

/// Device list watch once the start-up detection is over (a cheap probe,
/// see [`ListProbe`]), and the full comparison done every [`FULL_CHECK`].
const SLOW_POLL: Duration = Duration::from_secs(5);
/// A hot-plugged device registers its controllers one after the other, each
/// announced: the list is read this long after the first announcement.
const LIST_SETTLE: Duration = Duration::from_millis(150);
/// Shortest time between two reloads of the device list.
const LIST_MIN_GAP: Duration = Duration::from_secs(1);
const FULL_CHECK: Duration = Duration::from_secs(60);
/// After asking the server to look for the devices again, the time before
/// the list is read (it is empty at first; the slow ones come later, and are
/// announced).
const RESCAN_TIME: Duration = Duration::from_secs(2);

/// Controllers on an I2C / SMBus bus (RAM, SMBus motherboards, graphics
/// cards) get at most one update this often. They used to be written as
/// fast as their bus allowed, keeping it busy without a break; the RAM
/// shares its bus with the memory's SPD chips and the firmware, so it is
/// now left quiet most of the time (30 updates a second still look fluid).
const SMBUS_INTERVAL: Duration = Duration::from_millis(33);

/// OpenRGB names the location of I2C / SMBus controllers `I2C: …`.
fn on_smbus(location: &str) -> bool {
    location
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("i2c")
}

/// Mode-colour updates are slow on SMBus devices: cap their rate. A colour
/// held back by this cap is written as soon as it is due (see
/// `Managed::deferred_until`), so the last value of a slider always lands.
const MODE_COLOR_INTERVAL: Duration = Duration::from_millis(100);

struct Managed {
    group: ControllerGroup,
    /// SDK ids of controllers TuxRGB drives, and how.
    active: BTreeMap<u32, Target>,
    /// Controllers running one of their own effects (see
    /// [`BridgeConfig::hardware_modes`]).
    hardware: BTreeMap<u32, HardwareTarget>,
    /// Colours last written to each per-LED device (buffers reused).
    last_sent: Vec<(u32, Vec<openrgb2::Color>)>,
    /// The colours of the device being written, converted once (swapped
    /// with its `last_sent` buffer when they changed).
    scratch: Vec<openrgb2::Color>,
    /// A single-colour device has a newer colour waiting for its rate cap.
    deferred_until: Option<Instant>,
    /// Frame devices to write this frame (indices, reused buffer).
    pending: Vec<usize>,
    /// [`BridgeConfig::calibration`], ready to apply (with each frame's
    /// brightness, see [`LedGrade`]).
    grades: Arc<Grades>,
}

/// The LED colour correction of each controller: its own white, or the
/// common one, and its own brightness.
struct Grades {
    common: LedGrade,
    devices: std::collections::HashMap<u32, LedGrade>,
    /// Factor on the light of the controllers dimmed on their own.
    gains: std::collections::HashMap<u32, f32>,
}

impl Grades {
    fn build(
        calibration: &tuxrgb_core::led_color::LedCalibration,
        brightness: &BTreeMap<DeviceKey, f32>,
        group: &ControllerGroup,
    ) -> Self {
        let devices = group
            .iter()
            .filter_map(|c| {
                let key = device_key(c);
                calibration
                    .devices
                    .contains_key(&key.0)
                    .then(|| (c.id() as u32, calibration.grade_of(&key.0)))
            })
            .collect();
        let gains = group
            .iter()
            .filter_map(|c| {
                let b = *brightness.get(&device_key(c))?;
                (b < 1.0).then(|| (c.id() as u32, device_gain(b)))
            })
            .collect();
        Self {
            common: calibration.grade(),
            devices,
            gains,
        }
    }

    #[inline]
    fn of(&self, id: u32) -> &LedGrade {
        self.devices.get(&id).unwrap_or(&self.common)
    }

    /// The frame's `scale` (see [`LedGrade::scale`]) for one controller.
    #[inline]
    fn scale_of(&self, id: u32, scale: f32) -> f32 {
        self.gains.get(&id).map_or(scale, |g| scale * g)
    }
}

/// Factor on the light for a device brightness slider at `b`: its square,
/// like the global slider (`engine::perceived_level`), whatever the gamma
/// (the factor is applied after the curve, see [`LedGrade::apply`]).
fn device_gain(b: f32) -> f32 {
    if b.is_finite() {
        b.clamp(0.0, 1.0).powi(2)
    } else {
        1.0
    }
}

/// A controller left to a hardware effect.
struct HardwareTarget {
    /// The mode it runs.
    mode: String,
    leds: usize,
    /// Its direct mode, to turn it off at shutdown (`None`: it has none).
    direct: Option<DirectMode>,
}

struct DirectMode {
    mode: ModeData,
    drive: Drive,
}

/// A controller TuxRGB drives.
struct Target {
    drive: Drive,
    /// Its LED count when it was loaded: a frame built for another count
    /// (device list changed, zone resized, not yet seen by the GUI) is
    /// skipped instead of being written to the wrong LEDs.
    leds: usize,
    /// Slow network lights: shortest time between two colour updates (see
    /// [`crate::network::min_interval`]), and when the last one was sent.
    pace: Option<(Duration, Option<Instant>)>,
    /// On an I2C / SMBus bus: left alone while a game runs.
    bus: bool,
}

/// While a game runs, the frames reach the devices at most this often
/// (about 30 a second). A little under 1/30 s: TuxRGB's engine runs at 30
/// frames a second then, and its frames go through as they come, without
/// waiting for a timer; a faster source is held to about 30.
const GAME_FRAME: Duration = Duration::from_millis(30);

/// A game runs and `colors` would light this bus device: it keeps its
/// colour. Turning it off (blackout, screens off, switch) still goes
/// through.
fn held_for_game(game: bool, target: &Target, level: f32, colors: &[Rgb]) -> bool {
    game && target.bus && level > 0.0 && colors.iter().any(|c| *c != Rgb::BLACK)
}

impl Target {
    /// Paced and not due yet: when it will be (the colours wait).
    fn held_until(&self) -> Option<Instant> {
        let (every, last) = self.pace?;
        let due = last? + every;
        (Instant::now() < due).then_some(due)
    }

    fn sent(&mut self) {
        if let Some((_, last)) = self.pace.as_mut() {
            *last = Some(Instant::now());
        }
    }
}

/// Ids of the server's controllers: cheap to ask for, to notice
/// hot-plugged devices (count only before SDK v6).
#[derive(Clone, Debug, PartialEq, Eq)]
enum ListProbe {
    Ids(Vec<u32>),
    Count(u32),
}

async fn probe_list(client: &mut OpenRgbClient, protocol: u32) -> Result<ListProbe, String> {
    let probe = async {
        if protocol >= 6 {
            client.get_controller_ids().await.map(ListProbe::Ids)
        } else {
            client.get_controller_count().await.map(ListProbe::Count)
        }
    };
    match tokio::time::timeout(Duration::from_secs(5), probe).await {
        Ok(Ok(p)) => Ok(p),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("délai dépassé".into()),
    }
}

fn probe_of(group: &ControllerGroup, protocol: u32) -> ListProbe {
    if protocol >= 6 {
        ListProbe::Ids(group.iter().map(|c| c.id() as u32).collect())
    } else {
        ListProbe::Count(group.iter().count() as u32)
    }
}

/// Resolves when the server announces a new device list (never without a
/// colour connection: older servers are polled).
async fn list_announced(signal: Option<&tokio::sync::Notify>) {
    match signal {
        Some(n) => n.notified().await,
        None => std::future::pending().await,
    }
}

/// [`BridgeCommand::SetUpAgain`] comes down to a new search for the devices
/// on TuxRGB's own server, to their modes and colours on someone else's.
fn with_server(cmd: BridgeCommand, mode: &ServerMode) -> BridgeCommand {
    match (cmd, mode) {
        (BridgeCommand::SetUpAgain, ServerMode::Embedded) => BridgeCommand::Rescan,
        (BridgeCommand::SetUpAgain, _) => BridgeCommand::Reapply,
        (cmd, _) => cmd,
    }
}

/// Resolves when a held-back colour is due (never if there is none).
async fn deferred(until: Option<Instant>) {
    match until {
        Some(t) => tokio::time::sleep_until(t.into()).await,
        None => std::future::pending().await,
    }
}

/// Longest wait for the colours in flight before touching the controllers
/// (reload, zone resize): a slow SMBus / I2C write finishes well before.
const DRAIN: Duration = Duration::from_secs(5);
/// A controller with a packet unacknowledged this long: server stuck.
const PIPE_STALL: Duration = Duration::from_secs(20);
/// Writes slower than this are reported once in the log (hardware reports).
const SLOW_WRITE: Duration = Duration::from_millis(150);

/// Colours on a connection of their own (SDK v6, see `openrgb2::LedPipe`).
///
/// The server acknowledges a packet once the controller's write in
/// progress is done. Waiting for every acknowledge before the next frame
/// tied all the devices to the slowest one: with SMBus RAM or an I2C
/// graphics card, a mouse or a fan hub was updated once every few seconds
/// (and a two-second wait was even taken for a lost server). Here each
/// controller has at most one packet in flight and gets the latest colours
/// as soon as it is free: fast devices run at the engine's frame rate,
/// slow ones as fast as their bus allows, without a queue on the server.
struct Pipeline {
    pipe: LedPipe,
    /// Controllers with packets not acknowledged yet: since when, how many
    /// (one, except during a blackout).
    in_flight: BTreeMap<u32, (Instant, u32)>,
    /// Controllers that missed a frame while busy.
    dirty: BTreeSet<u32>,
    /// Slow controllers already reported in the log.
    reported: BTreeSet<u32>,
}

impl Pipeline {
    async fn connect(addr: (&str, u16), name: &str, token: Option<&str>) -> Result<Self, String> {
        let pipe = tokio::time::timeout(
            Duration::from_secs(5),
            LedPipe::connect_with_token(addr, name, token),
        )
        .await
        .map_err(|_| "délai dépassé".to_owned())?
        .map_err(|e| e.to_string())?;
        Ok(Self {
            pipe,
            in_flight: BTreeMap::new(),
            dirty: BTreeSet::new(),
            reported: BTreeSet::new(),
        })
    }

    /// Notes the next frame for a busy controller; `true` if it is free.
    fn claim(&mut self, id: u32) -> bool {
        if self.in_flight.contains_key(&id) {
            self.dirty.insert(id);
            false
        } else {
            true
        }
    }

    fn note_sent(&mut self, id: u32) {
        self.in_flight
            .entry(id)
            .and_modify(|(_, n)| *n += 1)
            .or_insert((Instant::now(), 1));
    }

    async fn send_leds(&mut self, id: u32, colors: &[openrgb2::Color]) -> Result<(), String> {
        self.note_sent(id);
        self.pipe
            .update_leds(id, colors)
            .await
            .map_err(|e| e.to_string())
    }

    async fn send_mode(&mut self, id: u32, mode: &ModeData) -> Result<(), String> {
        self.note_sent(id);
        self.pipe
            .update_mode(id, mode)
            .await
            .map_err(|e| e.to_string())
    }

    /// Records an acknowledge; `true` if the controller missed a frame.
    fn acked(&mut self, ack: PipeAck) -> bool {
        let id = ack.controller_id;
        let done = match self.in_flight.get_mut(&id) {
            Some((_, n)) if *n > 1 => {
                *n -= 1;
                None
            }
            Some(_) => self.in_flight.remove(&id).map(|(sent, _)| sent),
            None => None,
        };
        if let Some(sent) = done {
            let took = sent.elapsed();
            if took >= SLOW_WRITE && self.reported.insert(id) {
                tracing::info!(
                    controller = id,
                    ms = took.as_millis() as u64,
                    "slow controller: updated at its own pace, the others are not held back"
                );
            }
        }
        if !ack.ok {
            tracing::debug!(controller = id, "update refused by the server");
        }
        self.dirty.remove(&id)
    }

    /// Waits for the packets in flight (at most `budget`).
    async fn drain(&mut self, budget: Duration) {
        let deadline = tokio::time::Instant::now() + budget;
        while !self.in_flight.is_empty() {
            match tokio::time::timeout_at(deadline, self.pipe.next_ack()).await {
                Ok(Some(Ok(ack))) => {
                    self.acked(ack);
                }
                Ok(_) => break,
                Err(_) => {
                    tracing::warn!(
                        pending = self.in_flight.len(),
                        "colour updates still unacknowledged"
                    );
                    break;
                }
            }
        }
        self.in_flight.clear();
        self.dirty.clear();
    }

    /// A controller waiting for its acknowledge for too long.
    fn stalled(&self) -> Option<u32> {
        self.in_flight
            .iter()
            .find(|(_, (t, _))| t.elapsed() > PIPE_STALL)
            .map(|(id, _)| *id)
    }
}

/// Next acknowledge of the colour connection (never, without one).
async fn next_ack(pipeline: &mut Option<Pipeline>) -> Option<openrgb2::OpenRgbResult<PipeAck>> {
    match pipeline {
        Some(p) => p.pipe.next_ack().await,
        None => std::future::pending().await,
    }
}

/// Black for one controller, as it takes its colours.
async fn send_black(
    p: &mut Pipeline,
    id: u32,
    drive: &mut Drive,
    leds: usize,
) -> Result<(), String> {
    let black = openrgb2::Color { r: 0, g: 0, b: 0 };
    match drive {
        Drive::PerLed => p.send_leds(id, &vec![black; leds]).await,
        Drive::ModeColor { mode, last } => {
            mode.set_colors(&[black]);
            *last = Some(Instant::now());
            p.send_mode(id, mode).await
        }
    }
}

/// Every managed LED to black through the colour connection, within
/// `budget` (see [`BLACKOUT_BUDGET`]).
///
/// Every controller – motherboard and its ARGB fans, RAM, graphics card,
/// devices left to a hardware effect (switched to their direct mode first)
/// – is sent black at once, behind the colours already in flight. An
/// acknowledge only says the server took the colours, the controller's own
/// thread writes them afterwards: a slow controller (often the motherboard)
/// could keep its colours if the system powered off right then. So each
/// controller gets a second black the moment its first is confirmed: the
/// server confirms that one only after the write in progress, the first
/// black, is done on the hardware. Fast controllers are done in a few
/// milliseconds; whatever is still unconfirmed at the deadline stays queued
/// on the server, which keeps running until TuxRGB stops it.
async fn blackout_pipe(managed: &mut Managed, p: &mut Pipeline, budget: Duration) {
    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + budget;
    // Controller → black passes sent so far.
    let mut passes: BTreeMap<u32, u8> = BTreeMap::new();
    let mut failed = false;
    for (id, target) in managed.active.iter_mut() {
        if let Err(e) = send_black(p, *id, &mut target.drive, target.leds).await {
            tracing::warn!("blackout: {e}");
            failed = true;
            break;
        }
        passes.insert(*id, 1);
    }
    if !failed {
        for (id, hw) in managed.hardware.iter_mut() {
            let Some(direct) = hw.direct.as_mut() else {
                continue;
            };
            p.note_sent(*id);
            if let Err(e) = p.pipe.update_mode(*id, &direct.mode).await {
                tracing::warn!("blackout: {e}");
                break;
            }
            if let Err(e) = send_black(p, *id, &mut direct.drive, hw.leds).await {
                tracing::warn!("blackout: {e}");
                break;
            }
            passes.insert(*id, 1);
        }
    }
    // Second pass, controller by controller, as soon as the first is done.
    while !p.in_flight.is_empty() {
        let ack = match tokio::time::timeout_at(deadline, p.pipe.next_ack()).await {
            Ok(Some(Ok(ack))) => ack,
            Ok(_) => break,
            Err(_) => {
                tracing::warn!(
                    pending = p.in_flight.len(),
                    ms = started.elapsed().as_millis() as u64,
                    "blackout time limit reached: the rest is left to the server"
                );
                break;
            }
        };
        let id = ack.controller_id;
        p.acked(ack);
        if p.in_flight.contains_key(&id) || passes.get(&id) != Some(&1) {
            continue;
        }
        passes.insert(id, 2);
        let sent = if let Some(t) = managed.active.get_mut(&id) {
            send_black(p, id, &mut t.drive, t.leds).await
        } else if let Some(d) = managed.hardware.get_mut(&id).and_then(|h| {
            let leds = h.leds;
            h.direct.as_mut().map(|d| (d, leds))
        }) {
            send_black(p, id, &mut d.0.drive, d.1).await
        } else {
            Ok(())
        };
        if let Err(e) = sent {
            tracing::warn!("blackout: {e}");
            break;
        }
    }
    // Unconfirmed packets are the server's now; acknowledges arriving
    // later are ignored.
    p.in_flight.clear();
    p.dirty.clear();
    managed.last_sent.clear();
    managed.deferred_until = None;
    tracing::info!(
        ms = started.elapsed().as_millis() as u64,
        devices = passes.len(),
        "all LEDs turned off"
    );
}

/// Frame to the controllers through the colour connection (`only`: one
/// controller that just became free).
fn push_frame_pipe<'a>(
    managed: &'a mut Managed,
    p: &'a mut Pipeline,
    frame: &'a Frame,
    only: Option<u32>,
    game: bool,
) -> BoxFut<'a, Result<(), String>> {
    Box::pin(async move {
        let grades = managed.grades.clone();
        let scale = grades.common.scale(frame.level);
        let to_color =
            |id: u32, c: Rgb| to_color(grades.of(id).apply(c, grades.scale_of(id, scale)));
        for dev in &frame.devices {
            if only.is_some_and(|id| id != dev.id) {
                continue;
            }
            let Some(target) = managed.active.get_mut(&dev.id) else {
                continue;
            };
            if dev.colors.len() != target.leds
                || held_for_game(game, target, frame.level, &dev.colors)
            {
                continue;
            }
            match &mut target.drive {
                Drive::ModeColor { mode, last } => {
                    let avg = to_color(dev.id, average(&dev.colors));
                    if mode.colors().first() == Some(&avg) || !p.claim(dev.id) {
                        continue;
                    }
                    if let Some(t) = last.filter(|t| t.elapsed() < MODE_COLOR_INTERVAL) {
                        let due = t + MODE_COLOR_INTERVAL;
                        managed.deferred_until =
                            Some(managed.deferred_until.map_or(due, |d| d.min(due)));
                        continue;
                    }
                    mode.set_colors(&[avg]);
                    *last = Some(Instant::now());
                    p.send_mode(dev.id, mode).await?;
                }
                Drive::PerLed => {
                    // Converted once, with the device's own correction.
                    let grade = grades.of(dev.id);
                    let scale = grades.scale_of(dev.id, scale);
                    managed.scratch.clear();
                    managed.scratch.extend(
                        dev.colors
                            .iter()
                            .map(|c| self::to_color(grade.apply(*c, scale))),
                    );
                    let slot = match managed.last_sent.iter().position(|(id, _)| *id == dev.id) {
                        Some(i) => i,
                        None => {
                            managed.last_sent.push((dev.id, Vec::new()));
                            managed.last_sent.len() - 1
                        }
                    };
                    if managed.last_sent[slot].1 == managed.scratch {
                        continue;
                    }
                    if let Some(due) = target.held_until() {
                        managed.deferred_until =
                            Some(managed.deferred_until.map_or(due, |d| d.min(due)));
                        continue;
                    }
                    if !p.claim(dev.id) {
                        continue;
                    }
                    std::mem::swap(&mut managed.last_sent[slot].1, &mut managed.scratch);
                    target.sent();
                    p.send_leds(dev.id, &managed.last_sent[slot].1).await?;
                }
            }
        }
        Ok(())
    })
}

/// The bridge runs on its own thread with a current-thread runtime (see
/// [`spawn_thread`]), so its futures do not need to be `Send`.
type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + 'a>>;

/// Where the session's server is, and the token it wants (TuxRGB's own
/// server only, see [`crate::server::EmbeddedServer::token`]).
#[derive(Clone, Copy)]
struct Endpoint<'a> {
    addr: (&'a str, u16),
    token: Option<&'a str>,
    /// Its name for the interface.
    label: &'a str,
}

fn session<'a>(
    mut client: OpenRgbClient,
    server: Endpoint<'a>,
    config: &'a mut BridgeConfig,
    frames: &'a mut watch::Receiver<Arc<Frame>>,
    commands: &'a mut mpsc::UnboundedReceiver<BridgeCommand>,
    send: &'a Emitter,
    night: &'a mut Night,
) -> BoxFut<'a, SessionEnd> {
    Box::pin(async move {
        let _ = client.set_name(config.client_name.clone()).await;
        let protocol = client.get_protocol_version();
        tracing::info!(protocol, "connected to OpenRGB SDK");

        let mut managed = match load(&client, config).await {
            Ok(m) => m,
            Err(e) => return SessionEnd::Lost(e),
        };
        publish_devices(&managed, config, protocol, server.label, send);
        // SDK v6: colours go through a connection of their own, every
        // controller at its own pace (see `Pipeline`). Older servers do not
        // acknowledge packets: frames are written as before.
        let mut pipeline = if protocol >= 6 {
            match Pipeline::connect(server.addr, &config.client_name, server.token).await {
                Ok(p) => Some(p),
                Err(e) => return SessionEnd::Lost(e),
            }
        } else {
            None
        };

        let session_start = Instant::now();
        let mut last_print = fingerprint(&managed.group);
        let mut last_probe = probe_of(&managed.group, protocol);
        let mut last_full_check = Instant::now();
        let mut poll = tokio::time::interval(Duration::from_secs(1));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // A notification read before the first load is covered by it.
        let _ = client.take_device_list_updated();
        // Plug and play: the colour connection reads all the time, so the
        // server's "new device list" (a device plugged in or out; OpenRGB
        // finds hot-plugged HID devices itself, on Linux through TuxRGB's
        // patch 0003) wakes this loop at once — no polling. Announcements
        // come in bursts while a device registers its controllers: the
        // list is read once they settle.
        let announced_list = pipeline.as_ref().map(|p| p.pipe.list_signal());
        let mut reload_at: Option<Instant> = None;
        // The server looks for the devices again: the ones known here are
        // gone, what it has found by then is read at this time. Until then
        // no colours are sent, and commands are still obeyed (the system may
        // go to sleep again).
        let mut rescanned: Option<Instant> = None;
        // Last frame written while a game runs (see `GAME_FRAME`).
        let mut last_game_push: Option<Instant> = None;
        // Force sending the current frame right away.
        frames.mark_changed();
        // The system went down (or TuxRGB was told to stop) meanwhile.
        if night.dark {
            black_all(&mut managed, pipeline.as_mut()).await;
        }

        // The LEDs off, then the end: at once, or once the devices being
        // looked for are found (`$again`: written even if they are dark).
        macro_rules! leave {
            ($looking:expr, $again:expr) => {{
                if !night.dark && !$again {
                    tracing::info!("TuxRGB is closing without a stop: LEDs off");
                }
                if !night.dark || $again {
                    black_all(&mut managed, pipeline.as_mut()).await;
                }
                night.falls(None);
                if !$looking {
                    return SessionEnd::Shutdown;
                }
                tracing::info!("the devices are being looked for: dark as they are found");
                night.last();
                hurry(&mut rescanned, &mut last_full_check, &mut poll);
            }};
        }

        loop {
            // The devices are not all known: the detection of the start (its
            // first news may take a moment to come) or another one.
            let looking = rescanned.is_some()
                || session_start.elapsed() < Duration::from_millis(1200)
                || pipeline
                    .as_ref()
                    .is_some_and(|p| p.pipe.detecting() || p.pipe.list_updated());
            LOOKING.store(looking, Ordering::Relaxed);
            if night.dark && !looking {
                night.told();
                if night.stop_at.is_some() {
                    return SessionEnd::Shutdown;
                }
            }
            tokio::select! {
                biased;
                _ = deferred(night.stop_at) => {
                    tracing::warn!("still looking for the devices: TuxRGB stops all the same");
                    return SessionEnd::Shutdown;
                }
                cmd = commands.recv(), if night.stop_at.is_none() => match cmd.map(|c| with_server(c, &config.mode)) {
                    // TuxRGB is going away without a word: its window's
                    // event loop is over (a logout or a shutdown that
                    // stopped the compositor before TuxRGB) or it crashed.
                    // The LEDs go dark all the same, as for a logout.
                    None => leave!(looking, false),
                    Some(BridgeCommand::Shutdown { turn_off: true }) => leave!(looking, true),
                    Some(BridgeCommand::Shutdown { turn_off: false }) => {
                        return SessionEnd::Shutdown;
                    }
                    Some(BridgeCommand::Blackout(done)) => {
                        night.falls(done);
                        black_all(&mut managed, pipeline.as_mut()).await;
                        managed.last_sent.clear();
                        managed.deferred_until = None;
                        if looking {
                            tracing::info!("the devices are being looked for: dark as they are found");
                            hurry(&mut rescanned, &mut last_full_check, &mut poll);
                        }
                    }
                    Some(BridgeCommand::Reapply) => {
                        night.over();
                        if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                        managed = match load(&client, config).await {
                            Ok(m) => m,
                            Err(e) => return SessionEnd::Lost(e),
                        };
                        last_print = fingerprint(&managed.group);
                        frames.mark_changed();
                    }
                    Some(BridgeCommand::Restart) => return SessionEnd::Restart,
                    Some(BridgeCommand::SetNetwork(n)) => {
                        let changed = *n != config.network;
                        config.network = *n;
                        if changed && matches!(config.mode, ServerMode::Embedded) {
                            tracing::info!("network lights changed: restarting the engine");
                            if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                            return SessionEnd::Restart;
                        }
                    }
                    Some(BridgeCommand::SetSmbusLighting(on)) => {
                        let changed = on != config.smbus;
                        config.smbus = on;
                        if changed && matches!(config.mode, ServerMode::Embedded) {
                            tracing::info!(?on, "RAM / SMBus lighting changed: restarting the engine");
                            if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                            return SessionEnd::Restart;
                        }
                    }
                    Some(BridgeCommand::SetMode(m)) => {
                        config.mode = m;
                        return SessionEnd::Restart;
                    }
                    Some(BridgeCommand::ResizeZones(list)) => {
                        if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                        for r in &list {
                            resize_zone(&managed.group, &r.device, r.zone, r.leds).await;
                        }
                        // The controller layout changed: read everything again.
                        managed = match load(&client, config).await {
                            Ok(m) => m,
                            Err(e) => return SessionEnd::Lost(e),
                        };
                        last_print = fingerprint(&managed.group);
                        publish_devices(&managed, config, protocol, server.label, send);
                        frames.mark_changed();
                        if night.dark {
                            black_all(&mut managed, pipeline.as_mut()).await;
                        }
                    }
                    Some(BridgeCommand::SetHardwareModes(h)) => {
                        config.hardware_modes = h;
                        if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                        managed = match load(&client, config).await {
                            Ok(m) => m,
                            Err(e) => return SessionEnd::Lost(e),
                        };
                        publish_devices(&managed, config, protocol, server.label, send);
                        frames.mark_changed();
                        if night.dark {
                            black_all(&mut managed, pipeline.as_mut()).await;
                        }
                    }
                    Some(BridgeCommand::SetGameMode(on)) => {
                        config.game_mode = on;
                        // Looked for at once (or stopped at once).
                        poll.reset_immediately();
                    }
                    Some(BridgeCommand::SetCalibration(c)) => {
                        managed.grades = Arc::new(Grades::build(&c, &config.device_brightness, &managed.group));
                        config.calibration = c;
                        // Everything is written again with the new table.
                        managed.last_sent.clear();
                        frames.mark_changed();
                    }
                    Some(BridgeCommand::SetDeviceBrightness(b)) => {
                        managed.grades = Arc::new(Grades::build(&config.calibration, &b, &managed.group));
                        config.device_brightness = b;
                        managed.last_sent.clear();
                        frames.mark_changed();
                    }
                    Some(BridgeCommand::SetDisabled(d)) => {
                        config.disabled = d;
                        if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                        managed = match load(&client, config).await {
                            Ok(m) => m,
                            Err(e) => return SessionEnd::Lost(e),
                        };
                        publish_devices(&managed, config, protocol, server.label, send);
                        frames.mark_changed();
                        if night.dark {
                            black_all(&mut managed, pipeline.as_mut()).await;
                        }
                    }
                    // One of the two, see `with_server`.
                    Some(BridgeCommand::SetUpAgain) => {}
                    Some(BridgeCommand::Rescan) => {
                        tracing::info!("the devices are looked for again");
                        if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                        if let Err(e) = client.rescan_devices().await {
                            tracing::warn!("rescan failed: {e}");
                        }
                        send.emit(BridgeEvent::Status(BridgeStatus::Detecting { seconds: 0 }));
                        rescanned = Some(Instant::now() + RESCAN_TIME);
                    }
                },
                ack = next_ack(&mut pipeline) => {
                    let Some(p) = pipeline.as_mut() else { continue };
                    let ack = match ack {
                        Some(Ok(a)) => a,
                        Some(Err(e)) => return SessionEnd::Lost(e.to_string()),
                        None => return SessionEnd::Lost("connexion des couleurs fermée".into()),
                    };
                    // This controller was busy when a newer frame came:
                    // it gets the latest colours now.
                    if p.acked(ack) && !night.dark && rescanned.is_none() {
                        let frame = frames.borrow().clone();
                        if let Err(e) = push_frame_pipe(&mut managed, p, &frame, Some(ack.controller_id), config.game_running).await {
                            return SessionEnd::Lost(e);
                        }
                    }
                }
                _ = deferred(rescanned) => {
                    rescanned = None;
                    managed = match load(&client, config).await {
                        Ok(m) => m,
                        Err(e) => return SessionEnd::Lost(e),
                    };
                    last_print = fingerprint(&managed.group);
                    publish_devices(&managed, config, protocol, server.label, send);
                    frames.mark_changed();
                    if night.dark {
                        black_all(&mut managed, pipeline.as_mut()).await;
                    }
                }
                _ = deferred(managed.deferred_until) => {
                    managed.deferred_until = None;
                    frames.mark_changed();
                }
                _ = list_announced(announced_list.as_deref()) => {
                    // At most one reload a second (each one sets the modes
                    // again, SMBus devices included) — except after a list
                    // that was still empty (connected before detection
                    // found anything, the usual case at start-up): no mode
                    // was set, the first devices are read at once.
                    let gap = if managed.group.is_empty() {
                        Duration::ZERO
                    } else {
                        LIST_MIN_GAP
                    };
                    let at = (Instant::now() + LIST_SETTLE).max(last_full_check + gap);
                    reload_at.get_or_insert(at);
                }
                _ = deferred(reload_at) => {
                    reload_at = None;
                    poll.reset_immediately();
                }
                changed = frames.changed(), if night.stop_at.is_none() => {
                    if changed.is_err() {
                        // The engine is gone: TuxRGB is closing (see the
                        // commands above).
                        leave!(looking, false);
                        continue;
                    }
                    let frame = frames.borrow_and_update().clone();
                    if night.dark || rescanned.is_some() {
                        continue;
                    }
                    // A game runs: at most 30 frames a second (the newest
                    // one is written when it is due).
                    if config.game_running {
                        if let Some(t) = last_game_push.filter(|t| t.elapsed() < GAME_FRAME) {
                            let due = t + GAME_FRAME;
                            managed.deferred_until =
                                Some(managed.deferred_until.map_or(due, |d| d.min(due)));
                            continue;
                        }
                        last_game_push = Some(Instant::now());
                    }
                    let game = config.game_running;
                    let pushed = match pipeline.as_mut() {
                        Some(p) => push_frame_pipe(&mut managed, p, &frame, None, game).await,
                        None => push_frame(&mut managed, &frame, protocol, game).await,
                    };
                    if let Err(e) = pushed {
                        return SessionEnd::Lost(e);
                    }
                    drop(frame);
                    // The server announced a new device list (hot-plug)
                    // while acknowledging the frame: reload now.
                    let announced = client.take_device_list_updated()
                        || pipeline.as_ref().is_some_and(|p| p.pipe.take_list_updated());
                    if announced {
                        poll.reset_immediately();
                    }
                }
                _ = poll.tick() => {
                    if rescanned.is_some() {
                        continue;
                    }
                    // Mode jeu: a game started or ended (only looked for
                    // when a bus device is driven).
                    let playing = config.game_mode
                        && managed.active.values().any(|t| t.bus)
                        && crate::game::playing();
                    if playing != config.game_running {
                        config.game_running = playing;
                        tracing::info!(playing, "game mode: I2C / SMBus devices {}", if playing { "left on their colour" } else { "driven again" });
                        send.emit(BridgeEvent::Game(playing));
                        if !playing {
                            frames.mark_changed();
                        }
                    }
                    // A program started (or closed) on the SMBus: the engine
                    // restarts without (or with) the RAM and SMBus boards.
                    if matches!(config.mode, ServerMode::Embedded) && config.smbus.any() {
                        let pid = SERVER_PID.load(Ordering::Relaxed);
                        let blocked = !crate::conflicts::smbus_users((pid != 0).then_some(pid)).is_empty();
                        if blocked != SMBUS_BLOCKED.load(Ordering::Relaxed) {
                            tracing::info!(blocked, "SMBus users changed: restarting the engine");
                            if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                            return SessionEnd::Restart;
                        }
                    }
                    // Detection runs in the background on the server: devices
                    // appear progressively. Poll quickly at first, then slowly.
                    let fast = session_start.elapsed() < Duration::from_secs(45);
                    if !fast && poll.period() < SLOW_POLL {
                        poll = tokio::time::interval(SLOW_POLL);
                        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        poll.tick().await;
                    }
                    // Cheap probe (controller ids) every tick; the full
                    // controller data only when it or the server says the
                    // list changed, and once a minute as a safety net.
                    // A controller that never acknowledges: the server is stuck.
                    if let Some(id) = pipeline.as_ref().and_then(Pipeline::stalled) {
                        return SessionEnd::Lost(format!(
                            "le serveur OpenRGB ne répond plus (contrôleur {id})"
                        ));
                    }
                    let announced = client.take_device_list_updated()
                        || pipeline.as_ref().is_some_and(|p| p.pipe.take_list_updated());
                    let probe = match probe_list(&mut client, protocol).await {
                        Ok(p) => p,
                        Err(e) => return SessionEnd::Lost(e),
                    };
                    let due = last_full_check.elapsed() >= FULL_CHECK;
                    if !announced && !due && probe == last_probe {
                        continue;
                    }
                    last_probe = probe;
                    last_full_check = Instant::now();
                    if matches!(config.mode, ServerMode::Embedded) {
                        server::trim_log(&config.log_path);
                    }
                    let fresh = match tokio::time::timeout(Duration::from_secs(5), client.get_all_controllers()).await {
                        Ok(Ok(g)) => fingerprint(&g),
                        Ok(Err(e)) => return SessionEnd::Lost(e.to_string()),
                        Err(_) => return SessionEnd::Lost("délai dépassé".into()),
                    };
                    if fresh != last_print {
                        tracing::info!(count = fresh.len(), "device list changed");
                        if let Some(p) = pipeline.as_mut() { p.drain(DRAIN).await; }
                        managed = match load(&client, config).await {
                            Ok(m) => m,
                            Err(e) => return SessionEnd::Lost(e),
                        };
                        last_print = fingerprint(&managed.group);
                        last_probe = probe_of(&managed.group, protocol);
                        publish_devices(&managed, config, protocol, server.label, send);
                        frames.mark_changed();
                        if night.dark {
                            black_all(&mut managed, pipeline.as_mut()).await;
                        }
                    }
                }
            }
        }
    })
}

/// The list of the devices is read as soon as possible: the system is going
/// down, or TuxRGB is.
fn hurry(
    rescanned: &mut Option<Instant>,
    last_full_check: &mut Instant,
    poll: &mut tokio::time::Interval,
) {
    match rescanned {
        // (The server has just been asked: it forgets the old ones first.)
        Some(at) => *at = (*at).min(Instant::now() + Duration::from_millis(100)),
        None => {
            if let Some(t) = last_full_check.checked_sub(FULL_CHECK) {
                *last_full_check = t;
            }
            poll.reset_immediately();
        }
    }
}

/// Resizes one zone of the controller identified by `device`.
async fn resize_zone(group: &ControllerGroup, device: &DeviceKey, zone: usize, leds: usize) {
    let Some(c) = group.iter().find(|c| device_key(c) == *device) else {
        tracing::warn!("resize: device {device:?} not found");
        return;
    };
    let Ok(z) = c.get_zone(zone) else {
        tracing::warn!("resize: {} has no zone {zone}", c.name());
        return;
    };
    let size = leds.clamp(z.leds_min(), z.leds_max());
    tracing::info!(
        "{} / {}: {} -> {size} LED",
        c.name(),
        z.name(),
        z.num_leds()
    );
    match tokio::time::timeout(Duration::from_secs(5), z.resize(size)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!("resize refused: {e}"),
        Err(_) => tracing::warn!("resize: no answer from OpenRGB"),
    }
}

/// Loads every controller and switches the managed ones to a software
/// controllable mode (Direct, Custom or Static – OpenRGB's own order).
fn load<'a>(
    client: &'a OpenRgbClient,
    config: &'a BridgeConfig,
) -> BoxFut<'a, Result<Managed, String>> {
    Box::pin(async move {
        let group = tokio::time::timeout(Duration::from_secs(20), client.get_all_controllers())
            .await
            .map_err(|_| "délai dépassé pendant la lecture des périphériques".to_owned())?
            .map_err(|e| e.to_string())?;
        let mut active = BTreeMap::new();
        let mut hardware = BTreeMap::new();
        for c in group.iter() {
            let key = device_key(c);
            log_controller(c);
            if config.disabled.contains(&key) || c.num_leds() == 0 {
                continue;
            }
            // Left to one of its own effects: set it once, send no colours.
            if let Some(wanted) = config.hardware_modes.get(&key)
                && let Some(mode) = c
                    .modes()
                    .iter()
                    .find(|m| m.name().eq_ignore_ascii_case(wanted))
                    .cloned()
            {
                let applied = AssertUnwindSafe(tokio::time::timeout(
                    Duration::from_secs(3),
                    c.apply_mode(&mode),
                ))
                .catch_unwind()
                .await;
                match applied {
                    Ok(Ok(Ok(()))) => {
                        tracing::info!("{}: hardware effect \"{}\"", c.name(), mode.name());
                        let direct = c.controllable_mode().cloned().map(|m| {
                            let mut data = m;
                            if let Some(max) = data.brightness_max() {
                                data.set_brightness(max);
                            }
                            let drive = if data.color_mode() == ColorMode::ModeSpecific
                                && !data.colors().is_empty()
                            {
                                Drive::ModeColor {
                                    mode: data.clone(),
                                    last: None,
                                }
                            } else {
                                Drive::PerLed
                            };
                            DirectMode { mode: data, drive }
                        });
                        hardware.insert(
                            c.id() as u32,
                            HardwareTarget {
                                mode: mode.name().to_owned(),
                                leds: c.num_leds(),
                                direct,
                            },
                        );
                        continue;
                    }
                    Ok(Ok(Err(e))) => {
                        tracing::warn!("{}: mode {} refused: {e}", c.name(), mode.name())
                    }
                    Ok(Err(_)) => tracing::warn!("{}: mode {}: no answer", c.name(), mode.name()),
                    Err(_) => tracing::warn!("{}: invalid mode data, skipped", c.name()),
                }
                // Not applied: TuxRGB drives it as usual.
            }
            let Some(mode) = c.controllable_mode().cloned() else {
                continue;
            };
            // `set_controllable_mode` can panic on malformed controller data;
            // isolate it so one exotic device cannot break the session.
            let r = AssertUnwindSafe(c.set_controllable_mode())
                .catch_unwind()
                .await;
            match r {
                Ok(Ok(())) => {
                    let drive = if mode.color_mode() == ColorMode::ModeSpecific
                        && !mode.colors().is_empty()
                    {
                        let mut mode = mode;
                        if let Some(max) = mode.brightness_max() {
                            mode.set_brightness(max);
                        }
                        Drive::ModeColor { mode, last: None }
                    } else {
                        Drive::PerLed
                    };
                    let pace = crate::network::min_interval(c.description())
                        .or_else(|| on_smbus(c.location()).then_some(SMBUS_INTERVAL))
                        .map(|d| (d, None));
                    if let Some((d, _)) = pace {
                        tracing::info!(
                            "{}: at most one update every {} ms (slow light or SMBus)",
                            c.name(),
                            d.as_millis()
                        );
                    }
                    active.insert(
                        c.id() as u32,
                        Target {
                            drive,
                            leds: c.num_leds(),
                            pace,
                            bus: on_smbus(c.location()),
                        },
                    );
                }
                Ok(Err(e)) => tracing::warn!("{}: mode {} refused: {e}", c.name(), mode.name()),
                Err(_) => tracing::warn!("{}: invalid mode data, skipped", c.name()),
            }
        }
        let grades = Arc::new(Grades::build(
            &config.calibration,
            &config.device_brightness,
            &group,
        ));
        Ok(Managed {
            group,
            active,
            hardware,
            last_sent: Vec::new(),
            scratch: Vec::new(),
            deferred_until: None,
            pending: Vec::new(),
            grades,
        })
    })
}

fn fingerprint(group: &ControllerGroup) -> Vec<(usize, String, usize)> {
    group
        .iter()
        .map(|c| {
            (
                c.id(),
                format!("{}|{}", c.name(), c.location()),
                c.num_leds(),
            )
        })
        .collect()
}

/// One line per controller and zone in the log (helps hardware reports).
fn log_controller(c: &Controller) {
    let mode = c
        .controllable_mode()
        .map(|m| format!("{} ({:?})", m.name(), m.color_mode()))
        .unwrap_or_else(|| "aucun mode pilotable".into());
    tracing::info!(
        "controller {} \"{}\" [{}] {:?} at {} – {} LED – mode {mode}",
        c.id(),
        c.name(),
        c.vendor(),
        c.device_type(),
        c.location(),
        c.num_leds()
    );
    for z in c.get_all_zones() {
        tracing::info!(
            "  zone {} \"{}\" {:?}: {} LED (min {}, max {})",
            z.zone_id(),
            z.name(),
            z.zone_type(),
            z.num_leds(),
            z.leds_min(),
            z.leds_max()
        );
    }
}

fn can_drive(c: &Controller) -> bool {
    c.num_leds() > 0 && c.controllable_mode().is_some()
}

fn device_key(c: &Controller) -> DeviceKey {
    DeviceKey::new(c.vendor(), c.name(), c.location(), c.serial())
}

fn convert(c: &Controller, managed: &Managed) -> DeviceInfo {
    let zones = c
        .get_all_zones()
        .map(|z| ZoneInfo {
            name: z.name().to_owned(),
            kind: match z.zone_type() {
                ZoneType::Single => ZoneKind::Single,
                ZoneType::Linear | ZoneType::Segmented => ZoneKind::Linear,
                ZoneType::LinearLoop => ZoneKind::Ring,
                ZoneType::Matrix | ZoneType::MatrixLoopX | ZoneType::MatrixLoopY => {
                    ZoneKind::Matrix
                }
            },
            led_count: z.num_leds(),
            matrix_map: z.matrix_map().and_then(|(w, h, cells)| {
                MatrixMap::new(
                    w,
                    h,
                    cells.into_iter().map(|c| c.map(|c| c as u32)).collect(),
                )
            }),
            matrix: z.matrix_map().map(|(w, h, _)| (w, h)),
            leds_min: z.leds_min(),
            leds_max: z.leds_max(),
            segments: z.segment_sizes(),
        })
        .collect();
    let id = c.id() as u32;
    let mode = c.controllable_mode();
    // The controller's own effects: everything but the modes TuxRGB drives
    // it with.
    let hardware_modes: Vec<String> = c
        .modes()
        .iter()
        .map(|m| m.name())
        .filter(|n| {
            !["direct", "custom"]
                .iter()
                .any(|d| n.eq_ignore_ascii_case(d))
                && mode.is_none_or(|m| !m.name().eq_ignore_ascii_case(n))
        })
        .map(str::to_owned)
        .collect();
    DeviceInfo {
        id: c.id() as u32,
        key: device_key(c),
        name: c.name().to_owned(),
        vendor: c.vendor().to_owned(),
        description: c.description().to_owned(),
        location: c.location().to_owned(),
        serial: c.serial().to_owned(),
        kind: match c.device_type() {
            DeviceType::Motherboard => DeviceKind::Motherboard,
            DeviceType::DRam => DeviceKind::Dram,
            DeviceType::Gpu => DeviceKind::Gpu,
            DeviceType::Cooler => DeviceKind::Cooler,
            DeviceType::LEDStrip => DeviceKind::LedStrip,
            DeviceType::Keyboard => DeviceKind::Keyboard,
            DeviceType::Mouse => DeviceKind::Mouse,
            DeviceType::MouseMat => DeviceKind::MouseMat,
            DeviceType::Headset => DeviceKind::Headset,
            DeviceType::HeadsetStand => DeviceKind::HeadsetStand,
            DeviceType::Gamepad => DeviceKind::Gamepad,
            DeviceType::Light => DeviceKind::Light,
            DeviceType::Speaker => DeviceKind::Speaker,
            DeviceType::Virtual => DeviceKind::Virtual,
            DeviceType::Storage => DeviceKind::Storage,
            DeviceType::Case => DeviceKind::Case,
            DeviceType::Microphone => DeviceKind::Microphone,
            DeviceType::Accessory => DeviceKind::Accessory,
            DeviceType::Keypad => DeviceKind::Keypad,
            DeviceType::Laptop => DeviceKind::Laptop,
            DeviceType::Monitor => DeviceKind::Monitor,
            DeviceType::Unknown => DeviceKind::Unknown,
        },
        zones,
        led_count: c.num_leds(),
        controllable: managed.active.contains_key(&id) || can_drive(c),
        single_color: match managed.active.get(&id).map(|t| &t.drive) {
            Some(Drive::ModeColor { .. }) => true,
            Some(Drive::PerLed) => false,
            None => mode.is_some_and(|m| m.color_mode() == ColorMode::ModeSpecific),
        },
        mode: mode.map(|m| m.name().to_owned()).unwrap_or_default(),
        is_virtual: false,
        hardware_modes,
        hardware_mode: managed.hardware.get(&id).map(|h| h.mode.clone()),
        led_names: c.led_iter().map(|l| l.name().to_owned()).collect(),
    }
}

fn publish_devices(
    managed: &Managed,
    config: &BridgeConfig,
    protocol: u32,
    server_label: &str,
    send: &Emitter,
) {
    let devices: Vec<DeviceInfo> = managed.group.iter().map(|c| convert(c, managed)).collect();
    let controllable = devices
        .iter()
        .filter(|d| d.controllable && !config.disabled.contains(&d.key))
        .count();
    send.emit(BridgeEvent::Status(BridgeStatus::Connected {
        devices: devices.len(),
        controllable,
        protocol,
        server: server_label.to_owned(),
    }));
    send.emit(BridgeEvent::Devices(devices));
}

fn push_frame<'a>(
    managed: &'a mut Managed,
    frame: &'a Frame,
    protocol: u32,
    game: bool,
) -> BoxFut<'a, Result<(), String>> {
    Box::pin(async move {
        // No allocation per frame: the devices to write are noted by index
        // in a reused list, their colours are converted while being sent
        // and copied into the reused `last_sent` buffers once written.
        let mut pending = std::mem::take(&mut managed.pending);
        pending.clear();
        let grades = managed.grades.clone();
        let scale = grades.common.scale(frame.level);
        let to_color =
            |id: u32, c: Rgb| to_color(grades.of(id).apply(c, grades.scale_of(id, scale)));
        let mut mode_updates: Option<Vec<(u32, openrgb2::Color)>> = None;
        for (index, dev) in frame.devices.iter().enumerate() {
            let Some(target) = managed.active.get(&dev.id) else {
                continue;
            };
            if dev.colors.len() != target.leds {
                // Built for another layout of this device: the GUI sends a
                // matching scene right after the device list update.
                continue;
            }
            if held_for_game(game, target, frame.level, &dev.colors) {
                continue;
            }
            if let Drive::ModeColor { mode, last } = &target.drive {
                let avg = to_color(dev.id, average(&dev.colors));
                if mode.colors().first() != Some(&avg) {
                    match last.filter(|t| t.elapsed() < MODE_COLOR_INTERVAL) {
                        None => mode_updates.get_or_insert_default().push((dev.id, avg)),
                        Some(t) => {
                            let due = t + MODE_COLOR_INTERVAL;
                            managed.deferred_until =
                                Some(managed.deferred_until.map_or(due, |d| d.min(due)));
                        }
                    }
                }
                continue;
            }
            // Skip devices whose colours did not change since the last frame.
            let grade = grades.of(dev.id);
            let scale = grades.scale_of(dev.id, scale);
            let unchanged = managed
                .last_sent
                .iter()
                .find(|(id, _)| *id == dev.id)
                .is_some_and(|(_, prev)| {
                    prev.len() == dev.colors.len()
                        && prev
                            .iter()
                            .zip(&dev.colors)
                            .all(|(p, c)| *p == self::to_color(grade.apply(*c, scale)))
                });
            if unchanged {
                continue;
            }
            match target.held_until() {
                Some(due) => {
                    managed.deferred_until =
                        Some(managed.deferred_until.map_or(due, |d| d.min(due)));
                }
                None => pending.push(index),
            }
        }
        // Single-colour devices: write the mode colour.
        for (id, color) in mode_updates.into_iter().flatten() {
            let Some(Target {
                drive: Drive::ModeColor { mode, last },
                ..
            }) = managed.active.get_mut(&id)
            else {
                continue;
            };
            mode.set_colors(&[color]);
            *last = Some(Instant::now());
            let Some(c) = managed.group.iter().find(|c| c.id() as u32 == id) else {
                continue;
            };
            match tokio::time::timeout(Duration::from_secs(2), c.apply_mode(mode)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(e.to_string()),
                Err(_) => return Err("le serveur OpenRGB ne répond plus".into()),
            }
        }
        if pending.is_empty() {
            managed.pending = pending;
            return Ok(());
        }
        let colors_of = |i: usize| {
            let id = frame.devices[i].id;
            frame.devices[i]
                .colors
                .iter()
                .map(move |c| to_color(id, *c))
        };
        let result = if protocol >= 6 {
            // Protocol v6 acknowledges every packet: pipeline them in one batch.
            let mut cmd = managed.group.cmd();
            for &i in &pending {
                let id = frame.devices[i].id;
                if let Err(e) = cmd.set_controller_leds(id as usize, colors_of(i)) {
                    tracing::debug!("skip controller {id}: {e}");
                }
            }
            tokio::time::timeout(Duration::from_secs(2), cmd.execute()).await
        } else {
            // Older servers do not acknowledge; send controller by controller.
            let group = &managed.group;
            tokio::time::timeout(Duration::from_secs(2), async {
                for &i in &pending {
                    let id = frame.devices[i].id;
                    if let Some(c) = group.iter().find(|c| c.id() as u32 == id) {
                        c.set_leds(colors_of(i).collect::<Vec<_>>()).await?;
                    }
                }
                Ok(())
            })
            .await
        };
        let outcome = match result {
            Ok(Ok(())) => {
                for &i in &pending {
                    let dev = &frame.devices[i];
                    if let Some(t) = managed.active.get_mut(&dev.id) {
                        t.sent();
                    }
                    match managed.last_sent.iter_mut().find(|(id, _)| *id == dev.id) {
                        Some((_, slot)) => {
                            slot.clear();
                            slot.extend(colors_of(i));
                        }
                        None => managed.last_sent.push((dev.id, colors_of(i).collect())),
                    }
                }
                Ok(())
            }
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("le serveur OpenRGB ne répond plus".into()),
        };
        managed.pending = pending;
        outcome
    })
}

/// Average colour of a device (single-colour controllers).
fn average(colors: &[Rgb]) -> Rgb {
    if colors.is_empty() {
        return Rgb::BLACK;
    }
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for c in colors {
        r += c.r as u32;
        g += c.g as u32;
        b += c.b as u32;
    }
    let n = colors.len() as u32;
    Rgb::new((r / n) as u8, (g / n) as u8, (b / n) as u8)
}

#[inline]
fn to_color(c: Rgb) -> openrgb2::Color {
    openrgb2::Color {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> BridgeConfig {
        BridgeConfig {
            mode: ServerMode::Embedded,
            openrgb_config_dir: PathBuf::new(),
            log_path: PathBuf::new(),
            client_name: "TuxRGB".into(),
            disabled: BTreeSet::new(),
            hardware_modes: BTreeMap::new(),
            network: Default::default(),
            smbus: SmbusLighting::OFF,
            calibration: Default::default(),
            device_brightness: BTreeMap::new(),
            game_mode: false,
            game_running: false,
        }
    }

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

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn commands_are_read_during_a_pause() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut config = config();
        let mut night = Night::default();
        let minute = Duration::from_secs(60);
        assert_eq!(
            pause(&mut config, &mut night, &mut rx, minute).await,
            Pause::Over
        );
        // Kept for the next start, the wait goes on.
        tx.send(BridgeCommand::SetGameMode(true)).unwrap();
        assert_eq!(
            pause(&mut config, &mut night, &mut rx, minute).await,
            Pause::Over
        );
        assert!(config.game_mode);
        // The system goes down without an engine: it does not wait, and an
        // engine that starts all the same finds the LEDs to be dark.
        let told = Arc::new(tokio::sync::Notify::new());
        tx.send(BridgeCommand::Blackout(Some(told.clone())))
            .unwrap();
        assert_eq!(
            pause(&mut config, &mut night, &mut rx, minute).await,
            Pause::Over
        );
        tokio::time::timeout(Duration::from_millis(1), told.notified())
            .await
            .expect("told");
        assert!(night.dark && night.waiting.is_empty());
        // Back from sleep.
        tx.send(BridgeCommand::Reapply).unwrap();
        assert_eq!(
            pause(&mut config, &mut night, &mut rx, minute).await,
            Pause::Over
        );
        assert!(!night.dark);
        tx.send(BridgeCommand::Restart).unwrap();
        assert_eq!(
            pause(&mut config, &mut night, &mut rx, minute).await,
            Pause::Again
        );
        tx.send(BridgeCommand::Shutdown { turn_off: true }).unwrap();
        assert_eq!(
            pause(&mut config, &mut night, &mut rx, minute).await,
            Pause::Stop
        );
        drop(tx);
        assert_eq!(
            pause(&mut config, &mut night, &mut rx, minute).await,
            Pause::Stop
        );
    }
}
