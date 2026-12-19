//! "Manettes" page (4.6, Linux): the game controllers connected, with what
//! Linux lets TuxRGB set on them (light of the Xbox / HOME button, player
//! lights), their battery, their firmware and how to update it.

use super::motion::button;
use super::widgets::{self, badge, icon, label, small, switch, title_medium};
use super::{empty_state, icons, page_header};
use crate::app::{App, Message};
use crate::controllers::{Battery, BatteryLevel, Controller, Family, LedRole, Link, UsbDrive};
use crate::theme::style::{self, ButtonKind, Surface as Tone};
use crate::theme::tokens::{shape, space};
use iced::widget::{Space, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length, Padding};

/// The page's scrollable (the screenshot tour shows its end).
pub const SCROLL_ID: &str = "controllers-scroll";

/// Fork of the xone driver that is still developed (the original is in
/// maintenance mode and points to it).
const XONE: &str = "https://github.com/dlundqvist/xone";

fn link_chip<'a>(app: &'a App, link: Link) -> Element<'a, Message> {
    let r = &app.roles;
    let glyph = match link {
        Link::Usb => icons::USB,
        Link::Bluetooth => icons::BLUETOOTH,
        Link::XboxAdapter => icons::SETTINGS_INPUT_ANTENNA,
        Link::Other => icons::HELP,
    };
    badge(
        row![
            icon(glyph, 16.0).color(r.on_surface_variant),
            small(link.label())
        ]
        .spacing(space::XS)
        .align_y(Alignment::Center),
        r,
        Tone::Highest,
    )
}

fn battery_chip<'a>(app: &'a App, b: Battery) -> Element<'a, Message> {
    let r = &app.roles;
    // Percentage when the driver gives one, else its level.
    let fill = b.percent.map(u32::from).or(match b.level {
        Some(BatteryLevel::Critical) => Some(5),
        Some(BatteryLevel::Low) => Some(20),
        Some(BatteryLevel::Normal) => Some(55),
        Some(BatteryLevel::High) => Some(85),
        Some(BatteryLevel::Full) => Some(100),
        None => None,
    });
    let glyph = match fill {
        _ if b.charging => icons::BATTERY_ANDROID_BOLT,
        None => icons::BATTERY_ANDROID_QUESTION,
        Some(p) if p <= 10 => icons::BATTERY_ANDROID_ALERT,
        Some(p) if p <= 25 => icons::BATTERY_ANDROID_1,
        Some(p) if p <= 40 => icons::BATTERY_ANDROID_2,
        Some(p) if p <= 55 => icons::BATTERY_ANDROID_3,
        Some(p) if p <= 70 => icons::BATTERY_ANDROID_4,
        Some(p) if p <= 85 => icons::BATTERY_ANDROID_5,
        Some(p) if p < 95 => icons::BATTERY_ANDROID_6,
        Some(_) => icons::BATTERY_ANDROID_FULL,
    };
    let low = fill.is_some_and(|p| p <= 10) && !b.charging;
    let value = match (b.percent, b.level) {
        (Some(p), _) => format!("{p} %"),
        (None, Some(level)) => crate::i18n::t(match level {
            BatteryLevel::Critical => "Batterie très faible",
            BatteryLevel::Low => "Batterie faible",
            BatteryLevel::Normal => "Batterie moyenne",
            BatteryLevel::High => "Batterie bonne",
            BatteryLevel::Full => "Batterie pleine",
        })
        .to_owned(),
        (None, None) => String::new(),
    };
    let value = if b.charging {
        trf!("En charge · {}", value)
    } else {
        value
    };
    badge(
        row![
            icon(glyph, 16.0).color(if low { r.error } else { r.on_surface_variant }),
            small(value)
        ]
        .spacing(space::XS)
        .align_y(Alignment::Center),
        r,
        Tone::Highest,
    )
}

/// A line: icon, title and text on the left, something on the right.
fn line<'a>(
    app: &'a App,
    glyph: char,
    heading: impl crate::i18n::Txt<'a>,
    supporting: Option<Element<'a, Message>>,
    trailing: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let r = &app.roles;
    let mut text_col = column![label(heading)].spacing(space::XXS);
    if let Some(s) = supporting {
        text_col = text_col.push(s);
    }
    let mut row = row![
        container(icon(glyph, 20.0).color(r.on_surface_variant))
            .center_x(Length::Fixed(24.0))
            .padding(Padding {
                top: 1.0,
                ..Padding::ZERO
            }),
        text_col.width(Length::Fill),
    ]
    .spacing(space::M)
    .align_y(Alignment::Center);
    if let Some(t) = trailing {
        row = row.push(t);
    }
    row.into()
}

fn note<'a>(app: &'a App, s: impl crate::i18n::Txt<'a>) -> Element<'a, Message> {
    small(s).color(app.roles.on_surface_variant).into()
}

/// The PlayStation light bar: the RGB effects drive it.
fn light_bar<'a>(app: &'a App, c: &Controller) -> Element<'a, Message> {
    let r = &app.roles;
    // The RGB engine's device for this controller, when it sees one.
    let device = app
        .scene
        .devices
        .iter()
        .find(|d| {
            d.info.kind == tuxrgb_core::DeviceKind::Gamepad && {
                let n = d.info.name.to_ascii_lowercase();
                n.contains("dualsense") || n.contains("dualshock")
            }
        })
        .map(|d| d.info.key.clone());
    let (supporting, action): (&str, Element<'a, Message>) = if c.hidraw_denied {
        (
            "Le moteur RGB n'a pas accès à cette manette : installez l'accès à nouveau (la 4.6 ajoute le Bluetooth).",
            widgets::text_button(
                "Installer l'accès",
                ButtonKind::Tonal,
                r,
                (!app.helper_busy).then_some(Message::StartHardwareSetup),
            )
            .into(),
        )
    } else if let Some(key) = device {
        (
            "Couleur et effets avec le reste de l'éclairage RGB.",
            widgets::text_button(
                "Voir dans Appareils",
                ButtonKind::Tonal,
                r,
                Some(Message::ShowDevice(key)),
            )
            .into(),
        )
    } else {
        (
            "Pas encore vue par le moteur RGB : relancez la détection des appareils.",
            widgets::icon_label_button(
                icons::REFRESH,
                "Détecter",
                ButtonKind::Tonal,
                r,
                Some(Message::Rescan),
            )
            .into(),
        )
    };
    line(
        app,
        icons::PALETTE,
        "Barre lumineuse",
        Some(note(app, supporting)),
        Some(action),
    )
}

fn card<'a>(app: &'a App, c: &'a Controller) -> Element<'a, Message> {
    let r = &app.roles;
    let settings = app
        .config
        .controllers
        .pads
        .get(&c.key)
        .copied()
        .unwrap_or_default();
    let title = c.title();
    // The driver's name under the model's (the connection is in its chip).
    let subtitle = (title != c.name).then(|| c.name.clone());
    let mut chips = row![link_chip(app, c.link)]
        .spacing(space::S)
        .align_y(Alignment::Center);
    if c.usb_drive == Some(UsbDrive::Driven) {
        chips = chips.push(badge(
            row![
                icon(icons::SPORTS_ESPORTS, 16.0).color(r.primary),
                small("Pilotée par TuxRGB")
            ]
            .spacing(space::XS)
            .align_y(Alignment::Center),
            r,
            Tone::Highest,
        ));
    }
    if let Some(b) = c.battery {
        chips = chips.push(battery_chip(app, b));
    }
    let mut names = column![title_medium(title)].spacing(space::XXS);
    if let Some(s) = subtitle {
        names = names.push(small(s).color(r.on_surface_variant));
    }
    let header = row![names.width(Length::Fill), chips]
        .spacing(space::M)
        .align_y(Alignment::Center);

    let mut controls = column![header].spacing(space::L);

    // Wired Xbox controller: TuxRGB can drive it itself (instead of xpad).
    if let Some(state) = &c.usb_drive {
        let key = c.key.clone();
        controls = controls.push(line(
            app,
            icons::SPORTS_ESPORTS,
            "Piloter avec TuxRGB",
            Some(note(
                app,
                "En USB, TuxRGB pilote la manette lui-même à la place du pilote xpad : son voyant devient réglable, sans pilote à installer. Elle reste une manette Xbox pour les jeux et Steam, et revient à xpad quand TuxRGB s'arrête.",
            )),
            Some(switch(settings.drive, r, move |on| {
                Message::ControllerDrive(key.clone(), on)
            })),
        ));
        match state {
            UsbDrive::NeedsAccess if settings.drive => {
                controls = controls.push(line(
                    app,
                    icons::INFO,
                    "Accès à installer",
                    Some(note(
                        app,
                        "TuxRGB doit pouvoir ouvrir la manette USB et créer la manette virtuelle : installez l'accès (mot de passe administrateur), une seule fois.",
                    )),
                    Some(
                        widgets::text_button(
                            "Installer l'accès",
                            ButtonKind::Tonal,
                            r,
                            (!app.helper_busy).then_some(Message::StartHardwareSetup),
                        )
                        .into(),
                    ),
                ));
            }
            UsbDrive::Failed(why) if settings.drive => {
                controls = controls.push(
                    row![
                        icon(icons::ERROR, 16.0).color(r.error),
                        small(trf!(
                            "TuxRGB n'a pas pu piloter la manette ({}) : elle reste à xpad. Désactivez puis réactivez pour réessayer.",
                            crate::i18n::t(why)
                        ))
                        .color(r.error)
                        .width(Length::Fill),
                    ]
                    .spacing(space::XS)
                    .align_y(Alignment::Center),
                );
            }
            _ => {}
        }
    }

    // Light of the Xbox / HOME button.
    if let Some(led) = c.button() {
        let percent = settings
            .button
            .unwrap_or_else(|| crate::controllers::percent(led.value, led.max));
        let caption = match c.family {
            Family::Nintendo => "Voyant du bouton HOME",
            Family::Xbox => "Voyant du bouton Xbox",
            _ => "Voyant du bouton central",
        };
        let key = c.key.clone();
        let mut block = column![
            row![
                icon(icons::LIGHTBULB, 20.0).color(r.on_surface_variant),
                label(caption),
                widgets::hfill(),
                text(if percent == 0 {
                    crate::i18n::t("Éteint").to_owned()
                } else {
                    format!("{percent} %")
                })
                .size(13.0)
                .color(r.on_surface_variant),
            ]
            .spacing(space::M)
            .align_y(Alignment::Center),
            super::motion::slider(0.0..=1.0, f32::from(percent) / 100.0, move |v| {
                Message::ControllerButton(key.clone(), v)
            })
            // One step per level of the light (16 for HOME, 51 for Xbox).
            .step(1.0 / led.max.max(1) as f32)
            .colors(super::motion::SliderColors::standard(r))
            .height(36.0),
        ]
        .spacing(space::XXS);
        if c.driver.starts_with("xone") || c.usb_drive == Some(UsbDrive::Driven) {
            block = block.push(note(
                app,
                "Comme dans l'application Accessoires Xbox. TuxRGB le remet à chaque connexion de la manette.",
            ));
        }
        controls = controls.push(block);
    }

    // Player lights.
    if c.players().next().is_some() {
        let mask = settings.players.unwrap_or_else(|| c.players_mask());
        let mut lights = row![].spacing(space::XS).align_y(Alignment::Center);
        for led in c.players() {
            let LedRole::Player(n) = led.role else {
                continue;
            };
            let on = mask >> (n - 1) & 1 == 1;
            // A dot lit like the light itself, and its number.
            lights = lights.push(
                button(
                    row![
                        widgets::status_dot(if on { r.primary } else { r.outline_variant }),
                        text(n.to_string()).size(13.0),
                    ]
                    .spacing(space::S)
                    .align_y(Alignment::Center)
                    .height(Length::Fixed(20.0)),
                )
                .padding(Padding::from([6.0, 12.0]))
                .style(style::chip(*r, on))
                .on_press(Message::ControllerPlayer(c.key.clone(), n)),
            );
        }
        controls = controls.push(line(
            app,
            icons::FLARE,
            "Voyants joueur",
            Some(note(app, "Choisissez ceux qui restent allumés.")),
            Some(lights.into()),
        ));
    }

    if c.light_bar {
        controls = controls.push(light_bar(app, c));
    }

    // Nothing to set: say why, once.
    if c.leds.is_empty() && !c.light_bar && c.usb_drive.is_none() {
        let bluetooth_xbox = c.family == Family::Xbox && c.link == Link::Bluetooth;
        let why = if bluetooth_xbox {
            "En Bluetooth, la manette Xbox n'accepte aucun réglage de son voyant, même avec l'application Accessoires Xbox sous Windows. Branchez-la en USB : TuxRGB peut alors le régler."
        } else if c.family == Family::Xbox {
            "Le voyant du bouton Xbox de cette manette ne se règle sous Linux qu'avec le pilote xone (câble USB ou adaptateur sans fil Xbox)."
        } else {
            "Linux ne permet de régler aucun voyant de cette manette."
        };
        let action: Option<Element<'a, Message>> = (c.family == Family::Xbox && !bluetooth_xbox)
            .then(|| {
                widgets::icon_label_button(
                    icons::OPEN_IN_NEW,
                    "Pilote xone",
                    ButtonKind::Text,
                    r,
                    Some(Message::OpenUrl(XONE.into())),
                )
                .into()
            });
        controls = controls.push(line(
            app,
            icons::INFO,
            "Aucun voyant réglable",
            Some(note(app, why)),
            action,
        ));
    }

    // Firmware: the version when the driver gives it, the maker's tool.
    let help = c.update_help();
    if c.firmware.is_some() || help.is_some() {
        let version = match &c.firmware {
            Some(v) => trf!("Version {}", v),
            None => crate::i18n::t("Version non communiquée par le pilote").to_owned(),
        };
        let mut supporting =
            column![small(version).color(r.on_surface_variant)].spacing(space::XXS);
        if let Some((how, _)) = help {
            supporting = supporting.push(note(app, how));
        }
        controls = controls.push(line(
            app,
            icons::SYSTEM_UPDATE_ALT,
            "Firmware",
            Some(supporting.into()),
            help.map(|(_, url)| {
                widgets::icon_label_button(
                    icons::OPEN_IN_NEW,
                    "Mettre à jour",
                    ButtonKind::Tonal,
                    r,
                    Some(Message::OpenUrl(url.into())),
                )
                .into()
            }),
        ));
    }

    if let Some(e) = &c.error {
        controls = controls.push(
            row![
                icon(icons::ERROR, 16.0).color(r.error),
                small(trf!("Voyant non modifié : {}", e))
                    .color(r.error)
                    .width(Length::Fill),
            ]
            .spacing(space::XS)
            .align_y(Alignment::Center),
        );
    }

    let tile = container(icon(icons::SPORTS_ESPORTS, 48.0).color(r.on_secondary_container))
        .center_x(Length::Fixed(96.0))
        .center_y(Length::Fixed(96.0))
        .style(style::card(*r, Tone::Secondary, shape::LARGE));

    container(
        row![tile, controls.width(Length::Fill)]
            .spacing(space::XL)
            .align_y(Alignment::Start),
    )
    .padding(space::XL)
    .style(style::card(*r, Tone::Low, shape::EXTRA_LARGE))
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let header = page_header(
        app,
        "Manettes",
        "Les manettes de jeu connectées : leurs voyants, leur batterie et leur firmware.",
        widgets::icon_label_button(
            icons::REFRESH,
            "Détecter",
            ButtonKind::Tonal,
            r,
            Some(Message::ControllersRescan),
        )
        .into(),
    );
    let notes = column![
        note(
            app,
            "Bouton Xbox : réglé par TuxRGB lui-même en USB, ou par le pilote xone avec l'adaptateur sans fil Xbox. Manettes Switch : par Linux (hid-nintendo). La barre lumineuse des manettes PlayStation suit l'éclairage RGB.",
        ),
        note(
            app,
            "Les mises à jour du firmware passent par les outils des fabricants : TuxRGB indique lesquels, il ne flashe rien lui-même.",
        ),
    ]
    .spacing(space::S);
    let body: Element<'_, Message> = if app.controllers.is_empty() {
        column![
            empty_state(
                app,
                icons::SPORTS_ESPORTS,
                "Aucune manette",
                "Branchez une manette en USB ou connectez-la en Bluetooth : elle apparaît ici d'elle-même.",
            ),
            container(notes).padding(space::XL),
        ]
        .into()
    } else {
        let mut follow = column![widgets::setting_row(
            icons::NIGHTS_STAY,
            "Suivre l'éclairage",
            "Les voyants des manettes s'éteignent avec les LED (interrupteur, écrans éteints, veille) et se rallument avec elles.",
            switch(
                app.config.controllers.follow_lighting,
                r,
                Message::ControllersFollowLighting,
            ),
            r,
        )];
        if app.config.controllers.follow_lighting && !app.effective_output() {
            follow = follow.push(
                container(note(
                    app,
                    "L'éclairage est éteint : les voyants des manettes aussi, jusqu'à ce qu'il revienne.",
                ))
                .padding(Padding {
                    left: 56.0,
                    bottom: space::M,
                    ..Padding::ZERO
                }),
            );
        }
        let follow = container(follow)
            .padding(Padding::from([space::XS, space::L]))
            .style(style::card(*r, Tone::Low, shape::EXTRA_LARGE));
        let mut col = column![follow].spacing(space::L);
        for c in &app.controllers {
            col = col.push(card(app, c));
        }
        col = col.push(container(notes).padding(Padding {
            left: space::S,
            right: space::S,
            ..Padding::ZERO
        }));
        col = col.push(Space::new().height(space::XL));
        super::transition::smooth_scroll(
            scrollable(container(col).padding(Padding {
                right: space::M,
                ..Padding::ZERO
            }))
            .id(SCROLL_ID)
            .height(Length::Fill),
            r,
        )
    };
    column![header, Space::new().height(space::XL), body]
        .height(Length::Fill)
        .into()
}
