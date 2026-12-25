//! GIP, the protocol of Xbox One and Xbox Series controllers over USB:
//! what TuxRGB sends to drive a wired controller itself (start-up, Xbox
//! button light, rumble, acknowledgements) and how the controller's reports
//! become gamepad events.
//!
//! Ported from the kernel's `xpad` driver (drivers/input/joystick/xpad.c):
//! the same start-up packets, the same reading of the reports, so the
//! virtual pad TuxRGB creates behaves like the one xpad made. Only the light
//! differs: xpad always sets 20 (of 50) at start-up, TuxRGB the user's
//! value. Over Bluetooth the controller accepts no light command at all.

pub mod driver;
pub mod uinput;
pub mod usbfs;

pub const CMD_ACK: u8 = 0x01;
pub const CMD_ANNOUNCE: u8 = 0x02;
pub const CMD_POWER: u8 = 0x05;
pub const CMD_AUTHENTICATE: u8 = 0x06;
pub const CMD_VIRTUAL_KEY: u8 = 0x07;
pub const CMD_RUMBLE: u8 = 0x09;
pub const CMD_LED: u8 = 0x0a;
pub const CMD_FIRMWARE: u8 = 0x0c;
pub const CMD_INPUT: u8 = 0x20;
const OPT_ACK: u8 = 0x10;
const OPT_INTERNAL: u8 = 0x20;

/// Brightest Xbox button light.
pub const LED_MAX: u32 = 50;
/// The light xpad (and the controller on its own) sets at start-up.
pub const LED_DEFAULT: u32 = 20;

pub const MICROSOFT: u16 = 0x045e;
/// Wired Microsoft controllers TuxRGB can drive (USB product ids, the same
/// as xpad's table): Xbox One (2), Elite, One S, Elite Series 2, Adaptive
/// Controller, Series X|S.
pub const PRODUCTS: [u16; 7] = [0x02d1, 0x02dd, 0x02e3, 0x02ea, 0x0b00, 0x0b0a, 0x0b12];

// Event types and codes (linux/input-event-codes.h).
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;
pub const EV_FF: u16 = 0x15;
pub const BTN_A: u16 = 0x130;
pub const BTN_B: u16 = 0x131;
pub const BTN_X: u16 = 0x133;
pub const BTN_Y: u16 = 0x134;
pub const BTN_TL: u16 = 0x136;
pub const BTN_TR: u16 = 0x137;
pub const BTN_SELECT: u16 = 0x13a;
pub const BTN_START: u16 = 0x13b;
pub const BTN_MODE: u16 = 0x13c;
pub const BTN_THUMBL: u16 = 0x13d;
pub const BTN_THUMBR: u16 = 0x13e;
pub const KEY_RECORD: u16 = 0xa7;
pub const BTN_GRIPL: u16 = 0x224;
pub const BTN_GRIPR: u16 = 0x225;
pub const BTN_GRIPL2: u16 = 0x226;
pub const BTN_GRIPR2: u16 = 0x227;
pub const BTN_TRIGGER_HAPPY5: u16 = 0x2c4;
pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_Z: u16 = 0x02;
pub const ABS_RX: u16 = 0x03;
pub const ABS_RY: u16 = 0x04;
pub const ABS_RZ: u16 = 0x05;
pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT0Y: u16 = 0x11;
pub const ABS_PROFILE: u16 = 0x21;

/// Paddle reports of the Elite controllers (xpad's `PKT_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paddles {
    None,
    /// Original Elite.
    Elite1,
    /// Elite Series 2, firmware 4.x.
    Elite2Old,
    /// Elite Series 2, firmware 5.0 – 5.10.
    Elite2Early,
    /// Elite Series 2, firmware 5.11 and later: paddles in their own report.
    Elite2Split,
}

/// How a model's reports are read and started (xpad's mapping flags and
/// start-up packets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub product: u16,
    /// Share button: its byte, counted from the end of the report.
    pub share: Option<usize>,
    pub paddles: Paddles,
    /// Profile button of the Adaptive Controller (an axis, 0–3).
    pub profile: bool,
}

/// The model of a wired Microsoft controller, from its USB ids and its
/// `bcdDevice` (the firmware decides how the Elite Series 2 reports its
/// paddles).
pub fn model(vendor: u16, product: u16, bcd_device: u16) -> Option<Model> {
    if vendor != MICROSOFT || !PRODUCTS.contains(&product) {
        return None;
    }
    Some(Model {
        product,
        share: (product == 0x0b12).then_some(26),
        paddles: match product {
            0x02e3 => Paddles::Elite1,
            0x0b00 if bcd_device < 0x0500 => Paddles::Elite2Old,
            0x0b00 if bcd_device < 0x050b => Paddles::Elite2Early,
            0x0b00 => Paddles::Elite2Split,
            _ => Paddles::None,
        },
        profile: product == 0x0b0a,
    })
}

/// Sequence numbers of the packets sent (xpad's `odata_serial`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Seq(u8);

impl Seq {
    pub fn starting_at(n: u8) -> Self {
        Self(n)
    }

    pub fn next(&mut self) -> u8 {
        let n = self.0;
        self.0 = self.0.wrapping_add(1);
        n
    }
}

/// Start-up packets, in xpad's order, with the Xbox button light at `led`
/// instead of xpad's 20: power on, the Bluetooth-mode reset of the One S
/// and Elite Series 2, the paddle reports of the Elite Series 2, the light,
/// "authentication done".
pub fn startup(model: &Model, led: u32, seq: &mut Seq) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = vec![vec![CMD_POWER, OPT_INTERNAL, 0, 1, 0x00]];
    if matches!(model.product, 0x02ea | 0x0b00) {
        out.push(vec![CMD_POWER, OPT_INTERNAL, 0, 0x0f, 0x06]);
    }
    if model.product == 0x0b00 {
        out.push(vec![0x4d, 0x10, 0x01, 0x02, 0x07, 0x00]);
    }
    out.push(light(led, 0).to_vec());
    out.push(vec![CMD_AUTHENTICATE, OPT_INTERNAL, 0, 2, 0x01, 0x00]);
    for p in &mut out {
        p[2] = seq.next();
    }
    out
}

/// The Xbox button light at `value` (0–50; 0 switches it off).
pub fn light(value: u32, seq: u8) -> [u8; 7] {
    let v = value.min(LED_MAX) as u8;
    [CMD_LED, OPT_INTERNAL, seq, 3, 0x00, u8::from(v > 0), v]
}

/// Rumble of the two motors (xpad: no trigger rumble, one long pulse).
pub fn rumble(strong: u16, weak: u16, seq: u8) -> [u8; 13] {
    [
        CMD_RUMBLE,
        0x00,
        seq,
        9,
        0x00,
        0x0f,
        0x00,
        0x00,
        (strong / 512) as u8,
        (weak / 512) as u8,
        0xff,
        0x00,
        0xff,
    ]
}

/// Acknowledges an Xbox button report (the One S repeats it forever
/// otherwise and stops reporting the button).
pub fn ack_virtual_key(seq: u8) -> [u8; 13] {
    [
        CMD_ACK,
        OPT_INTERNAL,
        seq,
        9,
        0x00,
        CMD_VIRTUAL_KEY,
        OPT_INTERNAL,
        0x02,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
    ]
}

/// One input event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// What a report asks of TuxRGB.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub events: Vec<Event>,
    /// To send back at once.
    pub ack: Option<[u8; 13]>,
    /// The controller (re)started: send the start-up packets again.
    pub announce: bool,
}

/// Codes of the four paddles on this kernel: `BTN_GRIP*` (6.13 and later)
/// or `BTN_TRIGGER_HAPPY5–8` (before), in the order upper right, lower
/// right, upper left, lower left. From the keys of xpad's own device.
pub fn paddle_codes(keys: &[u16]) -> Option<[u16; 4]> {
    if keys.contains(&BTN_GRIPR) {
        Some([BTN_GRIPR, BTN_GRIPR2, BTN_GRIPL, BTN_GRIPL2])
    } else if keys.contains(&BTN_TRIGGER_HAPPY5) {
        Some([
            BTN_TRIGGER_HAPPY5,
            BTN_TRIGGER_HAPPY5 + 1,
            BTN_TRIGGER_HAPPY5 + 2,
            BTN_TRIGGER_HAPPY5 + 3,
        ])
    } else {
        None
    }
}

fn key(events: &mut Vec<Event>, code: u16, on: bool) {
    events.push(Event {
        kind: EV_KEY,
        code,
        value: i32::from(on),
    });
}

fn abs(events: &mut Vec<Event>, code: u16, value: i32) {
    events.push(Event {
        kind: EV_ABS,
        code,
        value,
    });
}

fn le_i16(d: &[u8], at: usize) -> i32 {
    i32::from(i16::from_le_bytes([d[at], d[at + 1]]))
}

fn le_u16(d: &[u8], at: usize) -> i32 {
    i32::from(u16::from_le_bytes([d[at], d[at + 1]]))
}

/// Paddles from a byte of bits (upper right, lower right, upper left,
/// lower left at bits 0–3, or the original Elite's order).
fn paddles(events: &mut Vec<Event>, codes: Option<[u16; 4]>, bits: [bool; 4]) {
    if let Some(codes) = codes {
        for (code, on) in codes.into_iter().zip(bits) {
            key(events, code, on);
        }
    }
}

/// Reads a report the way xpad's `xpadone_process_packet` does.
pub fn parse(model: &Model, data: &[u8], paddle_codes: Option<[u16; 4]>) -> Report {
    let mut r = Report::default();
    let len = data.len();
    if len < 4 {
        return r;
    }
    match data[0] {
        CMD_VIRTUAL_KEY if len >= 5 => {
            if data[1] == (OPT_ACK | OPT_INTERNAL) {
                r.ack = Some(ack_virtual_key(data[2]));
            }
            key(&mut r.events, BTN_MODE, data[4] & 0x03 != 0);
        }
        CMD_FIRMWARE if model.paddles == Paddles::Elite2Split && len >= 20 => {
            // Muted while a custom profile is active.
            let b = if data[19] != 0 { 0 } else { data[18] };
            paddles(
                &mut r.events,
                paddle_codes,
                [b & 1 != 0, b & 2 != 0, b & 4 != 0, b & 8 != 0],
            );
        }
        CMD_ANNOUNCE => r.announce = true,
        CMD_INPUT if len >= 18 => {
            let e = &mut r.events;
            key(e, BTN_START, data[4] & 0x04 != 0);
            key(e, BTN_SELECT, data[4] & 0x08 != 0);
            if let Some(offset) = model.share
                && len >= offset
            {
                key(e, KEY_RECORD, data[len - offset] & 1 != 0);
            }
            key(e, BTN_A, data[4] & 0x10 != 0);
            key(e, BTN_B, data[4] & 0x20 != 0);
            key(e, BTN_X, data[4] & 0x40 != 0);
            key(e, BTN_Y, data[4] & 0x80 != 0);
            let bit = |m: u8| i32::from(data[5] & m != 0);
            abs(e, ABS_HAT0X, bit(0x08) - bit(0x04));
            abs(e, ABS_HAT0Y, bit(0x02) - bit(0x01));
            key(e, BTN_TL, data[5] & 0x10 != 0);
            key(e, BTN_TR, data[5] & 0x20 != 0);
            key(e, BTN_THUMBL, data[5] & 0x40 != 0);
            key(e, BTN_THUMBR, data[5] & 0x80 != 0);
            // Y axes upside down, as xpad (`~value`).
            abs(e, ABS_X, le_i16(data, 10));
            abs(e, ABS_Y, !le_i16(data, 12));
            abs(e, ABS_RX, le_i16(data, 14));
            abs(e, ABS_RY, !le_i16(data, 16));
            abs(e, ABS_Z, le_u16(data, 6));
            abs(e, ABS_RZ, le_u16(data, 8));
            if model.profile && len > 34 {
                abs(e, ABS_PROFILE, i32::from(data[34]));
            }
            match model.paddles {
                // Muted when the buttons are remapped on the controller.
                Paddles::Elite1 if len > 32 => {
                    let b = if data[4..6] != data[18..20] {
                        0
                    } else {
                        data[32]
                    };
                    paddles(
                        e,
                        paddle_codes,
                        [b & 2 != 0, b & 8 != 0, b & 1 != 0, b & 4 != 0],
                    );
                }
                Paddles::Elite2Old if len > 19 => {
                    let b = if data[19] != 0 { 0 } else { data[18] };
                    paddles(
                        e,
                        paddle_codes,
                        [b & 1 != 0, b & 2 != 0, b & 4 != 0, b & 8 != 0],
                    );
                }
                Paddles::Elite2Early if len > 23 => {
                    let b = if data[23] != 0 { 0 } else { data[22] };
                    paddles(
                        e,
                        paddle_codes,
                        [b & 1 != 0, b & 2 != 0, b & 4 != 0, b & 8 != 0],
                    );
                }
                _ => {}
            }
        }
        _ => {}
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series() -> Model {
        model(MICROSOFT, 0x0b12, 0x0517).unwrap()
    }

    fn value(r: &Report, kind: u16, code: u16) -> Option<i32> {
        r.events
            .iter()
            .rev()
            .find(|e| e.kind == kind && e.code == code)
            .map(|e| e.value)
    }

    #[test]
    fn models_follow_xpad() {
        assert!(
            model(MICROSOFT, 0x028e, 0x0114).is_none(),
            "Xbox 360: not GIP"
        );
        assert!(model(0x0e6f, 0x02a4, 0x0100).is_none(), "PDP: not ours");
        assert_eq!(series().share, Some(26));
        assert_eq!(
            model(MICROSOFT, 0x02e3, 0).unwrap().paddles,
            Paddles::Elite1
        );
        assert_eq!(
            model(MICROSOFT, 0x0b00, 0x0410).unwrap().paddles,
            Paddles::Elite2Old
        );
        assert_eq!(
            model(MICROSOFT, 0x0b00, 0x0509).unwrap().paddles,
            Paddles::Elite2Early
        );
        assert_eq!(
            model(MICROSOFT, 0x0b00, 0x050b).unwrap().paddles,
            Paddles::Elite2Split
        );
        assert!(model(MICROSOFT, 0x0b0a, 0).unwrap().profile);
    }

    #[test]
    fn startup_is_xpads_with_our_light() {
        let mut seq = Seq::starting_at(7);
        let p = startup(&series(), 35, &mut seq);
        assert_eq!(
            p,
            vec![
                vec![0x05, 0x20, 7, 1, 0x00],
                vec![0x0a, 0x20, 8, 3, 0x00, 0x01, 35],
                vec![0x06, 0x20, 9, 2, 0x01, 0x00],
            ]
        );
        // Elite Series 2: Bluetooth-mode reset and paddle reports too.
        let mut seq = Seq::default();
        let p = startup(&model(MICROSOFT, 0x0b00, 0x0517).unwrap(), 0, &mut seq);
        assert_eq!(p.len(), 5);
        assert_eq!(p[1], vec![0x05, 0x20, 1, 0x0f, 0x06]);
        assert_eq!(p[2], vec![0x4d, 0x10, 2, 0x02, 0x07, 0x00]);
        assert_eq!(
            p[3],
            vec![0x0a, 0x20, 3, 3, 0x00, 0x00, 0x00],
            "0: light off"
        );
    }

    #[test]
    fn light_rumble_and_ack_packets() {
        // xpad's start-up light: 20.
        assert_eq!(light(LED_DEFAULT, 0), [0x0a, 0x20, 0, 3, 0, 1, 0x14]);
        assert_eq!(light(500, 1)[6], 50, "clamped");
        assert_eq!(
            rumble(0xffff, 0x8000, 3),
            [0x09, 0, 3, 9, 0, 0x0f, 0, 0, 127, 64, 0xff, 0, 0xff]
        );
        assert_eq!(ack_virtual_key(0x42)[2], 0x42);
        let mut s = Seq::starting_at(255);
        assert_eq!((s.next(), s.next()), (255, 0));
    }

    #[test]
    fn input_reports_become_xpads_events() {
        let mut d = [0u8; 64];
        d[0] = CMD_INPUT;
        d[4] = 0x10 | 0x04; // A, menu
        d[5] = 0x08 | 0x01 | 0x20; // right, up, RB
        d[6..8].copy_from_slice(&1023u16.to_le_bytes());
        d[10..12].copy_from_slice(&(-32768i16).to_le_bytes());
        d[12..14].copy_from_slice(&1000i16.to_le_bytes());
        d[16..18].copy_from_slice(&(-1i16).to_le_bytes());
        // Series X|S: Share at len - 26.
        d[64 - 26] = 1;
        let r = parse(&series(), &d, None);
        assert_eq!(value(&r, EV_KEY, BTN_A), Some(1));
        assert_eq!(value(&r, EV_KEY, BTN_B), Some(0));
        assert_eq!(value(&r, EV_KEY, BTN_START), Some(1));
        assert_eq!(value(&r, EV_KEY, BTN_TR), Some(1));
        assert_eq!(value(&r, EV_KEY, KEY_RECORD), Some(1));
        assert_eq!(value(&r, EV_ABS, ABS_HAT0X), Some(1));
        assert_eq!(value(&r, EV_ABS, ABS_HAT0Y), Some(-1));
        assert_eq!(value(&r, EV_ABS, ABS_Z), Some(1023));
        assert_eq!(value(&r, EV_ABS, ABS_X), Some(-32768));
        assert_eq!(value(&r, EV_ABS, ABS_Y), Some(-1001), "~1000");
        assert_eq!(value(&r, EV_ABS, ABS_RY), Some(0), "~(-1)");
        assert!(r.ack.is_none() && !r.announce);
        // Too short: nothing.
        assert!(parse(&series(), &d[..10], None).events.is_empty());
    }

    #[test]
    fn the_xbox_button_is_acked_when_asked() {
        let r = parse(
            &series(),
            &[CMD_VIRTUAL_KEY, 0x30, 0x11, 2, 0x01, 0x5b],
            None,
        );
        assert_eq!(value(&r, EV_KEY, BTN_MODE), Some(1));
        assert_eq!(r.ack, Some(ack_virtual_key(0x11)));
        let r = parse(
            &series(),
            &[CMD_VIRTUAL_KEY, 0x20, 0x12, 2, 0x00, 0x5b],
            None,
        );
        assert_eq!(value(&r, EV_KEY, BTN_MODE), Some(0));
        assert!(r.ack.is_none());
        assert!(parse(&series(), &[CMD_ANNOUNCE, 0x20, 0, 0x1c, 0, 0], None).announce);
    }

    #[test]
    fn elite_paddles_use_the_kernels_codes() {
        let codes = paddle_codes(&[BTN_A, BTN_GRIPR, BTN_GRIPR2, BTN_GRIPL, BTN_GRIPL2]);
        assert_eq!(codes, Some([BTN_GRIPR, BTN_GRIPR2, BTN_GRIPL, BTN_GRIPL2]));
        let old = paddle_codes(&[BTN_TRIGGER_HAPPY5, BTN_TRIGGER_HAPPY5 + 1]);
        assert_eq!(old.unwrap()[3], 0x2c7);
        assert_eq!(paddle_codes(&[BTN_A]), None);

        // Elite Series 2 (firmware 5.11+): paddles in the firmware report.
        let elite = model(MICROSOFT, 0x0b00, 0x0517).unwrap();
        let mut d = [0u8; 20];
        d[0] = CMD_FIRMWARE;
        d[18] = 0b0101; // upper right, upper left
        let r = parse(&elite, &d, codes);
        assert_eq!(value(&r, EV_KEY, BTN_GRIPR), Some(1));
        assert_eq!(value(&r, EV_KEY, BTN_GRIPR2), Some(0));
        assert_eq!(value(&r, EV_KEY, BTN_GRIPL), Some(1));
        // A custom profile mutes them.
        d[19] = 1;
        assert_eq!(value(&parse(&elite, &d, codes), EV_KEY, BTN_GRIPR), Some(0));
        // Original Elite: its own bit order.
        let elite1 = model(MICROSOFT, 0x02e3, 0).unwrap();
        let mut d = [0u8; 64];
        d[0] = CMD_INPUT;
        d[32] = 0b0001; // upper left
        let r = parse(&elite1, &d, codes);
        assert_eq!(value(&r, EV_KEY, BTN_GRIPL), Some(1));
        assert_eq!(value(&r, EV_KEY, BTN_GRIPR), Some(0));
    }
}
