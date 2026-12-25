//! Colours of the LEDs: gamma and white balance.

use super::*;

impl App {
    /// The LED colour correction changed: the bridge writes the colours
    /// through it, the engine keeps the brightness slider's feel.
    pub(super) fn push_led_color(&mut self) {
        self.config.led_color = self.config.led_color.sanitized();
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::SetCalibration(self.config.led_color.clone()));
            s.engine(EngineCommand::SetLedGamma(
                self.config.led_color.effective_gamma(),
            ));
        }
        self.mark_dirty();
    }

    /// The white test belongs to the white balance step of the wizard.
    pub(super) fn leave_white_step(&mut self) {
        if self
            .wizard
            .as_ref()
            .is_some_and(|w| w.step != WizardStep::Colors)
        {
            self.select_white(None);
        }
    }

    /// Starts (or stops) the white test of the white balance panel.
    pub fn select_white(&mut self, item: Option<WhiteItem>) {
        if item == self.white_item {
            return;
        }
        self.white_item = item;
        self.push_white_test();
    }

    /// The engine lights the LEDs of the item set in white (the device ids
    /// change when the engine restarts: sent again then).
    pub(super) fn push_white_test(&self) {
        let ids = self.white_item.as_ref().map(|i| self.white_ids(i));
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetTestWhite(ids));
        }
    }

    /// Devices whose white can be set: lit by TuxRGB (the demonstration
    /// setup only in the screenshot tour).
    pub fn white_devices(&self) -> Vec<&tuxrgb_core::DeviceInfo> {
        let tour = crate::args().screenshot_tour.is_some();
        self.scene
            .devices
            .iter()
            .filter(|d| {
                d.enabled
                    && d.info.controllable
                    && d.info.led_count > 0
                    && (tour || !d.info.is_virtual)
                    && !self.config.hardware_modes.contains_key(&d.info.key)
            })
            .map(|d| &d.info)
            .collect()
    }

    pub(super) fn ram_keys(&self) -> Vec<String> {
        self.white_devices()
            .into_iter()
            .filter(|d| d.kind == tuxrgb_core::DeviceKind::Dram)
            .map(|d| d.key.0.clone())
            .collect()
    }

    /// Engine ids lit by an item (`[]`: every LED).
    pub(super) fn white_ids(&self, item: &WhiteItem) -> Vec<u32> {
        let devices = self.white_devices();
        match item {
            WhiteItem::All => Vec::new(),
            WhiteItem::Ram => devices
                .iter()
                .filter(|d| d.kind == tuxrgb_core::DeviceKind::Dram)
                .map(|d| d.id)
                .collect(),
            WhiteItem::Device(k) => devices
                .iter()
                .filter(|d| d.key == *k)
                .map(|d| d.id)
                .collect(),
        }
    }

    /// Keys of the devices an item sets (none: the common white).
    pub(super) fn white_keys(&self, item: &WhiteItem) -> Vec<String> {
        match item {
            WhiteItem::All => Vec::new(),
            WhiteItem::Ram => self.ram_keys(),
            WhiteItem::Device(k) => vec![k.0.clone()],
        }
    }

    /// White of an item, and whether it is its own.
    pub fn white_of(&self, item: &WhiteItem) -> ([f32; 3], bool) {
        let c = &self.config.led_color;
        match self.white_keys(item).first() {
            None => (c.white, false),
            Some(k) => (c.white_of(k), c.devices.contains_key(k)),
        }
    }

    pub(super) fn on_white_channel(&mut self, ch: usize, v: f32) -> Task<Message> {
        let item = self.white_item.clone().unwrap_or(WhiteItem::All);
        let v = v.clamp(0.0, 1.0);
        if ch > 2 || (self.white_of(&item).0[ch] - v).abs() < 1e-3 {
            return Task::none();
        }
        let keys = self.white_keys(&item);
        let c = &mut self.config.led_color;
        // Setting a white means correcting the colours.
        c.enabled = true;
        if keys.is_empty() {
            c.white[ch] = v;
        } else {
            // Every device of the item gets the same white (the RAM
            // sticks together).
            let start = c.white_of(&keys[0]);
            for k in keys {
                c.devices.entry(k).or_insert(start)[ch] = v;
            }
        }
        self.push_led_color();
        Task::none()
    }

    pub(super) fn on_white_reset(&mut self) -> Task<Message> {
        let item = self.white_item.clone().unwrap_or(WhiteItem::All);
        let keys = self.white_keys(&item);
        let c = &mut self.config.led_color;
        if keys.is_empty() {
            c.white = tuxrgb_core::led_color::DEFAULT_WHITE;
        } else {
            for k in keys {
                c.devices.remove(&k);
            }
        }
        self.push_led_color();
        Task::none()
    }

    pub(super) fn on_white_link_ram(&mut self, on: bool) -> Task<Message> {
        let ram = self.ram_keys();
        let c = &mut self.config.led_color;
        c.link_ram = on;
        // Linked: every stick takes the white of the first one.
        if on && let Some(first) = ram.first() {
            match c.devices.get(first).copied() {
                Some(w) => {
                    for k in &ram {
                        c.devices.insert(k.clone(), w);
                    }
                }
                None => {
                    for k in &ram {
                        c.devices.remove(k);
                    }
                }
            }
        }
        // The item being set follows.
        let next = match &self.white_item {
            Some(WhiteItem::Ram) if !on => ram
                .first()
                .map(|k| WhiteItem::Device(tuxrgb_core::DeviceKey(k.clone()))),
            Some(WhiteItem::Device(k)) if on && ram.contains(&k.0) => Some(WhiteItem::Ram),
            other => other.clone(),
        };
        self.push_led_color();
        self.select_white(next);
        Task::none()
    }
}
