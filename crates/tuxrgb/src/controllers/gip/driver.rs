//! Drives one wired Xbox controller: takes it from xpad, puts a copy of
//! xpad's gamepad in its place, forwards the controller's reports to it,
//! plays the rumble games ask for and sets the Xbox button light. Gives it
//! back to xpad when stopped, when the controller goes away or when
//! anything goes wrong: the controller always ends up with a driver.

use super::uinput::{self, Caps, Identity, Pad, Rumble};
use super::usbfs::{Device, Transfer};
use super::{Model, Seq};
use crossbeam_channel::{Receiver, Sender};
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// What TuxRGB needs to drive a wired controller, read while xpad had it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// `/dev/bus/usb/BBB/DDD`.
    pub node: PathBuf,
    pub interface: u32,
    pub ep_in: u8,
    pub ep_out: u8,
    pub model: Model,
    /// xpad's gamepad, copied.
    pub identity: Identity,
    pub caps: Caps,
}

/// Why a driver ends when the controller goes away (not a failure: it is
/// driven again when plugged back).
pub const UNPLUGGED: &str = "controller unplugged";

#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    /// The USB device or /dev/uinput cannot be opened: TuxRGB's access
    /// rules are missing.
    Access,
    /// The controller is not xpad's (another driver or program has it).
    Busy,
    Failed(String),
}

fn start_error(e: &std::io::Error) -> StartError {
    match e.raw_os_error() {
        Some(libc::EACCES | libc::EPERM) => StartError::Access,
        Some(libc::EBUSY) => StartError::Busy,
        _ => StartError::Failed(e.to_string()),
    }
}

enum Cmd {
    Light(u32),
    Stop,
}

/// Handle on the thread driving one controller.
pub struct Driver {
    tx: Sender<Cmd>,
    wake: Arc<OwnedFd>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn wake(fd: &OwnedFd) {
    let one: u64 = 1;
    // SAFETY: writes 8 bytes to an eventfd.
    unsafe {
        libc::write(fd.as_raw_fd(), (&raw const one).cast(), 8);
    }
}

impl Driver {
    /// Takes the controller and starts driving it, its light at `light`.
    /// `on_end` runs when the thread ends on its own (controller gone, an
    /// error), with the reason; not when it was asked to stop.
    pub fn start(
        target: Target,
        light: u32,
        uinput_path: &Path,
        on_end: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Result<Self, StartError> {
        // Everything that can be refused is tried before xpad lets go.
        let mut device = Device::open(&target.node).map_err(|e| start_error(&e))?;
        let pad_fd = uinput::open(uinput_path).map_err(|e| start_error(&e))?;
        // SAFETY: plain eventfd creation; owned at once.
        let raw = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if raw < 0 {
            return Err(StartError::Failed(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        // SAFETY: just created, owned by nothing else.
        let wake_fd = Arc::new(unsafe { OwnedFd::from_raw_fd(raw) });
        device
            .take_from(target.interface, "xpad")
            .map_err(|e| start_error(&e))?;
        // From here on, `device` gives the controller back when dropped.
        let pad = Pad::create(pad_fd, &target.identity, &target.caps)
            .map_err(|e| StartError::Failed(format!("virtual gamepad: {e}")))?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let thread_wake = wake_fd.clone();
        let thread = std::thread::Builder::new()
            .name("tuxrgb-xbox-usb".into())
            .spawn(move || {
                // A bug must not leave the page saying TuxRGB drives it:
                // unwinding gives the controller back (`Device` is dropped),
                // and the page is told.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(device, pad, &target, light, &rx, &thread_wake)
                }))
                .unwrap_or_else(|_| Err("internal error".to_owned()));
                // Stopped when asked: nothing to report.
                if let Err(e) = result {
                    on_end(Some(e));
                }
            })
            .map_err(|e| StartError::Failed(e.to_string()))?;
        Ok(Self {
            tx,
            wake: wake_fd,
            thread: Some(thread),
        })
    }

    /// Sets the Xbox button light (0–50).
    pub fn light(&self, value: u32) {
        let _ = self.tx.send(Cmd::Light(value));
        wake(&self.wake);
    }

    /// Gives the controller back to xpad and waits for it.
    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
        wake(&self.wake);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.halt();
    }
}

/// Packets waiting to be sent, and the transfers carrying them.
struct Out {
    queue: VecDeque<Vec<u8>>,
    transfers: Vec<Transfer>,
    /// The start-up packets failed: the controller does not answer TuxRGB.
    errors: u32,
}

impl Out {
    fn flush(&mut self, device: &Device) -> std::io::Result<()> {
        while !self.queue.is_empty() {
            let Some(t) = self.transfers.iter_mut().find(|t| !t.busy) else {
                return Ok(());
            };
            if let Some(p) = self.queue.pop_front() {
                t.fill(&p);
                device.submit(t)?;
            }
        }
        Ok(())
    }
}

fn run(
    mut device: Device,
    pad: Pad,
    target: &Target,
    light: u32,
    rx: &Receiver<Cmd>,
    wake: &OwnedFd,
) -> Result<(), String> {
    let mut ins: Vec<Transfer> = (0..4).map(|_| Transfer::new(target.ep_in)).collect();
    let mut out = Out {
        queue: VecDeque::new(),
        transfers: (0..4).map(|_| Transfer::new(target.ep_out)).collect(),
        errors: 0,
    };
    let result = drive(&device, &pad, target, light, rx, wake, &mut ins, &mut out);
    // Our gamepad goes first (never two at once), then xpad gets the
    // controller back and makes its own. Transfers still held by the
    // kernel are cancelled when the interface is released.
    for t in ins.iter_mut().chain(out.transfers.iter_mut()) {
        if t.busy {
            device.discard(t);
        }
    }
    drop(pad);
    let given = device.give_back();
    drop(device);
    match (result, given) {
        (Err(e), _) => Err(e),
        (Ok(()), Err(e)) => Err(format!("controller not given back to xpad: {e}")),
        (Ok(()), Ok(())) => Ok(()),
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    device: &Device,
    pad: &Pad,
    target: &Target,
    mut light: u32,
    rx: &Receiver<Cmd>,
    wake: &OwnedFd,
    ins: &mut [Transfer],
    out: &mut Out,
) -> Result<(), String> {
    // The device went away (submit and reap fail once it is unplugged):
    // not a failure, TuxRGB drives it again when it is back.
    let gone = |e: std::io::Error| match e.raw_os_error() {
        Some(libc::ENODEV | libc::ESHUTDOWN) => UNPLUGGED.to_owned(),
        _ => format!("USB: {e}"),
    };
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos() as u8);
    let mut seq = Seq::starting_at(started);
    let paddles = super::paddle_codes(&target.caps.keys);
    let mut rumble = Rumble::default();
    let mut motors = (0u16, 0u16);
    let mut in_errors = 0u32;
    for t in ins.iter_mut() {
        t.receive();
        device.submit(t).map_err(gone)?;
    }
    out.queue
        .extend(super::startup(&target.model, light, &mut seq));
    loop {
        out.flush(device).map_err(gone)?;
        let now = Instant::now();
        let timeout = rumble.next_change(now).map_or(-1, |t| {
            i32::try_from((t - now).as_millis() + 1).unwrap_or(i32::MAX)
        });
        let mut fds = [
            libc::pollfd {
                fd: device.raw_fd(),
                events: libc::POLLOUT,
                revents: 0,
            },
            libc::pollfd {
                fd: pad.raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: `fds` is a valid array of three pollfd.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 3, timeout) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(e.to_string());
        }
        if fds[2].revents & libc::POLLIN != 0 {
            let mut count = 0u64;
            // SAFETY: reads the eventfd's 8-byte counter.
            unsafe {
                libc::read(wake.as_raw_fd(), (&raw mut count).cast(), 8);
            }
            for cmd in rx.try_iter() {
                match cmd {
                    Cmd::Stop => return Ok(()),
                    Cmd::Light(v) if v != light => {
                        light = v;
                        out.queue
                            .push_back(super::light(light, seq.next()).to_vec());
                    }
                    Cmd::Light(_) => {}
                }
            }
        }
        if fds[1].revents & libc::POLLIN != 0
            && let Err(e) = pad.serve(&mut rumble)
        {
            tracing::warn!("rumble request: {e}");
        }
        let level = rumble.level(Instant::now());
        if level != motors {
            motors = level;
            out.queue
                .push_back(super::rumble(level.0, level.1, seq.next()).to_vec());
        }
        if fds[0].revents & (libc::POLLHUP | libc::POLLERR) != 0
            && fds[0].revents & libc::POLLOUT == 0
        {
            return Err(UNPLUGGED.into());
        }
        while let Some(urb) = device.reap().map_err(gone)? {
            if let Some(t) = ins.iter_mut().find(|t| t.is(urb)) {
                t.busy = false;
                match -t.status() {
                    0 => {
                        in_errors = 0;
                        let report = super::parse(&target.model, t.data(), paddles);
                        if let Some(ack) = report.ack {
                            out.queue.push_front(ack.to_vec());
                        }
                        if report.announce {
                            // Restarted (resume, reconnection): start it again,
                            // with the light.
                            out.queue
                                .extend(super::startup(&target.model, light, &mut seq));
                        }
                        if let Err(e) = pad.emit(&report.events) {
                            tracing::warn!("virtual gamepad: {e}");
                        }
                    }
                    libc::ESHUTDOWN | libc::ENODEV | libc::ENOENT | libc::ECONNRESET => {
                        return Err(UNPLUGGED.into());
                    }
                    e => {
                        in_errors += 1;
                        if in_errors > 20 {
                            return Err(format!("USB: {}", std::io::Error::from_raw_os_error(e)));
                        }
                    }
                }
                t.receive();
                device.submit(t).map_err(gone)?;
            } else if let Some(t) = out.transfers.iter_mut().find(|t| t.is(urb)) {
                t.busy = false;
                if t.status() != 0 {
                    out.errors += 1;
                    if out.errors > 10 {
                        return Err(format!(
                            "the controller refuses TuxRGB's packets ({})",
                            std::io::Error::from_raw_os_error(-t.status())
                        ));
                    }
                } else {
                    out.errors = 0;
                }
            }
        }
    }
}
