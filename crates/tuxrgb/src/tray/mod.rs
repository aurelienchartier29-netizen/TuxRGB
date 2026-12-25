//! The icon of the notification area: what it shows and what it asks for.
//! The icon itself depends on the system: `linux.rs` (StatusNotifierItem),
//! `win/tray.rs` (Win32).

use tuxrgb_core::EffectKind;

#[cfg_attr(windows, path = "../win/tray.rs")]
#[cfg_attr(not(windows), path = "linux.rs")]
mod system;
pub use system::*;

#[derive(Clone, Debug, PartialEq)]
pub struct TrayState {
    pub effect: EffectKind,
    /// The name shown for it (an AI effect's own name).
    pub label: String,
    /// An AI effect plays: no effect of the list is ticked.
    pub ai: bool,
    pub brightness: f32,
    pub output_enabled: bool,
    pub status: String,
    /// Interface language (the menu is rebuilt when it changes).
    pub lang: tuxrgb_core::i18n::Lang,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrayAction {
    ShowWindow,
    SetEffect(EffectKind),
    SetBrightness(f32),
    SetOutput(bool),
    OpenSettings,
    Quit,
}

/// The levels of the brightness menu.
const BRIGHTNESS_STEPS: [f32; 5] = [0.1, 0.25, 0.5, 0.75, 1.0];
