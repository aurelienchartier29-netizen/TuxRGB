//! The proprietary NVIDIA driver, through its own tool `nvidia-smi`:
//! temperature, load, power and clock of the first graphics card.
//!
//! Launching it costs a few hundredths of a second of processor each time.
//! Since 4.7.1 it is left running (`--loop`, a line every [`PERIOD`]) for as
//! long as the sensors are read, in its own process: a driver in trouble
//! never takes TuxRGB with it. Where that gives nothing, or where the card
//! can power down (a laptop's second graphics card: an open driver may keep
//! it awake), it is launched for each reading, as before.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tuxrgb_core::signal::lock;

/// Time between two readings.
pub(crate) const PERIOD: Duration = Duration::from_secs(2);
/// A line older than this: the tool that was left running is stuck.
const STALE: Duration = Duration::from_secs(7);

/// What `nvidia-smi` reports for the first GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Reading {
    pub temp: Option<f32>,
    pub load: Option<f32>,
    pub power: Option<f32>,
    pub clock: Option<f32>,
}

/// `nvidia-smi`, left running or launched as needed.
pub(crate) struct Nvidia {
    smi: PathBuf,
    /// It may be left running.
    stay: bool,
    feed: Option<Feed>,
    /// Last reading of a launch, or of the time the card was awake.
    last: Option<(Instant, Reading)>,
}

impl Nvidia {
    pub fn new(smi: PathBuf, stay: bool) -> Self {
        Self {
            smi,
            stay,
            feed: None,
            last: None,
        }
    }

    /// The latest reading.
    pub fn read(&mut self) -> Reading {
        if self.stay && self.feed.is_none() {
            self.feed = Feed::start(&self.smi);
            self.stay = self.feed.is_some();
        }
        if let Some(feed) = &self.feed {
            let line = *lock(&feed.latest);
            let since = line.map_or(feed.started, |(at, _)| at);
            if since.elapsed() >= STALE {
                tracing::info!("nvidia-smi left running says nothing: launched for each reading");
                self.feed = None;
                self.stay = false;
            } else if let Some((at, r)) = line {
                self.last = Some((at, r));
                return r;
            }
        }
        // (Also while the first line of the one left running is awaited.)
        match self.last {
            Some((at, r)) if at.elapsed() < PERIOD => r,
            _ => {
                let r = launch(&self.smi);
                self.last = Some((Instant::now(), r));
                r
            }
        }
    }

    /// The card is powered down: it is idle, its last temperature is kept,
    /// and asking it anything would wake it up.
    pub fn asleep(&mut self) -> Reading {
        self.feed = None;
        let r = Reading {
            temp: self.last.and_then(|(_, r)| r.temp),
            load: Some(0.0),
            ..Reading::default()
        };
        self.last = Some((Instant::now(), r));
        r
    }
}

/// `nvidia-smi --loop`, read line by line on a thread of its own.
struct Feed {
    child: Child,
    started: Instant,
    latest: Arc<Mutex<Option<(Instant, Reading)>>>,
    /// Ends the tool with TuxRGB, however that ends. (Linux: it ends at its
    /// next line, with nobody to read it.)
    #[cfg(windows)]
    _job: Option<job::Job>,
}

impl Feed {
    fn start(smi: &Path) -> Option<Self> {
        let mut child = command(smi)
            .arg(format!("--loop={}", PERIOD.as_secs()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        #[cfg(windows)]
        let _job = job::Job::holding(&child);
        let latest = Arc::new(Mutex::new(None));
        let slot = latest.clone();
        let out = child.stdout.take();
        let feed = Self {
            child,
            started: Instant::now(),
            latest,
            #[cfg(windows)]
            _job,
        };
        std::thread::Builder::new()
            .name("tuxrgb-nvidia".into())
            .spawn(move || {
                let Some(out) = out else { return };
                for line in BufReader::new(out).lines() {
                    let Ok(line) = line else { return };
                    *lock(&slot) = Some((Instant::now(), parse(&line)));
                }
            })
            .ok()?;
        Some(feed)
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        tuxrgb_core::process::end(&mut self.child);
    }
}

fn command(smi: &Path) -> Command {
    let mut cmd = Command::new(smi);
    #[cfg(windows)]
    {
        // No console window flashing up.
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.args([
        "--query-gpu=temperature.gpu,utilization.gpu,power.draw,clocks.gr",
        "--format=csv,noheader,nounits",
        "--id=0",
    ]);
    cmd
}

/// One reading, one process.
fn launch(smi: &Path) -> Reading {
    // A driver in trouble can make nvidia-smi hang: never wait more than
    // this (the sensors thread, and stopping the effect, depend on it).
    tuxrgb_core::process::output_with_timeout(command(smi), Duration::from_millis(1500), 4096)
        .map(|out| parse(&String::from_utf8_lossy(&out)))
        .unwrap_or_default()
}

fn parse(text: &str) -> Reading {
    // "[N/A]" or "[Not Supported]" for what the GPU does not report.
    let mut parts = text
        .lines()
        .next()
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().parse::<f32>().ok().filter(|v| v.is_finite()));
    Reading {
        temp: parts.next().flatten(),
        load: parts.next().flatten().map(|p| (p / 100.0).clamp(0.0, 1.0)),
        power: parts.next().flatten(),
        clock: parts.next().flatten(),
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    /// A job object: closed (by us, or by the system when TuxRGB is gone),
    /// its process ends.
    pub struct Job(HANDLE);

    // SAFETY: a kernel handle, usable from any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn holding(child: &std::process::Child) -> Option<Self> {
            // SAFETY: plain creation and configuration of a job object; the
            // child's handle is valid during the call.
            unsafe {
                let job = Self(CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?);
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &raw const info as *const core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .ok()?;
                AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
                Some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: our own handle, closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_smi_output() {
        let r = parse("63, 41, 182.37, 2520\n");
        assert_eq!(r.temp, Some(63.0));
        assert!((r.load.unwrap() - 0.41).abs() < 1e-6);
        assert_eq!(r.power, Some(182.37));
        assert_eq!(r.clock, Some(2520.0));
        let partial = parse("55, 3, [N/A], 1410\n");
        assert_eq!(partial.temp, Some(55.0));
        assert_eq!(partial.power, None);
        assert_eq!(partial.clock, Some(1410.0));
        let none = Reading::default();
        assert_eq!(parse(""), none);
        assert_eq!(parse("No devices were found"), none);
        assert_eq!(parse("nan, inf, -, é"), none);
    }

    /// A stand-in for `nvidia-smi`: notes each launch, then does `what`.
    /// (Written by another process: a program that another test starts while
    /// this one writes holds the file open too for a moment, and nothing
    /// open for writing can be launched.)
    #[cfg(unix)]
    fn pretend(name: &str, what: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("tuxrgb-smi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let smi = dir.join("nvidia-smi");
        let log = dir.join("launches");
        let script = format!("#!/bin/sh\necho \"$$ $*\" >> '{}'\n{what}\n", log.display());
        let written = Command::new("sh")
            .args(["-c", "printf %s \"$1\" > \"$0\" && chmod 755 \"$0\""])
            .args([smi.as_os_str(), script.as_ref()])
            .status();
        assert!(written.unwrap().success());
        (smi, log)
    }

    #[cfg(unix)]
    fn launches(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[cfg(unix)]
    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Left running: one process, however many readings, gone with us.
    #[cfg(unix)]
    #[test]
    fn one_process_for_many_readings() {
        let (smi, log) = pretend(
            "loop",
            "case \"$*\" in *--loop=2*) t=50; while echo \"$t, 20, 90.5, 1800\"; do t=$((t+1)); \
             sleep 0.05; done;; *) echo '40, 10, 80, 1000';; esac",
        );
        let mut n = Nvidia::new(smi.clone(), true);
        wait_for("the lines of the one left running", || {
            n.read().temp.is_some_and(|t| t >= 53.0)
        });
        let r = n.read();
        assert_eq!((r.power, r.clock), (Some(90.5), Some(1800.0)));
        for _ in 0..200 {
            n.read();
        }
        let all = launches(&log);
        let left: Vec<_> = all.iter().filter(|l| l.contains("--loop=2")).collect();
        assert_eq!(left.len(), 1);
        assert!(all.len() <= 2, "and one for the first reading: {all:?}");
        // The card goes to sleep, or the sensors are not needed any more:
        // it ends.
        let pid = left[0].split(' ').next().unwrap().to_owned();
        let last = n.asleep();
        assert!(last.temp.is_some_and(|t| t >= 53.0) && last.load == Some(0.0));
        wait_for("its end", || !Path::new(&format!("/proc/{pid}")).exists());
        let _ = std::fs::remove_dir_all(smi.parent().unwrap());
    }

    /// A version that cannot be left running, or keeps its lines for
    /// itself: launched for each reading, no gap meanwhile.
    #[cfg(unix)]
    #[test]
    fn launched_for_each_reading_otherwise() {
        let (smi, log) = pretend(
            "launch",
            "case \"$*\" in *--loop*) exec sleep 60;; *) echo '61, 5, 70, 900';; esac",
        );
        let mut n = Nvidia::new(smi.clone(), true);
        assert_eq!(n.read().temp, Some(61.0), "right away");
        n.feed.as_mut().unwrap().started = Instant::now()
            .checked_sub(STALE)
            .unwrap_or_else(Instant::now);
        assert_eq!(n.read().temp, Some(61.0));
        assert!(n.feed.is_none() && !n.stay);
        let before = launches(&log).len();
        n.last.as_mut().unwrap().0 = Instant::now()
            .checked_sub(PERIOD)
            .unwrap_or_else(Instant::now);
        assert_eq!(n.read().temp, Some(61.0));
        assert_eq!(launches(&log).len(), before + 1);
        // Never left running on a card that sleeps.
        let mut laptop = Nvidia::new(smi.clone(), false);
        assert_eq!(laptop.read().temp, Some(61.0));
        assert!(laptop.feed.is_none());
        let _ = std::fs::remove_dir_all(smi.parent().unwrap());
        // No such program: no reading, no crash.
        let mut none = Nvidia::new("/nowhere/nvidia-smi".into(), true);
        assert_eq!(none.read(), Reading::default());
    }
}
