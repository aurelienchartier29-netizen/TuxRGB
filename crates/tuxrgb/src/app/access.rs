//! Hardware access: checks, the assistant with administrator rights, the
//! report.

use super::*;

impl App {
    pub(super) fn diagnostics_task(&self) -> Task<Message> {
        Task::perform(
            async {
                tokio::task::spawn_blocking(privileges::diagnostics::run)
                    .await
                    .ok()
            },
            |d| match d {
                Some(d) => Message::DiagnosticsDone(d),
                None => Message::SaveConfig,
            },
        )
    }

    /// The SMBus choices changed: the engine restarts with them.
    pub(super) fn push_smbus(&mut self, message: &'static str) -> Task<Message> {
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::SetSmbusLighting(self.config.smbus()));
        }
        if !self.config.smbus().any() {
            self.smbus_blocked.clear();
        }
        self.mark_dirty();
        if self.config.server.kind != ServerKind::Embedded {
            return Task::none();
        }
        self.snackbar(message)
    }

    pub(super) fn on_set_smbus_lighting(&mut self, on: bool) -> Task<Message> {
        if self.config.smbus_lighting == on {
            return Task::none();
        }
        self.config.smbus_lighting = on;
        self.push_smbus(if on {
            "Éclairage de la RAM activé : le moteur redémarre…"
        } else {
            "Éclairage de la RAM désactivé : le moteur redémarre…"
        })
    }

    pub(super) fn on_set_smbus_motherboard(&mut self, on: bool) -> Task<Message> {
        if self.config.smbus_motherboard == on {
            return Task::none();
        }
        self.config.smbus_motherboard = on;
        self.push_smbus(if on {
            "Cartes mères SMBus activées : le moteur redémarre…"
        } else {
            "Cartes mères SMBus désactivées : le moteur redémarre…"
        })
    }

    pub(super) fn on_diagnostics_done(&mut self, d: Diagnostics) -> Task<Message> {
        self.diagnostics = Some(d.clone());
        let devices = self.devices.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || privileges::report::build(Some(&d), &devices).1)
                    .await
                    .unwrap_or_default()
            },
            Message::FindingsDone,
        )
    }

    pub(super) fn on_copy_report(&mut self) -> Task<Message> {
        let diag = self.diagnostics.clone();
        let devices = self.devices.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    privileges::report::build(diag.as_ref(), &devices).0
                })
                .await
                .unwrap_or_default()
            },
            Message::ReportReady,
        )
    }

    pub(super) fn on_report_ready(&mut self, text: String) -> Task<Message> {
        let path = paths::paths()
            .openrgb_log
            .with_file_name("rapport-materiel.txt");
        let saved = paths::write_atomic(&path, &text).is_ok();
        let msg = if saved {
            trf!(
                "Rapport copié dans le presse-papiers et enregistré : {}",
                path.display()
            )
        } else {
            crate::i18n::t("Rapport copié dans le presse-papiers").to_owned()
        };
        Task::batch([iced::clipboard::write(text), self.snackbar(msg)])
    }

    pub(super) fn on_start_hardware_setup(&mut self) -> Task<Message> {
        if self.helper_busy {
            return Task::none();
        }
        self.helper_busy = true;
        if let Some(w) = &mut self.wizard {
            w.result = None;
        }
        // The bundled OpenRGB's rules are generated at build time
        // (data/udev/60-openrgb.rules, compiled in): no need to run
        // `openrgb --print-udev-rules`, which takes ~9 s before it
        // prints anything. pkexec starts immediately, so the
        // password dialog appears at once.
        // Windows: no udev rules, the setup ignores them.
        let bundled = cfg!(windows) || self.diagnostics.as_ref().is_none_or(|d| d.openrgb_bundled);
        if bundled {
            return self.update(Message::RulesReady(
                tuxrgb_openrgb::rules::BUNDLED_RULES.to_owned(),
            ));
        }
        // A different OpenRGB (TUXRGB_OPENRGB / system): ask it.
        let binary = self
            .diagnostics
            .as_ref()
            .and_then(|d| d.openrgb_binary.clone());
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    tuxrgb_openrgb::rules::best_rules(binary.as_deref())
                })
                .await
                .unwrap_or_else(|_| tuxrgb_openrgb::rules::BUNDLED_RULES.to_owned())
            },
            Message::RulesReady,
        )
    }

    pub(super) fn on_rules_ready(&mut self, rules: String) -> Task<Message> {
        // OpenRGB's rules plus TuxRGB's own for the hardware
        // displays (AIO screens, digital displays) and, 4.6, the
        // PlayStation controllers over Bluetooth.
        let rules = format!(
            "{}{}{}",
            rules.trim_end(),
            crate::displays::hardware_display::udev_rules(),
            crate::controllers::udev_rules(self.config.controllers.pads.values().any(|p| p.drive))
        );
        // pkexec first (the dialog is what the user waits for), the
        // copy for the manual fallback instructions afterwards.
        let copy = rules.clone();
        Task::perform(
            async move {
                let result = privileges::runner::run_helper("install", Some(rules)).await;
                #[cfg(not(windows))]
                let _ = tokio::task::spawn_blocking(move || {
                    paths::write_atomic(&paths::paths().config_dir.join("60-openrgb.rules"), &copy)
                })
                .await;
                #[cfg(windows)]
                drop(copy);
                result
            },
            Message::HardwareSetupDone,
        )
    }

    pub(super) fn on_hardware_setup_done(
        &mut self,
        result: Result<HelperReport, HelperError>,
    ) -> Task<Message> {
        self.helper_busy = false;
        let ok = result.is_ok();
        let task = match &result {
            Ok(_) => {
                self.onboarding.hardware_configured = true;
                self.onboarding.skipped_hardware = false;
                let _ = self.onboarding.save();
                // Windows: administrator mode now configured, the
                // elevated instance takes over (after the wizard).
                #[cfg(windows)]
                if self.wizard.is_none()
                    && crate::win::elevation::take_pending_handover(self.window.is_some())
                {
                    return self.begin_quit_with(false);
                }
                // OpenRGB must reopen devices with the new permissions,
                // the controllers too (light bar, wired Xbox).
                if let Some(s) = &self.services {
                    s.bridge(BridgeCommand::Restart);
                    s.send(ServiceCommand::Controllers(
                        crate::controllers::Command::Rescan,
                    ));
                }
                Task::none()
            }
            Err(HelperError::Cancelled) => self.snackbar("Authentification annulée"),
            Err(e) => self.snackbar(trf!("Échec de la configuration : {}", e)),
        };
        if let Some(w) = &mut self.wizard {
            w.result = Some(result);
            if ok {
                w.step = WizardStep::Devices;
            }
        } else if ok {
            return Task::batch([
                self.diagnostics_task(),
                self.snackbar("Accès matériel configuré"),
            ]);
        }
        Task::batch([task, self.diagnostics_task()])
    }

    pub(super) fn on_enable_smbus(&mut self) -> Task<Message> {
        if self.helper_busy {
            return Task::none();
        }
        self.helper_busy = true;
        Task::perform(
            privileges::runner::run_helper("enable-smbus", None),
            Message::SmbusDone,
        )
    }

    pub(super) fn on_smbus_done(
        &mut self,
        result: Result<HelperReport, HelperError>,
    ) -> Task<Message> {
        self.helper_busy = false;
        match result {
            Ok(report) if report.steps.iter().any(|s| s == "smbus-already-functional") => {
                Task::batch([
                    self.diagnostics_task(),
                    self.snackbar("L'accès SMBus fonctionne déjà : rien n'a été modifié"),
                ])
            }
            Ok(report) if report.steps.iter().any(|s| s == "reboot-required") => {
                self.smbus_reboot_pending = true;
                let method = report
                    .steps
                    .iter()
                    .find_map(|s| s.strip_prefix("karg-tool "))
                    .unwrap_or("")
                    .to_owned();
                tracing::info!(method, "SMBus fix applied");
                self.snackbar("Accès SMBus débloqué : redémarrez l'ordinateur pour détecter la RAM")
            }
            Ok(_) => self.snackbar(
                "Paramètre déjà actif : si la RAM reste invisible, vérifiez le BIOS (RGB Fusion / \
                 SMBus)",
            ),
            Err(HelperError::Manual(how)) => {
                self.smbus_manual = Some(how);
                self.snackbar("Modification manuelle nécessaire : voir Réglages → Accès matériel")
            }
            Err(HelperError::Cancelled) => self.snackbar("Authentification annulée"),
            Err(e) => self.snackbar(trf!("Échec : {}", e)),
        }
    }

    pub(super) fn on_reset_access_done(
        &mut self,
        result: Result<HelperReport, HelperError>,
    ) -> Task<Message> {
        self.helper_busy = false;
        // Reset the start-up configuration and re-run the wizard,
        // whatever the helper outcome (the wizard reinstalls anyway).
        Onboarding::reset();
        self.onboarding = Onboarding::default();
        self.wizard = Some(Wizard::new(WizardStep::Welcome, true));
        let msg = match &result {
            Ok(_) => crate::i18n::t(
                "Permissions réinitialisées. L'assistant va reconfigurer l'accès matériel.",
            )
            .to_owned(),
            Err(HelperError::Cancelled) => crate::i18n::t(
                "Suppression des règles annulée ; l'assistant de configuration est relancé.",
            )
            .to_owned(),
            Err(e) => {
                trf!(
                    "Réinitialisation partielle ({}) ; l'assistant est relancé.",
                    e
                )
            }
        };
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::Restart);
        }
        let open = self.open_window();
        Task::batch([open, self.diagnostics_task(), self.snackbar(msg)])
    }
}
