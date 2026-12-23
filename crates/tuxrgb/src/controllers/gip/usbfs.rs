//! The few usbfs calls TuxRGB needs to drive a controller itself
//! (linux/usbdevice_fs.h): take an interface from its kernel driver,
//! exchange interrupt transfers, give the interface back.
//!
//! Structure sizes and ioctl numbers are those of the kernel headers on
//! 64-bit Linux, checked by the tests below.

use std::ffi::c_void;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;

const SUBMITURB: libc::c_ulong = 0x8038_550a;
const REAPURBNDELAY: libc::c_ulong = 0x4008_550d;
const DISCARDURB: libc::c_ulong = 0x550b;
const RELEASEINTERFACE: libc::c_ulong = 0x8004_5510;
const IOCTL: libc::c_ulong = 0xc010_5512;
const CONNECT: libc::c_int = 0x5517;
const DISCONNECT_CLAIM: libc::c_ulong = 0x8108_551b;
/// Only take the interface from the driver named.
const DISCONNECT_CLAIM_IF_DRIVER: u32 = 0x01;
const URB_TYPE_INTERRUPT: u8 = 1;

/// `struct usbdevfs_urb`.
#[repr(C)]
#[derive(Debug)]
pub struct Urb {
    kind: u8,
    endpoint: u8,
    pub status: i32,
    flags: u32,
    buffer: *mut c_void,
    buffer_length: i32,
    pub actual_length: i32,
    start_frame: i32,
    number_of_packets: i32,
    error_count: i32,
    signr: u32,
    usercontext: *mut c_void,
}

/// `struct usbdevfs_disconnect_claim`.
#[repr(C)]
struct DisconnectClaim {
    interface: u32,
    flags: u32,
    driver: [u8; 256],
}

/// `struct usbdevfs_ioctl`.
#[repr(C)]
struct IoctlRequest {
    ifno: libc::c_int,
    ioctl_code: libc::c_int,
    data: *mut c_void,
}

/// A transfer and its buffer, at a fixed address while the kernel holds it.
pub struct Transfer {
    urb: Box<Urb>,
    buffer: Box<[u8; 64]>,
    pub busy: bool,
}

// SAFETY: the raw pointers point into the transfer's own boxes; the
// transfer moves between threads only while the kernel does not hold it.
unsafe impl Send for Transfer {}

impl Transfer {
    pub fn new(endpoint: u8) -> Self {
        let mut buffer = Box::new([0u8; 64]);
        let urb = Box::new(Urb {
            kind: URB_TYPE_INTERRUPT,
            endpoint,
            status: 0,
            flags: 0,
            buffer: buffer.as_mut_ptr().cast(),
            buffer_length: 64,
            actual_length: 0,
            start_frame: 0,
            number_of_packets: 0,
            error_count: 0,
            signr: 0,
            usercontext: std::ptr::null_mut(),
        });
        Self {
            urb,
            buffer,
            busy: false,
        }
    }

    /// Whether `urb` (from [`Device::reap`]) is this transfer.
    pub fn is(&self, urb: *mut Urb) -> bool {
        std::ptr::eq(&raw const *self.urb, urb)
    }

    pub fn status(&self) -> i32 {
        self.urb.status
    }

    /// The data received.
    pub fn data(&self) -> &[u8] {
        let n = usize::try_from(self.urb.actual_length).unwrap_or(0).min(64);
        &self.buffer[..n]
    }

    /// Prepares the transfer to send `data` (at most 64 bytes).
    pub fn fill(&mut self, data: &[u8]) {
        let n = data.len().min(64);
        self.buffer[..n].copy_from_slice(&data[..n]);
        self.urb.buffer_length = n as i32;
    }

    /// Prepares the transfer to receive a whole report.
    pub fn receive(&mut self) {
        self.urb.buffer_length = 64;
    }
}

/// An opened USB device (`/dev/bus/usb/BBB/DDD`) and the interface taken.
pub struct Device {
    fd: OwnedFd,
    claimed: Option<u32>,
}

fn check(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

impl Device {
    pub fn open(node: &Path) -> io::Result<Self> {
        let path = std::ffi::CString::new(node.as_os_str().as_encoded_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: valid NUL-terminated path; the descriptor is owned at once.
        let fd = check(unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) })?;
        Ok(Self {
            // SAFETY: `fd` was just opened and is owned by nothing else.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            claimed: None,
        })
    }

    pub fn raw_fd(&self) -> libc::c_int {
        self.fd.as_raw_fd()
    }

    /// Takes `interface` from the kernel driver `driver` and claims it,
    /// only if that driver has it (never another one's).
    pub fn take_from(&mut self, interface: u32, driver: &str) -> io::Result<()> {
        let mut dc = DisconnectClaim {
            interface,
            flags: DISCONNECT_CLAIM_IF_DRIVER,
            driver: [0; 256],
        };
        let name = driver.as_bytes();
        dc.driver[..name.len().min(255)].copy_from_slice(&name[..name.len().min(255)]);
        // SAFETY: `dc` is a valid `usbdevfs_disconnect_claim`.
        check(unsafe { libc::ioctl(self.raw_fd(), DISCONNECT_CLAIM, &raw mut dc) })?;
        self.claimed = Some(interface);
        Ok(())
    }

    /// Hands the transfer to the kernel.
    pub fn submit(&self, t: &mut Transfer) -> io::Result<()> {
        t.urb.status = 0;
        t.urb.actual_length = 0;
        // SAFETY: the urb and its buffer live in boxes that stay put until
        // the transfer is reaped (or the interface released).
        check(unsafe { libc::ioctl(self.raw_fd(), SUBMITURB, &raw mut *t.urb) })?;
        t.busy = true;
        Ok(())
    }

    /// A finished transfer, if any (never waits).
    pub fn reap(&self) -> io::Result<Option<*mut Urb>> {
        let mut urb: *mut Urb = std::ptr::null_mut();
        // SAFETY: the kernel writes one pointer into `urb`.
        match check(unsafe { libc::ioctl(self.raw_fd(), REAPURBNDELAY, &raw mut urb) }) {
            Ok(_) => Ok(Some(urb)),
            Err(e) if e.raw_os_error() == Some(libc::EAGAIN) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Cancels a transfer the kernel still holds (reaped later).
    pub fn discard(&self, t: &mut Transfer) {
        // SAFETY: the urb is one this device submitted.
        unsafe {
            libc::ioctl(self.raw_fd(), DISCARDURB, &raw mut *t.urb);
        }
    }

    /// Gives the interface back: released, then its kernel driver binds to
    /// it again (xpad makes its gamepad again).
    pub fn give_back(&mut self) -> io::Result<()> {
        let Some(interface) = self.claimed.take() else {
            return Ok(());
        };
        let mut n = interface;
        // SAFETY: plain integer argument.
        let released = check(unsafe { libc::ioctl(self.raw_fd(), RELEASEINTERFACE, &raw mut n) });
        connect(self.raw_fd(), interface)?;
        released.map(|_| ())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Err(e) = self.give_back() {
            tracing::warn!("controller not given back to its driver: {e}");
        }
    }
}

/// Lets the kernel driver bind to `interface` again.
fn connect(fd: libc::c_int, interface: u32) -> io::Result<()> {
    let mut req = IoctlRequest {
        ifno: interface as libc::c_int,
        ioctl_code: CONNECT,
        data: std::ptr::null_mut(),
    };
    // SAFETY: `req` is a valid `usbdevfs_ioctl` without data.
    match check(unsafe { libc::ioctl(fd, IOCTL, &raw mut req) }) {
        Ok(_) => Ok(()),
        // A driver has it already.
        Err(e) if e.raw_os_error() == Some(libc::EBUSY) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Lets the kernel driver bind again to an interface left without one
/// (TuxRGB stopped without giving the controller back).
pub fn reconnect(node: &Path, interface: u32) -> io::Result<()> {
    let device = Device::open(node)?;
    connect(device.raw_fd(), interface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// Values printed by a C program built against linux/usbdevice_fs.h.
    #[test]
    fn layouts_match_the_kernel_headers() {
        assert_eq!(size_of::<Urb>(), 56);
        assert_eq!(offset_of!(Urb, status), 4);
        assert_eq!(offset_of!(Urb, flags), 8);
        assert_eq!(offset_of!(Urb, buffer), 16);
        assert_eq!(offset_of!(Urb, buffer_length), 24);
        assert_eq!(offset_of!(Urb, actual_length), 28);
        assert_eq!(offset_of!(Urb, start_frame), 32);
        assert_eq!(offset_of!(Urb, error_count), 40);
        assert_eq!(offset_of!(Urb, signr), 44);
        assert_eq!(offset_of!(Urb, usercontext), 48);
        assert_eq!(size_of::<IoctlRequest>(), 16);
        assert_eq!(size_of::<DisconnectClaim>(), 264);
        // _IOR('U', 10, struct usbdevfs_urb): the size is in the number.
        assert_eq!((SUBMITURB >> 16) & 0x3fff, 56);
        assert_eq!((DISCONNECT_CLAIM >> 16) & 0x3fff, 264);
        assert_eq!((IOCTL >> 16) & 0x3fff, 16);
    }

    #[test]
    fn transfers_carry_their_data() {
        let mut t = Transfer::new(0x02);
        t.fill(&[1, 2, 3]);
        assert_eq!(t.urb.buffer_length, 3);
        assert_eq!(t.urb.endpoint, 0x02);
        assert!(std::ptr::eq(t.urb.buffer.cast::<u8>(), t.buffer.as_ptr()));
        t.urb.actual_length = 2;
        assert_eq!(t.data(), &[1, 2]);
        t.urb.actual_length = 1000;
        assert_eq!(t.data().len(), 64, "never past the buffer");
        let p = &raw mut *t.urb;
        assert!(t.is(p));
        assert!(!Transfer::new(0x81).is(p));
    }

    #[test]
    fn a_missing_device_is_an_error() {
        assert!(Device::open(Path::new("/dev/bus/usb/999/999")).is_err());
        assert!(reconnect(Path::new("/nonexistent"), 0).is_err());
    }
}
