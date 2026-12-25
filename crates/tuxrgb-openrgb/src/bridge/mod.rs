//! Async bridge between the effect engine and the OpenRGB SDK server.
//!
//! * here: its thread, the server it starts (or joins), and what goes on from
//!   one connection to the next;
//! * [`session`]: one connection, from the first list of devices to its end;
//! * [`devices`]: the controllers, how each is driven, and what the interface
//!   knows of them;
//! * [`colors`]: the colours on their way to the controllers;
//! * [`trouble`]: a server that crashes, or says nothing.

mod colors;
mod devices;
mod session;
mod trouble;

pub use crate::detectors::SmbusLighting;
pub use colors::BLACKOUT_BUDGET;

use crate::locate::{self, Origin};
use crate::server::{self, EmbeddedServer};
use futures::FutureExt;
use openrgb2::OpenRgbClient;
use session::SessionEnd;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use trouble::Trouble;
use tuxrgb_core::engine::Frame;
use tuxrgb_core::i18n::{fill, tr};
use tuxrgb_core::signal::lock;
use tuxrgb_core::{DeviceInfo, DeviceKey};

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

/// What a setting that has just been kept asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// It is the same as before.
    Nothing,
    /// The embedded server only reads it when it starts.
    Server,
    /// Controllers driven in another way, or not any more.
    Modes,
    /// Colours corrected in another way.
    Colors,
    /// Games looked for, or not any more.
    Game,
}

impl BridgeConfig {
    /// Keeps a setting. Any other command comes back.
    fn keep(&mut self, command: BridgeCommand) -> Result<Change, BridgeCommand> {
        let embedded = matches!(self.mode, ServerMode::Embedded);
        let read_at_start = |changed| {
            if changed && embedded {
                Change::Server
            } else {
                Change::Nothing
            }
        };
        Ok(match command {
            BridgeCommand::SetMode(mode) => {
                self.mode = mode;
                Change::Server
            }
            BridgeCommand::SetNetwork(lights) => {
                let before = std::mem::replace(&mut self.network, *lights);
                read_at_start(before != self.network)
            }
            BridgeCommand::SetSmbusLighting(on) => {
                let before = std::mem::replace(&mut self.smbus, on);
                read_at_start(before != self.smbus)
            }
            BridgeCommand::SetDisabled(devices) => {
                self.disabled = devices;
                Change::Modes
            }
            BridgeCommand::SetHardwareModes(modes) => {
                self.hardware_modes = modes;
                Change::Modes
            }
            BridgeCommand::SetCalibration(calibration) => {
                self.calibration = calibration;
                Change::Colors
            }
            BridgeCommand::SetDeviceBrightness(brightness) => {
                self.device_brightness = brightness;
                Change::Colors
            }
            BridgeCommand::SetGameMode(on) => {
                self.game_mode = on;
                Change::Game
            }
            other => return Err(other),
        })
    }
}

/// Starts the bridge on a dedicated I/O thread ("tuxrgb-openrgb") with its
/// own single-threaded Tokio runtime: device I/O never competes with the GUI
/// executor, and a stuck device cannot freeze the interface.
pub fn spawn_thread(
    config: BridgeConfig,
    frames: watch::Receiver<Arc<Frame>>,
    commands: mpsc::UnboundedReceiver<BridgeCommand>,
    events: mpsc::UnboundedSender<BridgeEvent>,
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
            rt.block_on(Bridge::new(config, frames, commands, events).run());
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
        *lock(&RUNNING.0) += 1;
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut n = lock(&RUNNING.0);
        *n = n.saturating_sub(1);
        RUNNING.1.notify_all();
    }
}

/// Waits, at most `timeout`, until every bridge thread has ended: its LEDs
/// turned off if TuxRGB went away without a word (see [`Bridge::run`]) and its
/// OpenRGB server stopped. `true` if none is left.
///
/// For the end of the process: once the window's event loop is over (a
/// normal quit, or a compositor that went away first at a logout or a
/// shutdown), the process would otherwise exit right away and take the
/// bridge thread with it, the LEDs left on.
pub fn wait_stopped(timeout: Duration) -> bool {
    let n = lock(&RUNNING.0);
    if *n > 0 {
        tracing::info!(bridges = *n, "waiting for the LEDs to be turned off");
    }
    let (n, _) = RUNNING
        .1
        .wait_timeout_while(n, timeout, |n| *n > 0)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *n == 0
}

/// Where the server of a session is, and the token it wants.
struct Endpoint {
    host: String,
    port: u16,
    /// TuxRGB's own server accepts only clients that send its token (4.6.2,
    /// see [`EmbeddedServer::token`]); someone else's gets none.
    token: Option<String>,
    /// Its name for the interface.
    label: String,
}

impl Endpoint {
    fn address(&self) -> (&str, u16) {
        (&self.host, self.port)
    }
}

/// How a pause ended.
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

/// What comes after a server, a connection or a session.
enum Next {
    Again,
    Stop,
}

impl From<Pause> for Next {
    fn from(pause: Pause) -> Self {
        match pause {
            Pause::Over | Pause::Again => Next::Again,
            Pause::Stop => Next::Stop,
        }
    }
}

struct Bridge {
    config: BridgeConfig,
    frames: watch::Receiver<Arc<Frame>>,
    commands: mpsc::UnboundedReceiver<BridgeCommand>,
    events: mpsc::UnboundedSender<BridgeEvent>,
    server: Option<EmbeddedServer>,
    /// It was started without its SMBus detectors because another program
    /// used the bus (see [`crate::conflicts`]).
    smbus_blocked: bool,
    trouble: Trouble,
    night: Night,
}

impl Bridge {
    fn new(
        config: BridgeConfig,
        frames: watch::Receiver<Arc<Frame>>,
        commands: mpsc::UnboundedReceiver<BridgeCommand>,
        events: mpsc::UnboundedSender<BridgeEvent>,
    ) -> Self {
        Self {
            config,
            frames,
            commands,
            events,
            server: None,
            smbus_blocked: false,
            trouble: Trouble::default(),
            night: Night::default(),
        }
    }

    fn say(&self, event: BridgeEvent) {
        let _ = self.events.send(event);
    }

    fn status(&self, status: BridgeStatus) {
        self.say(BridgeEvent::Status(status));
    }

    /// Runs until [`BridgeCommand::Shutdown`] or until every sender is
    /// dropped (TuxRGB going away without a word: the LEDs are turned off
    /// first).
    async fn run(mut self) {
        self.status(BridgeStatus::Starting);
        loop {
            LOOKING.store(true, Ordering::Relaxed);
            match self.once().await {
                Next::Again => {}
                Next::Stop => break,
            }
        }
        LOOKING.store(false, Ordering::Relaxed);
        self.night.told();
        self.server = None;
        self.status(BridgeStatus::Stopped);
    }

    /// A server, a connection to it, and a session for as long as it lasts.
    async fn once(&mut self) -> Next {
        if self.night.stop_at.is_some_and(|t| Instant::now() >= t) {
            return Next::Stop;
        }
        let server = match self.join_server().await {
            Ok(server) => server,
            Err(next) => return next,
        };
        let client = match self.connect(&server).await {
            Ok(client) => client,
            Err(next) => return next,
        };
        let connected = Instant::now();
        let session = AssertUnwindSafe(session::run(self, client, &server));
        match session.catch_unwind().await {
            Ok(SessionEnd::Shutdown) => Next::Stop,
            Ok(SessionEnd::Restart) => {
                self.server = None;
                Next::Again
            }
            Ok(SessionEnd::Lost(reason)) => {
                tracing::warn!("OpenRGB connection lost: {reason}");
                self.status(BridgeStatus::Reconnecting(reason));
                self.trouble.session_ended(connected.elapsed());
                if self.server.is_some() && self.trouble.silent_too_long() {
                    tracing::warn!("OpenRGB runs but no session works: starting it again");
                    self.server = None;
                }
                if self.night.stop_at.is_some() {
                    return Next::Again;
                }
                let pause = self.pause(Duration::from_secs(1)).await;
                if pause == Pause::Again {
                    self.server = None;
                }
                pause.into()
            }
            Err(_) => {
                tracing::error!("panic inside the OpenRGB session, restarting it");
                let what = tr("erreur interne du client SDK").to_owned();
                self.status(BridgeStatus::Reconnecting(what));
                tokio::time::sleep(Duration::from_secs(2)).await;
                Next::Again
            }
        }
    }

    /// The server to talk to: the one the user chose, or TuxRGB's own, which
    /// is started if it does not run.
    async fn join_server(&mut self) -> Result<Endpoint, Next> {
        if let ServerMode::External { host, port } = &self.config.mode {
            return Ok(Endpoint {
                host: host.clone(),
                port: *port,
                token: None,
                label: format!("externe {host}:{port}"),
            });
        }
        if let Some(old) = self.server.take_if(|s| !s.is_running()) {
            // It ended by itself. Started again at once the first time, then
            // less and less often: every start looks for the hardware again.
            let tail = old.log_tail(8);
            drop(old);
            let wait = self.trouble.crashed();
            tracing::warn!(
                again_in = wait.as_secs(),
                "embedded OpenRGB server exited:\n{tail}"
            );
            let what = fill(tr("Le moteur OpenRGB s'est arrêté.\n{}"), &[&tail]);
            self.status(BridgeStatus::Error(what));
            return Err(if self.night.stop_at.is_some() {
                Next::Stop
            } else {
                self.pause(wait).await.into()
            });
        }
        if self.server.is_none() {
            self.start_server().await?;
        }
        let server = self.server.as_ref().ok_or(Next::Again)?;
        let origin = if server.binary.starts_with("/usr/bin") {
            "système"
        } else {
            "embarqué"
        };
        Ok(Endpoint {
            host: "127.0.0.1".to_owned(),
            port: server.port,
            token: server.token.clone(),
            label: format!("{} {origin}", crate::OPENRGB_LABEL),
        })
    }

    async fn start_server(&mut self) -> Result<(), Next> {
        // Another program on the SMBus: RAM and SMBus motherboards left alone
        // for now.
        let blockers = if self.config.smbus.any() {
            crate::conflicts::smbus_users(None)
        } else {
            Vec::new()
        };
        self.smbus_blocked = !blockers.is_empty();
        let smbus = if self.smbus_blocked {
            tracing::warn!(
                ?blockers,
                "another program uses the SMBus: RAM and SMBus motherboards left alone"
            );
            SmbusLighting::OFF
        } else {
            self.config.smbus
        };
        let names = blockers.into_iter().map(str::to_owned).collect();
        self.say(BridgeEvent::SmbusBlocked(names));
        match spawn_embedded(&self.config, smbus) {
            Ok(server) => {
                self.trouble.started();
                self.server = Some(server);
                Ok(())
            }
            Err(status) => {
                self.status(status);
                Err(self.nothing_to_run(Duration::from_secs(30)).await)
            }
        }
    }

    /// Without an engine: tried again after `wait`, or once something that
    /// may help has changed.
    async fn nothing_to_run(&mut self, wait: Duration) -> Next {
        if self.night.stop_at.is_some() {
            return Next::Stop;
        }
        self.pause(wait).await.into()
    }

    /// Connects (the server opens its port while detection still runs).
    async fn connect(&mut self, server: &Endpoint) -> Result<OpenRgbClient, Next> {
        let started = Instant::now();
        let mut shown_seconds = None;
        loop {
            let token = server.token.as_deref();
            let connection = OpenRgbClient::connect_to_with_token(server.address(), 6, token);
            match tokio::time::timeout(Duration::from_secs(3), connection).await {
                Ok(Ok(client)) => return Ok(client),
                Ok(Err(e)) => tracing::debug!("connect: {e}"),
                Err(_) => tracing::debug!("connect: timeout"),
            }
            if let Some(s) = self.server.as_mut()
                && !s.is_running()
            {
                // A library missing on the system: trying again every 3 s
                // changes nothing, the user has to install it.
                if let Some(lib) = server::missing_library(&s.log_tail(6)) {
                    tracing::warn!(%lib, "OpenRGB cannot start: library missing on this system");
                    self.status(BridgeStatus::MissingLibrary(lib));
                    self.server = None;
                    return Err(self.nothing_to_run(Duration::from_secs(60)).await);
                }
                // (Said, and started again, by `join_server`.)
                return Err(Next::Again);
            }
            if self.server.is_some() && self.trouble.silent_too_long() {
                tracing::warn!("OpenRGB runs but does not answer: starting it again");
                self.server = None;
                return Err(Next::Again);
            }
            let seconds = started.elapsed().as_secs() as u32;
            if shown_seconds.replace(seconds) != Some(seconds) {
                self.status(BridgeStatus::Detecting { seconds });
            }
            // The embedded server opens its port within a few hundred
            // milliseconds: asked again quickly at first (the LEDs light up
            // sooner at login), then calmly.
            let wait = if started.elapsed() < Duration::from_secs(3) {
                Duration::from_millis(100)
            } else {
                Duration::from_millis(500)
            };
            let command = tokio::select! {
                () = tokio::time::sleep(wait) => continue,
                () = until(self.night.stop_at) => return Err(Next::Stop),
                command = self.commands.recv(), if self.night.stop_at.is_none() => command,
            };
            match command {
                // The LEDs may be lit since before (the engine was started
                // again, for a new setting): it is waited for.
                None | Some(BridgeCommand::Shutdown { turn_off: true }) => self.night.last(),
                Some(BridgeCommand::Shutdown { turn_off: false }) => return Err(Next::Stop),
                Some(command) => match self.config.keep(command) {
                    Ok(Change::Server) | Err(BridgeCommand::Restart) => {
                        self.server = None;
                        return Err(Next::Again);
                    }
                    Err(BridgeCommand::Blackout(done)) => self.night.falls(done),
                    Err(BridgeCommand::Reapply) => self.night.over(),
                    _ => {}
                },
            }
        }
    }

    /// Waits without an engine, the commands still read: settings are kept
    /// for the next start; a blackout is answered at once (no LED is driven,
    /// the system must not wait) and kept as well.
    async fn pause(&mut self, wait: Duration) -> Pause {
        let end = tokio::time::Instant::now() + wait;
        LOOKING.store(false, Ordering::Relaxed);
        self.night.told();
        loop {
            let command = match tokio::time::timeout_at(end, self.commands.recv()).await {
                Ok(None | Some(BridgeCommand::Shutdown { .. })) => return Pause::Stop,
                Ok(Some(command)) => command,
                Err(_) => return Pause::Over,
            };
            match self.config.keep(command) {
                Ok(Change::Server) | Err(BridgeCommand::Restart | BridgeCommand::Rescan) => {
                    return Pause::Again;
                }
                Err(BridgeCommand::Blackout(done)) => {
                    self.night.falls(done);
                    self.night.told();
                }
                Err(BridgeCommand::Reapply) => self.night.over(),
                _ => {}
            }
        }
    }
}

/// Waits until `at`; for ever without one.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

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
    .map_err(|e| BridgeStatus::Error(fill(tr("Impossible de démarrer OpenRGB : {}"), &[&e])))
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

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn commands_are_read_during_a_pause() {
        let (tx, commands) = mpsc::unbounded_channel();
        let (events, _) = mpsc::unbounded_channel();
        let (_, frames) = watch::channel(Arc::default());
        let mut bridge = Bridge::new(config(), frames, commands, events);
        let minute = Duration::from_secs(60);
        assert_eq!(bridge.pause(minute).await, Pause::Over);
        // Kept for the next start, the wait goes on.
        tx.send(BridgeCommand::SetGameMode(true)).unwrap();
        tx.send(BridgeCommand::SetNetwork(Box::default())).unwrap();
        assert_eq!(bridge.pause(minute).await, Pause::Over);
        assert!(bridge.config.game_mode);
        // The system goes down without an engine: it does not wait, and an
        // engine that starts all the same finds the LEDs to be dark.
        let told = Arc::new(tokio::sync::Notify::new());
        tx.send(BridgeCommand::Blackout(Some(told.clone())))
            .unwrap();
        assert_eq!(bridge.pause(minute).await, Pause::Over);
        tokio::time::timeout(Duration::from_millis(1), told.notified())
            .await
            .expect("told");
        assert!(bridge.night.dark && bridge.night.waiting.is_empty());
        // Back from sleep.
        tx.send(BridgeCommand::Reapply).unwrap();
        assert_eq!(bridge.pause(minute).await, Pause::Over);
        assert!(!bridge.night.dark);
        // What may help: started again without waiting any longer.
        let ram = SmbusLighting {
            ram: true,
            motherboard: false,
        };
        for helps in [
            BridgeCommand::Restart,
            BridgeCommand::Rescan,
            BridgeCommand::SetSmbusLighting(ram),
            BridgeCommand::SetMode(ServerMode::Embedded),
        ] {
            tx.send(helps).unwrap();
            assert_eq!(bridge.pause(minute).await, Pause::Again);
        }
        tx.send(BridgeCommand::Shutdown { turn_off: true }).unwrap();
        assert_eq!(bridge.pause(minute).await, Pause::Stop);
        drop(tx);
        assert_eq!(bridge.pause(minute).await, Pause::Stop);
    }
}
