//! Persistent user settings (`~/.config/tuxrgb/config.json`).
//!
//! Everything the user sets is here: effect, colours and parameters, KDE
//! accent synchronisation, brightness, device layout, ARGB zone sizes,
//! appearance and behaviour. It is written atomically a moment after each
//! change, when the window closes, and on logout / shutdown (SIGTERM), and
//! re-applied as soon as TuxRGB starts (also minimised, at login).

use crate::paths;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use tuxrgb_core::{DeviceKey, EffectKind, EffectParams, Placement, Rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
    /// Dark with pure black backgrounds (3.6): OLED pixels switched off.
    Amoled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentSource {
    /// KDE Plasma / portal accent colour.
    Desktop,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchemeVariant {
    Expressive,
    TonalSpot,
    Vibrant,
    Fidelity,
    Neutral,
}

impl SchemeVariant {
    pub const ALL: [SchemeVariant; 5] = [
        SchemeVariant::Vibrant,
        SchemeVariant::TonalSpot,
        SchemeVariant::Expressive,
        SchemeVariant::Fidelity,
        SchemeVariant::Neutral,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Expressive => "Expressive",
            Self::TonalSpot => "Tonale",
            Self::Vibrant => "Vive",
            Self::Fidelity => "Fidèle",
            Self::Neutral => "Neutre",
        }
    }
}

/// Look of the interface (4.5): the same pages and functions, drawn in
/// Material 3 Expressive or in glass (translucent panels over a soft glow
/// of the accent colour). Switched live, without a restart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiStyle {
    #[default]
    Material,
    Glass,
}

impl UiStyle {
    pub const ALL: [UiStyle; 2] = [UiStyle::Material, UiStyle::Glass];

    /// Name shown in the interface (French source, translated on display).
    pub fn label(self) -> &'static str {
        match self {
            Self::Material => "Material",
            Self::Glass => "Verre",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionPref {
    System,
    Expressive,
    Reduced,
}

/// Interface language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguagePref {
    /// Follow LC_ALL / LC_MESSAGES / LANG (default).
    System,
    French,
    English,
    German,
    Spanish,
}

impl LanguagePref {
    pub fn resolve(self) -> tuxrgb_core::i18n::Lang {
        use tuxrgb_core::i18n::Lang;
        match self {
            Self::System => tuxrgb_core::i18n::system_language(),
            Self::French => Lang::Fr,
            Self::English => Lang::En,
            Self::German => Lang::De,
            Self::Spanish => Lang::Es,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RendererPref {
    /// wgpu on the integrated / low-power GPU (default).
    GpuLowPower,
    GpuHighPerformance,
    /// tiny-skia CPU renderer.
    Software,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// Material or glass (4.5); Material for the configurations of 4.4
    /// and before.
    pub style: UiStyle,
    /// Transparency of the glass (4.5): 0 frosted, 1 clear, 0.5 default.
    pub glass_transparency: f32,
    pub theme: ThemeMode,
    pub accent: AccentSource,
    pub custom_accent: Rgb,
    pub variant: SchemeVariant,
    pub motion: MotionPref,
    /// Speed of the interface animations (`1` = normal, `0.25..=3`).
    pub animation_speed: f32,
    /// Linux: TuxRGB draws its own title bar, in its colours, instead of the
    /// desktop's (4.0). Taken into account when the window opens.
    pub own_titlebar: bool,
    /// With TuxRGB's own title bar: rounded corners like KDE's windows
    /// (4.7), when the window is not maximised. Taken into account when the
    /// window opens.
    pub rounded_corners: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            style: UiStyle::Material,
            glass_transparency: 0.5,
            theme: ThemeMode::System,
            accent: AccentSource::Desktop,
            custom_accent: Rgb::new(0x7c, 0x4d, 0xff),
            variant: SchemeVariant::Vibrant,
            motion: MotionPref::System,
            animation_speed: 1.0,
            own_titlebar: true,
            rounded_corners: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Behavior {
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub autostart: bool,
    pub turn_off_on_exit: bool,
    /// LEDs off while every screen is off (3.2).
    pub leds_off_with_screen: bool,
    /// Linux: inactivity before the LEDs go off where the screens' state
    /// cannot be known (4.3.1, minutes).
    pub screen_idle_minutes: u32,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            start_minimized: false,
            close_to_tray: true,
            autostart: false,
            // The lighting goes dark with TuxRGB (it can be kept on in
            // Réglages → Démarrage).
            turn_off_on_exit: true,
            leds_off_with_screen: true,
            screen_idle_minutes: 10,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerKind {
    /// OpenRGB embedded in TuxRGB (default, nothing to install).
    Embedded,
    /// An OpenRGB server started elsewhere.
    External,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSetting {
    pub kind: ServerKind,
    pub host: String,
    pub port: u16,
}

impl Default for ServerSetting {
    fn default() -> Self {
        Self {
            kind: ServerKind::Embedded,
            host: "127.0.0.1".into(),
            port: tuxrgb_openrgb::OPENRGB_DEFAULT_PORT,
        }
    }
}

impl ServerSetting {
    pub fn to_mode(&self) -> tuxrgb_openrgb::ServerMode {
        match self.kind {
            ServerKind::Embedded => tuxrgb_openrgb::ServerMode::Embedded,
            ServerKind::External => tuxrgb_openrgb::ServerMode::External {
                host: self.host.clone(),
                port: self.port,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub effect: EffectKind,
    /// Effects made by the AI (4.2), shown in the gallery with the others.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ai_effects: Vec<crate::ai::AiEffect>,
    /// The global effect is this AI effect (its `kind` is `effect`).
    pub active_ai: Option<u32>,
    /// Version whose "Quoi de neuf" card was seen (major.minor, 4.2).
    pub whats_new_seen: Option<String>,
    pub brightness: f32,
    /// Global saturation, `0..=2` (0–200 %).
    pub saturation: f32,
    /// Crossfades between colours, effects and presets.
    pub smooth_transitions: bool,
    /// Colour correction of the LEDs (3.1.3): on by default, also for a
    /// configuration written by an older TuxRGB.
    pub led_color: tuxrgb_core::led_color::LedCalibration,
    pub language: LanguagePref,
    pub output_enabled: bool,
    pub fps: u32,
    pub renderer: RendererPref,
    pub show_demo_devices: bool,
    pub screencast_token: Option<String>,
    pub disabled_devices: BTreeSet<DeviceKey>,
    pub appearance: Appearance,
    pub behavior: Behavior,
    pub server: ServerSetting,
    pub params: EffectParams,
    pub layout: BTreeMap<DeviceKey, Placement>,
    /// LED counts of addressable (ARGB) zones, re-applied if OpenRGB's own
    /// configuration ever loses them.
    pub zone_sizes: Vec<ZoneSize>,
    /// Information banners the user dismissed (desktop / distribution notes).
    pub dismissed_notices: BTreeSet<String>,
    pub updates: UpdatePrefs,
    /// Per-zone / per-fan lighting (fixed colours, dark parts, fans per
    /// header), by device. Empty: every LED follows the effect.
    pub lighting: tuxrgb_core::LightingMap,
    /// Canvas items (devices, fans of split headers) hidden on the canvas:
    /// still connected and lit by the effect, just not shown there.
    pub hidden_on_canvas: BTreeSet<DeviceKey>,
    /// Colours given LED by LED in the per-LED editor (3.7), by device.
    pub led_paint: tuxrgb_core::PaintMap,
    /// Letters on the keys the per-LED editor draws.
    pub key_labels: crate::ui::led_editor::KeyLabels,
    /// Devices whose channels (zones) are separate canvas items, when the
    /// user chose otherwise than [`tuxrgb_core::layout::channels_by_default`]
    /// (4.0).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub canvas_channels: BTreeMap<DeviceKey, bool>,
    /// Devices left to one of their own (hardware) effects, by mode name
    /// (keyboards, mice: typing reactions, built-in animations).
    pub hardware_modes: BTreeMap<DeviceKey, String>,
    /// Brightness of each device (4.1), `0..=1`, on top of the global one;
    /// a device not listed is at 100 %.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub device_brightness: BTreeMap<DeviceKey, f32>,
    /// Lights on the local network (WLED, Philips Hue and WiZ, Govee…).
    pub network: tuxrgb_openrgb::NetworkLights,
    /// RAM lighting (3.4): off for a new installation, by prudence (see
    /// `tuxrgb_openrgb::detectors`); kept on for a configuration written by
    /// an older TuxRGB.
    pub smbus_lighting: bool,
    /// Motherboards driven over the SMBus (3.5: apart from the RAM, off by
    /// default; kept as the RAM was for older configurations).
    pub smbus_motherboard: bool,
    /// Mode jeu (4.0.1): while a game runs, the RAM, SMBus motherboards and
    /// graphics cards lit over I2C keep their colour, the other devices are
    /// written at most 30 times a second. Off by default: turned on in the
    /// setup wizard or the settings.
    pub game_mode: bool,
    /// Hardware displays: AIO screens and digital displays (3.1).
    pub displays: crate::displays::DisplaysConfig,
    /// Fan speeds (3.2).
    pub fans: crate::fans::FansConfig,
    /// Game controllers: their lights (4.6, Linux).
    pub controllers: crate::controllers::ControllersConfig,
}

/// Updates from the GitHub releases (see `update.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatePrefs {
    /// Look for a new version shortly after start-up.
    pub auto_check: bool,
    /// Last automatic check (Unix seconds): at most one every few hours.
    pub last_check: u64,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        Self {
            auto_check: true,
            last_check: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneSize {
    pub device: DeviceKey,
    pub zone: usize,
    /// Zone name at the time it was set (shown in logs, sanity check).
    pub name: String,
    pub leds: usize,
}

impl Config {
    /// What may be lit on the system SMBus.
    pub fn smbus(&self) -> tuxrgb_openrgb::SmbusLighting {
        tuxrgb_openrgb::SmbusLighting {
            ram: self.smbus_lighting,
            motherboard: self.smbus_motherboard,
        }
    }

    /// The AI effect playing as the global effect, if any.
    pub fn active_ai(&self) -> Option<&crate::ai::AiEffect> {
        let id = self.active_ai?;
        self.ai_effects.iter().find(|a| a.id == id)
    }

    /// The settings of `kind` that the global effect plays and the Effects
    /// page shows: those of the AI effect playing (its own copy), else the
    /// user's. Reading and changing go through the same place (4.2.1: the
    /// page read the usual settings while changes went to the AI effect's,
    /// so every control seemed to snap back).
    pub fn effect_params(&self, kind: EffectKind) -> &EffectParams {
        match self.active_ai() {
            Some(ai) if ai.kind == kind => &ai.params,
            _ => &self.params,
        }
    }

    /// [`Config::effect_params`], to change them.
    pub fn effect_params_mut(&mut self, kind: EffectKind) -> &mut EffectParams {
        let id = self.active_ai;
        match self
            .ai_effects
            .iter_mut()
            .find(|a| Some(a.id) == id && a.kind == kind)
        {
            Some(ai) => &mut ai.params,
            None => &mut self.params,
        }
    }

    /// Remembers the size of a zone (replaces a previous value).
    pub fn set_zone_size(&mut self, device: &DeviceKey, zone: usize, name: &str, leds: usize) {
        self.zone_sizes
            .retain(|z| !(z.device == *device && z.zone == zone));
        self.zone_sizes.push(ZoneSize {
            device: device.clone(),
            zone,
            name: name.to_owned(),
            leds,
        });
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            effect: EffectKind::RainbowWave,
            ai_effects: Vec::new(),
            active_ai: None,
            whats_new_seen: None,
            brightness: 1.0,
            saturation: 1.0,
            smooth_transitions: true,
            led_color: Default::default(),
            language: LanguagePref::System,
            output_enabled: true,
            fps: 60,
            renderer: RendererPref::GpuLowPower,
            show_demo_devices: true,
            appearance: Appearance::default(),
            behavior: Behavior::default(),
            server: ServerSetting::default(),
            screencast_token: None,
            params: EffectParams::default(),
            disabled_devices: BTreeSet::new(),
            layout: BTreeMap::new(),
            zone_sizes: Vec::new(),
            updates: UpdatePrefs::default(),
            lighting: Default::default(),
            hidden_on_canvas: BTreeSet::new(),
            led_paint: Default::default(),
            canvas_channels: BTreeMap::new(),
            key_labels: Default::default(),
            hardware_modes: BTreeMap::new(),
            device_brightness: BTreeMap::new(),
            network: Default::default(),
            smbus_lighting: false,
            smbus_motherboard: false,
            game_mode: false,
            displays: Default::default(),
            fans: Default::default(),
            controllers: Default::default(),
            dismissed_notices: BTreeSet::new(),
        }
    }
}

/// 2: saturation became global (0–200 %), moved out of the effects.
/// 3: "turn the LEDs off when quitting" is on by default.
/// 4: RAM / SMBus motherboard lighting became a choice (off by default).
/// 5: SMBus motherboards apart from the RAM.
/// 6: the slider of the Xbox button light follows the eye.
pub const CONFIG_VERSION: u32 = 6;

impl Config {
    /// Upgrades a configuration written by an older TuxRGB.
    pub fn migrate(&mut self) {
        if self.version < 2 {
            // The per-effect "Saturation" (0–100 %) of Static, Breathing,
            // Rainbow wave and Colour cycle becomes the global setting.
            let legacy = [
                EffectKind::Static,
                EffectKind::Breathing,
                EffectKind::RainbowWave,
                EffectKind::ColorCycle,
            ];
            if legacy.contains(&self.effect)
                && let Some(tuxrgb_core::ParamValue::Number(v)) = self
                    .params
                    .0
                    .get(&self.effect)
                    .and_then(|m| m.get(tuxrgb_core::effects::SATURATION_KEY))
            {
                self.saturation = v.clamp(0.0, 1.0);
            }
            for kind in legacy {
                if let Some(m) = self.params.0.get_mut(&kind) {
                    m.remove(tuxrgb_core::effects::SATURATION_KEY);
                }
            }
            tracing::info!(
                saturation = self.saturation,
                "configuration upgraded to version 2"
            );
        }
        if self.version < 3 {
            // The old default (off) was never a choice for most people:
            // the new default applies once.
            self.behavior.turn_off_on_exit = true;
            tracing::info!("configuration upgraded to version 3: LEDs off when quitting");
        }
        if self.version < 4 {
            // Installed before the choice existed: the RAM and motherboard
            // kept being lit, nothing changes for them.
            self.smbus_lighting = true;
            tracing::info!("configuration upgraded to version 4: RAM / SMBus lighting kept on");
        }
        if self.version < 5 {
            // One switch until now: the motherboards follow the RAM's.
            self.smbus_motherboard = self.smbus_lighting;
        }
        if self.version < 6 {
            // The same light as before, at its place on the new slider.
            for (key, pad) in &mut self.controllers.pads {
                pad.button = pad.button.map(|p| crate::controllers::from_power(key, p));
            }
        }
        self.version = CONFIG_VERSION;
    }

    /// The configuration in `text`, and what could not be read. Something
    /// this version does not know (an effect of a newer TuxRGB, a hand edit
    /// gone wrong, a `null`) is left out alone, with its default: the
    /// devices, the canvas and the effects of the user stay.
    fn read(text: &str) -> (Self, Vec<String>) {
        let error = match serde_json::from_str::<Self>(text) {
            Ok(c) => return (c, Vec::new()),
            Err(e) => e,
        };
        let mut lost = Vec::new();
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(text)
            && value.is_object()
        {
            salvage(&mut value, &|v| Self::deserialize(v).is_ok(), "", &mut lost);
            if let Ok(c) = Self::deserialize(&value) {
                return (c, lost);
            }
        }
        // Not JSON at all (cut short, damaged disk).
        (Self::default(), vec![error.to_string()])
    }

    pub fn load() -> Self {
        let p = paths::paths();
        let mut c = match std::fs::read(&p.config_file) {
            Ok(bytes) => {
                let (c, lost) = Self::read(&String::from_utf8_lossy(&bytes));
                if !lost.is_empty() {
                    let bak = p.config_file.with_extension("json.bak");
                    note(format!(
                        "configuration not entirely readable, kept as {}: {}",
                        bak.display(),
                        lost.join("; ")
                    ));
                    let _ = std::fs::copy(&p.config_file, bak);
                }
                c
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Self::migrate_toml().unwrap_or_default()
            }
            Err(e) => {
                note(format!("cannot read {}: {e}", p.config_file.display()));
                Self::default()
            }
        };
        c.migrate();
        c.fps = c.fps.clamp(10, 144);
        c.brightness = c.brightness.clamp(0.0, 1.0);
        c.saturation = c.saturation.clamp(0.0, 2.0);
        // A hand-edited value: back into range, 100 % is not stored.
        c.device_brightness.retain(|_, b| b.is_finite() && *b < 1.0);
        // The active AI effect must exist and play the current effect.
        if let Some(id) = c.active_ai
            && !c
                .ai_effects
                .iter()
                .any(|a| a.id == id && a.kind == c.effect)
        {
            c.active_ai = None;
        }
        // A composition only plays as an AI effect (4.3).
        if c.effect == EffectKind::Composition && c.active_ai.is_none() {
            c.effect = EffectKind::RainbowWave;
        }
        for b in c.device_brightness.values_mut() {
            *b = b.clamp(0.0, 1.0);
        }
        c.led_color = c.led_color.sanitized();
        c
    }

    /// Loads the configuration once, at the very start of the process (the
    /// language and renderer depend on it); [`Config::initial`] then hands
    /// the same values to the interface, so both always agree.
    pub fn load_initial() -> Self {
        let c = Self::load();
        if let Ok(mut slot) = INITIAL.lock() {
            *slot = Some(c.clone());
        }
        c
    }

    /// The configuration read by [`Config::load_initial`] (read again if
    /// there was none).
    pub fn initial() -> Self {
        INITIAL
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
            .unwrap_or_else(Self::load)
    }

    /// What went wrong while loading, for the log (loading happens before
    /// logging starts).
    pub fn take_load_notes() -> Vec<String> {
        LOAD_NOTES
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }

    /// TuxRGB ≤ 1.1 stored `config.toml`: convert it once.
    fn migrate_toml() -> Option<Self> {
        let p = paths::paths();
        let text = std::fs::read_to_string(&p.legacy_config_file).ok()?;
        let c: Config = toml::from_str(&text).ok()?;
        // Synchronous: this runs before any thread is started (see main).
        let json = serde_json::to_string_pretty(&c).ok()? + "\n";
        if paths::write_atomic(&p.config_file, &json).is_ok() {
            let _ = std::fs::rename(
                &p.legacy_config_file,
                p.legacy_config_file.with_extension("toml.migrated"),
            );
            tracing::info!("configuration migrated to {}", p.config_file.display());
        }
        Some(c)
    }

    /// Saves in the background (the interface never waits for the disk).
    pub fn save(&self) -> Result<(), String> {
        // The screenshot tour changes effects and pages for its captures: it
        // never writes the user's settings.
        if crate::args().screenshot_tour.is_some() {
            return Ok(());
        }
        let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        paths::write_later(paths::paths().config_file.clone(), s + "\n");
        Ok(())
    }

    /// Saves and waits until it is on disk (quit, shutdown, sleep).
    pub fn save_now(&self) -> Result<(), String> {
        if crate::args().screenshot_tour.is_some() {
            return Ok(());
        }
        let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        paths::write_now(
            paths::paths().config_file.clone(),
            s + "\n",
            std::time::Duration::from_secs(3),
        )
        .map_err(|e| e.to_string())
    }
}

/// Leaves out of `value` the parts without which it `fits` (as few and as
/// small as possible), and names them in `lost`. `false`: nothing of it fits.
fn salvage(
    value: &mut serde_json::Value,
    fits: &dyn Fn(&serde_json::Value) -> bool,
    path: &str,
    lost: &mut Vec<String>,
) -> bool {
    use serde_json::Value;
    if fits(value) {
        return true;
    }
    let mut dropped = Vec::new();
    match value {
        Value::Object(map) => {
            let mut kept = serde_json::Map::new();
            for (k, mut item) in std::mem::take(map) {
                let place = format!("{path}/{k}");
                let mut inner = Vec::new();
                let fits_here = |v: &Value| {
                    let mut with = kept.clone();
                    with.insert(k.clone(), v.clone());
                    fits(&Value::Object(with))
                };
                if salvage(&mut item, &fits_here, &place, &mut inner) {
                    dropped.append(&mut inner);
                    kept.insert(k, item);
                } else {
                    dropped.push(place);
                }
            }
            *map = kept;
        }
        Value::Array(list) => {
            let mut kept = Vec::new();
            for (i, mut item) in std::mem::take(list).into_iter().enumerate() {
                let place = format!("{path}/{i}");
                let mut inner = Vec::new();
                let fits_here = |v: &Value| {
                    let mut with = kept.clone();
                    with.push(v.clone());
                    fits(&Value::Array(with))
                };
                if salvage(&mut item, &fits_here, &place, &mut inner) {
                    dropped.append(&mut inner);
                    kept.push(item);
                } else {
                    dropped.push(place);
                }
            }
            *list = kept;
        }
        _ => return false,
    }
    // (An entry that needs what was left out goes as a whole.)
    let ok = fits(value);
    if ok {
        lost.append(&mut dropped);
    }
    ok
}

static INITIAL: std::sync::Mutex<Option<Config>> = std::sync::Mutex::new(None);
static LOAD_NOTES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn note(msg: String) {
    tracing::warn!("{msg}");
    if let Ok(mut v) = LOAD_NOTES.lock() {
        v.push(msg);
    }
}

/// First-run state, kept separately so "reset hardware access" can wipe it
/// without touching the user's effects and layout.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Onboarding {
    pub completed: bool,
    pub completed_with: String,
    pub hardware_configured: bool,
    pub skipped_hardware: bool,
    /// The computer was restarted from the wizard's Devices step (the RAM
    /// needs it): the wizard opens there again (4.0).
    pub resume_devices: bool,
}

impl Onboarding {
    pub fn load() -> Self {
        std::fs::read_to_string(&paths::paths().onboarding_file)
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let s = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        paths::write_atomic(&paths::paths().onboarding_file, &s).map_err(|e| e.to_string())
    }

    pub fn reset() {
        let _ = std::fs::remove_file(&paths::paths().onboarding_file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuxrgb_core::ParamValue;

    /// 4.2.1: the Effects page shows the settings of the AI effect playing,
    /// and a change is read back from where it went.
    #[test]
    fn the_effects_page_reads_what_it_changes() {
        let kind = EffectKind::Composition;
        let mut params = EffectParams::default();
        for (key, value) in [
            ("base", ParamValue::Choice("Couleur unie".into())),
            ("base_a", ParamValue::Color(Rgb::new(255, 0, 0))),
            ("motion", ParamValue::Choice("Respiration".into())),
            ("pattern1", ParamValue::Choice("Étoiles".into())),
            ("pattern1_color", ParamValue::Color(Rgb::new(255, 200, 40))),
        ] {
            params.set(kind, key, value);
        }
        let mut config = Config::default();
        config.ai_effects.push(crate::ai::AiEffect {
            id: 7,
            name: "Rouge".into(),
            prompt: "rouge statique qui respire avec des étoiles".into(),
            kind,
            original: Some(params.clone()),
            params,
        });
        config.active_ai = Some(7);
        let usual = config.params.clone();
        for spec in kind.params() {
            let ai = &config.ai_effects[0].params;
            assert_eq!(
                config.effect_params(kind).value(kind, spec.key),
                ai.value(kind, spec.key),
                "{}",
                spec.key
            );
        }
        let colour = kind
            .params()
            .iter()
            .find(|s| matches!(s.kind, tuxrgb_core::ParamKind::Color))
            .unwrap()
            .key;
        config
            .effect_params_mut(kind)
            .set(kind, colour, ParamValue::Color(Rgb::new(1, 2, 3)));
        assert_eq!(
            config.effect_params(kind).color(kind, colour),
            Rgb::new(1, 2, 3)
        );
        assert_eq!(config.params, usual, "the usual settings stay as they were");
        assert!(std::ptr::eq(
            config.effect_params(EffectKind::Static),
            &raw const config.params
        ));
        config.active_ai = None;
        assert!(std::ptr::eq(
            config.effect_params(kind),
            &raw const config.params
        ));
    }

    #[test]
    fn config_roundtrip() {
        let mut c = Config::default();
        c.params.set(
            EffectKind::Static,
            "color",
            ParamValue::Color(Rgb::new(9, 8, 7)),
        );
        c.layout.insert(
            DeviceKey::new("ASUS", "AURA DRAM", "I2C: /dev/i2c-1, address 0x71", ""),
            Placement::new(0.1, 0.2, 0.1, 0.2),
        );
        c.disabled_devices.insert(DeviceKey("x|y|z|".into()));
        c.set_zone_size(&DeviceKey("Gigabyte|B650|HID|".into()), 0, "ARGB_V2_1", 24);
        c.set_zone_size(&DeviceKey("Gigabyte|B650|HID|".into()), 0, "ARGB_V2_1", 30);
        assert_eq!(c.zone_sizes.len(), 1);
        // Per-zone / per-fan lighting (3.0).
        let mut fans = tuxrgb_core::ZoneLighting {
            parts: 3,
            ..Default::default()
        };
        fans.set_part(
            1,
            tuxrgb_core::PartLighting::Color {
                color: Rgb::new(255, 0, 0),
            },
        );
        fans.set_part(2, tuxrgb_core::PartLighting::Off);
        c.lighting
            .entry(DeviceKey("Gigabyte|B650|HID|".into()))
            .or_default()
            .insert(2, fans);
        let s = serde_json::to_string_pretty(&c).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(back, c);
        // Old TOML files still parse (migration).
        let t = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&t).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn legacy_saturation_becomes_global() {
        let mut c: Config = serde_json::from_str(
            r##"{ "version": 1, "effect": "Static",
                 "params": { "Static": { "saturation": 0.4, "color": "#ff0000" },
                             "RainbowWave": { "saturation": 0.8 } } }"##,
        )
        .unwrap();
        c.migrate();
        assert_eq!(c.version, CONFIG_VERSION);
        assert!((c.saturation - 0.4).abs() < 1e-6);
        assert!(!c.params.0[&EffectKind::Static].contains_key("saturation"));
        assert!(!c.params.0[&EffectKind::RainbowWave].contains_key("saturation"));
        assert_eq!(
            c.params.color(EffectKind::Static, "color"),
            Rgb::new(255, 0, 0)
        );
    }

    #[test]
    fn turn_off_on_exit_becomes_the_default_once() {
        let mut old: Config =
            serde_json::from_str(r#"{ "version": 2, "behavior": { "turn_off_on_exit": false } }"#)
                .unwrap();
        old.migrate();
        assert!(old.behavior.turn_off_on_exit);
        // A choice made with this version is kept.
        let mut now: Config =
            serde_json::from_str(r#"{ "version": 3, "behavior": { "turn_off_on_exit": false } }"#)
                .unwrap();
        now.migrate();
        assert!(!now.behavior.turn_off_on_exit);
        assert!(Config::default().behavior.turn_off_on_exit);
    }

    #[test]
    fn smbus_lighting_is_kept_for_older_installations_only() {
        // A new installation: prudence.
        assert!(!Config::default().smbus().any());
        // TuxRGB 3.3 and before: RAM and motherboard stay lit.
        let mut old: Config = serde_json::from_str(r#"{ "version": 3 }"#).unwrap();
        old.migrate();
        assert!(old.smbus_lighting && old.smbus_motherboard);
        // 3.4, one switch on: both stay on.
        let mut v4: Config =
            serde_json::from_str(r#"{ "version": 4, "smbus_lighting": true }"#).unwrap();
        v4.migrate();
        assert!(v4.smbus_lighting && v4.smbus_motherboard);
        // Turned off with this version: stays off.
        let mut now: Config =
            serde_json::from_str(r#"{ "version": 4, "smbus_lighting": false }"#).unwrap();
        now.migrate();
        assert!(!now.smbus_lighting);
    }

    #[test]
    fn the_xbox_button_light_stays_as_bright() {
        let json = r#"{ "version": 5, "controllers": { "pads": {
            "045e:0b12": { "button": 20, "drive": true }, "045e:02ea": { "drive": true },
            "057e:2009/98:b6:e9:12:34:56": { "button": 60 } } } }"#;
        let mut c: Config = serde_json::from_str(json).unwrap();
        c.migrate();
        let button = |c: &Config, key: &str| c.controllers.pads[key].button;
        // 20 % was the level 10 of 50: 80 % of the slider now.
        assert_eq!(button(&c, "045e:0b12"), Some(80));
        assert_eq!(button(&c, "045e:02ea"), None, "never set");
        assert_eq!(button(&c, "057e:2009/98:b6:e9:12:34:56"), Some(60));
        // Once only.
        c.migrate();
        assert_eq!(button(&c, "045e:0b12"), Some(80));
    }

    /// A file this version cannot read entirely: only what it does not
    /// understand is lost (up to 4.7.0: everything).
    #[test]
    fn a_damaged_configuration_keeps_what_can_be_read() {
        let mut full = Config {
            brightness: 0.4,
            effect: EffectKind::Fire,
            ..Config::default()
        };
        let desk = DeviceKey::new("Corsair", "Vengeance", "", "");
        full.disabled_devices.insert(desk.clone());
        full.device_brightness.insert(desk.clone(), 0.5);
        full.controllers.pads.insert(
            "045e:0b12".into(),
            crate::controllers::PadSettings {
                button: Some(80),
                ..Default::default()
            },
        );
        full.ai_effects = (1..=2)
            .map(|id| crate::ai::AiEffect {
                id,
                ..serde_json::from_str(
                    r#"{"id": 1, "name": "Rouge", "prompt": "rouge", "kind": "Composition", "params": {}}"#,
                )
                .unwrap()
            })
            .collect();
        let text = serde_json::to_string(&full).unwrap();
        assert_eq!(Config::read(&text), (full.clone(), vec![]));

        // An effect of a later version, a brightness that is not a number,
        // an entry of a map, one AI effect out of two.
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        v["effect"] = "Hologram".into();
        v["brightness"] = serde_json::Value::Null;
        v["controllers"]["pads"]["045e:0b12"]["button"] = "fort".into();
        v["ai_effects"][0]["kind"] = "Hologram".into();
        let (c, lost) = Config::read(&v.to_string());
        assert_eq!(c.effect, Config::default().effect);
        assert_eq!(c.brightness, Config::default().brightness);
        assert_eq!(c.controllers.pads["045e:0b12"].button, None);
        assert_eq!(c.ai_effects.len(), 1);
        assert_eq!(c.ai_effects[0].id, 2);
        assert!(c.disabled_devices.contains(&desk), "the rest stays");
        assert_eq!(c.device_brightness[&desk], 0.5);
        assert_eq!(lost.len(), 4, "{lost:?}");
        assert!(lost.iter().any(|l| l == "/effect"), "{lost:?}");
        assert!(lost.iter().any(|l| l == "/ai_effects/0"), "{lost:?}");
        assert!(
            lost.iter()
                .any(|l| l == "/controllers/pads/045e:0b12/button"),
            "{lost:?}"
        );

        // Cut short, empty, zeros after a power cut, another document: the
        // defaults, and it is said.
        for bad in [&text[..text.len() / 2], "", "\0\0\0\0", "42", "null", "é"] {
            let (c, lost) = Config::read(bad);
            assert_eq!(c, Config::default());
            assert_eq!(lost.len(), 1);
        }
    }

    #[test]
    fn partial_config_uses_defaults() {
        let c: Config = serde_json::from_str(r#"{ "brightness": 0.5 }"#).unwrap();
        assert_eq!(c.brightness, 0.5);
        assert_eq!(c.fps, 60);
    }
}
