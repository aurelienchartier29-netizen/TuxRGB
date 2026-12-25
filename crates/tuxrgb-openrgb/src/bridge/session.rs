//! One connection to the server, from the first list of devices to its end.

use super::colors::{self, GAME_FRAME, Pipeline};
use super::devices::{self, Managed};
use super::{
    Bridge, BridgeCommand, BridgeEvent, BridgeStatus, Change, Endpoint, LOOKING, ServerMode, until,
};
use crate::server::EmbeddedServer;
use openrgb2::{ControllerGroup, OpenRgbClient};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::time::{Interval, MissedTickBehavior};
use tuxrgb_core::DeviceInfo;
use tuxrgb_core::engine::Frame;
use tuxrgb_core::i18n::{fill, tr};

/// How a session ended.
pub(super) enum SessionEnd {
    /// TuxRGB stops.
    Shutdown,
    /// To be started again, with the new settings.
    Restart,
    Lost(String),
}

/// One step of a session, or its end.
type Step<T = ()> = Result<T, SessionEnd>;

/// Device list watch once the start-up detection is over (a cheap probe,
/// see [`ListProbe`]), and the full comparison done every [`FULL_CHECK`].
const SLOW_POLL: Duration = Duration::from_secs(5);
/// The same during the start-up detection.
const FAST_POLL: Duration = Duration::from_secs(1);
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
/// The first news of a detection come within this time, unless it was over
/// before the colour connection was there.
const FIRST_NEWS: Duration = Duration::from_millis(1200);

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
        Err(_) => Err(tr("délai dépassé").to_owned()),
    }
}

fn probe_of(group: &ControllerGroup, protocol: u32) -> ListProbe {
    if protocol >= 6 {
        ListProbe::Ids(group.iter().map(|c| c.id() as u32).collect())
    } else {
        ListProbe::Count(group.iter().count() as u32)
    }
}

fn every(period: Duration) -> Interval {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

struct Session<'a> {
    bridge: &'a mut Bridge,
    client: OpenRgbClient,
    server: &'a Endpoint,
    protocol: u32,
    managed: Managed,
    /// SDK v6: colours go through a connection of their own, every controller
    /// at its own pace. Older servers do not acknowledge packets: frames are
    /// written one after the other.
    pipeline: Option<Pipeline>,
    /// Plug and play: the server's "new device list" (a device plugged in or
    /// out; OpenRGB finds hot-plugged HID devices itself, on Linux through
    /// TuxRGB's patch 0003) comes on the colour connection and wakes this
    /// session at once, without polling. Announcements come in bursts while a
    /// device registers its controllers: the list is read once they settle,
    /// at this time.
    reload_at: Option<Instant>,
    /// Such a list was announced, and has not been read yet.
    announced: bool,
    /// The server looks for the devices again: the ones known here are gone,
    /// what it has found by then is read at this time. Until then no colours
    /// are sent, and commands are still obeyed (the system may go to sleep
    /// again).
    rescanned: Option<Instant>,
    /// Since when the devices are looked for (the start, or a new detection),
    /// and how many detections were over by then.
    asked: (Instant, u32),
    /// The controllers as they were last read.
    known: Vec<(usize, String, usize)>,
    probed: ListProbe,
    last_full_check: Instant,
    poll: Interval,
    started: Instant,
    /// Last frame written while a game runs (see [`GAME_FRAME`]).
    last_game_push: Option<Instant>,
}

/// Talks to `server` through `client` until something ends the session.
pub(super) async fn run(
    bridge: &mut Bridge,
    client: OpenRgbClient,
    server: &Endpoint,
) -> SessionEnd {
    let mut session = match Session::open(bridge, client, server).await {
        Ok(session) => session,
        Err(end) => return end,
    };
    loop {
        if let Err(end) = session.step().await {
            return end;
        }
    }
}

impl<'a> Session<'a> {
    async fn open(
        bridge: &'a mut Bridge,
        mut client: OpenRgbClient,
        server: &'a Endpoint,
    ) -> Step<Self> {
        let _ = client.set_name(bridge.config.client_name.clone()).await;
        let protocol = client.get_protocol_version();
        tracing::info!(protocol, "connected to OpenRGB SDK");
        let managed = devices::load(&client, &bridge.config)
            .await
            .map_err(SessionEnd::Lost)?;
        // (A notification read before the first load is covered by it.)
        let _ = client.take_device_list_updated();
        let mut session = Self {
            known: devices::fingerprint(&managed.group),
            probed: probe_of(&managed.group, protocol),
            bridge,
            client,
            server,
            protocol,
            managed,
            pipeline: None,
            reload_at: None,
            announced: false,
            rescanned: None,
            asked: (Instant::now(), 0),
            last_full_check: Instant::now(),
            poll: every(FAST_POLL),
            started: Instant::now(),
            last_game_push: None,
        };
        session.publish();
        if protocol >= 6 {
            let name = &session.bridge.config.client_name;
            let pipeline = Pipeline::connect(server.address(), name, server.token.as_deref());
            let pipeline = pipeline.await.map_err(SessionEnd::Lost)?;
            session.pipeline = Some(pipeline);
        }
        // The current colours right away.
        session.bridge.frames.mark_changed();
        // The system went down (or TuxRGB was told to stop) meanwhile.
        if session.bridge.night.dark {
            session.black_all().await;
        }
        Ok(session)
    }

    /// Waits for the next thing to do, and does it.
    async fn step(&mut self) -> Step {
        let looking = self.looking();
        LOOKING.store(looking, Ordering::Relaxed);
        if self.bridge.night.dark && !looking {
            self.bridge.night.told();
            if self.bridge.night.stop_at.is_some() {
                return Err(SessionEnd::Shutdown);
            }
        }
        let stopping = self.bridge.night.stop_at.is_some();
        // (Someone waits to hear that all is dark.)
        let no_news = self.first_news().filter(|_| self.bridge.night.dark);
        tokio::select! {
            biased;
            () = until(self.bridge.night.stop_at) => {
                tracing::warn!("still looking for the devices: TuxRGB stops all the same");
                Err(SessionEnd::Shutdown)
            }
            command = self.bridge.commands.recv(), if !stopping => self.on_command(command).await,
            said = colors::listen(&mut self.pipeline) => self.on_said(said).await,
            () = until(no_news) => Ok(()),
            () = until(self.rescanned) => {
                self.rescanned = None;
                self.reload_and_tell().await
            }
            () = until(self.managed.deferred_until) => {
                self.managed.deferred_until = None;
                self.bridge.frames.mark_changed();
                Ok(())
            }
            () = until(self.reload_at) => {
                self.reload_at = None;
                self.poll.reset_immediately();
                Ok(())
            }
            changed = self.bridge.frames.changed(), if !stopping => match changed {
                Ok(()) => self.on_frame().await,
                // The engine is gone: TuxRGB is closing (see the commands).
                Err(_) => self.leave(false).await,
            },
            _ = self.poll.tick() => self.on_poll().await,
        }
    }

    /// The devices are not all known: the detection of the start or another
    /// one is not over, or what it found was not read yet.
    fn looking(&self) -> bool {
        let pipe = self.pipeline.as_ref().map(|p| &p.pipe);
        self.rescanned.is_some()
            || self.announced
            || pipe.is_some_and(|p| p.detecting() || p.list_updated())
            || self.first_news().is_some()
    }

    /// Nothing was heard yet of the last detection: until when it may be.
    fn first_news(&self) -> Option<Instant> {
        let (since, before) = self.asked;
        let over = self
            .pipeline
            .as_ref()
            .is_some_and(|p| p.pipe.detections() > before);
        let end = since + FIRST_NEWS;
        (!over && Instant::now() < end).then_some(end)
    }

    async fn on_command(&mut self, command: Option<BridgeCommand>) -> Step {
        let command = match command {
            // TuxRGB is going away without a word: its window's event loop is
            // over (a logout or a shutdown that stopped the compositor before
            // TuxRGB) or it crashed. The LEDs go dark all the same, as for a
            // logout.
            None => return self.leave(false).await,
            // On TuxRGB's own server, the devices are looked for again; on
            // someone else's, their modes and colours are set again.
            Some(BridgeCommand::SetUpAgain) => match self.bridge.config.mode {
                ServerMode::Embedded => BridgeCommand::Rescan,
                ServerMode::External { .. } => BridgeCommand::Reapply,
            },
            Some(command) => command,
        };
        let command = match self.bridge.config.keep(command) {
            Err(command) => command,
            Ok(Change::Nothing) => return Ok(()),
            Ok(Change::Server) => {
                tracing::info!("another setting of the engine: starting it again");
                colors::settle(self.pipeline.as_mut()).await;
                return Err(SessionEnd::Restart);
            }
            Ok(Change::Modes) => return self.reload_and_tell().await,
            Ok(Change::Colors) => {
                self.managed.grade_again(&self.bridge.config);
                self.bridge.frames.mark_changed();
                return Ok(());
            }
            Ok(Change::Game) => {
                // Looked for at once (or stopped at once).
                self.poll.reset_immediately();
                return Ok(());
            }
        };
        match command {
            BridgeCommand::Shutdown { turn_off: true } => self.leave(true).await,
            BridgeCommand::Shutdown { turn_off: false } => Err(SessionEnd::Shutdown),
            BridgeCommand::Restart => Err(SessionEnd::Restart),
            BridgeCommand::Blackout(done) => {
                self.bridge.night.falls(done);
                self.black_all().await;
                if self.looking() {
                    tracing::info!("the devices are being looked for: dark as they are found");
                    self.hurry();
                }
                Ok(())
            }
            BridgeCommand::Reapply => {
                self.bridge.night.over();
                if self.reload().await? {
                    self.publish();
                }
                Ok(())
            }
            BridgeCommand::ResizeZones(list) => {
                colors::settle(self.pipeline.as_mut()).await;
                for r in &list {
                    devices::resize_zone(&self.managed.group, &r.device, r.zone, r.leds).await;
                }
                self.reload_and_tell().await
            }
            BridgeCommand::Rescan => {
                tracing::info!("the devices are looked for again");
                colors::settle(self.pipeline.as_mut()).await;
                if let Err(e) = self.client.rescan_devices().await {
                    tracing::warn!("rescan failed: {e}");
                }
                self.bridge.status(BridgeStatus::Detecting { seconds: 0 });
                let now = Instant::now();
                self.rescanned = Some(now + RESCAN_TIME);
                let over = self.pipeline.as_ref().map(|p| p.pipe.detections());
                self.asked = (now, over.unwrap_or_default());
                Ok(())
            }
            // The settings, kept above.
            _ => Ok(()),
        }
    }

    /// The server said something on the colour connection.
    async fn on_said(&mut self, said: Result<(), String>) -> Step {
        said.map_err(SessionEnd::Lost)?;
        let Some(p) = &mut self.pipeline else {
            return Ok(());
        };
        let free = p.freed();
        self.heed_news();
        // These controllers were busy when a newer frame came: they get the
        // latest colours now.
        if !free.is_empty() && !self.bridge.night.dark && self.rescanned.is_none() {
            let frame = self.bridge.frames.borrow().clone();
            self.push(&frame, Some(&free)).await?;
        }
        Ok(())
    }

    async fn on_frame(&mut self) -> Step {
        let frame = self.bridge.frames.borrow_and_update().clone();
        if self.bridge.night.dark || self.rescanned.is_some() {
            return Ok(());
        }
        // A game runs: at most 30 frames a second (the newest one is written
        // when it is due).
        if self.bridge.config.game_running {
            let due = self.last_game_push.map(|t| t + GAME_FRAME);
            if let Some(due) = due.filter(|due| Instant::now() < *due) {
                self.managed.defer(due);
                return Ok(());
            }
            self.last_game_push = Some(Instant::now());
        }
        // Whoever has finished since the last frame gets this one.
        if let Some(p) = &mut self.pipeline {
            p.collect().map_err(SessionEnd::Lost)?;
        }
        self.push(&frame, None).await?;
        self.heed_news();
        Ok(())
    }

    async fn push(&mut self, frame: &Frame, only: Option<&[u32]>) -> Step {
        let game = self.bridge.config.game_running;
        colors::push_frame(&mut self.managed, self.pipeline.as_mut(), frame, only, game)
            .await
            .map_err(SessionEnd::Lost)
    }

    /// The server may have announced a new list of devices: it is read once
    /// the announcements settle, and at most once a second (the modes are set
    /// again each time, SMBus devices included) — except after a list that
    /// was still empty (connected before detection found anything, the usual
    /// case at start-up): no mode was set, the first devices are read at
    /// once. So they are while the system waits for them to go dark.
    fn heed_news(&mut self) {
        self.announced |= self.client.take_device_list_updated();
        if let Some(p) = &mut self.pipeline {
            self.announced |= p.pipe.take_list_updated();
        }
        if self.announced && self.reload_at.is_none() {
            let gap = if self.managed.group.is_empty() || self.bridge.night.dark {
                Duration::ZERO
            } else {
                LIST_MIN_GAP
            };
            self.reload_at = Some((Instant::now() + LIST_SETTLE).max(self.last_full_check + gap));
        }
    }

    /// The list of the devices is about to be read: whatever was announced
    /// until now is in it.
    fn caught_up(&mut self) {
        self.client.take_device_list_updated();
        if let Some(p) = &mut self.pipeline {
            p.pipe.take_list_updated();
        }
        self.announced = false;
        self.reload_at = None;
        self.last_full_check = Instant::now();
    }

    async fn on_poll(&mut self) -> Step {
        if self.rescanned.is_some() {
            return Ok(());
        }
        self.look_for_a_game();
        self.look_at_the_smbus().await?;
        // Detection runs in the background on the server: devices appear
        // progressively. Asked quickly at first, then slowly.
        if self.poll.period() < SLOW_POLL && self.started.elapsed() >= Duration::from_secs(45) {
            self.poll = every(SLOW_POLL);
            self.poll.tick().await;
        }
        // A controller that never acknowledges: the server is stuck.
        if let Some(id) = self.pipeline.as_ref().and_then(Pipeline::stalled) {
            let what = tr("le serveur OpenRGB ne répond plus (contrôleur {})");
            return Err(SessionEnd::Lost(fill(what, &[&id])));
        }
        // A cheap probe (controller ids) every time; the full controller data
        // only when it or the server says the list changed, and once a minute
        // as a safety net.
        let probe = probe_list(&mut self.client, self.protocol)
            .await
            .map_err(SessionEnd::Lost)?;
        // (The answer came behind whatever the server had announced.)
        self.heed_news();
        let due = self.last_full_check.elapsed() >= FULL_CHECK;
        if !self.announced && !due && probe == self.probed {
            return Ok(());
        }
        self.caught_up();
        self.probed = probe;
        if matches!(self.bridge.config.mode, ServerMode::Embedded) {
            crate::server::trim_log(&self.bridge.config.log_path);
        }
        let list = self.client.get_all_controllers();
        let now = match tokio::time::timeout(Duration::from_secs(5), list).await {
            Ok(Ok(group)) => devices::fingerprint(&group),
            Ok(Err(e)) => return Err(SessionEnd::Lost(e.to_string())),
            Err(_) => return Err(SessionEnd::Lost(tr("délai dépassé").to_owned())),
        };
        if now != self.known {
            tracing::info!(count = now.len(), "device list changed");
            self.reload_and_tell().await?;
        }
        Ok(())
    }

    /// Mode jeu: a game started or ended (only looked for when a bus device
    /// is driven).
    fn look_for_a_game(&mut self) {
        let playing = self.bridge.config.game_mode
            && self.managed.active.values().any(|t| t.bus)
            && crate::game::playing();
        if playing == self.bridge.config.game_running {
            return;
        }
        self.bridge.config.game_running = playing;
        let now = if playing {
            "left on their colour"
        } else {
            "driven again"
        };
        tracing::info!(playing, "game mode: I2C / SMBus devices {now}");
        self.bridge.say(BridgeEvent::Game(playing));
        if !playing {
            self.bridge.frames.mark_changed();
        }
    }

    /// A program started (or closed) on the SMBus: the engine starts again
    /// without (or with) the RAM and SMBus boards.
    async fn look_at_the_smbus(&mut self) -> Step {
        let config = &self.bridge.config;
        if !matches!(config.mode, ServerMode::Embedded) || !config.smbus.any() {
            return Ok(());
        }
        let own = self.bridge.server.as_ref().map(EmbeddedServer::pid);
        let blocked = !crate::conflicts::smbus_users(own).is_empty();
        if blocked == self.bridge.smbus_blocked {
            return Ok(());
        }
        tracing::info!(blocked, "SMBus users changed: restarting the engine");
        colors::settle(self.pipeline.as_mut()).await;
        Err(SessionEnd::Restart)
    }

    /// The controllers are read again, their modes set, and the current
    /// colours written. `true` if they are not those known until now.
    async fn reload(&mut self) -> Step<bool> {
        colors::settle(self.pipeline.as_mut()).await;
        self.caught_up();
        self.managed = devices::load(&self.client, &self.bridge.config)
            .await
            .map_err(SessionEnd::Lost)?;
        let now = devices::fingerprint(&self.managed.group);
        let changed = now != self.known;
        self.known = now;
        self.probed = probe_of(&self.managed.group, self.protocol);
        self.bridge.frames.mark_changed();
        Ok(changed)
    }

    /// The same when they may have changed: the interface is told, and they
    /// are dark if the system is going down.
    async fn reload_and_tell(&mut self) -> Step {
        self.reload().await?;
        self.publish();
        if self.bridge.night.dark {
            self.black_all().await;
        }
        Ok(())
    }

    fn publish(&self) {
        let controllers = self.managed.group.iter();
        let list: Vec<DeviceInfo> = controllers
            .map(|c| devices::convert(c, &self.managed))
            .collect();
        let disabled = &self.bridge.config.disabled;
        let driven = |d: &&DeviceInfo| d.controllable && !disabled.contains(&d.key);
        self.bridge.status(BridgeStatus::Connected {
            devices: list.len(),
            controllable: list.iter().filter(driven).count(),
            protocol: self.protocol,
            server: self.server.label.clone(),
        });
        self.bridge.say(BridgeEvent::Devices(list));
    }

    async fn black_all(&mut self) {
        colors::black_all(&mut self.managed, self.pipeline.as_mut()).await;
    }

    /// The LEDs off, then the end: at once, or once the devices being looked
    /// for are found (`again`: written even if they are dark).
    async fn leave(&mut self, again: bool) -> Step {
        if !self.bridge.night.dark && !again {
            tracing::info!("TuxRGB is closing without a stop: LEDs off");
        }
        if !self.bridge.night.dark || again {
            self.black_all().await;
        }
        self.bridge.night.falls(None);
        if !self.looking() {
            return Err(SessionEnd::Shutdown);
        }
        tracing::info!("the devices are being looked for: dark as they are found");
        self.bridge.night.last();
        self.hurry();
        Ok(())
    }

    /// The list of the devices is read as soon as possible: the system is
    /// going down, or TuxRGB is.
    fn hurry(&mut self) {
        if let Some(at) = &mut self.rescanned {
            // (The server has just been asked: it forgets the old ones first.)
            *at = (*at).min(Instant::now() + Duration::from_millis(100));
            return;
        }
        if let Some(long_ago) = self.last_full_check.checked_sub(FULL_CHECK) {
            self.last_full_check = long_ago;
        }
        self.poll.reset_immediately();
    }
}
