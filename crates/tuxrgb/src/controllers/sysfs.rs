//! The controllers as Linux shows them in sysfs, and their lights.
//!
//! A controller is an input device with a gamepad's south button (A, cross,
//! B on Nintendo), outside `/sys/devices/virtual` (Steam Input, joycond…
//! make virtual copies of real controllers). Its LEDs, battery and firmware
//! version hang off its parent device: the HID device (`hid-playstation`,
//! `hid-nintendo`, Bluetooth), the GIP client (`xone`) or the USB interface
//! (`xpad`).

use super::gip::driver::Target;
use super::gip::uinput::{Caps, Identity};
use super::{Battery, BatteryLevel, Controller, Led, LedRole, Link, UsbDrive};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `BTN_SOUTH`: every gamepad has it, the touchpads and motion sensors of
/// the same controllers do not.
const BTN_SOUTH: usize = 0x130;

/// Every controller connected, in connection order.
pub fn scan(root: &Path) -> Vec<Controller> {
    let Ok(root) = fs::canonicalize(root) else {
        return Vec::new();
    };
    let virtual_dir = root.join("sys/devices/virtual");
    let mut inputs: Vec<(u32, PathBuf)> = entries(&root.join("sys/class/input"))
        .into_iter()
        .filter_map(|(name, path)| Some((name.strip_prefix("input")?.parse().ok()?, path)))
        .collect();
    inputs.sort();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, link) in inputs {
        let Ok(dev) = fs::canonicalize(&link) else {
            continue;
        };
        if dev.starts_with(&virtual_dir)
            || !has_key(
                &read(&dev.join("capabilities/key")).unwrap_or_default(),
                BTN_SOUTH,
            )
        {
            continue;
        }
        let Ok(parent) = fs::canonicalize(dev.join("device")) else {
            continue;
        };
        // One card per controller (a few create two gamepad inputs).
        if seen.insert(parent.clone()) {
            out.push(controller(&root, &dev, &parent));
        }
    }
    out
}

fn controller(root: &Path, dev: &Path, parent: &Path) -> Controller {
    let vendor = read_hex(&dev.join("id/vendor")).unwrap_or(0) as u16;
    let product = read_hex(&dev.join("id/product")).unwrap_or(0) as u16;
    let bustype = read_hex(&dev.join("id/bustype")).unwrap_or(0);
    let uniq = read(&dev.join("uniq"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let driver = link_name(&parent.join("driver")).unwrap_or_default();
    let name = read(&dev.join("name"))
        .filter(|n| n.len() <= 128)
        .unwrap_or_else(|| format!("{vendor:04x}:{product:04x}"));
    let key = if uniq.is_empty() || uniq.len() > 64 {
        format!("{vendor:04x}:{product:04x}")
    } else {
        format!("{vendor:04x}:{product:04x}/{uniq}")
    };
    let mut leds: Vec<Led> = Vec::new();
    let mut light_bar = false;
    // The LEDs of a few drivers (Switch 2 controllers) hang off the input.
    for dir in [parent, dev] {
        for (led, path) in entries(&dir.join("leds")) {
            let max = read_u32(&path.join("max_brightness")).unwrap_or(0);
            match classify(&led, max, &driver) {
                Kind::LightBar => light_bar = true,
                Kind::Led(role) if !leds.iter().any(|l| l.role == role) => leds.push(Led {
                    role,
                    value: read_u32(&path.join("brightness")).unwrap_or(0).min(max),
                    name: led,
                    max,
                }),
                _ => {}
            }
        }
    }
    leds.sort_by_key(|l| l.role);
    // A wired Xbox controller xpad has: TuxRGB can drive it itself.
    let usb_drive = gip_target(root, parent).map(|_| UsbDrive::Available);
    Controller {
        key,
        name,
        vendor,
        product,
        family: super::family(vendor, &driver),
        link: link(bustype, parent, &driver),
        battery: battery(parent),
        firmware: firmware(dev, parent, &driver),
        hidraw_denied: light_bar && hidraw_denied(root, parent),
        leds,
        light_bar,
        driver,
        error: None,
        usb_drive,
        sys: parent.to_path_buf(),
    }
}

/// What TuxRGB needs to drive a wired Xbox controller itself, from its USB
/// interface while xpad has it: the GIP interface (vendor class 0xff,
/// subclass 0x47, protocol 0xd0, number 0) of a Microsoft controller TuxRGB
/// knows, its interrupt endpoints, its device node and xpad's gamepad (name,
/// identifiers, capabilities) to copy.
pub fn gip_target(root: &Path, intf: &Path) -> Option<Target> {
    if link_name(&intf.join("driver")).as_deref() != Some("xpad") {
        return None;
    }
    let class = |f: &str| read_hex(&intf.join(f));
    if (
        class("bInterfaceClass")?,
        class("bInterfaceSubClass")?,
        class("bInterfaceProtocol")?,
    ) != (0xff, 0x47, 0xd0)
    {
        return None;
    }
    let interface = class("bInterfaceNumber")?;
    if interface != 0 {
        return None;
    }
    let usb = intf.parent()?;
    let model = super::gip::model(
        read_hex(&usb.join("idVendor"))? as u16,
        read_hex(&usb.join("idProduct"))? as u16,
        read_hex(&usb.join("bcdDevice")).unwrap_or(0) as u16,
    )?;
    let node = root.join(format!(
        "dev/bus/usb/{:03}/{:03}",
        read_u32(&usb.join("busnum"))?,
        read_u32(&usb.join("devnum"))?
    ));
    let (mut ep_in, mut ep_out) = (None, None);
    for (name, ep) in entries(intf) {
        if !name.starts_with("ep_") || read(&ep.join("type")).as_deref() != Some("Interrupt") {
            continue;
        }
        let address = read_hex(&ep.join("bEndpointAddress"))? as u8;
        match read(&ep.join("direction")).as_deref() {
            Some("in") => ep_in = ep_in.or(Some(address)),
            Some("out") => ep_out = ep_out.or(Some(address)),
            _ => {}
        }
    }
    let (_, input) = entries(&intf.join("input"))
        .into_iter()
        .find(|(n, _)| n.starts_with("input"))?;
    let identity = Identity {
        name: read(&input.join("name"))?,
        phys: read(&input.join("phys")).unwrap_or_default(),
        bustype: read_hex(&input.join("id/bustype"))? as u16,
        vendor: read_hex(&input.join("id/vendor"))? as u16,
        product: read_hex(&input.join("id/product"))? as u16,
        version: read_hex(&input.join("id/version")).unwrap_or(0) as u16,
    };
    let caps_of = |f: &str| bits(&read(&input.join("capabilities").join(f)).unwrap_or_default());
    let caps = Caps {
        ev: caps_of("ev"),
        keys: caps_of("key"),
        abs: caps_of("abs"),
        ff: caps_of("ff"),
    };
    // A gamepad at least: never an empty copy.
    if !caps.keys.contains(&super::gip::BTN_A) {
        return None;
    }
    Some(Target {
        node,
        interface,
        ep_in: ep_in?,
        ep_out: ep_out?,
        model,
        identity,
        caps,
    })
}

/// Wired Xbox controllers TuxRGB knows whose GIP interface has no driver:
/// TuxRGB stopped while driving them (a crash) and could not give them
/// back. Their device node and interface, to let xpad have them again.
pub fn orphans(root: &Path) -> Vec<(PathBuf, u32)> {
    let mut out = Vec::new();
    for (name, intf) in entries(&root.join("sys/bus/usb/devices")) {
        if !name.ends_with(":1.0") || intf.join("driver").exists() {
            continue;
        }
        let class = |f: &str| read_hex(&intf.join(f));
        if (
            class("bInterfaceClass"),
            class("bInterfaceSubClass"),
            class("bInterfaceProtocol"),
        ) != (Some(0xff), Some(0x47), Some(0xd0))
        {
            continue;
        }
        let Some(usb) = fs::canonicalize(&intf)
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
        else {
            continue;
        };
        let known = read_hex(&usb.join("idVendor")) == Some(u32::from(super::gip::MICROSOFT))
            && read_hex(&usb.join("idProduct"))
                .is_some_and(|p| super::gip::PRODUCTS.contains(&(p as u16)));
        if let (true, Some(bus), Some(dev)) = (
            known,
            read_u32(&usb.join("busnum")),
            read_u32(&usb.join("devnum")),
        ) {
            out.push((root.join(format!("dev/bus/usb/{bus:03}/{dev:03}")), 0));
        }
    }
    out
}

enum Kind {
    Led(LedRole),
    LightBar,
    Ignore,
}

fn classify(name: &str, max: u32, driver: &str) -> Kind {
    // PlayStation: the light bar (one multicolour LED, or the four LEDs of
    // a DualShock 4) and the player lights belong to the RGB effects,
    // through OpenRGB.
    if matches!(driver, "playstation" | "sony") {
        return if name.ends_with(":rgb:indicator") || name.ends_with(":global") {
            Kind::LightBar
        } else {
            Kind::Ignore
        };
    }
    if max == 0 {
        return Kind::Ignore;
    }
    // xone: the light of the Xbox button.
    if name.starts_with("gip") && name.ends_with(":white:status") {
        return Kind::Led(LedRole::Button);
    }
    // The same with the driver proposed for the kernel (0–100, same levels).
    if driver == "xbox-gip" && name.ends_with(":white:power") {
        return Kind::Led(LedRole::Button);
    }
    match name.rsplit_once(":player-").map(|(_, n)| n.parse::<u8>()) {
        // hid-nintendo: the HOME button light is "…:blue:player-5", 0–15.
        Some(Ok(5)) if max > 1 => Kind::Led(LedRole::Button),
        Some(Ok(n @ 1..=4)) if max == 1 => Kind::Led(LedRole::Player(n)),
        _ => Kind::Ignore,
    }
}

fn link(bustype: u32, parent: &Path, driver: &str) -> Link {
    match bustype {
        0x03 => Link::Usb,
        0x05 => Link::Bluetooth,
        // xone reports a virtual bus: the controller (gipN.M) hangs off its
        // adapter (gipN), itself off a USB interface whose driver says
        // whether it is the controller's cable or the wireless adapter.
        _ if driver.starts_with("xone") => {
            match parent
                .parent()
                .and_then(Path::parent)
                .and_then(|usb| link_name(&usb.join("driver")))
                .as_deref()
            {
                Some("xone-dongle") => Link::XboxAdapter,
                Some("xone-wired") => Link::Usb,
                _ => Link::Other,
            }
        }
        _ => Link::Other,
    }
}

fn battery(parent: &Path) -> Option<Battery> {
    entries(&parent.join("power_supply"))
        .into_iter()
        .find_map(|(_, p)| {
            if read(&p.join("type")).is_some_and(|t| t != "Battery") {
                return None;
            }
            let percent = read_u32(&p.join("capacity")).map(|v| v.min(100) as u8);
            let level = match read(&p.join("capacity_level")).as_deref() {
                Some("Critical") => Some(BatteryLevel::Critical),
                Some("Low") => Some(BatteryLevel::Low),
                Some("Normal") => Some(BatteryLevel::Normal),
                Some("High") => Some(BatteryLevel::High),
                Some("Full") => Some(BatteryLevel::Full),
                _ => None,
            };
            (percent.is_some() || level.is_some()).then(|| Battery {
                percent,
                level,
                charging: read(&p.join("status")).as_deref() == Some("Charging"),
            })
        })
}

fn firmware(dev: &Path, parent: &Path, driver: &str) -> Option<String> {
    // hid-playstation ("0x…"), recent xone ("5.17.3202.0").
    if let Some(v) = read(&parent.join("firmware_version"))
        .filter(|v| v.len() <= 40 && v.chars().all(|c| c.is_ascii_graphic()))
    {
        return Some(v);
    }
    // Older xone: major and minor of the version the controller announced.
    if driver.starts_with("xone") {
        let v = read_hex(&dev.join("id/version"))?;
        if v != 0 {
            return Some(format!("{}.{}", v >> 8, v & 0xff));
        }
    }
    None
}

/// No `/dev/hidraw*` node of the controller can be opened.
fn hidraw_denied(root: &Path, parent: &Path) -> bool {
    let nodes = entries(&parent.join("hidraw"));
    !nodes.is_empty()
        && !nodes
            .iter()
            .any(|(name, _)| accessible(&root.join("dev").join(name)))
}

fn accessible(path: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
    unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

/// Bits per word of a capability bitmap: the kernel prints `unsigned long`
/// words, 64 bits on every 64-bit kernel (one of them is then longer than 8
/// digits).
fn word_bits(words: &[&str]) -> usize {
    if words.iter().any(|w| w.len() > 8) {
        64
    } else {
        usize::BITS as usize
    }
}

/// Whether a capability bitmap (`capabilities/key`: hexadecimal words, the
/// most significant first) has `bit` set.
fn has_key(bitmap: &str, bit: usize) -> bool {
    let words: Vec<&str> = bitmap.split_whitespace().collect();
    let bits = word_bits(&words);
    words
        .iter()
        .rev()
        .nth(bit / bits)
        .and_then(|w| u64::from_str_radix(w, 16).ok())
        .is_some_and(|w| w >> (bit % bits) & 1 == 1)
}

/// Every bit set in a capability bitmap, in order.
pub fn bits(bitmap: &str) -> Vec<u16> {
    let words: Vec<&str> = bitmap.split_whitespace().collect();
    let size = word_bits(&words);
    let mut out = Vec::new();
    for (i, w) in words.iter().rev().enumerate() {
        let Ok(v) = u64::from_str_radix(w, 16) else {
            continue;
        };
        for b in 0..size.min(64) {
            if v >> b & 1 == 1
                && let Ok(code) = u16::try_from(i * size + b)
            {
                out.push(code);
            }
        }
    }
    out
}

/// A capability bitmap as the kernel prints it (demo tree, tests).
fn bitmap(codes: &[u16]) -> String {
    let words = codes
        .iter()
        .map(|c| usize::from(*c) / 64)
        .max()
        .map_or(1, |m| m + 1);
    let mut v = vec![0u64; words];
    for c in codes {
        v[usize::from(*c) / 64] |= 1 << (c % 64);
    }
    v.iter()
        .rev()
        .map(|w| format!("{w:x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .collect();
    v.sort();
    v
}

fn read(path: &Path) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

fn read_u32(path: &Path) -> Option<u32> {
    read(path)?.parse().ok()
}

fn read_hex(path: &Path) -> Option<u32> {
    let s = read(path)?;
    u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

fn link_name(path: &Path) -> Option<String> {
    fs::read_link(path)
        .ok()?
        .file_name()?
        .to_str()
        .map(str::to_owned)
}

/// Sets LED brightnesses: in sysfs when the file is writable, else through
/// logind, which lets the user of the active session set the LEDs of their
/// seat (no rule to install, nothing writable by other users).
pub struct Writer {
    root: PathBuf,
    logind: Logind,
}

impl Writer {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            logind: Logind::default(),
        }
    }

    pub fn set(&mut self, led: &str, value: u32) -> Result<(), String> {
        if led.is_empty() || led.contains('/') || led.starts_with('.') {
            return Err(format!("invalid LED name {led:?}"));
        }
        let path = self
            .root
            .join("sys/class/leds")
            .join(led)
            .join("brightness");
        let err = match fs::write(&path, value.to_string()) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        // Not ours to write (the usual case), or a read-only /sys (Flatpak).
        let denied = matches!(
            err.raw_os_error(),
            Some(libc::EACCES | libc::EPERM | libc::EROFS)
        );
        if denied && self.root == Path::new("/") {
            self.logind.set_brightness(led, value)
        } else {
            Err(err.to_string())
        }
    }
}

/// `org.freedesktop.login1.Session.SetBrightness` on the caller's session,
/// from the controllers thread (its own small runtime, made at first use).
#[derive(Default)]
struct Logind {
    runtime: Option<tokio::runtime::Runtime>,
    proxy: Option<zbus::Proxy<'static>>,
}

impl Logind {
    fn set_brightness(&mut self, led: &str, value: u32) -> Result<(), String> {
        if self.runtime.is_none() {
            self.runtime = Some(
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?,
            );
        }
        let Some(runtime) = &self.runtime else {
            return Err("no runtime".into());
        };
        let cached = self.proxy.clone();
        let led = led.to_owned();
        let (proxy, result) = runtime.block_on(async move {
            let proxy = match cached {
                Some(p) => p,
                None => {
                    let conn = zbus::Connection::system()
                        .await
                        .map_err(|e| e.to_string())?;
                    zbus::Proxy::new(
                        &conn,
                        "org.freedesktop.login1",
                        "/org/freedesktop/login1/session/auto",
                        "org.freedesktop.login1.Session",
                    )
                    .await
                    .map_err(|e| e.to_string())?
                }
            };
            let body = ("leds", led.as_str(), value);
            let call = proxy.call_method("SetBrightness", &body);
            let result = match tokio::time::timeout(Duration::from_secs(5), call).await {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err("logind did not answer".to_owned()),
            };
            Ok::<_, String>((proxy, result))
        })?;
        self.proxy = Some(proxy);
        result
    }
}

/// A sysfs tree with three controllers, as the drivers make them (tests,
/// screenshot tour): a wired Xbox Series X|S controller xpad has, a
/// DualSense and a Switch Pro Controller over Bluetooth.
pub fn demo_tree(root: &Path) -> std::io::Result<()> {
    let mut t = Tree::new(root);
    wired_xbox(&mut t)?;
    // DualSense over Bluetooth (hid-playstation).
    let bt = "sys/devices/pci0000:00/0000:00:14.0/usb1/1-10/1-10:1.0/bluetooth/hci0";
    let ds = format!("{bt}/hci0:256/0005:054C:0CE6.0006");
    t.link(&format!("{ds}/driver"), "sys/bus/hid/drivers/playstation")?;
    t.put(&format!("{ds}/firmware_version"), "0x0110002a")?;
    t.dir(&format!("{ds}/hidraw/hidraw5"))?;
    t.put("dev/hidraw5", "")?;
    let mac = "a0:5a:5d:12:34:56";
    t.input(
        &ds,
        23,
        "DualSense Wireless Controller",
        ["0005", "054c", "0ce6", "8100"],
        mac,
        GAMEPAD,
    )?;
    t.input(
        &ds,
        24,
        "DualSense Wireless Controller Motion Sensors",
        ["0005", "054c", "0ce6", "8100"],
        mac,
        "0",
    )?;
    t.input(
        &ds,
        25,
        "DualSense Wireless Controller Touchpad",
        ["0005", "054c", "0ce6", "8100"],
        mac,
        TOUCHPAD,
    )?;
    t.led(&ds, "input23:rgb:indicator", 255, 255)?;
    for n in 1..=5 {
        t.led(
            &ds,
            &format!("input23:white:player-{n}"),
            u32::from(n == 3),
            1,
        )?;
    }
    t.battery(
        &ds,
        &format!("ps-controller-battery-{mac}"),
        &[("capacity", "70"), ("status", "Charging")],
    )?;

    // Switch Pro Controller over Bluetooth (hid-nintendo).
    let pro = format!("{bt}/hci0:512/0005:057E:2009.0007");
    t.link(&format!("{pro}/driver"), "sys/bus/hid/drivers/nintendo")?;
    let mac = "98:b6:e9:12:34:56";
    t.input(
        &pro,
        26,
        "Nintendo Switch Pro Controller",
        ["0005", "057e", "2009", "8001"],
        mac,
        GAMEPAD,
    )?;
    t.input(
        &pro,
        27,
        "Nintendo Switch Pro Controller (IMU)",
        ["0005", "057e", "2009", "8001"],
        mac,
        "0",
    )?;
    for n in 1..=4 {
        t.led(
            &pro,
            &format!("0005:057E:2009.0007:green:player-{n}"),
            u32::from(n == 1),
            1,
        )?;
    }
    t.led(&pro, "0005:057E:2009.0007:blue:player-5", 0, 15)?;
    t.battery(
        &pro,
        &format!("nintendo_switch_controller_battery_{mac}"),
        &[("capacity_level", "High"), ("status", "Discharging")],
    )?;
    Ok(())
}

/// A wired Xbox Series X|S controller on USB, with xpad: the USB device
/// and its GIP interface (interrupt endpoints 0x02 and 0x81), xpad's
/// gamepad with its capabilities, and the device node.
fn wired_xbox(t: &mut Tree) -> std::io::Result<()> {
    use super::gip::*;
    let usb = "sys/devices/pci0000:00/0000:00:14.0/usb1/1-2";
    for (k, v) in [
        ("idVendor", "045e"),
        ("idProduct", "0b12"),
        ("bcdDevice", "0517"),
        ("busnum", "1"),
        ("devnum", "5"),
        ("serial", "3039373130303637313231303139"),
    ] {
        t.put(&format!("{usb}/{k}"), v)?;
    }
    let intf = format!("{usb}/1-2:1.0");
    t.link(&format!("{intf}/driver"), "sys/bus/usb/drivers/xpad")?;
    for (k, v) in [
        ("bInterfaceClass", "ff"),
        ("bInterfaceSubClass", "47"),
        ("bInterfaceProtocol", "d0"),
        ("bInterfaceNumber", "00"),
    ] {
        t.put(&format!("{intf}/{k}"), v)?;
    }
    for (ep, address, direction) in [("ep_02", "02", "out"), ("ep_81", "81", "in")] {
        t.put(&format!("{intf}/{ep}/bEndpointAddress"), address)?;
        t.put(&format!("{intf}/{ep}/type"), "Interrupt")?;
        t.put(&format!("{intf}/{ep}/direction"), direction)?;
    }
    t.link("sys/bus/usb/devices/1-2:1.0", &intf)?;
    t.put("dev/bus/usb/001/005", "")?;
    let keys = [
        BTN_A, BTN_B, BTN_X, BTN_Y, BTN_TL, BTN_TR, BTN_SELECT, BTN_START, BTN_MODE, BTN_THUMBL,
        BTN_THUMBR, KEY_RECORD,
    ];
    t.input(
        &intf,
        20,
        "Microsoft Xbox Series S|X Controller",
        ["0003", "045e", "0b12", "0517"],
        "",
        &bitmap(&keys),
    )?;
    let input = format!("{intf}/input/input20");
    t.put(&format!("{input}/phys"), "usb-0000:00:14.0-2/input0")?;
    t.put(
        &format!("{input}/capabilities/ev"),
        &bitmap(&[EV_SYN, EV_KEY, EV_ABS, EV_FF]),
    )?;
    t.put(
        &format!("{input}/capabilities/abs"),
        &bitmap(&[
            ABS_X, ABS_Y, ABS_Z, ABS_RX, ABS_RY, ABS_RZ, ABS_HAT0X, ABS_HAT0Y,
        ]),
    )?;
    // Rumble, and what the kernel's memless layer adds to it.
    t.put(
        &format!("{input}/capabilities/ff"),
        &bitmap(&[0x50, 0x51, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x60]),
    )
}

/// An Xbox controller on the Xbox Wireless Adapter, with xone (tests).
#[cfg(test)]
fn xone(t: &mut Tree) -> std::io::Result<()> {
    let usb = "sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.0";
    t.link(&format!("{usb}/driver"), "sys/bus/usb/drivers/xone-dongle")?;
    let gip = format!("{usb}/gip0/gip0.0");
    t.link(
        &format!("{gip}/driver"),
        "sys/bus/gip/drivers/xone-gip-gamepad",
    )?;
    t.put(&format!("{gip}/firmware_version"), "5.23.5.0")?;
    t.input(
        &gip,
        30,
        "Microsoft Xbox Controller",
        ["0006", "045e", "0b12", "0517"],
        "",
        GAMEPAD,
    )?;
    t.led(&gip, "gip0.0:white:status", 20, 50)?;
    t.battery(
        &gip,
        "gip0.0",
        &[("capacity_level", "Normal"), ("status", "Discharging")],
    )
}

/// `capabilities/key` of a gamepad (BTN_SOUTH … BTN_THUMBR).
const GAMEPAD: &str = "3fff000000000000 0 0 0 0";
/// … and of its touchpad (BTN_LEFT, BTN_TOOL_FINGER, BTN_TOUCH…).
const TOUCHPAD: &str = "2420 10000 0 0 0 0";

/// Writes a fake sysfs tree (symbolic links as absolute paths in the tree).
struct Tree {
    root: PathBuf,
}

impl Tree {
    fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    fn dir(&mut self, path: &str) -> std::io::Result<()> {
        fs::create_dir_all(self.root.join(path))
    }

    fn put(&mut self, path: &str, content: &str) -> std::io::Result<()> {
        let p = self.root.join(path);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(p, format!("{content}\n"))
    }

    fn link(&mut self, path: &str, target: &str) -> std::io::Result<()> {
        let p = self.root.join(path);
        let target = self.root.join(target);
        fs::create_dir_all(&target)?;
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        let _ = fs::remove_file(&p);
        std::os::unix::fs::symlink(target, p)
    }

    fn input(
        &mut self,
        parent: &str,
        n: u32,
        name: &str,
        [bus, vendor, product, version]: [&str; 4],
        uniq: &str,
        keys: &str,
    ) -> std::io::Result<()> {
        let dev = format!("{parent}/input/input{n}");
        self.put(&format!("{dev}/name"), name)?;
        self.put(&format!("{dev}/uniq"), uniq)?;
        self.put(&format!("{dev}/id/bustype"), bus)?;
        self.put(&format!("{dev}/id/vendor"), vendor)?;
        self.put(&format!("{dev}/id/product"), product)?;
        self.put(&format!("{dev}/id/version"), version)?;
        self.put(&format!("{dev}/capabilities/key"), keys)?;
        self.link(&format!("{dev}/device"), parent)?;
        self.link(&format!("sys/class/input/input{n}"), &dev)
    }

    fn led(&mut self, parent: &str, name: &str, value: u32, max: u32) -> std::io::Result<()> {
        let dir = format!("{parent}/leds/{name}");
        self.put(&format!("{dir}/brightness"), &value.to_string())?;
        self.put(&format!("{dir}/max_brightness"), &max.to_string())?;
        self.link(&format!("sys/class/leds/{name}"), &dir)
    }

    fn battery(&mut self, parent: &str, name: &str, props: &[(&str, &str)]) -> std::io::Result<()> {
        let dir = format!("{parent}/power_supply/{name}");
        self.put(&format!("{dir}/type"), "Battery")?;
        for (k, v) in props {
            self.put(&format!("{dir}/{k}"), v)?;
        }
        self.link(&format!("sys/class/power_supply/{name}"), &dir)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::controllers::Family;

    /// A fresh directory under the system temporary directory.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tuxrgb-controllers-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The demo tree and an Xbox controller on the wireless adapter (xone).
    pub(crate) fn full_tree(root: &Path) {
        demo_tree(root).unwrap();
        xone(&mut Tree::new(root)).unwrap();
    }

    #[test]
    fn finds_each_controller_once_with_its_lights_battery_and_firmware() {
        let root = scratch("scan");
        full_tree(&root);
        let found = scan(&root);
        let titles: Vec<String> = found.iter().map(|c| c.name.clone()).collect();
        assert_eq!(
            titles,
            [
                "Microsoft Xbox Series S|X Controller",
                "DualSense Wireless Controller",
                "Nintendo Switch Pro Controller",
                "Microsoft Xbox Controller",
            ],
            "the touchpad, the motion sensors and the IMU are not controllers"
        );

        // Wired, xpad: no light of its own, TuxRGB can drive it.
        let wired = &found[0];
        assert_eq!(wired.key, "045e:0b12");
        assert_eq!((wired.family, wired.link), (Family::Xbox, Link::Usb));
        assert_eq!(wired.driver, "xpad");
        assert!(wired.leds.is_empty());
        assert_eq!(wired.usb_drive, Some(UsbDrive::Available));
        assert_eq!(wired.title(), "Manette Xbox Series X|S");

        let xbox = &found[3];
        assert_eq!(xbox.usb_drive, None, "xone sets its light itself");
        assert_eq!(xbox.key, "045e:0b12");
        assert_eq!(xbox.family, Family::Xbox);
        assert_eq!(xbox.link, Link::XboxAdapter);
        assert_eq!(xbox.firmware.as_deref(), Some("5.23.5.0"));
        assert_eq!(
            xbox.battery,
            Some(Battery {
                percent: None,
                level: Some(BatteryLevel::Normal),
                charging: false
            })
        );
        let button = xbox.button().unwrap();
        assert_eq!(
            (button.name.as_str(), button.value, button.max),
            ("gip0.0:white:status", 20, 50)
        );
        assert_eq!(xbox.players().count(), 0);

        let ds = &found[1];
        assert_eq!(ds.key, "054c:0ce6/a0:5a:5d:12:34:56");
        assert_eq!(ds.link, Link::Bluetooth);
        assert!(ds.light_bar, "light bar seen");
        assert!(ds.leds.is_empty(), "its lights belong to the RGB effects");
        assert!(!ds.hidraw_denied);
        assert_eq!(ds.firmware.as_deref(), Some("0x0110002a"));
        assert_eq!(ds.battery.unwrap().percent, Some(70));
        assert!(ds.battery.unwrap().charging);

        let pro = &found[2];
        assert_eq!(pro.family, Family::Nintendo);
        assert_eq!(pro.button().map(|l| l.max), Some(15));
        assert_eq!(pro.players().count(), 4);
        assert_eq!(pro.players_mask(), 0b0001);
        assert_eq!(pro.firmware, None);
        assert_eq!(pro.battery.unwrap().level, Some(BatteryLevel::High));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_wired_xbox_controller_can_be_driven() {
        use crate::controllers::gip;
        let root = scratch("gip");
        demo_tree(&root).unwrap();
        let c = &scan(&root)[0];
        let t = gip_target(&root.canonicalize().unwrap(), &c.sys).unwrap();
        assert!(t.node.ends_with("dev/bus/usb/001/005"));
        assert_eq!((t.interface, t.ep_in, t.ep_out), (0, 0x81, 0x02));
        assert_eq!(t.model, gip::model(gip::MICROSOFT, 0x0b12, 0x0517).unwrap());
        assert_eq!(t.identity.name, "Microsoft Xbox Series S|X Controller");
        assert_eq!(t.identity.phys, "usb-0000:00:14.0-2/input0");
        assert_eq!(
            (
                t.identity.bustype,
                t.identity.vendor,
                t.identity.product,
                t.identity.version
            ),
            (3, 0x045e, 0x0b12, 0x0517)
        );
        assert!(t.caps.keys.contains(&gip::BTN_A) && t.caps.keys.contains(&gip::KEY_RECORD));
        assert_eq!(t.caps.keys.len(), 12);
        assert_eq!(t.caps.abs.len(), 8);
        assert_eq!(t.caps.ev, vec![0, 1, 3, 0x15]);
        assert_eq!(
            t.caps.ff,
            vec![0x50, 0x51, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x60]
        );
        assert!(orphans(&root).is_empty(), "xpad has it");

        // Another driver (xone-wired), or a model TuxRGB does not know: no.
        let intf = c.sys.clone();
        fs::remove_file(intf.join("driver")).unwrap();
        assert!(gip_target(&root, &intf).is_none());
        // Without a driver at all: left behind by a crash, xpad gets it back.
        let o = orphans(&root);
        assert_eq!(o.len(), 1);
        assert!(o[0].0.ends_with("dev/bus/usb/001/005"));
        std::os::unix::fs::symlink(root.join("sys/bus/usb/drivers/xpad"), intf.join("driver"))
            .unwrap();
        fs::write(intf.parent().unwrap().join("idProduct"), "028e\n").unwrap();
        assert!(gip_target(&root, &intf).is_none(), "Xbox 360: not GIP");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn capability_bitmaps_both_ways() {
        let codes = [0u16, 1, 3, 0x15, 0x130, 0x2c7];
        let text = bitmap(&codes);
        assert_eq!(bits(&text), codes);
        assert_eq!(
            bitmap(&[0, 1, 3, 0x15]),
            "20000b",
            "as the kernel prints it"
        );
        assert_eq!(bits("20000b"), vec![0, 1, 3, 0x15]);
        assert!(bits("").is_empty());
        assert!(has_key(&bitmap(&[0x130]), BTN_SOUTH));
    }

    #[test]
    fn virtual_copies_and_hidden_nodes() {
        let root = scratch("virtual");
        demo_tree(&root).unwrap();
        // Steam Input's virtual pad: not a second card.
        let mut t = Tree::new(&root);
        t.input(
            "sys/devices/virtual/input",
            40,
            "Microsoft X-Box 360 pad 0",
            ["0003", "045e", "028e", "0001"],
            "",
            GAMEPAD,
        )
        .unwrap();
        // The DualSense's node cannot be opened: the RGB effects cannot
        // reach its light bar.
        fs::remove_file(root.join("dev/hidraw5")).unwrap();
        let found = scan(&root);
        assert_eq!(found.len(), 3);
        assert!(found[1].hidraw_denied);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn xbox_over_bluetooth_has_a_battery_and_no_light() {
        let root = scratch("bt");
        let mut t = Tree::new(&root);
        let hid = "sys/devices/pci0000:00/0000:00:14.0/usb1/1-10/1-10:1.0/bluetooth/hci0/hci0:256/0005:045E:0B13.0009";
        t.link(&format!("{hid}/driver"), "sys/bus/hid/drivers/microsoft")
            .unwrap();
        t.input(
            hid,
            30,
            "Xbox Wireless Controller",
            ["0005", "045e", "0b13", "0509"],
            "44:16:22:aa:bb:cc",
            GAMEPAD,
        )
        .unwrap();
        t.battery(
            hid,
            "hid-44:16:22:aa:bb:cc-battery-4",
            &[("capacity", "55"), ("status", "Discharging")],
        )
        .unwrap();
        let found = scan(&root);
        assert_eq!(found.len(), 1);
        let c = &found[0];
        assert_eq!((c.family, c.link), (Family::Xbox, Link::Bluetooth));
        assert_eq!(c.title(), "Manette Xbox");
        assert!(c.leds.is_empty() && !c.light_bar);
        assert_eq!(c.battery.unwrap().percent, Some(55));
        assert_eq!(c.firmware, None, "no version from hid-microsoft");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lights_are_written_into_the_tree() {
        let root = scratch("write");
        full_tree(&root);
        let mut w = Writer::new(&root);
        w.set("gip0.0:white:status", 35).unwrap();
        assert_eq!(scan(&root)[3].button().unwrap().value, 35);
        assert!(w.set("../../etc/passwd", 1).is_err());
        assert!(w.set("missing:led", 1).is_err(), "no logind outside /");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn capability_bitmaps() {
        assert!(has_key(GAMEPAD, BTN_SOUTH));
        assert!(!has_key(TOUCHPAD, BTN_SOUTH));
        assert!(!has_key("0", BTN_SOUTH));
        assert!(!has_key("", BTN_SOUTH));
        // A keyboard (no gamepad button).
        assert!(!has_key(
            "1000000000007 ff9f207ac14057ff febeffdfffefffff fffffffffffffffe",
            BTN_SOUTH
        ));
    }

    #[test]
    fn led_names() {
        let role = |name: &str, max: u32, driver: &str| match classify(name, max, driver) {
            Kind::Led(r) => Some(r),
            _ => None,
        };
        assert_eq!(
            role("gip0.0:white:status", 50, "xone-gip-gamepad"),
            Some(LedRole::Button)
        );
        assert_eq!(
            role("input31:white:power", 100, "xbox-gip"),
            Some(LedRole::Button)
        );
        assert_eq!(role("input31:white:power", 100, "hid-generic"), None);
        assert_eq!(
            role("0005:057E:2009.0001:blue:player-5", 15, "nintendo"),
            Some(LedRole::Button)
        );
        assert_eq!(
            role("0005:057E:2009.0001:green:player-2", 1, "nintendo"),
            Some(LedRole::Player(2))
        );
        assert_eq!(
            role("input9:green:player-4", 1, "nintendo"),
            Some(LedRole::Player(4))
        );
        assert_eq!(role("input23:white:player-1", 1, "playstation"), None);
        assert_eq!(role("xpad0", 0, "xpad"), None);
        assert_eq!(role("input3::capslock", 1, "hid-generic"), None);
        assert!(matches!(
            classify("input23:rgb:indicator", 255, "playstation"),
            Kind::LightBar
        ));
        assert!(matches!(
            classify("input5:global", 1, "playstation"),
            Kind::LightBar
        ));
    }
}
