//! The colours on their way to the controllers.

use super::devices::{Drive, Managed, Target};
use openrgb2::{LedPipe, ModeData, OpenRgbResult, PipeAck};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
use tuxrgb_core::Rgb;
use tuxrgb_core::engine::Frame;
use tuxrgb_core::i18n::tr;

/// Mode-colour updates are slow on SMBus devices: cap their rate. A colour
/// held back by this cap is written as soon as it is due (see
/// [`Managed::deferred_until`]), so the last value of a slider always lands.
pub(super) const MODE_COLOR_INTERVAL: Duration = Duration::from_millis(100);

/// While a game runs, the frames reach the devices at most this often
/// (about 30 a second). A little under 1/30 s: TuxRGB's engine runs at 30
/// frames a second then, and its frames go through as they come, without
/// waiting for a timer; a faster source is held to about 30.
pub(super) const GAME_FRAME: Duration = Duration::from_millis(30);

/// A game runs and `colors` would light this bus device: it keeps its
/// colour. Turning it off (blackout, screens off, switch) still goes
/// through.
fn held_for_game(game: bool, target: &Target, level: f32, colors: &[Rgb]) -> bool {
    game && target.bus && level > 0.0 && colors.iter().any(|c| *c != Rgb::BLACK)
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
pub(super) struct Pipeline {
    pub pipe: LedPipe,
    /// Controllers with packets not acknowledged yet: since when, how many
    /// (one, except during a blackout).
    in_flight: BTreeMap<u32, (Instant, u32)>,
    /// Controllers that missed a frame while busy.
    dirty: BTreeSet<u32>,
    /// Slow controllers already reported in the log.
    reported: BTreeSet<u32>,
    /// See [`Self::wait_for`].
    #[cfg(target_os = "linux")]
    waits_for: usize,
}

impl Pipeline {
    pub async fn connect(
        addr: (&str, u16),
        name: &str,
        token: Option<&str>,
    ) -> Result<Self, String> {
        let pipe = tokio::time::timeout(
            Duration::from_secs(5),
            LedPipe::connect_with_token(addr, name, token),
        )
        .await
        .map_err(|_| tr("délai dépassé").to_owned())?
        .map_err(|e| e.to_string())?;
        Ok(Self {
            pipe,
            in_flight: BTreeMap::new(),
            dirty: BTreeSet::new(),
            reported: BTreeSet::new(),
            #[cfg(target_os = "linux")]
            waits_for: 1,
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
            .or_insert_with(|| (Instant::now(), 1));
    }

    /// Colours for a controller, sent with the others by [`Self::flush`].
    fn leds(&mut self, id: u32, colors: &[openrgb2::Color]) -> Result<(), String> {
        self.note_sent(id);
        self.pipe.queue_leds(id, colors).map_err(|e| e.to_string())
    }

    /// A mode for a controller, sent with the others by [`Self::flush`].
    fn mode(&mut self, id: u32, mode: &ModeData) -> Result<(), String> {
        self.note_sent(id);
        self.pipe.queue_mode(id, mode).map_err(|e| e.to_string())
    }

    async fn flush(&mut self) -> Result<(), String> {
        self.pipe.flush().await.map_err(|e| e.to_string())
    }

    /// The acknowledges of a frame come one after the other, within a
    /// millisecond or so: this thread is woken up once for all of them, when
    /// that many `bytes` have arrived, not for each. (What came before a
    /// frame is read with the frame at the latest, see [`Self::collect`].)
    #[cfg(target_os = "linux")]
    fn wait_for(&mut self, bytes: usize) {
        use std::os::fd::AsRawFd;
        if bytes == self.waits_for {
            return;
        }
        self.waits_for = bytes;
        let value = libc::c_int::try_from(bytes).unwrap_or(1);
        // SAFETY: an option of our own socket, from a valid integer. (Where
        // it is refused, the thread is woken up more often, nothing else.)
        unsafe {
            libc::setsockopt(
                self.pipe.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVLOWAT,
                (&raw const value).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
    }

    /// Windows cannot: see [`Self::listen`].
    #[cfg(not(target_os = "linux"))]
    fn wait_for(&mut self, _bytes: usize) {}

    /// Waits until the server says something.
    async fn listen(&mut self) -> Result<(), String> {
        // Everybody's acknowledge, then the first of those that already
        // missed a frame: a slow controller goes on as soon as it can, one
        // that is even slower does not hold it back.
        let sent: usize = self.in_flight.values().map(|(_, n)| *n as usize).sum();
        let acks = sent.saturating_sub(self.dirty.len().saturating_sub(1));
        let bytes = (acks * PipeAck::SIZE).saturating_sub(self.pipe.begun());
        self.wait_for(bytes.max(1));
        #[cfg(not(target_os = "linux"))]
        if acks > 1 && self.dirty.is_empty() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        self.pipe.listen().await.map_err(|e| e.to_string())
    }

    /// Reads the acknowledges that have arrived, without waiting.
    pub fn collect(&mut self) -> Result<(), String> {
        self.pipe.collect().map_err(|e| e.to_string())?;
        // (All of them get the next frame, whether they missed the last one
        // or not.)
        self.freed();
        Ok(())
    }

    /// The acknowledges that were read: the controllers that missed a frame
    /// while they were busy, and are free now.
    pub fn freed(&mut self) -> Vec<u32> {
        let mut missed = Vec::new();
        while let Some(ack) = self.pipe.ack() {
            if self.acked(ack) {
                missed.push(ack.controller_id);
            }
        }
        missed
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
        self.wait_for(1);
        while !self.in_flight.is_empty() {
            match tokio::time::timeout_at(deadline, self.pipe.next_ack()).await {
                Ok(Ok(ack)) => {
                    self.acked(ack);
                }
                Ok(Err(_)) => break,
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
    pub fn stalled(&self) -> Option<u32> {
        self.in_flight
            .iter()
            .find(|(_, (t, _))| t.elapsed() > PIPE_STALL)
            .map(|(id, _)| *id)
    }
}

/// Waits until the server says something on the colour connection (for ever
/// without one).
pub(super) async fn listen(pipeline: &mut Option<Pipeline>) -> Result<(), String> {
    match pipeline {
        Some(p) => p.listen().await,
        None => std::future::pending().await,
    }
}

/// Waits (a moment at most) for the colours on their way to be written.
pub(super) async fn settle(pipeline: Option<&mut Pipeline>) {
    if let Some(p) = pipeline {
        p.drain(DRAIN).await;
    }
}

/// Strict time limit of a blackout (system shutdown, restart, sleep,
/// logout, quitting): every managed LED is sent black at once, and what is
/// not confirmed by then is left to the server – the system is never held
/// back longer than this.
pub const BLACKOUT_BUDGET: Duration = Duration::from_millis(400);

/// Every managed LED to black, through the colour connection when there is
/// one, within [`BLACKOUT_BUDGET`].
pub(super) async fn black_all(managed: &mut Managed, pipeline: Option<&mut Pipeline>) {
    match pipeline {
        Some(p) => blackout_pipe(managed, p, BLACKOUT_BUDGET).await,
        None => blackout(managed, BLACKOUT_BUDGET).await,
    }
    managed.forget_sent();
    managed.deferred_until = None;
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

/// Black for one controller, as it takes its colours.
fn black(p: &mut Pipeline, id: u32, drive: &mut Drive, leds: usize) -> Result<(), String> {
    let black = openrgb2::Color { r: 0, g: 0, b: 0 };
    match drive {
        Drive::PerLed { .. } => p.leds(id, &vec![black; leds]),
        Drive::ModeColor { mode, last } => {
            mode.set_colors(&[black]);
            *last = Some(Instant::now());
            p.mode(id, mode)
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
    match darken(managed, p, started + budget).await {
        Ok(devices) => tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            devices,
            "all LEDs turned off"
        ),
        Err(e) => tracing::warn!("blackout: {e}"),
    }
    // Unconfirmed packets are the server's now; acknowledges arriving later
    // are ignored.
    p.in_flight.clear();
    p.dirty.clear();
}

/// Both passes of [`blackout_pipe`]: how many controllers were told.
async fn darken(
    managed: &mut Managed,
    p: &mut Pipeline,
    deadline: Instant,
) -> Result<usize, String> {
    // Controllers whose first black is on its way.
    let mut first = BTreeSet::new();
    for (id, target) in &mut managed.active {
        black(p, *id, &mut target.drive, target.leds)?;
        first.insert(*id);
    }
    for (id, hw) in &mut managed.hardware {
        if let Some(direct) = &mut hw.direct {
            p.mode(*id, &direct.mode)?;
            black(p, *id, &mut direct.drive, hw.leds)?;
            first.insert(*id);
        }
    }
    p.flush().await?;
    p.wait_for(1);
    let devices = first.len();
    while !p.in_flight.is_empty() {
        let ack = match tokio::time::timeout_at(deadline.into(), p.pipe.next_ack()).await {
            Ok(ack) => ack.map_err(|e| e.to_string())?,
            Err(_) => {
                tracing::warn!(
                    pending = p.in_flight.len(),
                    "blackout time limit reached: the rest is left to the server"
                );
                break;
            }
        };
        let id = ack.controller_id;
        p.acked(ack);
        // The second one as soon as the first is done.
        if p.in_flight.contains_key(&id) || !first.remove(&id) {
            continue;
        }
        if let Some(target) = managed.active.get_mut(&id) {
            black(p, id, &mut target.drive, target.leds)?;
        } else if let Some(hw) = managed.hardware.get_mut(&id)
            && let Some(direct) = &mut hw.direct
        {
            black(p, id, &mut direct.drive, hw.leds)?;
        }
        p.flush().await?;
    }
    Ok(devices)
}

/// Without the colour connection (SDK < 6): one request after the other.
async fn request(answer: impl Future<Output = OpenRgbResult<()>>) -> Result<(), String> {
    match tokio::time::timeout(Duration::from_secs(2), answer).await {
        Ok(done) => done.map_err(|e| e.to_string()),
        Err(_) => Err(tr("le serveur OpenRGB ne répond plus").to_owned()),
    }
}

/// A frame to the controllers whose colours it changes (`only`: to those that
/// have just become free).
pub(super) async fn push_frame(
    managed: &mut Managed,
    mut pipeline: Option<&mut Pipeline>,
    frame: &Frame,
    only: Option<&[u32]>,
    game: bool,
) -> Result<(), String> {
    let scale = managed.grades.common.scale(frame.level);
    for dev in &frame.devices {
        let id = dev.id;
        if only.is_some_and(|free| !free.contains(&id)) {
            continue;
        }
        let Some(target) = managed.active.get_mut(&id) else {
            continue;
        };
        // (Another count of LEDs: built for another layout of this device,
        // the interface sends a matching scene right after the new list.)
        if dev.colors.len() != target.leds || held_for_game(game, target, frame.level, &dev.colors)
        {
            continue;
        }
        // With the device's own correction and brightness.
        let grade = managed.grades.of(id);
        let scale = managed.grades.scale_of(id, scale);
        let graded = |c: Rgb| to_color(grade.apply(c, scale));
        let free = |p: &mut Option<&mut Pipeline>| p.as_mut().is_none_or(|p| p.claim(id));
        let controller = || managed.group.iter().find(|c| c.id() as u32 == id);
        let paced = target.held_until();
        match &mut target.drive {
            Drive::ModeColor { mode, last } => {
                let average = graded(average(&dev.colors));
                if mode.colors().first() == Some(&average) || !free(&mut pipeline) {
                    continue;
                }
                let due = last.map(|t| t + MODE_COLOR_INTERVAL);
                if let Some(due) = due.filter(|due| Instant::now() < *due) {
                    managed.defer(due);
                    continue;
                }
                mode.set_colors(&[average]);
                *last = Some(Instant::now());
                if let Some(p) = &mut pipeline {
                    p.mode(id, mode)?;
                } else if let Some(c) = controller() {
                    request(c.apply_mode(mode)).await?;
                }
            }
            Drive::PerLed { sent } => {
                let colors = &mut managed.scratch;
                colors.clear();
                colors.extend(dev.colors.iter().map(|c| graded(*c)));
                if sent == colors {
                    continue;
                }
                if let Some(due) = paced {
                    managed.defer(due);
                    continue;
                }
                if !free(&mut pipeline) {
                    continue;
                }
                std::mem::swap(sent, colors);
                if let Some(p) = &mut pipeline {
                    p.leds(id, sent)?;
                } else if let Some(c) = controller() {
                    request(c.set_leds(sent.iter().copied())).await?;
                }
                target.sent();
            }
        }
    }
    // All of them in one go.
    match pipeline {
        Some(p) => p.flush().await,
        None => Ok(()),
    }
}

/// Average colour of a device (single-colour controllers).
fn average(colors: &[Rgb]) -> Rgb {
    if colors.is_empty() {
        return Rgb::BLACK;
    }
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for c in colors {
        r += u32::from(c.r);
        g += u32::from(c.g);
        b += u32::from(c.b);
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
