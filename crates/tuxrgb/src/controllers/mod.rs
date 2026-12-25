//! Game controllers (4.6, Linux): the "Manettes" page.
//!
//! What Linux lets a program change on a game controller, without a driver
//! of TuxRGB's own and without root:
//!
//! * the light of the Xbox button, with the `xone` driver (USB cable or Xbox
//!   Wireless Adapter): LED `gip*:white:status`, 0–50, put back to 20 by the
//!   driver at each connection – TuxRGB writes the chosen value again each
//!   time the controller connects;
//! * the HOME button light (0–15) and the four player lights of Nintendo
//!   Switch controllers (`hid-nintendo`).
//!
//! The light bar of PlayStation controllers is driven by the RGB effects
//! (OpenRGB, like the other devices): the page says so and points there.
//! Xbox controllers driven by `xpad` or connected over Bluetooth have no
//! light Linux can change.
//!
//! A brightness is written straight into sysfs when the file is writable,
//! else through systemd-logind (`Session.SetBrightness`), which lets the user
//! of the active session change any LED of their seat, like the backlight of
//! a laptop screen. Nothing is installed for it and no file is made writable
//! for other users. Batteries and firmware versions are read from the same
//! devices; connections are followed through the kernel's uevents (a thread
//! asleep in `recv`, no polling).
//!
//! Firmware updates stay with the makers' own tools (Xbox Accessories,
//! PlayStation Accessories, a Switch console): the page says how, with the
//! official page.

#[cfg(target_os = "linux")]
pub mod gip;
#[cfg(target_os = "linux")]
mod service;
#[cfg(target_os = "linux")]
pub mod sysfs;
#[cfg(target_os = "linux")]
mod uevent;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Settings of the controllers, saved in the configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControllersConfig {
    /// By controller key ([`Controller::key`]).
    pub pads: BTreeMap<String, PadSettings>,
    /// The lights of the controllers go dark with the lighting (switch,
    /// screens off, sleep) and come back with it.
    pub follow_lighting: bool,
}

impl Default for ControllersConfig {
    fn default() -> Self {
        Self {
            pads: BTreeMap::new(),
            follow_lighting: true,
        }
    }
}

/// What the user set on one controller. `None`: left as the driver sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadSettings {
    /// Light of the Xbox / HOME button, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button: Option<u8>,
    /// Player lights: bit `n` is light `n + 1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub players: Option<u8>,
    /// Wired Xbox controller: TuxRGB drives it itself (instead of xpad) to
    /// set its light (4.6.1).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub drive: bool,
}

/// Where TuxRGB stands with a wired Xbox controller it can drive itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbDrive {
    /// xpad has it; TuxRGB can take it.
    Available,
    /// TuxRGB drives it: its light can be set.
    Driven,
    /// TuxRGB may not open it or make a virtual gamepad yet (access rules).
    NeedsAccess,
    /// TuxRGB could not drive it (it stays with xpad): the reason.
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Family {
    Xbox,
    PlayStation,
    Nintendo,
    Other,
}

/// How the controller is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Usb,
    Bluetooth,
    /// Xbox Wireless Adapter (xone).
    XboxAdapter,
    Other,
}

impl Link {
    pub fn label(self) -> &'static str {
        match self {
            Link::Usb => "USB",
            Link::Bluetooth => "Bluetooth",
            Link::XboxAdapter => "Adaptateur sans fil Xbox",
            Link::Other => "Connexion inconnue",
        }
    }
}

/// `capacity_level` of a battery without a percentage (xone, Nintendo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryLevel {
    Critical,
    Low,
    Normal,
    High,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: Option<u8>,
    pub level: Option<BatteryLevel>,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LedRole {
    /// Xbox or HOME button.
    Button,
    /// Player light 1–4.
    Player(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Led {
    pub role: LedRole,
    /// Name under /sys/class/leds.
    pub name: String,
    pub max: u32,
    /// Brightness right now (the kernel's value).
    pub value: u32,
}

/// One controller, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Controller {
    /// `vvvv:pppp`, plus `/<serial or address>` when the kernel knows one:
    /// the settings follow the controller from one connection to the next.
    pub key: String,
    /// Name given by the driver ("Microsoft Xbox Controller"…).
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    pub family: Family,
    pub link: Link,
    /// Kernel driver ("xone-gip-gamepad", "playstation", "nintendo"…).
    pub driver: String,
    pub battery: Option<Battery>,
    pub firmware: Option<String>,
    /// Lights TuxRGB can set (Xbox / HOME button, player lights).
    pub leds: Vec<Led>,
    /// PlayStation light bar: driven by the RGB effects.
    pub light_bar: bool,
    /// The light bar's device node cannot be opened (Bluetooth without
    /// TuxRGB's udev rules): the RGB effects cannot reach it.
    pub hidraw_denied: bool,
    /// The last light change was refused.
    pub error: Option<String>,
    /// Wired Xbox controller TuxRGB can drive itself (USB): where it stands.
    pub usb_drive: Option<UsbDrive>,
    /// Device directory in sysfs (uevents of its battery).
    pub sys: std::path::PathBuf,
}

impl Controller {
    /// Name shown on the card (French source string when known).
    pub fn title(&self) -> String {
        if let Some(model) = model(self.vendor, self.product) {
            return crate::i18n::t(model).to_owned();
        }
        let generic = match (self.family, self.vendor) {
            (Family::Xbox, MICROSOFT) => Some("Manette Xbox"),
            (Family::PlayStation, _) => Some("Manette PlayStation"),
            (Family::Nintendo, _) => Some("Manette Nintendo"),
            _ => None,
        };
        match generic {
            Some(g) => crate::i18n::t(g).to_owned(),
            None => self.name.clone(),
        }
    }

    pub fn button(&self) -> Option<&Led> {
        self.leds.iter().find(|l| l.role == LedRole::Button)
    }

    pub fn players(&self) -> impl Iterator<Item = &Led> {
        self.leds
            .iter()
            .filter(|l| matches!(l.role, LedRole::Player(_)))
    }

    /// Player lights on right now, as a [`PadSettings::players`] mask.
    pub fn players_mask(&self) -> u8 {
        self.players().fold(0, |m, l| match l.role {
            LedRole::Player(n @ 1..=8) if l.value > 0 => m | 1 << (n - 1),
            _ => m,
        })
    }

    /// How the firmware is updated, with the maker's page.
    pub fn update_help(&self) -> Option<(&'static str, &'static str)> {
        match self.family {
            Family::Xbox if self.vendor == MICROSOFT => Some((
                "Avec l'application Accessoires Xbox sous Windows ou une console Xbox (câble USB \
                 ou adaptateur sans fil Xbox, pas en Bluetooth).",
                "https://support.xbox.com/help/hardware-network/controller/update-xbox-wireless-controller",
            )),
            // PlayStation Accessories handles the DualSense and the
            // DualSense Edge only.
            Family::PlayStation if matches!(self.product, 0x0ce6 | 0x0df2) => Some((
                "Avec l'application PlayStation Accessories sous Windows ou une PS5.",
                "https://controller.dl.playstation.net/controller/lang/en/2100004.html",
            )),
            Family::Nintendo => Some((
                "Depuis une console Nintendo Switch : Paramètres de la console → Manettes et \
                 capteurs → Mettre à jour les manettes.",
                "https://en-americas-support.nintendo.com/app/answers/detail/a_id/26321",
            )),
            _ => None,
        }
    }
}

const MICROSOFT: u16 = 0x045e;
const SONY: u16 = 0x054c;
const NINTENDO: u16 = 0x057e;

/// Marketing name of the models whose USB identifiers are certain.
fn model(vendor: u16, product: u16) -> Option<&'static str> {
    Some(match (vendor, product) {
        (SONY, 0x0ce6) => "DualSense",
        (SONY, 0x0df2) => "DualSense Edge",
        (SONY, 0x05c4 | 0x09cc | 0x0ba0) => "DualShock 4",
        (NINTENDO, 0x2009) => "Manette Pro Nintendo Switch",
        (NINTENDO, 0x2006) => "Joy-Con gauche",
        (NINTENDO, 0x2007) => "Joy-Con droit",
        (MICROSOFT, 0x028e) => "Manette Xbox 360",
        (MICROSOFT, 0x02d1 | 0x02dd) => "Manette Xbox One",
        (MICROSOFT, 0x02ea) => "Manette Xbox One S",
        (MICROSOFT, 0x02e3) => "Manette Xbox Elite",
        (MICROSOFT, 0x0b00) => "Manette Xbox Elite Series 2",
        (MICROSOFT, 0x0b0a) => "Xbox Adaptive Controller",
        (MICROSOFT, 0x0b12) => "Manette Xbox Series X|S",
        _ => return None,
    })
}

/// Family from the USB vendor, else from the driver (Xbox-compatible pads
/// of other brands).
fn family(vendor: u16, driver: &str) -> Family {
    match vendor {
        MICROSOFT => Family::Xbox,
        SONY => Family::PlayStation,
        NINTENDO => Family::Nintendo,
        _ if driver.starts_with("xone") || matches!(driver, "xpad" | "xpadneo" | "xbox-gip") => {
            Family::Xbox
        }
        _ if driver == "playstation" => Family::PlayStation,
        _ if driver == "nintendo" => Family::Nintendo,
        _ => Family::Other,
    }
}

/// Lights with this many levels or more: the Xbox button (50 with TuxRGB and
/// xone). The HOME button of a Switch controller has 15.
const XBOX_LEVELS: u32 = 50;

/// The slider of the Xbox button light: (percent, level). A level is the
/// power of the light, but the eye tells the low ones apart best: from 10 up
/// this small light looks fully lit in a normal room. The first ten levels
/// take 80 % of the slider, then come the light the controller starts with
/// (20) and the brightest.
fn xbox_scale(max: u32) -> [(u32, u32); 4] {
    [(1, 1), (80, 10), (92, 20), (100, max)]
}

/// Follows `points` (both sides rising), rounded.
fn along(points: [(u32, u32); 4], x: u32) -> u32 {
    for w in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if x <= x1 {
            let (dx, dy) = (x1 - x0, y1 - y0);
            return y0 + (2 * x.saturating_sub(x0) * dy + dx) / (2 * dx);
        }
    }
    points[3].1
}

/// Level of a light for a percentage of its slider.
pub fn raw(percent: u8, max: u32) -> u32 {
    let percent = u32::from(percent.min(100));
    match percent {
        0 => 0,
        _ if max >= XBOX_LEVELS => along(xbox_scale(max), percent),
        _ => (percent * max + 50) / 100,
    }
}

/// Percentage of the slider for a level.
pub fn percent(raw: u32, max: u32) -> u8 {
    match raw.min(max) {
        0 => 0,
        r if max >= XBOX_LEVELS => along(xbox_scale(max).map(|(p, l)| (l, p)), r) as u8,
        r => ((r * 100 + max / 2) / max) as u8,
    }
}

/// Step of the slider of a light: one per level of the HOME button; the
/// levels of the Xbox button are not evenly spread.
pub fn step(max: u32) -> f32 {
    1.0 / if max >= XBOX_LEVELS { 100 } else { max.max(1) } as f32
}

/// Percentage giving the same light as `percent` did up to TuxRGB 4.7.0,
/// whose slider set the power of the Xbox button light.
pub fn from_power(key: &str, old: u8) -> u8 {
    // The HOME button of a Switch controller (Nintendo) keeps its slider.
    if key.starts_with("057e:") {
        return old;
    }
    let level = (u32::from(old.min(100)) * XBOX_LEVELS + 50) / 100;
    percent(level, XBOX_LEVELS)
}

/// To the controllers thread.
#[derive(Clone, Debug)]
pub enum Command {
    Configure(ControllersConfig),
    /// The lighting is dark (`true`) or lit again.
    Dark(bool),
    /// The page is shown: batteries are read again every few seconds.
    Visible(bool),
    Rescan,
    /// Quitting: every controller TuxRGB drives goes back to its driver,
    /// then the answer.
    Release(crossbeam_channel::Sender<()>),
    /// A kernel uevent of a watched subsystem.
    Uevent {
        action: String,
        subsystem: String,
        devpath: String,
    },
}

#[cfg(target_os = "linux")]
pub use service::{ControllerService, use_demo_root};

/// PlayStation controller models whose light bar OpenRGB drives, by USB
/// product (Sony): DualShock 4 (two models), DualSense, DualSense Edge.
const PLAYSTATION_BLUETOOTH: [u16; 4] = [0x05c4, 0x09cc, 0x0ce6, 0x0df2];

/// Wired Microsoft controllers TuxRGB can drive itself (USB product ids,
/// the same as `gip::PRODUCTS`).
const XBOX_WIRED: [u16; 7] = [0x02d1, 0x02dd, 0x02e3, 0x02ea, 0x0b00, 0x0b0a, 0x0b12];

/// udev rules TuxRGB adds to OpenRGB's, for the logged-in user only:
/// * the PlayStation controllers over Bluetooth, so the RGB effects reach
///   their light bar (OpenRGB's own rules only match the USB device);
/// * when TuxRGB drives a wired Xbox controller itself (`drive`): the
///   controller's USB device node only (`SUBSYSTEM`/`ATTR`: not its
///   interfaces nor its input nodes) and /dev/uinput, for the virtual
///   gamepad that takes xpad's place (Steam installs the same access to
///   uinput).
pub fn udev_rules(drive: bool) -> String {
    let mut out = String::from(
        "\n# TuxRGB 4.6 – PlayStation controllers over Bluetooth (light bar):\n\
         # access for the logged-in user only.\n",
    );
    for product in PLAYSTATION_BLUETOOTH {
        let _ = writeln!(
            out,
            "KERNEL==\"hidraw*\", KERNELS==\"0005:{SONY:04X}:{product:04X}.*\", TAG+=\"uaccess\", TAG+=\"TuxRGB_Controller\""
        );
    }
    if drive {
        out.push_str(
            "\n# TuxRGB 4.6.1 – wired Xbox controllers TuxRGB drives itself (Xbox\n\
             # button light): their USB device and the virtual gamepad.\n",
        );
        for product in XBOX_WIRED {
            let _ = writeln!(
                out,
                "SUBSYSTEM==\"usb\", ATTR{{idVendor}}==\"{MICROSOFT:04x}\", ATTR{{idProduct}}==\"{product:04x}\", TAG+=\"uaccess\", TAG+=\"TuxRGB_Controller\""
            );
        }
        out.push_str(
            "KERNEL==\"uinput\", SUBSYSTEM==\"misc\", TAG+=\"uaccess\", OPTIONS+=\"static_node=uinput\", TAG+=\"TuxRGB_Controller\"\n",
        );
    }
    out
}

/// No controller support outside Linux yet (Windows: next version).
#[cfg(not(target_os = "linux"))]
pub struct ControllerService;

#[cfg(not(target_os = "linux"))]
impl ControllerService {
    pub fn spawn(_events: impl Fn(Vec<Controller>) + Send + 'static) -> std::io::Result<Self> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub fn send(&self, _cmd: Command) {}

    /// Nothing to give back.
    pub fn release(&self, _wait: std::time::Duration) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_and_raw_values_round_trip() {
        // Every level of the HOME light (0–15) and of a plain one, and the
        // levels of the Xbox light the eye tells apart.
        for (max, exact) in [(1, 1), (15, 15), (50, 20), (100, 20)] {
            for r in 0..=max {
                let back = raw(percent(r, max), max);
                if r <= exact {
                    assert_eq!(back, r, "max {max}, raw {r}");
                } else {
                    assert!(back.abs_diff(r) <= max / 20, "max {max}: {r} -> {back}");
                }
            }
        }
        assert_eq!(raw(100, 15), 15);
        assert_eq!(raw(40, 15), 6);
        assert_eq!(percent(3, 0), 0);
        assert_eq!(raw(50, 0), 0);
    }

    #[test]
    fn the_xbox_slider_follows_the_eye() {
        assert_eq!(raw(0, 50), 0, "off");
        assert_eq!(raw(1, 50), 1, "the faintest");
        assert_eq!(raw(100, 50), 50, "the brightest");
        assert_eq!(raw(255, 50), 50);
        assert_eq!(percent(20, 50), 92, "the light the controller starts with");
        // Ten levels over 80 % of the slider: something changes at least
        // every 9 %, all the way.
        for p in 1..=91u8 {
            assert!(raw(p + 9, 50) > raw(p, 50), "{p} %");
        }
        for p in 0..100u8 {
            assert!(raw(p + 1, 50) >= raw(p, 50), "never down: {p} %");
        }
    }

    #[test]
    fn a_light_set_before_4_7_1_stays_as_it_is() {
        for old in 0..=100u8 {
            let level = (u32::from(old) * 50 + 50) / 100;
            let now = raw(from_power("045e:0b12", old), 50);
            assert!(now.abs_diff(level) <= 2, "{old} %: {level} -> {now}");
            if level <= 20 {
                assert_eq!(now, level, "{old} %");
            }
            assert_eq!(from_power("057e:2009/98:b6", old), old);
        }
    }

    #[test]
    fn names_and_update_pages() {
        let mut c = Controller {
            key: "045e:0b12".into(),
            name: "Microsoft Xbox Controller".into(),
            vendor: MICROSOFT,
            product: 0x0b12,
            family: Family::Xbox,
            link: Link::XboxAdapter,
            driver: "xone-gip-gamepad".into(),
            battery: None,
            firmware: None,
            leds: vec![],
            light_bar: false,
            hidraw_denied: false,
            error: None,
            usb_drive: None,
            sys: Default::default(),
        };
        assert_eq!(c.title(), "Manette Xbox Series X|S");
        assert!(
            c.update_help()
                .unwrap()
                .1
                .starts_with("https://support.xbox.com/")
        );
        // A third-party pad on xpad: its own name, no Microsoft update page.
        c.vendor = 0x0e6f;
        c.product = 0x02a4;
        c.name = "PDP Xbox Wired Controller".into();
        assert_eq!(c.title(), "PDP Xbox Wired Controller");
        assert!(c.update_help().is_none());
        // DualShock 4: not handled by PlayStation Accessories.
        c.vendor = SONY;
        c.product = 0x09cc;
        c.family = Family::PlayStation;
        assert_eq!(c.title(), "DualShock 4");
        assert!(c.update_help().is_none());
        c.product = 0x0ce6;
        assert!(c.update_help().unwrap().1.contains("playstation.net"));
    }

    #[test]
    fn families_come_from_the_vendor_then_the_driver() {
        assert_eq!(family(MICROSOFT, "hid-generic"), Family::Xbox);
        assert_eq!(family(0x0e6f, "xpad"), Family::Xbox);
        assert_eq!(family(0x20d6, "xone-gip-gamepad"), Family::Xbox);
        assert_eq!(family(0x2dc8, "hid-generic"), Family::Other);
        assert_eq!(family(NINTENDO, "nintendo"), Family::Nintendo);
    }

    #[test]
    fn bluetooth_rules_match_the_hid_devices() {
        let rules = udev_rules(false);
        assert!(rules.contains(
            r#"KERNEL=="hidraw*", KERNELS=="0005:054C:0CE6.*", TAG+="uaccess", TAG+="TuxRGB_Controller""#
        ));
        assert_eq!(rules.matches("TAG+=\"uaccess\"").count(), 4);
        assert!(
            !rules.contains("uinput"),
            "only when a controller is driven"
        );
        // Driving a wired Xbox controller: its USB device and uinput too.
        let rules = udev_rules(true);
        assert!(rules.contains(
            r#"SUBSYSTEM=="usb", ATTR{idVendor}=="045e", ATTR{idProduct}=="0b12", TAG+="uaccess", TAG+="TuxRGB_Controller""#
        ));
        assert!(rules.contains(
            r#"KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput""#
        ));
        assert_eq!(rules.matches("TAG+=\"uaccess\"").count(), 4 + 7 + 1);
        // Nothing but matches and access for the user at the seat.
        for line in rules
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            assert!(!line.contains("RUN") && !line.contains("MODE"), "{line}");
        }
        // The same models as the driver.
        #[cfg(target_os = "linux")]
        assert_eq!(XBOX_WIRED, gip::PRODUCTS);
    }

    #[test]
    fn settings_without_lights_are_not_written_out() {
        let mut config = ControllersConfig::default();
        config.pads.insert(
            "045e:0b12".into(),
            PadSettings {
                button: Some(60),
                players: None,
                ..PadSettings::default()
            },
        );
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains("\"button\":60"), "{text}");
        assert!(
            !text.contains("players") && !text.contains("drive"),
            "{text}"
        );
        let back: ControllersConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back, config);
        // Driven by TuxRGB (4.6.1): kept, even without a light set.
        config.pads.insert(
            "045e:0b00".into(),
            PadSettings {
                drive: true,
                ..PadSettings::default()
            },
        );
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains("\"045e:0b00\":{\"drive\":true}"), "{text}");
        let back: ControllersConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back, config);
        // An older configuration: follows the lighting, nothing set.
        let old: ControllersConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(old, ControllersConfig::default());
        assert!(old.follow_lighting);
    }
}
