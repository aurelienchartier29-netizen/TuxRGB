//! The window: opened, closed into the tray, its own title bar and corners;
//! quitting.

use super::*;

impl App {
    /// The window has TuxRGB's own title bar (Linux, unless the user
    /// wants the desktop's).
    pub fn own_titlebar(&self) -> bool {
        cfg!(target_os = "linux")
            && self.config.appearance.own_titlebar
            && std::env::var_os("TUXRGB_SYSTEM_TITLEBAR").is_none()
    }

    /// The open window was created without the desktop's title bar.
    pub fn titlebar_shown(&self) -> bool {
        self.window.is_some() && !self.window_decorated
    }

    /// A new window gets rounded corners (4.7): TuxRGB's own title bar,
    /// the setting on, and the GPU renderer (the software one gives the
    /// compositor an opaque window).
    pub(super) fn wants_rounded_corners(&self) -> bool {
        self.own_titlebar()
            && self.config.appearance.rounded_corners
            && !crate::theme::light::software()
    }

    /// The window takes the whole screen: no resize border, no outline, no
    /// rounded corner.
    pub fn window_fills_screen(&self) -> bool {
        self.window_maximized || self.window_fullscreen
    }

    /// The window shows rounded corners right now: created for them, not
    /// filling the screen, and the compositor uses the transparency of its
    /// surface (see `ui::corners`).
    pub fn rounded_corners(&self) -> bool {
        self.window_transparent
            && self.titlebar_shown()
            && !self.window_fills_screen()
            && crate::ui::corners::surface_has_alpha()
    }

    /// Shows the window in front of the others (tray, second launch).
    ///
    /// Wayland does not let a client raise one of its existing windows
    /// without an activation token from the user's click, and winit's
    /// `focus_window` is a no-op there: a window that is open but buried is
    /// closed and opened again, which the compositor maps on top.
    pub(super) fn bring_to_front(&mut self) -> Task<Message> {
        tracing::info!(
            open = self.window.is_some(),
            focused = self.window_focused,
            "showing the window"
        );
        match self.window {
            None => self.open_window(),
            Some(_) if self.window_focused => Task::none(),
            Some(id) => {
                self.reopen_pending = true;
                window::close(id)
            }
        }
    }

    pub(super) fn open_window(&mut self) -> Task<Message> {
        if let Some(id) = self.window {
            return window::gain_focus(id);
        }
        #[cfg(not(windows))]
        crate::ui::fonts::settle();
        let icon = window::icon::from_rgba(
            include_bytes!("../../assets/icon-128.rgba").to_vec(),
            128,
            128,
        )
        .ok();
        let (width, height) = crate::tour::window_size();
        let (id, task) = window::open(window::Settings {
            size: Size::new(width, height),
            // Opened by the user (menu, tray, second launch): full size.
            // The screenshot tour keeps a fixed size.
            maximized: crate::args().screenshot_tour.is_none(),
            min_size: Some(Size::new(1000.0, 660.0)),
            icon,
            exit_on_close_request: false,
            // Linux: TuxRGB's own title bar (ui::titlebar), in its colours.
            decorations: !self.own_titlebar(),
            // Its rounded corners are cut out of a transparent window.
            transparent: self.wants_rounded_corners(),
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific {
                application_id: paths::APP_ID.into(),
                ..Default::default()
            },
            ..Default::default()
        });
        self.window = Some(id);
        #[cfg(target_os = "linux")]
        crate::comeback::window_open(true);
        // A new window comes in front: full preview rate until it loses
        // the focus.
        crate::services::set_window_focused(true);
        self.window_decorated = !self.own_titlebar();
        self.window_transparent = self.wants_rounded_corners();
        self.window_maximized = crate::args().screenshot_tour.is_none();
        self.window_fullscreen = false;
        self.push_preview();
        self.push_suspended();
        if !crate::theme::light::software() && crate::args().screenshot_tour.is_none() {
            crate::gpu_guard::window_opening();
        }
        task.map(Message::WindowOpened)
    }

    pub(super) fn begin_quit(&mut self) -> Task<Message> {
        self.begin_quit_with(self.config.behavior.turn_off_on_exit)
    }

    pub(super) fn begin_quit_with(&mut self, turn_off: bool) -> Task<Message> {
        if self.quitting {
            return Task::none();
        }
        self.quitting = true;
        #[cfg(target_os = "linux")]
        crate::comeback::leaving();
        // The LEDs first (instantly, no fade; the bridge has a strict time
        // limit), the configuration is written meanwhile.
        if let Some(s) = &self.services {
            if turn_off {
                s.engine(EngineCommand::SetOutputEnabled {
                    on: false,
                    fade: false,
                });
            }
            s.send(ServiceCommand::Shutdown { turn_off });
        }
        if let Err(e) = self.config.save_now() {
            tracing::warn!("cannot save configuration: {e}");
        }
        crate::gpu_guard::window_fine();
        if self.services.is_none() {
            return iced::exit();
        }
        Task::batch([
            // Its window at once: the rest may take a moment (devices that
            // are still being looked for go dark as they are found).
            self.window.map_or_else(Task::none, window::close),
            // Safety net if the services never confirm.
            later(Duration::from_secs(6), Message::ForceExit),
        ])
    }

    pub(super) fn on_window_opened(&mut self, id: window::Id) -> Task<Message> {
        self.last_tick = None;
        self.push_controllers_visible();
        if crate::args().screenshot_tour.is_some() {
            return later(Duration::from_secs(3), Message::TourStep(0));
        }
        let gpu_ok = later(Duration::from_secs(4), Message::GpuOk(id));
        // Developer check of the minimised behaviour (no preview
        // work while the window is not drawn).
        if let Some(secs) = crate::tour::dev_minimize_after() {
            return Task::batch([
                gpu_ok,
                Task::perform(tokio::time::sleep(Duration::from_secs(secs)), move |()| id)
                    .then(|id| window::minimize(id, true)),
            ]);
        }
        if let Some(secs) = crate::tour::dev_close_after() {
            return Task::batch([
                gpu_ok,
                later(Duration::from_secs(secs), Message::WindowCloseRequested(id)),
            ]);
        }
        if self.window != Some(id) {
            return gpu_ok;
        }
        // Opened by the user: full size. The request is also sent
        // after the first configure, for compositors that ignore
        // the initial maximised state.
        Task::batch([
            gpu_ok,
            window::maximize(id, true),
            later(Duration::from_millis(250), Message::Maximize(id)),
        ])
    }

    pub(super) fn on_set_own_titlebar(&mut self, on: bool) -> Task<Message> {
        self.config.appearance.own_titlebar = on;
        self.mark_dirty();
        // The window is opened again with the new frame.
        match self.window {
            Some(id) if self.window_decorated == on => {
                self.reopen_pending = true;
                window::close(id)
            }
            _ => Task::none(),
        }
    }

    pub(super) fn on_set_rounded_corners(&mut self, on: bool) -> Task<Message> {
        self.config.appearance.rounded_corners = on;
        self.mark_dirty();
        // Transparent or not: decided when the window is created.
        match self.window {
            Some(id) if self.window_transparent != self.wants_rounded_corners() => {
                self.reopen_pending = true;
                window::close(id)
            }
            _ => Task::none(),
        }
    }

    pub(super) fn on_window_close_requested(&mut self, id: window::Id) -> Task<Message> {
        if self.config.behavior.close_to_tray && self.tray_available && self.wizard.is_none() {
            window::close(id)
        } else {
            self.begin_quit()
        }
    }

    pub(super) fn on_window_closed(&mut self, id: window::Id) -> Task<Message> {
        if self.window == Some(id) {
            self.select_white(None);
            self.window = None;
            #[cfg(target_os = "linux")]
            crate::comeback::window_open(false);
            self.window_focused = false;
            if std::mem::take(&mut self.reopen_pending) {
                return self.open_window();
            }
            // Free the preview and stop the feed: zero GUI work in tray.
            self.preview = None;
            self.backdrop = None;
            self.picker = None;
            if let Some(s) = &self.services {
                s.send(ServiceCommand::SetPreview(false));
            }
            self.push_suspended();
            self.push_controllers_visible();
            let _ = self.config.save();
            self.config_dirty = false;
            if !self.tray_available && !self.quitting {
                return self.begin_quit();
            }
            // Its renderer (GPU device, glyph and image caches) has
            // just been freed: in the tray for hours, TuxRGB should
            // not keep that memory reserved.
            return later(Duration::from_millis(500), Message::TrimMemory);
        }
        if !self.tray_available && !self.quitting {
            return self.begin_quit();
        }
        Task::none()
    }

    pub(super) fn on_trim_memory(&mut self) -> Task<Message> {
        if self.window.is_none()
            && let Some((before, after)) = crate::memory::release_unused()
        {
            tracing::info!(
                before_mib = before >> 20,
                after_mib = after >> 20,
                "window closed: unused memory given back"
            );
        }
        // Screenshot tour: the memory once in the tray was the last
        // check (see `TourStep`); a few seconds more in the tray,
        // then the end.
        if crate::args().screenshot_tour.is_some() && self.window.is_none() {
            return Task::perform(tokio::time::sleep(Duration::from_secs(6)), |()| {
                if let Some(rss) = crate::memory::resident() {
                    tracing::info!(mib = rss >> 20, "tour: memory in the tray");
                }
                Message::ForceExit
            });
        }
        Task::none()
    }

    pub(super) fn on_trim_memory_quietly(&mut self) -> Task<Message> {
        if self.window.is_none()
            && let Some((before, after)) = crate::memory::release_unused()
        {
            tracing::debug!(
                before_mib = before >> 20,
                after_mib = after >> 20,
                "in the tray: unused memory given back"
            );
        }
        Task::none()
    }
}
