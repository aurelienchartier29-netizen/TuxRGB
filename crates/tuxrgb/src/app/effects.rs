//! The effect that plays: its choice, its settings, brightness, what it
//! needs captured.

use super::*;

impl App {
    /// What the effects need: the global one, and the effects of their own
    /// played by devices, zones and fans of the setup.
    pub(super) fn effect_requirements(&self) -> tuxrgb_core::effects::Requirements {
        let kind = self.config.effect;
        let mut req = kind.requirements_with(self.config.effect_params(kind));
        for d in &self.scene.devices {
            if !d.enabled || !d.info.controllable || d.info.hardware_mode.is_some() {
                continue;
            }
            for z in d.lighting.values() {
                for p in &z.lighting {
                    if let tuxrgb_core::PartLighting::Own { effect, params } = p {
                        req.merge(effect.requirements_with(params));
                    }
                }
            }
        }
        req
    }

    pub(super) fn push_capture(&self) {
        self.send_capture(false);
    }

    /// `chosen`: the effect has just been chosen, a sharing of the screen
    /// refused or stopped before may be asked for again.
    pub(super) fn send_capture(&self, chosen: bool) {
        if let Some(s) = &self.services {
            let req = self.effect_requirements();
            let on = self.effective_output();
            let displays = self.displays_sensors();
            let shader = (req.shader && on).then(|| self.shader_settings());
            // Audio-reactive custom shaders get the spectrum too.
            let shader_audio = shader
                .as_ref()
                .is_some_and(|sh| sh.source.contains("iAudio"));
            s.send(ServiceCommand::Capture(CaptureRequest {
                audio: (req.audio || shader_audio) && on,
                screen: req.screen && on,
                screen_effect: req.screen,
                chosen,
                // Windows: the fan curves follow the sensor sampler.
                hardware: (req.hardware && on)
                    || displays.is_some()
                    || (cfg!(windows) && self.config.fans.any_driven()),
                hardware_period: displays,
                shader,
                screencast_token: self.config.screencast_token.clone(),
                media: req.media && on,
                media_online: self
                    .global_params(EffectKind::CoverArt)
                    .toggle(EffectKind::CoverArt, tuxrgb_core::effects::COVER_ONLINE_KEY),
            }));
        }
    }

    /// Source and uniforms of the selected GLSL shader.
    pub(super) fn shader_settings(&self) -> tuxrgb_capture::shader::ShaderSettings {
        let kind = EffectKind::Shader;
        let preset = self.global_params(kind).choice(kind, "shader");
        let source = match tuxrgb_capture::shader::preset_source(preset) {
            Some(src) => src.to_owned(),
            None => {
                let path = paths::paths().config_dir.join("shaders/custom.frag");
                match std::fs::read_to_string(&path) {
                    Ok(src) => src,
                    Err(_) => {
                        if let Some(dir) = path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        let _ = paths::write_atomic(&path, tuxrgb_capture::shader::CUSTOM_TEMPLATE);
                        tuxrgb_capture::shader::CUSTOM_TEMPLATE.to_owned()
                    }
                }
            }
        };
        tuxrgb_capture::shader::ShaderSettings {
            source,
            speed: self.global_params(kind).number(kind, "speed"),
            accent: self.desktop_accent(),
        }
    }

    pub(super) fn push_params(&self) {
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetParams(Arc::new(self.engine_params())));
        }
    }

    /// The settings of `kind` as the Effects page shows and changes them
    /// (see [`Config::effect_params`]).
    pub fn global_params(&self, kind: EffectKind) -> &EffectParams {
        self.config.effect_params(kind)
    }

    /// The settings the engine plays: the user's, with those of the AI
    /// effect playing in place of its effect's.
    pub(super) fn engine_params(&self) -> EffectParams {
        let mut params = self.config.params.clone();
        if let Some(ai) = self.active_ai() {
            match ai.params.0.get(&ai.kind) {
                Some(p) => params.0.insert(ai.kind, p.clone()),
                None => params.0.remove(&ai.kind),
            };
        }
        params
    }

    pub(super) fn select_effect(&mut self, kind: EffectKind) {
        self.config.effect = kind;
        // A built-in effect: its own settings again.
        if self.config.active_ai.take().is_some() {
            self.push_params();
        }
        for (i, e) in EffectKind::ALL.iter().enumerate() {
            let spec = self.spatial();
            self.cards[i].set_spec(spec);
            self.cards[i].set_target(if *e == kind { 1.0 } else { 0.0 });
        }
        self.picker = None;
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetEffect(kind));
        }
        self.send_capture(true);
        self.push_tray();
        self.mark_dirty();
    }

    pub(super) fn on_set_param(
        &mut self,
        kind: EffectKind,
        key: &'static str,
        value: ParamValue,
    ) -> Task<Message> {
        // The AI effect playing: its own settings change.
        self.config.effect_params_mut(kind).set(kind, key, value);
        self.push_params();
        if kind == EffectKind::Shader {
            self.push_capture();
        }
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_reset_params(&mut self, kind: EffectKind) -> Task<Message> {
        // An AI effect: back to what the AI made.
        match self.config.active_ai.and_then(|id| {
            self.config
                .ai_effects
                .iter_mut()
                .find(|a| a.id == id && a.kind == kind)
        }) {
            Some(ai) => {
                if let Some(original) = &ai.original {
                    ai.params = original.clone();
                }
            }
            None => self.config.params.reset(kind),
        }
        self.push_params();
        if kind == EffectKind::Shader {
            self.push_capture();
        }
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_open_picker(&mut self, kind: EffectKind, key: &'static str) -> Task<Message> {
        self.part_picker = None;
        self.own_picker = None;
        self.picker = if self.picker == Some((kind, key)) {
            None
        } else {
            Some((kind, key))
        };
        self.hex_input = self.global_params(kind).color(kind, key).to_hex();
        Task::none()
    }

    pub(super) fn on_picker_changed(&mut self, color: Rgb) -> Task<Message> {
        if let Some((device, zone, part, key)) = self.own_picker.clone() {
            self.hex_input = color.to_hex();
            return self.update(Message::SetOwnParam(
                device,
                zone,
                part,
                key,
                ParamValue::Color(color),
            ));
        }
        if let Some((device, zone, part)) = self.part_picker.clone() {
            self.hex_input = color.to_hex();
            return self.update(Message::SetPartLighting(
                device,
                zone,
                part,
                PartLighting::Color { color },
            ));
        }
        if let Some((kind, key)) = self.picker {
            self.hex_input = color.to_hex();
            return self.update(Message::SetParam(kind, key, ParamValue::Color(color)));
        }
        Task::none()
    }

    pub(super) fn on_hex_input(&mut self, s: String) -> Task<Message> {
        self.hex_input = s.clone();
        if let (Some((device, zone, part, key)), Some(color)) =
            (self.own_picker.clone(), Rgb::from_hex(&s))
        {
            return self.update(Message::SetOwnParam(
                device,
                zone,
                part,
                key,
                ParamValue::Color(color),
            ));
        }
        if let (Some((device, zone, part)), Some(color)) =
            (self.part_picker.clone(), Rgb::from_hex(&s))
        {
            return self.update(Message::SetPartLighting(
                device,
                zone,
                part,
                PartLighting::Color { color },
            ));
        }
        if let (Some((kind, key)), Some(c)) = (self.picker, Rgb::from_hex(&s)) {
            return self.update(Message::SetParam(kind, key, ParamValue::Color(c)));
        }
        Task::none()
    }

    pub(super) fn on_set_brightness(&mut self, b: f32) -> Task<Message> {
        let b = b.clamp(0.0, 1.0);
        // Pointer moves inside the same slider step: nothing to send.
        if (b - self.config.brightness).abs() < 1e-4 {
            return Task::none();
        }
        self.config.brightness = b;
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetBrightness(self.config.brightness));
        }
        self.push_tray();
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_set_saturation(&mut self, v: f32) -> Task<Message> {
        let v = v.clamp(0.0, 2.0);
        if (v - self.config.saturation).abs() < 1e-4 {
            return Task::none();
        }
        self.config.saturation = v;
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetSaturation(self.config.saturation));
        }
        self.mark_dirty();
        Task::none()
    }
}
