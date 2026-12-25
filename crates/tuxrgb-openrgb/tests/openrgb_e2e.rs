//! End-to-end test against a real OpenRGB server with virtual "debug" devices.
//!
//! Ignored by default (needs an OpenRGB binary):
//!   TUXRGB_OPENRGB=/path/to/openrgb cargo test -p tuxrgb-openrgb -- --ignored
//!
//! It starts the bridge exactly like the app does (private embedded server),
//! streams one frame, then checks with an independent SDK client that the
//! server really holds the colours TuxRGB sent.
//!
//! Linux only (signals the server like the system does at logout).
#![cfg(unix)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tuxrgb_core::Rgb;
use tuxrgb_core::engine::{DeviceFrame, Frame};
use tuxrgb_openrgb::{BridgeCommand, BridgeConfig, BridgeEvent, BridgeStatus, ServerMode};

/// Ports of servers already listening (another TuxRGB), not to be mistaken
/// for the test's own. The server of the previous test may still be
/// stopping: it is given a few seconds to free its port first (its port,
/// taken again by this test's server, would be skipped as busy).
fn busy_ports() -> Vec<u16> {
    let open = || -> Vec<u16> {
        (6743..6760)
            .filter(|p| tuxrgb_openrgb::server::port_is_open(*p))
            .collect()
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    while !open().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    open()
}

/// The token every embedded server of these tests is started with (see
/// `tuxrgb_openrgb::server::new_token`), so that their independent clients
/// can connect too: TuxRGB's OpenRGB accepts no client without it (4.6.2).
const TEST_TOKEN: &str = "tuxrgbEndToEndTests0123456789abcdef";

fn use_test_token() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: these tests run one at a time (`--test-threads=1`), and
        // this happens before any thread of theirs exists.
        unsafe { std::env::set_var(tuxrgb_openrgb::server::TOKEN_VAR, TEST_TOKEN) };
    });
}

/// What the tests log, if asked for (`RUST_LOG`).
fn log() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();
}

/// TuxRGB's own server, its files in `tmp`, and the raw colours: the tests
/// compare what the server received.
fn embedded(tmp: &std::path::Path) -> BridgeConfig {
    BridgeConfig {
        mode: ServerMode::Embedded,
        openrgb_config_dir: tmp.join("openrgb"),
        log_path: tmp.join("server.log"),
        client_name: "TuxRGB e2e".into(),
        disabled: BTreeSet::new(),
        hardware_modes: Default::default(),
        network: Default::default(),
        smbus: tuxrgb_openrgb::SmbusLighting::OFF,
        calibration: tuxrgb_core::led_color::LedCalibration {
            enabled: false,
            ..Default::default()
        },
        game_mode: false,
        game_running: false,
        device_brightness: Default::default(),
    }
}

fn debug_config(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    let json = r#"{ "DebugDevices": { "devices": [
        { "type": "motherboard", "resizable": true }, { "type": "dram" }, { "type": "keyboard", "keyboard": true }, { "type": "argb" }
    ] } }"#;
    std::fs::write(dir.join("OpenRGB.json"), json).unwrap();
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn streams_frames_to_a_real_openrgb_server() {
    use_test_token();
    log();
    let Some(found) = tuxrgb_openrgb::locate::find_openrgb() else {
        panic!("no OpenRGB binary: set TUXRGB_OPENRGB");
    };
    eprintln!("using {}", found.path.display());
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));

    // Servers already listening (another TuxRGB) must not be mistaken for ours.
    let busy = busy_ports();
    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        smbus: tuxrgb_openrgb::SmbusLighting {
            ram: true,
            motherboard: true,
        },
        ..embedded(&tmp)
    };
    // Same entry point as the app: dedicated I/O thread + current-thread runtime.
    let thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
        .expect("bridge thread");
    let bridge = tokio::task::spawn_blocking(move || {
        let _ = thread.join();
    });

    // Wait for the device list.
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut devices = Vec::new();
    let mut port = None;
    while Instant::now() < deadline && devices.len() < 4 {
        match tokio::time::timeout(Duration::from_secs(5), ev_rx.recv()).await {
            Ok(Some(BridgeEvent::Devices(d))) => devices = d,
            Ok(Some(BridgeEvent::Status(BridgeStatus::Connected { .. }))) => {}
            Ok(Some(BridgeEvent::Status(BridgeStatus::Error(e)))) => panic!("bridge error: {e}"),
            Ok(Some(_)) => {}
            Ok(None) => panic!("bridge stopped"),
            Err(_) => {}
        }
        if port.is_none() {
            port = (6743..6760)
                .find(|p| !busy.contains(p) && tuxrgb_openrgb::server::port_is_open(*p));
        }
    }
    assert_eq!(devices.len(), 4, "debug devices not detected: {devices:?}");
    assert!(devices.iter().all(|d| d.controllable), "{devices:?}");
    // The per-LED editor: every LED named, the keyboard's key layout read.
    for d in &devices {
        assert_eq!(d.led_names.len(), d.led_count, "{}", d.name);
    }
    let kb = devices
        .iter()
        .find(|d| d.kind == tuxrgb_core::DeviceKind::Keyboard)
        .expect("debug keyboard");
    let map = kb
        .zones
        .iter()
        .find_map(|z| z.matrix_map.as_ref())
        .expect("keyboard matrix map");
    let placed = map.cells.iter().flatten().count();
    eprintln!(
        "debug keyboard: {}×{} map, {placed} keys placed, first LEDs {:?}",
        map.width,
        map.height,
        &kb.led_names[..kb.led_names.len().min(4)]
    );
    assert!(placed > 50, "{placed}");
    assert!(
        kb.led_names.iter().any(|n| n == "Key: Escape"),
        "{:?}",
        kb.led_names
    );

    // Stream one frame: device i gets a distinct colour.
    let palette = [
        Rgb::new(255, 0, 0),
        Rgb::new(0, 255, 0),
        Rgb::new(0, 0, 255),
        Rgb::new(255, 128, 0),
    ];
    let frame = Frame {
        seq: 1,
        devices: devices
            .iter()
            .zip(palette)
            .map(|(d, c)| DeviceFrame {
                id: d.id,
                colors: vec![c; d.led_count],
            })
            .collect(),
        level: 1.0,
        backdrop: None,
    };
    frame_tx.send_replace(Arc::new(frame));
    tokio::time::sleep(Duration::from_millis(700)).await;

    // Independent client: read the colours back from the server.
    let port = port.expect("embedded server port");
    let client =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("second client");
    let group = client.get_all_controllers().await.expect("controllers");
    for (d, expected) in devices.iter().zip(palette) {
        let c = group
            .iter()
            .find(|c| c.id() as u32 == d.id)
            .expect("controller still present");
        let colors = c.colors();
        assert_eq!(colors.len(), d.led_count);
        assert!(
            colors
                .iter()
                .all(|x| x.r == expected.r && x.g == expected.g && x.b == expected.b),
            "{}: {:?}",
            d.name,
            &colors[..colors.len().min(3)]
        );
    }

    // LED colour correction: the same frame, written again through the
    // table at once (no new frame needed), as the hardware gets it.
    // The first device has a white of its own (RAM and case LEDs differ).
    let mut calibration = tuxrgb_core::led_color::LedCalibration::default();
    calibration
        .devices
        .insert(devices[0].key.0.clone(), [0.5, 1.0, 0.25]);
    cmd_tx
        .send(BridgeCommand::SetCalibration(calibration.clone()))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    let group = client.get_all_controllers().await.expect("controllers");
    for (d, sent) in devices.iter().zip(palette) {
        let expected = calibration.grade_of(&d.key.0).apply(sent, 1.0);
        let c = group
            .iter()
            .find(|c| c.id() as u32 == d.id)
            .expect("controller still present");
        assert!(
            c.colors()
                .iter()
                .all(|x| x.r == expected.r && x.g == expected.g && x.b == expected.b),
            "{} calibrated: {:?} expected {expected:?}",
            d.name,
            &c.colors()[..c.colors().len().min(3)]
        );
    }
    // Back to raw colours for the rest of the test.
    cmd_tx
        .send(BridgeCommand::SetCalibration(
            tuxrgb_core::led_color::LedCalibration {
                enabled: false,
                ..Default::default()
            },
        ))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;

    // ARGB header: the motherboard has an empty resizable zone (0..=100).
    let mobo = devices
        .iter()
        .find(|d| d.zones.iter().any(tuxrgb_core::ZoneInfo::resizable))
        .expect("resizable zone")
        .clone();
    let (zi, zone) = mobo
        .zones
        .iter()
        .enumerate()
        .find(|(_, z)| z.resizable())
        .unwrap();
    assert_eq!(zone.led_count, 0);
    assert!(zone.needs_size());
    let _ = cmd_tx.send(BridgeCommand::ResizeZones(vec![
        tuxrgb_openrgb::ZoneResize {
            device: mobo.key.clone(),
            zone: zi,
            leds: 24,
        },
    ]));
    let resized = wait_for_zone(&mut ev_rx, &mobo.key, zi, 24).await;
    assert_eq!(resized.led_count, mobo.led_count + 24);
    assert!(resized.controllable);

    // The size is kept by OpenRGB across a server restart.
    let _ = cmd_tx.send(BridgeCommand::Restart);
    let (after, devices) = wait_for_zone_list(&mut ev_rx, &mobo.key, zi, 24).await;
    assert_eq!(after.led_count, mobo.led_count + 24);
    // The latest device list (ids may change with the new server).
    assert_eq!(devices.len(), 4);
    let port = (6743..6760)
        .find(|p| !busy.contains(p) && tuxrgb_openrgb::server::port_is_open(*p))
        .expect("restarted server port");
    let reader =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("second client");
    let colours_of = |group: &openrgb2::ControllerGroup, id: u32| -> Vec<(u8, u8, u8)> {
        group
            .iter()
            .find(|c| c.id() as u32 == id)
            .map(|c| c.colors().iter().map(|x| (x.r, x.g, x.b)).collect())
            .unwrap_or_default()
    };
    let solid = |d: &tuxrgb_core::DeviceInfo, leds: usize, c: Rgb| DeviceFrame {
        id: d.id,
        colors: vec![c; leds],
    };

    // Hot-plug safety: a frame built for the old layout of the resized
    // device (stale scene) and one for a device that no longer exists are
    // skipped; the other devices are still written and the session lives.
    let mobo_now = devices.iter().find(|d| d.key == mobo.key).unwrap().clone();
    let reference = Rgb::new(10, 20, 30);
    let mut good = Frame {
        seq: 2,
        devices: devices
            .iter()
            .map(|d| solid(d, d.led_count, reference))
            .collect(),
        level: 1.0,
        backdrop: None,
    };
    frame_tx.send_replace(Arc::new(good.clone()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let white = Rgb::new(250, 250, 250);
    let mut stale: Vec<DeviceFrame> = devices
        .iter()
        .filter(|d| d.key != mobo.key)
        .map(|d| solid(d, d.led_count, white))
        .collect();
    stale.push(solid(&mobo_now, mobo.led_count, white));
    stale.push(DeviceFrame {
        id: 999_999,
        colors: vec![white; 12],
    });
    frame_tx.send_replace(Arc::new(Frame {
        seq: 3,
        devices: stale,
        level: 1.0,
        backdrop: None,
    }));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let group = reader.get_all_controllers().await.expect("controllers");
    assert!(
        colours_of(&group, mobo_now.id)
            .iter()
            .all(|c| *c == (10, 20, 30)),
        "stale frame written to the resized device"
    );
    for d in devices.iter().filter(|d| d.key != mobo.key) {
        assert!(
            colours_of(&group, d.id)
                .iter()
                .all(|c| *c == (250, 250, 250)),
            "{} not updated",
            d.name
        );
    }
    good.seq = 4;
    frame_tx.send_replace(Arc::new(good));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let group = reader.get_all_controllers().await.expect("controllers");
    assert!(
        colours_of(&group, mobo_now.id)
            .iter()
            .all(|c| *c == (10, 20, 30))
    );
    while let Ok(ev) = ev_rx.try_recv() {
        if let BridgeEvent::Status(s) = ev {
            assert!(
                !matches!(s, BridgeStatus::Reconnecting(_) | BridgeStatus::Error(_)),
                "session lost: {s:?}"
            );
        }
    }

    // A zone that changes without TuxRGB (some controllers find out by
    // themselves) is noticed from the server's notification, without waiting
    // for the full check, while an effect plays.
    let (playing, mut stop) = tokio::sync::oneshot::channel::<()>();
    let effect = {
        let (frames, mut frame) = (frame_tx.clone(), (*frame_tx.borrow()).as_ref().clone());
        tokio::spawn(async move {
            while matches!(
                stop.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ) {
                frame.seq += 1;
                let red = (frame.seq % 200) as u8;
                for c in frame.devices.iter_mut().flat_map(|d| &mut d.colors) {
                    c.r = red;
                }
                frames.send_replace(Arc::new(frame.clone()));
                tokio::time::sleep(Duration::from_millis(16)).await;
            }
        })
    };
    let started = Instant::now();
    let c = group
        .iter()
        .find(|c| c.id() as u32 == mobo_now.id)
        .expect("motherboard");
    c.get_zone(zi)
        .expect("zone")
        .resize(30)
        .await
        .expect("resize by another client");
    let resized = wait_for_zone(&mut ev_rx, &mobo.key, zi, 30).await;
    assert_eq!(resized.led_count, mobo.led_count + 30);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "external change noticed after {:?}",
        started.elapsed()
    );
    drop(playing);
    effect.await.unwrap();

    // Debug devices only have a direct mode: no hardware effect to offer.
    assert!(
        devices
            .iter()
            .all(|d| d.hardware_modes.is_empty() && d.hardware_mode.is_none())
    );

    // Blackout (sleep, shutdown): every LED of every device to black,
    // confirmed within the strict budget.
    let done = Arc::new(tokio::sync::Notify::new());
    let started = Instant::now();
    let _ = cmd_tx.send(BridgeCommand::Blackout(Some(done.clone())));
    tokio::time::timeout(Duration::from_secs(10), done.notified())
        .await
        .expect("blackout confirmed");
    let took = started.elapsed();
    eprintln!("blackout confirmed in {took:?}");
    assert!(
        took <= tuxrgb_openrgb::bridge::BLACKOUT_BUDGET + Duration::from_millis(100),
        "blackout took {took:?}"
    );
    let third =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("third client");
    // A frame the engine rendered just before turning its output off can
    // reach the bridge after the blackout: it must not light anything again.
    let current = third.get_all_controllers().await.expect("controllers");
    frame_tx.send_replace(Arc::new(Frame {
        seq: 99,
        devices: current
            .iter()
            .map(|c| DeviceFrame {
                id: c.id() as u32,
                colors: vec![Rgb::new(255, 0, 0); c.num_leds()],
            })
            .collect(),
        level: 1.0,
        backdrop: None,
    }));
    tokio::time::sleep(Duration::from_millis(600)).await;
    let dark = third
        .get_all_controllers()
        .await
        .expect("controllers after blackout");
    for c in dark.iter() {
        assert!(
            c.led_iter().all(|l| {
                let col = l.color();
                (col.r, col.g, col.b) == (0, 0, 0)
            }),
            "{} not black after the blackout",
            c.name()
        );
    }

    // Resume: the frames light the devices again.
    let _ = cmd_tx.send(BridgeCommand::Reapply);
    tokio::time::sleep(Duration::from_millis(400)).await;
    frame_tx.send_modify(|f| {
        let mut lit = (**f).clone();
        lit.seq += 1;
        *f = Arc::new(lit);
    });
    tokio::time::sleep(Duration::from_millis(800)).await;
    let lit = third
        .get_all_controllers()
        .await
        .expect("controllers after resume");
    assert!(
        lit.iter().all(|c| c
            .led_iter()
            .all(|l| (l.color().r, l.color().g, l.color().b) == (255, 0, 0))),
        "devices not lit again after the resume"
    );

    // A few seconds later, every device is set up from scratch (4.7.1):
    // OpenRGB looks for them again, as a rescan by hand does.
    let detections = |path: &std::path::Path| {
        String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default())
            .matches("Detection completed")
            .count()
    };
    let log = tmp.join("server.log");
    let before = detections(&log);
    assert!(before >= 1, "the first detection is in the log");
    while ev_rx.try_recv().is_ok() {}
    let _ = cmd_tx.send(BridgeCommand::SetUpAgain);
    // The system goes back to sleep right then: confirmed once the devices
    // are found again, and dark (4.7.2), well before the system stops waiting.
    let done = Arc::new(tokio::sync::Notify::new());
    let started = Instant::now();
    let _ = cmd_tx.send(BridgeCommand::Blackout(Some(done.clone())));
    tokio::time::timeout(Duration::from_secs(10), done.notified())
        .await
        .expect("blackout confirmed");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "blackout during a detection: {:?}",
        started.elapsed()
    );
    let found = third
        .get_all_controllers()
        .await
        .expect("controllers after the blackout");
    assert_eq!(found.iter().count(), devices.len(), "all found again");
    for c in found.iter() {
        assert!(
            c.led_iter().all(|l| {
                let col = l.color();
                (col.r, col.g, col.b) == (0, 0, 0)
            }),
            "{} not black after a blackout during a detection",
            c.name()
        );
    }
    let _ = cmd_tx.send(BridgeCommand::Reapply);
    let deadline = Instant::now() + Duration::from_secs(30);
    let again = loop {
        assert!(Instant::now() < deadline, "the devices came back");
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(10), ev_rx.recv()).await
            && d.len() == devices.len()
            && detections(&log) > before
        {
            break d;
        }
    };
    frame_tx.send_replace(Arc::new(Frame {
        seq: 200,
        devices: again
            .iter()
            .map(|d| DeviceFrame {
                id: d.id,
                colors: vec![Rgb::new(0, 0, 255); d.led_count],
            })
            .collect(),
        level: 1.0,
        backdrop: None,
    }));
    tokio::time::sleep(Duration::from_millis(3000)).await;
    let blue = third.get_all_controllers().await.expect("controllers");
    assert_eq!(blue.iter().count(), devices.len());
    assert!(
        blue.iter().all(|c| c
            .led_iter()
            .all(|l| (l.color().r, l.color().g, l.color().b) == (0, 0, 255))),
        "devices not lit after being set up again"
    );

    // Quitting with "turn the LEDs off": within the budget as well.
    let started = Instant::now();
    let _ = cmd_tx.send(BridgeCommand::Shutdown { turn_off: true });
    let _ = tokio::time::timeout(Duration::from_secs(5), bridge).await;
    eprintln!("quit (blackout + server stop) in {:?}", started.elapsed());
    let _ = std::fs::remove_dir_all(&tmp);
}

async fn wait_for_zone(
    ev_rx: &mut mpsc::UnboundedReceiver<BridgeEvent>,
    key: &tuxrgb_core::DeviceKey,
    zone: usize,
    leds: usize,
) -> tuxrgb_core::DeviceInfo {
    wait_for_zone_list(ev_rx, key, zone, leds).await.0
}

/// The device once its zone has `leds` LEDs, and the whole list then.
async fn wait_for_zone_list(
    ev_rx: &mut mpsc::UnboundedReceiver<BridgeEvent>,
    key: &tuxrgb_core::DeviceKey,
    zone: usize,
    leds: usize,
) -> (tuxrgb_core::DeviceInfo, Vec<tuxrgb_core::DeviceInfo>) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(5), ev_rx.recv()).await
            && let Some(dev) = d.iter().find(|d| d.key == *key)
            && dev.zones.get(zone).map(|z| z.led_count) == Some(leds)
        {
            return (dev.clone(), d);
        }
    }
    panic!("zone {zone} never reached {leds} LEDs");
}

/// Logout / shutdown: systemd sends SIGTERM to every process of the session
/// at once. The embedded server must survive it (so TuxRGB can still turn
/// the LEDs off) and stop when TuxRGB asks.
#[test]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
fn embedded_server_outlives_sigterm() {
    use_test_token();
    let found = tuxrgb_openrgb::locate::find_openrgb().expect("TUXRGB_OPENRGB");
    let tmp = std::env::temp_dir().join(format!("tuxrgb-sig-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    let port = tuxrgb_openrgb::server::pick_port(6799);
    let mut server = tuxrgb_openrgb::server::EmbeddedServer::spawn(
        &found.path,
        port,
        &tmp.join("openrgb"),
        &tmp.join("openrgb.log"),
    )
    .expect("server starts");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(server.is_running());
    // SAFETY: a signal to the server started above.
    unsafe {
        libc::kill(server.pid() as libc::pid_t, libc::SIGTERM);
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert!(server.is_running(), "SIGTERM must not stop the server");
    let started = Instant::now();
    server.stop(Duration::from_secs(5));
    assert!(!server.is_running());
    eprintln!("stopped in {:?}", started.elapsed());
    let _ = std::fs::remove_dir_all(tmp);
}

/// Network lights through the real OpenRGB: a simulated WLED controller
/// (DDP receiver) and a simulated Philips WiZ bulb (JSON over UDP), both on
/// the loopback. Colours, the bulb's own scene (hardware effect) and the
/// blackout must reach them.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn network_lights_through_openrgb() {
    use_test_token();
    use std::sync::Mutex;
    log();
    assert!(
        tuxrgb_openrgb::locate::find_openrgb().is_some(),
        "set TUXRGB_OPENRGB"
    );
    let tmp = std::env::temp_dir().join(format!("tuxrgb-net-e2e-{}", std::process::id()));
    std::fs::create_dir_all(tmp.join("openrgb")).unwrap();

    // Simulated WLED: every DDP packet received.
    let ddp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    ddp.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let ddp_port = ddp.local_addr().unwrap().port();
    let ddp_packets: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (packets, stop) = (ddp_packets.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if let Ok((n, _)) = ddp.recv_from(&mut buf) {
                    packets.lock().unwrap().push(buf[..n].to_vec());
                }
            }
        });
    }
    // Simulated WiZ bulb (fixed port 38899): answers like a real RGB bulb.
    let wiz =
        std::net::UdpSocket::bind("127.0.0.1:38899").expect("port 38899 free for the WiZ bulb");
    wiz.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let wiz_msgs: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
    {
        let (msgs, stop) = (wiz_msgs.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let Ok((n, from)) = wiz.recv_from(&mut buf) else {
                    continue;
                };
                let text = String::from_utf8_lossy(&buf[..n])
                    .trim_end_matches('\0')
                    .to_owned();
                let Ok(msg) = serde_json::from_str::<serde_json::Value>(&text) else {
                    continue;
                };
                let method = msg["method"].as_str().unwrap_or_default().to_owned();
                let reply = match method.as_str() {
                    "getSystemConfig" => {
                        serde_json::json!({"method": "getSystemConfig", "env": "pro", "result": {
                        "mac": "a8bb50e5f1c2", "homeId": 1, "roomId": 1,
                        "moduleName": "ESP01_SHRGB1C_31", "fwVersion": "1.25.0"}})
                    }
                    _ => {
                        serde_json::json!({"method": method, "env": "pro", "result": {"success": true}})
                    }
                };
                let _ = wiz.send_to(reply.to_string().as_bytes(), from);
                msgs.lock().unwrap().push(msg);
            }
        });
    }
    // Simulated LIFX bulb (fixed port 56700): the packet types received.
    let lifx = std::net::UdpSocket::bind("127.0.0.1:56700").expect("port 56700 free for LIFX");
    lifx.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let lifx_types: Arc<Mutex<Vec<u16>>> = Arc::default();
    {
        let (types, stop) = (lifx_types.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if let Ok((n, _)) = lifx.recv_from(&mut buf)
                    && n >= 36
                {
                    types
                        .lock()
                        .unwrap()
                        .push(u16::from_le_bytes([buf[32], buf[33]]));
                }
            }
        });
    }
    // Simulated Yeelight (fixed TCP port 55443): one command per connection.
    let yeelight =
        std::net::TcpListener::bind("127.0.0.1:55443").expect("port 55443 free for Yeelight");
    yeelight.set_nonblocking(true).unwrap();
    let yeelight_cmds: Arc<Mutex<Vec<(Instant, String)>>> = Arc::default();
    {
        let (cmds, stop) = (yeelight_cmds.clone(), stop.clone());
        std::thread::spawn(move || {
            use std::io::Read;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                match yeelight.accept() {
                    Ok((mut s, _)) => {
                        let _ = s.set_nonblocking(false);
                        let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
                        let mut text = Vec::new();
                        let _ = s.read_to_end(&mut text);
                        let text = String::from_utf8_lossy(&text)
                            .trim_matches('\0')
                            .trim()
                            .to_owned();
                        if !text.is_empty() {
                            cmds.lock().unwrap().push((Instant::now(), text));
                        }
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
    }

    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        network: {
            use tuxrgb_openrgb::network::{LifxLight, YeelightLight};
            use tuxrgb_openrgb::{NetLight, WizLight, WledLight};
            let mut n = tuxrgb_openrgb::NetworkLights::default();
            n.add(NetLight::Wled(WledLight {
                name: "WLED bureau".into(),
                host: "127.0.0.1".into(),
                port: ddp_port,
                leds: 30,
            }));
            n.add(NetLight::Wiz(WizLight {
                host: "127.0.0.1".into(),
                warm_white: false,
            }));
            n.add(NetLight::Lifx(LifxLight {
                host: "127.0.0.1".into(),
                name: "Étagère".into(),
                multizone: false,
                extended_multizone: false,
            }));
            n.add(NetLight::Yeelight(YeelightLight {
                host: "127.0.0.1".into(),
                name: String::new(),
            }));
            n
        },
        ..embedded(&tmp)
    };
    let thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
        .expect("bridge thread");
    let bridge = tokio::task::spawn_blocking(move || {
        let _ = thread.join();
    });

    let deadline = Instant::now() + Duration::from_secs(60);
    let mut devices = Vec::new();
    while Instant::now() < deadline && devices.len() < 4 {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(5), ev_rx.recv()).await
        {
            devices = d;
        }
    }
    eprintln!(
        "{:#?}",
        devices
            .iter()
            .map(|d| (&d.name, d.kind, d.led_count, &d.hardware_modes))
            .collect::<Vec<_>>()
    );
    let strip = devices
        .iter()
        .find(|d| d.led_count == 30 && d.kind == tuxrgb_core::DeviceKind::LedStrip)
        .expect("WLED controller detected")
        .clone();
    let bulb = devices
        .iter()
        .find(|d| d.kind == tuxrgb_core::DeviceKind::Light && d.name.contains("Wiz"))
        .expect("WiZ bulb detected")
        .clone();
    assert_eq!(strip.name, "WLED bureau");
    assert!(strip.controllable && bulb.controllable);
    let lifx_dev = devices
        .iter()
        .find(|d| d.name.contains("Étagère"))
        .expect("LIFX bulb detected")
        .clone();
    let yeelight_dev = devices
        .iter()
        .find(|d| d.name.contains("Yeelight"))
        .expect("Yeelight detected")
        .clone();
    assert!(lifx_dev.controllable && yeelight_dev.controllable);
    // The memory bus was left alone.
    let settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(tmp.join("openrgb/OpenRGB.json")).unwrap())
            .unwrap();
    assert_eq!(
        settings.pointer("/Detectors/detectors/ENE SMBus DRAM"),
        Some(&serde_json::json!(false))
    );
    assert!(
        bulb.hardware_modes.iter().any(|m| m == "Ocean"),
        "{:?}",
        bulb.hardware_modes
    );

    // Colours: the strip red, the bulb blue.
    frame_tx.send_replace(Arc::new(Frame {
        seq: 1,
        devices: vec![
            DeviceFrame {
                id: strip.id,
                colors: vec![Rgb::new(255, 0, 0); 30],
            },
            DeviceFrame {
                id: bulb.id,
                colors: vec![Rgb::new(0, 0, 255)],
            },
            DeviceFrame {
                id: lifx_dev.id,
                colors: vec![Rgb::new(0, 255, 0)],
            },
            DeviceFrame {
                id: yeelight_dev.id,
                colors: vec![Rgb::new(255, 0, 255)],
            },
        ],
        level: 1.0,
        backdrop: None,
    }));
    tokio::time::sleep(Duration::from_millis(600)).await;
    // LIFX: SetColor (102); Yeelight: a one-frame colour flow.
    assert!(
        lifx_types.lock().unwrap().contains(&102),
        "{:?}",
        lifx_types.lock().unwrap()
    );
    assert!(
        yeelight_cmds
            .lock()
            .unwrap()
            .iter()
            .any(|(_, c)| c.contains("start_cf")),
        "{:?}",
        yeelight_cmds.lock().unwrap()
    );
    // A fast effect on the Yeelight: paced to its quota (one per 1.1 s).
    let before = yeelight_cmds.lock().unwrap().len();
    for i in 0..20u8 {
        frame_tx.send_replace(Arc::new(Frame {
            seq: 100 + u64::from(i),
            devices: vec![DeviceFrame {
                id: yeelight_dev.id,
                colors: vec![Rgb::new(i * 10, 0, 255 - i * 10)],
            }],
            level: 1.0,
            backdrop: None,
        }));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let cmds = yeelight_cmds.lock().unwrap()[before..].to_vec();
    eprintln!("Yeelight: {} commands for 20 frames", cmds.len());
    assert!((1..=3).contains(&cmds.len()), "{cmds:?}");
    for w in cmds.windows(2) {
        assert!(w[1].0 - w[0].0 >= Duration::from_millis(1000), "{cmds:?}");
    }
    // The last colour lands.
    let last = (190u32 << 16) | (255 - 190);
    assert!(
        cmds.last().unwrap().1.contains(&last.to_string()),
        "{cmds:?}"
    );
    let last_ddp = |packets: &Mutex<Vec<Vec<u8>>>| {
        packets.lock().unwrap().last().cloned().expect("DDP packet")
    };
    let p = last_ddp(&ddp_packets);
    assert_eq!(p[0] & 0xC0, 0x40, "DDP version 1");
    assert_eq!(u32::from_be_bytes([p[4], p[5], p[6], p[7]]), 0, "offset");
    assert_eq!(u16::from_be_bytes([p[8], p[9]]) as usize, 90, "length");
    assert!(
        p[10..].chunks(3).all(|c| c == [255, 0, 0]),
        "{:?}",
        &p[10..16]
    );
    let pilot = |msgs: &Mutex<Vec<serde_json::Value>>| -> Option<serde_json::Value> {
        msgs.lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["method"] == "setPilot")
            .cloned()
    };
    let lit = pilot(&wiz_msgs).expect("setPilot sent to the bulb");
    assert_eq!(
        (
            lit["params"]["r"].as_u64(),
            lit["params"]["g"].as_u64(),
            lit["params"]["b"].as_u64()
        ),
        (Some(0), Some(0), Some(255)),
        "{lit}"
    );
    assert_eq!(lit["params"]["state"], serde_json::json!(true));

    // The bulb's own scene: TuxRGB lets go of it.
    let mut modes = std::collections::BTreeMap::new();
    modes.insert(bulb.key.clone(), "Ocean".to_owned());
    let _ = cmd_tx.send(BridgeCommand::SetHardwareModes(modes));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut applied = false;
    while Instant::now() < deadline && !applied {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(5), ev_rx.recv()).await
        {
            applied = d
                .iter()
                .any(|d| d.key == bulb.key && d.hardware_mode.as_deref() == Some("Ocean"));
        }
    }
    assert!(applied, "hardware effect not reported");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let scene = pilot(&wiz_msgs).expect("scene sent");
    assert!(scene["params"]["sceneId"].as_u64().is_some(), "{scene}");
    let count = wiz_msgs.lock().unwrap().len();
    frame_tx.send_replace(Arc::new(Frame {
        seq: 2,
        devices: vec![
            DeviceFrame {
                id: strip.id,
                colors: vec![Rgb::new(0, 255, 0); 30],
            },
            DeviceFrame {
                id: bulb.id,
                colors: vec![Rgb::new(255, 255, 0)],
            },
        ],
        level: 1.0,
        backdrop: None,
    }));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        wiz_msgs.lock().unwrap()[count..]
            .iter()
            .all(|m| m["method"] != "setPilot"),
        "colours sent to a bulb playing its own scene"
    );
    assert!(
        last_ddp(&ddp_packets)[10..]
            .chunks(3)
            .all(|c| c == [0, 255, 0])
    );

    // Blackout: both dark, the bulb in its scene too, within the budget.
    let done = Arc::new(tokio::sync::Notify::new());
    let started = Instant::now();
    let _ = cmd_tx.send(BridgeCommand::Blackout(Some(done.clone())));
    tokio::time::timeout(Duration::from_secs(5), done.notified())
        .await
        .expect("blackout");
    let took = started.elapsed();
    eprintln!("network blackout in {took:?}");
    assert!(took <= tuxrgb_openrgb::bridge::BLACKOUT_BUDGET + Duration::from_millis(100));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        last_ddp(&ddp_packets)[10..].iter().all(|b| *b == 0),
        "strip not dark"
    );
    let off = pilot(&wiz_msgs).expect("bulb turned off");
    assert_eq!(off["params"]["state"], serde_json::json!(false), "{off}");

    let _ = cmd_tx.send(BridgeCommand::Shutdown { turn_off: false });
    let _ = tokio::time::timeout(Duration::from_secs(5), bridge).await;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Another RGB program running: the RAM and SMBus motherboard detectors stay
/// off until it closes, then the engine takes them back by itself.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn smbus_waits_for_other_rgb_programs() {
    use_test_token();
    log();
    assert!(tuxrgb_openrgb::locate::find_openrgb().is_some());
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-smbus-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    // A stand-in "openrgb" process (a copy of sleep).
    let fake_dir = tmp.join("other");
    std::fs::create_dir_all(&fake_dir).unwrap();
    let fake = fake_dir.join("openrgb");
    std::fs::copy("/bin/sleep", &fake).unwrap();
    let mut other = std::process::Command::new(&fake)
        .arg("600")
        .spawn()
        .unwrap();
    // The settings are written just after the event: allow a moment.
    let ram_detector = |want: bool| {
        let name = tuxrgb_openrgb::detectors::SMBUS_RAM_DETECTORS[0];
        let mut got = None;
        for _ in 0..50 {
            let text =
                std::fs::read_to_string(tmp.join("openrgb/OpenRGB.json")).unwrap_or_default();
            let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            got = json["Detectors"]["detectors"][name].as_bool();
            if got == Some(want) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{name}: {got:?}, expected {want}");
    };

    let (_frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (_cmd_tx, cmd_rx) = mpsc::unbounded_channel::<BridgeCommand>();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        smbus: tuxrgb_openrgb::SmbusLighting {
            ram: true,
            motherboard: true,
        },
        calibration: Default::default(),
        ..embedded(&tmp)
    };
    let _thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
        .expect("bridge thread");

    async fn wait_blocked(
        ev_rx: &mut mpsc::UnboundedReceiver<BridgeEvent>,
        want_empty: bool,
    ) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(40);
        while Instant::now() < deadline {
            if let Ok(Some(BridgeEvent::SmbusBlocked(list))) =
                tokio::time::timeout(Duration::from_secs(1), ev_rx.recv()).await
                && list.is_empty() == want_empty
            {
                return list;
            }
        }
        panic!("no SmbusBlocked(empty: {want_empty})");
    }

    let blocked = wait_blocked(&mut ev_rx, false).await;
    assert_eq!(blocked, ["OpenRGB"]);
    // The embedded server (also named openrgb) never counts.
    tokio::time::sleep(Duration::from_secs(2)).await;
    ram_detector(false);

    let _ = other.kill();
    let _ = other.wait();
    let t = Instant::now();
    wait_blocked(&mut ev_rx, true).await;
    eprintln!(
        "RAM taken back {:?} after the other program closed",
        t.elapsed()
    );
    ram_detector(true);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Mode jeu: while a game runs, the RAM (a controller on the SMBus) keeps
/// its colour and the keyboard still follows the frames; the RAM catches up
/// when the game ends, and turning everything off still reaches it.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn game_mode_leaves_the_smbus_alone() {
    use_test_token();
    log();
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-game-{}", std::process::id()));
    let dir = tmp.join("openrgb");
    std::fs::create_dir_all(&dir).unwrap();
    // A RAM stick "on the SMBus" (its location is what matters) and a keyboard.
    let json = r#"{ "DebugDevices": {
        "devices": [ { "type": "keyboard", "keyboard": true } ],
        "CustomDevices": [ {
            "DeviceName": "Test DRAM", "DeviceType": "dram", "DeviceDescription": "game mode",
            "DeviceLocation": "I2C: PIIX4 SMBus adapter port 0 at 0b00, address 0x71",
            "DeviceVersion": "1", "DeviceSerial": "1",
            "DeviceZones": [ { "name": "DRAM", "type": "linear", "leds_min": 5, "leds_max": 5, "leds_count": 5 } ]
        } ] } }"#;
    std::fs::write(dir.join("OpenRGB.json"), json).unwrap();
    let busy = busy_ports();
    tuxrgb_openrgb::game::force_for_tests(Some(false));
    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        game_mode: true,
        ..embedded(&tmp)
    };
    let _thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
        .expect("bridge thread");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut devices = Vec::new();
    let mut port = None;
    while Instant::now() < deadline && devices.len() < 2 {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(2), ev_rx.recv()).await
        {
            devices = d;
        }
        if port.is_none() {
            port = (6743..6760)
                .find(|p| !busy.contains(p) && tuxrgb_openrgb::server::port_is_open(*p));
        }
    }
    assert_eq!(devices.len(), 2, "{devices:?}");
    let ram = devices.iter().find(|d| d.name == "Test DRAM").expect("ram");
    let kb = devices
        .iter()
        .find(|d| d.name != "Test DRAM")
        .expect("keyboard");
    let frame = |seq: u64, ram_c: Rgb, kb_c: Rgb| {
        Arc::new(Frame {
            seq,
            devices: vec![
                DeviceFrame {
                    id: ram.id,
                    colors: vec![ram_c; ram.led_count],
                },
                DeviceFrame {
                    id: kb.id,
                    colors: vec![kb_c; kb.led_count],
                },
            ],
            level: 1.0,
            backdrop: None,
        })
    };
    let client = openrgb2::OpenRgbClient::connect_to_with_token(
        ("127.0.0.1", port.unwrap()),
        6,
        Some(TEST_TOKEN),
    )
    .await
    .expect("second client");
    let colors_of = |group: &openrgb2::ControllerGroup, id: u32| -> (u8, u8, u8) {
        let c = group.iter().find(|c| c.id() as u32 == id).unwrap();
        let x = c.colors()[0];
        (x.r, x.g, x.b)
    };
    let (red, green, blue) = (
        Rgb::new(255, 0, 0),
        Rgb::new(0, 255, 0),
        Rgb::new(0, 0, 255),
    );
    frame_tx.send_replace(frame(1, red, red));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(colors_of(&g, ram.id), (255, 0, 0));

    // A game starts: seen at the next check (asked for at once here).
    tuxrgb_openrgb::game::force_for_tests(Some(true));
    cmd_tx.send(BridgeCommand::SetGameMode(true)).unwrap();
    let mut seen = false;
    for _ in 0..20 {
        if matches!(
            tokio::time::timeout(Duration::from_millis(500), ev_rx.recv()).await,
            Ok(Some(BridgeEvent::Game(true)))
        ) {
            seen = true;
            break;
        }
    }
    assert!(seen, "game not reported");
    frame_tx.send_replace(frame(2, green, green));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(
        colors_of(&g, ram.id),
        (255, 0, 0),
        "the RAM kept its colour"
    );
    assert_eq!(colors_of(&g, kb.id), (0, 255, 0), "the keyboard followed");

    // Turning off still reaches the RAM, even during the game.
    frame_tx.send_replace(frame(3, Rgb::BLACK, Rgb::BLACK));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(colors_of(&g, ram.id), (0, 0, 0));
    frame_tx.send_replace(frame(4, green, green));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(
        colors_of(&g, ram.id),
        (0, 0, 0),
        "lit again only after the game"
    );

    // The game ends: the RAM gets the current frame without a new one.
    tuxrgb_openrgb::game::force_for_tests(Some(false));
    cmd_tx.send(BridgeCommand::SetGameMode(true)).unwrap();
    let mut ended = false;
    for _ in 0..20 {
        if matches!(
            tokio::time::timeout(Duration::from_millis(500), ev_rx.recv()).await,
            Ok(Some(BridgeEvent::Game(false)))
        ) {
            ended = true;
            break;
        }
    }
    assert!(ended, "end of game not reported");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(colors_of(&g, ram.id), (0, 255, 0), "the RAM caught up");

    // While a game runs, 60 frames a second reach the keyboard 30 times.
    tuxrgb_openrgb::game::force_for_tests(Some(true));
    cmd_tx.send(BridgeCommand::SetGameMode(true)).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    for i in 0..60u64 {
        let c = if i % 2 == 0 { red } else { blue };
        frame_tx.send_replace(frame(10 + i, c, c));
        tokio::time::sleep(Duration::from_millis(16)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let g = client.get_all_controllers().await.unwrap();
    let last = if 59 % 2 == 0 {
        (255, 0, 0)
    } else {
        (0, 0, 255)
    };
    assert_eq!(colors_of(&g, kb.id), last, "the newest frame lands");
    tuxrgb_openrgb::game::force_for_tests(None);
    cmd_tx
        .send(BridgeCommand::Shutdown { turn_off: false })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Per-device brightness (4.1): only that device is dimmed, by the square
/// of its slider (like the global one), and back to full when removed.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn device_brightness_dims_one_device() {
    use_test_token();
    log();
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-dim-{}", std::process::id()));
    let dir = tmp.join("openrgb");
    std::fs::create_dir_all(&dir).unwrap();
    let json = r#"{ "DebugDevices": { "devices": [
        { "type": "keyboard", "keyboard": true }, { "type": "argb" } ] } }"#;
    std::fs::write(dir.join("OpenRGB.json"), json).unwrap();
    let busy = busy_ports();
    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = embedded(&tmp);
    let _thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
        .expect("bridge thread");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut devices = Vec::new();
    let mut port = None;
    while Instant::now() < deadline && devices.len() < 2 {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(2), ev_rx.recv()).await
        {
            devices = d;
        }
        if port.is_none() {
            port = (6743..6760)
                .find(|p| !busy.contains(p) && tuxrgb_openrgb::server::port_is_open(*p));
        }
    }
    assert_eq!(devices.len(), 2, "{devices:?}");
    let (kb, strip) = (&devices[0], &devices[1]);
    let white = Rgb::new(255, 255, 255);
    let frame = |seq: u64| {
        Arc::new(Frame {
            seq,
            devices: [kb, strip]
                .iter()
                .map(|d| DeviceFrame {
                    id: d.id,
                    colors: vec![white; d.led_count],
                })
                .collect(),
            level: 1.0,
            backdrop: None,
        })
    };
    let client = openrgb2::OpenRgbClient::connect_to_with_token(
        ("127.0.0.1", port.unwrap()),
        6,
        Some(TEST_TOKEN),
    )
    .await
    .expect("second client");
    let colors_of = |group: &openrgb2::ControllerGroup, id: u32| -> (u8, u8, u8) {
        let c = group.iter().find(|c| c.id() as u32 == id).unwrap();
        let x = c.colors()[0];
        (x.r, x.g, x.b)
    };
    frame_tx.send_replace(frame(1));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(colors_of(&g, kb.id), (255, 255, 255));

    // The first device at 50 %: a quarter of the light, the other untouched,
    // written at once without a new frame.
    let half = [(kb.key.clone(), 0.5)].into_iter().collect();
    cmd_tx
        .send(BridgeCommand::SetDeviceBrightness(half))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(colors_of(&g, kb.id), (64, 64, 64), "dimmed");
    assert_eq!(colors_of(&g, strip.id), (255, 255, 255), "the other device");

    // Back to 100 %.
    cmd_tx
        .send(BridgeCommand::SetDeviceBrightness(Default::default()))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    let g = client.get_all_controllers().await.unwrap();
    assert_eq!(colors_of(&g, kb.id), (255, 255, 255), "full again");
    cmd_tx
        .send(BridgeCommand::Shutdown { turn_off: false })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let _ = std::fs::remove_dir_all(&tmp);
}

/// TuxRGB going away without a word – its window's compositor stopped
/// first at a logout or a shutdown, the event loop over before any stop
/// command: the bridge still turns every LED off before it ends, and
/// `wait_stopped` lets the process wait for that instead of exiting with
/// the LEDs on.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn leds_go_dark_when_tuxrgb_goes_away_without_a_word() {
    use_test_token();
    let found = tuxrgb_openrgb::locate::find_openrgb().expect("TUXRGB_OPENRGB");
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-gone-{}", std::process::id()));
    let dir = tmp.join("openrgb");
    std::fs::create_dir_all(&dir).unwrap();
    let json = r#"{ "DebugDevices": { "devices": [ { "type": "dram" }, { "type": "argb" } ] } }"#;
    std::fs::write(dir.join("OpenRGB.json"), json).unwrap();
    let _ = busy_ports();
    // A server of its own, that outlives the bridge (read afterwards),
    // reached as an external server: without a token.
    let port = tuxrgb_openrgb::server::pick_port(6790);
    let mut server = tuxrgb_openrgb::server::EmbeddedServer::spawn_with(
        &found.path,
        port,
        &dir,
        &tmp.join("server.log"),
        None,
    )
    .expect("server starts");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !tuxrgb_openrgb::server::port_is_open(port) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        mode: ServerMode::External {
            host: "127.0.0.1".into(),
            port,
        },
        log_path: tmp.join("unused.log"),
        ..embedded(&tmp)
    };
    let _thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
        .expect("bridge thread");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut devices = Vec::new();
    while Instant::now() < deadline && devices.len() < 2 {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(2), ev_rx.recv()).await
        {
            devices = d;
        }
    }
    assert_eq!(devices.len(), 2, "{devices:?}");
    let colour = Rgb::new(200, 40, 255);
    frame_tx.send_replace(Arc::new(Frame {
        seq: 1,
        devices: devices
            .iter()
            .map(|d| DeviceFrame {
                id: d.id,
                colors: vec![colour; d.led_count],
            })
            .collect(),
        level: 1.0,
        backdrop: None,
    }));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let reader =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("reader");
    let lit = |g: &openrgb2::ControllerGroup| {
        g.iter()
            .flat_map(|c| c.colors().to_vec())
            .filter(|x| (x.r, x.g, x.b) != (0, 0, 0))
            .count()
    };
    let g = reader.get_all_controllers().await.unwrap();
    assert!(lit(&g) > 0, "the frame reached the server");

    // No stop command: the senders just go away, like the services when
    // the window's event loop ends.
    drop(cmd_tx);
    drop(frame_tx);
    let stopped = tokio::task::spawn_blocking(|| {
        tuxrgb_openrgb::bridge::wait_stopped(Duration::from_secs(5))
    })
    .await
    .unwrap();
    assert!(stopped, "the bridge thread ends");
    let g = reader.get_all_controllers().await.unwrap();
    assert_eq!(lit(&g), 0, "every LED off once the bridge is gone");
    server.stop(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Six thousand LEDs, sixty images a second: the devices are never late.
///
/// Up to 4.7.2, the server told TuxRGB about every colour it had just
/// received (see OpenRGB patch 0010), on a connection TuxRGB only read every
/// five seconds, once the start-up detection was over (45 s): with that many
/// LEDs it was full before, and every light froze for a second.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn thousands_of_leds_are_never_late() {
    const DEVICES: usize = 8;
    const LEDS: usize = 750;
    use_test_token();
    log();
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-many-{}", std::process::id()));
    let dir = tmp.join("openrgb");
    std::fs::create_dir_all(&dir).unwrap();
    let devices: Vec<String> = (0..DEVICES)
        .map(|n| {
            format!(
                r#"{{ "DeviceName": "Strip {n}", "DeviceType": "led_strip", "DeviceDescription": "",
                    "DeviceLocation": "{n}", "DeviceVersion": "", "DeviceSerial": "{n}",
                    "DeviceZones": [ {{ "name": "Zone", "type": "linear", "leds_min": {LEDS},
                    "leds_max": {LEDS}, "leds_count": {LEDS} }} ] }}"#
            )
        })
        .collect();
    let json = format!(
        r#"{{ "DebugDevices": {{ "CustomDevices": [ {} ] }} }}"#,
        devices.join(", ")
    );
    std::fs::write(dir.join("OpenRGB.json"), json).unwrap();
    let busy = busy_ports();
    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let thread =
        tuxrgb_openrgb::bridge::spawn_thread(embedded(&tmp), frame_rx, cmd_rx, ev_tx).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut devices = Vec::new();
    while Instant::now() < deadline && devices.len() < DEVICES {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(2), ev_rx.recv()).await
        {
            devices = d;
        }
    }
    assert_eq!(devices.len(), DEVICES);
    let ids: Vec<u32> = devices.iter().map(|d| d.id).collect();
    let port = (6743..6760)
        .find(|p| !busy.contains(p) && tuxrgb_openrgb::server::port_is_open(*p))
        .expect("port");

    // The colour of the devices says when it was made.
    let start = Instant::now();
    let now = move || start.elapsed().as_millis() as u32;
    let engine = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(16));
        for seq in 1.. {
            tick.tick().await;
            let [r, g, b, _] = now().to_le_bytes();
            let device = |id: &u32| DeviceFrame {
                id: *id,
                colors: vec![Rgb::new(r, g, b); LEDS],
            };
            let frame = Frame {
                seq,
                devices: ids.iter().map(device).collect(),
                level: 1.0,
                backdrop: None,
            };
            if frame_tx.send(Arc::new(frame)).is_err() {
                break;
            }
        }
    });
    let reader =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("reader");
    let mut latest = 0;
    while start.elapsed() < Duration::from_secs(60) {
        let held = reader.get_all_controllers().await.unwrap();
        let read = now();
        for c in held.iter() {
            let x = c.colors()[LEDS - 1];
            latest = latest.max(read - u32::from_le_bytes([x.r, x.g, x.b, 0]));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!("{} LEDs: at most {latest} ms late", DEVICES * LEDS);
    engine.abort();
    let _ = cmd_tx.send(BridgeCommand::Shutdown { turn_off: false });
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(latest < 500, "{latest} ms late");
}

/// In front of `server`: one of its controllers takes `takes` for each write
/// (its acknowledges come that much later). Counts the updates sent to each
/// controller.
fn slow_one_down(
    server: u16,
    slow: u32,
    takes: Duration,
) -> (
    u16,
    Arc<std::sync::Mutex<std::collections::BTreeMap<u32, u32>>>,
) {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    const ACK: u32 = 10;
    const UPDATE_LEDS: u32 = 1050;
    /// A packet: its controller, its kind, all of it.
    fn packet(from: &mut TcpStream) -> std::io::Result<(u32, u32, Vec<u8>)> {
        let mut all = vec![0u8; 16];
        from.read_exact(&mut all)?;
        let word = |i: usize| u32::from_le_bytes(all[i..i + 4].try_into().unwrap());
        let (id, kind, size) = (word(4), word(8), word(12) as usize);
        all.resize(16 + size, 0);
        from.read_exact(&mut all[16..])?;
        Ok((id, kind, all))
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let counts = Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new()));
    let counted = counts.clone();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let mut server = TcpStream::connect(("127.0.0.1", server)).unwrap();
            let _ = (client.set_nodelay(true), server.set_nodelay(true));
            let (mut answers, back) = (server.try_clone().unwrap(), client.try_clone().unwrap());
            let counted = counted.clone();
            std::thread::spawn(move || {
                while let Ok((id, kind, all)) = packet(&mut client) {
                    if kind == UPDATE_LEDS {
                        *counted.lock().unwrap().entry(id).or_insert(0) += 1;
                    }
                    if server.write_all(&all).is_err() {
                        break;
                    }
                }
                let _ = server.shutdown(Shutdown::Both);
            });
            std::thread::spawn(move || {
                let back = Arc::new(std::sync::Mutex::new(back));
                while let Ok((id, kind, all)) = packet(&mut answers) {
                    let back = back.clone();
                    let send = move || back.lock().unwrap().write_all(&all);
                    if kind == ACK && id == slow {
                        std::thread::spawn(move || {
                            std::thread::sleep(takes);
                            let _ = send();
                        });
                    } else if send().is_err() {
                        break;
                    }
                }
                let _ = back.lock().unwrap().shutdown(Shutdown::Both);
            });
        }
    });
    (port, counts)
}

/// One slow device (memory on its bus, a keyboard with many packets…): the
/// others get every image, it goes on as fast as it can, and ends on the last
/// colours.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn a_slow_device_holds_nobody_back() {
    use_test_token();
    log();
    let found = tuxrgb_openrgb::locate::find_openrgb().expect("TUXRGB_OPENRGB");
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-slow-{}", std::process::id()));
    let dir = tmp.join("openrgb");
    debug_config(&dir);
    let port = tuxrgb_openrgb::server::pick_port(6790);
    let log_path = tmp.join("server.log");
    let mut server = tuxrgb_openrgb::server::EmbeddedServer::spawn_with(
        &found.path,
        port,
        &dir,
        &log_path,
        None,
    )
    .expect("server starts");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !tuxrgb_openrgb::server::port_is_open(port) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let reader =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("reader");
    let mut ids = Vec::new();
    while ids.len() < 4 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let known = reader.get_all_controllers().await.unwrap();
        ids = known.iter().map(|c| c.id() as u32).collect();
    }
    let slow = ids[1];
    let takes = Duration::from_millis(25);
    let (proxy, counts) = slow_one_down(port, slow, takes);
    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        mode: ServerMode::External {
            host: "127.0.0.1".into(),
            port: proxy,
        },
        log_path: tmp.join("unused.log"),
        ..embedded(&tmp)
    };
    let thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx).unwrap();
    let mut devices = Vec::new();
    while devices.len() < 4 {
        match tokio::time::timeout(Duration::from_secs(30), ev_rx.recv()).await {
            Ok(Some(BridgeEvent::Devices(d))) => devices = d,
            Ok(Some(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let before = counts.lock().unwrap().clone();
    let started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_micros(16_667));
    const IMAGES: u32 = 240;
    let colour = |n: u32| Rgb::new((n % 256) as u8, (n / 256) as u8 + 1, 7);
    for n in 1..=IMAGES {
        tick.tick().await;
        frame_tx.send_replace(Arc::new(Frame {
            seq: u64::from(n),
            devices: devices
                .iter()
                .map(|d| DeviceFrame {
                    id: d.id,
                    colors: vec![colour(n); d.led_count],
                })
                .collect(),
            level: 1.0,
            backdrop: None,
        }));
    }
    let lasted = started.elapsed();
    tokio::time::sleep(takes * 4).await;
    let after = counts.lock().unwrap().clone();
    let updates: Vec<(u32, u32)> = after
        .iter()
        .map(|(id, n)| (*id, n - before.get(id).unwrap_or(&0)))
        .collect();
    eprintln!("{IMAGES} images in {lasted:?}: {updates:?}");
    let could = (lasted.as_secs_f32() / takes.as_secs_f32()) as u32;
    for (id, n) in updates {
        if id == slow {
            // (It can only start again once its last write is over.)
            assert!((could * 7 / 10..=could + 2).contains(&n), "{n} of {could}");
        } else {
            assert!(n >= IMAGES * 9 / 10, "{n} images of {IMAGES} for {id}");
        }
    }
    // Everybody ends on the last image, the slow one too.
    let last = colour(IMAGES);
    for c in reader.get_all_controllers().await.unwrap().iter() {
        let there = |x: &openrgb2::Color| (x.r, x.g, x.b) == (last.r, last.g, last.b);
        assert!(c.colors().iter().all(there), "{}", c.name());
    }
    let _ = cmd_tx.send(BridgeCommand::Shutdown { turn_off: true });
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
    server.stop(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// In front of `server`: makes it an OpenRGB of before, whose version of the
/// SDK is the fifth (no acknowledges, no list of ids). Only the number each
/// side gives when they meet has to change.
fn pretend_to_be_older(server: u16) -> u16 {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    /// Everything from one side to the other; the first packet says the
    /// version (16 bytes of header, then the number).
    fn relay(mut from: TcpStream, mut to: TcpStream) {
        let mut first = [0u8; 20];
        if from.read_exact(&mut first).is_ok() {
            assert_eq!(first[8..12], 40u32.to_le_bytes(), "the version comes first");
            first[16..].copy_from_slice(&5u32.to_le_bytes());
            if to.write_all(&first).is_ok() {
                let _ = std::io::copy(&mut from, &mut to);
            }
        }
        let _ = to.shutdown(Shutdown::Both);
        let _ = from.shutdown(Shutdown::Both);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let server = TcpStream::connect(("127.0.0.1", server)).unwrap();
            let back = (server.try_clone().unwrap(), client.try_clone().unwrap());
            std::thread::spawn(move || relay(client, server));
            std::thread::spawn(move || relay(back.0, back.1));
        }
    });
    port
}

/// Someone's own OpenRGB, older than TuxRGB's: every LED gets its colour,
/// a slider that moves ends on its last value, and a blackout is one.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn an_older_server_gets_the_colours_too() {
    use_test_token();
    log();
    let found = tuxrgb_openrgb::locate::find_openrgb().expect("TUXRGB_OPENRGB");
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-older-{}", std::process::id()));
    let dir = tmp.join("openrgb");
    debug_config(&dir);
    let port = tuxrgb_openrgb::server::pick_port(6790);
    let mut server = tuxrgb_openrgb::server::EmbeddedServer::spawn_with(
        &found.path,
        port,
        &dir,
        &tmp.join("server.log"),
        None,
    )
    .expect("server starts");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !tuxrgb_openrgb::server::port_is_open(port) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        mode: ServerMode::External {
            host: "127.0.0.1".into(),
            port: pretend_to_be_older(port),
        },
        log_path: tmp.join("unused.log"),
        ..embedded(&tmp)
    };
    let _thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
        .expect("bridge thread");
    let deadline = Instant::now() + Duration::from_secs(60);
    let (mut devices, mut spoken) = (Vec::new(), 0);
    while Instant::now() < deadline && devices.len() < 4 {
        match tokio::time::timeout(Duration::from_secs(2), ev_rx.recv()).await {
            Ok(Some(BridgeEvent::Devices(d))) => devices = d,
            Ok(Some(BridgeEvent::Status(BridgeStatus::Connected { protocol, .. }))) => {
                spoken = protocol;
            }
            _ => {}
        }
    }
    assert_eq!((devices.len(), spoken), (4, 5));
    let reader =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("reader");
    // Each LED its own colour, many times over: the last ones stay.
    let colour = |step: usize, id: u32, led: usize| {
        Rgb::new(step as u8, (id as usize * 40 + 1) as u8, (led * 7) as u8)
    };
    for step in 1..=60 {
        frame_tx.send_replace(Arc::new(Frame {
            seq: step as u64,
            devices: devices
                .iter()
                .map(|d| DeviceFrame {
                    id: d.id,
                    colors: (0..d.led_count)
                        .map(|led| colour(step, d.id, led))
                        .collect(),
                })
                .collect(),
            level: 1.0,
            backdrop: None,
        }));
        tokio::time::sleep(Duration::from_millis(16)).await;
    }
    tokio::time::sleep(Duration::from_millis(700)).await;
    let held = reader.get_all_controllers().await.unwrap();
    // (Numbered from zero there, whatever the ids of the newer versions.)
    for (device, c) in devices.iter().zip(held.iter()) {
        assert_eq!((c.name(), c.num_leds()), (&*device.name, device.led_count));
        for (led, x) in c.colors().iter().enumerate() {
            let want = colour(60, device.id, led);
            assert_eq!((x.r, x.g, x.b), (want.r, want.g, want.b), "{}", c.name());
        }
    }
    let done = Arc::new(tokio::sync::Notify::new());
    cmd_tx
        .send(BridgeCommand::Blackout(Some(done.clone())))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), done.notified())
        .await
        .expect("dark in time");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let held = reader.get_all_controllers().await.unwrap();
    for c in held.iter() {
        let lit = c.colors().iter().any(|x| (x.r, x.g, x.b) != (0, 0, 0));
        assert!(!lit, "{} is lit", c.name());
    }
    drop((cmd_tx, frame_tx));
    server.stop(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// TuxRGB's own server (4.6.2, OpenRGB patch 0007) talks only to clients
/// that send its token first: none, a wrong one or another first packet
/// and the connection is closed before anything is answered.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary built with TuxRGB's patches (TUXRGB_OPENRGB)"]
async fn the_embedded_server_talks_only_to_tuxrgb() {
    use_test_token();
    let found = tuxrgb_openrgb::locate::find_openrgb().expect("TUXRGB_OPENRGB");
    let tmp = std::env::temp_dir().join(format!("tuxrgb-token-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    let _ = busy_ports();
    let port = tuxrgb_openrgb::server::pick_port(6795);
    let mut server = tuxrgb_openrgb::server::EmbeddedServer::spawn(
        &found.path,
        port,
        &tmp.join("openrgb"),
        &tmp.join("openrgb.log"),
    )
    .expect("server starts");
    assert_eq!(server.token.as_deref(), Some(TEST_TOKEN));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !tuxrgb_openrgb::server::port_is_open(port) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = ("127.0.0.1", port);
    let refused = |r: Result<openrgb2::OpenRgbClient, openrgb2::OpenRgbError>, what: &str| {
        assert!(r.is_err(), "{what}: the server must refuse");
    };
    refused(
        openrgb2::OpenRgbClient::connect_to(addr, 6).await,
        "no token",
    );
    refused(
        openrgb2::OpenRgbClient::connect_to_with_token(
            addr,
            6,
            Some("wrongTokenWrongToken0123456789ab"),
        )
        .await,
        "wrong token",
    );
    refused(
        openrgb2::OpenRgbClient::connect_to_with_token(addr, 6, Some(&TEST_TOKEN[..20])).await,
        "partial token",
    );
    assert!(
        openrgb2::LedPipe::connect(addr, "intruder").await.is_err(),
        "the colour connection needs it too"
    );
    // With the token: the whole protocol, on both connections.
    let mut client = openrgb2::OpenRgbClient::connect_to_with_token(addr, 6, Some(TEST_TOKEN))
        .await
        .expect("TuxRGB connects");
    assert_eq!(client.get_protocol_version(), 6);
    let group = client.get_all_controllers().await.expect("controllers");
    assert!(group.iter().count() >= 4, "the debug devices");
    let pipe = openrgb2::LedPipe::connect_with_token(addr, "TuxRGB", Some(TEST_TOKEN))
        .await
        .expect("colour connection");
    drop(pipe);
    let log = std::fs::read_to_string(tmp.join("openrgb.log")).unwrap_or_default();
    assert!(
        log.contains("Only clients with TuxRGB's token are accepted"),
        "{log}"
    );
    assert!(log.contains("refused"), "{log}");
    assert!(!log.contains(TEST_TOKEN), "the token is never logged");
    server.stop(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(tmp);
}

/// Start after start, the lights must come at once: the first questions are
/// asked while the server still looks for its devices. `TUXRGB_STARTS` sets
/// how many (6 by default).
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn every_start_finds_the_devices_at_once() {
    use_test_token();
    log();
    let starts: usize = std::env::var("TUXRGB_STARTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-starts-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    let mut slowest = Duration::ZERO;
    let mut lost = 0;
    for n in 0..starts {
        busy_ports();
        let (_frames, frame_rx) = watch::channel(Arc::new(Frame::default()));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
        let config = BridgeConfig {
            calibration: Default::default(),
            ..embedded(&tmp)
        };
        let start = Instant::now();
        let thread = tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx)
            .expect("bridge thread");
        let mut found = 0;
        while found < 4 && start.elapsed() < Duration::from_secs(30) {
            match tokio::time::timeout(Duration::from_secs(1), ev_rx.recv()).await {
                Ok(Some(BridgeEvent::Devices(d))) => found = d.len(),
                Ok(Some(BridgeEvent::Status(BridgeStatus::Reconnecting(why)))) => {
                    lost += 1;
                    eprintln!("start {n}: {why} after {:?}", start.elapsed());
                }
                Ok(Some(_)) | Err(_) => {}
                Ok(None) => panic!("bridge stopped"),
            }
        }
        assert_eq!(found, 4, "start {n}");
        slowest = slowest.max(start.elapsed());
        let _ = cmd_tx.send(BridgeCommand::Shutdown { turn_off: false });
        let _ = tokio::task::spawn_blocking(move || thread.join()).await;
    }
    eprintln!("{starts} starts: slowest {slowest:?}, {lost} lost session(s)");
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(lost, 0, "a first session was lost");
}

/// Every colour update must be acknowledged at once, whatever the moment it
/// reaches the server: one that is missed leaves its device frozen (20 s,
/// until TuxRGB gives up on the session). `TUXRGB_UPDATES` sets how many
/// per controller (3000 by default); better under load.
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn every_update_is_acknowledged() {
    use_test_token();
    let updates: usize = std::env::var("TUXRGB_UPDATES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-acks-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    let busy = busy_ports();
    let (_frames, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        calibration: Default::default(),
        ..embedded(&tmp)
    };
    let thread =
        tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx).expect("bridge");
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut found = 0;
    while found < 4 && Instant::now() < deadline {
        if let Ok(Some(BridgeEvent::Devices(d))) =
            tokio::time::timeout(Duration::from_secs(1), ev_rx.recv()).await
        {
            found = d.len();
        }
    }
    let port = (6743..6760)
        .find(|p| !busy.contains(p) && tuxrgb_openrgb::server::port_is_open(*p))
        .expect("server port");
    let client =
        openrgb2::OpenRgbClient::connect_to_with_token(("127.0.0.1", port), 6, Some(TEST_TOKEN))
            .await
            .expect("client");
    let controllers = client.get_all_controllers().await.expect("controllers");
    let sizes: Vec<(u32, usize)> = controllers
        .iter()
        .map(|c| (c.id() as u32, c.num_leds()))
        .collect();
    // Gone: a client that does not read what it is told (every update of
    // every controller) blocks the server for everyone.
    drop(controllers);
    drop(client);
    let mut pipe =
        openrgb2::LedPipe::connect_with_token(("127.0.0.1", port), "acks", Some(TEST_TOKEN))
            .await
            .expect("pipe");
    let mut slowest = Duration::ZERO;
    let mut missed = 0;
    for n in 0..updates {
        let c = (n % 256) as u8;
        let sent = Instant::now();
        let send = async |pipe: &mut openrgb2::LedPipe| {
            for (id, leds) in &sizes {
                let colors = vec![openrgb2::Color { r: c, g: 0, b: 0 }; *leds];
                pipe.queue_leds(*id, &colors).expect("colours");
            }
            pipe.flush().await.expect("send");
        };
        send(&mut pipe).await;
        let mut left = sizes.len();
        while left > 0 {
            match tokio::time::timeout(Duration::from_secs(2), pipe.next_ack()).await {
                Ok(ack) => {
                    assert!(ack.expect("ack").ok);
                    left -= 1;
                }
                Err(_) => {
                    missed += left;
                    eprintln!("update {n}: {left} controller(s) never answered");
                    // The next update wakes them up: two answers then.
                    send(&mut pipe).await;
                    left += sizes.len();
                }
            }
        }
        slowest = slowest.max(sent.elapsed());
    }
    eprintln!("{updates} updates of 4 controllers: slowest {slowest:?}, {missed} missed");
    let _ = cmd_tx.send(BridgeCommand::Shutdown { turn_off: false });
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(missed, 0, "updates missed by the server");
}

/// New detections while colours keep coming: each one ends every
/// controller's thread and starts new ones, and a thread that misses the
/// order to end freezes the server for good. `TUXRGB_RESCANS` sets how many
/// (40 by default).
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn detections_while_colours_flow_never_freeze_the_server() {
    use_test_token();
    let rescans: usize = std::env::var("TUXRGB_RESCANS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-rescans-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    busy_ports();
    // The server alone: TuxRGB itself sends nothing during a detection.
    let mut server = tuxrgb_openrgb::server::EmbeddedServer::spawn(
        &tuxrgb_openrgb::locate::find_openrgb()
            .expect("OpenRGB")
            .path,
        6743,
        &tmp.join("openrgb"),
        &tmp.join("server.log"),
    )
    .expect("server");
    let addr = ("127.0.0.1", server.port);
    let connect = || async {
        for _ in 0..100 {
            let c = tokio::time::timeout(
                Duration::from_secs(2),
                openrgb2::OpenRgbClient::connect_to_with_token(addr, 6, Some(TEST_TOKEN)),
            )
            .await;
            if let Ok(Ok(c)) = c {
                return Some(c);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        None
    };
    assert!(connect().await.is_some(), "server not ready");

    // Colours for every controller id there can be, all the time.
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = stop.clone();
    let flood = tokio::spawn(async move {
        let mut sent = 0u64;
        while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
            let Ok(mut pipe) =
                openrgb2::LedPipe::connect_with_token(addr, "flood", Some(TEST_TOKEN)).await
            else {
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            };
            let colors = vec![openrgb2::Color { r: 9, g: 0, b: 0 }; 11];
            for _ in 0..500 {
                for id in 0..400u32 {
                    if pipe.queue_leds(id, &colors).is_err() || pipe.flush().await.is_err() {
                        break;
                    }
                    sent += 1;
                }
                // Read the acknowledges, or the server would wait for us.
                while let Ok(Ok(_)) =
                    tokio::time::timeout(Duration::from_millis(5), pipe.next_ack()).await
                {
                }
                if stopped.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
            }
        }
        sent
    });
    let mut frozen = None;
    for n in 0..rescans {
        let round = async {
            let client = connect().await?;
            client.rescan_devices().await.ok()?;
            Some(())
        };
        if !matches!(
            tokio::time::timeout(Duration::from_secs(15), round).await,
            Ok(Some(()))
        ) {
            frozen = Some(n);
            break;
        }
        assert!(server.is_running(), "the server died at detection {n}");
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let sent = flood.await.unwrap_or(0);
    eprintln!("{rescans} detections, {sent} updates meanwhile, frozen: {frozen:?}");
    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(frozen, None, "the server froze");
}

/// The computer is turned off (or TuxRGB quits) while the devices are being
/// looked for – the seconds after a resume, for one –: nothing stays lit. A
/// simulated strip says what it was sent last, a simulated Nanoleaf that
/// takes its time makes every detection long. `TUXRGB_NIGHTS` sets how many
/// times (7 by default, one for each moment).
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn a_shutdown_during_a_detection_leaves_nothing_lit() {
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use_test_token();
    let nights: usize = std::env::var("TUXRGB_NIGHTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7);
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-nights-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    busy_ports();
    let stop = Arc::new(AtomicBool::new(false));
    // The brightest byte of the last packet: 0 when the strip is dark.
    let strip = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    strip
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let port = strip.local_addr().unwrap().port();
    let light = Arc::new(AtomicU8::new(0));
    {
        let (light, stop) = (light.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !stop.load(Ordering::Relaxed) {
                if let Ok(n) = strip.recv(&mut buf)
                    && n > 10
                {
                    light.store(*buf[10..n].iter().max().unwrap(), Ordering::SeqCst);
                }
            }
        });
    }
    /// How long a detection waits for the Nanoleaf, and what may be added.
    const SLOW: Duration = Duration::from_millis(1500);
    const LATE: Duration = Duration::from_millis(500);
    let slow = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let slow_port = slow.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in slow.incoming() {
            std::thread::sleep(SLOW);
            drop(s);
        }
    });

    let (frame_tx, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let config = BridgeConfig {
        network: {
            use tuxrgb_openrgb::network::NanoleafLight;
            use tuxrgb_openrgb::{NetLight, WledLight};
            let mut n = tuxrgb_openrgb::NetworkLights::default();
            n.add(NetLight::Wled(WledLight {
                name: "Strip".into(),
                host: "127.0.0.1".into(),
                port,
                leds: 30,
            }));
            n.add(NetLight::Nanoleaf(NanoleafLight {
                host: "127.0.0.1".into(),
                port: slow_port,
                token: "0123456789abcdef".into(),
                name: "Slow".into(),
            }));
            n
        },
        calibration: Default::default(),
        ..embedded(&tmp)
    };
    let thread =
        tuxrgb_openrgb::bridge::spawn_thread(config, frame_rx, cmd_rx, ev_tx).expect("bridge");
    // TuxRGB's engine: whatever is connected is red.
    tokio::spawn(async move {
        let mut seq = 0;
        while let Some(e) = ev_rx.recv().await {
            if let BridgeEvent::Devices(list) = e {
                seq += 1;
                frame_tx.send_replace(Arc::new(Frame {
                    seq,
                    devices: list
                        .iter()
                        .map(|d| DeviceFrame {
                            id: d.id,
                            colors: vec![Rgb::new(255, 0, 0); d.led_count],
                        })
                        .collect(),
                    level: 1.0,
                    backdrop: None,
                }));
            }
        }
    });
    let lit = async |what: &str| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while light.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "never lit: {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    lit("start").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    for n in 0..nights {
        let moment = [0, 40, 300, 1000, 1700, 2200, 2700][n % 7];
        cmd_tx.send(BridgeCommand::Rescan).unwrap();
        tokio::time::sleep(Duration::from_millis(moment)).await;
        let told = Arc::new(tokio::sync::Notify::new());
        let asked = Instant::now();
        cmd_tx
            .send(BridgeCommand::Blackout(Some(told.clone())))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(8), told.notified())
            .await
            .unwrap_or_else(|_| panic!("never confirmed ({moment} ms)"));
        // As soon as it is over, not at the next look at the list.
        let took = asked.elapsed();
        eprintln!("{moment} ms after the start of a detection: dark in {took:?}");
        let end = Duration::from_millis(moment) + took;
        assert!(took < LATE || end < SLOW + LATE, "{moment} ms: {took:?}");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(light.load(Ordering::SeqCst), 0, "still lit ({moment} ms)");
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(light.load(Ordering::SeqCst), 0, "lit again ({moment} ms)");
        cmd_tx.send(BridgeCommand::Reapply).unwrap();
        lit("resume").await;
    }
    // TuxRGB is told to stop in the middle of one.
    cmd_tx.send(BridgeCommand::Rescan).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let asked = Instant::now();
    cmd_tx
        .send(BridgeCommand::Shutdown { turn_off: true })
        .unwrap();
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
    eprintln!("stopped in {:?}", asked.elapsed());
    tokio::time::sleep(Duration::from_millis(100)).await;
    stop.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(light.load(Ordering::SeqCst), 0, "still lit after the end");
}

/// The computer is turned off just after it was turned on: the system hears
/// that all is dark once no more devices can come, not at the next look at
/// the list, a second later (4.7.3).
#[tokio::test(flavor = "current_thread")]
#[ignore = "needs an OpenRGB binary (TUXRGB_OPENRGB)"]
async fn a_shutdown_just_after_a_start_is_not_held_back() {
    use_test_token();
    let tmp = std::env::temp_dir().join(format!("tuxrgb-e2e-early-{}", std::process::id()));
    debug_config(&tmp.join("openrgb"));
    busy_ports();
    let (_frames, frame_rx) = watch::channel(Arc::new(Frame::default()));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let thread = tuxrgb_openrgb::bridge::spawn_thread(embedded(&tmp), frame_rx, cmd_rx, ev_tx)
        .expect("bridge");
    let connected = async {
        while let Some(e) = ev_rx.recv().await {
            if matches!(&e, BridgeEvent::Status(s) if s.is_connected()) {
                return;
            }
        }
        panic!("the bridge has ended");
    };
    tokio::time::timeout(Duration::from_secs(20), connected)
        .await
        .expect("connected");
    tokio::time::sleep(Duration::from_millis(900)).await;
    let told = Arc::new(tokio::sync::Notify::new());
    let asked = Instant::now();
    cmd_tx
        .send(BridgeCommand::Blackout(Some(told.clone())))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), told.notified())
        .await
        .expect("confirmed");
    let took = asked.elapsed();
    cmd_tx
        .send(BridgeCommand::Shutdown { turn_off: true })
        .unwrap();
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
    let _ = std::fs::remove_dir_all(&tmp);
    eprintln!("dark in {took:?}");
    assert!(took < Duration::from_millis(500), "{took:?}");
}
