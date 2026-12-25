//! Hardware access: diagnostics and the Polkit-elevated helper.
//!
//! Flow (Mission Center style):
//! 1. [`diagnostics::run`] checks udev rules, I2C/SMBus modules and device
//!    node permissions without any privilege.
//! 2. The onboarding wizard (or Settings → "Réinitialiser les permissions")
//!    calls [`runner::run_helper`], which starts `tuxrgb-helper` through
//!    `pkexec` (or `flatpak-spawn --host pkexec` inside Flatpak). Polkit's
//!    own dialog asks for the administrator password.
//!
//! Windows build: the same interface, other files – PawnIO and
//! administrator rights instead of udev / I2C, the UAC prompt instead of
//! Polkit (see `win::elevation`).

#[cfg_attr(windows, path = "diagnostics_windows.rs")]
pub mod diagnostics;
#[cfg_attr(windows, path = "report_windows.rs")]
pub mod report;
#[cfg_attr(windows, path = "runner_windows.rs")]
pub mod runner;

pub use diagnostics::{Diagnostics, Readiness};

/// This user may read and write `path` (a device node).
#[cfg(unix)]
pub fn accessible(path: &std::path::Path) -> bool {
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a NUL-terminated path that outlives the call.
    unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

/// What the helper did, step by step.
#[derive(Clone, Debug, PartialEq)]
pub struct HelperReport {
    pub steps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(windows, allow(dead_code))]
pub enum HelperError {
    /// The user closed the Polkit dialog, typed a wrong password, or said no
    /// to the UAC prompt.
    Cancelled,
    /// No `pkexec` / `flatpak-spawn` on this system (Linux).
    NoPolkit,
    /// Nothing asks for the password in this session (Sway, Hyprland, niri
    /// without an agent): pkexec gives up at once (Linux).
    NoAgent,
    /// (Linux.)
    NotFound,
    /// The change cannot be made automatically here; the text says how
    /// (Linux).
    Manual(String),
    Failed(String),
}

/// What the hardware report found, used for the hints shown in the interface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    pub dram_detected: usize,
    /// An SMBus controller OpenRGB uses for RAM exists (Windows: PawnIO is
    /// installed).
    pub dram_bus_supported: bool,
    /// `/dev/i2c-N` of that controller is readable and writable (Windows:
    /// and TuxRGB has administrator rights).
    pub dram_bus_accessible: bool,
    /// Kernel drivers bound to memory SPD EEPROMs (spd5118, ee1004…, Linux).
    pub spd_drivers: Vec<String>,
    /// The kernel parameter is there (Linux).
    pub acpi_lax: bool,
    pub smbus_vendor: Option<u16>,
    /// The RAM SMBus controller exists but no kernel driver is bound to it
    /// (firmware/ACPI refusal, typical on Gigabyte boards, Linux).
    pub smbus_unbound: bool,
    /// The chipset SMBus driver module is loaded (Linux).
    pub smbus_module_loaded: bool,
}
