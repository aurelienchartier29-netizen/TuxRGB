//! One TuxRGB at a time – and one OpenRGB server – driving the hardware: a
//! second launch asks the running one to come forward, and ends. How they
//! find each other depends on the system: `linux.rs` (D-Bus),
//! `win/instance.rs` (named mutex and hidden window).

use std::sync::{Mutex, OnceLock};
use tokio::sync::mpsc::UnboundedReceiver;

#[cfg_attr(windows, path = "../win/instance.rs")]
#[cfg_attr(not(windows), path = "linux.rs")]
mod system;
pub use system::*;

/// What a second launch asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivateRequest {
    /// `--reset-hardware`: show the hardware access wizard.
    pub reset_hardware: bool,
    /// `--minimized` (autostart): nothing to show.
    pub minimized: bool,
}

pub enum Role {
    /// This process is the instance (or nothing can tell).
    Primary,
    /// Another TuxRGB is running and has been asked to come forward.
    Secondary,
}

static ACTIVATIONS: OnceLock<Mutex<Option<UnboundedReceiver<ActivateRequest>>>> = OnceLock::new();

/// This process is the instance: `requests` come from the later launches.
fn listen_to(requests: UnboundedReceiver<ActivateRequest>) {
    let _ = ACTIVATIONS.set(Mutex::new(Some(requests)));
}

/// Activation requests received by the primary instance (taken once by the
/// services worker).
pub fn take_activations() -> Option<UnboundedReceiver<ActivateRequest>> {
    ACTIVATIONS.get()?.lock().ok()?.take()
}
