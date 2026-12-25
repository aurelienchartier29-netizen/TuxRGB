//! The files of the AppImage, until the very end.
//!
//! An AppImage is a file system in a file: a small program of its own (the
//! AppImage runtime) mounts it and stays beside TuxRGB. When a session ends,
//! systemd tells every program of a group to stop, and that one obeys at
//! once: the files went away under TuxRGB and OpenRGB, which crashed (SIGBUS)
//! before they had turned the LEDs off. KDE Plasma ends the session *before*
//! it asks for the shutdown: a TuxRGB started with the session left the LEDs
//! lit, one started by hand did not (up to 4.7.1).
//!
//! That program gets a scope of its own, which systemd does not tell to stop:
//! it ends by itself, right after TuxRGB. (Without systemd nothing is needed:
//! the shutdown is announced before the programs are told to stop.)

use std::collections::HashSet;
use std::os::fd::RawFd;
use std::path::Path;
use std::time::Duration;

/// Where the runtime leaves the folder of the mount open.
const FOLDER: RawFd = 1023;

/// The program that holds the mount.
#[derive(Debug, PartialEq)]
struct Keeper {
    pid: u32,
    /// TuxRGB's end of the pipe between both: once it is closed everywhere,
    /// the program unmounts the AppImage and ends.
    pipe: RawFd,
}

/// The pipes a process has open.
fn pipes(pid: &str) -> Vec<(RawFd, String)> {
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| {
            let fd = e.file_name().to_str()?.parse().ok()?;
            let target = std::fs::read_link(e.path()).ok()?;
            let target = target.to_str()?;
            target.starts_with("pipe:").then(|| (fd, target.to_owned()))
        })
        .collect()
}

/// Looks for the program that holds the mount of `image`: it runs the
/// AppImage itself, and has the other end of one of this process's pipes.
fn keeper(image: &Path) -> Option<Keeper> {
    // (Not the standard input and outputs, which any program may share.)
    let mut ours = pipes("self");
    ours.retain(|(fd, _)| *fd > libc::STDERR_FILENO);
    let me = std::process::id();
    std::fs::read_dir("/proc").ok()?.flatten().find_map(|e| {
        let name = e.file_name();
        let name = name.to_str()?;
        let pid: u32 = name.parse().ok()?;
        if pid == me || std::fs::read_link(e.path().join("exe")).ok()? != image {
            return None;
        }
        let theirs: HashSet<String> = pipes(name).into_iter().map(|(_, p)| p).collect();
        let (pipe, _) = ours.iter().find(|(_, p)| theirs.contains(p))?;
        Some(Keeper { pid, pipe: *pipe })
    })
}

/// Asks the user's systemd for a scope with `pid` alone, which is not told to
/// stop with the session. Its name.
async fn own_scope(conn: &zbus::Connection, pid: u32) -> zbus::Result<String> {
    use zbus::zvariant::Value;
    let scope = format!("tuxrgb-appimage-{pid}.scope");
    // (A signal that a running program does not notice; ended for good if
    // TuxRGB itself does not end.)
    let properties: Vec<(&str, Value<'_>)> = vec![
        ("Description", "TuxRGB AppImage (mount)".into()),
        ("Slice", "app.slice".into()),
        ("PIDs", vec![pid].into()),
        ("KillSignal", libc::SIGCONT.into()),
        ("TimeoutStopUSec", 10_000_000_u64.into()),
        ("CollectMode", "inactive-or-failed".into()),
    ];
    let auxiliary: Vec<(&str, Vec<(&str, Value<'_>)>)> = Vec::new();
    conn.call_method(
        Some("org.freedesktop.systemd1"),
        "/org/freedesktop/systemd1",
        Some("org.freedesktop.systemd1.Manager"),
        "StartTransientUnit",
        &(scope.as_str(), "fail", properties, auxiliary),
    )
    .await?;
    Ok(scope)
}

/// Keeps the files of the AppImage until TuxRGB has ended.
pub async fn until_the_end() {
    let Some(image) = std::env::var_os("APPIMAGE") else {
        return;
    };
    let found = tokio::task::spawn_blocking(move || {
        let image = std::fs::canonicalize(image).ok()?;
        keeper(&image)
    })
    .await
    .ok()
    .flatten();
    let Some(keeper) = found else {
        // (APPIMAGE_EXTRACT_AND_RUN: real files.)
        tracing::debug!("no program holds the AppImage's files");
        return;
    };
    // The programs TuxRGB starts do not hold the mount with it: after an
    // update, the old AppImage stayed there as long as the new one ran.
    for fd in [keeper.pipe, FOLDER] {
        // SAFETY: a flag of a descriptor that is this process's own; one
        // that is not open is refused.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    let asked = async { own_scope(&zbus::Connection::session().await?, keeper.pid).await };
    let scope = match asked.await {
        Ok(s) => s,
        Err(e) => {
            tracing::info!("the AppImage's files may go before TuxRGB: {e}");
            return;
        }
    };
    // (systemd answers before it has done it.)
    for _ in 0..20 {
        let group = tokio::fs::read_to_string(format!("/proc/{}/cgroup", keeper.pid)).await;
        if group.is_ok_and(|g| g.contains(&scope)) {
            tracing::info!("the AppImage's files stay until TuxRGB has ended");
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    // (Outside of the user's own systemd, for example: the shutdown is
    // announced first there.)
    tracing::info!("systemd did not keep the AppImage's files ({scope})");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue};

    #[test]
    fn the_program_that_holds_the_mount_is_found() {
        use std::os::fd::AsRawFd;
        let dir = std::env::temp_dir().join(format!("tuxrgb-mount-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.canonicalize().unwrap().join("Test.AppImage");
        std::fs::copy("/bin/sh", &image).unwrap();
        assert_eq!(keeper(&image), None);
        // One that runs "the AppImage" without a pipe of ours…
        let mut other = Command::new(&image)
            .args(["-c", "while :; do sleep 1; done"])
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        // … and one that has the other end of a pipe.
        let mut holds = Command::new(&image)
            .args(["-c", "read x"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pipe = holds.stdin.as_ref().unwrap().as_raw_fd();
        let pid = holds.id();
        let found = keeper(&image);
        for p in [&mut other, &mut holds] {
            p.kill().unwrap();
            p.wait().unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found, Some(Keeper { pid, pipe }));
    }

    /// What systemd is asked for (`man systemd.scope`, `systemd.kill`).
    type Asked = (String, String, HashMap<String, OwnedValue>);
    struct Systemd(Arc<Mutex<Option<Asked>>>);

    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl Systemd {
        #[zbus(name = "StartTransientUnit")]
        fn start_transient_unit(
            &self,
            name: String,
            mode: String,
            properties: Vec<(String, OwnedValue)>,
            _auxiliary: Vec<(String, Vec<(String, OwnedValue)>)>,
        ) -> OwnedObjectPath {
            *self.0.lock().unwrap() = Some((name, mode, properties.into_iter().collect()));
            OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/1").unwrap()
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn its_scope_is_not_told_to_stop() {
        use std::io::BufRead;
        let Ok(mut daemon) = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
        else {
            eprintln!("no dbus-daemon: skipped");
            return;
        };
        let mut address = String::new();
        std::io::BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let bus = || zbus::connection::Builder::address(address.trim()).unwrap();
        let asked = Arc::new(Mutex::new(None));
        let _systemd = bus()
            .name("org.freedesktop.systemd1")
            .unwrap()
            .serve_at("/org/freedesktop/systemd1", Systemd(asked.clone()))
            .unwrap()
            .build()
            .await
            .unwrap();
        let conn = bus().build().await.unwrap();
        let scope = own_scope(&conn, 4242).await;
        daemon.kill().unwrap();
        daemon.wait().unwrap();
        let (name, mode, properties) = asked.lock().unwrap().take().unwrap();
        assert_eq!(scope.unwrap(), name);
        assert_eq!(
            (name.as_str(), mode.as_str()),
            ("tuxrgb-appimage-4242.scope", "fail")
        );
        let pids: Vec<u32> = properties["PIDs"].try_clone().unwrap().try_into().unwrap();
        assert_eq!(pids, [4242]);
        // A signal that changes nothing for a program that runs, in the
        // default mode: with "mixed", a scope is killed at once.
        let signal: i32 = (&properties["KillSignal"]).try_into().unwrap();
        assert_eq!(signal, libc::SIGCONT);
        assert!(!properties.contains_key("KillMode"));
        let wait: u64 = (&properties["TimeoutStopUSec"]).try_into().unwrap();
        assert!(Duration::from_micros(wait) > Duration::from_secs(5));
    }
}
