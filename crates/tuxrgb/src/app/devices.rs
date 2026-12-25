//! Devices: the canvas, zones and fans, the LED editor, effects of their
//! own.

use super::*;

impl App {
    /// Arrival of a device (`0` just detected → `1` settled).
    /// Arrival of a device: (opacity, growth), both 1 once arrived; the
    /// growth overshoots a little on the way.
    pub fn device_appear(&self, key: &DeviceKey) -> (f32, f32) {
        use crate::theme::motion::{scaled, step_response};
        self.device_seen.get(key).map_or((1.0, 1.0), |t| {
            let e = scaled(t.elapsed().as_secs_f32());
            (step_response(e, APPEAR_FADE), step_response(e, APPEAR_GROW))
        })
    }

    pub(super) fn devices_appearing(&self) -> bool {
        use crate::theme::motion::{scaled, settle_time};
        let end = settle_time(APPEAR_FADE, 0.002).max(settle_time(APPEAR_GROW, 0.005));
        self.device_seen
            .values()
            .any(|t| scaled(t.elapsed().as_secs_f32()) < end)
    }

    /// Empty addressable zones of real devices: (device name, zone index).
    pub fn unsized_zones(&self) -> Vec<(String, usize)> {
        self.devices
            .iter()
            .flat_map(|d| {
                d.zones
                    .iter()
                    .enumerate()
                    .filter(|(_, z)| z.needs_size())
                    .map(|(i, _)| (d.display_name().to_owned(), i))
            })
            .collect()
    }

    /// Re-applies the ARGB zone sizes saved in config.json that OpenRGB does
    /// not report (its own configuration was reset or lost).
    pub(super) fn restore_zone_sizes(&mut self) {
        let mut list = Vec::new();
        for saved in &self.config.zone_sizes {
            let Some(d) = self.devices.iter().find(|d| d.key == saved.device) else {
                continue;
            };
            let Some(z) = d.zones.get(saved.zone) else {
                continue;
            };
            // Once per zone and session: a size OpenRGB refuses must not
            // turn into a resize / reload loop.
            if z.resizable()
                && z.name == saved.name
                && z.led_count != saved.leds
                && self
                    .restore_attempted
                    .insert((saved.device.clone(), saved.zone))
            {
                list.push(ZoneResize {
                    device: saved.device.clone(),
                    zone: saved.zone,
                    leds: saved.leds.clamp(z.leds_min, z.leds_max),
                });
            }
        }
        if !list.is_empty()
            && let Some(s) = &self.services
        {
            tracing::info!(count = list.len(), "restoring saved ARGB zone sizes");
            s.bridge(BridgeCommand::ResizeZones(list));
        }
    }

    /// Zone `zone` of the real device `key` (resizable zones editor).
    /// The device (as detected, or from the demo rig) with this key.
    pub(super) fn device_info(&self, key: &DeviceKey) -> Option<DeviceInfo> {
        self.scene
            .devices
            .iter()
            .find(|d| d.info.key == *key)
            .map(|d| d.info.clone())
    }

    /// What a part of a zone shows. `zone == usize::MAX`: the whole device,
    /// `None` when its zones / fans differ.
    pub(super) fn part_value(
        &self,
        device: &DeviceKey,
        zone: usize,
        part: usize,
    ) -> Option<PartLighting> {
        let lighting = self.config.lighting.get(device);
        if zone != usize::MAX {
            return Some(
                lighting
                    .and_then(|l| l.get(&zone))
                    .map(|z| z.part(part))
                    .unwrap_or_default(),
            );
        }
        let info = self.device_info(device)?;
        let mut seen: Option<PartLighting> = None;
        let none = tuxrgb_core::lighting::ZoneLighting::default();
        for (zi, z) in info.zones.iter().enumerate() {
            let zl = lighting.and_then(|l| l.get(&zi)).unwrap_or(&none);
            for p in 0..tuxrgb_core::lighting::parts_of(z, Some(zl)) {
                let v = zl.part_ref(p);
                match &seen {
                    None => seen = Some(v.clone()),
                    Some(s) if s != v => return None,
                    _ => {}
                }
            }
        }
        Some(seen.unwrap_or_default())
    }

    /// Lighting of a device changed: drop what is back to the default,
    /// give the scene the new settings, the engine crossfades to them.
    pub(super) fn store_lighting(&mut self, device: &DeviceKey) {
        if let Some(l) = self.config.lighting.get_mut(device) {
            l.retain(|_, z| !z.is_default());
            if l.is_empty() {
                self.config.lighting.remove(device);
            }
        }
        let separated = self.separated_devices();
        self.scene
            .set_lighting(&self.config.lighting, &self.config.layout, &separated);
        if self.selected_target().is_none_or(|t| t.segment.is_none()) {
            self.selected_segment = None;
        }
        self.canvas_cache.clear();
        self.push_scene();
        // An own effect may need the microphone, the screen or the sensors.
        self.push_capture();
        self.mark_dirty();
    }

    /// Devices whose channels are separate canvas items (the user's choice,
    /// else [`tuxrgb_core::layout::channels_by_default`]).
    pub fn separated_devices(&self) -> std::collections::BTreeSet<DeviceKey> {
        self.scene
            .devices
            .iter()
            .filter(|d| self.channels_separated(&d.info))
            .map(|d| d.info.key.clone())
            .collect()
    }

    pub fn channels_separated(&self, info: &tuxrgb_core::DeviceInfo) -> bool {
        self.config
            .canvas_channels
            .get(&info.key)
            .copied()
            .unwrap_or_else(|| tuxrgb_core::layout::channels_by_default(info))
    }

    pub fn zone_info(&self, key: &DeviceKey, zone: usize) -> Option<tuxrgb_core::ZoneInfo> {
        self.devices
            .iter()
            .find(|d| d.key == *key)
            .and_then(|d| d.zones.get(zone).cloned())
    }

    pub(super) fn push_scene(&self) {
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetScene(Arc::new(EngineScene::from_scene(
                &self.scene,
            ))));
        }
        // The devices (and their ids) may have changed under the white test.
        if self.white_item.is_some() {
            self.push_white_test();
        }
    }

    /// LEDs painted or cleared on one device: the engine shows it at once.
    pub(super) fn push_paint(&mut self, key: &DeviceKey) {
        let paint = self.config.led_paint.get(key).cloned().unwrap_or_default();
        for d in self.scene.devices.iter_mut().filter(|d| d.info.key == *key) {
            d.paint = paint.clone();
        }
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetPaintedScene(Arc::new(
                EngineScene::from_scene(&self.scene),
            )));
        }
    }

    /// Real devices if any, otherwise the demo rig (preview only).
    pub(super) fn rebuild_scene(&mut self) {
        // The selection follows its device (indices shift when a device is
        // plugged in or removed).
        let selected_key = self
            .selected_device
            .and_then(|i| self.scene.devices.get(i))
            .map(|d| d.info.key.clone());
        let selected_fan = self
            .selected_target()
            .and_then(|t| self.scene.key_of(t))
            .filter(|_| self.selected_segment.is_some())
            .cloned();
        let real = !self.devices.is_empty();
        let mut source: Vec<DeviceInfo> = if real {
            self.devices.clone()
        } else if self.config.show_demo_devices {
            demo_devices()
        } else {
            Vec::new()
        };
        // Demo rig: the hardware effects chosen are only pretended.
        for d in source.iter_mut().filter(|d| d.is_virtual) {
            d.hardware_mode = self
                .config
                .hardware_modes
                .get(&d.key)
                .filter(|m| d.hardware_modes.contains(m))
                .cloned();
        }
        self.using_demo = !real && !source.is_empty();
        self.scene = Scene::build(&source, &self.config.layout, &self.config.disabled_devices);
        let separated = self.separated_devices();
        self.scene
            .set_lighting(&self.config.lighting, &self.config.layout, &separated);
        self.scene.set_paint(&self.config.led_paint);
        let now = Instant::now();
        for d in &self.scene.devices {
            self.device_seen.entry(d.info.key.clone()).or_insert(now);
        }
        self.selected_device =
            selected_key.and_then(|key| self.scene.devices.iter().position(|d| d.info.key == key));
        self.selected_segment = selected_fan.and_then(|key| {
            self.selected_device.and_then(|i| {
                self.scene.devices[i]
                    .segments
                    .iter()
                    .position(|s| s.key == key)
            })
        });
        self.canvas_cache.clear();
        self.push_scene();
        self.push_suspended();
        // Devices with an effect of their own may have come or gone.
        self.push_capture();
        // Demo displays come with the demo setup.
        self.push_displays();
    }

    /// The canvas item selected (device, or one of its fans).
    pub fn selected_target(&self) -> Option<Target> {
        let device = self.selected_device?;
        let d = self.scene.devices.get(device)?;
        Some(Target {
            device,
            segment: self.selected_segment.filter(|s| *s < d.segments.len()),
        })
    }

    /// Moves / turns / resizes the selected item and remembers it.
    pub(super) fn place_selected(&mut self, make: impl FnOnce(Placement) -> Placement) {
        let Some(t) = self.selected_target() else {
            return;
        };
        let Some(current) = self.scene.placement_of(t) else {
            return;
        };
        self.scene.set_target_placement(t, make(current));
        if let (Some(key), Some(p)) = (self.scene.key_of(t).cloned(), self.scene.placement_of(t)) {
            self.config.layout.insert(key, p);
        }
        self.canvas_cache.clear();
        self.push_scene();
        self.mark_dirty();
    }

    pub(super) fn on_canvas_select(&mut self, t: Option<Target>) -> Task<Message> {
        let device = t.map(|t| t.device);
        let segment = t.and_then(|t| t.segment);
        if self.selected_device != device || self.selected_segment != segment {
            // The settings of another device's own effect close.
            let picked = device
                .and_then(|i| self.scene.devices.get(i))
                .map(|d| d.info.key.clone());
            if self
                .own_editor
                .as_ref()
                .is_some_and(|(k, _, _)| Some(k) != picked.as_ref())
            {
                self.own_editor = None;
                self.own_picker = None;
            }
            self.selected_device = device;
            self.selected_segment = segment;
            self.canvas_cache.clear();
        }
        Task::none()
    }

    pub(super) fn on_canvas_drag_end(&mut self) -> Task<Message> {
        for d in &self.scene.devices {
            self.config.layout.insert(d.info.key.clone(), d.placement);
            // Fans moved on their own keep their place; the others
            // stay with their device.
            for s in d.segments.iter().filter(|s| s.pinned) {
                self.config.layout.insert(s.key.clone(), s.placement);
            }
        }
        self.push_scene();
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_resize_selected(&mut self, scale: f32) -> Task<Message> {
        let Some(t) = self.selected_target() else {
            return Task::none();
        };
        let Some(d) = self.scene.devices.get(t.device) else {
            return Task::none();
        };
        // A fan's reference size: a cooler's ring; a channel's: its
        // band in the device.
        let base = match t.segment.and_then(|s| d.segments.get(s)) {
            Some(s) if s.channel => {
                tuxrgb_core::layout::channel_size(&d.info, s.zone, &d.placement)
                    .unwrap_or_else(|| d.info.kind.default_size())
            }
            Some(_) => tuxrgb_core::DeviceKind::Cooler.default_size(),
            None => d.info.kind.default_size(),
        };
        self.place_selected(|current| {
            // The rectangle before the turn: the kind's own shape.
            let (w, h) = base;
            let (cx, cy) = current.center();
            let (w, h) = ((w * scale).clamp(0.02, 1.0), (h * scale).clamp(0.02, 1.0));
            Placement {
                x: cx - w * 0.5,
                y: cy - h * 0.5,
                w,
                h,
                ..current
            }
        });
        Task::none()
    }

    pub(super) fn on_set_separate_channels(&mut self, key: DeviceKey, on: bool) -> Task<Message> {
        let default = self
            .scene
            .devices
            .iter()
            .find(|d| d.info.key == key)
            .map(|d| tuxrgb_core::layout::channels_by_default(&d.info));
        if default == Some(on) {
            self.config.canvas_channels.remove(&key);
        } else {
            self.config.canvas_channels.insert(key.clone(), on);
        }
        // The device stays selected (its channels may be gone).
        self.selected_segment = None;
        self.store_lighting(&key);
        Task::none()
    }

    pub(super) fn on_toggle_hidden(&mut self, key: DeviceKey) -> Task<Message> {
        if !self.config.hidden_on_canvas.remove(&key) {
            self.config.hidden_on_canvas.insert(key.clone());
        }
        // Showing a device shows its fans too.
        if !self.config.hidden_on_canvas.contains(&key) {
            self.config
                .hidden_on_canvas
                .retain(|k| !tuxrgb_core::layout::is_segment_of(k, &key));
        }
        self.canvas_cache.clear();
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_set_device_brightness(&mut self, key: DeviceKey, b: f32) -> Task<Message> {
        let b = if b.is_finite() {
            b.clamp(0.0, 1.0)
        } else {
            1.0
        };
        // Snaps to 100 % at the top: no "99 %" left by a drag.
        if b >= 0.995 {
            self.config.device_brightness.remove(&key);
        } else {
            self.config.device_brightness.insert(key, b);
        }
        self.mark_dirty();
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::SetDeviceBrightness(
                self.config.device_brightness.clone(),
            ));
        }
        self.canvas_cache.clear();
        Task::none()
    }

    pub(super) fn on_set_hardware_mode(
        &mut self,
        key: DeviceKey,
        mode: Option<String>,
    ) -> Task<Message> {
        match mode {
            Some(m) => {
                self.config.hardware_modes.insert(key.clone(), m);
            }
            None => {
                self.config.hardware_modes.remove(&key);
            }
        }
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::SetHardwareModes(
                self.config.hardware_modes.clone(),
            ));
        }
        // Real devices: the bridge reports the mode once applied.
        if self.using_demo || self.devices.is_empty() {
            self.rebuild_scene();
        }
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_toggle_device(&mut self, key: DeviceKey, enabled: bool) -> Task<Message> {
        if enabled {
            self.config.disabled_devices.remove(&key);
        } else {
            self.config.disabled_devices.insert(key);
        }
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::SetDisabled(
                self.config.disabled_devices.clone(),
            ));
        }
        self.rebuild_scene();
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_set_part_lighting(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
        value: PartLighting,
    ) -> Task<Message> {
        // The "whole device" row (its picker included).
        if zone == usize::MAX {
            return self.update(Message::SetDeviceLighting(device, value));
        }
        let entry = self.config.lighting.entry(device.clone()).or_default();
        let z = entry.entry(zone).or_default();
        z.set_part(part, value);
        self.store_lighting(&device);
        Task::none()
    }

    pub(super) fn on_set_zone_parts(
        &mut self,
        device: DeviceKey,
        zone: usize,
        parts: usize,
    ) -> Task<Message> {
        let leds = self
            .device_info(&device)
            .and_then(|d| d.zones.get(zone).map(|z| z.led_count))
            .unwrap_or(1)
            .max(1);
        let parts = parts.clamp(1, tuxrgb_core::lighting::MAX_PARTS.min(leds));
        let entry = self.config.lighting.entry(device.clone()).or_default();
        let z = entry.entry(zone).or_default();
        z.parts = parts;
        z.sizes.clear();
        z.lighting.truncate(parts);
        // Places of fans that no longer exist.
        for gone in parts..tuxrgb_core::lighting::MAX_PARTS {
            let key = tuxrgb_core::layout::segment_key(&device, zone, gone);
            self.config.layout.remove(&key);
            self.config.hidden_on_canvas.remove(&key);
        }
        if self.selected_segment.is_some() {
            self.selected_segment = None;
        }
        if let Some((d, zi, p)) = &self.part_picker
            && *d == device
            && *zi == zone
            && *p >= parts
        {
            self.part_picker = None;
        }
        self.store_lighting(&device);
        Task::none()
    }

    pub(super) fn on_set_part_size(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
        leds: usize,
    ) -> Task<Message> {
        let Some(info) = self.device_info(&device) else {
            return Task::none();
        };
        let Some(z) = info.zones.get(zone) else {
            return Task::none();
        };
        let current = self.config.lighting.get(&device).and_then(|l| l.get(&zone));
        let sizes = tuxrgb_core::lighting::part_sizes(z, current);
        if let Some(sizes) = tuxrgb_core::lighting::resize_part(&sizes, part, leds) {
            let entry = self.config.lighting.entry(device.clone()).or_default();
            let zl = entry.entry(zone).or_default();
            zl.parts = sizes.len();
            zl.sizes = sizes;
            self.store_lighting(&device);
        }
        Task::none()
    }

    pub(super) fn on_set_device_lighting(
        &mut self,
        device: DeviceKey,
        value: PartLighting,
    ) -> Task<Message> {
        let Some(info) = self.device_info(&device) else {
            return Task::none();
        };
        let entry = self.config.lighting.entry(device.clone()).or_default();
        for (zi, zone) in info.zones.iter().enumerate() {
            let z = entry.entry(zi).or_default();
            for part in 0..tuxrgb_core::lighting::parts_of(zone, Some(z)) {
                z.set_part(part, value.clone());
            }
        }
        self.store_lighting(&device);
        Task::none()
    }

    pub(super) fn on_identify_part(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
    ) -> Task<Message> {
        if let Some(info) = self.device_info(&device) {
            let leds = tuxrgb_core::lighting::part_leds(
                &info,
                self.config.lighting.get(&device),
                zone,
                part,
            );
            if let Some(s) = &self.services
                && !leds.is_empty()
            {
                s.engine(EngineCommand::IdentifyLeds {
                    device: info.id,
                    leds,
                });
            }
        }
        Task::none()
    }

    pub(super) fn on_identify_zone(&mut self, device: DeviceKey, zone: usize) -> Task<Message> {
        if let Some(info) = self.device_info(&device)
            && let Some(z) = info.zones.get(zone)
            && z.led_count > 0
            && let Some(s) = &self.services
        {
            let start = tuxrgb_core::lighting::zone_start(&info, zone);
            s.engine(EngineCommand::IdentifyLeds {
                device: info.id,
                leds: start..start + z.led_count,
            });
        }
        Task::none()
    }

    pub(super) fn on_set_own_effect(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
        kind: EffectKind,
    ) -> Task<Message> {
        // Settings already tried on this part are kept; an effect
        // new to it starts from the global settings of that effect.
        let mut params = match self.part_value(&device, zone, part) {
            Some(PartLighting::Own { params, .. }) => params,
            _ => tuxrgb_core::EffectParams::default(),
        };
        if !params.0.contains_key(&kind)
            && let Some(global) = self.config.params.0.get(&kind)
        {
            params.0.insert(kind, global.clone());
        }
        self.part_picker = None;
        self.own_picker = None;
        self.own_editor = Some((device.clone(), zone, part));
        self.update(Message::SetPartLighting(
            device,
            zone,
            part,
            PartLighting::Own {
                effect: kind,
                params,
            },
        ))
    }

    pub(super) fn on_set_own_param(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
        key: &'static str,
        value: ParamValue,
    ) -> Task<Message> {
        let Some(PartLighting::Own { effect, mut params }) = self.part_value(&device, zone, part)
        else {
            return Task::none();
        };
        if params.value(effect, key) == value {
            return Task::none();
        }
        params.set(effect, key, value);
        self.update(Message::SetPartLighting(
            device,
            zone,
            part,
            PartLighting::Own { effect, params },
        ))
    }

    pub(super) fn on_follow_global_everywhere(&mut self) -> Task<Message> {
        let devices: Vec<DeviceKey> = self.config.lighting.keys().cloned().collect();
        for l in self.config.lighting.values_mut() {
            for z in l.values_mut() {
                z.lighting.clear();
            }
        }
        self.own_editor = None;
        self.own_picker = None;
        self.part_picker = None;
        for d in devices {
            self.store_lighting(&d);
        }
        self.snackbar("Tout le setup suit l'effet global")
    }

    pub(super) fn on_open_own_editor(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
    ) -> Task<Message> {
        let target = Some((device, zone, part));
        self.own_picker = None;
        self.part_picker = None;
        self.own_editor = if self.own_editor == target {
            None
        } else {
            target
        };
        Task::none()
    }

    pub(super) fn on_open_own_picker(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
        key: &'static str,
    ) -> Task<Message> {
        let target = Some((device.clone(), zone, part, key));
        self.picker = None;
        self.part_picker = None;
        if self.own_picker == target {
            self.own_picker = None;
        } else {
            if let Some(PartLighting::Own { effect, params }) = self.part_value(&device, zone, part)
            {
                self.hex_input = params.color(effect, key).to_hex();
            }
            self.own_picker = target;
        }
        Task::none()
    }

    pub(super) fn on_open_part_picker(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
    ) -> Task<Message> {
        let target = Some((device.clone(), zone, part));
        self.picker = None;
        self.own_picker = None;
        if self.part_picker == target {
            self.part_picker = None;
        } else {
            let current = self.part_value(&device, zone, part);
            let color = match current {
                Some(PartLighting::Color { color }) => color,
                _ => self.desktop_accent(),
            };
            self.hex_input = color.to_hex();
            self.part_picker = target;
            if !matches!(current, Some(PartLighting::Color { .. })) {
                return self.update(Message::SetPartLighting(
                    device,
                    zone,
                    part,
                    PartLighting::Color { color },
                ));
            }
        }
        Task::none()
    }

    pub(super) fn on_led_paint(&mut self, leds: Vec<usize>) -> Task<Message> {
        let Some(key) = self.led_editor.clone() else {
            return Task::none();
        };
        let color = match self.led_tool {
            crate::ui::led_editor::LedTool::Paint => Some(self.led_brush),
            crate::ui::led_editor::LedTool::Effect => None,
        };
        let entry = self.config.led_paint.entry(key.clone()).or_default();
        let mut changed = entry.apply(leds, color);
        // Painting shows what is painted.
        if color.is_some() && !entry.enabled {
            entry.enabled = true;
            changed = true;
        }
        if entry.colors.is_empty() && entry.enabled {
            self.config.led_paint.remove(&key);
        }
        if changed {
            self.push_paint(&key);
            self.mark_dirty();
        }
        Task::none()
    }

    pub(super) fn on_set_led_paint_enabled(&mut self, on: bool) -> Task<Message> {
        let Some(key) = self.led_editor.clone() else {
            return Task::none();
        };
        self.config
            .led_paint
            .entry(key.clone())
            .or_default()
            .enabled = on;
        self.push_paint(&key);
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_clear_led_paint(&mut self) -> Task<Message> {
        let Some(key) = self.led_editor.clone() else {
            return Task::none();
        };
        if self.config.led_paint.remove(&key).is_some() {
            self.push_paint(&key);
            self.mark_dirty();
        }
        Task::none()
    }

    pub(super) fn on_toggle_led_picker(&mut self) -> Task<Message> {
        self.led_picker = !self.led_picker;
        if self.led_picker {
            self.led_picker_shown = true;
            self.picker = None;
            self.part_picker = None;
            self.own_picker = None;
            self.hex_input = self.led_brush.to_hex();
        }
        Task::none()
    }

    pub(super) fn on_zone_size_step(
        &mut self,
        key: DeviceKey,
        zone: usize,
        delta: i64,
    ) -> Task<Message> {
        let Some(z) = self.zone_info(&key, zone) else {
            return Task::none();
        };
        let current = self
            .zone_edits
            .get(&(key.clone(), zone))
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(z.led_count as i64);
        let next = current
            .saturating_add(delta)
            .clamp(z.leds_min as i64, z.leds_max as i64);
        self.zone_edits.insert((key, zone), next.to_string());
        Task::none()
    }

    pub(super) fn on_apply_zone_size(&mut self, key: DeviceKey, zone: usize) -> Task<Message> {
        let Some(z) = self.zone_info(&key, zone) else {
            return Task::none();
        };
        let Some(leds) = self
            .zone_edits
            .get(&(key.clone(), zone))
            .and_then(|v| v.parse::<usize>().ok())
        else {
            return Task::none();
        };
        let leds = leds.clamp(z.leds_min, z.leds_max);
        self.zone_edits.remove(&(key.clone(), zone));
        self.config.set_zone_size(&key, zone, &z.name, leds);
        let _ = self.config.save();
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::ResizeZones(vec![ZoneResize {
                device: key,
                zone,
                leds,
            }]));
        }
        self.snackbar(trf!("{} : {} LED – enregistré", z.name, leds))
    }

    pub(super) fn on_auto_configure_zones(&mut self) -> Task<Message> {
        let mut list = Vec::new();
        for d in &self.devices {
            for (zi, z) in d.zones.iter().enumerate() {
                if z.needs_size() {
                    let leds = DEFAULT_ARGB_LEDS.clamp(z.leds_min.max(1), z.leds_max);
                    list.push((d.key.clone(), zi, z.name.clone(), leds));
                }
            }
        }
        if list.is_empty() {
            return Task::none();
        }
        let n = list.len();
        let mut resizes = Vec::with_capacity(n);
        for (key, zi, name, leds) in list {
            self.config.set_zone_size(&key, zi, &name, leds);
            resizes.push(ZoneResize {
                device: key,
                zone: zi,
                leds,
            });
        }
        let _ = self.config.save();
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::ResizeZones(resizes));
        }
        self.snackbar(trf!(
            "{} connecteur(s) ARGB activé(s) avec {} LED – ajustable dans Appareils",
            n,
            DEFAULT_ARGB_LEDS
        ))
    }

    pub(super) fn on_show_unsized_zone(&mut self) -> Task<Message> {
        let first = self
            .scene
            .devices
            .iter()
            .position(|d| d.info.zones.iter().any(tuxrgb_core::ZoneInfo::needs_size));
        let task = self.update(Message::Navigate(Page::Devices));
        self.selected_device = first;
        self.canvas_cache.clear();
        task
    }
}
