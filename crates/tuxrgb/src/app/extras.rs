//! What has a page of its own beside the LEDs: hardware displays, fans,
//! game controllers.

use super::*;

impl App {
    /// The controllers' lights are dark: they follow the lighting, and it
    /// is off (switch, screens off).
    pub(super) fn controllers_dark(&self) -> bool {
        self.config.controllers.follow_lighting && !self.effective_output()
    }

    /// The controllers' settings, and whether the lighting is dark.
    pub(super) fn push_controllers(&self) {
        if let Some(s) = &self.services {
            s.send(ServiceCommand::Controllers(
                crate::controllers::Command::Configure(self.config.controllers.clone()),
            ));
            s.send(ServiceCommand::Controllers(
                crate::controllers::Command::Dark(self.controllers_dark()),
            ));
        }
    }

    /// The Manettes page is shown: the batteries are read again now and
    /// then, only then.
    pub(super) fn push_controllers_visible(&self) {
        if let Some(s) = &self.services {
            s.send(ServiceCommand::Controllers(
                crate::controllers::Command::Visible(
                    self.window.is_some() && self.page == Page::Controllers,
                ),
            ));
        }
    }

    /// The hardware displays are dark: they follow the lighting, and it is
    /// off (switch, screens off).
    pub(super) fn displays_dark(&self) -> bool {
        self.config.displays.follow_lighting && !self.effective_output()
    }

    /// Changes the settings of a fan (its defaults when never changed), then
    /// sends every fan's settings.
    pub(super) fn edit_fan(&mut self, id: &str, f: impl FnOnce(&mut crate::fans::FanPrefs)) {
        let kind = self
            .fans
            .fans
            .iter()
            .find(|x| x.id == id)
            .map_or(crate::fans::FanKind::Motherboard, |x| x.kind);
        let driven = self.config.fans.any_driven();
        f(self
            .config
            .fans
            .fans
            .entry(id.to_owned())
            .or_insert_with(|| crate::fans::FanPrefs::for_fan(kind)));
        if let Some(s) = &self.services {
            s.send(ServiceCommand::Fans(crate::fans::Command::Configure(
                self.config.fans.clone(),
            )));
        }
        // Windows: a driven fan needs the sensor sampler.
        if cfg!(windows) && self.config.fans.any_driven() != driven {
            self.push_capture();
        }
        self.mark_dirty();
    }

    /// The displays' settings (and the demo setup, the accent) to their
    /// thread.
    pub(super) fn push_displays(&self) {
        if let Some(s) = &self.services {
            s.send(ServiceCommand::Displays(
                crate::displays::Command::Configure {
                    config: self.config.displays.clone(),
                    demo: self.using_demo,
                    accent: self.accent_seed(),
                },
            ));
            s.send(ServiceCommand::Displays(crate::displays::Command::Dark(
                self.displays_dark(),
            )));
        }
    }

    /// The displays need the sensors: one is driven with values, or the
    /// displays page shows live values. With the shortest refresh period.
    pub(super) fn displays_sensors(&self) -> Option<Duration> {
        use crate::displays::Content;
        let page_open = self.window.is_some() && self.page == Page::Displays;
        // Dark with the lighting: no values to show.
        if self.displays_dark() && !page_open {
            return None;
        }
        let mut period: Option<Duration> = None;
        for d in &self.displays {
            let settings = self.config.displays.settings_of(&d.key, &d.caps);
            let values = settings.content == Content::Metrics || !d.caps.is_screen();
            // A demo display has no hardware: values only for the page.
            if (d.driving && values && !d.demo) || (page_open && d.connected) {
                let p = settings.interval().max(d.caps.min_interval);
                period = Some(period.map_or(p, |q: Duration| q.min(p)));
            }
        }
        period.map(|p| p.clamp(Duration::from_millis(250), Duration::from_secs(1)))
    }

    /// Changes the settings of a display (its first settings when never
    /// changed), then sends them.
    pub(super) fn edit_display(
        &mut self,
        key: &str,
        edit: impl FnOnce(&mut crate::displays::DisplaySettings),
    ) {
        let Some(caps) = self
            .displays
            .iter()
            .find(|d| d.key == key)
            .map(|d| d.caps.clone())
        else {
            return;
        };
        let demo = key.starts_with("demo:");
        let entry = self
            .config
            .displays
            .displays
            .entry(key.to_owned())
            .or_insert_with(|| {
                let mut s = crate::displays::DisplaySettings::for_display(&caps);
                if demo {
                    s.enabled = true;
                }
                s
            });
        edit(entry);
        self.push_displays();
        self.push_capture();
        self.mark_dirty();
    }

    pub(super) fn on_display_metric(
        &mut self,
        key: String,
        metric: crate::displays::Metric,
    ) -> Task<Message> {
        self.edit_display(&key, |s| {
            if let Some(i) = s.metrics.iter().position(|m| *m == metric) {
                s.metrics.remove(i);
            } else {
                s.metrics.push(metric);
            }
        });
        Task::none()
    }

    pub(super) fn on_display_image_picked(
        &mut self,
        key: String,
        path: Option<std::path::PathBuf>,
    ) -> Task<Message> {
        if let Some(path) = path {
            self.edit_display(&key, |s| {
                s.image = Some(path);
                s.content = crate::displays::Content::Image;
            });
        }
        Task::none()
    }

    pub(super) fn on_controller_player(&mut self, key: String, n: u8) -> Task<Message> {
        if (1..=4).contains(&n) {
            // From what the lights show while nothing was set.
            let shown = self
                .controllers
                .iter()
                .find(|c| c.key == key)
                .map_or(0, crate::controllers::Controller::players_mask);
            let pad = self.config.controllers.pads.entry(key).or_default();
            pad.players = Some(pad.players.unwrap_or(shown) ^ (1 << (n - 1)));
            self.push_controllers();
            self.mark_dirty();
        }
        Task::none()
    }

    pub(super) fn on_fan_point(&mut self, id: String, i: usize, (t, d): (u8, u8)) -> Task<Message> {
        self.edit_fan(&id, |p| {
            // Each point stays between its neighbours (1 °C apart).
            let lo = if i == 0 {
                0
            } else {
                p.points.get(i - 1).map_or(0, |q| q.0 + 1)
            };
            let hi = p
                .points
                .get(i + 1)
                .map_or(crate::fans::curve::TEMP_MAX, |q| q.0.saturating_sub(1));
            if let Some(pt) = p.points.get_mut(i) {
                *pt = (t.clamp(lo, hi.max(lo)), d.min(100));
            }
        });
        Task::none()
    }

    pub(super) fn on_fan_rename(&mut self, id: String) -> Task<Message> {
        let current = self
            .config
            .fans
            .fans
            .get(&id)
            .and_then(|p| p.name.clone())
            .or_else(|| {
                self.fans
                    .fans
                    .iter()
                    .find(|f| f.id == id)
                    .map(crate::fans::FanInfo::default_name)
            })
            .unwrap_or_default();
        self.fan_rename = Some((id, current));
        Task::none()
    }

    pub(super) fn on_fans_enable(&mut self) -> Task<Message> {
        if cfg!(windows) {
            return self.update(Message::StartHardwareSetup);
        }
        if self.helper_busy {
            return Task::none();
        }
        self.helper_busy = true;
        Task::perform(
            privileges::runner::run_helper("enable-fans", None),
            Message::FansEnableDone,
        )
    }

    pub(super) fn on_fans_enable_done(
        &mut self,
        result: Result<HelperReport, HelperError>,
    ) -> Task<Message> {
        self.helper_busy = false;
        let _ = self.update(Message::FansRescan);
        match result {
            Ok(report) if report.steps.iter().any(|s| s == "fan-driver-none") => self.snackbar(
                "Service activé, mais aucun ventilateur pilotable : le capteur de la carte mère \
                 n'a pas de pilote ici",
            ),
            Ok(_) => self.snackbar("Contrôle des ventilateurs activé"),
            Err(HelperError::Cancelled) => self.snackbar("Authentification annulée"),
            Err(e) => self.snackbar(trf!("Échec : {}", e)),
        }
    }
}
