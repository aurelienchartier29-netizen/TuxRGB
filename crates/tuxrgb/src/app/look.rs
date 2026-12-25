//! Looks of the interface: theme, accent, glass, animations, language.

use super::*;

impl App {
    pub fn reduced_motion(&self) -> bool {
        match self.config.appearance.motion {
            MotionPref::System => self.system.reduced_motion,
            MotionPref::Expressive => false,
            MotionPref::Reduced => true,
        }
    }

    pub(super) fn spatial(&self) -> crate::theme::tokens::SpringSpec {
        if self.reduced_motion() {
            motion::STANDARD_FAST_SPATIAL
        } else {
            motion::EXPRESSIVE_FAST_SPATIAL
        }
    }

    pub fn is_dark(&self) -> bool {
        match self.config.appearance.theme {
            ThemeMode::System => self.system.dark.unwrap_or(true),
            ThemeMode::Light => false,
            ThemeMode::Dark | ThemeMode::Amoled => true,
        }
    }

    /// KDE Plasma accent colour (portal / kdeglobals, Breeze blue fallback):
    /// what "Synchroniser avec le thème KDE" puts on the LEDs.
    pub fn desktop_accent(&self) -> Rgb {
        self.system.accent.unwrap_or(BREEZE_ACCENT)
    }

    pub fn accent_seed(&self) -> Rgb {
        match self.config.appearance.accent {
            AccentSource::Desktop => self.system.accent.unwrap_or(BREEZE_ACCENT),
            AccentSource::Custom => self.config.appearance.custom_accent,
        }
    }

    pub(super) fn target_roles(&self) -> Roles {
        if self.config.appearance.theme == ThemeMode::Amoled {
            return Roles::generate_amoled(self.accent_seed(), self.config.appearance.variant);
        }
        Roles::generate(
            self.accent_seed(),
            self.is_dark(),
            self.config.appearance.variant,
        )
    }

    /// The glass look's backdrop, rebuilt when its colours change (a theme
    /// or accent change, frame by frame while it cross-fades). Kept in the
    /// Material look too, for the miniature of the style picker: a small
    /// image, built in well under a millisecond.
    pub(super) fn refresh_glass_backdrop(&mut self) {
        use crate::theme::glass;
        let key = glass::backdrop::key(&self.roles);
        if self.glass_backdrop.as_ref().map(|(k, _)| *k) == Some(key) {
            return;
        }
        self.glass_backdrop = Some((key, glass::backdrop::image(&key)));
    }

    /// Applies the configured look (Material or glass) at once.
    pub(super) fn apply_ui_style(&mut self) {
        self.style_flip = false;
        crate::theme::glass::set(self.config.appearance.style == UiStyle::Glass);
        self.refresh_glass_backdrop();
        // Canvases cache their drawing (colours, shapes).
        self.canvas_cache.clear();
    }

    /// Rebuilds the soft canvas background from the latest preview frame.
    pub(super) fn refresh_backdrop(&mut self) {
        self.backdrop = self
            .preview
            .as_ref()
            .and_then(|f| f.backdrop.as_deref())
            .map(|b| ui::backdrop::soften(b, ui::backdrop::Sheet::of(&self.roles)));
    }

    pub(super) fn retheme(&mut self) {
        let target = self.target_roles();
        if target == self.roles_to {
            return;
        }
        self.roles_from = self.roles;
        self.roles_to = target;
        // The screens use the accent too.
        self.push_displays();
        if self.window.is_none() {
            self.roles = target;
            self.theme_t.snap(1.0);
        } else {
            self.theme_t.restart(0.0, 1.0);
        }
        self.canvas_cache.clear();
    }

    pub(super) fn on_set_ui_style(&mut self, style: UiStyle) -> Task<Message> {
        if self.config.appearance.style == style {
            return Task::none();
        }
        self.config.appearance.style = style;
        self.mark_dirty();
        if self.window.is_none() || self.reduced_motion() {
            self.apply_ui_style();
            return Task::none();
        }
        // The whole window fades through: the current view fades
        // out in its look, the look changes while nothing shows,
        // the same view fades back in with the new one.
        let from = match (&self.wizard, self.view_key()) {
            (Some(w), _) => ViewSnap::Wizard(Box::new(w.clone())),
            (None, ViewKey::Main(p, v)) => ViewSnap::Main(p, v),
            (None, ViewKey::Wizard(_)) => ViewSnap::Main(self.page, self.settings_view),
        };
        // Already fading out for a previous change: the same fade
        // carries on (no flash back to the old look).
        if !(self.style_flip && self.transition.is_some()) {
            self.transition = Some(ViewTransition { from, whole: true });
            self.transition_t = crate::theme::motion::frame_step(None, Instant::now());
        }
        self.style_flip = true;
        Task::none()
    }

    pub(super) fn on_set_glass_transparency(&mut self, t: f32) -> Task<Message> {
        let t = t.clamp(0.0, 1.0);
        self.config.appearance.glass_transparency = t;
        self.mark_dirty();
        if self.window.is_none() {
            self.glass_t.snap(t);
            crate::theme::glass::set_transparency(t);
        } else {
            self.glass_t.set_target(t);
        }
        Task::none()
    }
}
