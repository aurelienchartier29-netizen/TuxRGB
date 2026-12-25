//! Effect gallery + auto-generated settings panel.

use super::color_picker::ColorPicker;
use super::dashboard::effect_icon;
use super::motion::button;
use super::room::{SENTENCE, WHOLE, beside, widest_word};
use super::widgets::{
    self, icon, icon_filled, label, muted, section, segmented, small, switch, title, title_medium,
};
use super::{icons, page_header};
use crate::app::{App, Message};
use crate::services::CaptureStatus;
use crate::theme::style::{self, ButtonKind, Surface};
use crate::theme::tokens::{shape, space, typescale};
use crate::theme::{Roles, to_iced};
use iced::widget::{Space, canvas, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use tuxrgb_core::color::Palette;
use tuxrgb_core::effects::{
    CUSTOM_PALETTE_KEYS, Category, HARMONY_KEY, KDE_ACCENT_KEY, ParamKind, SYSTEM_PALETTE_KEY,
};
use tuxrgb_core::{DeviceKey, EffectKind, EffectParams, ParamValue, Rgb};

const PRESETS: [Rgb; 10] = [
    Rgb::new(255, 59, 92),
    Rgb::new(255, 145, 0),
    Rgb::new(255, 214, 10),
    Rgb::new(52, 220, 120),
    Rgb::new(0, 210, 190),
    Rgb::new(10, 160, 255),
    Rgb::new(90, 95, 255),
    Rgb::new(170, 80, 255),
    Rgb::new(255, 80, 200),
    Rgb::new(255, 255, 255),
];

/// The icon beside the name of a card.
#[derive(Clone, Copy)]
enum Mark {
    Chosen,
    Ai,
}

/// The name of an effect on its card, and its mark where there is room for
/// it (the card of the chosen effect shows it by its colours too).
fn card_header<'a>(name: String, mark: Option<Mark>, r: &Roles) -> Element<'a, Message> {
    const SIZES: [f32; 4] = [typescale::TITLE_MEDIUM, 15.0, 14.0, 12.0];
    let r = *r;
    iced::widget::responsive(move |place| {
        let weight = iced::font::Weight::Semibold;
        let word = widest_word([name.as_str()], SIZES[0], weight);
        let mark = mark.filter(|_| word + 22.0 <= place.width);
        row![super::room::title(
            name.clone(),
            &SIZES,
            weight,
            r.on_surface
        )]
        .push(mark.map(|mark| match mark {
            Mark::Chosen => icon_filled(icons::CHECK_CIRCLE, 22.0).color(r.primary),
            Mark::Ai => icon(icons::AUTO_AWESOME, 18.0).color(r.tertiary),
        }))
        .align_y(Alignment::Center)
        .into()
    })
    .height(Length::Shrink)
    .into()
}

fn effect_card(app: &App, index: usize, kind: EffectKind) -> Element<'_, Message> {
    let r = &app.roles;
    let selected = app.config.effect == kind && app.config.active_ai.is_none();
    let morph = app.cards[index].value();
    let thumb_colors = kind
        .thumbnail()
        .iter()
        .map(|c| to_iced(*c))
        .collect::<Vec<_>>();
    let thumb_radius = shape::MEDIUM + (shape::EXTRA_LARGE - shape::MEDIUM) * morph.clamp(0.0, 1.2);
    let thumb = container(
        container(icon_filled(effect_icon(kind), 30.0).color(iced::Color::WHITE))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .height(Length::Fixed(88.0 + 8.0 * morph.clamp(0.0, 1.2)))
    .width(Length::Fill)
    .style(style::gradient_thumb(&thumb_colors, thumb_radius));
    let header = card_header(
        crate::i18n::t(kind.name()).to_owned(),
        selected.then_some(Mark::Chosen),
        r,
    );
    button(
        column![
            thumb,
            header,
            small(kind.description()).color(r.on_surface_variant)
        ]
        .spacing(space::S),
    )
    .padding(space::M)
    .width(Length::FillPortion(1))
    .style(style::card_button(*r, selected, morph.clamp(0.0, 1.2)))
    .on_press(Message::SelectEffect(kind))
    .into()
}

/// "Mes effets": the effects made by the AI (4.2), after the card that
/// makes a new one; three per line like the others.
fn ai_section(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let mut cards: Vec<Element<'_, Message>> = vec![ai_create_card(app)];
    cards.extend(app.config.ai_effects.iter().map(|a| ai_card(app, a)));
    let mut grid = column![].spacing(space::M);
    let mut cards = cards.into_iter().peekable();
    while cards.peek().is_some() {
        let mut line = row![].spacing(space::M);
        let mut n = 0;
        for c in cards.by_ref().take(3) {
            line = line.push(c);
            n += 1;
        }
        for _ in n..3 {
            line = line.push(Space::new().width(Length::FillPortion(1)));
        }
        grid = grid.push(line);
    }
    column![section(icons::AUTO_AWESOME, "Mes effets", r), grid]
        .spacing(space::M)
        .into()
}

/// The card that opens the AI creation panel.
fn ai_create_card(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let open = app.ai.creating;
    let thumb = container(super::motion::shape_badge(
        icons::AUTO_AWESOME,
        56.0,
        9,
        r.tertiary,
        r.on_tertiary,
    ))
    .center_x(Length::Fill)
    .center_y(Length::Fixed(88.0))
    .style(style::card(*r, Surface::Tertiary, shape::MEDIUM));
    button(
        column![
            thumb,
            title_medium("Créer avec l'IA"),
            small(if app.ai.installed {
                "Décrivez une ambiance, TuxRGB crée l'effet."
            } else {
                "Intégrée à TuxRGB, tout en local. À activer."
            })
            .color(r.on_surface_variant),
        ]
        .spacing(space::S),
    )
    .padding(space::M)
    .width(Length::FillPortion(1))
    .style(style::card_button(*r, open, if open { 1.0 } else { 0.0 }))
    .on_press(Message::AiCreate(true))
    .into()
}

/// An AI effect in the gallery: its colours, its name, its description.
fn ai_card<'a>(app: &'a App, ai: &'a crate::ai::AiEffect) -> Element<'a, Message> {
    let r = &app.roles;
    let selected = app.config.active_ai == Some(ai.id) && !app.ai.creating;
    let colors: Vec<_> = crate::ai::thumbnail(ai).into_iter().map(to_iced).collect();
    let thumb = container(
        container(icon_filled(ai_icon(ai.kind, &ai.params), 30.0).color(iced::Color::WHITE))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .height(Length::Fixed(88.0))
    .width(Length::Fill)
    .style(style::gradient_thumb(&colors, shape::MEDIUM));
    let mark = if selected { Mark::Chosen } else { Mark::Ai };
    let header = card_header(ai.name.clone(), Some(mark), r);
    // The description when the name does not already say it all, else
    // what the effect is made of.
    let detail = if crate::ai::name_from(&ai.prompt) == ai.name && !ai.name.ends_with('…') {
        ai_label(ai.kind, &ai.params)
    } else {
        let mut prompt: String = ai.prompt.chars().take(64).collect();
        if prompt.len() < ai.prompt.len() {
            prompt = prompt.trim_end().to_owned() + "…";
        }
        trf!("« {} »", prompt)
    };
    button(column![thumb, header, small(detail).color(r.on_surface_variant)].spacing(space::S))
        .padding(space::M)
        .width(Length::FillPortion(1))
        .style(style::card_button(
            *r,
            selected,
            if selected { 1.0 } else { 0.0 },
        ))
        .on_press(Message::AiSelect(ai.id))
        .into()
}

fn gallery(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let mut col = column![ai_section(app)].spacing(space::XL);
    for category in [Category::Ambient, Category::Animated, Category::Reactive] {
        let kinds: Vec<(usize, EffectKind)> = EffectKind::ALL
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, k)| k.category() == category)
            .collect();
        let glyph = match category {
            Category::Ambient => icons::LIGHTBULB,
            Category::Animated => icons::WAVES,
            Category::Reactive => icons::EQUALIZER,
        };
        let mut grid = column![].spacing(space::M);
        for chunk in kinds.chunks(3) {
            let mut line = row![].spacing(space::M);
            for (i, k) in chunk {
                line = line.push(effect_card(app, *i, *k));
            }
            for _ in chunk.len()..3 {
                line = line.push(Space::new().width(Length::FillPortion(1)));
            }
            grid = grid.push(line);
        }
        col = col.push(column![section(glyph, category.label(), r), grid].spacing(space::M));
    }
    super::transition::smooth_scroll(
        scrollable(container(col).padding(Padding {
            right: space::L,
            ..Padding::ZERO
        }))
        .height(Length::Fill),
        r,
    )
}

/// Which palette colour replaces a colour parameter.
fn palette_color(p: &Palette, key: &str) -> Rgb {
    match key {
        "color_b" => p.tertiary,
        "background" => p.background,
        "star" => p.secondary,
        _ => p.primary,
    }
}

/// A colour provided by the desktop (accent sync or system palette).
fn system_swatch<'a>(
    app: &'a App,
    title: &'static str,
    caption: String,
    c: Rgb,
) -> Element<'a, Message> {
    let r = &app.roles;
    row![
        column![label(title), small(caption).color(r.on_surface_variant)]
            .spacing(space::XXS)
            .width(Length::Fill),
        text(c.to_hex().to_uppercase())
            .size(13.0)
            .font(iced::Font::MONOSPACE)
            .color(r.on_surface_variant),
        container(Space::new().width(36).height(36)).style({
            let col = to_iced(c);
            let ring = r.primary;
            move |_| iced::widget::container::Style {
                background: Some(iced::Background::Color(col)),
                border: iced::Border {
                    color: ring,
                    width: 3.0,
                    radius: 18.0.into(),
                },
                ..Default::default()
            }
        }),
    ]
    .spacing(space::M)
    .align_y(Alignment::Center)
    .into()
}

/// The three palette colours (+ background) as a pill preview.
fn palette_preview(app: &App, p: Palette) -> Element<'_, Message> {
    let r = &app.roles;
    let dot = |c: Rgb, d: f32| {
        container(Space::new().width(d).height(d)).style({
            let col = to_iced(c);
            let ring = r.outline_variant;
            move |_| iced::widget::container::Style {
                background: Some(iced::Background::Color(col)),
                border: iced::Border {
                    color: ring,
                    width: 1.0,
                    radius: (d / 2.0).into(),
                },
                ..Default::default()
            }
        })
    };
    row![
        dot(p.primary, 28.0),
        dot(p.secondary, 24.0),
        dot(p.tertiary, 24.0),
        dot(p.background, 20.0),
        small(trf!(
            "Dominante {} · variante · nuance · fond",
            p.primary.to_hex().to_uppercase()
        ))
        .color(r.on_surface_variant),
    ]
    .spacing(space::S)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(space::XS)
    .into()
}

/// Whose settings a settings panel edits: the global effect's (Effects
/// page), or those of a device / zone / fan playing an effect of its own
/// (Devices page).
#[derive(Clone, Debug, PartialEq)]
pub enum ParamScope {
    Global,
    /// `(device, zone, part)`; zone `usize::MAX`: the whole device.
    Part(DeviceKey, usize, usize),
}

/// No setting changed yet.
static NO_PARAMS: EffectParams = EffectParams(std::collections::BTreeMap::new());

impl ParamScope {
    fn params<'a>(&self, app: &'a App, kind: EffectKind) -> &'a EffectParams {
        match self {
            Self::Global => app.global_params(kind),
            Self::Part(device, zone, part) => {
                // The whole device: its first part (they are all the same
                // when the device row shows an own effect).
                let (zone, part) = if *zone == usize::MAX {
                    (0, 0)
                } else {
                    (*zone, *part)
                };
                match app
                    .config
                    .lighting
                    .get(device)
                    .and_then(|l| l.get(&zone))
                    .map(|z| z.part_ref(part))
                {
                    Some(tuxrgb_core::PartLighting::Own { params, .. }) => params,
                    _ => &NO_PARAMS,
                }
            }
        }
    }

    fn set(&self, kind: EffectKind, key: &'static str, value: ParamValue) -> Message {
        match self {
            Self::Global => Message::SetParam(kind, key, value),
            Self::Part(d, z, p) => Message::SetOwnParam(d.clone(), *z, *p, key, value),
        }
    }

    fn open_picker(&self, kind: EffectKind, key: &'static str) -> Message {
        match self {
            Self::Global => Message::OpenPicker(kind, key),
            Self::Part(d, z, p) => Message::OpenOwnPicker(d.clone(), *z, *p, key),
        }
    }

    /// The colour picker of `key` is open / still collapsing.
    fn picker(&self, app: &App, kind: EffectKind, key: &'static str) -> (bool, bool) {
        match self {
            Self::Global => (
                app.picker == Some((kind, key)),
                app.picker_last == Some((kind, key)),
            ),
            Self::Part(d, z, p) => {
                let me = Some((d.clone(), *z, *p, key));
                (app.own_picker == me, app.own_picker_last == me)
            }
        }
    }

    fn picker_hidden(&self, kind: EffectKind, key: &'static str) -> Message {
        match self {
            Self::Global => Message::PickerHidden(kind, key),
            Self::Part(..) => Message::OwnPickerHidden,
        }
    }
}

/// A colour setting: its name, its value, its swatch, and the colour picker
/// that unfolds under it.
fn color_control<'a>(
    app: &'a App,
    scope: &ParamScope,
    kind: EffectKind,
    key: &'static str,
    title: &'static str,
    c: Rgb,
) -> Element<'a, Message> {
    let r = &app.roles;
    let (open, closing) = scope.picker(app, kind, key);
    let mut inner = column![
        row![
            label(title),
            widgets::hfill(),
            text(c.to_hex().to_uppercase())
                .size(13.0)
                .font(iced::Font::MONOSPACE)
                .color(r.on_surface_variant),
            button(Space::new().width(36).height(36))
                .padding(0)
                .style({
                    let col = to_iced(c);
                    let (ring, hover_ring) = if open {
                        (r.primary, r.primary)
                    } else {
                        (r.outline_variant, r.on_surface_variant)
                    };
                    move |_, status| iced::widget::button::Style {
                        background: Some(iced::Background::Color(col)),
                        border: iced::Border {
                            color: match status {
                                iced::widget::button::Status::Hovered
                                | iced::widget::button::Status::Pressed => hover_ring,
                                _ => ring,
                            },
                            width: 3.0,
                            radius: 18.0.into(),
                        },
                        ..Default::default()
                    }
                })
                .on_press(scope.open_picker(kind, key)),
        ]
        .spacing(space::M)
        .align_y(Alignment::Center)
    ]
    .spacing(space::M);
    // Inline sub-menu: expands / collapses with a fade; the one
    // closed last stays until it has collapsed.
    if open || closing {
        inner = inner.push(
            super::transition::reveal(open, r.surface_container, color_editor(app, c))
                .on_hidden(scope.picker_hidden(kind, key)),
        );
    }
    inner.into()
}

pub(super) fn param_controls(
    app: &App,
    kind: EffectKind,
    scope: ParamScope,
) -> Element<'_, Message> {
    let r = &app.roles;
    let params = scope.params(app, kind);
    let mut col = column![].spacing(space::L);
    let accent = app.desktop_accent();
    let kde_sync = kind.supports_kde_accent() && params.toggle(kind, KDE_ACCENT_KEY);
    let palette = kind
        .uses_system_palette(params)
        .then(|| kind.system_palette(params, accent));
    // An AI effect's palette of its own (4.2): four colours of its own
    // instead of the desktop accent's.
    let custom = params.custom_palette(kind).is_some();
    for spec in kind.params() {
        let key = spec.key;
        // A composition (4.3): only the settings of the layers it has, under
        // a heading per layer.
        if !kind.shown(params, key) {
            continue;
        }
        if let Some(heading) = kind.section(key) {
            let glyph = match key {
                "base" => icons::GRADIENT,
                "background" => icons::FORMAT_PAINT,
                _ => icons::AUTO_AWESOME,
            };
            col = col.push(section(glyph, crate::i18n::t(heading), r));
        }
        let overridden = kind.overridden(params, key);
        if custom && key == SYSTEM_PALETTE_KEY {
            let mut c = column![label("Couleurs de l'effet")].spacing(space::M);
            for (k, title) in CUSTOM_PALETTE_KEYS.into_iter().zip([
                "Couleur principale",
                "Deuxième couleur",
                "Troisième couleur",
                "Fond",
            ]) {
                c = c.push(color_control(
                    app,
                    &scope,
                    kind,
                    k,
                    title,
                    params.color(kind, k),
                ));
            }
            col = col.push(c);
            continue;
        }
        if custom && (key == HARMONY_KEY || overridden && matches!(spec.kind, ParamKind::Color)) {
            continue;
        }
        let control: Element<'_, Message> = match spec.kind {
            // Replaced by the desktop: the accent, or a palette colour.
            ParamKind::Color if overridden => match &palette {
                Some(p) => system_swatch(
                    app,
                    spec.label,
                    crate::i18n::t("Palette Système Harmonieuse, en direct").to_owned(),
                    palette_color(p, key),
                ),
                None if kde_sync => {
                    system_swatch(app, spec.label, crate::desktop::accent_caption(), accent)
                }
                None => continue,
            },
            // Switches and choices that do not apply in this mode.
            ParamKind::Toggle | ParamKind::Choice(_) if overridden => continue,
            ParamKind::Color => {
                color_control(app, &scope, kind, key, spec.label, params.color(kind, key))
            }
            ParamKind::Range { min, max, step } => {
                let v = params.number(kind, key);
                let fmt = move |v: f32| {
                    if step >= 1.0 {
                        format!("{v:.0}")
                    } else {
                        format!("{v:.2}")
                    }
                };
                column![
                    row![
                        label(spec.label).width(Length::Fill),
                        text(fmt(v)).size(13.0).color(r.on_surface_variant)
                    ],
                    super::motion::slider(r, min..=max, v, {
                        let scope = scope.clone();
                        move |n| scope.set(kind, key, ParamValue::Number(n))
                    })
                    .step(step)
                    .format(fmt)
                    .height(40.0),
                ]
                .spacing(space::XS)
                .into()
            }
            ParamKind::Choice(options) => {
                let selected = params.choice_label(kind, key);
                let chooser: Element<'_, Message> = if options.len() <= 3 {
                    let opts: Vec<(&'static str, &'static str)> =
                        options.iter().map(|o| (*o, *o)).collect();
                    segmented(&opts, selected, r, {
                        let scope = scope.clone();
                        move |o: &'static str| {
                            scope.set(kind, key, ParamValue::Choice(o.to_owned()))
                        }
                    })
                } else {
                    let mut wrap = row![].spacing(space::S);
                    for o in options {
                        let is_sel = *o == selected;
                        wrap = wrap.push(
                            button(label(*o))
                                .padding(Padding::from([6.0, 14.0]))
                                .style(style::chip(*r, is_sel))
                                .on_press(scope.set(
                                    kind,
                                    key,
                                    ParamValue::Choice((*o).to_owned()),
                                )),
                        );
                    }
                    wrap.wrap().vertical_spacing(space::S).into()
                };
                let mut c = column![label(spec.label), chooser].spacing(space::S);
                // How the automatic sensor picks a reading for each device.
                if kind == EffectKind::HardwareMonitor
                    && key == "sensor"
                    && selected == "Automatique (par appareil)"
                {
                    c = c.push(
                        small(
                            "Carte graphique → GPU · RAM → mémoire · appareils sans capteur \
                             (clavier, souris, tapis, casque, ventilateurs…) → température CPU, ou \
                             charge CPU si elle est illisible.",
                        )
                        .color(r.on_surface_variant),
                    );
                }
                c.into()
            }
            ParamKind::Toggle => {
                let on = params.toggle(kind, key);
                let caption: Element<'_, Message> = if key == KDE_ACCENT_KEY {
                    column![
                        label(crate::desktop::sync_label()),
                        small(crate::desktop::accent_caption()).color(r.on_surface_variant),
                    ]
                    .spacing(space::XXS)
                    .width(Length::Fill)
                    .into()
                } else if key == SYSTEM_PALETTE_KEY {
                    let desktop = crate::desktop::session().desktop;
                    let from = if desktop.has_accent() {
                        trf!(
                            "Couleurs dérivées de l'accent {} : dominante, variante et nuance \
                             harmonisée",
                            desktop.short_name()
                        )
                    } else {
                        crate::i18n::t(
                            "Couleurs dérivées de la couleur d'accent : dominante, variante et \
                             nuance harmonisée",
                        )
                        .to_owned()
                    };
                    let mut c =
                        column![label(spec.label), small(from).color(r.on_surface_variant),]
                            .spacing(space::XS)
                            .width(Length::Fill);
                    if let Some(p) = palette {
                        c = c.push(palette_preview(app, p));
                    }
                    c.into()
                } else {
                    label(spec.label).width(Length::Fill).into()
                };
                row![
                    caption,
                    switch(on, r, {
                        let scope = scope.clone();
                        move |b| scope.set(kind, key, ParamValue::Toggle(b))
                    })
                ]
                .spacing(space::M)
                .align_y(Alignment::Center)
                .into()
            }
        };
        col = col.push(control);
    }
    col.into()
}

pub(super) fn color_editor(app: &App, c: Rgb) -> Element<'_, Message> {
    let r = &app.roles;
    let mut swatches = row![].spacing(space::S);
    let accent = app.system.accent.unwrap_or(crate::theme::BREEZE_ACCENT);
    for preset in std::iter::once(accent).chain(PRESETS) {
        swatches = swatches.push(
            button(Space::new().width(26).height(26))
                .padding(0)
                .style({
                    let col = to_iced(preset);
                    let ring = if preset == c {
                        Some(r.on_surface)
                    } else {
                        None
                    };
                    move |_, status| iced::widget::button::Style {
                        background: Some(iced::Background::Color(col)),
                        border: iced::Border {
                            color: ring.unwrap_or(iced::Color::TRANSPARENT),
                            width: if ring.is_some() { 2.5 } else { 0.0 },
                            radius: if status == iced::widget::button::Status::Hovered {
                                8.0.into()
                            } else {
                                13.0.into()
                            },
                        },
                        ..Default::default()
                    }
                })
                .on_press(Message::PickerChanged(preset)),
        );
    }
    container(
        column![
            canvas(ColorPicker {
                color: c,
                roles: *r
            })
            .width(Length::Fill)
            .height(Length::Fixed(170.0)),
            swatches.wrap().vertical_spacing(space::S),
            row![
                text("#").size(14.0).color(r.on_surface_variant),
                super::transition::text_field(
                    text_input("rrggbb", &app.hex_input)
                        .on_input(Message::HexInput)
                        .padding(8)
                        .size(14.0)
                        .font(iced::Font::MONOSPACE),
                    r
                ),
                widgets::text_button("OK", ButtonKind::Tonal, r, Some(Message::ClosePicker)),
            ]
            .spacing(space::S)
            .align_y(Alignment::Center),
        ]
        .spacing(space::M),
    )
    .padding(space::L)
    .style(style::card(*r, Surface::Highest, shape::EXTRA_LARGE))
    .into()
}

/// "Pochette": what plays, its cover and colours, or what to do to see
/// one (4.7).
fn now_playing(app: &App) -> Element<'_, Message> {
    use crate::media::CoverStatus;
    let r = &app.roles;
    const SIDE: f32 = 64.0;
    let placeholder = |glyph: char| -> Element<'_, Message> {
        container(icon(glyph, 28.0).color(r.on_secondary_container))
            .center_x(Length::Fixed(SIDE))
            .center_y(Length::Fixed(SIDE))
            .style({
                let bg = r.secondary_container;
                move |_| iced::widget::container::Style {
                    background: Some(iced::Background::Color(bg)),
                    border: iced::Border {
                        radius: 14.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .into()
    };
    let (key, content): (u64, Element<'_, Message>) = match &app.now_playing {
        None => (
            1,
            row![
                placeholder(icons::MUSIC_OFF),
                column![
                    label("Aucune lecture en cours"),
                    small(
                        "Lancez une musique ou une vidéo (Spotify, YouTube dans le navigateur, \
                         VLC…) : les couleurs de sa pochette arrivent ici. En attendant, celles du \
                         bureau."
                    )
                    .color(r.on_surface_variant),
                ]
                .spacing(space::XXS)
                .width(Length::Fill),
            ]
            .spacing(space::M)
            .align_y(Alignment::Center)
            .into(),
        ),
        Some(now) => {
            let picture = match (&now.cover, &app.now_playing_image) {
                (CoverStatus::Shown { .. }, Some(handle)) => iced::widget::image(handle.clone())
                    .width(Length::Fixed(SIDE))
                    .height(Length::Fixed(SIDE))
                    .content_fit(iced::ContentFit::Cover)
                    .border_radius(14.0)
                    .into(),
                (CoverStatus::Loading, _) => placeholder(icons::SYNC),
                _ => placeholder(icons::ALBUM),
            };
            let title_text = if now.title.trim().is_empty() {
                crate::i18n::t("Titre inconnu").to_owned()
            } else {
                now.title.clone()
            };
            let by = [now.artist.as_str(), now.player.as_str()]
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut heading = row![
                text(title_text)
                    .size(15.0)
                    .color(r.on_surface)
                    .wrapping(iced::widget::text::Wrapping::None)
                    .width(Length::Fill)
            ]
            .spacing(space::S)
            .align_y(Alignment::Center);
            if !now.playing {
                heading = heading.push(
                    row![
                        icon_filled(icons::PAUSE_CIRCLE, 16.0).color(r.on_surface_variant),
                        small("En pause").color(r.on_surface_variant),
                    ]
                    .spacing(space::XXS)
                    .align_y(Alignment::Center),
                );
            }
            let detail: Element<'_, Message> = match &now.cover {
                CoverStatus::Shown { palette, .. } => {
                    let mut dots = row![].spacing(space::XS).align_y(Alignment::Center);
                    for (i, c) in palette.iter().enumerate() {
                        let d = if i == 0 { 20.0 } else { 16.0 };
                        dots = dots.push(container(Space::new().width(d).height(d)).style({
                            let col = to_iced(*c);
                            let ring = r.outline_variant;
                            move |_| iced::widget::container::Style {
                                background: Some(iced::Background::Color(col)),
                                border: iced::Border {
                                    color: ring,
                                    width: 1.0,
                                    radius: (d / 2.0).into(),
                                },
                                ..Default::default()
                            }
                        }));
                    }
                    dots.into()
                }
                CoverStatus::Loading => small("Chargement de la pochette…")
                    .color(r.on_surface_variant)
                    .into(),
                CoverStatus::Missing => {
                    small("Pas de pochette pour ce titre : couleurs du bureau.")
                        .color(r.on_surface_variant)
                        .into()
                }
                CoverStatus::Online => small(
                    "Pochette sur Internet : activez « Télécharger les pochettes en ligne » pour \
                     la voir.",
                )
                .color(r.on_surface_variant)
                .into(),
                CoverStatus::Failed(why) if why.is_empty() => {
                    small("Pochette illisible : couleurs du bureau.")
                        .color(r.on_surface_variant)
                        .into()
                }
                CoverStatus::Failed(why) => {
                    small(trf!("Pochette illisible ({}) : couleurs du bureau.", why))
                        .color(r.on_surface_variant)
                        .into()
                }
            };
            // A new title or a new picture fades in.
            let key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (&now.title, &now.player, std::mem::discriminant(&now.cover)).hash(&mut h);
                h.finish() | 2
            };
            (
                key,
                row![
                    picture,
                    column![
                        heading,
                        small(by)
                            .color(r.on_surface_variant)
                            .wrapping(iced::widget::text::Wrapping::None),
                        detail,
                    ]
                    .spacing(space::XS)
                    .width(Length::Fill),
                ]
                .spacing(space::M)
                .align_y(Alignment::Center)
                .into(),
            )
        }
    };
    super::transition::swap(
        key,
        r.surface_container_high,
        container(content)
            .padding(space::M)
            .width(Length::Fill)
            .style(style::card(*r, Surface::High, shape::LARGE)),
    )
    .into()
}

fn capture_hint(app: &App, kind: EffectKind) -> Option<Element<'_, Message>> {
    let r = &app.roles;
    let req = kind.requirements();
    if req.media {
        return Some(now_playing(app));
    }
    let (status, what) = if req.audio {
        (
            &app.audio_status,
            if cfg!(windows) {
                "Capture audio (WASAPI)"
            } else {
                "Capture audio (PipeWire)"
            },
        )
    } else if req.screen {
        (
            &app.screen_status,
            if cfg!(windows) {
                "Capture d'écran (écran principal)"
            } else {
                "Partage d'écran (portail Wayland)"
            },
        )
    } else if req.shader {
        (&app.shader_status, "Rendu GPU du shader")
    } else {
        return None;
    };
    let (key, glyph, txt, color) = match status {
        CaptureStatus::Running => (1, icons::CHECK_CIRCLE, "active", r.success),
        CaptureStatus::Starting => (2, icons::SYNC, "démarrage…", r.warning),
        CaptureStatus::Off => (3, icons::INFO, "inactive", r.on_surface_variant),
        CaptureStatus::Cancelled => (4, icons::WARNING, "refusée", r.error),
        CaptureStatus::Failed(_) => (5, icons::ERROR, "erreur", r.error),
    };
    // Status changes (starting → active…) fade in.
    Some(
        super::transition::swap(
            key,
            r.surface_container,
            row![
                icon_filled(glyph, 18.0).color(color),
                small(format!(
                    "{} : {}",
                    crate::i18n::t(what),
                    crate::i18n::t(txt)
                ))
                .color(r.on_surface_variant)
            ]
            .spacing(space::S)
            .align_y(Alignment::Center),
        )
        .into(),
    )
}

/// Top of the settings panel: the effect, or the AI effect playing (its
/// name editable, its description, regenerate / restore / delete).
fn panel_header(app: &App, kind: EffectKind) -> Element<'_, Message> {
    let r = &app.roles;
    let Some(ai) = app.active_ai() else {
        return row![
            super::motion::shape_badge(
                effect_icon(kind),
                56.0,
                7,
                r.secondary_container,
                r.on_secondary_container
            ),
            column![
                super::room::title(
                    crate::i18n::t(kind.name()).to_owned(),
                    &[typescale::TITLE_LARGE, 20.0, 18.0, 16.0],
                    iced::font::Weight::Semibold,
                    r.on_surface,
                ),
                muted("Réglages de l'effet", r)
            ]
            .spacing(space::XXS)
            .width(Length::Fill),
            widgets::round_icon_button(
                icons::SETTINGS_BACKUP_RESTORE,
                r,
                false,
                Some(Message::ResetParams(kind))
            ),
        ]
        .spacing(space::M)
        .align_y(Alignment::Center)
        .into();
    };
    let id = ai.id;
    let name = text_input(crate::i18n::t("Nom de l'effet"), &ai.name)
        .on_input(move |v| Message::AiRename(id, v))
        .size(20.0)
        .padding(Padding::from([6.0, 10.0]));
    column![
        row![
            super::motion::shape_badge(
                ai_icon(kind, &ai.params),
                56.0,
                9,
                r.tertiary_container,
                r.on_tertiary_container
            ),
            column![
                super::transition::text_field(name, r),
                small(ai_label(kind, &ai.params)).color(r.on_surface_variant),
            ]
            .spacing(space::XXS)
            .width(Length::Fill),
        ]
        .spacing(space::M)
        .align_y(Alignment::Center),
        row![
            icon(icons::AUTO_AWESOME, 16.0).color(r.tertiary),
            small(trf!("« {} »", ai.prompt))
                .color(r.on_surface_variant)
                .width(Length::Fill),
        ]
        .spacing(space::S)
        .align_y(Alignment::Center),
        beside(
            widgets::buttons([
                widgets::icon_label_button(
                    icons::AUTORENEW,
                    "Régénérer",
                    ButtonKind::Tonal,
                    r,
                    (!app.ai.busy && app.ai.installed).then_some(Message::AiRegenerate(id)),
                )
                .into(),
                widgets::icon_label_button(
                    icons::SETTINGS_BACKUP_RESTORE,
                    "Rétablir",
                    ButtonKind::Outlined,
                    r,
                    ai.original
                        .as_ref()
                        .is_some_and(|o| *o != ai.params)
                        .then_some(Message::ResetParams(kind)),
                )
                .into(),
            ]),
            WHOLE,
            widgets::icon_label_button(
                icons::DELETE,
                "Supprimer",
                ButtonKind::Outlined,
                r,
                Some(Message::AiDelete(id)),
            ),
            space::S,
        ),
    ]
    .spacing(space::M)
    .into()
}

/// The settings panel of the Effects page (the tour shows its end).
pub const PANEL_SCROLL_ID: &str = "effects-panel";

/// "Effet IA · Vagues · Respiration + Étoiles" (4.3), or the effect an AI
/// effect of 4.2 builds on.
fn ai_label(kind: EffectKind, params: &EffectParams) -> String {
    if kind == EffectKind::Composition {
        trf!("Effet IA · {}", crate::ai::summary(kind, params))
    } else {
        trf!("Effet IA · d'après « {} »", crate::i18n::t(kind.name()))
    }
}

/// The icon of an AI effect: its first pattern, else its base.
pub(super) fn ai_icon(kind: EffectKind, params: &EffectParams) -> char {
    use tuxrgb_core::effects::compose::{Base, Pattern, base_of, pattern_of};
    if kind != EffectKind::Composition {
        return effect_icon(kind);
    }
    match pattern_of(params, 1) {
        Pattern::Stars => return icons::NIGHTS_STAY,
        Pattern::Rain => return icons::WATER_DROP,
        Pattern::Comet => return icons::AUTO_AWESOME_MOTION,
        Pattern::Scanner => return icons::RADAR,
        Pattern::Fireflies => return icons::FLARE,
        Pattern::Bubbles => return icons::BUBBLE_CHART,
        Pattern::Lightning => return icons::THUNDERSTORM,
        Pattern::Sparks => return icons::AUTO_AWESOME,
        Pattern::None => {}
    }
    match base_of(params) {
        Base::Solid if params.choice(kind, "motion") == 1 => icons::AIR,
        Base::Solid => icons::CIRCLE,
        Base::Gradient => icons::GRADIENT,
        Base::Wave => icons::WAVES,
        Base::Plasma => icons::BLUR_ON,
        Base::Flames => icons::LOCAL_FIRE_DEPARTMENT,
        Base::Veils => icons::FLARE,
        Base::Ripples => icons::BUBBLE_CHART,
        Base::Spiral => icons::CYCLONE,
        Base::None => icons::AUTO_AWESOME,
    }
}

/// Ideas shown under the description field (made at once when clicked,
/// in the interface's language).
const AI_IDEAS: [&str; 4] = [
    "étoiles dorées sur une vague bleue",
    "rouge qui respire",
    "flammes vertes et étincelles",
    "aurore avec des lucioles",
];

/// The AI creation panel: switch the model on, then describe, create.
fn ai_creator(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let header = row![
        super::motion::shape_badge(icons::AUTO_AWESOME, 56.0, 9, r.tertiary, r.on_tertiary),
        column![
            title("Créer avec l'IA"),
            muted("Décrivez l'ambiance, TuxRGB crée l'effet.", r)
        ]
        .spacing(space::XXS)
        .width(Length::Fill),
        widgets::round_icon_button(icons::CLOSE, r, false, Some(Message::AiCreate(false))),
    ]
    .spacing(space::M)
    .align_y(Alignment::Center);
    let mut col = column![header].spacing(space::L);
    if !app.ai.installed {
        let body = column![
            row![
                icon(icons::SHIELD_LOCK, 22.0).color(r.primary),
                column![
                    label("Un modèle d'IA dédié, intégré à TuxRGB"),
                    small(
                        "Il est déjà dans l'application, compressé : l'activer le décompresse sur \
                         ce PC (moins de 1 Mo). Tout reste en local : pas de téléchargement, pas \
                         de compte, pas de connexion. Il ne tourne que pendant la création d'un \
                         effet ; l'effet créé est ensuite dessiné par le moteur habituel, comme \
                         les autres."
                    )
                    .color(r.on_surface_variant),
                ]
                .spacing(space::XXS)
                .width(Length::Fill),
            ]
            .spacing(space::M),
            row![
                widgets::hfill(),
                if app.ai.busy {
                    super::motion::loading_indicator(36.0, r.primary, true)
                } else {
                    widgets::icon_label_button(
                        icons::AUTO_AWESOME,
                        "Activer les effets IA",
                        ButtonKind::Filled,
                        r,
                        Some(Message::AiEnable),
                    )
                    .into()
                },
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(space::L);
        col = col.push(container(body).padding(space::L).style(style::card(
            *r,
            Surface::High,
            shape::LARGE,
        )));
    } else {
        let input = text_input(
            crate::i18n::t("Ex. : des étoiles dorées sur fond bleu nuit qui scintillent lentement"),
            &app.ai.prompt,
        )
        .on_input(Message::AiPrompt)
        .on_submit(Message::AiGenerate)
        .padding(12)
        .size(15.0);
        let mut ideas = row![].spacing(space::S);
        for idea in AI_IDEAS {
            let idea = crate::i18n::t(idea);
            ideas = ideas.push(
                button(small(idea))
                    .padding(Padding::from([6.0, 12.0]))
                    .style(style::chip(*r, false))
                    .on_press_maybe((!app.ai.busy).then(|| Message::AiTry(idea.to_owned()))),
            );
        }
        let actions: Element<'_, Message> = if app.ai.busy {
            row![
                super::motion::loading_indicator(36.0, r.primary, true),
                muted("Création de l'effet…", r),
            ]
            .spacing(space::M)
            .align_y(Alignment::Center)
            .into()
        } else {
            widgets::buttons([
                widgets::icon_label_button(
                    icons::AUTO_AWESOME,
                    "Créer l'effet",
                    ButtonKind::Filled,
                    r,
                    (!app.ai.prompt.trim().is_empty()).then_some(Message::AiGenerate),
                )
                .into(),
                widgets::icon_label_button(
                    icons::AUTORENEW,
                    "Surprends-moi",
                    ButtonKind::Tonal,
                    r,
                    Some(Message::AiSurprise),
                )
                .into(),
            ])
        };
        col = col.push(
            column![
                label("Description"),
                super::transition::text_field(input, r),
                ideas.wrap().vertical_spacing(space::S),
                actions,
            ]
            .spacing(space::M),
        );
        col = col.push(
            row![
                icon(icons::INFO, 18.0).color(r.on_surface_variant),
                small(
                    "Une base (couleur unie, dégradé, vagues, plasma, flammes, voiles, ondes, \
                     spirale) qui peut respirer, pulser, vaciller, clignoter ou changer de \
                     couleur, et jusqu'à deux motifs par-dessus (étoiles, pluie, comète, scanner, \
                     lucioles, bulles, éclairs, étincelles), chacun avec ses couleurs, sa vitesse, \
                     sa quantité, sa taille et sa direction. Ou un thème : feu de camp, océan, \
                     aurore, néon, Noël… En français, anglais, allemand ou espagnol."
                )
                .color(r.on_surface_variant)
                .width(Length::Fill),
            ]
            .spacing(space::S),
        );
    }
    if let Some(e) = &app.ai.error {
        col = col.push(small(e.as_str()).color(r.error));
    }
    col.into()
}

fn panel(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    let kind = app.config.effect;
    let mut col = column![panel_header(app, kind)].spacing(space::L);
    // The effect of this page is the global one: the whole setup, except
    // the devices, zones and fans given a setting of their own.
    let own: usize = app
        .scene
        .devices
        .iter()
        .map(|d| tuxrgb_core::lighting::custom_parts(&d.info, Some(&d.lighting)))
        .sum();
    let scope_line: Element<'_, Message> = if own == 0 {
        row![
            icon(icons::DEVICES, 18.0).color(r.on_surface_variant),
            small(
                "Effet global : appliqué à tout le setup. Chaque composant peut avoir son propre \
                 effet ou sa couleur (Appareils)."
            )
            .color(r.on_surface_variant)
            .width(Length::Fill),
        ]
        .spacing(space::S)
        .align_y(Alignment::Center)
        .into()
    } else {
        let words = row![
            icon(icons::DEVICES, 18.0).color(r.tertiary),
            small(if own == 1 {
                crate::i18n::t(
                    "Effet global : tout le setup, sauf 1 composant réglé à part dans Appareils.",
                )
                .to_owned()
            } else {
                trf!(
                    "Effet global : tout le setup, sauf {} composants réglés à part dans \
                     Appareils.",
                    own
                )
            })
            .color(r.on_surface_variant),
        ]
        .spacing(space::S)
        .align_y(Alignment::Center);
        let button = widgets::text_button(
            "Tout synchroniser",
            ButtonKind::Tonal,
            r,
            Some(Message::FollowGlobalEverywhere),
        );
        beside(words, SENTENCE, button, space::S)
    };
    col = col.push(scope_line);
    if let Some(h) = capture_hint(app, kind) {
        col = col.push(h);
    }
    col = col.push(param_controls(app, kind, ParamScope::Global));
    col = col.push(
        column![
            row![
                icon(icons::BRIGHTNESS_6, 20.0),
                label("Luminosité globale"),
                widgets::hfill(),
                text(format!("{:.0} %", app.config.brightness * 100.0))
                    .size(13.0)
                    .color(r.on_surface_variant)
            ]
            .spacing(space::S)
            .align_y(Alignment::Center),
            super::motion::slider(r, 0.0..=1.0, app.config.brightness, Message::SetBrightness)
                .step(0.01)
                .height(40.0),
            row![
                icon(icons::COLORIZE, 20.0),
                label("Saturation globale"),
                widgets::hfill(),
                text(format!("{:.0} %", app.config.saturation * 100.0))
                    .size(13.0)
                    .color(r.on_surface_variant)
            ]
            .spacing(space::S)
            .align_y(Alignment::Center),
            super::motion::slider(r, 0.0..=2.0, app.config.saturation, Message::SetSaturation)
                .step(0.01)
                .stops(&[1.0])
                .height(40.0),
            small("0 % = blanc · 100 % = couleurs d'origine · 200 % = plus vives, même teinte")
                .color(r.on_surface_variant),
        ]
        .spacing(space::XS),
    );
    // Live preview: a third of the panel height (16:9 canvas), with device
    // names; the settings above get the rest.
    let preview = column![
        row![
            icon_filled(icons::VISIBILITY, 18.0).color(r.primary),
            label("Aperçu en direct").color(r.primary),
        ]
        .spacing(space::S)
        .align_y(Alignment::Center),
        super::canvas::view(app, None, false),
    ]
    .spacing(space::S)
    .height(Length::FillPortion(3));
    // Another effect: its settings fade in instead of switching at once.
    let key = EffectKind::ALL
        .iter()
        .position(|k| *k == kind)
        .unwrap_or_default() as u64;
    let (key, col): (u64, Element<'_, Message>) = if app.ai.creating {
        (u64::MAX, ai_creator(app))
    } else {
        // An AI effect has settings of its own: its own fade.
        (
            app.config.active_ai.map_or(key, |id| 1000 + u64::from(id)),
            col.into(),
        )
    };
    let col = super::transition::swap(key, r.surface_container, col);
    container(
        column![
            super::transition::smooth_scroll(
                scrollable(container(col).padding(Padding {
                    right: space::M,
                    ..Padding::ZERO
                }))
                .id(PANEL_SCROLL_ID)
                .height(Length::FillPortion(6)),
                r,
            ),
            preview,
        ]
        .spacing(space::L),
    )
    .padding(space::XL)
    .width(Length::FillPortion(3))
    .height(Length::Fill)
    .style(style::card(
        *r,
        Surface::Default,
        shape::EXTRA_LARGE_INCREASED,
    ))
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let header = page_header(
        app,
        "Effets",
        "Choisissez un effet : il est appliqué instantanément à tout le setup.",
        row![super::dashboard::status_chip(app)].into(),
    );
    column![
        header,
        row![
            container(gallery(app)).width(Length::FillPortion(4)),
            panel(app)
        ]
        .spacing(space::XL)
        .height(Length::Fill),
    ]
    .spacing(space::XL)
    .into()
}
