//! Reactive inputs for TuxRGB, all native Wayland / PipeWire:
//!
//! * [`audio`]    – captures the default output's monitor through PipeWire
//!   (what you hear), no PulseAudio emulation and no X11.
//! * [`analyzer`] – real FFT (realfft), Hann window, log-spaced bands, AGC
//!   and beat detection.
//! * [`screen`]   – asks the xdg-desktop-portal ScreenCast interface for a
//!   monitor stream (KDE/GNOME dialog), then reads it with PipeWire and keeps
//!   a tiny downscaled frame for the Screen Sync effect.
//! * [`hardware`] – CPU / GPU / memory sensors (Hardware Sync).
//! * [`shader`]   – GLSL shaders rendered off-screen by the GPU (wgpu).
//!
//! Capture threads only run while an effect needs them.
//!
//! The Windows build swaps the platform parts behind the same API:
//! WASAPI loopback for [`audio`], GDI for [`screen`], Windows counters for
//! [`hardware`]; the analysis, the sampling and the shaders are shared.

pub mod analyzer;
#[cfg_attr(windows, path = "audio_windows.rs")]
pub mod audio;
pub mod hardware;
#[cfg(windows)]
pub mod pawnio;
mod sampling;
#[cfg_attr(windows, path = "screen_windows.rs")]
pub mod screen;
pub mod shader;
#[cfg(windows)]
pub mod superio;
mod worker;

#[derive(Debug)]
pub enum CaptureError {
    /// Audio capture (PipeWire on Linux, WASAPI on Windows).
    PipeWire(String),
    /// This system has no PipeWire at all: trying again changes nothing.
    NoPipeWire,
    /// Screen capture (ScreenCast portal on Linux, GDI on Windows).
    Portal(String),
    Cancelled,
    Shader(String),
}

/// In the language of the interface: these texts are shown as they are.
impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use tuxrgb_core::i18n::{fill, tr};
        let (template, detail) = match self {
            Self::PipeWire(e) if cfg!(windows) => ("WASAPI : {}", e),
            Self::PipeWire(e) => ("PipeWire : {}", e),
            Self::NoPipeWire => {
                return f.write_str(tr("PipeWire n'est pas installé sur ce système"));
            }
            Self::Portal(e) if cfg!(windows) => ("capture d'écran : {}", e),
            Self::Portal(e) => ("portail ScreenCast : {}", e),
            Self::Cancelled => return f.write_str(tr("capture annulée par l'utilisateur")),
            Self::Shader(e) => ("shader : {}", e),
        };
        f.write_str(&fill(tr(template), &[&tr(detail)]))
    }
}

impl std::error::Error for CaptureError {}
