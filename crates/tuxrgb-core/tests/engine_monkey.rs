//! The effect engine under anything: every effect with settings that fit or
//! not, devices of any shape coming and going, sensors, sounds and pictures
//! full of nonsense (4.7.1). It must keep producing frames, each with one
//! colour per LED of the scene it was given.
//!
//! A longer run, elsewhere: `TUXRGB_MONKEY_STEPS=20000 TUXRGB_MONKEY_SEED=7
//! cargo test -p tuxrgb-core --test engine_monkey`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tuxrgb_core::cover::CoverArt;
use tuxrgb_core::device::{DeviceInfo, MatrixMap, demo_devices};
use tuxrgb_core::engine::{self, EngineCommand, EngineConfig, EngineScene, Frame};
use tuxrgb_core::lighting::{LedPaint, PartLighting, ZoneLighting};
use tuxrgb_core::signal::{AUDIO_BANDS, AudioSpectrum, HardwareSample, ScreenFrame, SharedInputs};
use tuxrgb_core::{EffectKind, EffectParams, ParamKind, ParamValue, Placement, Rgb, Scene};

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
    fn unit(&mut self) -> f32 {
        self.below(10_001) as f32 / 10_000.0
    }
    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
    fn number(&mut self) -> f32 {
        const ODD: [f32; 9] = [
            0.0,
            -1.0,
            1e9,
            -1e30,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1e-30,
            f32::MAX,
        ];
        if self.one_in(3) {
            *self.pick(&ODD)
        } else {
            self.unit() * 3.0
        }
    }
    fn color(&mut self) -> Rgb {
        let v = self.next();
        Rgb::new(v as u8, (v >> 8) as u8, (v >> 16) as u8)
    }
}

fn params(rng: &mut Rng) -> EffectParams {
    let mut p = EffectParams::default();
    for _ in 0..rng.below(12) {
        let kind = *rng.pick(&EffectKind::ALL);
        let Some(spec) = kind.params().get(rng.below(kind.params().len())) else {
            continue;
        };
        let value = match (rng.below(6), spec.kind) {
            (0, _) => ParamValue::Number(rng.number()),
            (1, _) => ParamValue::Choice("é?".into()),
            (2, _) => ParamValue::Toggle(rng.one_in(2)),
            (_, ParamKind::Color) => ParamValue::Color(rng.color()),
            (_, ParamKind::Range { min, max, .. }) => {
                ParamValue::Number(min + (max - min) * rng.unit())
            }
            (_, ParamKind::Choice(c)) => ParamValue::Choice((*rng.pick(c)).to_owned()),
            (_, ParamKind::Toggle) => ParamValue::Toggle(rng.one_in(2)),
        };
        p.0.entry(kind).or_default().insert(spec.key.into(), value);
    }
    p
}

fn devices(rng: &mut Rng) -> Vec<DeviceInfo> {
    let mut list = demo_devices();
    list.retain(|_| !rng.one_in(3));
    for d in &mut list {
        d.controllable = !rng.one_in(8);
        for z in &mut d.zones {
            match rng.below(8) {
                0 => z.led_count = 0,
                1 => z.led_count = 1,
                2 => z.led_count = rng.below(1500),
                3 => z.matrix = Some((rng.below(40), rng.below(40))),
                4 => z.segments = (0..rng.below(6)).map(|_| rng.below(90)).collect(),
                5 => {
                    let (w, h) = (1 + rng.below(9), 1 + rng.below(9));
                    let cells = (0..w * h)
                        .map(|_| (!rng.one_in(4)).then(|| rng.below(400) as u32))
                        .collect();
                    z.matrix_map = MatrixMap::new(w, h, cells);
                }
                _ => {}
            }
        }
        if rng.one_in(9) {
            d.zones.clear();
        }
        d.led_count = if rng.one_in(8) {
            rng.below(400)
        } else {
            d.zones.iter().map(|z| z.led_count).sum()
        };
    }
    list
}

fn scene(rng: &mut Rng) -> EngineScene {
    let list = devices(rng);
    let mut saved = BTreeMap::new();
    let mut lighting = BTreeMap::new();
    let mut paint = BTreeMap::new();
    let mut separated = BTreeSet::new();
    let mut disabled = BTreeSet::new();
    for d in &list {
        if rng.one_in(3) {
            let mut p = Placement::new(rng.number(), rng.number(), rng.number(), rng.number());
            p.rotation = rng.number() * 100.0;
            p.mirror = rng.one_in(2);
            saved.insert(d.key.clone(), p);
        }
        if rng.one_in(3) {
            let zones = (0..rng.below(4))
                .map(|z| {
                    let part = |rng: &mut Rng| match rng.below(4) {
                        0 => PartLighting::Effect,
                        1 => PartLighting::Off,
                        2 => PartLighting::Color { color: rng.color() },
                        _ => PartLighting::Own {
                            effect: *rng.pick(&EffectKind::ALL),
                            params: params(rng),
                        },
                    };
                    let z_lighting = ZoneLighting {
                        parts: rng.below(12),
                        lighting: (0..rng.below(9)).map(|_| part(rng)).collect(),
                        sizes: (0..rng.below(9)).map(|_| rng.below(90)).collect(),
                    };
                    (z, z_lighting)
                })
                .collect();
            lighting.insert(d.key.clone(), zones);
        }
        if rng.one_in(4) {
            let colors = (0..rng.below(30))
                .map(|_| (rng.below(600) as u32, rng.color()))
                .collect();
            let enabled = !rng.one_in(4);
            paint.insert(d.key.clone(), LedPaint { enabled, colors });
        }
        if rng.one_in(3) {
            separated.insert(d.key.clone());
        }
        if rng.one_in(9) {
            disabled.insert(d.key.clone());
        }
    }
    let mut s = Scene::build(&list, &saved, &disabled);
    s.set_lighting(&lighting, &saved, &separated);
    s.set_paint(&paint);
    EngineScene::from_scene(&s)
}

fn inputs(rng: &mut Rng, shared: &SharedInputs) {
    match rng.below(5) {
        0 => shared.set_audio((!rng.one_in(4)).then(|| {
            let mut a = AudioSpectrum {
                bass: rng.number(),
                mid: rng.number(),
                treble: rng.number(),
                level: rng.number(),
                beat: rng.one_in(2),
                ..AudioSpectrum::default()
            };
            for b in 0..AUDIO_BANDS {
                a.bands[b] = rng.number();
            }
            a
        })),
        1 | 2 => {
            let (width, height) = (rng.below(70), rng.below(40));
            // (Fewer pixels than it says, too.)
            let n = if rng.one_in(5) {
                rng.below(100)
            } else {
                width * height
            };
            let c = rng.color();
            let f = (!rng.one_in(5)).then(|| {
                Arc::new(ScreenFrame {
                    width,
                    height,
                    pixels: vec![c; n],
                    captured_at: Instant::now(),
                })
            });
            if rng.one_in(2) {
                shared.set_screen(f);
            } else {
                shared.set_shader(f);
            }
        }
        3 => {
            let mut v = || (!rng.one_in(4)).then(|| rng.number() * 50.0);
            shared.set_hardware(Some(HardwareSample {
                cpu_temp: v(),
                cpu_load: v(),
                gpu_temp: v(),
                gpu_load: v(),
                mem_used: v(),
                ..HardwareSample::default()
            }));
        }
        _ => {
            let colours: Vec<Rgb> = (0..rng.below(6)).map(|_| rng.color()).collect();
            let id = rng.next();
            shared.set_cover(
                (!rng.one_in(5)).then(|| Arc::new(CoverArt::from_colours(id, &colours))),
            );
        }
    }
}

fn from_env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn the_engine_survives_anything() {
    let steps = from_env("TUXRGB_MONKEY_STEPS", 500);
    let seed = from_env("TUXRGB_MONKEY_SEED", 1);
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    // The engine gets up again after a fall: here none is accepted.
    static FALLS: AtomicU64 = AtomicU64::new(0);
    let usual_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        FALLS.fetch_add(1, Ordering::Relaxed);
        usual_hook(info);
    }));
    let shared = SharedInputs::default();
    let last: Arc<Mutex<Option<Arc<Frame>>>> = Arc::default();
    let frames = Arc::new(AtomicU64::new(0));
    let (seen, count) = (last.clone(), frames.clone());
    let engine = engine::spawn(
        EngineConfig {
            effect: EffectKind::RainbowWave,
            params: Arc::default(),
            brightness: 1.0,
            saturation: 1.0,
            fps: 240,
            accent: Rgb::new(61, 174, 233),
        },
        shared.clone(),
        vec![Box::new(move |f: &Arc<Frame>| {
            *seen.lock().unwrap() = Some(f.clone());
            count.fetch_add(1, Ordering::Relaxed);
        })],
    );
    let mut now = EngineScene::default();
    let mut trail = std::collections::VecDeque::new();
    for step in 0..steps {
        let cmd = match rng.below(20) {
            0..=2 => {
                now = scene(&mut rng);
                EngineCommand::SetScene(Arc::new(now.clone()))
            }
            3 => EngineCommand::SetPaintedScene(Arc::new(now.clone())),
            4..=8 => EngineCommand::SetEffect(*rng.pick(&EffectKind::ALL)),
            9..=12 => EngineCommand::SetParams(Arc::new(params(&mut rng))),
            13 => EngineCommand::SetBrightness(rng.number()),
            14 => EngineCommand::SetSaturation(rng.number()),
            15 => EngineCommand::SetLedGamma(rng.number()),
            16 => EngineCommand::SetTransitions(rng.number()),
            17 => EngineCommand::SetBackdrop(rng.one_in(2)),
            18 => {
                let start = rng.below(400);
                EngineCommand::IdentifyLeds {
                    device: 9000 + rng.below(9) as u32,
                    leds: start..start + rng.below(400),
                }
            }
            _ => match rng.below(5) {
                0 => EngineCommand::SetTestWhite(rng.one_in(2).then(|| vec![9001, 7])),
                1 => EngineCommand::SetAccent(rng.color()),
                2 => EngineCommand::SetOutputEnabled {
                    on: !rng.one_in(3),
                    fade: rng.one_in(2),
                },
                3 => EngineCommand::SetFps(if rng.one_in(3) { 0 } else { 240 }),
                _ => EngineCommand::Identify(9000 + rng.below(9) as u32),
            },
        };
        let said = match &cmd {
            EngineCommand::SetScene(s) | EngineCommand::SetPaintedScene(s) => {
                format!("{step}: a scene of {} LEDs", s.leds.len())
            }
            other => format!("{step}: {other:?}").chars().take(400).collect(),
        };
        if trail.len() == 20 {
            trail.pop_front();
        }
        trail.push_back(said);
        // (Its queue holds 256 commands: never dropped here.)
        let sent = engine.sender().send_timeout(cmd, Duration::from_secs(5));
        assert!(sent.is_ok(), "the engine is gone or stuck: {trail:#?}");
        assert_eq!(FALLS.load(Ordering::Relaxed), 0, "{trail:#?}");
        inputs(&mut rng, &shared);
        if rng.one_in(4) {
            std::thread::sleep(Duration::from_millis(rng.below(12) as u64));
        }
    }
    // Still there, and right: back to usual settings, a frame for the scene.
    let usual = EngineScene::from_scene(&Scene::build(
        &demo_devices(),
        &BTreeMap::new(),
        &BTreeSet::new(),
    ));
    for cmd in [
        EngineCommand::SetOutputEnabled {
            on: true,
            fade: false,
        },
        EngineCommand::SetTestWhite(None),
        EngineCommand::SetFps(60),
        EngineCommand::SetTransitions(0.0),
        EngineCommand::SetBrightness(1.0),
        EngineCommand::SetSaturation(1.0),
        EngineCommand::SetLedGamma(1.0),
        EngineCommand::SetParams(Arc::default()),
        EngineCommand::SetEffect(EffectKind::RainbowWave),
        EngineCommand::SetScene(Arc::new(usual.clone())),
    ] {
        assert!(
            engine
                .sender()
                .send_timeout(cmd, Duration::from_secs(5))
                .is_ok(),
            "{trail:#?}"
        );
    }
    let before = frames.load(Ordering::Relaxed);
    let deadline = Instant::now() + Duration::from_secs(20);
    let right = loop {
        let f = last.lock().unwrap().clone();
        let fits = f.is_some_and(|f| {
            f.level.is_finite()
                && f.devices.len() == usual.devices.len()
                && f.devices
                    .iter()
                    .zip(&usual.devices)
                    .all(|(d, (id, n))| d.id == *id && d.colors.len() == *n)
                && f.devices
                    .iter()
                    .any(|d| d.colors.iter().any(|c| *c != Rgb::BLACK))
        });
        if fits && frames.load(Ordering::Relaxed) > before + 30 {
            break true;
        }
        if Instant::now() > deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(right, "no frame for the last scene: {trail:#?}");
    assert_eq!(FALLS.load(Ordering::Relaxed), 0, "{trail:#?}");
}
