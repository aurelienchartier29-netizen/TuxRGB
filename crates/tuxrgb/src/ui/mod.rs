//! Views. Layout: M3 Expressive navigation rail + page, with overlays
//! (dialogs, snackbar). The onboarding wizard replaces the whole shell.

pub mod backdrop;
pub mod canvas;
pub mod color_picker;
pub mod controllers;
pub mod corners;
mod credits;
mod dashboard;
mod devices;
mod displays;
pub(crate) mod effects;
mod fan_curve;
mod fans;
pub mod fonts;
#[rustfmt::skip]
// (An icon no longer used: gone from `assets/fonts/icons.txt` too. Linux
// uses them all.)
#[cfg_attr(windows, allow(dead_code))]
pub mod icons;
pub mod led_editor;
pub mod motion;
pub mod onboarding;
mod room;
pub mod settings;
pub mod style_picker;
pub mod titlebar;
pub mod transition;
mod white_balance;
pub mod widgets;
pub(crate) mod wrap;

use self::motion::button;
use self::transition::veil;
use crate::app::{App, License, Message, Modal, Page, SettingsView, ViewSnap};
use crate::theme::Roles;
use crate::theme::motion::{settle_time, step_response};
use crate::theme::style::{self, ButtonKind, Surface};
use crate::theme::tokens::{RAIL_WIDTH, shape, space};
use crate::theme::tokens::{SpringSpec, motion as springs};
use crate::theme::with_alpha;
use iced::widget::{
    Space, center, column, container, mouse_area, opaque, row, scrollable, stack, text,
};
use iced::{Alignment, Background, Element, Length, Padding};
use widgets::{body, icon, icon_filled, muted, small, title};

pub fn view(app: &App) -> Element<'_, Message> {
    let r = &app.roles;
    crate::theme::glass::set_view_roles(*r);
    crate::theme::light::set_theme(r);
    let shell = |app| row![nav_rail(app), page(app)].into();
    let base: Element<'_, Message> = match (&app.transition, &app.wizard) {
        // Wizard steps, wizard ↔ app: the whole window fades through.
        (Some(t), wizard) if t.whole => {
            let current = || match wizard {
                Some(w) => onboarding::view(app, w),
                None => shell(app),
            };
            let from = || match &t.from {
                ViewSnap::Wizard(w) => onboarding::view(app, w),
                ViewSnap::Main(..) => shell(app),
            };
            fade_through(app, from, current)
        }
        (_, Some(w)) => onboarding::view(app, w),
        (_, None) => shell(app),
    };
    let mut layers = stack![
        container(base)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(style::page(*r)),
        Element::new(crate::theme::light::Probe),
    ];
    if let Some(m) = app.modal {
        // Fades and grows in (expressive spring), fades and shrinks out.
        let t = app.modal_t.value();
        let roles = app.roles.faded(t);
        let (dialog, dismiss) = match m {
            Modal::ResetAccess => (reset_dialog(app, roles), Message::AskResetAccess(false)),
            Modal::License(l) => (license_dialog(roles, l), Message::ShowLicense(None)),
        };
        layers = layers.push(dialog_layer(app, dialog, dismiss, t));
    }
    if let Some((_, msg)) = &app.snackbar {
        layers = layers.push(snackbar(app, msg));
    }
    // Linux: TuxRGB's own title bar above everything.
    let window: Element<'_, Message> = if app.titlebar_shown() {
        titlebar::frame(app, layers.into())
    } else {
        layers.into()
    };
    // Glass: the soft backdrop under the whole window, title bar included.
    let window: Element<'_, Message> = match &app.glass_backdrop {
        Some((_, handle)) if crate::theme::glass::on() => {
            stack![transition::glass_backdrop(handle.clone()), window].into()
        }
        _ => window,
    };
    // Rounded corners (4.7): cut out last, over everything drawn.
    if app.rounded_corners() {
        stack![window, corners::mask(corners::RADIUS)].into()
    } else {
        window
    }
}

/// M3 "fade through" on the Material springs: the outgoing view fades
/// into the background colour (fast effects spring), then the incoming one
/// fades in (default effects) while growing from 95 % (expressive default
/// spatial: a slight overshoot). A transformation: no re-layout.
const FADE_OUT: SpringSpec = springs::FAST_EFFECTS;
const FADE_IN: SpringSpec = springs::DEFAULT_EFFECTS;
const GROW: SpringSpec = springs::EXPRESSIVE_DEFAULT_SPATIAL;

/// Animation seconds of the fade-out half.
pub fn fade_out_time() -> f32 {
    settle_time(FADE_OUT, 0.01)
}

/// The page change started `t` animation seconds ago is over.
pub fn fade_through_done(t: f32) -> bool {
    t - fade_out_time() > settle_time(FADE_IN, 0.002).max(settle_time(GROW, 0.01))
}

/// Only the view shown is built (the outgoing one, then the incoming one).
fn fade_through<'a>(
    app: &'a App,
    from: impl FnOnce() -> Element<'a, Message>,
    current: impl FnOnce() -> Element<'a, Message>,
) -> Element<'a, Message> {
    let p = app.transition_t;
    let bg = app.roles.surface;
    let out = fade_out_time();
    // Glass: the views fade into the backdrop, not into a flat colour. The
    // look being switched to decides (a change of look fades into its
    // background from the start, so nothing jumps half-way).
    let glass = if app.config.appearance.style == crate::config::UiStyle::Glass {
        app.glass_backdrop.as_ref().map(|(_, h)| h.clone())
    } else {
        None
    };
    if p < out {
        let k = step_response(p, FADE_OUT);
        veil(from())
            .color(with_alpha(bg, k))
            .backdrop(glass)
            .block(true)
            .into()
    } else {
        let k = step_response(p - out, FADE_IN);
        let g = step_response(p - out, GROW);
        // Clicks reach the new page as soon as it can be seen.
        veil(current())
            .color(with_alpha(bg, 1.0 - k))
            .backdrop(glass)
            .scale(0.95 + 0.05 * g)
            .block(k < 0.9)
            .into()
    }
}

/// Scrim + dialog for the dialog animation value `t`: the scrim darkens,
/// the dialog (colours already faded by `t`) grows from 90 % with an
/// expressive spring; on the way out it fades while shrinking slightly.
fn dialog_layer<'a>(
    app: &'a App,
    dialog: Element<'a, Message>,
    on_dismiss: Message,
    t: f32,
) -> Element<'a, Message> {
    let opening = app.confirm_reset || app.license.is_some();
    let a = t.clamp(0.0, 1.0);
    let scale = if opening {
        0.9 + 0.1 * t
    } else {
        0.94 + 0.06 * a
    };
    let scrim_color = with_alpha(app.roles.scrim, 0.45 * a);
    let mut scrim = mouse_area(
        container(Space::new().width(Length::Fill).height(Length::Fill)).style(move |_| {
            container::Style {
                background: Some(Background::Color(scrim_color)),
                ..container::Style::default()
            }
        }),
    );
    if opening {
        scrim = scrim.on_press(on_dismiss);
    }
    // Default text colour of the dialog fades too.
    let theme = app.roles.faded(a).iced_theme();
    let dialog = veil(
        iced::widget::themer(Some(theme), dialog).text_color(|t: &iced::Theme| t.palette().text),
    )
    .scale(scale)
    .block(!opening || t < 0.9);
    stack![scrim, dialog].into()
}

/// The TuxRGB penguin (embedded RGBA, no image decoder needed).
pub fn logo<'a>(size: f32) -> Element<'a, Message> {
    static HANDLE: std::sync::OnceLock<iced::widget::image::Handle> = std::sync::OnceLock::new();
    let handle = HANDLE
        .get_or_init(|| {
            // 256 px: sharp up to 112 px on a 2x screen.
            iced::widget::image::Handle::from_rgba(
                256,
                256,
                include_bytes!("../../assets/logo-256.rgba").as_slice(),
            )
        })
        .clone();
    iced::widget::image(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Pages of the navigation rail.
const NAV_ITEMS: [(Page, char, &str); 7] = [
    (Page::Home, icons::SPACE_DASHBOARD, "Accueil"),
    (Page::Effects, icons::AUTO_AWESOME, "Effets"),
    (Page::Devices, icons::DEVICES, "Appareils"),
    (Page::Displays, icons::BROWSE_ACTIVITY, "Afficheurs"),
    (Page::Fans, icons::MODE_FAN, "Ventilation"),
    (Page::Controllers, icons::SPORTS_ESPORTS, "Manettes"),
    (Page::Settings, icons::SETTINGS, "Réglages"),
];

/// Pages shown in the rail on this system (game controllers: Linux only
/// for now).
fn nav_pages() -> impl Iterator<Item = (Page, char, &'static str)> {
    NAV_ITEMS
        .into_iter()
        .filter(|(p, _, _)| *p != Page::Controllers || cfg!(target_os = "linux"))
}

/// How tightly the rail is laid out: roomy when the window is tall enough,
/// closer when it is short (1366 × 768 screens, the minimum height), so the
/// power switch always stays in view.
#[derive(Clone, Copy, PartialEq, Debug)]
enum RailDensity {
    Roomy,
    Compact,
    /// No logo (shorter than the minimum height: scaling, odd screens).
    Tight,
}

/// Height of one item of the rail (indicator, caption, padding).
const RAIL_ITEM: f32 = 60.0;

impl RailDensity {
    /// Gap between the items.
    fn gap(self) -> f32 {
        match self {
            RailDensity::Roomy => space::M,
            RailDensity::Compact | RailDensity::Tight => space::XS,
        }
    }

    /// Height the rail needs with `items` pages.
    fn height(self, items: usize) -> f32 {
        let n = items as f32;
        let gap = self.gap();
        let (top, bottom) = match self {
            // Logo block, then a space; the switch and its margin.
            RailDensity::Roomy => (
                space::L * 2.0 + 56.0 + gap + space::L + gap,
                56.0 + space::XL,
            ),
            RailDensity::Compact => (space::M + 40.0 + space::XS + gap, 56.0 + space::L),
            RailDensity::Tight => (space::S + gap, 56.0 + space::L),
        };
        top + n * RAIL_ITEM + (n - 1.0) * gap + 2.0 * gap + bottom
    }

    fn for_height(height: f32) -> Self {
        let items = nav_pages().count();
        if height >= RailDensity::Roomy.height(items) {
            RailDensity::Roomy
        } else if height >= RailDensity::Compact.height(items) {
            RailDensity::Compact
        } else {
            RailDensity::Tight
        }
    }
}

fn nav_rail(app: &App) -> Element<'_, Message> {
    iced::widget::responsive(move |size| rail(app, RailDensity::for_height(size.height)))
        .width(Length::Fixed(RAIL_WIDTH))
        .into()
}

fn rail(app: &App, density: RailDensity) -> Element<'_, Message> {
    let r = &app.roles;
    let gap = density.gap();
    let mut col = match density {
        RailDensity::Roomy => column![
            container(logo(56.0)).padding(Padding::from([space::L, 0.0])),
            Space::new().height(space::L),
        ],
        RailDensity::Compact => column![container(logo(40.0)).padding(Padding {
            top: space::M,
            bottom: space::XS,
            ..Padding::ZERO
        })],
        RailDensity::Tight => column![Space::new().height(space::S)],
    }
    .align_x(Alignment::Center)
    .spacing(gap)
    .width(Length::Fixed(RAIL_WIDTH));

    for (page, glyph, caption) in nav_pages() {
        let amount = app.nav[page.index()].value();
        let a = amount.clamp(0.0, 1.0);
        // Indicator pill expands horizontally from the centre (spring).
        let pill_w = 32.0 + 24.0 * amount.clamp(0.0, 1.2);
        // The icon fills and the label turns bold half-way through the
        // indicator's spring, while their colours ease continuously.
        let ink = crate::theme::mix(r.on_surface_variant, r.on_secondary_container, a);
        let glyph_el = if a >= 0.5 {
            icon_filled(glyph, 24.0).color(ink)
        } else {
            icon(glyph, 24.0).color(ink)
        };
        let indicator = container(glyph_el)
            .center_x(Length::Fixed(pill_w))
            .center_y(Length::Fixed(32.0))
            .style(style::indicator(*r, amount));
        let caption = text(crate::i18n::t(caption))
            .size(12.0)
            .font(widgets::weight(if a >= 0.5 {
                iced::font::Weight::Bold
            } else {
                iced::font::Weight::Medium
            }))
            .color(crate::theme::mix(r.on_surface_variant, r.on_surface, a));
        col = col.push(
            button(
                column![
                    container(indicator).center_x(Length::Fixed(64.0)),
                    container(caption).center_x(Length::Fixed(80.0))
                ]
                .spacing(space::XS)
                .align_x(Alignment::Center),
            )
            .width(Length::Fixed(80.0))
            .padding(Padding::from([space::XS, 0.0]))
            .style(style::nav_item(*r))
            .on_press(Message::Navigate(page)),
        );
    }
    col = col.push(Space::new().height(Length::Fill));
    // Master switch at the bottom of the rail.
    let on = app.config.output_enabled;
    col = col.push(
        container(
            button(
                container(icon_filled(icons::POWER_SETTINGS_NEW, 24.0))
                    .center_x(Length::Fixed(24.0))
                    .center_y(Length::Fixed(24.0)),
            )
            .padding(16)
            .style(style::fab(*r, on))
            .on_press(Message::SetOutput(!on)),
        )
        .padding(Padding {
            bottom: if density == RailDensity::Roomy {
                space::XL
            } else {
                space::L
            },
            ..Padding::ZERO
        }),
    );
    // M3: the navigation rail sits directly on the surface.
    container(col).height(Length::Fill).into()
}

fn page(app: &App) -> Element<'_, Message> {
    let current = || page_body(app, app.page, app.settings_view);
    match &app.transition {
        Some(t) if !t.whole => {
            let from = || match &t.from {
                ViewSnap::Main(p, v) => page_body(app, *p, *v),
                ViewSnap::Wizard(_) => page_body(app, app.page, app.settings_view),
            };
            fade_through(app, from, current)
        }
        _ => current(),
    }
}

/// A page with its margins.
fn page_body(app: &App, page: Page, settings_view: SettingsView) -> Element<'_, Message> {
    let content = match page {
        Page::Home => dashboard::view(app),
        Page::Effects => effects::view(app),
        Page::Devices => devices::view(app),
        Page::Displays => displays::view(app),
        Page::Fans => fans::view(app),
        Page::Controllers => controllers::view(app),
        Page::Settings => match settings_view {
            SettingsView::Main => settings::view(app),
            SettingsView::Credits => credits::view(app),
        },
    };
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: space::XL,
            right: space::XXL,
            bottom: space::XL,
            left: space::XXL,
        })
        .into()
}

/// Centred dialog surface.
fn dialog_card(r: Roles, content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    center(opaque(
        container(content)
            .width(Length::Fixed(width))
            .padding(space::XL)
            .style(move |theme| {
                if crate::theme::glass::on() {
                    // Thick glass: the page under the scrim must not show
                    // through the text.
                    return crate::theme::glass::sheet(&r, shape::EXTRA_LARGE_INCREASED);
                }
                style::card(r, Surface::High, shape::EXTRA_LARGE_INCREASED)(theme)
            }),
    ))
    .into()
}

fn reset_dialog(app: &App, roles: Roles) -> Element<'_, Message> {
    let r = &roles;
    let content = column![
        icon_filled(icons::RESTART_ALT, 28.0).color(r.secondary),
        title("Réinitialiser l'accès matériel ?"),
        body(if cfg!(windows) {
            "TuxRGB va retirer le mode administrateur qu'il a configuré (Windows demandera une \
             confirmation), effacer l'état du premier lancement puis relancer l'assistant d'accès \
             matériel.\n\nUtile après un changement de carte mère, de RAM ou de périphérique, ou si \
             un appareil n'est plus détecté."
        } else {
            "TuxRGB va retirer les règles udev et la configuration I2C qu'il a installées \
             (votre mot de passe administrateur sera demandé), effacer l'état du premier \
             lancement puis relancer l'assistant d'accès matériel.\n\nUtile après un changement \
             de carte mère, de RAM ou de périphérique, ou si un appareil n'est plus détecté."
        })
        .color(r.on_surface_variant),
        row![
            widgets::hfill(),
            widgets::text_button(
                "Annuler",
                ButtonKind::Text,
                r,
                Some(Message::AskResetAccess(false))
            ),
            widgets::icon_label_button(
                icons::RESTART_ALT,
                "Réinitialiser",
                ButtonKind::Danger,
                r,
                (!app.helper_busy).then_some(Message::ConfirmResetAccess)
            ),
        ]
        .spacing(space::S)
        .align_y(Alignment::Center),
    ]
    .spacing(space::L);
    dialog_card(roles, content.into(), 520.0)
}

fn license_dialog<'a>(roles: Roles, license: License) -> Element<'a, Message> {
    let r = &roles;
    let (name, body_text) = match license {
        License::Gpl2 => ("GNU GPL v2 (TuxRGB, OpenRGB)", crate::credits::GPL2_TEXT),
        License::Lgpl3 => ("GNU LGPL v3 (Qt)", crate::credits::LGPL3_TEXT),
        License::Apache2 => ("Apache License 2.0", crate::credits::APACHE2_TEXT),
        License::Mit => ("Licence MIT", crate::credits::MIT_TEXT),
    };
    let content = column![
        row![
            title(name),
            widgets::hfill(),
            widgets::round_icon_button(icons::CLOSE, r, false, Some(Message::ShowLicense(None)))
        ]
        .align_y(Alignment::Center),
        container(transition::smooth_scroll(
            scrollable(
                text(body_text)
                    .size(12.0)
                    .font(iced::Font::MONOSPACE)
                    .width(Length::Fill)
            )
            .spacing(space::S)
            .height(Length::Fixed(480.0)),
            r,
        ))
        .padding(space::M)
        .style(style::card(*r, Surface::Lowest, shape::LARGE)),
    ]
    .spacing(space::L);
    dialog_card(roles, content.into(), 760.0)
}

fn snackbar<'a>(app: &'a App, msg: &'a str) -> Element<'a, Message> {
    let r = &app.roles;
    // Slides up from below the window edge with a slight overshoot.
    let t = app.snack_in.value();
    let lift = (1.0 - t) * -72.0;
    let alpha = t.clamp(0.0, 1.0);
    let glass = crate::theme::glass::on();
    let bg = with_alpha(r.inverse_surface, alpha * if glass { 0.94 } else { 1.0 });
    let fg = with_alpha(r.inverse_on_surface, alpha);
    container(
        container({
            let mut line = row![
                icon_filled(icons::INFO, 20.0).color(with_alpha(r.inverse_primary, alpha)),
                text(msg).size(14.0).color(fg).width(Length::Shrink),
            ]
            .spacing(space::M)
            .align_y(Alignment::Center);
            // Its action (« Annuler »), in the inverse primary colour.
            if let Some((caption, message)) = &app.snack_action {
                let accent = with_alpha(r.inverse_primary, alpha);
                line = line.push(
                    button(widgets::label(*caption).color(accent))
                        .padding(Padding::from([6.0, 12.0]))
                        .style(move |_, status| iced::widget::button::Style {
                            background: matches!(
                                status,
                                iced::widget::button::Status::Hovered
                                    | iced::widget::button::Status::Pressed
                            )
                            .then(|| Background::Color(with_alpha(accent, 0.12))),
                            border: iced::Border {
                                radius: shape::FULL.into(),
                                ..iced::Border::default()
                            },
                            ..Default::default()
                        })
                        .on_press(message.clone()),
                );
            }
            line
        })
        .padding(Padding::from([14.0, 20.0]))
        .max_width(680.0)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: iced::Border {
                // Glass: a capsule with a rim of light.
                color: if glass {
                    iced::Color::from_rgba(1.0, 1.0, 1.0, 0.14 * alpha)
                } else {
                    iced::Color::TRANSPARENT
                },
                width: if glass { 1.0 } else { 0.0 },
                radius: if glass { shape::FULL } else { shape::LARGE }.into(),
            },
            shadow: crate::theme::light::shadow(
                iced::Color::from_rgba(0.0, 0.0, 0.0, 0.3 * alpha),
                3.0,
                8.0,
            ),
            ..container::Style::default()
        }),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::End)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        left: 0.0,
        bottom: (space::XL + lift).max(0.0),
    })
    .into()
}

/// Page header: big title + supporting text + trailing actions.
pub fn page_header<'a>(
    app: &'a App,
    heading: &'a str,
    supporting: impl crate::i18n::Txt<'a>,
    actions: Element<'a, Message>,
) -> Element<'a, Message> {
    let r = &app.roles;
    row![
        column![widgets::headline(heading), muted(supporting, r)]
            .spacing(space::XS)
            .width(Length::Fill),
        actions,
    ]
    .align_y(Alignment::Center)
    .spacing(space::L)
    .into()
}

/// What a page shows while the engine looks for the hardware: the M3
/// Expressive loading indicator (contained) and a line of text.
pub fn loading_state<'a>(
    app: &'a App,
    heading: &'a str,
    supporting: &'a str,
) -> Element<'a, Message> {
    let r = &app.roles;
    center(
        column![
            motion::loading_indicator_contained(
                64.0,
                r.primary_container,
                r.on_primary_container,
                true
            ),
            title(heading),
            small(supporting).color(r.on_surface_variant),
        ]
        .spacing(space::M)
        .align_x(Alignment::Center),
    )
    .into()
}

pub fn empty_state<'a>(
    app: &'a App,
    glyph: char,
    heading: &'a str,
    supporting: &'a str,
) -> Element<'a, Message> {
    let r = &app.roles;
    center(
        column![
            icon(glyph, 48.0).color(r.on_surface_variant),
            title(heading),
            small(supporting).color(r.on_surface_variant),
        ]
        .spacing(space::S)
        .align_x(Alignment::Center),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rail_fits_from_the_minimum_height() {
        let items = nav_pages().count();
        // Minimum window height (660) minus the title bar (40).
        let shortest = 660.0 - titlebar::HEIGHT;
        let there = RailDensity::for_height(shortest);
        assert!(there.height(items) <= shortest);
        // (One page less on Windows, without the controllers: roomy.)
        if items >= 7 {
            assert_eq!(there, RailDensity::Compact);
        }
        // The usual window (1320 × 860) and a full HD screen: roomy.
        assert_eq!(
            RailDensity::for_height(860.0 - titlebar::HEIGHT),
            RailDensity::Roomy
        );
        // 1366 × 768 with a panel: closer, the switch in view.
        if items >= 7 {
            assert_eq!(RailDensity::for_height(690.0), RailDensity::Compact);
        }
        assert_eq!(RailDensity::for_height(400.0), RailDensity::Tight);
        assert!(RailDensity::Roomy.height(7) > RailDensity::Compact.height(7));
    }
}
