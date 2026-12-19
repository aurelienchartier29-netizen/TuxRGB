//! Is the screen on? TuxRGB turns the LEDs off with the screens and back on
//! with them (Réglages → « Éteindre les LED avec l'écran »).
//!
//! * KDE Plasma: KWin's DPMS state of every output (`org_kde_kwin_dpms`,
//!   open to every client): exact, including the screens turned off by
//!   the lock screen.
//! * GNOME: Mutter's `PowerSaveMode` (D-Bus `org.gnome.Mutter.DisplayConfig`).
//! * Other Wayland desktops (niri, Sway, Hyprland, COSMIC…, whatever turns
//!   the screens off: the shell, swayidle, a keyboard shortcut): the power
//!   state the kernel keeps for each screen's connector
//!   (`/sys/class/drm/card*-*/dpms`), which every compositor changes when
//!   it turns a screen off. Read every [`POLL`] only while nobody uses the
//!   computer (`ext-idle-notify-v1`): nothing is read while it is used.
//! * Where the kernel does not keep that state (some drivers, virtual
//!   machines): inactivity for the delay chosen in Réglages (10 minutes by
//!   default), which also respects video players' inhibitors.
//!
//! Reports `true` when every screen is off, `false` when one is back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, globals};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols_plasma::dpms::client::{
    org_kde_kwin_dpms::{self, OrgKdeKwinDpms},
    org_kde_kwin_dpms_manager::OrgKdeKwinDpmsManager,
};

/// Inactivity before the LEDs go off where the screens' state is unknown,
/// unless chosen in Réglages.
pub const IDLE_DEFAULT_MINUTES: u32 = 10;
/// The delays Réglages offers.
pub const IDLE_MINUTES: std::ops::RangeInclusive<u32> = 1..=60;
/// The screens' connectors.
const DRM: &str = "/sys/class/drm";
/// No input for this long: the connectors are read (a screen only goes off
/// while nobody uses the computer, or right after the shortcut that turns
/// it off).
const QUIET: Duration = Duration::from_secs(5);
/// How often the connectors are read while nobody uses the computer.
const POLL: Duration = Duration::from_secs(2);
/// After an input, how long the screens have to come back before the LEDs
/// come back anyway (someone uses the computer: its screen is on).
const WAKE: Duration = Duration::from_secs(10);

/// How TuxRGB knows the screens are off (Réglages shows it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Not known yet, or not followed (outside a Wayland session).
    Unknown,
    /// The desktop's own state of the screens (KWin, Mutter).
    Desktop,
    /// The screens' connectors.
    Connectors,
    /// Inactivity, for the chosen delay.
    Inactivity,
}

static METHOD: AtomicU8 = AtomicU8::new(0);
static IDLE: AtomicU32 = AtomicU32::new(IDLE_DEFAULT_MINUTES);
/// What changing the delay needs (inactivity only).
static INACTIVITY: Mutex<Option<Inactivity>> = Mutex::new(None);

struct Inactivity {
    conn: Connection,
    qh: QueueHandle<State>,
    notifier: ExtIdleNotifierV1,
    seat: wl_seat::WlSeat,
    current: ExtIdleNotificationV1,
}

pub fn method() -> Method {
    match METHOD.load(Ordering::Relaxed) {
        1 => Method::Desktop,
        2 => Method::Connectors,
        3 => Method::Inactivity,
        _ => Method::Unknown,
    }
}

fn set_method(m: Method) {
    METHOD.store(m as u8, Ordering::Relaxed);
}

/// A delay Réglages offers.
pub fn idle_minutes(minutes: u32) -> u32 {
    minutes.clamp(*IDLE_MINUTES.start(), *IDLE_MINUTES.end())
}

/// The inactivity delay (Réglages), applied at once if inactivity is how
/// the screens are followed.
pub fn set_idle_minutes(minutes: u32) {
    let minutes = idle_minutes(minutes);
    // Under the lock: the watcher reads the delay under it too.
    let mut inactivity = INACTIVITY.lock().unwrap_or_else(|e| e.into_inner());
    if IDLE.swap(minutes, Ordering::Relaxed) == minutes {
        return;
    }
    if let Some(i) = inactivity.as_mut() {
        i.current.destroy();
        i.current = i
            .notifier
            .get_idle_notification(minutes * 60_000, &i.seat, &i.qh, ());
        let _ = i.conn.flush();
        tracing::info!(minutes, "screen state: inactivity");
    }
}

/// Starts watching (nothing outside a Wayland session).
pub fn spawn(tx: UnboundedSender<bool>) {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if desktop.split(':').any(|d| d.eq_ignore_ascii_case("GNOME")) {
        set_method(Method::Desktop);
        tokio::spawn(gnome(tx));
        return;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("tuxrgb-screen".into())
        .spawn(move || {
            if let Err(e) = wayland(tx) {
                tracing::info!("screen state not followed: {e}");
            }
        });
}

/// All screens off (`None` while nothing is known).
pub fn all_off(modes: impl IntoIterator<Item = u32>) -> Option<bool> {
    let mut any = false;
    for m in modes {
        if m == 0 {
            return Some(false);
        }
        any = true;
    }
    any.then_some(true)
}

/// Every connected screen's connector (`card1-DP-1`…): `true` if powered.
fn connectors(root: &Path) -> Vec<bool> {
    let Ok(dir) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            // Not the cards themselves (`card1`) nor `renderD128`.
            if !name.starts_with("card") || !name.contains('-') {
                return None;
            }
            let path = entry.path();
            let read = |file: &str| std::fs::read_to_string(path.join(file)).ok();
            if read("status")?.trim() != "connected" {
                return None;
            }
            // On, Standby, Suspend or Off.
            Some(read("dpms")?.trim() == "On")
        })
        .collect()
}

/// Every connected screen off (`None`: no screen connected).
pub fn connectors_off(root: &Path) -> Option<bool> {
    all_off(connectors(root).into_iter().map(|on| u32::from(!on) * 3))
}

/// Whether someone uses the computer (from the idle notification).
#[derive(Debug)]
enum Use {
    Stopped,
    Resumed,
}

/// Reads the connectors while nobody uses the computer, and after an input
/// until the screens are back.
fn follow_connectors(
    root: &Path,
    uses: std::sync::mpsc::Receiver<Use>,
    tx: UnboundedSender<bool>,
    poll: Duration,
    wake: Duration,
) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut last = None;
    let mut report = |off: bool| {
        if last != Some(off) {
            last = Some(off);
            tracing::info!(off, "screens");
            let _ = tx.send(off);
        }
    };
    // Nobody uses the computer.
    let mut quiet = false;
    // An input the screens have not answered yet (they come back on).
    let mut input: Option<Instant> = None;
    loop {
        let event = if quiet || input.is_some() {
            uses.recv_timeout(poll)
        } else {
            uses.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match event {
            Ok(Use::Stopped) => quiet = true,
            Ok(Use::Resumed) => {
                quiet = false;
                input = Some(Instant::now());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let off = connectors_off(root);
        match input {
            // Someone used the computer: its screens are on, as soon as
            // they say so, or after `wake` anyway.
            Some(at) => {
                if off == Some(false) || at.elapsed() >= wake {
                    report(false);
                    input = None;
                }
            }
            None => {
                if let Some(off) = off {
                    report(off);
                }
            }
        }
    }
}

struct State {
    tx: UnboundedSender<bool>,
    /// KWin's DPMS manager, when the compositor has it.
    dpms: Option<OrgKdeKwinDpmsManager>,
    /// Mode of each output (by its global name).
    modes: HashMap<u32, u32>,
    last: Option<bool>,
    /// To the connectors' reader, when the screens are followed that way.
    uses: Option<std::sync::mpsc::Sender<Use>>,
}

impl State {
    fn report(&mut self, off: bool) {
        if self.last != Some(off) {
            self.last = Some(off);
            tracing::info!(off, "screens");
            let _ = self.tx.send(off);
        }
    }

    fn update(&mut self) {
        if let Some(off) = all_off(self.modes.values().copied()) {
            self.report(off);
        }
    }

    /// Follows the DPMS state of one output.
    fn watch(
        &self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        if let Some(manager) = &self.dpms {
            let output: wl_output::WlOutput = registry.bind(name, version.min(4), qh, name);
            manager.get(&output, qh, name);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, globals::GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &globals::GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            // A screen plugged in.
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_output" => state.watch(registry, name, version, qh),
            // A screen unplugged: its last state no longer counts.
            wl_registry::Event::GlobalRemove { name } if state.modes.remove(&name).is_some() => {
                state.update();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for State {
    fn event(
        _: &mut Self,
        _: &wl_output::WlOutput,
        _: wl_output::Event,
        _: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<OrgKdeKwinDpmsManager, ()> for State {
    fn event(
        _: &mut Self,
        _: &OrgKdeKwinDpmsManager,
        _: <OrgKdeKwinDpmsManager as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<OrgKdeKwinDpms, u32> for State {
    fn event(
        state: &mut Self,
        _: &OrgKdeKwinDpms,
        event: org_kde_kwin_dpms::Event,
        output: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            org_kde_kwin_dpms::Event::Mode { mode } => {
                state.modes.insert(*output, mode);
            }
            org_kde_kwin_dpms::Event::Done => state.update(),
            _ => {}
        }
    }
}

impl Dispatch<ExtIdleNotifierV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: <ExtIdleNotifierV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match (event, &state.uses) {
            (ext_idle_notification_v1::Event::Idled, Some(uses)) => {
                let _ = uses.send(Use::Stopped);
            }
            (ext_idle_notification_v1::Event::Resumed, Some(uses)) => {
                let _ = uses.send(Use::Resumed);
            }
            (ext_idle_notification_v1::Event::Idled, None) => state.report(true),
            (ext_idle_notification_v1::Event::Resumed, None) => state.report(false),
            _ => {}
        }
    }
}

fn wayland(tx: UnboundedSender<bool>) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (list, mut queue) =
        globals::registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let mut state = State {
        tx,
        dpms: list.bind(&qh, 1..=1, ()).ok(),
        modes: HashMap::new(),
        last: None,
        uses: None,
    };
    if state.dpms.is_some() {
        let outputs: Vec<(u32, u32)> = list.contents().with_list(|g| {
            g.iter()
                .filter(|g| g.interface == "wl_output")
                .map(|g| (g.name, g.version))
                .collect()
        });
        for (name, version) in outputs {
            state.watch(list.registry(), name, version, &qh);
        }
        set_method(Method::Desktop);
        tracing::info!("screen state: KWin DPMS");
    } else {
        let notifier: ExtIdleNotifierV1 = list
            .bind(&qh, 1..=2, ())
            .map_err(|_| "ni DPMS KWin ni ext-idle-notify".to_owned())?;
        let seat: wl_seat::WlSeat = list.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
        // The connectors are trusted only if they say a screen is on now
        // (TuxRGB starts with the session, screens on): a driver that never
        // updates them would read "off" all the time.
        let root = PathBuf::from(DRM);
        if connectors_off(&root) == Some(false) {
            let (uses, rx) = std::sync::mpsc::channel();
            let tx = state.tx.clone();
            std::thread::Builder::new()
                .name("tuxrgb-screens".into())
                .spawn(move || follow_connectors(&root, rx, tx, POLL, WAKE))
                .map_err(|e| e.to_string())?;
            state.uses = Some(uses);
            // Input only (version 2): a video that keeps the screen on
            // does not stop a shortcut from turning it off.
            let quiet = QUIET.as_millis() as u32;
            if notifier.version() >= 2 {
                notifier.get_input_idle_notification(quiet, &seat, &qh, ());
            } else {
                notifier.get_idle_notification(quiet, &seat, &qh, ());
            }
            set_method(Method::Connectors);
            tracing::info!("screen state: DRM connectors");
        } else {
            let mut inactivity = INACTIVITY.lock().unwrap_or_else(|e| e.into_inner());
            let minutes = IDLE.load(Ordering::Relaxed);
            let current = notifier.get_idle_notification(minutes * 60_000, &seat, &qh, ());
            *inactivity = Some(Inactivity {
                conn: conn.clone(),
                qh: qh.clone(),
                notifier,
                seat,
                current,
            });
            set_method(Method::Inactivity);
            tracing::info!(minutes, "screen state: inactivity");
        }
    }
    loop {
        queue
            .blocking_dispatch(&mut state)
            .map_err(|e| e.to_string())?;
    }
}

/// GNOME: `PowerSaveMode` of Mutter (0 on, 1 standby, 2 suspend, 3 off).
async fn gnome(tx: UnboundedSender<bool>) {
    use futures::StreamExt;
    let Ok(conn) = zbus::Connection::session().await else {
        return;
    };
    let Ok(proxy) = zbus::Proxy::new(
        &conn,
        "org.gnome.Mutter.DisplayConfig",
        "/org/gnome/Mutter/DisplayConfig",
        "org.gnome.Mutter.DisplayConfig",
    )
    .await
    else {
        return;
    };
    tracing::info!("screen state: Mutter PowerSaveMode");
    let mut changes = proxy.receive_property_changed::<i32>("PowerSaveMode").await;
    let mut last = None;
    while let Some(change) = changes.next().await {
        if let Ok(mode) = change.get().await {
            let off = mode != 0;
            if last != Some(off) {
                last = Some(off);
                let _ = tx.send(off);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_must_be_off() {
        assert_eq!(all_off([]), None);
        assert_eq!(all_off([3]), Some(true));
        assert_eq!(all_off([3, 2]), Some(true));
        assert_eq!(all_off([3, 0]), Some(false));
    }

    /// A `/sys/class/drm` of its own: (connector, status, dpms).
    fn drm(name: &str, connectors: &[(&str, &str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("tuxrgb-drm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["card1", "renderD128"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for (c, status, dpms) in connectors {
            set(&root, c, status, dpms);
        }
        root
    }

    fn set(root: &Path, connector: &str, status: &str, dpms: &str) {
        let dir = root.join(connector);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("status"), format!("{status}\n")).unwrap();
        std::fs::write(dir.join("dpms"), format!("{dpms}\n")).unwrap();
    }

    #[test]
    fn connected_screens_only_count() {
        let root = drm(
            "count",
            &[
                ("card1-DP-1", "connected", "On"),
                ("card1-HDMI-A-1", "disconnected", "Off"),
                ("card0-Writeback-1", "unknown", "Off"),
                // Connected but not used by the desktop: always off.
                ("card0-eDP-1", "connected", "Off"),
            ],
        );
        assert_eq!(connectors_off(&root), Some(false));
        set(&root, "card1-DP-1", "connected", "Off");
        assert_eq!(connectors_off(&root), Some(true));
        set(&root, "card1-DP-1", "connected", "Standby");
        assert_eq!(connectors_off(&root), Some(true));
        set(&root, "card1-DP-1", "disconnected", "Off");
        set(&root, "card0-eDP-1", "disconnected", "Off");
        assert_eq!(connectors_off(&root), None);
        assert_eq!(connectors_off(Path::new("/nonexistent")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// niri powers the screens off after DankMaterialShell's delay, then
    /// back on at the first input.
    #[test]
    fn the_leds_follow_the_connectors() {
        let root = drm("follow", &[("card1-DP-1", "connected", "On")]);
        let (uses, rx) = std::sync::mpsc::channel();
        let (tx, mut reports) = tokio::sync::mpsc::unbounded_channel();
        let poll = Duration::from_millis(20);
        let reader = {
            let root = root.clone();
            std::thread::spawn(move || {
                follow_connectors(&root, rx, tx, poll, Duration::from_millis(300))
            })
        };
        let next = |reports: &mut tokio::sync::mpsc::UnboundedReceiver<bool>| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                if let Ok(off) = reports.try_recv() {
                    return Some(off);
                }
                if Instant::now() > until {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // Nobody uses the computer: the screens are on.
        uses.send(Use::Stopped).unwrap();
        assert_eq!(next(&mut reports), Some(false));
        // The shell turns them off.
        set(&root, "card1-DP-1", "connected", "Off");
        assert_eq!(next(&mut reports), Some(true));
        // An input: off until the screen is back on.
        uses.send(Use::Resumed).unwrap();
        std::thread::sleep(poll * 5);
        assert!(reports.try_recv().is_err());
        set(&root, "card1-DP-1", "connected", "On");
        assert_eq!(next(&mut reports), Some(false));

        // Off again, and after a key press (then nothing) the screen never
        // says it is back: someone used the computer, so the LEDs come back
        // anyway; the connectors are read again while nobody uses it.
        uses.send(Use::Stopped).unwrap();
        set(&root, "card1-DP-1", "connected", "Off");
        assert_eq!(next(&mut reports), Some(true));
        uses.send(Use::Resumed).unwrap();
        uses.send(Use::Stopped).unwrap();
        assert_eq!(next(&mut reports), Some(false));
        assert_eq!(next(&mut reports), Some(true));

        drop(uses);
        reader.join().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The delay chosen in Réglages applies at once (the idle notification
    /// is replaced from the interface thread while the watcher waits).
    #[test]
    #[ignore = "needs a Wayland compositor with ext-idle-notify, without KWin's DPMS nor DRM connectors"]
    fn a_new_delay_applies_at_once() {
        let (tx, mut reports) = tokio::sync::mpsc::unbounded_channel();
        set_idle_minutes(10);
        spawn(tx);
        let until = Instant::now() + Duration::from_secs(5);
        while method() != Method::Inactivity {
            assert!(Instant::now() < until, "{:?}", method());
            std::thread::sleep(Duration::from_millis(20));
        }
        set_idle_minutes(1);
        let set = Instant::now();
        loop {
            if let Ok(off) = reports.try_recv() {
                assert!(off);
                break;
            }
            assert!(set.elapsed() < Duration::from_secs(70), "still on");
            std::thread::sleep(Duration::from_millis(100));
        }
        let after = set.elapsed();
        assert!(after >= Duration::from_secs(59), "{after:?}");
    }

    #[test]
    fn the_delay_stays_in_range() {
        assert_eq!(idle_minutes(0), 1);
        assert_eq!(idle_minutes(15), 15);
        assert_eq!(idle_minutes(500), 60);
    }
}
