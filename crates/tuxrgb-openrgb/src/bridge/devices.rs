//! The controllers of the server: the mode each is driven in, and what the
//! interface knows of them.

use super::BridgeConfig;
use futures::FutureExt;
use openrgb2::{
    ColorMode, Controller, ControllerGroup, DeviceType, ModeData, OpenRgbClient, OpenRgbResult,
    ZoneType,
};
use std::collections::{BTreeMap, HashMap};
use std::panic::AssertUnwindSafe;
use std::time::{Duration, Instant};
use tuxrgb_core::i18n::tr;
use tuxrgb_core::led_color::{LedCalibration, LedGrade};
use tuxrgb_core::{DeviceInfo, DeviceKey, DeviceKind, MatrixMap, ZoneInfo, ZoneKind};

/// How a managed controller receives TuxRGB's colours.
pub(super) enum Drive {
    /// Direct / Custom / per-LED Static mode: one colour per LED, every frame.
    PerLed {
        /// The colours last written (none: they are to be written again).
        sent: Vec<openrgb2::Color>,
    },
    /// Mode with a single, mode-wide colour (e.g. "Static" on simple RAM or
    /// fan controllers): the average colour of the device is written to the
    /// mode, at most every [`super::colors::MODE_COLOR_INTERVAL`].
    ModeColor {
        mode: ModeData,
        last: Option<Instant>,
    },
}

impl Drive {
    /// A controller in this mode, at its full brightness (TuxRGB's own is in
    /// the colours).
    fn new(mode: ModeData) -> Self {
        if mode.color_mode() == ColorMode::ModeSpecific && !mode.colors().is_empty() {
            Drive::ModeColor {
                mode: full_brightness(mode),
                last: None,
            }
        } else {
            Drive::PerLed { sent: Vec::new() }
        }
    }
}

fn full_brightness(mut mode: ModeData) -> ModeData {
    if let Some(max) = mode.brightness_max() {
        mode.set_brightness(max);
    }
    mode
}

/// The controllers as they were found, and those TuxRGB drives.
pub(super) struct Managed {
    pub group: ControllerGroup,
    /// SDK ids of controllers TuxRGB drives, and how.
    pub active: BTreeMap<u32, Target>,
    /// Controllers running one of their own effects (see
    /// [`BridgeConfig::hardware_modes`]).
    pub hardware: BTreeMap<u32, HardwareTarget>,
    /// The colours of the device being written, converted once (swapped with
    /// those it was `sent` when they changed).
    pub scratch: Vec<openrgb2::Color>,
    /// A device has a newer colour, held back until then.
    pub deferred_until: Option<Instant>,
    /// [`BridgeConfig::calibration`], ready to apply (with each frame's
    /// brightness, see [`LedGrade`]).
    pub grades: Grades,
}

impl Managed {
    /// A colour is held back until `due`: written then, unless a newer one
    /// comes first.
    pub fn defer(&mut self, due: Instant) {
        self.deferred_until = Some(self.deferred_until.map_or(due, |d| d.min(due)));
    }

    /// What the LEDs show is not what they were sent: everything is written
    /// again with the next frame.
    pub fn forget_sent(&mut self) {
        for target in self.active.values_mut() {
            if let Drive::PerLed { sent } = &mut target.drive {
                sent.clear();
            }
        }
    }

    /// The colour correction or the brightness of the devices changed.
    pub fn grade_again(&mut self, config: &BridgeConfig) {
        self.grades = Grades::build(&config.calibration, &config.device_brightness, &self.group);
        self.forget_sent();
    }
}

/// The LED colour correction of each controller: its own white, or the
/// common one, and its own brightness.
pub(super) struct Grades {
    pub common: LedGrade,
    devices: HashMap<u32, LedGrade>,
    /// Factor on the light of the controllers dimmed on their own.
    gains: HashMap<u32, f32>,
}

impl Grades {
    pub fn build(
        calibration: &LedCalibration,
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
    pub fn of(&self, id: u32) -> &LedGrade {
        self.devices.get(&id).unwrap_or(&self.common)
    }

    /// The frame's `scale` (see [`LedGrade::scale`]) for one controller.
    #[inline]
    pub fn scale_of(&self, id: u32, scale: f32) -> f32 {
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
pub(super) struct HardwareTarget {
    /// The mode it runs.
    mode: String,
    pub leds: usize,
    /// Its direct mode, to turn it off at shutdown (`None`: it has none).
    pub direct: Option<DirectMode>,
}

pub(super) struct DirectMode {
    pub mode: ModeData,
    pub drive: Drive,
}

/// A controller TuxRGB drives.
pub(super) struct Target {
    pub drive: Drive,
    /// Its LED count when it was loaded: a frame built for another count
    /// (device list changed, zone resized, not yet seen by the GUI) is
    /// skipped instead of being written to the wrong LEDs.
    pub leds: usize,
    /// Slow network lights: shortest time between two colour updates (see
    /// [`crate::network::min_interval`]), and when the last one was sent.
    pace: Option<(Duration, Option<Instant>)>,
    /// On an I2C / SMBus bus: left alone while a game runs.
    pub bus: bool,
}

impl Target {
    /// Paced and not due yet: when it will be (the colours wait).
    pub fn held_until(&self) -> Option<Instant> {
        let (every, last) = self.pace?;
        let due = last? + every;
        (Instant::now() < due).then_some(due)
    }

    pub fn sent(&mut self) {
        if let Some((_, last)) = self.pace.as_mut() {
            *last = Some(Instant::now());
        }
    }
}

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

/// Asks a controller for a mode (`set`): `true` once it is in it. One with
/// malformed data can make the client library panic: it is left out, the
/// others go on.
async fn in_mode(
    c: &Controller,
    mode: &ModeData,
    set: impl Future<Output = OpenRgbResult<()>>,
) -> bool {
    let set = AssertUnwindSafe(tokio::time::timeout(MODE_BUDGET, set));
    match set.catch_unwind().await {
        Ok(Ok(Ok(()))) => return true,
        Ok(Ok(Err(e))) => {
            tracing::warn!("{}: mode {} refused: {e}", c.name(), mode.name());
        }
        Ok(Err(_)) => tracing::warn!("{}: mode {}: no answer", c.name(), mode.name()),
        Err(_) => tracing::warn!("{}: invalid mode data, skipped", c.name()),
    }
    false
}

/// Longest time a controller is given to change its mode (a little more than
/// the client library waits for an acknowledge).
const MODE_BUDGET: Duration = Duration::from_secs(6);

/// Loads every controller and switches the managed ones to a software
/// controllable mode (Direct, Custom or Static – OpenRGB's own order).
pub(super) async fn load(client: &OpenRgbClient, config: &BridgeConfig) -> Result<Managed, String> {
    let group = tokio::time::timeout(Duration::from_secs(20), client.get_all_controllers())
        .await
        .map_err(|_| tr("délai dépassé pendant la lecture des périphériques").to_owned())?
        .map_err(|e| e.to_string())?;
    let mut active = BTreeMap::new();
    let mut hardware = BTreeMap::new();
    for c in group.iter() {
        let key = device_key(c);
        let id = c.id() as u32;
        log_controller(c);
        if config.disabled.contains(&key) || c.num_leds() == 0 {
            continue;
        }
        let direct = c.controllable_mode();
        // Left to one of its own effects: set once, and sent no colours. (If
        // it refuses, TuxRGB drives it as usual.)
        let own = config.hardware_modes.get(&key).and_then(|wanted| {
            c.modes()
                .iter()
                .find(|m| m.name().eq_ignore_ascii_case(wanted))
        });
        if let Some(mode) = own
            && in_mode(c, mode, c.apply_mode(mode)).await
        {
            tracing::info!("{}: hardware effect \"{}\"", c.name(), mode.name());
            let target = HardwareTarget {
                mode: mode.name().to_owned(),
                leds: c.num_leds(),
                direct: direct.map(|mode| DirectMode {
                    mode: full_brightness(mode.clone()),
                    drive: Drive::new(mode.clone()),
                }),
            };
            hardware.insert(id, target);
            continue;
        }
        let Some(mode) = direct else { continue };
        if !in_mode(c, mode, c.set_controllable_mode()).await {
            continue;
        }
        let bus = on_smbus(c.location());
        let every =
            crate::network::min_interval(c.description()).or_else(|| bus.then_some(SMBUS_INTERVAL));
        if let Some(every) = every {
            tracing::info!(
                "{}: at most one update every {} ms (slow light or SMBus)",
                c.name(),
                every.as_millis()
            );
        }
        let target = Target {
            drive: Drive::new(mode.clone()),
            leds: c.num_leds(),
            pace: every.map(|every| (every, None)),
            bus,
        };
        active.insert(id, target);
    }
    let grades = Grades::build(&config.calibration, &config.device_brightness, &group);
    Ok(Managed {
        group,
        active,
        hardware,
        scratch: Vec::new(),
        deferred_until: None,
        grades,
    })
}

/// Resizes one zone of the controller identified by `device`.
pub(super) async fn resize_zone(
    group: &ControllerGroup,
    device: &DeviceKey,
    zone: usize,
    leds: usize,
) {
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

pub(super) fn fingerprint(group: &ControllerGroup) -> Vec<(usize, String, usize)> {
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
    let mode = c.controllable_mode().map_or_else(
        || "aucun mode pilotable".into(),
        |m| format!("{} ({:?})", m.name(), m.color_mode()),
    );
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

pub(super) fn convert(c: &Controller, managed: &Managed) -> DeviceInfo {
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
        .map(openrgb2::ModeData::name)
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
            Some(Drive::PerLed { .. }) => false,
            None => mode.is_some_and(|m| m.color_mode() == ColorMode::ModeSpecific),
        },
        mode: mode.map(|m| m.name().to_owned()).unwrap_or_default(),
        is_virtual: false,
        hardware_modes,
        hardware_mode: managed.hardware.get(&id).map(|h| h.mode.clone()),
        led_names: c.led_iter().map(|l| l.name().to_owned()).collect(),
    }
}
