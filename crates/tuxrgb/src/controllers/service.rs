//! The controllers thread: finds the controllers, sets their lights as
//! saved, again at each connection, darkens them with the lighting.

use super::gip::driver::{Driver, StartError, Target};
use super::sysfs::{self, Writer};
use super::{Command, Controller, ControllersConfig, Led, LedRole, UsbDrive, raw};
use crossbeam_channel::{Receiver, Sender};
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

/// A wired controller TuxRGB drives (the real driver; a stand-in in the
/// tests and the screenshot tour).
pub(super) trait Drive: Send {
    /// Sets the Xbox button light (0–50).
    fn light(&self, value: u32);
    /// Gives the controller back to its driver.
    fn stop(self: Box<Self>);
}

impl Drive for Driver {
    fn light(&self, value: u32) {
        Driver::light(self, value);
    }

    fn stop(self: Box<Self>) {
        Driver::stop(*self);
    }
}

/// Called when a driver thread ends on its own, with the reason.
type OnEnd = Box<dyn FnOnce(Option<String>) + Send>;

/// A wired controller's driver thread ended on its own (unplugged, an
/// error): its interface directory and the reason.
struct Ended {
    sys: PathBuf,
    error: Option<String>,
}
/// Starts driving a wired controller.
type Starter = Box<dyn FnMut(Target, u32, OnEnd) -> Result<Box<dyn Drive>, StartError> + Send>;

fn real_starter() -> Starter {
    Box::new(|target, light, on_end| {
        Driver::start(target, light, Path::new("/dev/uinput"), on_end)
            .map(|d| Box::new(d) as Box<dyn Drive>)
    })
}

/// Screenshot tour: the wired controller of the demo tree is "driven".
struct Pretend;

impl Drive for Pretend {
    fn light(&self, _value: u32) {}
    fn stop(self: Box<Self>) {}
}

fn pretend_starter() -> Starter {
    Box::new(|_, _, _| Ok(Box::new(Pretend) as Box<dyn Drive>))
}

use super::gip::driver::UNPLUGGED;

/// A controller TuxRGB drives.
struct Driven {
    drive: Box<dyn Drive>,
    /// As found when TuxRGB took it (xpad's gamepad is gone since).
    controller: Controller,
    /// Its device node: another one after a replug.
    node: PathBuf,
    light: u32,
}

/// The light of a driven controller, as the page shows it.
fn usb_led(sys: &Path, value: u32) -> Led {
    Led {
        role: LedRole::Button,
        name: format!("usb:{}", sys.display()),
        max: super::gip::LED_MAX,
        value,
    }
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
        let real = root == Path::new("/");
        let watching = real && {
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
            .spawn(move || {
                let mut m = Manager::new(root, watching, Box::new(events));
                if !real {
                    m.start = pretend_starter();
                }
                m.run(rx);
            })?;
        Ok(Self { tx })
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    /// Gives every controller TuxRGB drives back to its driver (quitting),
    /// waiting at most `wait`.
    pub fn release(&self, wait: Duration) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        if self.tx.send(Command::Release(tx)).is_ok() {
            let _ = rx.recv_timeout(wait);
        }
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
    /// Driver threads report there when they end on their own (not the
    /// commands' channel: the thread ends when the app drops its handle).
    ended: (Sender<Ended>, Receiver<Ended>),
    start: Starter,
    /// Wired controllers TuxRGB drives, by USB interface directory.
    drivers: HashMap<PathBuf, Driven>,
    /// What TuxRGB needs to drive the wired controllers xpad has.
    targets: HashMap<PathBuf, Target>,
    /// Wired controllers TuxRGB could not drive: their node and why (not
    /// tried again until replugged or switched off and on).
    failures: HashMap<PathBuf, (PathBuf, String)>,
    /// Controllers left without driver by a crash, given back once.
    recovered: bool,
    /// Quitting: the controllers went back to their driver, for good.
    released: bool,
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
            ended: crossbeam_channel::unbounded(),
            start: real_starter(),
            drivers: HashMap::new(),
            targets: HashMap::new(),
            failures: HashMap::new(),
            recovered: false,
            released: false,
        }
    }

    fn run(mut self, rx: Receiver<Command>) {
        // The settings come first (`Configure`), then the first scan.
        let mut configured = false;
        let ends = self.ended.1.clone();
        loop {
            let deadline = self.deadline(configured);
            let mut ended = Vec::new();
            let first = match deadline {
                Some(t) => crossbeam_channel::select! {
                    recv(rx) -> c => match c {
                        Ok(c) => Some(c),
                        Err(_) => return,
                    },
                    recv(ends) -> e => {
                        ended.extend(e.ok());
                        None
                    }
                    default(t.saturating_duration_since(Instant::now())) => None,
                },
                None => crossbeam_channel::select! {
                    recv(rx) -> c => match c {
                        Ok(c) => Some(c),
                        Err(_) => return,
                    },
                    recv(ends) -> e => {
                        ended.extend(e.ok());
                        None
                    }
                },
            };
            // Everything waiting is handled at once: the last settings win.
            let mut commands: Vec<Command> = first.into_iter().collect();
            commands.extend(rx.try_iter());
            ended.extend(ends.try_iter());
            for Ended { sys, error } in ended {
                self.driver_ended(&sys, error);
                self.settle = Some(Instant::now() + SETTLE);
            }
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
                    Command::Release(reply) => {
                        self.release();
                        let _ = reply.send(());
                    }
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
                self.configure(c);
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

    /// New settings. A wired controller TuxRGB could not drive is tried
    /// again once its switch is turned off and on.
    fn configure(&mut self, c: ControllersConfig) {
        let drive =
            |config: &ControllersConfig, key: &str| config.pads.get(key).is_some_and(|p| p.drive);
        let found = &self.found;
        let before = &self.config;
        self.failures.retain(|sys, _| {
            found
                .iter()
                .filter(|f| &f.sys == sys)
                .all(|f| drive(before, &f.key) == drive(&c, &f.key))
        });
        self.config = c;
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
        if !self.recovered {
            self.recovered = true;
            self.recover();
        }
        self.found = sysfs::scan(&self.root);
        self.targets = self
            .found
            .iter()
            .filter(|c| c.usb_drive.is_some())
            .filter_map(|c| Some((c.sys.clone(), sysfs::gip_target(&self.root, &c.sys)?)))
            .collect();
        // Controllers TuxRGB drives: xpad's gamepad is gone (TuxRGB's is
        // virtual), they keep their place on the page.
        for (sys, d) in &self.drivers {
            if !sys.exists() {
                continue;
            }
            let mut c = d.controller.clone();
            c.usb_drive = Some(UsbDrive::Driven);
            c.leds = vec![usb_led(sys, d.light)];
            if let Some(f) = self.found.iter_mut().find(|f| &f.sys == sys) {
                *f = c;
            } else {
                let at = before.iter().position(|b| b == sys).unwrap_or(usize::MAX);
                self.found.insert(at.min(self.found.len()), c);
            }
        }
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

    /// Wired controllers TuxRGB drove when it stopped without giving them
    /// back (a crash): xpad gets them again.
    fn recover(&self) {
        if self.root != Path::new("/") {
            return;
        }
        for (node, interface) in sysfs::orphans(&self.root) {
            match super::gip::usbfs::reconnect(&node, interface) {
                Ok(()) => tracing::info!(node = %node.display(), "controller given back to xpad"),
                Err(e) => {
                    tracing::warn!(node = %node.display(), "controller left without driver: {e}")
                }
            }
        }
    }

    /// Every controller TuxRGB drives goes back to its driver.
    fn release(&mut self) {
        self.released = true;
        for (_, d) in self.drivers.drain() {
            d.drive.stop();
        }
        for c in &mut self.found {
            if c.usb_drive == Some(UsbDrive::Driven) {
                c.usb_drive = Some(UsbDrive::Available);
                c.leds.clear();
            }
        }
    }

    /// A driver thread ended on its own: unplugged (driven again when
    /// plugged back), or a failure (not tried again for now).
    fn driver_ended(&mut self, sys: &Path, error: Option<String>) {
        let Some(d) = self.drivers.remove(sys) else {
            return;
        };
        if let Some(e) = error.filter(|e| e != UNPLUGGED) {
            tracing::warn!("TuxRGB stopped driving the controller: {e}");
            self.failures.insert(sys.to_path_buf(), (d.node.clone(), e));
        }
        d.drive.stop();
        if let Some(c) = self.found.iter_mut().find(|c| c.sys == sys) {
            c.usb_drive = Some(UsbDrive::Available);
            c.leds.clear();
        }
    }

    /// A wired controller TuxRGB can drive: taken from xpad, given back,
    /// its light set, as the settings say.
    fn apply_usb(&mut self, i: usize) {
        let sys = self.found[i].sys.clone();
        let settings = self
            .config
            .pads
            .get(&self.found[i].key)
            .copied()
            .unwrap_or_default();
        let light = if self.dark {
            0
        } else {
            settings
                .button
                .map_or(super::gip::LED_DEFAULT, |p| raw(p, super::gip::LED_MAX))
        };
        if !settings.drive || self.released {
            if let Some(d) = self.drivers.remove(&sys) {
                tracing::info!("controller given back to xpad");
                d.drive.stop();
            }
            self.found[i].usb_drive = Some(UsbDrive::Available);
            self.found[i].leds.clear();
            return;
        }
        if let Some(d) = self.drivers.get_mut(&sys) {
            if d.light != light {
                d.drive.light(light);
                d.light = light;
            }
            self.found[i].usb_drive = Some(UsbDrive::Driven);
            self.found[i].leds = vec![usb_led(&sys, light)];
            return;
        }
        let Some(target) = self.targets.get(&sys).cloned() else {
            return;
        };
        if let Some((node, e)) = self.failures.get(&sys) {
            if *node == target.node {
                self.found[i].usb_drive = Some(UsbDrive::Failed(e.clone()));
                return;
            }
            self.failures.remove(&sys);
        }
        let report = self.ended.0.clone();
        let ended = sys.clone();
        let on_end: OnEnd = Box::new(move |error| {
            let _ = report.send(Ended { sys: ended, error });
        });
        let node = target.node.clone();
        match (self.start)(target, light, on_end) {
            Ok(drive) => {
                tracing::info!(controller = %self.found[i].name, "TuxRGB drives the controller");
                self.found[i].usb_drive = Some(UsbDrive::Driven);
                self.found[i].leds = vec![usb_led(&sys, light)];
                let mut controller = self.found[i].clone();
                controller.leds.clear();
                self.drivers.insert(
                    sys,
                    Driven {
                        drive,
                        controller,
                        node,
                        light,
                    },
                );
            }
            Err(StartError::Access) => {
                self.found[i].usb_drive = Some(UsbDrive::NeedsAccess);
            }
            Err(e) => {
                let why = match e {
                    // Shown on the page (translated there).
                    StartError::Busy => "un autre pilote ou programme l'utilise".to_owned(),
                    StartError::Failed(e) => e,
                    StartError::Access => unreachable!(),
                };
                tracing::warn!("TuxRGB cannot drive the controller: {why}");
                self.found[i].usb_drive = Some(UsbDrive::Failed(why.clone()));
                self.failures.insert(sys, (node, why));
            }
        }
    }

    /// Writes what each light of controller `i` should show, where it
    /// differs from what it shows.
    fn apply(&mut self, i: usize) {
        if self.found[i].usb_drive.is_some() {
            self.apply_usb(i);
            return;
        }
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
    use crate::controllers::sysfs::tests::{full_tree, scratch};
    use std::sync::{Arc, Mutex};

    fn brightness(root: &Path, led: &str) -> u32 {
        let file = root.join("sys/class/leds").join(led).join("brightness");
        // (Empty for an instant while the thread writes it: an ordinary
        // file here, not sysfs.)
        loop {
            let text = std::fs::read_to_string(&file).unwrap();
            if !text.is_empty() {
                return text.trim().parse().unwrap();
            }
            std::thread::yield_now();
        }
    }

    fn manager(root: &Path) -> (Manager, Arc<Mutex<Vec<Vec<Controller>>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let s = sent.clone();
        let mut m = Manager::new(
            root.to_path_buf(),
            true,
            Box::new(move |list| s.lock().unwrap().push(list)),
        );
        // Never the real driver in the tests.
        m.start = Box::new(|_, _, _| Err(StartError::Failed("no driver in the tests".into())));
        (m, sent)
    }

    /// What the stand-in driver was asked, and what it answers next.
    #[derive(Default)]
    struct Bench {
        log: Vec<String>,
        refuse: Option<StartError>,
        ends: Vec<OnEnd>,
    }

    struct Fake(Arc<Mutex<Bench>>);

    impl Drive for Fake {
        fn light(&self, value: u32) {
            self.0.lock().unwrap().log.push(format!("light {value}"));
        }

        fn stop(self: Box<Self>) {
            self.0.lock().unwrap().log.push("stop".into());
        }
    }

    fn driving(root: &Path) -> (Manager, Arc<Mutex<Bench>>, Receiver<Ended>) {
        let (mut m, _) = manager(root);
        let bench = Arc::new(Mutex::new(Bench::default()));
        let b = bench.clone();
        m.start = Box::new(move |target, light, on_end| {
            let mut bench = b.lock().unwrap();
            if let Some(e) = bench.refuse.take() {
                return Err(e);
            }
            let node = target
                .node
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            bench.log.push(format!("start {node} {light}"));
            bench.ends.push(on_end);
            Ok(Box::new(Fake(b.clone())) as Box<dyn Drive>)
        });
        let rx = m.ended.1.clone();
        (m, bench, rx)
    }

    fn log(bench: &Arc<Mutex<Bench>>) -> Vec<String> {
        std::mem::take(&mut bench.lock().unwrap().log)
    }

    fn drive(m: &mut Manager, on: bool, button: Option<u8>) {
        let mut c = m.config.clone();
        c.pads.insert(
            WIRED.into(),
            PadSettings {
                button,
                drive: on,
                ..PadSettings::default()
            },
        );
        m.configure(c);
        m.apply_all();
    }

    const WIRED: &str = "045e:0b12";

    const XBOX: &str = "gip0.0:white:status";
    const HOME: &str = "0005:057E:2009.0007:blue:player-5";
    const P1: &str = "0005:057E:2009.0007:green:player-1";
    const P2: &str = "0005:057E:2009.0007:green:player-2";

    #[test]
    fn settings_are_written_then_dark_then_back() {
        let root = scratch("service");
        full_tree(&root);
        let (mut m, sent) = manager(&root);
        let mut config = ControllersConfig::default();
        config.pads.insert(
            "045e:0b12".into(),
            PadSettings {
                button: Some(96),
                players: None,
                ..PadSettings::default()
            },
        );
        config.pads.insert(
            "057e:2009/98:b6:e9:12:34:56".into(),
            PadSettings {
                button: Some(100),
                players: Some(0b0010),
                ..PadSettings::default()
            },
        );
        m.config = config.clone();
        m.rescan();
        m.publish();
        assert_eq!(brightness(&root, XBOX), 35);
        assert_eq!(brightness(&root, HOME), 15);
        assert_eq!((brightness(&root, P1), brightness(&root, P2)), (0, 1));
        assert_eq!(sent.lock().unwrap().len(), 1);
        {
            let first = &sent.lock().unwrap()[0];
            assert_eq!(first[3].button().unwrap().value, 35);
            assert_eq!(
                first[0].usb_drive,
                Some(UsbDrive::Available),
                "the same model, wired: not driven unless asked"
            );
        }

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
        full_tree(&root);
        let (mut m, _) = manager(&root);
        m.config.pads.insert(
            "045e:0b12".into(),
            PadSettings {
                button: Some(36),
                players: None,
                ..PadSettings::default()
            },
        );
        m.rescan();
        assert_eq!(brightness(&root, XBOX), 5);
        // The controller goes away and comes back: xone puts 20 back.
        let class = root.join("sys/class/input/input30");
        let target = std::fs::read_link(&class).unwrap();
        std::fs::remove_file(&class).unwrap();
        m.rescan();
        assert_eq!(m.found.len(), 3);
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
        full_tree(&root);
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
        full_tree(&root);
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
                    ..PadSettings::default()
                },
            );
            tx.send(Command::Configure(c)).unwrap();
        }
        let first = events_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first.len(), 4);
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

    #[test]
    fn a_wired_xbox_controller_is_driven_when_asked() {
        let root = scratch("drive");
        sysfs::demo_tree(&root).unwrap();
        let (mut m, bench, rx) = driving(&root);
        m.rescan();
        assert_eq!(m.found[0].usb_drive, Some(UsbDrive::Available));
        assert!(log(&bench).is_empty(), "xpad keeps it unless asked");

        // Asked: taken with the light as set (level 35 of 50).
        drive(&mut m, true, Some(96));
        assert_eq!(log(&bench), ["start 005 35"]);
        assert_eq!(m.found[0].usb_drive, Some(UsbDrive::Driven));
        assert_eq!(
            m.found[0].button().map(|l| (l.value, l.max)),
            Some((35, 50))
        );

        // xpad's gamepad goes away: the card stays, first, driven.
        let intf = m.found[0].sys.clone();
        std::fs::remove_file(intf.join("driver")).unwrap();
        std::fs::remove_dir_all(intf.join("input")).unwrap();
        m.rescan();
        assert_eq!(m.found.len(), 3);
        assert_eq!(m.found[0].sys, intf);
        assert_eq!(m.found[0].usb_drive, Some(UsbDrive::Driven));
        assert_eq!(m.found[0].button().unwrap().value, 35);
        assert!(log(&bench).is_empty(), "nothing sent again");

        // The light follows the setting and the lighting.
        drive(&mut m, true, Some(100));
        m.set_dark(true);
        m.set_dark(false);
        assert_eq!(log(&bench), ["light 50", "light 0", "light 50"]);
        drive(&mut m, true, None);
        assert_eq!(log(&bench), ["light 20"], "xpad's level without a setting");

        // Switched off: given back.
        drive(&mut m, false, None);
        assert_eq!(log(&bench), ["stop"]);
        assert_eq!(m.found[0].usb_drive, Some(UsbDrive::Available));
        assert!(m.found[0].leds.is_empty());
        assert!(m.drivers.is_empty());
        assert!(rx.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unplugged_failed_or_without_access() {
        let root = scratch("drive-fail");
        sysfs::demo_tree(&root).unwrap();
        let (mut m, bench, rx) = driving(&root);
        m.rescan();
        drive(&mut m, true, Some(92));
        assert_eq!(log(&bench), ["start 005 20"]);

        // Unplugged: the driver ends on its own, nothing to report; driven
        // again when plugged back.
        let on_end = bench.lock().unwrap().ends.pop().unwrap();
        on_end(Some(UNPLUGGED.into()));
        let Ok(Ended { sys, error }) = rx.try_recv() else {
            panic!("the thread is told");
        };
        m.driver_ended(&sys, error);
        assert_eq!(log(&bench), ["stop"]);
        assert!(m.failures.is_empty());
        m.rescan();
        assert_eq!(log(&bench), ["start 005 20"]);

        // A failure: reported, not tried again at each scan…
        let on_end = bench.lock().unwrap().ends.pop().unwrap();
        on_end(Some("the controller refuses TuxRGB's packets".into()));
        let Ok(Ended { sys, error }) = rx.try_recv() else {
            panic!("the thread is told");
        };
        m.driver_ended(&sys, error);
        m.rescan();
        assert_eq!(log(&bench), ["stop"]);
        assert_eq!(
            m.found[0].usb_drive,
            Some(UsbDrive::Failed(
                "the controller refuses TuxRGB's packets".into()
            ))
        );
        m.rescan();
        assert!(log(&bench).is_empty());
        // …but when switched off and on.
        drive(&mut m, false, Some(92));
        drive(&mut m, true, Some(92));
        assert_eq!(log(&bench), ["start 005 20"]);
        drive(&mut m, false, Some(92));
        let _ = log(&bench);

        // Taken by something else: the same.
        bench.lock().unwrap().refuse = Some(StartError::Busy);
        drive(&mut m, true, Some(92));
        assert!(matches!(m.found[0].usb_drive, Some(UsbDrive::Failed(_))));
        m.rescan();
        assert!(log(&bench).is_empty());
        drive(&mut m, false, Some(92));

        // No access yet: asked for, tried again (the rules may be in).
        bench.lock().unwrap().refuse = Some(StartError::Access);
        drive(&mut m, true, Some(92));
        assert_eq!(m.found[0].usb_drive, Some(UsbDrive::NeedsAccess));
        m.rescan();
        assert_eq!(log(&bench), ["start 005 20"]);
        assert_eq!(m.found[0].usb_drive, Some(UsbDrive::Driven));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn quitting_gives_the_controllers_back_for_good() {
        let root = scratch("drive-quit");
        sysfs::demo_tree(&root).unwrap();
        let (mut m, bench, _rx) = driving(&root);
        m.rescan();
        drive(&mut m, true, Some(92));
        assert_eq!(log(&bench), ["start 005 20"]);
        m.release();
        assert_eq!(log(&bench), ["stop"]);
        assert_eq!(m.found[0].usb_drive, Some(UsbDrive::Available));
        m.rescan();
        drive(&mut m, true, Some(80));
        assert!(log(&bench).is_empty(), "not taken again while quitting");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_thread_gives_the_controllers_back() {
        let root = scratch("drive-thread");
        sysfs::demo_tree(&root).unwrap();
        let (m, bench, _) = driving(&root);
        let (tx, rx) = crossbeam_channel::unbounded();
        let thread = std::thread::spawn(move || m.run(rx));
        let mut config = ControllersConfig::default();
        config.pads.insert(
            WIRED.into(),
            PadSettings {
                drive: true,
                ..PadSettings::default()
            },
        );
        tx.send(Command::Configure(config)).unwrap();
        let taken = Instant::now() + Duration::from_secs(5);
        while bench.lock().unwrap().log.is_empty() && Instant::now() < taken {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (done, wait) = crossbeam_channel::bounded(1);
        tx.send(Command::Release(done)).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(log(&bench), ["start 005 20", "stop"]);
        // The app drops its handle: the thread ends.
        drop(tx);
        thread.join().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
