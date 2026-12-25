//! Someone who clicks, drags, scrolls and types anything, anywhere, very
//! fast, while devices, fans, displays and controllers come and go: whatever
//! happens, TuxRGB must not crash (4.7.1).
//!
//! The real pages are built, laid out and given real events, without a
//! window; what they answer goes through the application as usual. The tasks
//! it returns (dialogs, administrator commands, downloads) are dropped.
//!
//! `cargo test` runs a short walk. A long one, on another path each time:
//! `TUXRGB_MONKEY_STEPS=200000 TUXRGB_MONKEY_SEED=7 cargo test -p tuxrgb
//! monkey -- --nocapture`.

use crate::app::{App, DeviceTab, Message, Page, SettingsSection, SettingsView};
use crate::config::UiStyle;
use crate::services::{PreviewFrame, ServiceEvent};
use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::{Event, Point, Size, keyboard, mouse, touch, window};
use iced_runtime::user_interface::{Cache, UserInterface};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tuxrgb_core::device::{DeviceInfo, demo_devices};
use tuxrgb_core::effects::ParamKind;
use tuxrgb_core::engine::{DeviceFrame, Frame};
use tuxrgb_core::{EffectKind, ParamValue, PartLighting, Rgb};
use tuxrgb_openrgb::{BridgeEvent, BridgeStatus};

/// xorshift64*: the same seed walks the same path.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n.max(1)
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    /// `0..=1`.
    fn unit(&mut self) -> f32 {
        self.below(10_001) as f32 / 10_000.0
    }

    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }

    /// A number: usual, at the edges, or nonsense.
    fn number(&mut self) -> f32 {
        match self.below(12) {
            0 => 0.0,
            1 => -1.0,
            2 => 1e9,
            3 => f32::NAN,
            4 => f32::INFINITY,
            5 => f32::NEG_INFINITY,
            6 => 1e-30,
            _ => self.unit() * 3.0,
        }
    }

    fn color(&mut self) -> Rgb {
        let v = self.next();
        Rgb::new(v as u8, (v >> 8) as u8, (v >> 16) as u8)
    }

    /// What people (and programs) put in text fields.
    fn text(&mut self) -> String {
        const TEXTS: &[&str] = &[
            "",
            " ",
            "é",
            "fé",
            "#fé",
            "abcéd",
            "#12ab",
            "12",
            "0",
            "-1",
            "7,5",
            "1e9",
            "999999999999999999999999",
            "NaN",
            "日本語",
            "🎮🎮🎮",
            "👩‍👩‍👧‍👦",
            "İstanbul",
            "ß",
            "ﬃ",
            "\u{202e}abc",
            "\u{0}",
            "a\nb\r\nc\td",
            "e\u{301}\u{301}\u{301}",
            "%",
            "%é",
            "{}",
            "{0}",
            "192.168.1.300",
            "192.168.1.20",
            "::1",
            "[::1]:80",
            "http://wled.local/",
            "é.local",
            "../../etc/passwd",
            "~/image.png",
            "\\\\?\\C:\\",
            "rouge qui respire",
            "vague bleue lente",
            "arc-en-ciel rapide vers la gauche",
            "feu 🔥 avec des étoiles",
            "ROUGE",
            "ÉCLAIR violet",
        ];
        match self.below(8) {
            0 => "é".repeat(self.below(3000)),
            1 => {
                let n = self.below(9);
                (0..n)
                    .map(|_| *self.pick(&['a', 'F', '0', '9', 'é', '#', '€', '-', ' ', '.', '𝄞']))
                    .collect()
            }
            _ => (*self.pick(TEXTS)).to_owned(),
        }
    }
}

/// Devices as they come and go: some of the demo ones, some of them changed
/// (zones resized, emptied or gone, odd names and maps).
fn devices(rng: &mut Rng) -> Vec<DeviceInfo> {
    let mut list = demo_devices();
    list.retain(|_| !rng.one_in(3));
    if rng.one_in(6) {
        list.clear();
    }
    for d in &mut list {
        d.is_virtual = rng.one_in(4);
        d.controllable = !rng.one_in(6);
        d.single_color = rng.one_in(8);
        if rng.one_in(6) {
            d.name = rng.text();
        }
        if rng.one_in(8) {
            d.zones.clear();
        }
        for z in &mut d.zones {
            match rng.below(10) {
                0 => z.led_count = 0,
                1 => z.led_count = 1,
                2 => z.led_count = rng.below(400),
                3 => (z.leds_min, z.leds_max) = (0, rng.below(500)),
                4 => z.matrix = Some((rng.below(30), rng.below(30))),
                5 => z.segments = (0..rng.below(5)).map(|_| rng.below(60)).collect(),
                6 => z.matrix_map = None,
                7 => z.name = rng.text(),
                _ => {}
            }
        }
        if rng.one_in(8) {
            d.zones.pop();
        }
        // (OpenRGB itself may count otherwise than its zones.)
        d.led_count = if rng.one_in(10) {
            rng.below(300)
        } else {
            d.zones.iter().map(|z| z.led_count).sum()
        };
    }
    // The same model twice.
    if rng.one_in(5)
        && let Some(d) = list.first().cloned()
    {
        list.push(d);
    }
    list
}

/// Colours for these devices, or for those of a moment ago.
fn frame(rng: &mut Rng, devices: &[DeviceInfo], seq: u64) -> Frame {
    let mut frame = Frame {
        seq,
        level: if rng.one_in(9) {
            rng.number()
        } else {
            rng.unit()
        },
        ..Frame::default()
    };
    for d in devices {
        let n = if rng.one_in(6) {
            rng.below(300)
        } else {
            d.led_count
        };
        let c = rng.color();
        frame.devices.push(DeviceFrame {
            id: d.id,
            colors: vec![c; n],
        });
    }
    if rng.one_in(8) {
        frame.devices.pop();
    }
    frame
}

fn fans(rng: &mut Rng) -> crate::fans::FansState {
    use crate::fans::{Access, FanInfo, FanKind, FanStatus, FansState, TempInfo};
    FansState {
        access: rng
            .pick(&[
                Access::Ready,
                Access::Ready,
                Access::Starting,
                Access::ServiceMissing,
                Access::ServiceOutdated("4.6.0".into()),
                Access::NeedsAdmin,
                Access::NeedsPawnIo,
            ])
            .clone(),
        fans: (0..rng.below(7))
            .map(|i| FanInfo {
                id: format!("it8689/pwm{}", i + 1),
                chip: "it8689".into(),
                index: i as u8 + 1,
                kind: *rng.pick(&[FanKind::Motherboard, FanKind::Gpu, FanKind::Other]),
                label: rng.one_in(3).then(|| rng.text()),
                rpm: (!rng.one_in(4)).then(|| rng.next() as u32 >> rng.below(32)),
                duty: (!rng.one_in(4)).then(|| rng.number() * 40.0),
                controllable: !rng.one_in(5),
                status: *rng.pick(&[
                    FanStatus::Auto,
                    FanStatus::Driven,
                    FanStatus::Safety,
                    FanStatus::NoSensor,
                    FanStatus::Refused,
                ]),
            })
            .collect(),
        temps: (0..rng.below(4))
            .map(|i| TempInfo {
                id: format!("t{i}"),
                label: rng.text(),
                value: (!rng.one_in(4)).then(|| rng.number() * 40.0),
            })
            .collect(),
        safety: rng.one_in(8),
        demo: false,
    }
}

fn media(rng: &mut Rng) -> Option<crate::media::NowPlaying> {
    use crate::media::{CoverStatus, NowPlaying, Thumbnail};
    if rng.one_in(4) {
        return None;
    }
    let cover = match rng.below(6) {
        0 => CoverStatus::Loading,
        1 => CoverStatus::Missing,
        2 => CoverStatus::Online,
        3 => CoverStatus::Failed(rng.text()),
        _ => {
            let (w, h) = (1 + rng.below(40) as u32, 1 + rng.below(40) as u32);
            CoverStatus::Shown {
                thumbnail: Thumbnail {
                    width: w,
                    height: h,
                    rgba: Arc::new(vec![rng.next() as u8; (w * h * 4) as usize]),
                },
                palette: (0..rng.below(7)).map(|_| rng.color()).collect(),
            }
        }
    };
    Some(NowPlaying {
        player: rng.text(),
        title: rng.text(),
        artist: rng.text(),
        playing: rng.one_in(2),
        cover,
    })
}

/// Something that happens by itself: hardware, players, the system.
fn event(rng: &mut Rng, app: &App, seq: u64) -> Message {
    let e = match rng.below(22) {
        0..=2 => ServiceEvent::Bridge(BridgeEvent::Devices(devices(rng))),
        3 => ServiceEvent::Bridge(BridgeEvent::Status(
            rng.pick(&[
                BridgeStatus::Starting,
                BridgeStatus::NoServerBinary,
                BridgeStatus::Detecting { seconds: 3 },
                BridgeStatus::Connected {
                    devices: 5,
                    controllable: 4,
                    protocol: 6,
                    server: "OpenRGB".into(),
                },
                BridgeStatus::Reconnecting("é".into()),
                BridgeStatus::Error("…".into()),
                BridgeStatus::MissingLibrary("libOpenGL.so.0".into()),
                BridgeStatus::Stopped,
            ])
            .clone(),
        )),
        4 => ServiceEvent::Bridge(BridgeEvent::Game(rng.one_in(2))),
        5 => ServiceEvent::Bridge(BridgeEvent::SmbusBlocked(if rng.one_in(2) {
            vec![rng.text(), rng.text()]
        } else {
            Vec::new()
        })),
        6 => ServiceEvent::Fans(fans(rng)),
        7 => ServiceEvent::Media(media(rng)),
        8 => ServiceEvent::ScreensOff(rng.one_in(2)),
        9 => ServiceEvent::TrayAvailable(rng.one_in(2)),
        10 => ServiceEvent::Resumed,
        #[cfg(target_os = "linux")]
        11 => {
            let root = crate::paths::paths().config_dir.join("monkey-controllers");
            if !root.exists() {
                let _ = crate::controllers::sysfs::demo_tree(&root);
            }
            let mut list = crate::controllers::sysfs::scan(&root);
            list.retain(|_| !rng.one_in(3));
            for c in &mut list {
                if rng.one_in(3) {
                    c.usb_drive = Some(crate::controllers::UsbDrive::Driven);
                }
                if rng.one_in(5) {
                    c.name = rng.text();
                }
            }
            ServiceEvent::Controllers(list)
        }
        _ => {
            let devices = if rng.one_in(8) {
                demo_devices()
            } else {
                app.devices.clone()
            };
            ServiceEvent::Preview(PreviewFrame {
                frame: Arc::new(frame(rng, &devices, seq)),
                backdrop: None,
            })
        }
    };
    Message::Service(e)
}

/// A message the pages send, with values that fit or not: the device it is
/// about may have just gone, the number may come from an older state.
fn stray(rng: &mut Rng, app: &App) -> Message {
    let known: Vec<_> = app
        .devices
        .iter()
        .map(|d| d.key.clone())
        .chain(demo_devices().into_iter().map(|d| d.key))
        .collect();
    let key = rng.pick(&known).clone();
    let kind = *rng.pick(&EffectKind::ALL);
    let (zone, part) = if rng.one_in(9) {
        (usize::MAX, 0)
    } else {
        (rng.below(6), rng.below(9))
    };
    let param = |rng: &mut Rng, kind: EffectKind| {
        let params = kind.params();
        if params.is_empty() {
            return ("speed", ParamValue::Number(rng.number()));
        }
        let spec = rng.pick(params);
        let value = match (rng.below(8), spec.kind) {
            (0, _) => ParamValue::Number(rng.number()),
            (1, _) => ParamValue::Choice(rng.text()),
            (2, _) => ParamValue::Toggle(true),
            (_, ParamKind::Color) => ParamValue::Color(rng.color()),
            (_, ParamKind::Range { min, max, .. }) => {
                ParamValue::Number(min + (max - min) * rng.unit())
            }
            (_, ParamKind::Choice(c)) => ParamValue::Choice((*rng.pick(c)).to_owned()),
            (_, ParamKind::Toggle) => ParamValue::Toggle(rng.one_in(2)),
        };
        (spec.key, value)
    };
    match rng.below(58) {
        0 | 1 => Message::HexInput(rng.text()),
        2 => Message::NetHost(rng.text()),
        3 => Message::NetLeds(rng.text()),
        4 => Message::AiPrompt(rng.text()),
        5 => Message::FanRename(Some("it8689/pwm1".into())),
        6 => Message::FanRenameInput(rng.text()),
        7 => Message::ZoneSizeInput(key, zone, rng.text()),
        8 => Message::ZoneSizeStep(key, zone, *rng.pick(&[-1, 1, 10, i64::MAX, i64::MIN])),
        9 => Message::ApplyZoneSize(key, zone),
        10 | 11 => Message::SetZoneParts(key, zone, rng.below(20)),
        12 | 13 => Message::SetPartSize(key, zone, part, rng.below(400)),
        14 => Message::SetPartLighting(
            key,
            zone,
            part,
            rng.pick(&[
                PartLighting::Effect,
                PartLighting::Off,
                PartLighting::Color { color: Rgb::WHITE },
            ])
            .clone(),
        ),
        15 => Message::SetOwnEffect(key, zone, part, kind),
        16 => {
            let (k, v) = param(rng, kind);
            Message::SetOwnParam(key, zone, part, k, v)
        }
        17 | 18 => {
            let (k, v) = param(rng, kind);
            Message::SetParam(kind, k, v)
        }
        19 | 20 => Message::SelectEffect(kind),
        21 => Message::OpenOwnEditor(key, zone, part),
        22 => Message::OpenOwnPicker(key, zone, part, param(rng, kind).0),
        23 => Message::OpenPartPicker(key, zone, part),
        24 => Message::OpenPicker(kind, param(rng, kind).0),
        25 => Message::PickerChanged(rng.color()),
        26 | 27 => Message::OpenLedEditor((!rng.one_in(4)).then_some(key)),
        28 | 29 => Message::LedPaint((0..rng.below(9)).map(|_| rng.below(700)).collect()),
        30 => Message::LedPaintEnd,
        31 => Message::ClearLedPaint,
        32 => Message::SetSeparateChannels(key, rng.one_in(2)),
        33 => Message::ToggleHidden(key),
        34 => Message::ToggleDevice(key, rng.one_in(2)),
        35 => Message::SetHardwareMode(key, rng.one_in(2).then(|| "Breathing".into())),
        36 => Message::SetDeviceBrightness(key, rng.number()),
        37 => Message::SetBrightness(rng.number()),
        38 => Message::SetSaturation(rng.number()),
        39 => Message::ResizeSelected(rng.number()),
        40 => Message::SetRotation(rng.number() * 100.0),
        41 => Message::MirrorSelected,
        42 => Message::CanvasDragEnd,
        43 => Message::SetDeviceTab(*rng.pick(&[
            DeviceTab::Lighting,
            DeviceTab::Layout,
            DeviceTab::Headers,
        ])),
        44 => Message::ShowDevice(key),
        45 => Message::AiTry(rng.text()),
        46 => Message::AiSelect(rng.below(5) as u32),
        47 => Message::AiRename(rng.below(5) as u32, rng.text()),
        48 => Message::AiDelete(rng.below(5) as u32),
        49 => Message::AiUndoDelete,
        50 => {
            let prompt = rng.text();
            let result = crate::ai::generate(&prompt, rng.next()).map_err(|e| e.to_string());
            Message::AiGenerated {
                prompt,
                replace: rng.one_in(3).then(|| rng.below(5) as u32),
                result,
            }
        }
        51 => Message::SetOwnAi(key, zone, part, rng.below(5) as u32),
        52 => Message::ControllerButton("045e:0b12".into(), rng.number()),
        53 => Message::ControllerPlayer("057e:2009/98:b6:e9:12:34:56".into(), rng.next() as u8),
        54 => Message::FanPoint(
            "it8689/pwm1".into(),
            rng.below(12),
            (rng.next() as u8, rng.next() as u8),
        ),
        55 => Message::FanFixed("it8689/pwm1".into(), rng.next() as u8),
        56 => Message::SetFps(rng.next() as u32 >> rng.below(32)),
        _ => Message::ResetLayout,
    }
}

/// What would leave the test: the user's files, other programs, the end of
/// the application.
fn harmless(m: &Message) -> bool {
    !matches!(
        m,
        Message::OpenUrl(_)
            | Message::Quit
            | Message::ForceExit
            | Message::WizardReboot
            | Message::InstallUpdate
            | Message::ApplyUpdate
            | Message::SetAutostart(_)
            | Message::WizardAutostart(_)
            | Message::CheckUpdates
            | Message::AutoCheckUpdates
    )
}

/// A person at the keyboard and the mouse: the events of one gesture.
fn gesture(rng: &mut Rng, size: Size, at: &mut Point) -> Vec<Event> {
    let mut to = |rng: &mut Rng, far: bool| {
        *at = if far {
            Point::new(rng.unit() * size.width, rng.unit() * size.height)
        } else {
            Point::new(
                at.x + rng.unit() * 80.0 - 40.0,
                at.y + rng.unit() * 80.0 - 40.0,
            )
        };
        Event::Mouse(mouse::Event::CursorMoved { position: *at })
    };
    let press = |b| Event::Mouse(mouse::Event::ButtonPressed(b));
    let release = |b| Event::Mouse(mouse::Event::ButtonReleased(b));
    let left = mouse::Button::Left;
    match rng.below(12) {
        0..=4 => vec![to(rng, true), press(left), release(left)],
        5 | 6 => {
            // A drag, sometimes outside the window, sometimes never let go.
            let mut v = vec![to(rng, true), press(left)];
            for _ in 0..rng.below(8) {
                v.push(to(rng, false));
            }
            if rng.one_in(12) {
                v.push(Event::Mouse(mouse::Event::CursorLeft));
            }
            if !rng.one_in(10) {
                v.push(release(left));
            }
            v
        }
        7 => vec![
            to(rng, true),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: if rng.one_in(2) {
                    mouse::ScrollDelta::Lines {
                        x: 0.0,
                        y: rng.unit() * 20.0 - 14.0,
                    }
                } else {
                    mouse::ScrollDelta::Pixels {
                        x: rng.number(),
                        y: rng.unit() * 900.0 - 600.0,
                    }
                },
            }),
        ],
        8 => {
            let b = *rng.pick(&[
                mouse::Button::Right,
                mouse::Button::Middle,
                mouse::Button::Back,
            ]);
            vec![to(rng, true), press(b), release(b)]
        }
        9 => {
            let id = touch::Finger(rng.below(3) as u64);
            let position = Point::new(rng.unit() * size.width, rng.unit() * size.height);
            vec![
                Event::Touch(touch::Event::FingerPressed { id, position }),
                Event::Touch(touch::Event::FingerMoved {
                    id,
                    position: Point::new(position.x + 30.0, position.y),
                }),
                if rng.one_in(3) {
                    Event::Touch(touch::Event::FingerLost { id, position })
                } else {
                    Event::Touch(touch::Event::FingerLifted { id, position })
                },
            ]
        }
        _ => {
            let mut v = Vec::new();
            for c in rng.text().chars().take(24) {
                v.extend(key(
                    keyboard::Key::Character(c.to_string().into()),
                    Some(c.to_string()),
                    keyboard::Modifiers::default(),
                ));
            }
            let named = *rng.pick(&[
                keyboard::key::Named::Enter,
                keyboard::key::Named::Escape,
                keyboard::key::Named::Tab,
                keyboard::key::Named::Backspace,
                keyboard::key::Named::Delete,
                keyboard::key::Named::ArrowLeft,
                keyboard::key::Named::ArrowRight,
                keyboard::key::Named::Home,
                keyboard::key::Named::End,
            ]);
            let mods = *rng.pick(&[
                keyboard::Modifiers::default(),
                keyboard::Modifiers::SHIFT,
                keyboard::Modifiers::CTRL,
                keyboard::Modifiers::ALT,
            ]);
            v.extend(key(keyboard::Key::Named(named), None, mods));
            v
        }
    }
}

fn key(key: keyboard::Key, text: Option<String>, modifiers: keyboard::Modifiers) -> [Event; 2] {
    let physical_key =
        keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified);
    [
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key.clone(),
            physical_key,
            location: keyboard::Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        }),
        Event::Keyboard(keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key,
            location: keyboard::Location::Standard,
            modifiers,
        }),
    ]
}

fn from_env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// What the walk was doing, printed if it ends badly.
struct Trail {
    seed: u64,
    step: usize,
    last: std::collections::VecDeque<String>,
}

impl Trail {
    fn note(&mut self, what: String) {
        if self.last.len() == 25 {
            self.last.pop_front();
        }
        self.last.push_back(what.chars().take(300).collect());
    }
}

impl Drop for Trail {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "--- seed {}, step {}; the last things done:",
                self.seed, self.step
            );
            for l in &self.last {
                eprintln!("    {l}");
            }
        }
    }
}

fn walk(seed: u64, steps: usize) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _inside = runtime.enter();
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut trail = Trail {
        seed,
        step: 0,
        last: Default::default(),
    };
    let mut app = App::boot().0;
    app.wizard = None;
    let id = window::Id::unique();
    app.window = Some(id);
    let _ = app.update(Message::WindowOpened(id));
    if crate::ai::install().is_ok() {
        app.ai.installed = true;
    }
    let mut renderer = runtime
        .block_on(<iced::Renderer as Headless>::new(
            iced::Font::DEFAULT,
            16.0.into(),
            Some("tiny-skia"),
        ))
        .expect("the software renderer");
    let mut size = Size::new(1320.0, 860.0);
    let mut cache = Cache::new();
    let mut at = Point::ORIGIN;
    let mut now = Instant::now();
    for step in 0..steps {
        trail.step = step;
        // The world moves on.
        let mut messages = Vec::new();
        for _ in 0..rng.below(3) {
            messages.push(event(&mut rng, &app, step as u64));
        }
        if rng.one_in(3) {
            messages.push(stray(&mut rng, &app));
        }
        if rng.one_in(60) {
            let pages: Vec<Page> = Page::ALL.to_vec();
            messages.push(Message::Navigate(*rng.pick(&pages)));
        }
        if rng.one_in(120) {
            messages.push(Message::OpenSettings(*rng.pick(&[
                SettingsSection::Appearance,
                SettingsSection::LedColors,
                SettingsSection::Hardware,
                SettingsSection::Engine,
                SettingsSection::Network,
                SettingsSection::Startup,
                SettingsSection::Performance,
                SettingsSection::Updates,
                SettingsSection::Ai,
                SettingsSection::About,
            ])));
        }
        if rng.one_in(400) {
            messages.push(Message::ShowSettings(SettingsView::Main));
        }
        if rng.one_in(500) {
            messages.push(Message::SetUiStyle(*rng.pick(&UiStyle::ALL)));
        }
        if rng.one_in(4) {
            now += Duration::from_millis(16);
            messages.push(Message::Tick(now));
        }
        for m in messages.into_iter().filter(harmless) {
            trail.note(format!("{m:?}"));
            let _ = app.update(m);
        }
        if rng.one_in(40) {
            size = *rng.pick(&[
                Size::new(1320.0, 860.0),
                Size::new(900.0, 660.0),
                Size::new(1920.0, 1080.0),
                Size::new(3840.0, 2160.0),
                Size::new(300.0, 200.0),
                Size::new(1.0, 1.0),
            ]);
        }
        // The page as it is now, and what the person does on it.
        let mut ui = UserInterface::build(app.view(id), size, cache, &mut renderer);
        let mut events = gesture(&mut rng, size, &mut at);
        events.push(Event::Window(
            window::Event::RedrawRequested(Instant::now()),
        ));
        trail.note(format!("events {events:?}"));
        let cursor = if rng.one_in(30) {
            mouse::Cursor::Unavailable
        } else {
            mouse::Cursor::Available(at)
        };
        let mut said = Vec::new();
        for e in &events {
            let _ = ui.update(
                std::slice::from_ref(e),
                match e {
                    Event::Mouse(mouse::Event::CursorMoved { position }) => {
                        mouse::Cursor::Available(*position)
                    }
                    _ => cursor,
                },
                &mut renderer,
                &mut clipboard::Null,
                &mut said,
            );
        }
        // Drawn from time to time (the slow part).
        if rng.one_in(25) {
            ui.draw(
                &mut renderer,
                &app.theme(id),
                &iced::advanced::renderer::Style::default(),
                cursor,
            );
            let px = Size::new(size.width as u32, size.height as u32);
            if px.width <= 1320 && rng.one_in(4) {
                let _ = renderer.screenshot(px, 1.0, iced::Color::BLACK);
            }
        }
        cache = ui.into_cache();
        for m in said.into_iter().filter(harmless) {
            trail.note(format!("said {m:?}"));
            let _ = app.update(m);
        }
        // It never leaves the application for good.
        app.window = Some(id);
        if rng.one_in(300) {
            app.wizard = None;
        }
    }
}

#[test]
fn a_monkey_at_the_keyboard_never_crashes_it() {
    let _one = crate::app::one_at_a_time();
    let steps = from_env("TUXRGB_MONKEY_STEPS", 1200) as usize;
    let seed = from_env("TUXRGB_MONKEY_SEED", 1);
    walk(seed, steps);
}
