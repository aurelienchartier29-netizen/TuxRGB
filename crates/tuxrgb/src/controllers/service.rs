//! The controllers thread: finds the controllers, sets their lights as
//! saved, again at each connection, darkens them with the lighting.

use super::sysfs::{self, Writer};
use super::{Command, Controller, ControllersConfig, LedRole, raw};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Uevents come in bursts (input, LEDs, battery, one after the other while
/// the driver sets the controller up): the controllers are read again once
/// it is quiet.
const SETTLE: Duration = Duration::from_millis(400);
/// Batteries are read again this often while the page is shown.
const REFRESH: Duration = Duration::from_secs(15);
/// Without uevents (sandbox without the host's network namespace): how
/// often connections are looked for.
const POLL: Duration = Duration::from_secs(10);

/// Root of the sysfs tree read (`/`; a demo tree for the screenshot tour).
static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Reads the controllers from a tree of [`sysfs::demo_tree`] instead of the
/// system (screenshot tour). Before the service starts.
pub fn use_demo_root(root: PathBuf) {
    let _ = ROOT.set(root);
}

fn root() -> PathBuf {
    ROOT.get().cloned().unwrap_or_else(|| PathBuf::from("/"))
}

/// Handle on the controllers thread.
pub struct ControllerService {
    tx: Sender<Command>,
}

impl ControllerService {
    pub fn spawn(events: impl Fn(Vec<Controller>) + Send + 'static) -> std::io::Result<Self> {
        // Unbounded: a slider sends many settings, the thread only applies
        // the last one (never one dropped, the last above all).
        let (tx, rx) = crossbeam_channel::unbounded();
        let root = root();
        let watching = root == Path::new("/") && {
            let tx = tx.clone();
            super::uevent::spawn(move |action, subsystem, devpath| {
                let _ = tx.send(Command::Uevent {
                    action,
                    subsystem,
                    devpath,
                });
            })
        };
        std::thread::Builder::new()
            .name("tuxrgb-controllers".into())
            .spawn(move || Manager::new(root, watching, Box::new(events)).run(rx))?;
        Ok(Self { tx })
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }
}

struct Manager {
    root: PathBuf,
    /// `<root>/sys`, resolved (the controllers' paths are).
    sys_dir: PathBuf,
    /// Uevents arrive: no polling.
    watching: bool,
    events: Box<dyn Fn(Vec<Controller>) + Send>,
    writer: Writer,
    config: ControllersConfig,
    dark: bool,
    visible: bool,
    found: Vec<Controller>,
    sent: Option<Vec<Controller>>,
    /// Brightness of each light before the lighting went dark (restored
    /// when it comes back, for the lights without a setting).
    before_dark: HashMap<String, u32>,
    /// Last refused change, by controller key.
    errors: HashMap<String, String>,
    settle: Option<Instant>,
    last_scan: Instant,
}

impl Manager {
    fn new(root: PathBuf, watching: bool, events: Box<dyn Fn(Vec<Controller>) + Send>) -> Self {
        Self {
            writer: Writer::new(&root),
            sys_dir: std::fs::canonicalize(&root)
                .unwrap_or_else(|_| root.clone())
                .join("sys"),
            root,
            watching,
            events,
            config: ControllersConfig::default(),
            dark: false,
            visible: false,
            found: Vec::new(),
            sent: None,
            before_dark: HashMap::new(),
            errors: HashMap::new(),
            settle: None,
            last_scan: Instant::now(),
        }
    }

    fn run(mut self, rx: Receiver<Command>) {
        // The settings come first (`Configure`), then the first scan.
        let mut configured = false;
        loop {
            let deadline = self.deadline(configured);
            let first = match deadline {
                Some(t) => match rx.recv_timeout(t.saturating_duration_since(Instant::now())) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
            };
            // Everything waiting is handled at once: the last settings win.
            let mut commands: Vec<Command> = first.into_iter().collect();
            commands.extend(rx.try_iter());
            let mut config = None;
            let mut dark = None;
            let mut rescan = false;
            for c in commands {
                match c {
                    Command::Configure(c) => config = Some(c),
                    Command::Dark(d) => dark = Some(d),
                    Command::Visible(v) => {
                        rescan |= v && !self.visible;
                        self.visible = v;
                    }
                    Command::Rescan => rescan = true,
                    Command::Uevent {
                        action,
                        subsystem,
                        devpath,
                    } => {
                        if self.concerns(&action, &subsystem, &devpath) {
                            self.settle = Some(Instant::now() + SETTLE);
                        }
                    }
                }
            }
            if let Some(c) = config {
                self.config = c;
                if !configured {
                    configured = true;
                    rescan = true;
                }
            }
            if !configured {
                continue;
            }
            let now = Instant::now();
            if self.settle.is_some_and(|t| t <= now) {
                self.settle = None;
                rescan = true;
            }
            if deadline.is_some_and(|t| t <= now) && self.settle.is_none() {
                rescan = true;
            }
            // Dark first: a controller found now is darkened at once.
            if let Some(d) = dark {
                self.set_dark(d);
            }
            if rescan {
                self.rescan();
            } else {
                self.apply_all();
            }
            self.publish();
        }
    }

    /// When the thread must wake up without a command.
    fn deadline(&self, configured: bool) -> Option<Instant> {
        if !configured {
            return None;
        }
        let periodic = if self.visible {
            Some(self.last_scan + REFRESH)
        } else if !self.watching {
            Some(self.last_scan + POLL)
        } else {
            None
        };
        match (self.settle, periodic) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// A uevent that may change the list: a device added or removed, or a
    /// controller's battery changing.
    fn concerns(&self, action: &str, subsystem: &str, devpath: &str) -> bool {
        match action {
            "add" | "remove" | "bind" | "unbind" => true,
            "change" if subsystem == "power_supply" => {
                // DEVPATH is relative to /sys ("/devices/…").
                let path = Path::new(devpath.trim_start_matches('/'));
                self.found.iter().any(|c| {
                    c.sys
                        .strip_prefix(&self.sys_dir)
                        .is_ok_and(|p| !p.as_os_str().is_empty() && path.starts_with(p))
                })
            }
            _ => false,
        }
    }

    fn rescan(&mut self) {
        self.last_scan = Instant::now();
        let before: Vec<PathBuf> = self.found.iter().map(|c| c.sys.clone()).collect();
        self.found = sysfs::scan(&self.root);
        let found = &self.found;
        self.before_dark
            .retain(|led, _| found.iter().any(|c| c.leds.iter().any(|l| l.name == *led)));
        for i in 0..self.found.len() {
            let new = !before.contains(&self.found[i].sys);
            if new {
                tracing::info!(
                    controller = %self.found[i].name,
                    link = ?self.found[i].link,
                    "controller connected"
                );
                if self.dark {
                    self.remember(i);
                }
            }
            // A new controller gets its settings (the driver set its own);
            // the others only when something differs (another program).
            self.apply(i);
        }
    }

    /// Notes the brightness of a controller's lights before darkening them.
    fn remember(&mut self, i: usize) {
        for l in &self.found[i].leds {
            self.before_dark.entry(l.name.clone()).or_insert(l.value);
        }
    }

    fn set_dark(&mut self, dark: bool) {
        if dark == self.dark {
            return;
        }
        if dark {
            for i in 0..self.found.len() {
                self.remember(i);
            }
        }
        self.dark = dark && self.config.follow_lighting;
        self.apply_all();
        if !self.dark {
            self.before_dark.clear();
        }
    }

    fn apply_all(&mut self) {
        // The lighting may have been dark for a reason the setting no longer
        // follows.
        if self.dark && !self.config.follow_lighting {
            self.dark = false;
        }
        for i in 0..self.found.len() {
            self.apply(i);
        }
        if !self.dark {
            self.before_dark.clear();
        }
    }

    /// Writes what each light of controller `i` should show, where it
    /// differs from what it shows.
    fn apply(&mut self, i: usize) {
        let settings = self
            .config
            .pads
            .get(&self.found[i].key)
            .copied()
            .unwrap_or_default();
        let mut error = None;
        let mut wrote = false;
        for j in 0..self.found[i].leds.len() {
            let led = &self.found[i].leds[j];
            let want = if self.dark {
                Some(0)
            } else {
                match led.role {
                    LedRole::Button => settings.button.map(|p| raw(p, led.max)),
                    LedRole::Player(n) => settings
                        .players
                        .map(|m| u32::from(m >> (n.saturating_sub(1)) & 1)),
                }
                .or_else(|| self.before_dark.get(&led.name).copied())
            };
            let Some(want) = want.map(|v| v.min(led.max)) else {
                continue;
            };
            if want == led.value {
                continue;
            }
            let name = led.name.clone();
            match self.writer.set(&name, want) {
                Ok(()) => {
                    self.found[i].leds[j].value = want;
                    wrote = true;
                }
                Err(e) => {
                    tracing::warn!(led = %name, value = want, "cannot set the light: {e}");
                    error = Some(e);
                }
            }
        }
        let key = self.found[i].key.clone();
        match error {
            Some(e) => {
                self.errors.insert(key, e);
            }
            None if wrote => {
                self.errors.remove(&key);
            }
            None => {}
        }
    }

    /// Sends the list when it changed.
    fn publish(&mut self) {
        let mut list = self.found.clone();
        for c in &mut list {
            c.error = self.errors.get(&c.key).cloned();
        }
        if self.sent.as_ref() != Some(&list) {
            (self.events)(list.clone());
            self.sent = Some(list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controllers::PadSettings;
    use crate::controllers::sysfs::tests::scratch;
    use std::sync::{Arc, Mutex};

    fn brightness(root: &Path, led: &str) -> u32 {
        std::fs::read_to_string(root.join("sys/class/leds").join(led).join("brightness"))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }

    fn manager(root: &Path) -> (Manager, Arc<Mutex<Vec<Vec<Controller>>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let s = sent.clone();
        let m = Manager::new(
            root.to_path_buf(),
            true,
            Box::new(move |list| s.lock().unwrap().push(list)),
        );
        (m, sent)
    }

    const XBOX: &str = "gip0.0:white:status";
    const HOME: &str = "0005:057E:2009.0007:blue:player-5";
    const P1: &str = "0005:057E:2009.0007:green:player-1";
    const P2: &str = "0005:057E:2009.0007:green:player-2";

    #[test]
    fn settings_are_written_then_dark_then_back() {
        let root = scratch("service");
        sysfs::demo_tree(&root).unwrap();
        let (mut m, sent) = manager(&root);
        let mut config = ControllersConfig::default();
        config.pads.insert(
            "045e:0b12".into(),
            PadSettings {
                button: Some(70),
                players: None,
            },
        );
        config.pads.insert(
            "057e:2009/98:b6:e9:12:34:56".into(),
            PadSettings {
                button: Some(100),
                players: Some(0b0010),
            },
        );
        m.config = config.clone();
        m.rescan();
        m.publish();
        assert_eq!(brightness(&root, XBOX), 35);
        assert_eq!(brightness(&root, HOME), 15);
        assert_eq!((brightness(&root, P1), brightness(&root, P2)), (0, 1));
        assert_eq!(sent.lock().unwrap().len(), 1);
        assert_eq!(sent.lock().unwrap()[0][0].button().unwrap().value, 35);

        // Nothing changed: nothing sent.
        m.rescan();
        m.publish();
        assert_eq!(sent.lock().unwrap().len(), 1);

        // The lighting goes dark: every light off, then back as set.
        m.set_dark(true);
        assert_eq!(brightness(&root, XBOX), 0);
        assert_eq!(brightness(&root, HOME), 0);
        assert_eq!(brightness(&root, P2), 0);
        m.set_dark(false);
        assert_eq!(brightness(&root, XBOX), 35);
        assert_eq!(brightness(&root, HOME), 15);
        assert_eq!(brightness(&root, P2), 1);

        // A light without a setting comes back as it was.
        m.config.pads.clear();
        m.set_dark(true);
        assert_eq!(brightness(&root, XBOX), 0);
        m.set_dark(false);
        assert_eq!(brightness(&root, XBOX), 35);
        assert_eq!(brightness(&root, P2), 1);

        // Not following the lighting: nothing turns off.
        m.config.follow_lighting = false;
        m.set_dark(true);
        assert_eq!(brightness(&root, XBOX), 35);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_reconnected_controller_gets_its_light_back() {
        let root = scratch("reconnect");
        sysfs::demo_tree(&root).unwrap();
        let (mut m, _) = manager(&root);
        m.config.pads.insert(
            "045e:0b12".into(),
            PadSettings {
                button: Some(10),
                players: None,
            },
        );
        m.rescan();
        assert_eq!(brightness(&root, XBOX), 5);
        // The controller goes away and comes back: xone puts 20 back.
        let class = root.join("sys/class/input/input20");
        let target = std::fs::read_link(&class).unwrap();
        std::fs::remove_file(&class).unwrap();
        m.rescan();
        assert_eq!(m.found.len(), 2);
        std::fs::write(
            root.join("sys/class/leds").join(XBOX).join("brightness"),
            "20\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(target, &class).unwrap();
        m.rescan();
        assert_eq!(brightness(&root, XBOX), 5);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_relevant_uevents_wake_the_scan() {
        let root = scratch("uevents");
        sysfs::demo_tree(&root).unwrap();
        let (mut m, _) = manager(&root);
        m.rescan();
        assert!(m.concerns("add", "input", "/devices/virtual/input/input99"));
        assert!(m.concerns("remove", "leds", "/devices/x/leds/y"));
        // The laptop's battery: ignored.
        assert!(!m.concerns(
            "change",
            "power_supply",
            "/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0"
        ));
        // The DualSense's: read again.
        let ds = m.found[1]
            .sys
            .strip_prefix(root.canonicalize().unwrap().join("sys"))
            .unwrap()
            .to_owned();
        let battery = Path::new("/")
            .join(ds)
            .join("power_supply/ps-controller-battery-a0:5a:5d:12:34:56");
        assert!(m.concerns("change", "power_supply", battery.to_str().unwrap()));
        assert!(!m.concerns("change", "input", "/devices/x"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_thread_applies_the_last_settings() {
        let root = scratch("thread");
        sysfs::demo_tree(&root).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let (events_tx, events_rx) = crossbeam_channel::unbounded();
        let m = Manager::new(
            root.clone(),
            true,
            Box::new(move |list| {
                let _ = events_tx.send(list);
            }),
        );
        let thread = std::thread::spawn(move || m.run(rx));
        for p in 0..=100u8 {
            let mut c = ControllersConfig::default();
            c.pads.insert(
                "045e:0b12".into(),
                PadSettings {
                    button: Some(p),
                    players: None,
                },
            );
            tx.send(Command::Configure(c)).unwrap();
        }
        let first = events_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first.len(), 3);
        // Eventually the last value, whatever was skipped on the way.
        let deadline = Instant::now() + Duration::from_secs(5);
        while brightness(&root, XBOX) != 50 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(brightness(&root, XBOX), 50);
        drop(tx);
        thread.join().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
