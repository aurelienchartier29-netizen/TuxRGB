//! Running short helper programs (`nvidia-smi`, `journalctl`…) without ever
//! waiting on them forever: a tool that hangs (driver trouble, huge journal)
//! is killed after a deadline instead of freezing the thread that asked.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What a command printed, if it exited successfully within `timeout`.
///
/// Read on a helper thread while the command runs, so a large output can
/// never fill the pipe and block the program; no more than `max_bytes` of it
/// are kept. Standard input and error are closed.
pub fn output_with_timeout(
    mut cmd: Command,
    timeout: Duration,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, printed) = mpsc::channel();
    // (No thread to spare: the pipe closes, the command ends by itself.)
    let _ = std::thread::Builder::new()
        .name("tuxrgb-cmd-out".into())
        .spawn(move || {
            let mut out = Vec::new();
            let _ = (&mut stdout).take(max_bytes as u64).read_to_end(&mut out);
            let _ = std::io::copy(&mut stdout, &mut std::io::sink());
            let _ = send.send(out);
        });
    // All of it is there when the pipe closes. A process the command left
    // behind can keep it open for ever: not waited for past the deadline.
    let out = printed.recv_timeout(timeout).ok();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return out.filter(|_| status.success()),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                end(&mut child);
                return None;
            }
        }
    }
}

/// Kills a process and waits for its end, a fifth of a second at most: one
/// held by a driver in trouble only ends when the driver lets it go.
pub fn end(child: &mut std::process::Child) {
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_millis(200);
    while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
}

// The tests drive `sh`: Unix only.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn returns_the_output_of_a_quick_command() {
        let mut c = Command::new("sh");
        c.args(["-c", "echo hello"]);
        let out = output_with_timeout(c, Duration::from_secs(5), 1024).expect("output");
        assert_eq!(out, b"hello\n");
    }

    #[test]
    fn kills_a_command_that_hangs() {
        let mut c = Command::new("sh");
        c.args(["-c", "sleep 30"]);
        let t = Instant::now();
        assert!(output_with_timeout(c, Duration::from_millis(200), 1024).is_none());
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    /// `nvidia-smi` can wake a service that keeps its output open.
    #[test]
    fn a_process_left_behind_is_not_waited_for() {
        let mut c = Command::new("sh");
        c.args(["-c", "sleep 3 & echo hello"]);
        let t = Instant::now();
        assert!(output_with_timeout(c, Duration::from_millis(300), 1024).is_none());
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn large_output_never_blocks_and_is_capped() {
        let mut c = Command::new("sh");
        c.args(["-c", "head -c 300000 /dev/zero"]);
        let out = output_with_timeout(c, Duration::from_secs(10), 100_000).expect("output");
        assert_eq!(out.len(), 100_000);
    }

    #[test]
    fn failing_or_missing_commands_give_nothing() {
        let mut c = Command::new("sh");
        c.args(["-c", "exit 3"]);
        assert!(output_with_timeout(c, Duration::from_secs(5), 64).is_none());
        let c = Command::new("/nonexistent/tuxrgb-test-binary");
        assert!(output_with_timeout(c, Duration::from_secs(5), 64).is_none());
    }
}
