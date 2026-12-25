//! The first-start wizard.

use super::*;

impl App {
    /// The ARGB headers of the motherboard(s), with the fans the wizard
    /// will configure on each (the user's count, else what is set already,
    /// else three).
    pub fn wizard_headers(&self) -> Vec<WizardHeader> {
        let w = self.wizard.as_ref();
        let fan_leds = w.map_or(8, |w| w.fan_leds).max(1);
        let mut out = Vec::new();
        // The demo board only for the screenshot tour.
        let tour = crate::args().screenshot_tour.is_some();
        for d in
            self.scene.devices.iter().map(|d| &d.info).filter(|d| {
                d.kind == tuxrgb_core::DeviceKind::Motherboard && (!d.is_virtual || tour)
            })
        {
            for (zi, z) in d.zones.iter().enumerate().filter(|(_, z)| z.resizable()) {
                let chosen = w.and_then(|w| w.header_fans.get(&(d.key.clone(), zi)).copied());
                let set = self
                    .config
                    .lighting
                    .get(&d.key)
                    .and_then(|l| l.get(&zi))
                    .map(|l| l.parts)
                    .filter(|p| *p >= 1 && z.led_count > 0);
                let fans = chosen.or(set).unwrap_or_else(|| {
                    if z.led_count > 0 {
                        z.led_count
                            .div_ceil(fan_leds)
                            .clamp(1, tuxrgb_core::lighting::MAX_PARTS)
                    } else {
                        3
                    }
                });
                out.push(WizardHeader {
                    device: d.key.clone(),
                    device_id: d.id,
                    zone: zi,
                    name: z.name.clone(),
                    leds: z.led_count,
                    leds_min: z.leds_min,
                    leds_max: z.leds_max,
                    fans,
                });
            }
        }
        out
    }

    pub(super) fn finish_onboarding(&mut self) {
        // A first installation: the wizard showed the essentials.
        self.config.whats_new_seen = Some(crate::whats_new::version_key());
        self.whats_new = false;
        self.mark_dirty();
        self.onboarding.completed = true;
        self.onboarding.completed_with = crate::version_label().into();
        let _ = self.onboarding.save();
        self.wizard = None;
    }

    pub(super) fn on_wizard_next(&mut self) -> Task<Message> {
        let mut task = Task::none();
        if let Some(w) = &mut self.wizard {
            w.step = match w.step {
                WizardStep::Welcome => WizardStep::Checks,
                WizardStep::Checks => WizardStep::Access,
                WizardStep::Access => WizardStep::Devices,
                WizardStep::Devices => WizardStep::Colors,
                WizardStep::Colors | WizardStep::Done => WizardStep::Done,
            };
            if w.step == WizardStep::Checks {
                task = self.diagnostics_task();
            }
        }
        self.leave_white_step();
        task
    }

    pub(super) fn on_wizard_back(&mut self) -> Task<Message> {
        if let Some(w) = &mut self.wizard {
            w.step = match w.step {
                WizardStep::Checks => WizardStep::Welcome,
                WizardStep::Access => WizardStep::Checks,
                WizardStep::Devices => WizardStep::Access,
                WizardStep::Colors => WizardStep::Devices,
                WizardStep::Done => WizardStep::Colors,
                s => s,
            };
        }
        self.leave_white_step();
        Task::none()
    }

    pub(super) fn on_wizard_configure_fans(&mut self) -> Task<Message> {
        let Some(fan_leds) = self.wizard.as_ref().map(|w| w.fan_leds) else {
            return Task::none();
        };
        let headers = self.wizard_headers();
        if headers.is_empty() {
            return Task::none();
        }
        let mut resizes = Vec::with_capacity(headers.len());
        let mut touched = Vec::new();
        for h in &headers {
            let leds = (h.fans * fan_leds).clamp(h.leds_min, h.leds_max);
            self.config.set_zone_size(&h.device, h.zone, &h.name, leds);
            resizes.push(ZoneResize {
                device: h.device.clone(),
                zone: h.zone,
                leds,
            });
            // One part per fan (one fan: the whole header).
            let z = self
                .config
                .lighting
                .entry(h.device.clone())
                .or_default()
                .entry(h.zone)
                .or_default();
            z.parts = h.fans.max(1);
            z.sizes.clear();
            z.lighting.truncate(z.parts);
            for gone in z.parts..tuxrgb_core::lighting::MAX_PARTS {
                let key = tuxrgb_core::layout::segment_key(&h.device, h.zone, gone);
                self.config.layout.remove(&key);
                self.config.hidden_on_canvas.remove(&key);
            }
            if !touched.contains(&h.device) {
                touched.push(h.device.clone());
            }
        }
        let _ = self.config.save();
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::ResizeZones(resizes));
        }
        for key in &touched {
            self.store_lighting(key);
        }
        if let Some(w) = &mut self.wizard {
            w.fans_done = true;
        }
        let fans: usize = headers.iter().map(|h| h.fans).sum();
        self.snackbar(trf!(
            "{} ventilateur(s) sur {} connecteur(s) : réglés et séparés sur le canevas",
            fans,
            headers.len()
        ))
    }

    pub(super) fn on_wizard_devices_answer(
        &mut self,
        answer: Option<DevicesAnswer>,
    ) -> Task<Message> {
        if let Some(w) = &mut self.wizard {
            w.answer = answer;
        }
        if answer == Some(DevicesAnswer::AllGood) {
            self.onboarding.resume_devices = false;
            let _ = self.onboarding.save();
            return self.update(Message::WizardNext);
        }
        Task::none()
    }

    pub(super) fn on_wizard_reboot(&mut self) -> Task<Message> {
        // Back at this step after the restart: TuxRGB starts with
        // the session and shows the wizard there.
        self.onboarding.resume_devices = true;
        let _ = self.onboarding.save();
        if let Err(e) = self.config.save_now() {
            tracing::warn!("cannot save configuration: {e}");
        }
        self.config_dirty = false;
        let autostart = if self.config.behavior.autostart {
            Task::none()
        } else {
            self.update(Message::SetAutostart(true))
        };
        Task::batch([
            autostart,
            Task::perform(crate::reboot::reboot(), |r| match r {
                Ok(()) => Message::Noop,
                Err(e) => Message::WizardRebootFailed(e),
            }),
        ])
    }

    pub(super) fn on_wizard_finish(&mut self) -> Task<Message> {
        self.select_white(None);
        let autostart = self.wizard.as_ref().map(|w| w.autostart);
        self.finish_onboarding();
        self.page = Page::Home;
        let task = match autostart {
            Some(on) if on != self.config.behavior.autostart || on => {
                self.update(Message::SetAutostart(on))
            }
            _ => Task::none(),
        };
        // Windows: administrator mode was configured in the wizard.
        #[cfg(windows)]
        if crate::win::elevation::take_pending_handover(self.window.is_some()) {
            return Task::batch([task, self.begin_quit_with(false)]);
        }
        task
    }
}
