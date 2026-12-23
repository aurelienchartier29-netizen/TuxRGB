//! The desktop went away under TuxRGB (4.7.1).
//!
//! When the compositor crashes, its programs lose their windows and end:
//! TuxRGB turns the LEDs off and stops, as at a logout. KDE and COSMIC start
//! their compositor again within a second or two, and the user, who did not
//! close TuxRGB, finds the computer dark. So TuxRGB waits a moment for the
//! desktop to come back, and comes back with it, as it was.
//!
//! At a real logout nobody comes back: the session manager's signals end
//! the wait at once, and it is short in any case.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// TuxRGB ends because it was asked to.
static LEAVING: AtomicBool = AtomicBool::new(false);
/// The services read the signals (see [`listen`]).
static HEARD: AtomicBool = AtomicBool::new(false);
/// Its window is open.
static WINDOW: AtomicBool = AtomicBool::new(false);

/// When it last came back, in seconds since 1970 (given to the next one).
const LAST_TIME: &str = "TUXRGB_CAME_BACK_AT";
/// Coming back twice within this time would be a loop (a graphics driver
/// that takes the desktop down each time a window opens…).
const NOT_AGAIN: Duration = Duration::from_secs(180);
/// Longest wait for the desktop.
const PATIENCE: Duration = Duration::from_secs(15);

/// Quitting: from the menu, by a signal, for an update, or because the
/// computer is being turned off.
pub fn leaving() {
    LEAVING.store(true, Ordering::Relaxed);
}

/// The shutdown was cancelled.
pub fn staying() {
    LEAVING.store(false, Ordering::Relaxed);
}

/// The signals that ask a program to end.
const END: [i32; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// Just before the window's event loop: a signal that asks TuxRGB to end is
/// kept, even one that comes while that loop is ending. (At a shutdown, the
/// desktop and TuxRGB are told to stop together: the signal was lost if the
/// desktop was faster, and TuxRGB waited fifteen seconds for it, 4.7.1.)
pub fn listen() {
    for s in END {
        let action = move || {
            leaving();
            // Nobody reads them yet: TuxRGB ends at once, as usual.
            if !HEARD.load(Ordering::Relaxed) {
                // SAFETY: both are allowed in a signal handler.
                unsafe {
                    libc::signal(s, libc::SIG_DFL);
                    libc::raise(s);
                }
            }
        };
        // SAFETY: the action only does what a signal handler may do.
        if let Err(e) = unsafe { signal_hook_registry::register(s, action) } {
            tracing::debug!("signal {s}: {e}");
        }
    }
}

/// The services read the signals from now on.
pub fn heard() {
    HEARD.store(true, Ordering::Relaxed);
}

pub fn window_open(open: bool) {
    WINDOW.store(open, Ordering::Relaxed);
}

/// The socket of this session's compositor.
pub fn wayland_socket() -> Option<PathBuf> {
    let name = std::env::var_os("WAYLAND_DISPLAY")
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "wayland-0".into());
    let name = PathBuf::from(name);
    if name.is_absolute() {
        return Some(name);
    }
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(name))
}

/// Waits until something answers on `socket`, unless TuxRGB is told to end.
fn answers(socket: &Path, patience: Duration, leaving: &AtomicBool) -> bool {
    let deadline = Instant::now() + patience;
    while Instant::now() < deadline && !leaving.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
        if UnixStream::connect(socket).is_ok() {
            return true;
        }
    }
    false
}

/// Too soon after the last time (`last`, as found in [`LAST_TIME`]).
fn too_soon(last: Option<&str>, now: u64) -> bool {
    last.and_then(|v| v.parse::<u64>().ok())
        .is_some_and(|at| now.saturating_sub(at) < NOT_AGAIN.as_secs())
}

/// The event loop is over, the LEDs are off. If nobody asked for it, starts
/// TuxRGB again once the desktop is there again.
pub fn with_the_desktop() {
    if LEAVING.load(Ordering::Relaxed) || crate::args().screenshot_tour.is_some() {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if too_soon(std::env::var(LAST_TIME).ok().as_deref(), now) {
        tracing::warn!("the desktop went away again: TuxRGB stops");
        return;
    }
    let Some(socket) = wayland_socket() else {
        return;
    };
    // From here on, a logout or a shutdown ends TuxRGB without a wait.
    for s in END {
        // SAFETY: the default action, the event loop that used them is gone.
        unsafe { libc::signal(s, libc::SIG_DFL) };
    }
    // (One that came just before.)
    if LEAVING.load(Ordering::Relaxed) {
        return;
    }
    tracing::warn!("the desktop went away: waiting for it");
    if !answers(&socket, PATIENCE, &LEAVING) {
        tracing::info!("it did not come back: TuxRGB stops");
        return;
    }
    // Its panel and its services, too.
    std::thread::sleep(Duration::from_millis(1500));
    // (Not a desktop on its way out, whose door is still open.)
    if UnixStream::connect(&socket).is_err() {
        tracing::info!("it went away for good: TuxRGB stops");
        return;
    }
    tracing::info!("the desktop is back: TuxRGB starts again");
    let mut args = Vec::new();
    if !WINDOW.load(Ordering::Relaxed) {
        args.push("--minimized");
    }
    if crate::args().software_render {
        args.push("--software-render");
    }
    // SAFETY: the other threads are over or idle; the environment is only
    // read by the process started next.
    unsafe { std::env::set_var(LAST_TIME, now.to_string()) };
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        if let Err(e) = crate::update::restart(Path::new(&appimage), &args) {
            tracing::warn!("cannot start again: {e}");
        }
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        use std::os::unix::process::CommandExt;
        let e = std::process::Command::new(exe).args(&args).exec();
        tracing::warn!("cannot start again: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_back_once() {
        assert!(!too_soon(None, 1000));
        assert!(!too_soon(Some("é"), 1000));
        assert!(too_soon(Some("990"), 1000));
        assert!(!too_soon(Some("100"), 1000));
        // A clock set back meanwhile: no loop either.
        assert!(too_soon(Some("5000"), 1000));
    }

    #[test]
    fn the_desktop_is_there_when_it_answers() {
        let path = std::env::temp_dir().join(format!("tuxrgb-wl-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let no = AtomicBool::new(false);
        assert!(
            !answers(&path, Duration::from_millis(300), &no),
            "no socket"
        );
        // Told to end meanwhile: no wait.
        let since = Instant::now();
        assert!(!answers(&path, PATIENCE, &AtomicBool::new(true)));
        assert!(since.elapsed() < Duration::from_secs(1));
        // Left behind by a compositor that crashed.
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        assert!(
            !answers(&path, Duration::from_millis(300), &no),
            "nobody behind"
        );
        std::fs::remove_file(&path).unwrap();
        let place = path.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            std::os::unix::net::UnixListener::bind(place).unwrap()
        });
        assert!(answers(&path, Duration::from_secs(5), &no));
        drop(t.join());
        let _ = std::fs::remove_file(&path);
    }
}
