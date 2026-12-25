//! Developer tool: every page saved as a picture (`--screenshot-tour`), see
//! [`crate::tour`] for the list of stops.

use super::*;

impl App {
    pub(super) fn on_tour_step(&mut self, i: usize) -> Task<Message> {
        let Some(stop) = crate::tour::stops().get(i) else {
            // Last check (4.6.2): the memory with the window open,
            // then once it is closed into the tray (`TrimMemory`
            // logs it and ends the tour).
            if let (Some(id), Some(rss)) = (self.window, crate::memory::resident()) {
                tracing::info!(mib = rss >> 20, "tour: memory with the window open");
                self.tray_available = true;
                return window::close(id);
            }
            return iced::exit();
        };
        if self.tour_frozen {
            // Resume from where the animations were held.
            self.tour_frozen = false;
            self.last_tick = None;
        }
        self.config_dirty = false;
        if stop.starts_with("m-") {
            match *stop {
                "m-page-out" => {
                    let _ = self.update(Message::Navigate(Page::Effects));
                }
                "m-picker-open" => {
                    let _ = self.update(Message::OpenPicker(EffectKind::GradientWave, "color_a"));
                }
                "m-effect-swap" => {
                    let _ = self.update(Message::SelectEffect(EffectKind::Aurora));
                }
                "m-dialog-in" => {
                    let _ = self.update(Message::ShowLicense(Some(License::Mit)));
                }
                "m-dialog-out" => {
                    let _ = self.update(Message::ShowLicense(None));
                }
                "m-snackbar" => {
                    let _ = self.snackbar("Configuration enregistrée");
                }
                "m-page-out2" => {
                    self.wizard = None;
                    let _ = self.update(Message::Navigate(Page::Settings));
                }
                "m-wizard" => {
                    self.wizard = Some(Wizard::new(WizardStep::Welcome, false));
                }
                "m-style-out" => {
                    let other = match self.config.appearance.style {
                        UiStyle::Material => UiStyle::Glass,
                        UiStyle::Glass => UiStyle::Material,
                    };
                    let _ = self.update(Message::SetUiStyle(other));
                }
                "m-glass-clear" => {
                    let t = if self.config.appearance.glass_transparency > 0.75 {
                        0.0
                    } else {
                        1.0
                    };
                    let _ = self.update(Message::SetGlassTransparency(t));
                }
                _ => {}
            }
            let delay = crate::tour::motion_delay(stop);
            return later(Duration::from_millis(delay), Message::TourShootNow(i));
        }
        match *stop {
            "onboarding" => {}
            "onboarding-access" => {
                // Hardware access, with the choice about the RAM.
                if let Some(w) = &mut self.wizard {
                    w.step = WizardStep::Access;
                }
            }
            "onboarding-game" => {
                // The end of the same step: the game mode (4.0.1).
                if let Some(w) = &mut self.wizard {
                    w.step = WizardStep::Access;
                }
                return Task::batch([
                    Task::perform(tokio::time::sleep(Duration::from_millis(700)), |()| ()).then(
                        |()| {
                            iced::widget::operation::snap_to(
                                ui::onboarding::SCROLL_ID,
                                iced::widget::scrollable::RelativeOffset { x: 0.0, y: 1.0 },
                            )
                        },
                    ),
                    later(Duration::from_millis(1800), Message::TourShoot(i)),
                ]);
            }
            "onboarding-devices" => {
                // The devices found, the board's fans in one click,
                // and the RAM that wants a restart.
                self.config.smbus_lighting = true;
                if let Some(w) = &mut self.wizard {
                    w.step = WizardStep::Devices;
                    w.fan_leds = 16;
                    w.answer = Some(DevicesAnswer::MissingRam);
                }
            }
            "onboarding-colors" => {
                // The white balance step, the RAM sticks being set.
                self.config.smbus_lighting = false;
                if let Some(w) = &mut self.wizard {
                    w.step = WizardStep::Colors;
                }
                self.select_white(Some(WhiteItem::Ram));
            }
            "whats-new" => {
                // 4.2: the card shown after an update.
                self.select_white(None);
                self.wizard = None;
                self.whats_new = true;
                let _ = self.update(Message::Navigate(Page::Home));
            }
            "home" => {
                self.select_white(None);
                self.wizard = None;
                self.whats_new = false;
                let _ = self.update(Message::Navigate(Page::Home));
            }
            "home-amoled" => {
                // The AMOLED theme (3.6), on the same home page.
                self.tour_theme = Some(self.config.appearance.theme);
                self.config.appearance.theme = ThemeMode::Amoled;
                self.retheme();
            }
            "effects" => {
                // Back to the theme of the other pictures.
                if self.config.appearance.theme == ThemeMode::Amoled {
                    self.config.appearance.theme =
                        self.tour_theme.take().unwrap_or(ThemeMode::System);
                    self.retheme();
                }
                let _ = self.update(Message::Navigate(Page::Effects));
            }
            "effects-picker" => {
                self.select_effect(EffectKind::GradientWave);
                self.picker = Some((EffectKind::GradientWave, "color_a"));
                self.hex_input = self
                    .config
                    .params
                    .color(EffectKind::GradientWave, "color_a")
                    .to_hex();
            }
            "effects-palette" => {
                self.picker = None;
                self.select_effect(EffectKind::Aurora);
                self.config.params.set(
                    EffectKind::Aurora,
                    tuxrgb_core::effects::SYSTEM_PALETTE_KEY,
                    ParamValue::Toggle(true),
                );
                self.push_params();
            }
            "effects-monitor" => {
                self.select_effect(EffectKind::HardwareMonitor);
            }
            "effects-cover" => {
                // 4.7: a player, if there is one, answers and its
                // cover is read.
                self.select_effect(EffectKind::CoverArt);
                return later(Duration::from_millis(3500), Message::TourShoot(i));
            }
            "effects-ai-create" => {
                // The model switched on, a description typed.
                if crate::ai::install().is_ok() {
                    self.ai.installed = true;
                }
                self.select_effect(EffectKind::RainbowWave);
                self.ai.creating = true;
                self.ai.prompt =
                    crate::i18n::t("des étoiles dorées sur une vague bleu nuit qui respire")
                        .to_owned();
            }
            "effects-ai" => {
                // Three effects made, the first playing (made here
                // without waiting: the tour shoots on a timer).
                for prompt in [
                    "rouge statique qui respire",
                    "pluie cyan sur un plasma violet",
                    self.ai.prompt.clone().as_str(),
                ] {
                    let prompt = crate::i18n::t(prompt).to_owned();
                    let result = crate::ai::generate(&prompt, 0).map_err(|e| e.to_string());
                    let _ = self.update(Message::AiGenerated {
                        prompt,
                        replace: None,
                        result,
                    });
                }
            }
            "effects-ai-layers" => {
                // 4.3: the layers of the composition, at the end of
                // its settings.
                return Task::batch([
                    iced::widget::operation::snap_to(
                        ui::effects::PANEL_SCROLL_ID,
                        iced::widget::scrollable::RelativeOffset::END,
                    ),
                    later(Duration::from_millis(1500), Message::TourShoot(i)),
                ]);
            }
            "devices" => {
                // The list beside the whole canvas.
                self.picker = None;
                self.select_effect(EffectKind::RainbowWave);
                let _ = self.update(Message::Navigate(Page::Devices));
                self.selected_device = None;
                self.selected_segment = None;
                self.device_tab = DeviceTab::Lighting;
                // 4.1: the second RAM stick dimmed on its own.
                if let Some(key) = self
                    .scene
                    .devices
                    .iter()
                    .filter(|d| d.info.kind == tuxrgb_core::DeviceKind::Dram)
                    .nth(1)
                    .map(|d| d.info.key.clone())
                {
                    let _ = self.update(Message::SetDeviceBrightness(key, 0.4));
                }
                self.canvas_cache.clear();
            }
            "devices-zones" => {
                // Per-fan lighting on the first device's ARGB header:
                // three fans, the second red, the third off.
                let target = self.scene.devices.iter().enumerate().find_map(|(i, d)| {
                    d.info
                        .zones
                        .iter()
                        .position(|z| z.resizable() && z.led_count >= 3)
                        .map(|zi| (i, d.info.key.clone(), zi))
                });
                if let Some((index, key, zi)) = target {
                    self.selected_device = Some(index);
                    let _ = self.update(Message::SetDeviceBrightness(key.clone(), 0.7));
                    {
                        let _ = self.update(Message::SetZoneParts(key.clone(), zi, 3));
                        let _ = self.update(Message::SetPartLighting(
                            key.clone(),
                            zi,
                            1,
                            PartLighting::Color {
                                color: Rgb::new(255, 40, 40),
                            },
                        ));
                        let _ =
                            self.update(Message::SetPartLighting(key, zi, 2, PartLighting::Off));
                    }
                }
                self.canvas_cache.clear();
            }
            "devices-headers" => {
                // The same device's connectors: LEDs plugged into
                // its ARGB header, fans on it.
                self.device_tab = DeviceTab::Headers;
            }
            "devices-fans" => {
                // The fans of that header are canvas items: the
                // third one moved on its own and turned a quarter,
                // the second selected.
                self.device_tab = DeviceTab::Layout;
                if let Some(i) = self.selected_device
                    && self.scene.devices[i].segments.len() >= 3
                {
                    let _ = self.update(Message::CanvasSelect(Some(Target::segment(i, 2))));
                    let _ = self.update(Message::CanvasMove(
                        Target::segment(i, 2),
                        Placement::new(0.40, 0.06, 0.07, 0.125),
                    ));
                    let _ = self.update(Message::CanvasDragEnd);
                    // Any angle (3.1): a fan mounted at a slant,
                    // selected (its rotation knob shows).
                    let _ = self.update(Message::SetRotation(30.0));
                }
                self.canvas_cache.clear();
            }
            "devices-own" => {
                // The first fan of that header plays its own
                // effect (a comet) while the others follow the
                // global one; its settings are open.
                self.device_tab = DeviceTab::Lighting;
                if let Some(i) = self.selected_device
                    && let Some(s) = self.scene.devices[i].segments.first()
                {
                    let key = self.scene.devices[i].info.key.clone();
                    let zone = s.zone;
                    let _ = self.update(Message::SetOwnEffect(
                        key.clone(),
                        zone,
                        0,
                        EffectKind::Comet,
                    ));
                    let _ = self.update(Message::CanvasSelect(Some(Target::segment(i, 0))));
                    self.own_editor = Some((key, zone, 0));
                }
                self.canvas_cache.clear();
            }
            "devices-hardware" => {
                // A keyboard left to its own effect.
                self.device_tab = DeviceTab::Lighting;
                if let Some((i, key, mode)) =
                    self.scene.devices.iter().enumerate().find_map(|(i, d)| {
                        (d.info.kind == tuxrgb_core::DeviceKind::Keyboard)
                            .then(|| d.info.hardware_modes.get(1).cloned())
                            .flatten()
                            .map(|m| (i, d.info.key.clone(), m))
                    })
                {
                    let _ = self.update(Message::SetHardwareMode(key, Some(mode)));
                    let _ = self.update(Message::CanvasSelect(Some(Target::device(i))));
                }
                self.canvas_cache.clear();
            }
            "devices-channels" => {
                // 4.0: the board's zones as items of their own, its
                // ARGB header (and the fans on it) moved to the front
                // of the case, upright, selected.
                self.own_editor = None;
                self.device_tab = DeviceTab::Layout;
                if let Some(i) = self
                    .scene
                    .devices
                    .iter()
                    .position(|d| d.info.kind == tuxrgb_core::DeviceKind::Motherboard)
                {
                    let key = self.scene.devices[i].info.key.clone();
                    let _ = self.update(Message::SetSeparateChannels(key, true));
                    self.selected_device = Some(i);
                    let header = self.scene.devices[i].segments.iter().position(|s| {
                        s.channel && self.scene.devices[i].info.zones[s.zone].resizable()
                    });
                    if let Some(c) = header {
                        let t = Target::segment(i, c);
                        let _ = self.update(Message::CanvasSelect(Some(t)));
                        // Same size, upright at the front of the case.
                        let band = self.scene.devices[i].segments[c].placement;
                        let _ = self.update(Message::CanvasMove(
                            t,
                            Placement::new(
                                0.90 - band.w * 0.5,
                                0.50 - band.h * 0.5,
                                band.w,
                                band.h,
                            )
                            .with_rotation(90.0),
                        ));
                        let _ = self.update(Message::CanvasDragEnd);
                    }
                }
                self.canvas_cache.clear();
            }
            "devices-leds" => {
                // The keyboard back to TuxRGB, painted key by key:
                // the letters keep following the effect.
                if let Some(key) = self
                    .scene
                    .devices
                    .iter()
                    .find(|d| d.info.kind == tuxrgb_core::DeviceKind::Keyboard)
                    .map(|d| d.info.key.clone())
                {
                    let _ = self.update(Message::SetHardwareMode(key.clone(), None));
                    let _ = self.update(Message::OpenLedEditor(Some(key.clone())));
                    let groups = self
                        .scene
                        .devices
                        .iter()
                        .find(|d| d.info.key == key)
                        .map(|d| {
                            crate::ui::led_editor::groups(&d.info, self.config.key_labels.azerty())
                        })
                        .unwrap_or_default();
                    let t = crate::i18n::t;
                    for (name, color) in [
                        (t("Modificateurs"), Rgb::new(235, 235, 255)),
                        (t("Pavé numérique"), Rgb::new(150, 60, 255)),
                        ("F1–F12", Rgb::new(255, 140, 0)),
                        (t("Flèches"), Rgb::new(0, 220, 160)),
                        ("ZQSD", Rgb::new(255, 30, 60)),
                        ("WASD", Rgb::new(255, 30, 60)),
                    ] {
                        if let Some((_, leds)) = groups.iter().find(|(n, _)| n == name) {
                            self.led_brush = color;
                            let _ = self.update(Message::LedPaint(leds.clone()));
                        }
                    }
                }
            }
            "displays" => {
                // The demo displays: the AIO screen with two values,
                // the digital display alternating.
                let _ = self.update(Message::OpenLedEditor(None));
                let _ = self.update(Message::Navigate(Page::Displays));
            }
            "controllers" => {
                // The demo controllers: Xbox (USB, driven by TuxRGB,
                // its light at 70 %), DualSense, Switch Pro.
                let _ = self.update(Message::Navigate(Page::Controllers));
                let key = "045e:0b12".to_owned();
                let _ = self.update(Message::ControllerDrive(key.clone(), true));
                let _ = self.update(Message::ControllerButton(key, 0.7));
            }
            "controllers-end" => {
                // The Switch Pro Controller: HOME light up, player
                // lights 1 and 4 on.
                let key = "057e:2009/98:b6:e9:12:34:56".to_owned();
                let _ = self.update(Message::ControllerButton(key.clone(), 0.6));
                let _ = self.update(Message::ControllerPlayer(key, 4));
                return Task::batch([
                    iced::widget::operation::snap_to(
                        ui::controllers::SCROLL_ID,
                        iced::widget::scrollable::RelativeOffset::END,
                    ),
                    later(Duration::from_millis(1800), Message::TourShoot(i)),
                ]);
            }
            "fans" => {
                // The virtual fans: the first on a curve, the
                // second at a fixed speed, the others left alone.
                let _ = self.update(Message::Navigate(Page::Fans));
                let _ = self.update(Message::FanMode(
                    "demo-it8689-fan1".into(),
                    crate::fans::FanMode::Curve,
                ));
                let _ = self.update(Message::FanMode(
                    "demo-it8689-fan2".into(),
                    crate::fans::FanMode::Fixed,
                ));
                let _ = self.update(Message::FanFixed("demo-it8689-fan2".into(), 40));
            }
            "settings" => {
                let _ = self.update(Message::OpenSettings(SettingsSection::Appearance));
            }
            "settings-led" => {
                // The LED colour correction, right under Apparence,
                // the graphics card being set.
                let gpu = self
                    .white_devices()
                    .into_iter()
                    .find(|d| d.kind == tuxrgb_core::DeviceKind::Gpu)
                    .map(|d| WhiteItem::Device(d.key.clone()));
                self.select_white(gpu);
                return Task::batch([
                    self.update(Message::OpenSettings(SettingsSection::LedColors)),
                    later(Duration::from_millis(1800), Message::TourShoot(i)),
                ]);
            }
            "settings-hardware" => {
                // Hardware access and the prudence on the memory bus.
                self.select_white(None);
                return Task::batch([
                    self.update(Message::OpenSettings(SettingsSection::Hardware)),
                    later(Duration::from_millis(1800), Message::TourShoot(i)),
                ]);
            }
            "settings-network" => {
                self.select_white(None);
                // Lights of several brands added, more found by a
                // search (a Nanoleaf waiting to be paired).
                if self.config.network.is_empty() {
                    use tuxrgb_openrgb::network::{GoveeLight, HueBridge};
                    self.config
                        .network
                        .add(NetLight::Wled(tuxrgb_openrgb::WledLight {
                            name: "Étagère".into(),
                            host: "192.168.1.40".into(),
                            port: tuxrgb_openrgb::network::DDP_PORT,
                            leds: 144,
                        }));
                    self.config.network.add(NetLight::Hue(HueBridge {
                        host: "192.168.1.2".into(),
                        mac: "ec:b5:fa:00:00:01".into(),
                        name: "Hue Bridge".into(),
                        username: "demo".into(),
                        clientkey: "demo".into(),
                        entertainment: true,
                    }));
                    self.config.network.add(NetLight::Govee(GoveeLight {
                        host: "192.168.1.44".into(),
                        model: "H6199".into(),
                    }));
                    self.config
                        .network
                        .add(NetLight::Wiz(tuxrgb_openrgb::WizLight {
                            host: "192.168.1.41".into(),
                            warm_white: false,
                        }));
                }
                {
                    use tuxrgb_openrgb::network::{LifxLight, NanoleafLight};
                    self.net.found = vec![
                        NetLight::Nanoleaf(NanoleafLight {
                            host: "192.168.1.45".into(),
                            port: tuxrgb_openrgb::network::NANOLEAF_PORT,
                            token: String::new(),
                            name: "Shapes 4F2A".into(),
                        }),
                        NetLight::Lifx(LifxLight {
                            host: "192.168.1.46".into(),
                            name: "Beam".into(),
                            multizone: true,
                            extended_multizone: true,
                        }),
                    ];
                }
                self.net.searched = true;
                self.net.brand = Brand::Elgato;
                self.net.host = "192.168.1.48".into();
                return Task::batch([
                    self.update(Message::OpenSettings(SettingsSection::Network)),
                    later(Duration::from_millis(1800), Message::TourShoot(i)),
                ]);
            }
            "settings-updates" => {
                // A newer version on offer, as after a check.
                let mut next = crate::update::current_version();
                next.patch += 1;
                self.update = crate::update::State::Available(crate::update::Release {
                    version: next.to_string(),
                    page: format!("{}/releases/latest", crate::update::REPO_URL),
                    asset: Some(crate::update::Asset {
                        name: String::new(),
                        url: String::new(),
                        size: 0,
                    }),
                    checksum: None,
                });
                return Task::batch([
                    self.update(Message::OpenSettings(SettingsSection::Updates)),
                    later(Duration::from_millis(1800), Message::TourShoot(i)),
                ]);
            }
            "settings-ai" => {
                // 4.2: the model switched on, three effects made.
                return Task::batch([
                    self.update(Message::OpenSettings(SettingsSection::Ai)),
                    later(Duration::from_millis(1800), Message::TourShoot(i)),
                ]);
            }
            "credits" => {
                self.settings_view = SettingsView::Credits;
            }
            _ => {}
        }
        later(Duration::from_millis(1800), Message::TourShoot(i))
    }

    pub(super) fn on_tour_shoot(&mut self, i: usize) -> Task<Message> {
        match self.window {
            _ if self.is_animating() => {
                tracing::info!(
                    nav = ?self.nav.iter().map(crate::theme::motion::Spring::value).collect::<Vec<_>>(),
                    transition = self.transition_t,
                    "tour: still animating, waiting"
                );
                later(Duration::from_millis(400), Message::TourShoot(i))
            }
            Some(id) => window::screenshot(id).map(move |s| Message::TourSaved(i, s)),
            None => iced::exit(),
        }
    }

    pub(super) fn on_tour_saved(&mut self, i: usize, shot: window::Screenshot) -> Task<Message> {
        if let Some(dir) = &crate::args().screenshot_tour {
            let _ = std::fs::create_dir_all(dir);
            let path = dir.join(format!("{:02}-{}.png", i + 1, crate::tour::stops()[i]));
            match crate::tour::write_png(&path, shot.size.width, shot.size.height, &shot.rgba) {
                Ok(()) => tracing::info!("screenshot saved: {}", path.display()),
                Err(e) => tracing::warn!("screenshot failed: {e}"),
            }
        }
        Task::done(Message::TourStep(i + 1))
    }
}
