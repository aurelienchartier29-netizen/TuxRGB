//! Network lights: searched, paired, added, removed.

use super::*;

impl App {
    /// The network lights changed: the engine restarts with them.
    pub(super) fn push_network(&mut self) {
        if let Some(s) = &self.services {
            s.bridge(BridgeCommand::SetNetwork(Box::new(
                self.config.network.clone(),
            )));
        }
        self.mark_dirty();
    }

    /// Adds a network light (paired already, if it needs to be).
    pub(super) fn add_net_light(&mut self, light: NetLight) -> Task<Message> {
        let name = light.name();
        self.net
            .found
            .retain(|f| !(f.brand() == light.brand() && f.host() == light.host()));
        self.config.network.add(light);
        self.net.host.clear();
        self.net.leds.clear();
        self.net.status = None;
        self.push_network();
        self.snackbar(trf!("« {} » ajouté : le moteur redémarre…", name))
    }

    pub(super) fn on_net_add_manual(&mut self) -> Task<Message> {
        let host = self.net.host.trim().to_owned();
        if !tuxrgb_openrgb::network::valid_host(&host) {
            self.net.status = Some(Err(crate::i18n::t("Adresse invalide").to_owned()));
            return Task::none();
        }
        if self.net.probing {
            return Task::none();
        }
        self.net.probing = true;
        self.net.status = None;
        let brand = self.net.brand;
        let leds = self.net.leds.parse::<usize>().ok().map(|n| n.min(4096));
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    tuxrgb_openrgb::network::probe(brand, &host, leds, Duration::from_secs(3))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            Message::NetProbed,
        )
    }

    pub(super) fn on_net_probed(&mut self, result: Result<NetLight, String>) -> Task<Message> {
        self.net.probing = false;
        match result {
            Ok(light) if light.needs_pairing() => {
                let name = light.name();
                self.net
                    .found
                    .retain(|f| !(f.brand() == light.brand() && f.host() == light.host()));
                self.net.found.insert(0, light);
                self.net.host.clear();
                self.net.status = Some(Ok(trf!(
                    "« {} » trouvé : suivez l'indication, puis « Associer ».",
                    name
                )));
                Task::none()
            }
            Ok(light) => self.add_net_light(light),
            Err(e) => {
                self.net.status = Some(Err(trf!(
                    "{} introuvable : {}",
                    self.net.brand.label(),
                    crate::i18n::t(&e)
                )));
                Task::none()
            }
        }
    }

    pub(super) fn on_net_add(&mut self, light: NetLight) -> Task<Message> {
        if !light.needs_pairing() {
            return self.add_net_light(light);
        }
        if self.net.pairing.is_some() {
            return Task::none();
        }
        self.net.pairing = Some((light.brand(), light.host().to_owned()));
        self.net.status = None;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    tuxrgb_openrgb::network::pair(light, Duration::from_secs(5))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            },
            Message::NetPaired,
        )
    }

    pub(super) fn on_net_paired(&mut self, result: Result<NetLight, String>) -> Task<Message> {
        self.net.pairing = None;
        match result {
            Ok(light) => self.add_net_light(light),
            Err(e) => {
                self.net.status =
                    Some(Err(trf!("Association impossible : {}", crate::i18n::t(&e))));
                Task::none()
            }
        }
    }

    pub(super) fn on_net_hue_entertainment(&mut self, on: bool) -> Task<Message> {
        if let Some(b) = self.config.network.hue.as_mut()
            && b.entertainment != on
        {
            b.entertainment = on;
            self.push_network();
        }
        Task::none()
    }

    pub(super) fn on_net_search(&mut self) -> Task<Message> {
        if self.net.searching {
            return Task::none();
        }
        self.net.searching = true;
        self.net.status = None;
        Task::perform(
            async {
                tokio::task::spawn_blocking(|| {
                    tuxrgb_openrgb::network::discover(Duration::from_millis(1500))
                })
                .await
                .unwrap_or_default()
            },
            Message::NetFound,
        )
    }

    pub(super) fn on_net_found(&mut self, found: Vec<NetLight>) -> Task<Message> {
        self.net.searching = false;
        self.net.searched = true;
        // Typed in and waiting to be paired: kept.
        let mut list: Vec<NetLight> = self
            .net
            .found
            .drain(..)
            .filter(tuxrgb_openrgb::NetLight::needs_pairing)
            .collect();
        for f in found {
            let known = self.config.network.contains(f.brand(), f.host())
                // A paired Hue bridge or Nanoleaf found again.
                || list
                    .iter()
                    .any(|l| l.brand() == f.brand() && l.host() == f.host());
            if !known {
                list.push(f);
            }
        }
        self.net.found = list;
        Task::none()
    }
}
