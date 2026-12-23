//! Kernel uevents (netlink): a controller plugged in, connected, gone, or
//! its battery changing. A thread asleep in `recv` until the kernel says
//! something: nothing runs while nothing happens.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// Subsystems whose events may change the controllers shown.
const WATCHED: &[&str] = &["input", "leds", "power_supply"];

/// Calls `on_event(action, subsystem, devpath)` for each event of a
/// [`WATCHED`] subsystem. `false` when the kernel's events cannot be
/// received (sandbox): the caller then looks now and then instead.
pub fn spawn(on_event: impl Fn(String, String, String) + Send + 'static) -> bool {
    // SAFETY: plain socket creation; the descriptor is owned right after.
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            libc::NETLINK_KOBJECT_UEVENT,
        )
    };
    if fd < 0 {
        tracing::info!("no kernel uevents: controllers looked for every few seconds");
        return false;
    }
    // SAFETY: `fd` was just created and is owned by nothing else.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: zeroed is a valid `sockaddr_nl`.
    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    // Group 1: the kernel's own events.
    addr.nl_groups = 1;
    // SAFETY: `addr` is a valid `sockaddr_nl` of the given size.
    let bound = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            (&raw const addr).cast::<libc::sockaddr>(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if bound < 0 {
        tracing::info!("kernel uevents refused: controllers looked for every few seconds");
        return false;
    }
    std::thread::Builder::new()
        .name("tuxrgb-uevents".into())
        .spawn(move || listen(&fd, &on_event))
        .is_ok()
}

fn listen(fd: &OwnedFd, on_event: &dyn Fn(String, String, String)) {
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        // SAFETY: zeroed is a valid `sockaddr_nl`.
        let mut from: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t;
        // SAFETY: `buf` and `from` are valid for the sizes given.
        let n = unsafe {
            libc::recvfrom(
                fd.as_raw_fd(),
                buf.as_mut_ptr().cast(),
                buf.len(),
                0,
                (&raw mut from).cast::<libc::sockaddr>(),
                &raw mut len,
            )
        };
        if n < 0 {
            match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::EINTR) => continue,
                // Events were lost while many came at once (a hub plugged
                // in): look at everything again.
                Some(libc::ENOBUFS) => {
                    on_event("add".into(), "input".into(), String::new());
                    continue;
                }
                _ => return,
            }
        }
        // Only the kernel's messages (port 0), never another program's.
        if from.nl_pid != 0 {
            continue;
        }
        if let Some((action, subsystem, devpath)) = parse(&buf[..n as usize])
            && WATCHED.contains(&subsystem.as_str())
        {
            on_event(action, subsystem, devpath);
        }
    }
}

/// `action@devpath\0KEY=value\0…` → (ACTION, SUBSYSTEM, DEVPATH).
fn parse(msg: &[u8]) -> Option<(String, String, String)> {
    let (mut action, mut subsystem, mut devpath) = (None, None, None);
    for field in msg.split(|b| *b == 0) {
        let Ok(f) = std::str::from_utf8(field) else {
            continue;
        };
        if let Some(v) = f.strip_prefix("ACTION=") {
            action = Some(v);
        } else if let Some(v) = f.strip_prefix("SUBSYSTEM=") {
            subsystem = Some(v);
        } else if let Some(v) = f.strip_prefix("DEVPATH=") {
            devpath = Some(v);
        }
    }
    Some((
        action?.to_owned(),
        subsystem?.to_owned(),
        devpath?.to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_messages_are_read() {
        let msg =
            b"add@/devices/pci0000:00/usb1/1-4/1-4:1.0/gip0/gip0.0/leds/gip0.0:white:status\0\
ACTION=add\0DEVPATH=/devices/pci0000:00/usb1/1-4/1-4:1.0/gip0/gip0.0/leds/gip0.0:white:status\0\
SUBSYSTEM=leds\0SEQNUM=4242\0";
        let (a, s, d) = parse(msg).unwrap();
        assert_eq!((a.as_str(), s.as_str()), ("add", "leds"));
        assert!(d.ends_with("gip0.0:white:status"));
        assert!(parse(b"libudev\0garbage").is_none());
        assert!(parse(b"").is_none());
    }

    #[test]
    fn the_socket_opens_or_says_it_cannot() {
        // Containers may refuse it: either way, no panic and an answer.
        let _ = spawn(|_, _, _| {});
    }
}
