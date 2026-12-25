//! What the user is told: status, problems and their banners.

use super::*;

impl App {
    pub fn status_text(&self) -> String {
        match &self.bridge_status {
            BridgeStatus::Connected { controllable, .. } => {
                // The screenshot tour shows the demonstration setup.
                if crate::args().screenshot_tour.is_some() {
                    trf!("{} périphérique(s) piloté(s)", self.scene.devices.len())
                } else {
                    trf!("{} périphérique(s) piloté(s)", controllable)
                }
            }
            BridgeStatus::Detecting { .. } => crate::i18n::t("Détection du matériel…").to_owned(),
            BridgeStatus::Starting => crate::i18n::t("Démarrage du moteur…").to_owned(),
            BridgeStatus::NoServerBinary => crate::i18n::t("Moteur OpenRGB introuvable").to_owned(),
            BridgeStatus::Reconnecting(_) => crate::i18n::t("Reconnexion au moteur…").to_owned(),
            BridgeStatus::Error(_) => crate::i18n::t("Erreur du moteur matériel").to_owned(),
            BridgeStatus::MissingLibrary(_) => {
                crate::i18n::t("Bibliothèque système manquante").to_owned()
            }
            BridgeStatus::Stopped => crate::i18n::t("Moteur arrêté").to_owned(),
        }
    }

    /// Everything that needs the user's attention, most important first.
    pub fn issues(&self) -> Vec<Issue> {
        use crate::ui::icons;
        let t = crate::i18n::t;
        let mut out = Vec::new();
        let busy = self.helper_busy;
        let readiness = self
            .diagnostics
            .as_ref()
            .map(crate::privileges::diagnostics::Diagnostics::readiness);
        let access_missing = matches!(
            readiness,
            Some(privileges::Readiness::NotConfigured | privileges::Readiness::Partial)
        ) && !self.onboarding.hardware_configured;
        // Screenshots of the documentation: a configured machine.
        if crate::args().screenshot_tour.is_some() {
            return out;
        }
        if let BridgeStatus::MissingLibrary(lib) = &self.bridge_status {
            let package = missing_library_package(lib);
            out.push(Issue {
                key: "missing-library",
                glyph: icons::WARNING,
                heading: trf!("Le moteur OpenRGB ne démarre pas : {} manque", lib),
                body: match package {
                    Some(p) => trf!(
                        "Cette bibliothèque fait partie du système, pas de TuxRGB. Installez-la \
                         avec le gestionnaire de paquets de votre distribution (Ubuntu et Debian : \
                         paquet {}), puis relancez TuxRGB.",
                        p
                    ),
                    None => t(
                        "Cette bibliothèque fait partie du système, pas de TuxRGB. Installez-la \
                         avec le gestionnaire de paquets de votre distribution, puis relancez \
                         TuxRGB.",
                    )
                    .into(),
                },
                action: Some((
                    icons::CONTENT_COPY,
                    "Copier le rapport matériel",
                    Message::CopyReport,
                )),
                secondary: None,
                notify: true,
                info: false,
            });
        }
        if access_missing {
            out.push(Issue {
                key: "access",
                glyph: icons::ADMIN_PANEL_SETTINGS,
                heading: t("Accès matériel à configurer").into(),
                #[cfg(not(windows))]
                body: t(
                    "Les règles udev et le module I2C sont nécessaires pour piloter la carte mère, \
                     la RAM et les périphériques USB.",
                )
                .into(),
                #[cfg(windows)]
                body: t(
                    "Le pilote PawnIO et les droits administrateur sont nécessaires pour piloter \
                     la carte mère et la RAM (les périphériques USB fonctionnent déjà).",
                )
                .into(),
                action: (!busy).then_some((
                    icons::LOCK_OPEN,
                    "Configurer",
                    Message::StartHardwareSetup,
                )),
                secondary: None,
                notify: true,
                info: false,
            });
        }
        // A release without a file for this system (4.6: Linux only) is not
        // announced: Réglages → Mises à jour still shows it.
        if let crate::update::State::Available(release) = &self.update
            && (release.asset.is_some() || crate::update::method() == crate::update::Method::Manual)
        {
            use crate::update::Method;
            let method = crate::update::method();
            out.push(Issue {
                key: "update",
                glyph: icons::NEW_RELEASES,
                heading: trf!("TuxRGB {} est disponible", release.version),
                body: t(match method {
                    Method::AppImage => {
                        "La mise à jour remplace l'AppImage puis redémarre TuxRGB. Vos réglages \
                         sont conservés."
                    }
                    Method::WindowsInstaller => {
                        "L'installateur de la nouvelle version s'exécute puis relance TuxRGB. Vos \
                         réglages sont conservés."
                    }
                    Method::Manual => {
                        "Mettez TuxRGB à jour avec votre gestionnaire de paquets, ou téléchargez \
                         la nouvelle version sur GitHub."
                    }
                })
                .into(),
                action: Some(match method {
                    Method::Manual => (
                        icons::OPEN_IN_NEW,
                        "Voir la version",
                        Message::InstallUpdate,
                    ),
                    _ => (
                        icons::SYSTEM_UPDATE_ALT,
                        "Mettre à jour",
                        Message::InstallUpdate,
                    ),
                }),
                secondary: None,
                notify: true,
                info: true,
            });
        }
        // Windows: the installer downloads OpenRGB; it may have failed.
        #[cfg(windows)]
        if self.bridge_status == BridgeStatus::NoServerBinary {
            out.push(Issue {
                key: "openrgb-missing",
                glyph: icons::DNS,
                heading: t("OpenRGB 1.1 introuvable").into(),
                body: t(
                    "Le moteur matériel n'a pas pu être téléchargé à l'installation. Réinstallez \
                     TuxRGB avec une connexion Internet, ou décompressez OpenRGB 1.1 pour Windows \
                     dans le dossier « openrgb » de TuxRGB.",
                )
                .into(),
                action: Some((
                    icons::OPEN_IN_NEW,
                    "Télécharger OpenRGB",
                    Message::OpenUrl("https://openrgb.org/releases.html".into()),
                )),
                secondary: None,
                notify: true,
                info: false,
            });
        }
        #[cfg(not(windows))]
        if let Some(d) = &self.diagnostics {
            if d.rules == privileges::diagnostics::RulesState::Duplicate {
                out.push(Issue {
                    key: "duplicate-rules",
                    glyph: icons::WARNING,
                    heading: t("Règles udev en double").into(),
                    body: t(
                        "Un 60-openrgb.rules dans /etc masque celui fourni par votre distribution. \
                         TuxRGB peut le remplacer par un simple complément (l'original est \
                         sauvegardé).",
                    )
                    .into(),
                    action: (!busy).then_some((
                        icons::BUILD,
                        "Corriger",
                        Message::StartHardwareSetup,
                    )),
                    secondary: None,
                    notify: false,
                    info: false,
                });
            } else if d.rules_outdated {
                out.push(Issue {
                    key: "rules-outdated",
                    glyph: icons::SHIELD,
                    heading: t("Renforcer la sécurité de l'accès matériel").into(),
                    body: t(
                        "Les règles installées par une version précédente laissaient quelques \
                         fichiers de claviers de portables modifiables par tous. Une mise à jour \
                         les remplace par un accès réservé à votre session.",
                    )
                    .into(),
                    action: (!busy).then_some((
                        icons::LOCK,
                        "Mettre à jour",
                        Message::StartHardwareSetup,
                    )),
                    secondary: None,
                    notify: false,
                    info: false,
                });
            }
            if !d.i2c_dev_loaded && !access_missing {
                out.push(Issue {
                    key: "i2c-dev",
                    glyph: icons::MEMORY,
                    heading: t("Module I2C non chargé").into(),
                    body: t(
                        "Sans le module i2c-dev, la carte mère et la RAM ne peuvent pas être \
                         pilotées. TuxRGB peut le charger et le configurer pour les prochains \
                         démarrages.",
                    )
                    .into(),
                    action: (!busy).then_some((
                        icons::BUILD,
                        "Charger le module",
                        Message::StartHardwareSetup,
                    )),
                    secondary: None,
                    notify: true,
                    info: false,
                });
            }
        }
        if !self.smbus_blocked.is_empty() && self.config.smbus().any() {
            out.push(Issue {
                key: "smbus-busy",
                glyph: icons::MEMORY_ALT,
                heading: trf!(
                    "RAM laissée de côté : {} est ouvert",
                    self.smbus_blocked.join(", ")
                ),
                body: t(
                    "Ce programme utilise aussi le bus de la RAM. Deux programmes qui y écrivent \
                     en même temps peuvent abîmer les barrettes : TuxRGB ne touche pas à la RAM \
                     (ni aux cartes mères SMBus) tant qu'il est ouvert, et reprend la main tout \
                     seul dès qu'il se ferme.",
                )
                .into(),
                action: None,
                secondary: None,
                notify: true,
                info: true,
            });
        }
        if self.smbus_reboot_pending {
            out.push(Issue {
                key: "reboot",
                glyph: icons::RESTART_ALT,
                heading: t("Redémarrage nécessaire").into(),
                body: t(
                    "Le correctif SMBus est en place : redémarrez l'ordinateur pour que la RAM et \
                     la carte mère soient détectées.",
                )
                .into(),
                action: None,
                secondary: None,
                notify: false,
                info: true,
            });
        } else if let Some(f) = &self.findings
            && self.config.smbus().any()
            && f.smbus_unbound
            && !f.acpi_lax
            && !access_missing
        {
            out.push(Issue {
                key: "smbus",
                glyph: icons::MEMORY_ALT,
                heading: t("Accès SMBus refusé par le firmware").into(),
                body: t(
                    "La RAM et une partie de l'éclairage de la carte mère restent invisibles tant \
                     que le contrôleur SMBus est bloqué. Le correctif s'adapte à votre \
                     distribution et ne touche à rien si l'accès fonctionne déjà.",
                )
                .into(),
                action: (!busy).then_some((
                    icons::LOCK_OPEN,
                    "Débloquer l'accès SMBus",
                    Message::EnableSmbus,
                )),
                secondary: Some(("Détails", Message::OpenSettings(SettingsSection::Hardware))),
                notify: true,
                info: false,
            });
        }
        let pending = self.unsized_zones();
        if !pending.is_empty() {
            let devices: std::collections::BTreeSet<&str> =
                pending.iter().map(|(name, _)| name.as_str()).collect();
            out.push(Issue {
                key: "argb",
                glyph: icons::MODE_FAN,
                heading: if pending.len() == 1 {
                    t("1 connecteur ARGB à configurer").into()
                } else {
                    trf!("{} connecteurs ARGB à configurer", pending.len())
                },
                body: trf!(
                    "{} : les ventilateurs et bandes branchés sur ces connecteurs restent éteints \
                     tant que leur nombre de LED est inconnu (0 LED). La configuration automatique \
                     les active avec {} LED chacun, à affiner ensuite si besoin.",
                    devices.into_iter().collect::<Vec<_>>().join(", "),
                    DEFAULT_ARGB_LEDS
                ),
                action: Some((
                    icons::AUTO_AWESOME,
                    "Configuration automatique",
                    Message::AutoConfigureZones,
                )),
                secondary: Some(("Régler à la main", Message::ShowUnsizedZone)),
                notify: true,
                info: false,
            });
        }
        for (heading, body) in crate::desktop::warnings() {
            if self.config.dismissed_notices.contains(heading) {
                continue;
            }
            out.push(Issue {
                key: heading,
                glyph: icons::INFO,
                heading: t(heading).into(),
                body,
                action: Some((
                    icons::SETTINGS,
                    "Voir les réglages",
                    Message::Navigate(Page::Settings),
                )),
                secondary: Some(("Ne plus afficher", Message::DismissNotice(heading))),
                notify: false,
                info: true,
            });
        }
        if self.using_demo {
            out.push(Issue {
                key: "demo",
                glyph: icons::INFO,
                heading: t("Aperçu avec des périphériques virtuels").into(),
                body: t(
                    "Aucun matériel RGB n'est encore détecté : la disposition affichée est une \
                     démonstration.",
                )
                .into(),
                action: Some((icons::REFRESH, "Relancer la détection", Message::Rescan)),
                secondary: None,
                notify: false,
                info: true,
            });
        }
        out
    }

    /// Desktop notifications for new problems while no window is open.
    pub(super) fn notify_issues(&mut self) {
        if self.window.is_some() || crate::args().screenshot_tour.is_some() || self.wizard.is_some()
        {
            return;
        }
        let Some(s) = &self.services else { return };
        for issue in self.issues() {
            if issue.notify && self.notified.insert(issue.key) {
                s.send(ServiceCommand::Notify {
                    summary: issue.heading.clone(),
                    body: issue.body.clone(),
                    action: issue.action.as_ref().map(|(_, label, _)| {
                        (issue.key.to_owned(), crate::i18n::t(label).to_owned())
                    }),
                });
            }
        }
    }

    /// Banners of the home page (problems first, at most two; an
    /// information only when there is no problem) and of the devices page.
    pub(super) fn home_issues_of(all: Vec<Issue>) -> Vec<Issue> {
        let mut shown = Vec::new();
        let problems = all.iter().filter(|i| !i.info).count();
        for issue in all {
            if shown.len() == 2 || (issue.info && problems > 0) {
                continue;
            }
            let info = issue.info;
            shown.push(issue);
            if info {
                break;
            }
        }
        shown
    }

    pub(super) fn sync_banners(&mut self) {
        // One evaluation of the checks for both pages.
        let all = self.issues();
        let devices: Vec<Issue> = all.iter().filter(|i| i.key == "argb").cloned().collect();
        let home = Self::home_issues_of(all);
        self.home_banners
            .sync(home.into_iter().map(|i| (i.key, i)).collect());
        self.device_banners
            .sync(devices.into_iter().map(|i| (i.key, i)).collect());
    }
}
