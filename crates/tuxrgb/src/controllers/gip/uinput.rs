//! The virtual gamepad TuxRGB shows the system while it drives a wired
//! Xbox controller: a copy of the one xpad made (same name, identifiers,
//! buttons, axes and rumble), so games, Steam and SDL see the same
//! controller. Rumble requests from games come back here (uinput force
//! feedback) and are mixed like the kernel's "memless" layer does for xpad.
//!
//! Structure sizes and ioctl numbers are those of linux/uinput.h on 64-bit
//! Linux, checked by the tests below.

use super::Event;
use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_SET_FFBIT: libc::c_ulong = 0x4004_556b;
const UI_SET_PHYS: libc::c_ulong = 0x4008_556c;
const UI_BEGIN_FF_UPLOAD: libc::c_ulong = 0xc068_55c8;
const UI_END_FF_UPLOAD: libc::c_ulong = 0x4068_55c9;
const UI_BEGIN_FF_ERASE: libc::c_ulong = 0xc00c_55ca;
const UI_END_FF_ERASE: libc::c_ulong = 0x400c_55cb;
const EV_UINPUT: u16 = 0x0101;
const UI_FF_UPLOAD: u16 = 1;
const UI_FF_ERASE: u16 = 2;
const FF_RUMBLE: u16 = 0x50;
const FF_PERIODIC: u16 = 0x51;
const FF_GAIN: u16 = 0x60;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

/// `struct uinput_setup`.
#[repr(C)]
struct Setup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

/// `struct input_absinfo`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

/// `struct uinput_abs_setup`.
#[repr(C)]
struct AbsSetup {
    code: u16,
    absinfo: AbsInfo,
}

/// `struct input_event`.
#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    sec: i64,
    usec: i64,
    kind: u16,
    code: u16,
    value: i32,
}

/// `struct ff_effect`: what TuxRGB reads of it.
#[repr(C)]
#[derive(Clone, Copy)]
struct FfEffect {
    kind: u16,
    id: i16,
    direction: u16,
    trigger_button: u16,
    trigger_interval: u16,
    replay_length: u16,
    replay_delay: u16,
    /// The union: rumble (strong, weak), periodic (waveform, period,
    /// magnitude…).
    u: [u64; 4],
}

/// `struct uinput_ff_upload`.
#[repr(C)]
struct FfUpload {
    request_id: u32,
    retval: i32,
    effect: FfEffect,
    old: FfEffect,
}

/// `struct uinput_ff_erase`.
#[repr(C)]
struct FfErase {
    request_id: u32,
    retval: i32,
    effect_id: u32,
}

/// Name and identifiers of the gamepad xpad made (sysfs `name`, `phys`,
/// `id/*`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub phys: String,
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

/// Capabilities of that gamepad (sysfs `capabilities/*`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub ev: Vec<u16>,
    pub keys: Vec<u16>,
    pub abs: Vec<u16>,
    pub ff: Vec<u16>,
}

/// Axis ranges of xpad's Xbox One gamepads (`xpad_set_up_abs`).
fn absinfo(code: u16) -> AbsInfo {
    use super::*;
    let (minimum, maximum, fuzz, flat) = match code {
        ABS_X | ABS_Y | ABS_RX | ABS_RY => (-32768, 32767, 16, 128),
        ABS_Z | ABS_RZ => (0, 1023, 0, 0),
        ABS_HAT0X | ABS_HAT0Y => (-1, 1, 0, 0),
        ABS_PROFILE => (0, 4, 0, 0),
        _ => (0, 0, 0, 0),
    };
    AbsInfo {
        minimum,
        maximum,
        fuzz,
        flat,
        ..AbsInfo::default()
    }
}

fn check(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// Opens /dev/uinput (tells whether TuxRGB may make a virtual gamepad).
pub fn open(path: &Path) -> io::Result<OwnedFd> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: valid path; the descriptor is owned at once.
    let fd = check(unsafe {
        libc::open(
            c.as_ptr(),
            libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    })?;
    // SAFETY: just opened, owned by nothing else.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The virtual gamepad.
pub struct Pad {
    fd: OwnedFd,
}

impl Pad {
    /// Makes the copy of xpad's gamepad on an opened /dev/uinput.
    pub fn create(fd: OwnedFd, id: &Identity, caps: &Caps) -> io::Result<Self> {
        let raw = fd.as_raw_fd();
        let set = |req: libc::c_ulong, bit: u16| -> io::Result<()> {
            // SAFETY: plain integer argument.
            check(unsafe { libc::ioctl(raw, req, libc::c_int::from(bit)) }).map(|_| ())
        };
        for &ev in &caps.ev {
            // EV_SYN is always there; rumble only with its effects.
            if ev == super::EV_SYN || ev == super::EV_FF && caps.ff.is_empty() {
                continue;
            }
            set(UI_SET_EVBIT, ev)?;
        }
        for &k in &caps.keys {
            set(UI_SET_KEYBIT, k)?;
        }
        for &a in &caps.abs {
            set(UI_SET_ABSBIT, a)?;
            let mut s = AbsSetup {
                code: a,
                absinfo: absinfo(a),
            };
            // SAFETY: `s` is a valid `uinput_abs_setup`.
            check(unsafe { libc::ioctl(raw, UI_ABS_SETUP, &raw mut s) })?;
        }
        for &f in &caps.ff {
            set(UI_SET_FFBIT, f)?;
        }
        if let Ok(phys) = std::ffi::CString::new(id.phys.as_str())
            && !id.phys.is_empty()
        {
            // SAFETY: valid NUL-terminated string.
            check(unsafe { libc::ioctl(raw, UI_SET_PHYS, phys.as_ptr()) })?;
        }
        let mut setup = Setup {
            id: InputId {
                bustype: id.bustype,
                vendor: id.vendor,
                product: id.product,
                version: id.version,
            },
            name: [0; 80],
            ff_effects_max: if caps.ff.is_empty() { 0 } else { 16 },
        };
        let name = id.name.as_bytes();
        let n = name.len().min(79);
        setup.name[..n].copy_from_slice(&name[..n]);
        // SAFETY: `setup` is a valid `uinput_setup`.
        check(unsafe { libc::ioctl(raw, UI_DEV_SETUP, &raw mut setup) })?;
        // SAFETY: no argument.
        check(unsafe { libc::ioctl(raw, UI_DEV_CREATE) })?;
        Ok(Self { fd })
    }

    pub fn raw_fd(&self) -> libc::c_int {
        self.fd.as_raw_fd()
    }

    /// Sends events, then a report (`SYN_REPORT`).
    pub fn emit(&self, events: &[Event]) -> io::Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let mut all: Vec<InputEvent> = events
            .iter()
            .map(|e| InputEvent {
                sec: 0,
                usec: 0,
                kind: e.kind,
                code: e.code,
                value: e.value,
            })
            .collect();
        all.push(InputEvent {
            sec: 0,
            usec: 0,
            kind: 0,
            code: 0,
            value: 0,
        });
        let bytes = all.len() * std::mem::size_of::<InputEvent>();
        // SAFETY: `all` is `bytes` long.
        let n = unsafe { libc::write(self.raw_fd(), all.as_ptr().cast(), bytes) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Answers the rumble requests of programs using the pad and plays
    /// their effects.
    pub fn serve(&self, rumble: &mut Rumble) -> io::Result<()> {
        loop {
            let mut ev = InputEvent {
                sec: 0,
                usec: 0,
                kind: 0,
                code: 0,
                value: 0,
            };
            let size = std::mem::size_of::<InputEvent>();
            // SAFETY: `ev` is `size` bytes long.
            let n = unsafe { libc::read(self.raw_fd(), (&raw mut ev).cast(), size) };
            if n < 0 {
                let e = io::Error::last_os_error();
                return if e.raw_os_error() == Some(libc::EAGAIN) {
                    Ok(())
                } else {
                    Err(e)
                };
            }
            if usize::try_from(n).unwrap_or(0) != size {
                return Ok(());
            }
            match (ev.kind, ev.code) {
                (EV_UINPUT, UI_FF_UPLOAD) => self.upload(ev.value as u32, rumble)?,
                (EV_UINPUT, UI_FF_ERASE) => self.erase(ev.value as u32, rumble)?,
                (super::EV_FF, FF_GAIN) => rumble.gain = ev.value.clamp(0, 0xffff) as u16,
                (super::EV_FF, id) => rumble.play(id as i16, ev.value, Instant::now()),
                _ => {}
            }
        }
    }

    fn upload(&self, request_id: u32, rumble: &mut Rumble) -> io::Result<()> {
        // SAFETY: all-zero is a valid `uinput_ff_upload`.
        let mut up: FfUpload = unsafe { std::mem::zeroed() };
        up.request_id = request_id;
        // SAFETY: the kernel fills `up`.
        check(unsafe { libc::ioctl(self.raw_fd(), UI_BEGIN_FF_UPLOAD, &raw mut up) })?;
        up.retval = match Effect::from(&up.effect) {
            Some(e) => {
                rumble.effects.insert(up.effect.id, e);
                0
            }
            None => -libc::EINVAL,
        };
        // SAFETY: `up` is a valid `uinput_ff_upload`.
        check(unsafe { libc::ioctl(self.raw_fd(), UI_END_FF_UPLOAD, &raw mut up) })?;
        Ok(())
    }

    fn erase(&self, request_id: u32, rumble: &mut Rumble) -> io::Result<()> {
        let mut er = FfErase {
            request_id,
            retval: 0,
            effect_id: 0,
        };
        // SAFETY: the kernel fills `er`.
        check(unsafe { libc::ioctl(self.raw_fd(), UI_BEGIN_FF_ERASE, &raw mut er) })?;
        let id = er.effect_id as i16;
        rumble.effects.remove(&id);
        rumble.playing.remove(&id);
        er.retval = 0;
        // SAFETY: `er` is a valid `uinput_ff_erase`.
        check(unsafe { libc::ioctl(self.raw_fd(), UI_END_FF_ERASE, &raw mut er) })?;
        Ok(())
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        // SAFETY: no argument; the descriptor closes after.
        unsafe {
            libc::ioctl(self.raw_fd(), UI_DEV_DESTROY);
        }
    }
}

/// An effect uploaded by a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    strong: u16,
    weak: u16,
    length: Duration,
    delay: Duration,
}

impl Effect {
    /// Rumble effects as they are; periodic ones (some games) on both
    /// motors at their magnitude, as the kernel's memless layer does.
    fn from(e: &FfEffect) -> Option<Self> {
        let b = e.u[0].to_le_bytes();
        let (strong, weak) = match e.kind {
            FF_RUMBLE => (
                u16::from_le_bytes([b[0], b[1]]),
                u16::from_le_bytes([b[2], b[3]]),
            ),
            FF_PERIODIC => {
                let m = i16::from_le_bytes([b[4], b[5]]).unsigned_abs();
                let m = m.saturating_mul(2);
                (m, m)
            }
            _ => return None,
        };
        Some(Self {
            strong,
            weak,
            length: Duration::from_millis(u64::from(e.replay_length)),
            delay: Duration::from_millis(u64::from(e.replay_delay)),
        })
    }
}

/// Effects uploaded and playing, mixed into one rumble.
#[derive(Debug)]
pub struct Rumble {
    effects: HashMap<i16, Effect>,
    /// Effect → when it starts, and when it ends (`None`: until stopped).
    playing: HashMap<i16, (Instant, Option<Instant>)>,
    gain: u16,
}

impl Default for Rumble {
    fn default() -> Self {
        Self {
            effects: HashMap::new(),
            playing: HashMap::new(),
            gain: 0xffff,
        }
    }
}

impl Rumble {
    /// `value`: how many times to play the effect, 0 stops it.
    pub fn play(&mut self, id: i16, value: i32, now: Instant) {
        let Some(e) = self.effects.get(&id) else {
            return;
        };
        if value <= 0 {
            self.playing.remove(&id);
            return;
        }
        let start = now + e.delay;
        let end = (!e.length.is_zero())
            .then(|| start + e.length * u32::try_from(value).unwrap_or(1).min(100));
        self.playing.insert(id, (start, end));
    }

    /// Strength of the two motors at `now` (ended effects forgotten).
    pub fn level(&mut self, now: Instant) -> (u16, u16) {
        self.playing
            .retain(|_, (_, end)| end.is_none_or(|end| end > now));
        let (mut strong, mut weak) = (0u32, 0u32);
        for (id, (start, _)) in &self.playing {
            if *start <= now
                && let Some(e) = self.effects.get(id)
            {
                strong += u32::from(e.strong);
                weak += u32::from(e.weak);
            }
        }
        let gain = u32::from(self.gain);
        let scale = |v: u32| (v.min(0xffff) * gain / 0xffff) as u16;
        (scale(strong), scale(weak))
    }

    /// Next moment the level changes on its own (an effect starts or ends).
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        self.playing
            .values()
            .flat_map(|(start, end)| [Some(*start), *end])
            .flatten()
            .filter(|t| *t > now)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// Values printed by a C program built against linux/uinput.h.
    #[test]
    fn layouts_match_the_kernel_headers() {
        assert_eq!(size_of::<Setup>(), 92);
        assert_eq!(size_of::<AbsSetup>(), 28);
        assert_eq!(size_of::<AbsInfo>(), 24);
        assert_eq!(size_of::<InputEvent>(), 24);
        assert_eq!(size_of::<FfEffect>(), 48);
        assert_eq!(offset_of!(FfEffect, replay_length), 10);
        assert_eq!(offset_of!(FfEffect, u), 16);
        assert_eq!(size_of::<FfUpload>(), 104);
        assert_eq!(offset_of!(FfUpload, effect), 8);
        assert_eq!(offset_of!(FfUpload, old), 56);
        assert_eq!(size_of::<FfErase>(), 12);
        assert_eq!((UI_DEV_SETUP >> 16) & 0x3fff, 92);
        assert_eq!((UI_ABS_SETUP >> 16) & 0x3fff, 28);
        assert_eq!((UI_BEGIN_FF_UPLOAD >> 16) & 0x3fff, 104);
        assert_eq!((UI_BEGIN_FF_ERASE >> 16) & 0x3fff, 12);
    }

    fn effect(kind: u16, union0: [u8; 8], length: u16, delay: u16) -> FfEffect {
        FfEffect {
            kind,
            id: 0,
            direction: 0,
            trigger_button: 0,
            trigger_interval: 0,
            replay_length: length,
            replay_delay: delay,
            u: [u64::from_le_bytes(union0), 0, 0, 0],
        }
    }

    #[test]
    fn effects_are_mixed_timed_and_scaled() {
        let mut r = Rumble::default();
        let rumble = Effect::from(&effect(
            FF_RUMBLE,
            [0x00, 0x80, 0x00, 0x40, 0, 0, 0, 0],
            100,
            0,
        ));
        r.effects.insert(1, rumble.unwrap());
        // Periodic, magnitude -0x2000: both motors at 0x4000.
        let periodic = Effect::from(&effect(FF_PERIODIC, [0, 0, 0, 0, 0x00, 0xe0, 0, 0], 0, 50));
        r.effects.insert(2, periodic.unwrap());
        assert!(
            Effect::from(&effect(0x52, [0; 8], 0, 0)).is_none(),
            "constant: refused"
        );

        let t0 = Instant::now();
        assert_eq!(r.level(t0), (0, 0));
        r.play(1, 1, t0);
        r.play(2, 1, t0);
        assert_eq!(
            r.level(t0),
            (0x8000, 0x4000),
            "the periodic one waits 50 ms"
        );
        assert_eq!(r.next_change(t0), Some(t0 + Duration::from_millis(50)));
        let t1 = t0 + Duration::from_millis(60);
        assert_eq!(r.level(t1), (0xc000, 0x8000));
        // The rumble effect ends after 100 ms; the periodic one goes on.
        let t2 = t0 + Duration::from_millis(150);
        assert_eq!(r.level(t2), (0x4000, 0x4000));
        r.gain = 0x8000;
        assert_eq!(r.level(t2), (0x2000, 0x2000));
        r.play(2, 0, t2);
        assert_eq!(r.level(t2), (0, 0));
        assert_eq!(r.next_change(t2), None);
        // Unknown effect: nothing.
        r.play(9, 1, t2);
        assert_eq!(r.level(t2), (0, 0));
    }

    #[test]
    fn xpads_ranges() {
        assert_eq!(absinfo(super::super::ABS_X).minimum, -32768);
        assert_eq!(absinfo(super::super::ABS_X).flat, 128);
        assert_eq!(absinfo(super::super::ABS_RZ).maximum, 1023);
        assert_eq!(absinfo(super::super::ABS_HAT0Y).minimum, -1);
    }

    #[test]
    fn no_uinput_here_is_an_error_not_a_panic() {
        assert!(open(Path::new("/nonexistent/uinput")).is_err());
    }
}
