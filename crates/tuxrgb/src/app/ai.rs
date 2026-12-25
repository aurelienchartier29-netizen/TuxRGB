//! AI effects (4.2): the model switched on, effects made, chosen, deleted.

use super::*;

impl App {
    /// The AI effect playing as the global effect, if any.
    pub fn active_ai(&self) -> Option<&crate::ai::AiEffect> {
        self.config.active_ai()
    }

    /// Makes an effect from `prompt` off the interface thread (the model
    /// is loaded, asked once and dropped).
    pub(super) fn ai_generate(
        &mut self,
        prompt: String,
        replace: Option<u32>,
        variant: u64,
    ) -> Task<Message> {
        self.ai.busy = true;
        self.ai.error = None;
        Task::perform(
            async move {
                let p = prompt.clone();
                let result = tokio::task::spawn_blocking(move || {
                    crate::ai::generate(&p, variant).map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                (prompt, result)
            },
            move |(prompt, result)| Message::AiGenerated {
                prompt,
                replace,
                result,
            },
        )
    }

    /// Plays an AI effect as the global effect.
    pub(super) fn select_ai(&mut self, id: u32) {
        let Some(kind) = self
            .config
            .ai_effects
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.kind)
        else {
            return;
        };
        self.select_effect(kind);
        self.config.active_ai = Some(id);
        // No built-in effect card selected.
        for c in &mut self.cards {
            c.set_target(0.0);
        }
        self.push_params();
        self.push_tray();
    }

    pub(super) fn on_ai_installed(&mut self, result: Result<bool, String>) -> Task<Message> {
        self.ai.busy = false;
        match result {
            Ok(on) => {
                self.ai.installed = on;
                self.ai.creating = on && self.ai.creating;
                Task::none()
            }
            Err(e) => {
                tracing::warn!("AI effects: {e}");
                self.ai.error = Some(e);
                self.ai.installed = crate::ai::installed();
                Task::none()
            }
        }
    }

    pub(super) fn on_ai_surprise(&mut self) -> Task<Message> {
        self.ai.variant += 1;
        let lang = tuxrgb_core::i18n::language();
        let seed = self.ai.variant.wrapping_mul(2_654_435_761)
            ^ std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
        self.ai.prompt = crate::ai::surprise(seed, lang);
        self.update(Message::AiGenerate)
    }

    pub(super) fn on_whats_new_done(&mut self, try_it: bool) -> Task<Message> {
        self.whats_new = false;
        self.config.whats_new_seen = Some(crate::whats_new::version_key());
        self.mark_dirty();
        if try_it {
            // 4.5: the new look is chosen in Settings → Appearance.
            if crate::whats_new::version_key() == "4.5" {
                return self.update(Message::OpenSettings(SettingsSection::Appearance));
            }
            // 4.6: the game controllers' page (Linux).
            if crate::whats_new::version_key() == "4.6" && cfg!(target_os = "linux") {
                return self.update(Message::Navigate(Page::Controllers));
            }
            let open = self.update(Message::Navigate(Page::Effects));
            // 4.7: the "Pochette" effect.
            if crate::whats_new::version_key() == "4.7" {
                let try_cover = self.update(Message::SelectEffect(EffectKind::CoverArt));
                return Task::batch([open, try_cover]);
            }
            return Task::batch([open, self.update(Message::AiCreate(true))]);
        }
        Task::none()
    }

    pub(super) fn on_ai_regenerate(&mut self, id: u32) -> Task<Message> {
        let Some(prompt) = self
            .config
            .ai_effects
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.prompt.clone())
        else {
            return Task::none();
        };
        if self.ai.busy {
            return Task::none();
        }
        self.ai.variant += 1;
        let variant = self.ai.variant;
        self.ai_generate(prompt, Some(id), variant)
    }

    pub(super) fn on_ai_generated(
        &mut self,
        prompt: String,
        replace: Option<u32>,
        result: AiResult,
    ) -> Task<Message> {
        self.ai.busy = false;
        let (kind, params) = match result {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("AI effect: {e}");
                self.ai.error = Some(e);
                return Task::none();
            }
        };
        let id = match replace.and_then(|id| self.config.ai_effects.iter_mut().find(|a| a.id == id))
        {
            Some(ai) => {
                ai.kind = kind;
                ai.original = Some(params.clone());
                ai.params = params;
                ai.id
            }
            None => {
                let id = self
                    .config
                    .ai_effects
                    .iter()
                    .map(|a| a.id)
                    .max()
                    .map_or(1, |m| m + 1);
                let mut name = crate::ai::name_from(&prompt);
                if name.is_empty() {
                    name = crate::i18n::t("Effet IA").to_owned();
                }
                // The newest first in the gallery.
                self.config.ai_effects.insert(
                    0,
                    crate::ai::AiEffect {
                        id,
                        name,
                        prompt,
                        kind,
                        original: Some(params.clone()),
                        params,
                    },
                );
                self.ai.creating = false;
                self.ai.prompt.clear();
                id
            }
        };
        self.select_ai(id);
        self.mark_dirty();
        Task::none()
    }

    pub(super) fn on_ai_delete(&mut self, id: u32) -> Task<Message> {
        let Some(index) = self.config.ai_effects.iter().position(|a| a.id == id) else {
            return Task::none();
        };
        let ai = self.config.ai_effects.remove(index);
        let name = ai.name.clone();
        // Playing it: the effect stays, with its own settings (a
        // composition only plays as an AI effect: the rainbow wave).
        if self.config.active_ai == Some(id) {
            self.config.active_ai = None;
            if ai.kind == EffectKind::Composition {
                self.select_effect(EffectKind::RainbowWave);
            }
            self.push_params();
            self.push_tray();
        }
        self.ai.deleted = Some((index, ai));
        self.mark_dirty();
        self.snackbar_with(
            trf!("« {} » supprimé", name),
            "Annuler",
            Message::AiUndoDelete,
        )
    }

    pub(super) fn on_ai_undo_delete(&mut self) -> Task<Message> {
        if let Some((index, ai)) = self.ai.deleted.take() {
            let id = ai.id;
            let index = index.min(self.config.ai_effects.len());
            self.config.ai_effects.insert(index, ai);
            self.select_ai(id);
            self.mark_dirty();
        }
        let id = self.snack_seq;
        self.update(Message::DismissSnackbar(id))
    }

    pub(super) fn on_set_own_ai(
        &mut self,
        device: DeviceKey,
        zone: usize,
        part: usize,
        id: u32,
    ) -> Task<Message> {
        let Some(ai) = self.config.ai_effects.iter().find(|a| a.id == id) else {
            return Task::none();
        };
        // A copy: its settings then change for this part alone.
        let lighting = PartLighting::Own {
            effect: ai.kind,
            params: ai.params.clone(),
        };
        self.part_picker = None;
        self.own_picker = None;
        self.own_editor = Some((device.clone(), zone, part));
        self.update(Message::SetPartLighting(device, zone, part, lighting))
    }
}
