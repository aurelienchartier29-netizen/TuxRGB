//! What the pages, the dialogs and the wizard are made of.

use super::*;

/// LED count given to an empty ARGB header by "Configuration automatique":
/// enough for three 8-to-20-LED fans or a short strip. Addressable LEDs
/// cannot report how many are chained, and declaring more than are present
/// is harmless (the extra data is ignored), declaring fewer leaves LEDs off.
pub const DEFAULT_ARGB_LEDS: usize = 60;

/// A problem or missing component, shown as a banner on the home page
/// (with a direct action) and as a desktop notification when TuxRGB runs
/// in the background.
#[derive(Clone, Debug)]
pub struct Issue {
    pub key: &'static str,
    pub glyph: char,
    pub heading: String,
    pub body: String,
    pub action: Option<(char, &'static str, Message)>,
    pub secondary: Option<(&'static str, Message)>,
    /// Worth a desktop notification when no window is open.
    pub notify: bool,
    /// Information rather than a problem (neutral colours).
    pub info: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Effects,
    Devices,
    /// Hardware displays (AIO screens, digital displays).
    Displays,
    /// Fan speeds (3.2).
    Fans,
    /// Game controllers (4.6, Linux).
    Controllers,
    Settings,
}

impl Page {
    pub const ALL: [Page; 7] = [
        Page::Home,
        Page::Effects,
        Page::Devices,
        Page::Displays,
        Page::Fans,
        Page::Controllers,
        Page::Settings,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsView {
    Main,
    Credits,
}

/// Categories of the Settings page (4.1): one shown at a time, chosen in
/// the list beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    Appearance,
    LedColors,
    Hardware,
    Engine,
    Network,
    Startup,
    Performance,
    Updates,
    /// AI effects (4.2).
    Ai,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum License {
    Gpl2,
    Lgpl3,
    Apache2,
    Mit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WizardStep {
    Welcome,
    Checks,
    Access,
    /// The devices found, the motherboard's fans in one click, and "is
    /// everything controlled?" (4.0).
    Devices,
    /// White balance of the LEDs, device by device.
    Colors,
    Done,
}

/// What the white balance panel sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WhiteItem {
    /// Every device without a white of its own.
    All,
    /// The RAM sticks, together ([`tuxrgb_core::led_color::LedCalibration::link_ram`]).
    Ram,
    Device(tuxrgb_core::DeviceKey),
}

/// What fills the window: a page (and its sub-view) or a wizard step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKey {
    Main(Page, SettingsView),
    Wizard(WizardStep),
}

/// Enough to draw the outgoing view of a transition.
#[derive(Clone, Debug)]
pub enum ViewSnap {
    Main(Page, SettingsView),
    Wizard(Box<Wizard>),
}

/// M3 "fade through" between views: the outgoing view fades into the
/// background, then the new one fades in while growing back to full size.
#[derive(Clone, Debug)]
pub struct ViewTransition {
    pub from: ViewSnap,
    /// The wizard is involved: the whole window changes (no rail).
    pub whole: bool,
}

/// Arrival of a newly detected device: it fades in (default effects
/// spring) while growing into place (expressive default spatial).
pub const APPEAR_FADE: crate::theme::tokens::SpringSpec = motion::DEFAULT_EFFECTS;
pub const APPEAR_GROW: crate::theme::tokens::SpringSpec = motion::EXPRESSIVE_DEFAULT_SPATIAL;

/// Dialogs (kept while they animate out).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modal {
    ResetAccess,
    License(License),
}

/// Items that animate in and out (banners): the ones on screen, including
/// those collapsing after they stopped applying.
#[derive(Clone, Debug)]
pub struct Presence<T> {
    pub items: Vec<Present<T>>,
}

#[derive(Clone, Debug)]
pub struct Present<T> {
    pub key: &'static str,
    pub value: T,
    /// No longer applies: collapsing, removed once hidden.
    pub closing: bool,
    added: Instant,
}

impl<T> Present<T> {
    /// Newly added (animate its arrival), as opposed to shown again when
    /// its page is opened.
    pub fn fresh(&self) -> bool {
        self.added.elapsed() < Duration::from_millis(700)
    }
}

impl<T> Default for Presence<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T: Clone> Presence<T> {
    /// Takes the current list: new items appear, missing ones start
    /// closing where they were, items that come back reopen.
    pub fn sync(&mut self, current: Vec<(&'static str, T)>) {
        let now = Instant::now();
        let mut next: Vec<Present<T>> = current
            .iter()
            .map(|(k, v)| Present {
                key: k,
                value: v.clone(),
                closing: false,
                added: self
                    .items
                    .iter()
                    .find(|p| p.key == *k && !p.closing)
                    .map_or(now, |p| p.added),
            })
            .collect();
        for (i, p) in self.items.iter().enumerate() {
            if !current.iter().any(|(c, _)| *c == p.key) {
                next.insert(
                    i.min(next.len()),
                    Present {
                        closing: true,
                        ..p.clone()
                    },
                );
            }
        }
        self.items = next;
    }

    /// The item finished collapsing.
    pub fn remove(&mut self, key: &str) {
        self.items.retain(|p| !(p.key == key && p.closing));
    }

    /// Present from the start: no arrival animation.
    pub fn settle(&mut self) {
        let past = long_ago();
        self.items.retain(|p| !p.closing);
        for p in &mut self.items {
            p.added = past;
        }
    }
}

#[derive(Clone, Debug)]
pub struct Wizard {
    pub step: WizardStep,
    pub result: Option<Result<HelperReport, HelperError>>,
    pub from_reset: bool,
    /// "Lancer à l'ouverture de session" choice on the last step.
    pub autostart: bool,
    /// Devices step: LEDs of one fan, for every motherboard header.
    pub fan_leds: usize,
    /// Devices step: fans on each ARGB header of the motherboard (device,
    /// zone), when changed from the guess.
    pub header_fans: BTreeMap<(DeviceKey, usize), usize>,
    /// Devices step: the answer to "is everything controlled?".
    pub answer: Option<DevicesAnswer>,
    /// The motherboard's fans were configured from the wizard.
    pub fans_done: bool,
}

impl Wizard {
    pub fn new(step: WizardStep, from_reset: bool) -> Self {
        Self {
            step,
            result: None,
            from_reset,
            autostart: true,
            fan_leds: 8,
            header_fans: BTreeMap::new(),
            answer: None,
            fans_done: false,
        }
    }
}

/// One ARGB header of the motherboard on the Devices step of the wizard.
#[derive(Clone, Debug, PartialEq)]
pub struct WizardHeader {
    pub device: DeviceKey,
    pub device_id: u32,
    pub zone: usize,
    pub name: String,
    /// LEDs set now.
    pub leds: usize,
    pub leds_min: usize,
    pub leds_max: usize,
    /// Fans the wizard will configure.
    pub fans: usize,
}

/// Answer of the Devices step of the wizard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevicesAnswer {
    /// Everything lights up.
    AllGood,
    /// Something is missing (which, not said yet).
    Missing,
    /// The RAM is missing.
    MissingRam,
    /// Another device is missing.
    MissingOther,
}

/// Fans of one fan model the wizard offers (LEDs per fan).
pub const FAN_LED_CHOICES: [usize; 6] = [6, 8, 12, 16, 18, 24];

/// The "network lights" form of the settings.
#[derive(Clone, Debug)]
pub struct NetForm {
    /// Brand of the light typed in by hand.
    pub brand: Brand,
    pub host: String,
    /// LED count of a WLED controller (used when it does not answer).
    pub leds: String,
    /// The address typed in is being checked.
    pub probing: bool,
    /// Result of the last check or pairing (text for the user), `Err` in red.
    pub status: Option<Result<String, String>>,
    pub searching: bool,
    /// A search ran (so "none found" can be said).
    pub searched: bool,
    /// Lights found by the search, or typed in and waiting to be paired.
    pub found: Vec<NetLight>,
    /// The light being paired (brand, address).
    pub pairing: Option<(Brand, String)>,
}

impl Default for NetForm {
    fn default() -> Self {
        Self {
            brand: Brand::Wled,
            host: String::new(),
            leds: String::new(),
            probing: false,
            status: None,
            searching: false,
            searched: false,
            found: Vec::new(),
            pairing: None,
        }
    }
}

/// The AI effects on the Effects page (4.2).
#[derive(Debug, Default)]
pub struct AiState {
    /// The model is switched on (decompressed).
    pub installed: bool,
    /// Switching it on / off, or making an effect.
    pub busy: bool,
    /// The creation panel is open.
    pub creating: bool,
    pub prompt: String,
    pub error: Option<String>,
    /// Takes of "Régénérer" / "Surprends-moi" so far.
    pub variant: u64,
    /// The effect deleted last (its place in the list), until « Annuler ».
    pub deleted: Option<(usize, crate::ai::AiEffect)>,
}

/// What a generation gives, or why it failed.
pub type AiResult = Result<(EffectKind, EffectParams), String>;

/// Tabs of a device's sheet on the Devices page (4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceTab {
    /// What each zone and fan shows, LED by LED, the device's own effects.
    Lighting,
    /// Place, turn and size on the canvas.
    Layout,
    /// LED counts of the addressable (ARGB) headers and their fans.
    Headers,
}
