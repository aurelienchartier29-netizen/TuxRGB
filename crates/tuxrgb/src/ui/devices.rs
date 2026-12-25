//! Devices: list with per-device control + editable setup canvas.

use super::motion::button;
use super::room::{WORDS, beside};
use super::widgets::{self, badge, icon, icon_filled, label, muted, small, switch, title_medium};
use super::{empty_state, icons, page_header};
use crate::app::{App, DeviceTab, Message};
use crate::theme::style::{self, ButtonKind, Surface};
use crate::theme::to_iced;
use crate::theme::tokens::{shape, space, typescale};
use iced::widget::{Space, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use tuxrgb_core::layout::Target;
use tuxrgb_core::lighting::{self, MAX_PARTS};
use tuxrgb_core::{DeviceKey, DeviceKind, EffectKind, PartLighting, Rgb, SceneDevice, ZoneKind};

pub fn kind_icon(kind: DeviceKind) -> char {
    match kind {
        DeviceKind::Motherboard => icons::DEVELOPER_BOARD,
        DeviceKind::Dram => icons::MEMORY_ALT,
        DeviceKind::Gpu => icons::VIDEOGAME_ASSET,
        DeviceKind::Cooler => icons::MODE_FAN,
        DeviceKind::LedStrip => icons::LINEAR_SCALE,
        DeviceKind::Keyboard | DeviceKind::Keypad => icons::KEYBOARD,
        DeviceKind::Mouse => icons::MOUSE,
        DeviceKind::MouseMat => icons::ASPECT_RATIO,
        DeviceKind::Headset | DeviceKind::HeadsetStand => icons::HEADPHONES,
        DeviceKind::Gamepad => icons::SPORTS_ESPORTS,
        DeviceKind::Light => icons::LIGHTBULB,
        DeviceKind::Speaker => icons::SPEAKER,
        DeviceKind::Storage => icons::HARD_DRIVE,
        DeviceKind::Case => icons::DEPLOYED_CODE,
        DeviceKind::Microphone => icons::MIC,
        DeviceKind::Laptop => icons::LAPTOP_CHROMEBOOK,
        DeviceKind::Monitor => icons::MONITOR,
        DeviceKind::Virtual | DeviceKind::Accessory | DeviceKind::Unknown => icons::CATEGORY,
    }
}

fn device_row<'a>(app: &'a App, index: usize, d: &'a SceneDevice) -> Element<'a, Message> {
    let r = &app.roles;
    let selected = app.selected_device == Some(index);
    let info = &d.info;
    let mut badges = row![badge(
        small(trf!("{} LED", info.led_count)),
        r,
        Surface::Highest
    )]
    .spacing(space::XS);
    if info.is_virtual {
        badges = badges.push(badge(small("Démo"), r, Surface::Tertiary));
    }
    let unsized_zones = info.zones.iter().filter(|z| z.needs_size()).count();
    if unsized_zones > 0 {
        badges = badges.push(badge(
            small(if unsized_zones == 1 {
                crate::i18n::t("1 zone ARGB à configurer").to_owned()
            } else {
                trf!("{} zones ARGB à configurer", unsized_zones)
            }),
            r,
            Surface::Tertiary,
        ));
    }
    if d.paint.active() {
        badges = badges.push(badge(
            small(trf!("{} LED peintes", d.paint.colors.len())),
            r,
            Surface::Secondary,
        ));
    }
    let custom = lighting::custom_parts(info, Some(&d.lighting));
    if custom > 0 {
        badges = badges.push(badge(
            small(if custom == 1 {
                crate::i18n::t("1 zone personnalisée").to_owned()
            } else {
                trf!("{} zones personnalisées", custom)
            }),
            r,
            Surface::Secondary,
        ));
    }
    if let Some(mode) = &info.hardware_mode {
        badges = badges.push(badge(
            small(trf!("Effet matériel : {}", mode)),
            r,
            Surface::Tertiary,
        ));
    }
    if let Some(b) = app.config.device_brightness.get(&info.key) {
        badges = badges.push(badge(
            small(trf!("Luminosité {} %", (b * 100.0).round() as u32)),
            r,
            Surface::Secondary,
        ));
    }
    let hidden = app.config.hidden_on_canvas.contains(&info.key);
    if hidden {
        badges = badges.push(badge(small("Masqué sur le canvas"), r, Surface::Highest));
    }
    if !info.controllable && info.led_count > 0 {
        badges = badges.push(badge(small("Aucun mode pilotable"), r, Surface::Error));
    } else if info.single_color {
        badges = badges.push(badge(small("Couleur unique"), r, Surface::Highest));
    }
    let leading = container(icon_filled(kind_icon(info.kind), 26.0))
        .center_x(Length::Fixed(52.0))
        .center_y(Length::Fixed(52.0))
        .style(style::card(
            *r,
            if selected {
                Surface::Primary
            } else {
                Surface::Highest
            },
            shape::LARGE_INCREASED,
        ));
    let mut trailing = row![].spacing(space::S).align_y(Alignment::Center);
    // Shown / hidden on the canvas (it stays connected and lit).
    trailing = trailing.push(widgets::round_icon_button(
        if hidden {
            icons::VISIBILITY_OFF
        } else {
            icons::VISIBILITY
        },
        r,
        hidden,
        Some(Message::ToggleHidden(info.key.clone())),
    ));
    if info.controllable {
        trailing = trailing.push(widgets::round_icon_button(
            icons::HIGHLIGHT,
            r,
            false,
            (d.enabled).then_some(Message::Identify(info.id)),
        ));
    }
    if !info.is_virtual {
        let key = info.key.clone();
        trailing = trailing.push(switch(d.enabled, r, move |on| {
            Message::ToggleDevice(key.clone(), on)
        }));
    }
    button(
        row![
            leading,
            beside(
                column![
                    title_medium(info.display_name()),
                    small(format!(
                        "{} · {}",
                        if info.vendor.is_empty() {
                            crate::i18n::t("Fabricant inconnu")
                        } else {
                            info.vendor.as_str()
                        },
                        crate::i18n::t(info.kind.label())
                    ))
                    .color(r.on_surface_variant),
                    badges.wrap().vertical_spacing(space::XS),
                ]
                .spacing(space::XS),
                WORDS,
                trailing,
                space::M
            ),
        ]
        .spacing(space::L)
        .align_y(Alignment::Center),
    )
    .padding(space::L)
    .width(Length::Fill)
    .style(style::card_button(
        *r,
        selected,
        if selected { 1.0 } else { 0.0 },
    ))
    .on_press(Message::CanvasSelect(Some(Target::device(index))))
    .into()
}

/// Warning shown while addressable headers have no LED count: whatever is
/// plugged there (fans, strips) stays dark until it is set.
fn zone_kind_label(kind: ZoneKind) -> &'static str {
    match kind {
        ZoneKind::Single => "LED unique",
        ZoneKind::Linear => "Linéaire",
        ZoneKind::Ring => "Anneau",
        ZoneKind::Matrix => "Matrice",
    }
}

/// Choice shown by the lighting buttons of a part (or of a whole device;
/// none when its parts differ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Light {
    /// Follows the global effect.
    Global,
    /// An effect of its own.
    Own,
    Color,
    Off,
}

fn light_of(p: &PartLighting) -> Light {
    match p {
        PartLighting::Effect => Light::Global,
        PartLighting::Own { .. } => Light::Own,
        PartLighting::Color { .. } => Light::Color,
        PartLighting::Off => Light::Off,
    }
}

/// Round colour swatch (opens the picker), as on the Effects page.
fn swatch(app: &App, c: Rgb, open: bool, on_press: Message) -> Element<'_, Message> {
    let r = &app.roles;
    let col = to_iced(c);
    let (ring, hover_ring) = if open {
        (r.primary, r.primary)
    } else {
        (r.outline_variant, r.on_surface_variant)
    };
    button(Space::new().width(30).height(30))
        .padding(0)
        .style(move |_, status| iced::widget::button::Style {
            background: Some(iced::Background::Color(col)),
            border: iced::Border {
                color: match status {
                    iced::widget::button::Status::Hovered
                    | iced::widget::button::Status::Pressed => hover_ring,
                    _ => ring,
                },
                width: 3.0,
                radius: 15.0.into(),
            },
            ..Default::default()
        })
        .on_press(on_press)
        .into()
}

/// The four choices of a part (or of the whole device): global effect,
/// an effect of its own, a fixed colour, off.
fn light_options() -> [(Light, char, &'static str); 4] {
    [
        (Light::Global, icons::AUTO_AWESOME, "Effet global"),
        (Light::Own, icons::AUTO_AWESOME_MOTION, "Effet propre"),
        (Light::Color, icons::PALETTE, "Couleur"),
        (Light::Off, icons::POWER_SETTINGS_NEW, "Éteint"),
    ]
}

/// What a part of a zone shows (`zone == usize::MAX`: the whole device):
/// the four choices, then its colour swatch or its own effect's button.
fn part_controls<'a>(
    app: &'a App,
    key: &DeviceKey,
    zone: usize,
    part: usize,
    value: Option<&PartLighting>,
) -> Element<'a, Message> {
    let r = &app.roles;
    let whole = zone == usize::MAX;
    let k = key.clone();
    let current = value.cloned();
    // A new own effect starts from the global one (minus the GPU shader,
    // which only exists once).
    let first_effect = if app.config.effect == EffectKind::Shader {
        EffectKind::RainbowWave
    } else {
        app.config.effect
    };
    let choices = widgets::choice_row(light_options(), value.map(light_of), r, move |l| {
        let k = k.clone();
        match (l, whole) {
            (Light::Global, true) => Message::SetDeviceLighting(k, PartLighting::Effect),
            (Light::Off, true) => Message::SetDeviceLighting(k, PartLighting::Off),
            (Light::Global, false) => Message::SetPartLighting(k, zone, part, PartLighting::Effect),
            (Light::Off, false) => Message::SetPartLighting(k, zone, part, PartLighting::Off),
            (Light::Own, _) => match &current {
                Some(PartLighting::Own { .. }) => Message::OpenOwnEditor(k, zone, part),
                _ => Message::SetOwnEffect(k, zone, part, first_effect),
            },
            (Light::Color, _) => Message::OpenPartPicker(k, zone, part),
        }
    });
    let extra: Option<Element<'a, Message>> = match value {
        Some(PartLighting::Color { color }) => {
            let open = app.part_picker == Some((key.clone(), zone, part));
            Some(swatch(
                app,
                *color,
                open,
                Message::OpenPartPicker(key.clone(), zone, part),
            ))
        }
        Some(PartLighting::Own { effect, .. }) => {
            let open = app.own_editor == Some((key.clone(), zone, part));
            Some(
                button(
                    container(icon(super::dashboard::effect_icon(*effect), 18.0))
                        .center_x(Length::Fixed(30.0))
                        .center_y(Length::Fixed(30.0)),
                )
                .padding(0)
                .style(style::icon_button(app.roles, open))
                .on_press(Message::OpenOwnEditor(key.clone(), zone, part))
                .into(),
            )
        }
        _ => None,
    };
    match extra {
        Some(e) => row![container(choices).width(Length::Fill), e]
            .spacing(space::S)
            .align_y(Alignment::Center)
            .into(),
        None => choices,
    }
}

/// Button that flashes a part (`zone == usize::MAX`: the whole device).
fn identify_button<'a>(
    app: &'a App,
    key: &DeviceKey,
    zone: usize,
    part: usize,
    device_id: u32,
) -> Element<'a, Message> {
    widgets::round_icon_button(
        icons::HIGHLIGHT,
        &app.roles,
        false,
        Some(if zone == usize::MAX {
            Message::Identify(device_id)
        } else {
            Message::IdentifyPart(key.clone(), zone, part)
        }),
    )
    .into()
}

/// A card of the sheet (M3 Expressive: a tonal surface, large corners).
fn sheet_card<'a>(app: &App, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(space::L)
        .width(Length::Fill)
        .style(style::card(app.roles, Surface::High, shape::LARGE))
        .into()
}

/// Heading of a card: an icon, a title, a line under it and a control.
fn card_heading<'a>(
    app: &App,
    glyph: char,
    title: impl crate::i18n::Txt<'a>,
    supporting: impl crate::i18n::Txt<'a>,
    trailing: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let r = &app.roles;
    let words =
        column![label(title), small(supporting).color(r.on_surface_variant)].spacing(space::XXS);
    row![
        icon(glyph, 20.0).color(r.primary),
        match trailing {
            Some(t) => beside(words, WORDS, t, space::M),
            None => words.width(Length::Fill).into(),
        }
    ]
    .spacing(space::M)
    .align_y(Alignment::Center)
    .into()
}

/// What expands under a part's row: its colour picker.
fn part_picker<'a>(
    app: &'a App,
    key: &DeviceKey,
    zone: usize,
    part: usize,
    value: Option<&PartLighting>,
) -> Option<Element<'a, Message>> {
    let target = Some((key.clone(), zone, part));
    let mut col = column![].spacing(space::S);
    let mut any = false;
    // Colour picker.
    let open = app.part_picker == target;
    if open || app.part_picker_last == target {
        let color = match value {
            Some(PartLighting::Color { color }) => *color,
            _ => Rgb::from_hex(&app.hex_input).unwrap_or(Rgb::WHITE),
        };
        col = col.push(
            super::transition::reveal(
                open,
                r_surface(app),
                super::effects::color_editor(app, color),
            )
            .on_hidden(Message::PartPickerHidden),
        );
        any = true;
    }
    any.then(|| col.into())
}

/// Name of a part for titles: the device, a zone, or a fan of a header.
fn part_name(app: &App, key: &DeviceKey, zone: usize, part: usize) -> (String, String) {
    let Some(d) = app.scene.devices.iter().find(|d| d.info.key == *key) else {
        return (String::new(), String::new());
    };
    let device = d.info.display_name().to_owned();
    if zone == usize::MAX {
        return (device, crate::i18n::t("Tout l'appareil").to_owned());
    }
    let zone_name = d
        .info
        .zones
        .get(zone)
        .map(|z| crate::i18n::t(&z.name).to_owned())
        .unwrap_or_default();
    let split = d.segments.iter().any(|s| s.zone == zone && !s.channel);
    if split {
        (
            trf!("Ventilateur {}", part + 1),
            format!("{device} · {zone_name}"),
        )
    } else {
        (zone_name, device)
    }
}

/// The effect a part plays on its own (every effect but the GPU shader,
/// which only exists once) and its settings, as on the Effects page. Shown
/// under the canvas, which keeps showing the result live.
fn own_panel<'a>(
    app: &'a App,
    key: &DeviceKey,
    zone: usize,
    part: usize,
    effect: EffectKind,
) -> Element<'a, Message> {
    let r = &app.roles;
    let (name, context) = part_name(app, key, zone, part);
    let mut chips = row![].spacing(space::XS);
    for kind in EffectKind::ALL {
        if kind == EffectKind::Shader {
            continue;
        }
        let selected = kind == effect;
        let content = row![
            icon(super::dashboard::effect_icon(kind), 16.0),
            small(crate::i18n::t(kind.name()).to_owned())
        ]
        .spacing(space::XS)
        .align_y(Alignment::Center);
        chips = chips.push(
            button(content)
                .padding(Padding::from([6.0, 12.0]))
                .style(style::chip(*r, selected))
                .on_press(Message::SetOwnEffect(key.clone(), zone, part, kind)),
        );
    }
    // The AI effects too (4.2): a copy of their settings for this part.
    let mut mine = row![].spacing(space::XS);
    for ai in &app.config.ai_effects {
        mine = mine.push(
            button(
                row![icon(icons::AUTO_AWESOME, 16.0), small(ai.name.as_str())]
                    .spacing(space::XS)
                    .align_y(Alignment::Center),
            )
            .padding(Padding::from([6.0, 12.0]))
            .style(style::chip(*r, false))
            .on_press(Message::SetOwnAi(key.clone(), zone, part, ai.id)),
        );
    }
    let header = row![
        widgets::round_icon_button(
            icons::ARROW_BACK,
            r,
            false,
            Some(Message::OpenOwnEditor(key.clone(), zone, part)),
        ),
        super::motion::shape_badge(
            super::dashboard::effect_icon(effect),
            52.0,
            9,
            r.tertiary_container,
            r.on_tertiary_container,
        ),
        column![
            widgets::title(trf!("Effet propre · {}", name)),
            small(context).color(r.on_surface_variant),
        ]
        .spacing(space::XXS)
        .width(Length::Fill),
    ]
    .spacing(space::M)
    .align_y(Alignment::Center);
    let body = column![
        sheet_card(
            app,
            column![
                card_heading(
                    app,
                    icons::AUTO_AWESOME_MOTION,
                    "Un effet rien qu'à lui",
                    "Il couvre ce composant comme s'il était tout le setup.",
                    None,
                ),
                row![
                    widgets::hfill(),
                    widgets::icon_label_button(
                        icons::AUTO_AWESOME,
                        "Suivre l'effet global",
                        ButtonKind::Tonal,
                        r,
                        Some(Message::SetPartLighting(
                            key.clone(),
                            zone,
                            part,
                            PartLighting::Effect
                        )),
                    ),
                ],
            ]
            .spacing(space::S)
        ),
        chips.wrap().vertical_spacing(space::XS),
    ]
    .spacing(space::M);
    let body = if app.config.ai_effects.is_empty() {
        body
    } else {
        body.push(
            column![
                label("Mes effets IA"),
                mine.wrap().vertical_spacing(space::XS)
            ]
            .spacing(space::S),
        )
    };
    let body = column![
        body,
        super::effects::param_controls(
            app,
            effect,
            super::effects::ParamScope::Part(key.clone(), zone, part),
        ),
    ]
    .spacing(space::M);
    column![
        header,
        super::transition::smooth_scroll(
            scrollable(container(body).padding(Padding {
                right: space::M,
                ..Padding::ZERO
            }))
            .height(Length::Fill),
            r
        ),
    ]
    .spacing(space::L)
    .height(Length::Fill)
    .into()
}

fn r_surface(app: &App) -> iced::Color {
    app.roles.surface_container
}

/// M3 filter chip (one of a set of choices).
fn chip<'a>(
    app: &'a App,
    caption: &'a str,
    selected: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let content: Element<'a, Message> = if selected {
        row![icon(icons::CHECK, 16.0), small(caption)]
            .spacing(space::XS)
            .align_y(Alignment::Center)
            .into()
    } else {
        small(caption).into()
    };
    button(content)
        .padding(Padding::from([6.0, 14.0]))
        .style(style::chip(app.roles, selected))
        .on_press(on_press)
        .into()
}

/// Compact − / + of a fan's LED count.
fn small_step(app: &App, glyph: char, on_press: Option<Message>) -> Element<'_, Message> {
    button(
        container(icon(glyph, 14.0))
            .center_x(Length::Fixed(18.0))
            .center_y(Length::Fixed(18.0)),
    )
    .padding(2)
    .style(style::icon_button(app.roles, false))
    .on_press_maybe(on_press)
    .into()
}

/// Lighting of a whole device: the value shared by every part, or `None`
/// when they differ.
fn device_value(d: &SceneDevice) -> Option<PartLighting> {
    let mut seen: Option<&PartLighting> = None;
    let none = lighting::ZoneLighting::default();
    for (zi, zone) in d.info.zones.iter().enumerate() {
        let z = d.lighting.get(&zi).unwrap_or(&none);
        for part in 0..lighting::parts_of(zone, Some(z)) {
            let v = z.part_ref(part);
            match seen {
                None => seen = Some(v),
                Some(s) if s != v => return None,
                _ => {}
            }
        }
    }
    Some(seen.cloned().unwrap_or_default())
}

/// The device's peripherals-style effects (keyboards, mice, WiZ scenes):
/// TuxRGB lets go of it while one runs.
fn hardware_card<'a>(app: &'a App, d: &'a SceneDevice) -> Option<Element<'a, Message>> {
    let info = &d.info;
    let peripheral = matches!(
        info.kind,
        DeviceKind::Keyboard
            | DeviceKind::Keypad
            | DeviceKind::Mouse
            | DeviceKind::MouseMat
            | DeviceKind::Headset
            | DeviceKind::HeadsetStand
            | DeviceKind::Gamepad
            | DeviceKind::Microphone
            | DeviceKind::Speaker
            // Network bulbs (Philips WiZ scenes).
            | DeviceKind::Light
    );
    if info.hardware_modes.is_empty() || !(peripheral || info.hardware_mode.is_some()) {
        return None;
    }
    let current = info.hardware_mode.clone();
    let wanted = app.config.hardware_modes.get(&info.key).cloned();
    let shown = wanted.or(current);
    let mut chips = row![chip(
        app,
        "Effets TuxRGB",
        shown.is_none(),
        Message::SetHardwareMode(info.key.clone(), None)
    )]
    .spacing(space::XS);
    for m in &info.hardware_modes {
        chips = chips.push(chip(
            app,
            m.as_str(),
            shown.as_deref() == Some(m.as_str()),
            Message::SetHardwareMode(info.key.clone(), Some(m.clone())),
        ));
    }
    Some(sheet_card(
        app,
        column![
            card_heading(
                app,
                icons::AUTO_AWESOME,
                "Effet de l'appareil",
                if shown.is_some() {
                    "L'appareil joue son propre effet (réactions aux touches…) : TuxRGB n'y envoie \
                     plus de couleurs, mais l'éteint toujours à l'arrêt du PC."
                } else {
                    "Suit les effets de TuxRGB. Choisissez un effet intégré pour laisser \
                     l'appareil le jouer lui-même."
                },
                None,
            ),
            chips.wrap().vertical_spacing(space::XS),
        ]
        .spacing(space::M),
    ))
}

/// Lighting tab: what the whole device, each zone and each fan shows.
fn lighting_tab<'a>(app: &'a App, index: usize, d: &'a SceneDevice) -> Element<'a, Message> {
    let r = &app.roles;
    let info = &d.info;
    let mut col = column![].spacing(space::M);
    if let Some(card) = hardware_card(app, d) {
        col = col.push(card);
    }
    // Playing its own effect: TuxRGB's zone settings do not apply.
    if info.hardware_mode.is_some() {
        return col.into();
    }
    // Every LED its own colour (3.7): keys of a keyboard, LEDs of a strip.
    if info.controllable && !info.single_color && info.led_count >= 2 {
        let painted = d.paint.colors.len();
        col = col.push(sheet_card(
            app,
            card_heading(
                app,
                icons::FORMAT_PAINT,
                "LED par LED",
                if painted > 0 {
                    trf!("{} LED peintes, les autres suivent l'effet.", painted)
                } else if info.kind == DeviceKind::Keyboard {
                    crate::i18n::t("Une couleur pour chaque touche, peinte à la souris.").to_owned()
                } else {
                    crate::i18n::t("Une couleur pour chaque LED, peinte à la souris.").to_owned()
                },
                Some(
                    widgets::icon_label_button(
                        icons::EDIT,
                        "Peindre",
                        ButtonKind::Tonal,
                        r,
                        Some(Message::OpenLedEditor(Some(info.key.clone()))),
                    )
                    .into(),
                ),
            ),
        ));
    }
    if !info.controllable {
        return col
            .push(muted(
                "Cet appareil n'a aucun mode que TuxRGB peut piloter.",
                r,
            ))
            .into();
    }
    // The whole device at once (the only choice for single-colour ones).
    if info.zones.len() > 1 || info.single_color {
        let whole = device_value(d);
        let mut card = column![
            card_heading(
                app,
                icons::DEVICES,
                "Tout l'appareil",
                if info.single_color {
                    "Une seule couleur pour tout l'appareil (limite du contrôleur)."
                } else {
                    "Le même choix pour toutes ses zones et tous ses ventilateurs."
                },
                Some(identify_button(app, &info.key, usize::MAX, 0, info.id)),
            ),
            part_controls(app, &info.key, usize::MAX, 0, whole.as_ref()),
        ]
        .spacing(space::M);
        if let Some(p) = part_picker(app, &info.key, usize::MAX, 0, whole.as_ref()) {
            card = card.push(p);
        }
        col = col.push(sheet_card(app, card));
    }
    if info.single_color {
        return col.into();
    }
    for (zi, z) in info.zones.iter().enumerate() {
        if z.led_count == 0 {
            continue;
        }
        let zl = d.lighting.get(&zi).cloned().unwrap_or_default();
        let parts = lighting::parts_of(z, Some(&zl));
        let supporting = if parts > 1 {
            trf!("{} LED · {} ventilateurs", z.led_count, parts)
        } else {
            trf!(
                "{} · {} LED",
                crate::i18n::t(zone_kind_label(z.kind)),
                z.led_count
            )
        };
        let glyph = if parts > 1 {
            icons::MODE_FAN
        } else {
            icons::SETTINGS_INPUT_COMPONENT
        };
        if parts <= 1 {
            let mut card = column![
                card_heading(
                    app,
                    glyph,
                    crate::i18n::t(&z.name).to_owned(),
                    supporting,
                    Some(identify_button(app, &info.key, zi, 0, info.id)),
                ),
                part_controls(app, &info.key, zi, 0, Some(zl.part_ref(0))),
            ]
            .spacing(space::M);
            if let Some(p) = part_picker(app, &info.key, zi, 0, Some(zl.part_ref(0))) {
                card = card.push(p);
            }
            col = col.push(sheet_card(app, card));
            continue;
        }
        // A header split into fans: one line per fan, its number selects it
        // on the canvas.
        let mut card = column![card_heading(
            app,
            glyph,
            crate::i18n::t(&z.name).to_owned(),
            supporting,
            None,
        )]
        .spacing(space::M);
        for part in 0..parts {
            let segment = d
                .segments
                .iter()
                .position(|s| s.zone == zi && s.part == part && !s.channel);
            let on_canvas = segment.is_some_and(|s| app.selected_segment == Some(s))
                && app.selected_device == Some(index);
            let number = button(
                container(text((part + 1).to_string()).size(13.0))
                    .center_x(Length::Fixed(28.0))
                    .center_y(Length::Fixed(28.0)),
            )
            .padding(0)
            .style(style::chip(*r, on_canvas))
            .on_press_maybe(
                segment.map(|s| Message::CanvasSelect(Some(Target::segment(index, s)))),
            );
            card = card.push(
                row![
                    number,
                    label(trf!("Ventilateur {}", part + 1)).width(Length::Fill),
                    identify_button(app, &info.key, zi, part, info.id),
                ]
                .spacing(space::S)
                .align_y(Alignment::Center),
            );
            card = card.push(part_controls(
                app,
                &info.key,
                zi,
                part,
                Some(zl.part_ref(part)),
            ));
            if let Some(p) = part_picker(app, &info.key, zi, part, Some(zl.part_ref(part))) {
                card = card.push(p);
            }
        }
        col = col.push(sheet_card(app, card));
    }
    col.into()
}

/// Connectors tab: LED counts of the addressable (ARGB) headers – OpenRGB
/// cannot know how many LEDs are plugged in –, fans per header and LEDs per
/// fan.
fn headers_tab<'a>(app: &'a App, d: &'a SceneDevice) -> Element<'a, Message> {
    let r = &app.roles;
    let info = &d.info;
    let mut col = column![].spacing(space::M);
    for (zi, z) in info.zones.iter().enumerate() {
        if !z.resizable() {
            continue;
        }
        let key = info.key.clone();
        let editable = !info.is_virtual;
        let value = app
            .zone_edits
            .get(&(key.clone(), zi))
            .cloned()
            .unwrap_or_else(|| z.led_count.to_string());
        let changed = value
            .parse::<usize>()
            .ok()
            .is_some_and(|v| v != z.led_count);
        let (k1, k2, k3, k4) = (key.clone(), key.clone(), key.clone(), key.clone());
        let mut input = text_input("LED", &value)
            .width(Length::Fixed(64.0))
            .padding(8)
            .size(14.0);
        if editable {
            input = input
                .on_input(move |v| Message::ZoneSizeInput(k1.clone(), zi, v))
                .on_submit(Message::ApplyZoneSize(k4.clone(), zi));
        }
        let stepper = row![
            widgets::round_icon_button(
                icons::REMOVE,
                r,
                false,
                editable.then(|| Message::ZoneSizeStep(k2, zi, -1)),
            ),
            super::transition::text_field(input, r),
            widgets::round_icon_button(
                icons::ADD,
                r,
                false,
                editable.then(|| Message::ZoneSizeStep(k3, zi, 1)),
            ),
        ]
        .spacing(space::S)
        .align_y(Alignment::Center);
        let leds = beside(
            column![
                label("LED branchées"),
                small(trf!("De {} à {}", z.leds_min, z.leds_max)).color(r.on_surface_variant),
            ]
            .spacing(space::XXS),
            WORDS,
            stepper,
            space::S,
        );
        let mut card = column![
            card_heading(
                app,
                icons::CABLE,
                crate::i18n::t(&z.name).to_owned(),
                if z.needs_size() {
                    crate::i18n::t("À régler : ce qui y est branché reste éteint.").to_owned()
                } else {
                    trf!(
                        "{} · {} LED",
                        crate::i18n::t(zone_kind_label(z.kind)),
                        z.led_count
                    )
                },
                None,
            ),
            leds,
        ]
        .spacing(space::M);
        if changed {
            card = card.push(
                row![
                    widgets::hfill(),
                    widgets::text_button(
                        "Appliquer",
                        ButtonKind::Filled,
                        r,
                        editable.then(|| Message::ApplyZoneSize(key.clone(), zi)),
                    )
                ]
                .align_y(Alignment::Center),
            );
        }
        if info.controllable && !info.single_color && z.led_count > 0 {
            let zl = d.lighting.get(&zi).cloned().unwrap_or_default();
            let sizes = lighting::part_sizes(z, Some(&zl));
            let parts = sizes.len();
            let (k1, k2) = (key.clone(), key.clone());
            card = card.push(beside(
                column![
                    label("Ventilateurs"),
                    small("Chacun s'éclaire et se place à part.").color(r.on_surface_variant),
                ]
                .spacing(space::XXS),
                WORDS,
                row![
                    widgets::round_icon_button(
                        icons::REMOVE,
                        r,
                        false,
                        (parts > 1).then(|| Message::SetZoneParts(k1, zi, parts - 1)),
                    ),
                    text(parts.to_string())
                        .size(15.0)
                        .width(Length::Fixed(64.0))
                        .center(),
                    widgets::round_icon_button(
                        icons::ADD,
                        r,
                        false,
                        (parts < MAX_PARTS.min(z.led_count)).then(|| Message::SetZoneParts(
                            k2,
                            zi,
                            parts + 1
                        )),
                    ),
                ]
                .spacing(space::S)
                .align_y(Alignment::Center),
                space::S,
            ));
            if parts > 1 {
                let ranges = lighting::part_ranges(z, Some(&zl));
                for (part, n) in sizes.iter().copied().enumerate() {
                    let range = ranges[part].clone();
                    let (k1, k2) = (key.clone(), key.clone());
                    card = card.push(
                        row![
                            container(text((part + 1).to_string()).size(13.0))
                                .center_x(Length::Fixed(28.0))
                                .center_y(Length::Fixed(28.0))
                                .style(style::card(*r, Surface::Highest, shape::FULL)),
                            column![
                                label(trf!("Ventilateur {}", part + 1)),
                                small(trf!("LED {} à {}", range.start + 1, range.end))
                                    .color(r.on_surface_variant),
                            ]
                            .spacing(space::XXS)
                            .width(Length::Fill),
                            small_step(
                                app,
                                icons::REMOVE,
                                (n > 1).then(|| Message::SetPartSize(k1, zi, part, n - 1))
                            ),
                            small(trf!("{} LED", n)).width(Length::Fixed(48.0)).center(),
                            small_step(
                                app,
                                icons::ADD,
                                Some(Message::SetPartSize(k2, zi, part, n + 1))
                            ),
                        ]
                        .spacing(space::S)
                        .align_y(Alignment::Center),
                    );
                }
            }
        }
        col = col.push(sheet_card(app, card));
    }
    col.push(
        muted(
            "Connecteur ARGB (+5 V) : indiquez le nombre total de LED branchées, par exemple 3 \
             ventilateurs de 8 LED = 24. OpenRGB mémorise la valeur.",
            r,
        )
        .size(13.0),
    )
    .into()
}

/// Layout tab: turn, mirror and size of the selected item (device, channel
/// or fan) on the canvas, channels apart.
fn layout_tab<'a>(app: &'a App, t: Target, d: &'a SceneDevice) -> Element<'a, Message> {
    let r = &app.roles;
    let segment = t.segment.and_then(|s| d.segments.get(s));
    let channel = segment.filter(|s| s.channel);
    let fan = segment.filter(|s| !s.channel);
    let place = app.scene.placement_of(t).unwrap_or(d.placement);
    let base = if fan.is_some() {
        DeviceKind::Cooler.default_size()
    } else if let Some(c) = channel {
        tuxrgb_core::layout::channel_size(&d.info, c.zone, &d.placement)
            .unwrap_or_else(|| d.info.kind.default_size())
    } else {
        d.info.kind.default_size()
    };
    // Size relative to the kind's own shape (before the turn).
    let scale = (place.w / base.0).clamp(0.3, 3.0);
    // Continuous rotation (TuxRGB 3.1): any angle, the right angles magnetic.
    let degrees = place.rotation;
    let what = match (fan, channel) {
        (Some(s), _) => trf!(
            "Ventilateur {} de {}",
            s.part + 1,
            crate::i18n::t(&d.info.zones[s.zone].name)
        ),
        (None, Some(c)) => trf!("Canal {}", crate::i18n::t(&d.info.zones[c.zone].name)),
        (None, None) => crate::i18n::t("Tout l'appareil").to_owned(),
    };
    let rotation = column![
        row![
            label("Rotation").width(Length::Fill),
            small(format!("{degrees:.0}°")).color(r.on_surface_variant),
        ]
        .align_y(Alignment::Center),
        row![
            container(
                super::motion::slider(r, 0.0..=359.0, degrees, Message::SetRotation)
                    .step(1.0)
                    .format(|v| format!("{v:.0}°"))
                    .height(40.0)
            )
            .width(Length::Fill),
            widgets::round_icon_button(icons::FLIP, r, place.mirror, Some(Message::MirrorSelected)),
        ]
        .spacing(space::M)
        .align_y(Alignment::Center),
    ]
    .spacing(space::XS);
    let size = column![
        row![
            label("Taille").width(Length::Fill),
            small(format!("×{scale:.2}")).color(r.on_surface_variant),
        ]
        .align_y(Alignment::Center),
        row![
            container(
                super::motion::slider(r, 0.3..=3.0, scale, Message::ResizeSelected)
                    .step(0.05)
                    .format(|v| format!("×{v:.2}"))
                    .height(40.0)
            )
            .width(Length::Fill),
            // The width of the mirror button above: both sliders line up.
            Space::new().width(40.0),
        ]
        .spacing(space::M)
        .align_y(Alignment::Center),
    ]
    .spacing(space::XS);
    let mut col = column![sheet_card(
        app,
        column![
            card_heading(
                app,
                icons::OPEN_WITH,
                what,
                "Glissez-le sur le canevas pour le placer comme dans votre boîtier.",
                None,
            ),
            rotation,
            size,
        ]
        .spacing(space::L),
    )]
    .spacing(space::M);
    // Channels of their own on the canvas (Nollie, fan hubs: each channel
    // where its fans are in the case).
    let lit = d.info.zones.iter().filter(|z| z.led_count > 0).count();
    if lit >= 2 && fan.is_none() {
        let on = app.channels_separated(&d.info);
        let k = d.info.key.clone();
        col = col.push(sheet_card(
            app,
            card_heading(
                app,
                icons::HUB,
                "Canaux séparés sur le canevas",
                "Chaque zone (canal) se place à part, avec ses ventilateurs.",
                Some(widgets::switch(on, r, move |v| {
                    Message::SetSeparateChannels(k.clone(), v)
                })),
            ),
        ));
    }
    col.into()
}

/// Top of a device's sheet: back to the list, the device, and its quick
/// actions (flash it, show it on the canvas, connect it). In a narrow
/// panel, without the device's badge, then with its name under the buttons.
fn sheet_header<'a>(app: &'a App, t: Target, d: &'a SceneDevice) -> Element<'a, Message> {
    iced::widget::responsive(move |place| sheet_header_in(place.width, app, t, d))
        .height(Length::Shrink)
        .into()
}

/// The badge of a sheet's header, px.
const BADGE: f32 = 52.0;

fn sheet_header_in<'a>(
    width: f32,
    app: &'a App,
    t: Target,
    d: &'a SceneDevice,
) -> Element<'a, Message> {
    let r = &app.roles;
    let info = &d.info;
    let segment = t.segment.and_then(|s| d.segments.get(s));
    let key = app
        .scene
        .key_of(t)
        .cloned()
        .unwrap_or_else(|| info.key.clone());
    let hidden = app.scene.is_hidden(t, &app.config.hidden_on_canvas);
    let mut facts = vec![
        if info.vendor.is_empty() {
            crate::i18n::t("Fabricant inconnu").to_owned()
        } else {
            info.vendor.clone()
        },
        crate::i18n::t(info.kind.label()).to_owned(),
        trf!("{} LED", info.led_count),
    ];
    if let Some(s) = segment {
        facts.push(if s.channel {
            crate::i18n::t(&info.zones[s.zone].name).to_owned()
        } else {
            trf!("Ventilateur {}", s.part + 1)
        });
    }
    let mut actions = row![].spacing(space::XS).align_y(Alignment::Center);
    if info.controllable {
        actions = actions.push(widgets::round_icon_button(
            icons::HIGHLIGHT,
            r,
            false,
            d.enabled.then_some(Message::Identify(info.id)),
        ));
    }
    actions = actions.push(widgets::round_icon_button(
        if hidden {
            icons::VISIBILITY_OFF
        } else {
            icons::VISIBILITY
        },
        r,
        hidden,
        Some(Message::ToggleHidden(key)),
    ));
    if !info.is_virtual {
        let k = info.key.clone();
        actions = actions.push(switch(d.enabled, r, move |on| {
            Message::ToggleDevice(k.clone(), on)
        }));
    }
    let back = widgets::round_icon_button(
        icons::ARROW_BACK,
        r,
        false,
        Some(Message::CanvasSelect(None)),
    );
    let words = column![
        super::room::title(
            info.display_name().to_owned(),
            &[typescale::TITLE_LARGE, 18.0, 16.0, 14.0],
            iced::font::Weight::Semibold,
            r.on_surface,
        ),
        small(facts.join(" · ")).color(r.on_surface_variant),
    ]
    .spacing(space::XXS)
    .width(Length::Fill);
    // What the buttons (and the switch of a real device) leave to the name.
    let buttons = if info.controllable { 3.0 } else { 2.0 } * (40.0 + space::XS);
    let switch = if info.is_virtual { 0.0 } else { 60.0 };
    let room = width - buttons - switch - 2.0 * space::M;
    if room < WORDS {
        return column![row![back, widgets::hfill(), actions], words]
            .spacing(space::S)
            .into();
    }
    let badge = (room >= 170.0 + BADGE + space::M).then(|| {
        super::motion::shape_badge(
            if segment.is_some_and(|s| !s.channel) {
                icons::MODE_FAN
            } else {
                kind_icon(info.kind)
            },
            BADGE,
            9,
            r.primary_container,
            r.on_primary_container,
        )
    });
    row![back]
        .push(badge)
        .push(words)
        .push(actions)
        .spacing(space::M)
        .align_y(Alignment::Center)
        .into()
}

/// The device's own brightness (4.1), on top of the global one.
fn brightness_card<'a>(app: &'a App, d: &'a SceneDevice) -> Element<'a, Message> {
    let r = &app.roles;
    let key = d.info.key.clone();
    let b = app
        .config
        .device_brightness
        .get(&key)
        .copied()
        .unwrap_or(1.0);
    let percent = (b * 100.0).round();
    let body: Element<'a, Message> = if d.info.hardware_mode.is_some() {
        small("L'appareil joue son propre effet : sa luminosité se règle sur l'appareil.")
            .color(r.on_surface_variant)
            .into()
    } else {
        super::motion::slider(r, 0.0..=100.0, percent, move |v| {
            Message::SetDeviceBrightness(key.clone(), v / 100.0)
        })
        .step(1.0)
        .format(|v| format!("{v:.0} %"))
        .height(40.0)
        .into()
    };
    sheet_card(
        app,
        column![
            card_heading(
                app,
                icons::BRIGHTNESS_6,
                "Luminosité de l'appareil",
                "En plus de la luminosité générale de l'accueil.",
                d.info.hardware_mode.is_none().then(|| {
                    widgets::title_medium(format!("{percent:.0} %"))
                        .color(r.primary)
                        .into()
                }),
            ),
            body,
        ]
        .spacing(space::S),
    )
}

/// The connectors tab exists for devices with addressable headers.
fn has_headers(d: &SceneDevice) -> bool {
    d.info.zones.iter().any(tuxrgb_core::ZoneInfo::resizable)
}

/// The sheet of the selected device: header, brightness, then its tabs.
fn sheet<'a>(app: &'a App, t: Target, d: &'a SceneDevice) -> Element<'a, Message> {
    let r = &app.roles;
    let headers = has_headers(d);
    let tab = match app.device_tab {
        DeviceTab::Headers if !headers => DeviceTab::Lighting,
        tab => tab,
    };
    let mut options = vec![
        (DeviceTab::Lighting, icons::LIGHTBULB, "Éclairage"),
        (DeviceTab::Layout, icons::OPEN_WITH, "Disposition"),
    ];
    if headers {
        options.push((DeviceTab::Headers, icons::CABLE, "Connecteurs"));
    }
    let body = match tab {
        DeviceTab::Lighting => lighting_tab(app, t.device, d),
        DeviceTab::Layout => layout_tab(app, t, d),
        DeviceTab::Headers => headers_tab(app, d),
    };
    let tab_key = match tab {
        DeviceTab::Lighting => 1,
        DeviceTab::Layout => 2,
        DeviceTab::Headers => 3,
    };
    column![
        sheet_header(app, t, d),
        brightness_card(app, d),
        widgets::tabs(options, tab, r, Message::SetDeviceTab),
        super::transition::smooth_scroll(
            scrollable(super::transition::swap(
                tab_key,
                r.surface_container,
                container(body).padding(Padding {
                    right: space::M,
                    bottom: space::L,
                    ..Padding::ZERO
                })
            ))
            .height(Length::Fill),
            r,
        ),
    ]
    .spacing(space::L)
    .height(Length::Fill)
    .into()
}

/// The list of devices (nothing selected).
fn device_list(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let detecting = matches!(
        app.bridge_status,
        tuxrgb_openrgb::BridgeStatus::Starting | tuxrgb_openrgb::BridgeStatus::Detecting { .. }
    );
    if app.scene.devices.is_empty() && detecting {
        return super::loading_state(
            app,
            "Recherche des appareils…",
            "OpenRGB interroge l'USB, le SMBus et le réseau : quelques secondes.",
        );
    }
    if app.scene.devices.is_empty() {
        return empty_state(
            app,
            icons::USB,
            "Aucun appareil",
            "Vérifiez l'accès matériel dans les réglages puis relancez la détection.",
        );
    }
    // Devices detected while the page is open slide into the list.
    let col = iced::widget::keyed_column(app.scene.devices.iter().enumerate().map(|(i, d)| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        d.info.key.hash(&mut h);
        (
            h.finish(),
            super::transition::reveal(true, r.surface, device_row(app, i, d))
                .appear(app.device_appear(&d.info.key).0 < 1.0)
                .into(),
        )
    }))
    .spacing(space::S);
    super::transition::smooth_scroll(
        scrollable(container(col).padding(Padding {
            right: space::M,
            ..Padding::ZERO
        }))
        .height(Length::Fill),
        r,
    )
}

/// Left pane: the list, or the selected device's sheet (M3 list-detail:
/// the canvas keeps its whole size beside it), or the settings of an own
/// effect.
fn left_pane(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let target = app.selected_target();
    let selected = target.and_then(|t| app.scene.devices.get(t.device).map(|d| (t, d)));
    // The settings of an own effect, when open, take the place of the sheet.
    let own = app.own_editor.as_ref().and_then(|(key, zone, part)| {
        let d = app.scene.devices.iter().find(|d| d.info.key == *key)?;
        let value = if *zone == usize::MAX {
            device_value(d)?
        } else {
            d.lighting
                .get(zone)
                .map(|z| z.part(*part))
                .unwrap_or_default()
        };
        value.own_effect().map(|e| (key, *zone, *part, e))
    });
    let (content, swap_key): (Element<'_, Message>, u64) = match (own, selected) {
        (Some((key, zone, part, effect)), _) => {
            (own_panel(app, key, zone, part, effect), u64::MAX - 1)
        }
        (None, Some((t, d))) => (sheet(app, t, d), 1 + t.device as u64),
        (None, None) => (device_list(app), 0),
    };
    let framed: Element<'_, Message> = if swap_key == 0 {
        content
    } else {
        container(content)
            .padding(space::L)
            .height(Length::Fill)
            .style(style::card(*r, Surface::Default, shape::EXTRA_LARGE))
            .into()
    };
    // Opening a sheet or going back fades through the panel colour.
    super::transition::swap(swap_key, r.surface, framed).into()
}

/// Right pane: the canvas, always at its full size.
fn canvas_pane(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let target = app.selected_target();
    let mut hint = crate::i18n::t(if target.is_some() {
        "Glissez pour déplacer, un clic dans le vide pour revenir à la liste."
    } else {
        "Glissez les appareils pour reproduire votre setup réel : les effets suivent la \
         disposition. Un clic sur un appareil ouvre ses réglages."
    })
    .to_owned();
    // The screen frame drawn on the canvas.
    if app.config.effect == EffectKind::ScreenSync {
        let screen = crate::i18n::t("Écran : chaque LED reprend la zone qu'elle couvre");
        hint = format!("{screen}. {hint}");
    }
    container(
        column![
            super::canvas::view(app, target, true),
            row![
                icon(icons::DRAG_INDICATOR, 20.0).color(r.on_surface_variant),
                muted(hint, r),
            ]
            .spacing(space::S)
            .align_y(Alignment::Center),
        ]
        .spacing(space::L),
    )
    .padding(space::XL)
    .height(Length::Fill)
    .style(style::card(
        *r,
        Surface::Default,
        shape::EXTRA_LARGE_INCREASED,
    ))
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    // The per-LED editor of a device takes the whole page.
    if let Some(key) = &app.led_editor
        && let Some(d) = app.scene.devices.iter().find(|d| d.info.key == *key)
    {
        return super::led_editor::view(app, &d.info);
    }
    let r = &app.roles;
    let real = app
        .scene
        .devices
        .iter()
        .filter(|d| !d.info.is_virtual)
        .count();
    let supporting = if app.using_demo {
        crate::i18n::t("Aucun matériel détecté pour l'instant – appareils virtuels affichés.")
            .to_owned()
    } else {
        trf!("{} périphérique(s) · {} LED", real, app.scene.total_leds())
    };
    let header = page_header(
        app,
        "Appareils",
        supporting,
        row![
            widgets::icon_label_button(
                icons::REFRESH,
                "Relancer la détection",
                ButtonKind::Tonal,
                r,
                Some(Message::Rescan)
            ),
            widgets::icon_label_button(
                icons::RESTORE,
                "Disposition par défaut",
                ButtonKind::Outlined,
                r,
                Some(Message::ResetLayout)
            ),
        ]
        .spacing(space::S)
        .into(),
    );
    // The ARGB banner expands / collapses with its own bottom margin.
    let banners = iced::widget::keyed_column(app.device_banners.items.iter().map(|p| {
        let banner =
            container(super::dashboard::issue_banner(app, p.value.clone())).padding(Padding {
                bottom: space::XL,
                ..Padding::ZERO
            });
        (
            p.key,
            super::transition::reveal(!p.closing, r.surface, banner)
                .appear(p.fresh())
                .on_hidden(Message::BannerHidden(p.key))
                .into(),
        )
    }));
    column![
        header,
        Space::new().height(space::XL),
        banners,
        row![
            container(left_pane(app))
                .width(Length::FillPortion(2))
                .height(Length::Fill),
            container(canvas_pane(app))
                .width(Length::FillPortion(3))
                .height(Length::Fill),
        ]
        .spacing(space::XL)
        .height(Length::Fill),
    ]
    .into()
}
