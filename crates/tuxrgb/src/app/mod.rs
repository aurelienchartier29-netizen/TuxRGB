//! Application state, messages and update logic (Elm architecture).

mod access;
mod ai;
mod devices;
mod effects;
mod extras;
#[cfg(test)]
mod fits;
mod issues;
mod lights;
mod look;
mod message;
mod network;
#[cfg(test)]
mod tests;
mod tour;
mod types;
mod updates;
mod windowing;
mod wizard;

pub use message::Message;
use message::makes_sense;
#[cfg(test)]
pub(crate) use tests::one_at_a_time;
pub use types::*;

use crate::config::{
    AccentSource, Config, LanguagePref, MotionPref, Onboarding, RendererPref, SchemeVariant,
    ServerKind, ThemeMode, UiStyle,
};
use crate::paths;
use crate::privileges::{self, Diagnostics, HelperError, HelperReport};
use crate::services::{
    CaptureRequest, CaptureStatus, ServiceCommand, ServiceEvent, ServiceHandle, StartConfig,
};
use crate::theme::appearance::SystemAppearance;
use crate::theme::motion::Spring;
use crate::theme::tokens::motion;
use crate::theme::{BREEZE_ACCENT, Roles};
use crate::tray::{TrayAction, TrayState};
use crate::ui;
use iced::{Size, Subscription, Task, window};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tuxrgb_core::device::demo_devices;
use tuxrgb_core::engine::{EngineCommand, EngineScene, Frame};
use tuxrgb_core::layout::Target;
use tuxrgb_core::{
    DeviceInfo, DeviceKey, EffectKind, EffectParams, ParamValue, PartLighting, Placement, Rgb,
    Scene,
};
use tuxrgb_openrgb::{
    Brand, BridgeCommand, BridgeConfig, BridgeEvent, BridgeStatus, NetLight, ZoneResize,
};

/// First automatic update check, once the start-up work is done.
const UPDATE_CHECK_DELAY: Duration = Duration::from_secs(8);

/// Automatic checks are at least this far apart (across restarts).
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 3600);

/// While the window is closed, unused memory is given back this often.
const TRAY_TRIM_PERIOD: Duration = Duration::from_secs(10 * 60);
/// Started in the tray: what only the start needed goes back sooner.
const START_TRIM_DELAY: Duration = Duration::from_secs(60);

/// The engine's frame rate while a game runs (game mode): the bridge's own
/// pace for the devices then.
const GAME_FPS: u32 = 30;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub struct App {
    pub config: Config,
    /// White balance being set ([`Message::WhiteSelect`]; never saved, off
    /// when leaving the page or the wizard step).
    pub white_item: Option<WhiteItem>,
    pub onboarding: Onboarding,
    pub wizard: Option<Wizard>,
    pub page: Page,
    pub settings_view: SettingsView,
    pub settings_section: SettingsSection,
    pub window: Option<window::Id>,
    pub services: Option<ServiceHandle>,

    // Hardware
    pub bridge_status: BridgeStatus,
    pub devices: Vec<DeviceInfo>,
    pub scene: Scene,
    pub using_demo: bool,
    pub preview: Option<Arc<Frame>>,
    /// Blurred glow of the effect behind the canvas devices.
    pub backdrop: Option<iced::widget::image::Handle>,
    /// Glass look: the window's backdrop and the colours it was built from.
    pub glass_backdrop: Option<(
        crate::theme::glass::backdrop::Key,
        iced::widget::image::Handle,
    )>,
    /// A change of look waits for the outgoing view to have faded out.
    style_flip: bool,
    /// Transparency of the glass on screen, easing to the setting.
    glass_t: Spring,
    pub selected_device: Option<usize>,
    /// Tab of the selected device's sheet (Devices page, 4.1).
    pub device_tab: DeviceTab,
    /// The fan of the selected device picked on the canvas, if any.
    pub selected_segment: Option<usize>,
    /// What is being typed in the network lights section.
    pub net: NetForm,
    /// Hardware displays found (from the displays thread), and their
    /// previews as images (made once per new picture).
    pub displays: Vec<crate::displays::DisplayState>,
    /// Ventilation page: the fans and temperatures, and the fan being
    /// renamed (id, text).
    pub fans: crate::fans::FansState,
    pub fan_rename: Option<(String, String)>,
    /// Game controllers found (from the controllers thread, 4.6).
    pub controllers: Vec<crate::controllers::Controller>,
    /// Every screen is off (DPMS, Windows display state).
    pub screen_off: bool,
    pub display_previews: std::collections::HashMap<String, (usize, iced::widget::image::Handle)>,
    pub diagnostics: Option<Diagnostics>,
    pub findings: Option<privileges::Findings>,
    /// The SMBus fix was applied: a reboot is needed.
    pub smbus_reboot_pending: bool,
    /// Programs using the SMBus: the RAM and SMBus motherboards are left
    /// alone while they run (see `tuxrgb_openrgb::conflicts`).
    pub smbus_blocked: Vec<String>,
    /// A game runs: the bus devices keep their colour (mode jeu).
    pub game_running: bool,
    /// The bootloader must be changed by hand (NixOS…): instructions.
    pub smbus_manual: Option<String>,
    pub helper_busy: bool,
    pub audio_status: CaptureStatus,
    pub screen_status: CaptureStatus,
    pub shader_status: CaptureStatus,
    /// What the players play ("Pochette", 4.7), and its thumbnail ready
    /// for the interface.
    pub now_playing: Option<crate::media::NowPlaying>,
    pub now_playing_image: Option<iced::widget::image::Handle>,
    pub tray_available: bool,
    pub canvas_cache: crate::ui::canvas::RigCache,

    // Theme & motion
    pub system: SystemAppearance,
    pub roles: Roles,
    /// See [`App::theme`].
    iced_theme: std::cell::RefCell<Option<(Roles, iced::Theme)>>,
    roles_from: Roles,
    roles_to: Roles,
    theme_t: Spring,
    pub nav: [Spring; Page::ALL.len()],
    /// View transition in progress, and the animation seconds since it
    /// started (see `ui::fade_through_done`).
    pub transition: Option<ViewTransition>,
    pub transition_t: f32,
    view_seen: ViewKey,
    wizard_seen: Option<Wizard>,
    /// The window was opened with the desktop's title bar.
    window_decorated: bool,
    /// The open window was created transparent, for its rounded corners.
    window_transparent: bool,
    /// The window is maximised (own title bar: maximise / restore icon).
    pub window_maximized: bool,
    /// The desktop shows it full screen (its own shortcut: TuxRGB has none).
    window_fullscreen: bool,
    /// Dialog on screen (also while it fades out) and its appearance.
    pub modal: Option<Modal>,
    pub modal_t: Spring,
    /// Snackbar entrance (slides up with an expressive spring) and exit.
    pub snack_in: Spring,
    snack_closing: bool,
    /// The picker that was open last, kept while it collapses.
    pub picker_last: Option<(EffectKind, &'static str)>,
    picker_seen: Option<(EffectKind, &'static str)>,
    /// Banners of the home page and of the devices page.
    pub home_banners: Presence<Issue>,
    pub device_banners: Presence<Issue>,
    /// When each device was first seen: new devices fade and grow in.
    device_seen: std::collections::BTreeMap<DeviceKey, Instant>,
    /// Motion tour: animation state held still for a capture (a capture
    /// re-renders the last frame; text whose layout changed since would be
    /// missing from it).
    tour_frozen: bool,
    /// Screenshot tour: the theme before the AMOLED stop, put back after it.
    tour_theme: Option<ThemeMode>,
    pub cards: [Spring; EffectKind::ALL.len()],
    last_tick: Option<Instant>,

    // Transient UI state
    pub picker: Option<(EffectKind, &'static str)>,
    pub hex_input: String,
    pub snackbar: Option<(u64, String)>,
    /// Button of the snackbar (« Annuler »…).
    pub snack_action: Option<(&'static str, Message)>,
    /// AI effects (4.2).
    pub ai: AiState,
    /// The "Quoi de neuf" card on the home page (4.2).
    pub whats_new: bool,
    snack_seq: u64,
    pub confirm_reset: bool,
    /// Pending LED counts typed for resizable zones, by (device, zone).
    pub zone_edits: std::collections::BTreeMap<(DeviceKey, usize), String>,
    /// Part (device, zone, part) whose colour picker is open.
    pub part_picker: Option<(DeviceKey, usize, usize)>,
    /// The one closed last, kept while it collapses.
    pub part_picker_last: Option<(DeviceKey, usize, usize)>,
    part_picker_seen: Option<(DeviceKey, usize, usize)>,
    /// Part (device, zone, part) whose own-effect settings are open (they
    /// take the place of the zones under the canvas).
    pub own_editor: Option<(DeviceKey, usize, usize)>,
    /// Device whose LEDs are being edited one by one (3.7).
    pub led_editor: Option<DeviceKey>,
    pub led_tool: crate::ui::led_editor::LedTool,
    /// Colour of the per-LED brush.
    pub led_brush: Rgb,
    /// Its colour picker is open / still on screen while it collapses.
    pub led_picker: bool,
    pub led_picker_shown: bool,
    /// Colour picker of a part's own effect: (device, zone, part, setting).
    pub own_picker: Option<(DeviceKey, usize, usize, &'static str)>,
    pub own_picker_last: Option<(DeviceKey, usize, usize, &'static str)>,
    own_picker_seen: Option<(DeviceKey, usize, usize, &'static str)>,
    pub license: Option<License>,
    pub restart_required: bool,
    config_dirty: bool,
    quitting: bool,
    /// The window has keyboard focus (a new launch then has nothing to do).
    window_focused: bool,
    /// The window is being closed only to be opened again in front.
    reopen_pending: bool,
    restore_attempted: std::collections::BTreeSet<(DeviceKey, usize)>,
    /// Issues already sent as desktop notifications this session.
    notified: std::collections::BTreeSet<&'static str>,
    /// New version check and installation (see `update.rs`).
    pub update: crate::update::State,
}

/// Ubuntu / Debian package of a library the bundled OpenRGB takes from the
/// system (see `packaging/appimage/build-appimage.sh`, `EXCLUDE_RE`).
fn missing_library_package(lib: &str) -> Option<&'static str> {
    Some(match lib {
        "libOpenGL.so.0" => "libopengl0",
        "libGLX.so.0" => "libglx0",
        "libEGL.so.1" => "libegl1",
        "libGLdispatch.so.0" => "libglvnd0",
        "libgomp.so.1" => "libgomp1",
        "libxkbcommon.so.0" => "libxkbcommon0",
        "libX11.so.6" => "libx11-6",
        "libfontconfig.so.1" => "libfontconfig1",
        "libfreetype.so.6" => "libfreetype6",
        "libharfbuzz.so.0" => "libharfbuzz0b",
        "libpng16.so.16" => "libpng16-16t64",
        "libdbus-1.so.3" => "libdbus-1-3",
        "libglib-2.0.so.0" => "libglib2.0-0t64",
        "libudev.so.1" => "libudev1",
        "libzstd.so.1" => "libzstd1",
        "libz.so.1" => "zlib1g",
        _ => return None,
    })
}

/// A moment whose arrival animation is over. (A computer that has just
/// started has no five seconds ago on Windows.)
fn long_ago() -> Instant {
    let now = Instant::now();
    now.checked_sub(Duration::from_secs(5)).unwrap_or(now)
}

/// After a change of `now` (as last `seen`): the one it replaces is kept as
/// `last`, unless it is back.
fn keep_last<T: Clone + PartialEq>(now: &Option<T>, seen: &mut Option<T>, last: &mut Option<T>) {
    if now != seen {
        if seen.is_some() {
            last.clone_from(seen);
        }
        seen.clone_from(now);
    }
    if last.is_some() && last == now {
        *last = None;
    }
}

/// `message`, once `delay` has passed.
fn later(delay: Duration, message: Message) -> Task<Message> {
    Task::perform(tokio::time::sleep(delay), move |()| message)
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let args = crate::args();
        // Read once at start-up (main), before the window and the services.
        let config = Config::initial();
        for note in Config::take_load_notes() {
            tracing::warn!("{note}");
        }
        let mut onboarding = Onboarding::load();
        if args.reset_access {
            Onboarding::reset();
            onboarding = Onboarding::default();
        }
        // An update (not a first installation): its highlights, once.
        let whats_new =
            crate::whats_new::due(config.whats_new_seen.as_deref(), onboarding.completed);
        // First paint uses kdeglobals synchronously to avoid a colour flash.
        let (kde_dark, kde_accent) = crate::theme::kde::read_kdeglobals();
        let system = SystemAppearance {
            dark: kde_dark,
            accent: kde_accent,
            reduced_motion: false,
            source: if cfg!(windows) {
                "registre Windows"
            } else {
                "kdeglobals"
            },
        };
        let mut app = Self {
            // Restarted from the Devices step: back there.
            wizard: (!onboarding.completed).then_some(Wizard::new(
                if onboarding.resume_devices && !args.reset_access {
                    WizardStep::Devices
                } else {
                    WizardStep::Welcome
                },
                args.reset_access,
            )),
            onboarding,
            page: Page::Home,
            settings_view: SettingsView::Main,
            settings_section: SettingsSection::Appearance,
            window: None,
            services: None,
            bridge_status: BridgeStatus::Starting,
            devices: Vec::new(),
            scene: Scene::default(),
            using_demo: false,
            preview: None,
            backdrop: None,
            glass_backdrop: None,
            style_flip: false,
            glass_t: Spring::new(0.5, motion::DEFAULT_EFFECTS),
            selected_device: None,
            device_tab: DeviceTab::Lighting,
            selected_segment: None,
            net: NetForm::default(),
            displays: Vec::new(),
            controllers: Vec::new(),
            fans: Default::default(),
            fan_rename: None,
            screen_off: false,
            display_previews: std::collections::HashMap::new(),
            diagnostics: None,
            findings: None,
            smbus_reboot_pending: false,
            smbus_blocked: Vec::new(),
            game_running: false,
            smbus_manual: None,
            helper_busy: false,
            audio_status: CaptureStatus::Off,
            screen_status: CaptureStatus::Off,
            shader_status: CaptureStatus::Off,
            now_playing: None,
            now_playing_image: None,
            tray_available: false,
            canvas_cache: crate::ui::canvas::RigCache::default(),
            system,
            roles: Roles::generate(BREEZE_ACCENT, true, SchemeVariant::Expressive),
            iced_theme: std::cell::RefCell::default(),
            roles_from: Roles::generate(BREEZE_ACCENT, true, SchemeVariant::Expressive),
            roles_to: Roles::generate(BREEZE_ACCENT, true, SchemeVariant::Expressive),
            theme_t: Spring::new(1.0, motion::DEFAULT_EFFECTS),
            nav: std::array::from_fn(|i| {
                Spring::new(
                    if i == 0 { 1.0 } else { 0.0 },
                    motion::EXPRESSIVE_FAST_SPATIAL,
                )
            }),
            transition: None,
            transition_t: 1.0,
            view_seen: ViewKey::Main(Page::Home, SettingsView::Main),
            wizard_seen: None,
            window_decorated: true,
            window_transparent: false,
            window_maximized: false,
            window_fullscreen: false,
            modal: None,
            modal_t: Spring::new(0.0, motion::EXPRESSIVE_FAST_SPATIAL),
            snack_in: Spring::new(1.0, motion::EXPRESSIVE_DEFAULT_SPATIAL),
            snack_closing: false,
            picker_last: None,
            picker_seen: None,
            home_banners: Presence::default(),
            device_banners: Presence::default(),
            device_seen: Default::default(),
            tour_frozen: false,
            tour_theme: None,
            cards: std::array::from_fn(|_| Spring::new(0.0, motion::EXPRESSIVE_FAST_SPATIAL)),
            last_tick: None,
            picker: None,
            hex_input: String::new(),
            snackbar: None,
            snack_action: None,
            ai: AiState {
                installed: crate::ai::installed(),
                ..AiState::default()
            },
            whats_new,
            snack_seq: 0,
            confirm_reset: false,
            zone_edits: Default::default(),
            part_picker: None,
            part_picker_last: None,
            led_editor: None,
            led_tool: Default::default(),
            led_brush: Rgb::new(255, 64, 32),
            led_picker: false,
            led_picker_shown: false,
            part_picker_seen: None,
            own_editor: None,
            own_picker: None,
            own_picker_last: None,
            own_picker_seen: None,
            license: None,
            restart_required: false,
            white_item: None,
            config_dirty: false,
            quitting: false,
            window_focused: false,
            reopen_pending: false,
            restore_attempted: Default::default(),
            notified: Default::default(),
            update: Default::default(),
            config,
        };
        crate::theme::motion::set_time_scale(app.config.appearance.animation_speed);
        #[cfg(target_os = "linux")]
        crate::screen_watch::set_idle_minutes(app.config.behavior.screen_idle_minutes);
        crate::theme::glass::set(app.config.appearance.style == UiStyle::Glass);
        let transparency = app.config.appearance.glass_transparency.clamp(0.0, 1.0);
        app.glass_t.snap(transparency);
        crate::theme::glass::set_transparency(transparency);
        let roles = app.target_roles();
        app.roles = roles;
        app.roles_from = roles;
        app.roles_to = roles;
        app.refresh_glass_backdrop();
        if let Some(i) = EffectKind::ALL.iter().position(|e| *e == app.config.effect) {
            app.cards[i].snap(1.0);
        }
        app.rebuild_scene();

        if args.screenshot_tour.is_some() {
            app.wizard = Some(Wizard::new(WizardStep::Welcome, false));
            // Three controllers on the Manettes page, read from a tree made
            // like the drivers make theirs.
            #[cfg(target_os = "linux")]
            {
                let root = paths::temporary("tour-controllers");
                if crate::controllers::sysfs::demo_tree(&root).is_ok() {
                    crate::controllers::use_demo_root(root);
                }
            }
        }
        // Nothing to animate from at start-up.
        app.view_seen = app.view_key();
        app.wizard_seen = app.wizard.clone();
        app.sync_banners();
        app.home_banners.settle();
        app.device_banners.settle();
        let past = long_ago();
        for t in app.device_seen.values_mut() {
            *t = past;
        }
        let minimized = (args.minimized || app.config.behavior.start_minimized)
            && app.wizard.is_none()
            && args.screenshot_tour.is_none();
        let mut tasks = vec![app.diagnostics_task()];
        if let Some(decision) = crate::gpu_guard::decide() {
            use crate::gpu_guard::Decision;
            tracing::warn!("the previous start died creating its window: software, {decision:?}");
            let notice = match decision {
                Decision::ThisTime => {
                    "Le rendu GPU a échoué au dernier lancement : rendu logiciel pour cette fois."
                }
                Decision::FromNowOn => {
                    app.config.renderer = RendererPref::Software;
                    let _ = app.config.save();
                    "Le rendu GPU a échoué deux fois de suite : rendu logiciel activé (Réglages → \
                     Performances)."
                }
            };
            tasks.push(app.snackbar(notice));
        }
        if args.screenshot_tour.is_none() {
            tasks.push(Task::perform(
                async {
                    let _ = tokio::task::spawn_blocking(crate::integration::ensure).await;
                },
                |()| Message::Noop,
            ));
        }
        // The AppImage may have been moved or updated (new file name): keep
        // the login entry pointing at the binary that is running now.
        if app.config.behavior.autostart
            && paths::package_kind() != paths::PackageKind::Flatpak
            && args.screenshot_tour.is_none()
        {
            tasks.push(Task::perform(
                crate::autostart::set_enabled(true),
                Message::AutostartDone,
            ));
        }
        if args.screenshot_tour.is_none() {
            tasks.push(later(UPDATE_CHECK_DELAY, Message::AutoCheckUpdates));
        }
        tasks.push(if minimized {
            later(START_TRIM_DELAY, Message::TrimMemoryQuietly)
        } else {
            app.open_window()
        });
        (app, Task::batch(tasks))
    }

    pub fn title(&self, _window: window::Id) -> String {
        "TuxRGB".into()
    }

    /// (Asked for at every frame: kept until the colours change, iced works
    /// a whole palette out of them.)
    pub fn theme(&self, _window: window::Id) -> iced::Theme {
        let mut last = self.iced_theme.borrow_mut();
        match &*last {
            Some((roles, theme)) if *roles == self.roles => theme.clone(),
            _ => {
                let theme = self.roles.iced_theme();
                *last = Some((self.roles, theme.clone()));
                theme
            }
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run(crate::services::run).map(Message::Service),
            window::close_requests().map(Message::WindowCloseRequested),
            window::close_events().map(Message::WindowClosed),
        ];
        if self.window.is_some() {
            subs.push(window::events().filter_map(|(_, e)| match e {
                window::Event::Focused => Some(Message::WindowFocus(true)),
                window::Event::Unfocused => Some(Message::WindowFocus(false)),
                window::Event::Resized(_) => Some(Message::WindowResized),
                _ => None,
            }));
            // Redraws are only noted, never turned into a message (that
            // would redraw again): the preview slows down while the window
            // is not drawn (minimised, on another desktop).
            subs.push(iced::event::listen_raw(|event, _status, _window| {
                if let iced::Event::Window(window::Event::RedrawRequested(_)) = event {
                    crate::services::note_redraw();
                }
                None::<Message>
            }));
        }
        if self.window.is_some() && self.is_animating() {
            subs.push(window::frames().map(Message::Tick));
        }
        if self.config_dirty {
            // Debounced: written about a second after the last change.
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::SaveConfig));
        }
        if self.window.is_none() {
            // Hours in the tray: what the background work freed goes back
            // to the system now and then (4.6.2).
            subs.push(iced::time::every(TRAY_TRIM_PERIOD).map(|_| Message::TrimMemoryQuietly));
        }
        Subscription::batch(subs)
    }

    pub fn view(&self, _window: window::Id) -> iced::Element<'_, Message> {
        ui::view(self)
    }

    // ------------------------------------------------------------------
    // Helpers
    // ------------------------------------------------------------------

    pub fn is_animating(&self) -> bool {
        self.devices_appearing() && self.window.is_some()
            || self.theme_t.is_moving()
            || self.glass_t.is_moving()
            || self.transition.is_some()
            || self.modal_t.is_moving()
            || self.modal.is_some() && self.modal_t.value() < 0.001
            || self.snack_in.is_moving()
            || self.nav.iter().any(Spring::is_moving)
            || self.cards.iter().any(Spring::is_moving)
    }

    fn mark_dirty(&mut self) {
        self.config_dirty = true;
    }

    /// `&str` messages are French source strings (translated); `String`
    /// messages are built with `trf!`.
    fn snackbar<'a>(&mut self, text: impl crate::i18n::Txt<'a>) -> Task<Message> {
        self.snack_action = None;
        self.show_snackbar(text)
    }

    /// A snackbar with a button (« Annuler »).
    fn snackbar_with<'a>(
        &mut self,
        text: impl crate::i18n::Txt<'a>,
        action: &'static str,
        message: Message,
    ) -> Task<Message> {
        self.snack_action = Some((action, message));
        self.show_snackbar(text)
    }

    fn show_snackbar<'a>(&mut self, text: impl crate::i18n::Txt<'a>) -> Task<Message> {
        self.snack_seq += 1;
        let id = self.snack_seq;
        self.snackbar = Some((id, text.tr().into_owned()));
        self.snack_closing = false;
        self.snack_in.set_spec(motion::EXPRESSIVE_DEFAULT_SPATIAL);
        if self.reduced_motion() {
            self.snack_in.snap(1.0);
        } else {
            self.snack_in.restart(0.0, 1.0);
        }
        later(Duration::from_secs(5), Message::DismissSnackbar(id))
    }

    fn tray_state(&self) -> TrayState {
        let ai = self.active_ai();
        TrayState {
            effect: self.config.effect,
            label: ai.map_or_else(
                || crate::i18n::t(self.config.effect.name()).to_owned(),
                |a| a.name.clone(),
            ),
            ai: ai.is_some(),
            brightness: self.config.brightness,
            output_enabled: self.config.output_enabled,
            status: self.status_text(),
            lang: tuxrgb_core::i18n::language(),
        }
    }

    fn push_tray(&self) {
        if let Some(s) = &self.services {
            s.send(ServiceCommand::Tray(self.tray_state()));
        }
    }

    /// Frames per second asked of the engine: at most 30 while a game runs
    /// (game mode, 4.0.1), the bridge sends no more then; half the work for
    /// the effects at 60 frames a second.
    fn engine_fps(&self) -> u32 {
        if self.game_running {
            self.config.fps.min(GAME_FPS)
        } else {
            self.config.fps
        }
    }

    /// A game started or ended (or game mode was turned off).
    fn set_game_running(&mut self, on: bool) {
        if self.game_running == on {
            return;
        }
        self.game_running = on;
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetFps(self.engine_fps()));
        }
    }

    /// The LEDs are lit: the switch is on, and the screens are not off (when
    /// the LEDs follow them).
    pub fn effective_output(&self) -> bool {
        self.config.output_enabled
            && !(self.screen_off && self.config.behavior.leds_off_with_screen)
    }

    /// Lights the LEDs, or fades them out, as [`Self::effective_output`]
    /// says (and stops the inputs nothing uses then).
    fn push_output(&self) {
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetOutputEnabled {
                on: self.effective_output(),
                fade: true,
            });
            s.send(ServiceCommand::Displays(crate::displays::Command::Dark(
                self.displays_dark(),
            )));
            s.send(ServiceCommand::Controllers(
                crate::controllers::Command::Dark(self.controllers_dark()),
            ));
        }
        self.push_capture();
    }

    /// The live LED preview (30 Hz, re-renders the page each time) only runs
    /// while a page that shows it is on screen.
    fn push_preview(&self) {
        if let Some(s) = &self.services {
            let wanted = self.window.is_some()
                && !matches!(
                    self.page,
                    Page::Settings | Page::Displays | Page::Fans | Page::Controllers
                );
            s.send(ServiceCommand::SetPreview(wanted));
            // The displays page: previews and live values.
            s.send(ServiceCommand::Displays(
                crate::displays::Command::Previews(
                    self.window.is_some() && self.page == Page::Displays,
                ),
            ));
            s.send(ServiceCommand::Fans(crate::fans::Command::Page(
                self.window.is_some() && self.page == Page::Fans,
            )));
        }
    }

    /// Demo devices only feed the preview: with no window open the engine
    /// has nothing to render for and sleeps.
    fn push_suspended(&self) {
        if let Some(s) = &self.services {
            s.engine(EngineCommand::SetSuspended(
                self.window.is_none() && self.using_demo,
            ));
        }
    }

    fn bridge_config(&self) -> BridgeConfig {
        let p = paths::paths();
        BridgeConfig {
            mode: self.config.server.to_mode(),
            openrgb_config_dir: p.openrgb_config_dir.clone(),
            log_path: p.openrgb_log.clone(),
            client_name: "TuxRGB".into(),
            disabled: self.config.disabled_devices.clone(),
            hardware_modes: self.config.hardware_modes.clone(),
            network: self.config.network.clone(),
            smbus: self.config.smbus(),
            calibration: self.config.led_color.clone(),
            device_brightness: self.config.device_brightness.clone(),
            game_mode: self.config.game_mode,
            game_running: false,
        }
    }

    // ------------------------------------------------------------------
    // Update
    // ------------------------------------------------------------------

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if !makes_sense(&message) {
            return Task::none();
        }
        // Frames, preview images and pointer drags (sliders, canvas, text
        // typed) change nothing the banners depend on: those messages come
        // dozens of times a second and go straight to the screen.
        let light = matches!(
            message,
            Message::Tick(_)
                | Message::Service(
                    ServiceEvent::Preview(_)
                        | ServiceEvent::Displays(_)
                        | ServiceEvent::Fans(_)
                        | ServiceEvent::Controllers(_)
                )
                | Message::CanvasMove(..)
                | Message::SetBrightness(_)
                | Message::SetSaturation(_)
                | Message::LedGamma(_)
                | Message::WhiteChannel(..)
                | Message::SetParam(..)
                | Message::SetOwnParam(..)
                | Message::DisplayInterval(..)
                | Message::DisplayCycle(..)
                | Message::DisplayBrightness(..)
                | Message::DisplayText(..)
                | Message::DisplayImagePath(..)
                | Message::ControllerButton(..)
                | Message::FanPoint(..)
                | Message::FanFixed(..)
                | Message::FanRenameInput(_)
                | Message::PickerChanged(_)
                | Message::LedPaint(_)
                | Message::HexInput(_)
                | Message::ResizeSelected(_)
                | Message::SetRotation(_)
                | Message::ZoneSizeInput(..)
                | Message::NetHost(_)
                | Message::NetLeds(_)
        );
        let task = self.handle(message);
        self.after_update(light);
        task
    }

    /// After every message: start the animations of whatever changed (view,
    /// dialog, picker, banners) so nothing on screen switches abruptly.
    fn after_update(&mut self, light: bool) {
        // Views: page, settings sub-view, wizard steps, wizard ↔ app.
        let key = self.view_key();
        if key != self.view_seen {
            let from = match self.view_seen {
                ViewKey::Main(p, v) => Some(ViewSnap::Main(p, v)),
                ViewKey::Wizard(_) => self
                    .wizard_seen
                    .clone()
                    .map(|w| ViewSnap::Wizard(Box::new(w))),
            };
            let whole =
                matches!(key, ViewKey::Wizard(_)) || matches!(self.view_seen, ViewKey::Wizard(_));
            self.transition = match from {
                Some(from) if self.window.is_some() && !self.reduced_motion() => {
                    Some(ViewTransition { from, whole })
                }
                _ => None,
            };
            // Like the rail's indicator: one frame along on its first frame.
            self.transition_t = if self.transition.is_some() {
                crate::theme::motion::frame_step(None, Instant::now())
            } else {
                1.0
            };
            self.view_seen = key;
        }
        if self.wizard.is_some() || self.wizard_seen.is_some() {
            self.wizard_seen = self.wizard.clone();
        }

        // Dialogs (also reopened while still fading out).
        let modal = if self.confirm_reset {
            Some(Modal::ResetAccess)
        } else {
            self.license.map(Modal::License)
        };
        match modal {
            Some(m) => {
                if self.modal_t.target() != 1.0 {
                    self.modal_t.set_spec(self.spatial());
                    if self.reduced_motion() {
                        self.modal_t.snap(1.0);
                    } else {
                        self.modal_t.set_target(1.0);
                    }
                }
                self.modal = Some(m);
            }
            None if self.modal.is_some() && self.modal_t.target() != 0.0 => {
                self.modal_t.set_spec(motion::DEFAULT_EFFECTS);
                if self.reduced_motion() {
                    self.modal_t.snap(0.0);
                } else {
                    self.modal_t.set_target(0.0);
                }
            }
            None => {}
        }

        // Inline colour pickers: the previous one stays while it collapses.
        keep_last(&self.picker, &mut self.picker_seen, &mut self.picker_last);
        keep_last(
            &self.part_picker,
            &mut self.part_picker_seen,
            &mut self.part_picker_last,
        );
        keep_last(
            &self.own_picker,
            &mut self.own_picker_seen,
            &mut self.own_picker_last,
        );

        if !light {
            self.sync_banners();
        }
        ui::backdrop::set_sheet(ui::backdrop::Sheet::of(&self.roles));
        self.refresh_glass_backdrop();
    }

    /// What currently fills the window.
    pub fn view_key(&self) -> ViewKey {
        match &self.wizard {
            Some(w) => ViewKey::Wizard(w.step),
            None => ViewKey::Main(self.page, self.settings_view),
        }
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(page) => self.on_navigate(page),
            Message::ShowSettings(view) => {
                self.settings_view = view;
                self.license = None;
                Task::none()
            }
            Message::OpenSettings(section) => self.on_open_settings(section),
            Message::WindowOpened(id) => self.on_window_opened(id),
            Message::GpuOk(id) => {
                // (Another window opened meanwhile: its own turn comes.)
                if self.window.is_none_or(|w| w == id) {
                    crate::gpu_guard::window_fine();
                }
                Task::none()
            }
            Message::Maximize(id) => {
                if self.window == Some(id) {
                    window::maximize(id, true)
                } else {
                    Task::none()
                }
            }
            Message::Noop => Task::none(),
            Message::WindowDrag => self.window.map_or_else(Task::none, window::drag),
            Message::WindowDragResize(direction) => self
                .window
                .map_or_else(Task::none, |id| window::drag_resize(id, direction)),
            Message::WindowMinimize => self
                .window
                .map_or_else(Task::none, |id| window::minimize(id, true)),
            Message::WindowToggleMaximize => {
                self.window_maximized = !self.window_maximized;
                self.window.map_or_else(Task::none, window::toggle_maximize)
            }
            Message::WindowResized => self.window.map_or_else(Task::none, |id| {
                Task::batch([
                    window::is_maximized(id).map(Message::WindowMaximized),
                    window::mode(id)
                        .map(|mode| Message::WindowFullscreen(mode == window::Mode::Fullscreen)),
                ])
            }),
            Message::WindowMaximized(on) => {
                self.window_maximized = on;
                Task::none()
            }
            Message::WindowFullscreen(on) => {
                self.window_fullscreen = on;
                Task::none()
            }
            Message::SetOwnTitlebar(on) => self.on_set_own_titlebar(on),
            Message::SetRoundedCorners(on) => self.on_set_rounded_corners(on),
            Message::TourStep(i) => self.on_tour_step(i),
            Message::TourShoot(i) => self.on_tour_shoot(i),
            Message::TourShootNow(i) => {
                self.tour_frozen = true;
                later(Duration::from_millis(250), Message::TourShootFrozen(i))
            }
            Message::TourShootFrozen(i) => match self.window {
                Some(id) => window::screenshot(id).map(move |s| Message::TourSaved(i, s)),
                None => iced::exit(),
            },
            Message::TourSaved(i, shot) => self.on_tour_saved(i, shot),
            Message::WindowCloseButton => match self.window {
                Some(id) => self.update(Message::WindowCloseRequested(id)),
                None => Task::none(),
            },
            Message::WindowCloseRequested(id) => self.on_window_close_requested(id),
            Message::WindowFocus(focused) => {
                self.window_focused = focused;
                crate::services::set_window_focused(focused);
                Task::none()
            }
            Message::WindowClosed(id) => self.on_window_closed(id),
            Message::TrimMemory => self.on_trim_memory(),
            Message::TrimMemoryQuietly => self.on_trim_memory_quietly(),
            Message::ForceExit => iced::exit(),
            Message::Quit => self.begin_quit(),
            Message::Tick(_) if self.tour_frozen => Task::none(),
            Message::Tick(now) => self.on_tick(now),
            Message::Service(event) => self.on_service(event),

            // ---------------- Effects ----------------
            Message::SelectEffect(kind) => {
                self.select_effect(kind);
                Task::none()
            }
            Message::SetParam(kind, key, value) => self.on_set_param(kind, key, value),
            Message::ResetParams(kind) => self.on_reset_params(kind),
            Message::OpenPicker(kind, key) => self.on_open_picker(kind, key),
            Message::ClosePicker => {
                self.picker = None;
                self.part_picker = None;
                self.own_picker = None;
                self.led_picker = false;
                Task::none()
            }
            Message::PickerChanged(color) if self.led_picker => {
                self.led_brush = color;
                self.hex_input = color.to_hex();
                // The brush is for painting.
                self.led_tool = crate::ui::led_editor::LedTool::Paint;
                Task::none()
            }
            Message::HexInput(s) if self.led_picker => {
                if let Some(color) = Rgb::from_hex(&s) {
                    self.led_brush = color;
                    self.led_tool = crate::ui::led_editor::LedTool::Paint;
                }
                self.hex_input = s;
                Task::none()
            }
            Message::PickerChanged(color) => self.on_picker_changed(color),
            Message::HexInput(s) => self.on_hex_input(s),
            Message::SetBrightness(b) => self.on_set_brightness(b),
            Message::SetSaturation(v) => self.on_set_saturation(v),
            Message::SetOutput(on) => {
                self.config.output_enabled = on;
                self.push_output();
                self.push_tray();
                self.mark_dirty();
                Task::none()
            }

            // ---------------- Devices ----------------
            Message::CanvasSelect(t) => self.on_canvas_select(t),
            Message::CanvasMove(t, placement) => {
                self.scene.set_target_placement(t, placement);
                self.canvas_cache.clear();
                Task::none()
            }
            Message::CanvasDragEnd => self.on_canvas_drag_end(),
            Message::ResizeSelected(scale) => self.on_resize_selected(scale),
            Message::SetRotation(degrees) => {
                // Any angle; the right angles are magnetic (a few degrees)
                // so the usual orientations are easy to hit with the slider.
                let snapped = tuxrgb_core::layout::snap_angle(degrees);
                self.place_selected(|current| current.with_rotation(snapped));
                Task::none()
            }
            Message::SetSeparateChannels(key, on) => self.on_set_separate_channels(key, on),
            Message::MirrorSelected => {
                self.place_selected(|current| Placement {
                    mirror: !current.mirror,
                    ..current
                });
                Task::none()
            }
            Message::ToggleHidden(key) => self.on_toggle_hidden(key),
            Message::NetBrand(b) => {
                self.net.brand = b;
                self.net.status = None;
                Task::none()
            }
            Message::NetHost(h) => {
                self.net.host = h;
                self.net.status = None;
                Task::none()
            }
            Message::NetLeds(n) => {
                self.net.leds = n.chars().filter(char::is_ascii_digit).take(5).collect();
                Task::none()
            }
            Message::NetAddManual => self.on_net_add_manual(),
            Message::NetProbed(result) => self.on_net_probed(result),
            Message::NetAdd(light) => self.on_net_add(light),
            Message::NetPaired(result) => self.on_net_paired(result),
            Message::NetRemove(brand, host) => {
                if self.config.network.remove(brand, &host) {
                    self.push_network();
                }
                Task::none()
            }
            Message::NetHueEntertainment(on) => self.on_net_hue_entertainment(on),
            Message::NetSearch => self.on_net_search(),
            Message::NetFound(found) => self.on_net_found(found),
            Message::SetSmbusLighting(on) => self.on_set_smbus_lighting(on),
            Message::SetGameMode(on) => {
                self.config.game_mode = on;
                self.mark_dirty();
                if !on {
                    self.set_game_running(false);
                }
                if let Some(s) = &self.services {
                    s.bridge(BridgeCommand::SetGameMode(on));
                }
                Task::none()
            }
            Message::SetDeviceTab(tab) => {
                self.device_tab = tab;
                Task::none()
            }
            Message::AiEnable | Message::AiDisable => {
                if self.ai.busy {
                    return Task::none();
                }
                self.ai.busy = true;
                self.ai.error = None;
                let on = matches!(message, Message::AiEnable);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            if on {
                                crate::ai::install().map(|_| true)
                            } else {
                                crate::ai::uninstall().map(|()| false)
                            }
                            .map_err(|e| format!("{e:#}"))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::AiInstalled,
                )
            }
            Message::AiInstalled(result) => self.on_ai_installed(result),
            Message::AiCreate(open) => {
                self.ai.creating = open;
                self.ai.error = None;
                self.picker = None;
                Task::none()
            }
            Message::AiPrompt(text) => {
                // A description, not an essay.
                self.ai.prompt = text.chars().take(200).collect();
                Task::none()
            }
            Message::AiSurprise => self.on_ai_surprise(),
            Message::WhatsNewDone(try_it) => self.on_whats_new_done(try_it),
            Message::AiTry(prompt) => {
                self.ai.prompt = prompt;
                self.update(Message::AiGenerate)
            }
            Message::AiGenerate => {
                let prompt = self.ai.prompt.trim().to_owned();
                if prompt.is_empty() || self.ai.busy {
                    return Task::none();
                }
                self.ai_generate(prompt, None, 0)
            }
            Message::AiRegenerate(id) => self.on_ai_regenerate(id),
            Message::AiGenerated {
                prompt,
                replace,
                result,
            } => self.on_ai_generated(prompt, replace, result),
            Message::AiSelect(id) => {
                self.ai.creating = false;
                self.select_ai(id);
                Task::none()
            }
            Message::AiRename(id, name) => {
                if let Some(ai) = self.config.ai_effects.iter_mut().find(|a| a.id == id) {
                    ai.name = name.chars().take(40).collect();
                    self.mark_dirty();
                    self.push_tray();
                }
                Task::none()
            }
            Message::AiDelete(id) => self.on_ai_delete(id),
            Message::AiUndoDelete => self.on_ai_undo_delete(),
            Message::SetOwnAi(device, zone, part, id) => self.on_set_own_ai(device, zone, part, id),
            Message::SetDeviceBrightness(key, b) => self.on_set_device_brightness(key, b),
            Message::SetSmbusMotherboard(on) => self.on_set_smbus_motherboard(on),
            Message::SetHardwareMode(key, mode) => self.on_set_hardware_mode(key, mode),
            Message::ToggleDevice(key, enabled) => self.on_toggle_device(key, enabled),
            Message::Identify(id) => {
                if let Some(s) = &self.services {
                    s.engine(EngineCommand::Identify(id));
                }
                Task::none()
            }
            Message::SetPartLighting(device, zone, part, value) => {
                self.on_set_part_lighting(device, zone, part, value)
            }
            Message::SetZoneParts(device, zone, parts) => {
                self.on_set_zone_parts(device, zone, parts)
            }
            Message::SetPartSize(device, zone, part, leds) => {
                self.on_set_part_size(device, zone, part, leds)
            }
            Message::SetDeviceLighting(device, value) => self.on_set_device_lighting(device, value),
            Message::IdentifyPart(device, zone, part) => self.on_identify_part(device, zone, part),
            Message::IdentifyZone(device, zone) => self.on_identify_zone(device, zone),
            Message::SetOwnEffect(device, zone, part, kind) => {
                self.on_set_own_effect(device, zone, part, kind)
            }
            Message::SetOwnParam(device, zone, part, key, value) => {
                self.on_set_own_param(device, zone, part, key, value)
            }
            Message::DisplayEnabled(key, on) => {
                self.edit_display(&key, |s| s.enabled = on);
                Task::none()
            }
            Message::DisplayContent(key, content) => {
                self.edit_display(&key, |s| s.content = content);
                Task::none()
            }
            Message::DisplayMetric(key, metric) => self.on_display_metric(key, metric),
            Message::DisplayText(key, text) => {
                let text: String = text.chars().take(80).collect();
                self.edit_display(&key, |s| s.text = text);
                Task::none()
            }
            Message::DisplayImagePath(key, path) => {
                let path = path.trim().to_owned();
                self.edit_display(&key, |s| {
                    s.image = (!path.is_empty()).then(|| std::path::PathBuf::from(path));
                });
                Task::none()
            }
            Message::DisplayPickImage(key) => {
                Task::perform(crate::desktop::pick_image(), move |p| {
                    Message::DisplayImagePicked(key, p)
                })
            }
            Message::DisplayImagePicked(key, path) => self.on_display_image_picked(key, path),
            Message::DisplayInterval(key, seconds) => {
                let ms = (seconds.clamp(0.25, 10.0) * 1000.0).round() as u32;
                self.edit_display(&key, |s| s.interval_ms = ms);
                Task::none()
            }
            Message::DisplayCycle(key, seconds) => {
                let secs = seconds.round().clamp(2.0, 30.0) as u32;
                self.edit_display(&key, |s| s.cycle_s = secs);
                Task::none()
            }
            Message::DisplayBrightness(key, b) => {
                let b = (b.clamp(0.0, 1.0) * 100.0).round() as u8;
                self.edit_display(&key, |s| s.brightness = b);
                Task::none()
            }
            Message::DisplayRotation(key, r) => {
                self.edit_display(&key, |s| s.rotation = r % 360);
                Task::none()
            }
            Message::DisplayAlarm(key, on) => {
                self.edit_display(&key, |s| s.alarm = on);
                Task::none()
            }
            Message::DisplaysFollowLighting(on) => {
                self.config.displays.follow_lighting = on;
                self.config_dirty = true;
                self.push_displays();
                self.push_capture();
                Task::none()
            }
            Message::DisplaysFahrenheit(on) => {
                self.config.displays.fahrenheit = on;
                self.push_displays();
                self.mark_dirty();
                Task::none()
            }
            Message::DisplaysRescan => {
                if let Some(s) = &self.services {
                    s.send(ServiceCommand::Displays(crate::displays::Command::Rescan));
                }
                Task::none()
            }
            Message::ControllerButton(key, v) => {
                let percent = (v.clamp(0.0, 1.0) * 100.0).round() as u8;
                self.config.controllers.pads.entry(key).or_default().button = Some(percent);
                self.push_controllers();
                self.mark_dirty();
                Task::none()
            }
            Message::ControllerPlayer(key, n) => self.on_controller_player(key, n),
            Message::ControllerDrive(key, on) => {
                self.config.controllers.pads.entry(key).or_default().drive = on;
                self.push_controllers();
                self.mark_dirty();
                Task::none()
            }
            Message::ControllersFollowLighting(on) => {
                self.config.controllers.follow_lighting = on;
                self.push_controllers();
                self.mark_dirty();
                Task::none()
            }
            Message::ShowDevice(key) => {
                let open = self.update(Message::Navigate(Page::Devices));
                if let Some(i) = self.scene.devices.iter().position(|d| d.info.key == key) {
                    let _ = self.update(Message::CanvasSelect(Some(Target::device(i))));
                }
                open
            }
            Message::ControllersRescan => {
                if let Some(s) = &self.services {
                    s.send(ServiceCommand::Controllers(
                        crate::controllers::Command::Rescan,
                    ));
                }
                Task::none()
            }
            Message::FanMode(id, mode) => {
                self.edit_fan(&id, |p| p.mode = mode);
                Task::none()
            }
            Message::FanFixed(id, pct) => {
                self.edit_fan(&id, |p| p.fixed = pct.min(100));
                Task::none()
            }
            Message::FanSource(id, source) => {
                if crate::fans::curve::valid_id(&source) {
                    self.edit_fan(&id, |p| p.source = source);
                }
                Task::none()
            }
            Message::FanPreset(id, preset) => {
                self.edit_fan(&id, |p| p.points = crate::fans::curve::preset(preset));
                Task::none()
            }
            Message::FanPoint(id, i, a2) => self.on_fan_point(id, i, a2),
            Message::FanRename(Some(id)) => self.on_fan_rename(id),
            Message::FanRename(None) => {
                if let Some((id, name)) = self.fan_rename.take() {
                    let name = name.trim().chars().take(40).collect::<String>();
                    self.edit_fan(&id, |p| p.name = (!name.is_empty()).then_some(name));
                }
                Task::none()
            }
            Message::FanRenameInput(text) => {
                if let Some((_, name)) = &mut self.fan_rename {
                    *name = text;
                }
                Task::none()
            }
            Message::FanIdentify(id) => {
                if let Some(s) = &self.services {
                    s.send(ServiceCommand::Fans(crate::fans::Command::Identify(id)));
                }
                Task::none()
            }
            Message::FansRescan => {
                if let Some(s) = &self.services {
                    s.send(ServiceCommand::Fans(crate::fans::Command::Rescan));
                }
                Task::none()
            }
            Message::FansEnable => self.on_fans_enable(),
            Message::FansEnableDone(result) => self.on_fans_enable_done(result),
            Message::FollowGlobalEverywhere => self.on_follow_global_everywhere(),
            Message::OpenOwnEditor(device, zone, part) => {
                self.on_open_own_editor(device, zone, part)
            }
            Message::OpenOwnPicker(device, zone, part, key) => {
                self.on_open_own_picker(device, zone, part, key)
            }
            Message::OwnPickerHidden => {
                self.own_picker_last = None;
                Task::none()
            }
            Message::OpenPartPicker(device, zone, part) => {
                self.on_open_part_picker(device, zone, part)
            }
            Message::PartPickerHidden => {
                self.part_picker_last = None;
                Task::none()
            }
            Message::OpenLedEditor(key) => {
                self.led_picker = false;
                self.led_picker_shown = false;
                self.led_editor = key;
                Task::none()
            }
            Message::SetLedTool(tool) => {
                self.led_tool = tool;
                Task::none()
            }
            Message::LedPaint(leds) => self.on_led_paint(leds),
            Message::LedPaintEnd => {
                self.mark_dirty();
                Task::none()
            }
            Message::SetLedPaintEnabled(on) => self.on_set_led_paint_enabled(on),
            Message::ClearLedPaint => self.on_clear_led_paint(),
            Message::ToggleLedPicker => self.on_toggle_led_picker(),
            Message::LedPickerHidden => {
                if !self.led_picker {
                    self.led_picker_shown = false;
                }
                Task::none()
            }
            Message::SetKeyLabels(labels) => {
                self.config.key_labels = labels;
                self.mark_dirty();
                Task::none()
            }
            Message::ResetLayout => {
                self.config.layout.clear();
                self.rebuild_scene();
                self.mark_dirty();
                self.snackbar("Disposition par défaut restaurée")
            }
            Message::ZoneSizeInput(key, zone, value) => {
                let digits: String = value.chars().filter(char::is_ascii_digit).take(4).collect();
                self.zone_edits.insert((key, zone), digits);
                Task::none()
            }
            Message::ZoneSizeStep(key, zone, delta) => self.on_zone_size_step(key, zone, delta),
            Message::ApplyZoneSize(key, zone) => self.on_apply_zone_size(key, zone),
            Message::AutoConfigureZones => self.on_auto_configure_zones(),
            Message::ShowUnsizedZone => self.on_show_unsized_zone(),
            Message::Rescan => {
                if let Some(s) = &self.services {
                    s.bridge(BridgeCommand::Rescan);
                }
                self.snackbar("Nouvelle détection du matériel lancée")
            }
            Message::RestartEngine => {
                if let Some(s) = &self.services {
                    s.bridge(BridgeCommand::Restart);
                }
                self.snackbar("Redémarrage du moteur OpenRGB…")
            }
            Message::SetDemoDevices(on) => {
                self.config.show_demo_devices = on;
                self.rebuild_scene();
                self.mark_dirty();
                Task::none()
            }

            // ---------------- Settings ----------------
            Message::SetThemeMode(m) => {
                self.config.appearance.theme = m;
                self.retheme();
                self.mark_dirty();
                Task::none()
            }
            Message::SetAccentSource(a) => {
                self.config.appearance.accent = a;
                self.retheme();
                self.mark_dirty();
                Task::none()
            }
            Message::SetCustomAccent(c) => {
                self.config.appearance.custom_accent = c;
                self.config.appearance.accent = AccentSource::Custom;
                self.retheme();
                self.mark_dirty();
                Task::none()
            }
            Message::SetVariant(v) => {
                self.config.appearance.variant = v;
                self.retheme();
                self.mark_dirty();
                Task::none()
            }
            Message::SetMotion(m) => {
                self.config.appearance.motion = m;
                self.mark_dirty();
                Task::none()
            }
            Message::SetAnimationSpeed(v) => {
                crate::theme::motion::set_time_scale(v);
                self.config.appearance.animation_speed = crate::theme::motion::time_scale();
                self.mark_dirty();
                Task::none()
            }
            Message::LedColorEnabled(on) => {
                self.config.led_color.enabled = on;
                self.push_led_color();
                Task::none()
            }
            Message::LedGamma(g) => {
                if (g - self.config.led_color.gamma).abs() < 1e-3 {
                    return Task::none();
                }
                self.config.led_color.gamma = g;
                self.push_led_color();
                Task::none()
            }
            Message::WhiteChannel(ch, v) => self.on_white_channel(ch, v),
            Message::WhiteReset => self.on_white_reset(),
            Message::WhiteLinkRam(on) => self.on_white_link_ram(on),
            Message::LedColorReset => {
                self.config.led_color = tuxrgb_core::led_color::LedCalibration::default();
                self.push_led_color();
                Task::none()
            }
            Message::WhiteSelect(item) => {
                self.select_white(item);
                Task::none()
            }
            Message::SetTransitions(on) => {
                self.config.smooth_transitions = on;
                if let Some(s) = &self.services {
                    s.engine(EngineCommand::SetTransitions(if on { 1.0 } else { 0.0 }));
                }
                self.mark_dirty();
                Task::none()
            }
            Message::SetUiStyle(style) => self.on_set_ui_style(style),
            Message::SetGlassTransparency(t) => self.on_set_glass_transparency(t),
            Message::SetLanguage(lang) => {
                self.config.language = lang;
                tuxrgb_core::i18n::set_language(lang.resolve());
                self.push_tray();
                self.canvas_cache.clear();
                self.mark_dirty();
                Task::none()
            }
            Message::SetFps(fps) => {
                self.config.fps = fps;
                if let Some(s) = &self.services {
                    s.engine(EngineCommand::SetFps(self.engine_fps()));
                }
                self.mark_dirty();
                Task::none()
            }
            Message::SetRenderer(r) => {
                if r != self.config.renderer {
                    self.config.renderer = r;
                    self.restart_required = true;
                    self.mark_dirty();
                    return self.snackbar("Le moteur de rendu changera au prochain démarrage");
                }
                Task::none()
            }
            Message::SetAutostart(on) => {
                self.config.behavior.autostart = on;
                self.mark_dirty();
                Task::perform(crate::autostart::set_enabled(on), Message::AutostartDone)
            }
            Message::AutostartDone(r) => match r {
                Ok(()) => Task::none(),
                Err(e) => {
                    self.config.behavior.autostart = false;
                    self.snackbar(trf!("Démarrage automatique : {}", e))
                }
            },
            Message::SetStartMinimized(on) => {
                self.config.behavior.start_minimized = on;
                self.mark_dirty();
                Task::none()
            }
            Message::SetCloseToTray(on) => {
                self.config.behavior.close_to_tray = on;
                self.mark_dirty();
                Task::none()
            }
            Message::SetTurnOffOnExit(on) => {
                self.config.behavior.turn_off_on_exit = on;
                self.mark_dirty();
                Task::none()
            }
            Message::SetLedsOffWithScreen(on) => {
                self.config.behavior.leds_off_with_screen = on;
                self.push_output();
                self.mark_dirty();
                Task::none()
            }
            #[cfg(target_os = "linux")]
            Message::SetScreenIdleMinutes(v) => {
                let minutes = crate::screen_watch::idle_minutes(v.round() as u32);
                if minutes != self.config.behavior.screen_idle_minutes {
                    self.config.behavior.screen_idle_minutes = minutes;
                    crate::screen_watch::set_idle_minutes(minutes);
                    self.mark_dirty();
                }
                Task::none()
            }
            Message::SetServerKind(kind) => {
                self.config.server.kind = kind;
                if let Some(s) = &self.services {
                    s.bridge(BridgeCommand::SetMode(self.config.server.to_mode()));
                }
                self.mark_dirty();
                Task::none()
            }
            Message::ShowLicense(l) => {
                self.license = l;
                Task::none()
            }
            Message::OpenUrl(url) => {
                paths::open_url(&url);
                Task::none()
            }

            // ---------------- Hardware access ----------------
            Message::RunDiagnostics => self.diagnostics_task(),
            Message::DiagnosticsDone(d) => self.on_diagnostics_done(d),
            Message::FindingsDone(f) => {
                self.findings = Some(f);
                self.notify_issues();
                Task::none()
            }
            Message::CopyReport => self.on_copy_report(),
            Message::ReportReady(text) => self.on_report_ready(text),
            Message::StartHardwareSetup => self.on_start_hardware_setup(),
            Message::RulesReady(rules) => self.on_rules_ready(rules),
            Message::HardwareSetupDone(result) => self.on_hardware_setup_done(result),
            Message::EnableSmbus => self.on_enable_smbus(),
            Message::SmbusDone(result) => self.on_smbus_done(result),
            Message::AskResetAccess(show) => {
                self.confirm_reset = show;
                Task::none()
            }
            Message::ConfirmResetAccess => {
                self.confirm_reset = false;
                self.helper_busy = true;
                Task::perform(
                    privileges::runner::run_helper("reset", None),
                    Message::ResetAccessDone,
                )
            }
            Message::ResetAccessDone(result) => self.on_reset_access_done(result),

            // ---------------- Wizard ----------------
            Message::WizardNext => self.on_wizard_next(),
            Message::WizardBack => self.on_wizard_back(),
            Message::WizardSkipAccess => {
                self.onboarding.skipped_hardware = true;
                if let Some(w) = &mut self.wizard {
                    w.step = WizardStep::Devices;
                }
                Task::none()
            }
            Message::WizardAutostart(on) => {
                if let Some(w) = &mut self.wizard {
                    w.autostart = on;
                }
                Task::none()
            }
            Message::WizardFanLeds(n) => {
                if let Some(w) = &mut self.wizard {
                    w.fan_leds = n.clamp(1, 64);
                    w.fans_done = false;
                }
                Task::none()
            }
            Message::WizardHeaderFans(key, zone, n) => {
                if let Some(w) = &mut self.wizard {
                    w.header_fans
                        .insert((key, zone), n.min(tuxrgb_core::lighting::MAX_PARTS));
                    w.fans_done = false;
                }
                Task::none()
            }
            Message::WizardConfigureFans => self.on_wizard_configure_fans(),
            Message::WizardDevicesAnswer(answer) => self.on_wizard_devices_answer(answer),
            Message::WizardReboot => self.on_wizard_reboot(),
            Message::WizardRebootFailed(e) => {
                tracing::warn!("restart refused: {e}");
                self.snackbar(trf!(
                    "Redémarrage refusé ({}) : redémarrez depuis le menu du système, l'assistant \
                     reprendra ici.",
                    e
                ))
            }
            Message::WizardFinish => self.on_wizard_finish(),

            Message::DismissNotice(key) => {
                self.config.dismissed_notices.insert(key.to_owned());
                self.mark_dirty();
                Task::none()
            }
            Message::RestoreOutput => {
                self.push_output();
                Task::none()
            }
            Message::CheckUpdates => self.on_check_updates(),
            Message::AutoCheckUpdates => self.on_auto_check_updates(),
            Message::UpdateChecked { manual, result } => self.on_update_checked(manual, result),
            Message::SetAutoUpdateCheck(on) => {
                self.config.updates.auto_check = on;
                self.mark_dirty();
                Task::none()
            }
            Message::InstallUpdate => self.on_install_update(),
            Message::UpdateProgress(p) => self.on_update_progress(p),
            Message::ApplyUpdate => self.on_apply_update(),
            Message::UpdateApplied(result) => self.on_update_applied(result),
            Message::DismissSnackbar(id) => {
                if self.snackbar.as_ref().is_some_and(|(i, _)| *i == id) {
                    if self.reduced_motion() || self.window.is_none() {
                        self.snackbar = None;
                    } else {
                        // Slides back down and fades, then goes away.
                        self.snack_closing = true;
                        self.snack_in.set_spec(motion::STANDARD_DEFAULT_SPATIAL);
                        self.snack_in.set_target(0.0);
                    }
                }
                Task::none()
            }
            Message::PickerHidden(kind, key) => {
                if self.picker_last == Some((kind, key)) {
                    self.picker_last = None;
                }
                Task::none()
            }
            Message::BannerHidden(key) => {
                self.home_banners.remove(key);
                self.device_banners.remove(key);
                Task::none()
            }
            Message::SaveConfig => {
                if self.config_dirty {
                    if let Err(e) = self.config.save() {
                        tracing::warn!("cannot save configuration: {e}");
                    }
                    self.config_dirty = false;
                }
                Task::none()
            }
        }
    }

    fn on_navigate(&mut self, page: Page) -> Task<Message> {
        if page != self.page {
            // The white test belongs to the settings page.
            self.select_white(None);
            self.page = page;
            self.settings_view = SettingsView::Main;
            self.picker = None;
            // The per-LED editor closes with its page.
            self.led_editor = None;
            self.led_picker = false;
            self.led_picker_shown = false;
            let spec = self.spatial();
            // The first frame after the click shows the indicator
            // one frame along (it appears that much later).
            let lead = crate::theme::motion::frame_step(None, Instant::now());
            for (i, s) in self.nav.iter_mut().enumerate() {
                s.set_spec(spec);
                s.set_target(if i == page.index() { 1.0 } else { 0.0 });
                s.step(lead);
            }
            self.push_preview();
            // Live values on the displays page need the sensors.
            self.push_capture();
            self.push_controllers_visible();
        }
        Task::none()
    }

    fn on_open_settings(&mut self, section: SettingsSection) -> Task<Message> {
        self.settings_section = section;
        self.settings_view = SettingsView::Main;
        let open = if self.page == Page::Settings {
            Task::none()
        } else {
            self.update(Message::Navigate(Page::Settings))
        };
        // Each category starts at its top.
        Task::batch([
            open,
            iced::widget::operation::snap_to(
                ui::settings::SCROLL_ID,
                iced::widget::scrollable::RelativeOffset::START,
            ),
        ])
    }

    /// A frame of the animations.
    fn on_tick(&mut self, now: Instant) -> Task<Message> {
        // Animation time: real time at the chosen animation speed.
        if let Some(t) = self.last_tick {
            crate::theme::motion::note_frame(now.saturating_duration_since(t).as_secs_f32());
        }
        let dt = crate::theme::motion::frame_step(self.last_tick, now);
        self.last_tick = Some(now);
        if self.theme_t.is_moving() {
            self.theme_t.step(dt);
            self.roles = Roles::lerp(&self.roles_from, &self.roles_to, self.theme_t.value());
            self.canvas_cache.clear();
            self.refresh_backdrop();
        }
        for s in self.nav.iter_mut().chain(self.cards.iter_mut()) {
            s.step(dt);
        }
        if self.glass_t.is_moving() {
            self.glass_t.step(dt);
            crate::theme::glass::set_transparency(self.glass_t.value());
        }
        if self.transition.is_some() {
            // Animation seconds since the page change (springs).
            self.transition_t += dt;
            // A new look: switched once the old one has faded out.
            if self.style_flip && self.transition_t >= ui::fade_out_time() {
                self.apply_ui_style();
            }
            if ui::fade_through_done(self.transition_t) {
                self.transition = None;
            }
        } else if self.style_flip {
            self.apply_ui_style();
        }
        if self.devices_appearing() {
            self.canvas_cache.clear();
        }
        self.modal_t.step(dt);
        if self.modal.is_some()
            && self.modal_t.value() <= 0.001
            && !self.modal_t.is_moving()
            && !self.confirm_reset
            && self.license.is_none()
        {
            self.modal = None;
        }
        self.snack_in.step(dt);
        if self.snack_closing && !self.snack_in.is_moving() {
            self.snack_closing = false;
            self.snackbar = None;
        }
        if !self.is_animating() {
            self.last_tick = None;
        }
        Task::none()
    }

    fn on_service(&mut self, event: ServiceEvent) -> Task<Message> {
        match event {
            ServiceEvent::Ready(handle) => {
                handle.send(ServiceCommand::Start(Box::new(StartConfig {
                    bridge: self.bridge_config(),
                    tray: self.tray_state(),
                })));
                handle.engine(EngineCommand::SetParams(Arc::new(self.engine_params())));
                handle.engine(EngineCommand::SetEffect(self.config.effect));
                handle.engine(EngineCommand::SetTransitions(
                    if self.config.smooth_transitions {
                        1.0
                    } else {
                        0.0
                    },
                ));
                handle.engine(EngineCommand::SetBrightness(self.config.brightness));
                handle.engine(EngineCommand::SetSaturation(self.config.saturation));
                handle.engine(EngineCommand::SetLedGamma(
                    self.config.led_color.effective_gamma(),
                ));
                // A new bridge: no game seen yet.
                self.game_running = false;
                handle.engine(EngineCommand::SetFps(self.engine_fps()));
                handle.send(ServiceCommand::Fans(crate::fans::Command::Configure(
                    self.config.fans.clone(),
                )));
                handle.engine(EngineCommand::SetAccent(self.desktop_accent()));
                handle.engine(EngineCommand::SetOutputEnabled {
                    on: self.effective_output(),
                    fade: true,
                });
                self.services = Some(handle);
                self.push_preview();
                self.push_scene();
                self.push_suspended();
                self.push_capture();
                self.push_displays();
                self.push_controllers();
                self.push_controllers_visible();
                Task::none()
            }
            ServiceEvent::Controllers(list) => {
                self.controllers = list;
                Task::none()
            }
            ServiceEvent::Fans(state) => {
                self.fans = state;
                Task::none()
            }
            ServiceEvent::ScreensOff(off) => {
                if off != self.screen_off {
                    self.screen_off = off;
                    if self.config.behavior.leds_off_with_screen {
                        tracing::info!(off, "LEDs follow the screens");
                    }
                    self.push_output();
                }
                Task::none()
            }
            ServiceEvent::Displays(states) => {
                // Previews: an image per new picture only (the same Arc is
                // the same picture).
                for d in &states {
                    if let Some(p) = &d.preview {
                        let id = std::sync::Arc::as_ptr(p) as usize;
                        if self.display_previews.get(&d.key).map(|(i, _)| *i) != Some(id) {
                            let handle = iced::widget::image::Handle::from_rgba(
                                p.width,
                                p.height,
                                p.rgba.clone(),
                            );
                            self.display_previews.insert(d.key.clone(), (id, handle));
                        }
                    }
                }
                self.display_previews
                    .retain(|k, _| states.iter().any(|d| d.key == *k && d.preview.is_some()));
                let before = self.displays_sensors();
                self.displays = states;
                if self.displays_sensors() != before {
                    self.push_capture();
                }
                Task::none()
            }
            ServiceEvent::Bridge(BridgeEvent::SmbusBlocked(programs)) => {
                self.smbus_blocked = programs;
                Task::none()
            }
            ServiceEvent::Bridge(BridgeEvent::Game(on)) => {
                self.set_game_running(on);
                Task::none()
            }
            ServiceEvent::Bridge(BridgeEvent::Status(status)) => {
                self.bridge_status = status;
                self.push_tray();
                Task::none()
            }
            ServiceEvent::Bridge(BridgeEvent::Devices(devices)) => {
                let first = self.devices.is_empty() && !devices.is_empty();
                self.devices = devices;
                self.restore_zone_sizes();
                self.rebuild_scene();
                if first {
                    // RAM / SMBus findings depend on what was detected.
                    return self.diagnostics_task();
                }
                self.notify_issues();
                Task::none()
            }
            ServiceEvent::NotificationClicked(fix) => {
                // The issue's own action straight from the notification,
                // then the window for its result.
                let action = fix.and_then(|key| {
                    self.issues()
                        .into_iter()
                        .find(|i| i.key == key)
                        .and_then(|i| i.action.map(|(_, _, m)| m))
                });
                let show = self.bring_to_front();
                match action {
                    Some(m) => Task::batch([show, self.update(m)]),
                    None => show,
                }
            }
            ServiceEvent::Preview(p) => {
                if self.window.is_some() {
                    crate::services::note_work();
                    self.preview = Some(p.frame);
                    // The glow comes ready from the feed (built off this
                    // thread); rebuilt here only if the theme changed since.
                    match p.backdrop {
                        Some((sheet, handle)) if sheet == ui::backdrop::Sheet::of(&self.roles) => {
                            self.backdrop = Some(handle);
                        }
                        _ => self.refresh_backdrop(),
                    }
                }
                Task::none()
            }
            ServiceEvent::Appearance(a) => {
                let accent_changed = a.accent != self.system.accent;
                self.system = a;
                self.retheme();
                // Live desktop accent → LEDs (synchronised effects and the
                // system palette), faded in by the engine.
                if accent_changed && let Some(s) = &self.services {
                    s.engine(EngineCommand::SetAccent(self.desktop_accent()));
                }
                if accent_changed && self.config.effect == EffectKind::Shader {
                    self.push_capture();
                }
                Task::none()
            }
            ServiceEvent::Activate(req) => {
                if req.minimized {
                    // Autostart while already running: nothing to show.
                    return Task::none();
                }
                if req.reset_hardware {
                    Onboarding::reset();
                    self.onboarding = Onboarding::default();
                    self.wizard = Some(Wizard::new(WizardStep::Welcome, true));
                }
                self.bring_to_front()
            }
            // Logout / reboot / `kill`: the LEDs always go dark, whatever
            // the "turn off on exit" preference (that one is for "Quitter").
            ServiceEvent::Terminate => self.begin_quit_with(true),
            ServiceEvent::PowerDown(kind) => {
                // The LEDs are already off; make sure everything is saved so
                // the next start restores exactly this state.
                tracing::info!(?kind, "power down: configuration saved");
                if let Err(e) = self.config.save_now() {
                    tracing::warn!("cannot save configuration: {e}");
                }
                self.config_dirty = false;
                Task::none()
            }
            ServiceEvent::Resumed => {
                // Give USB / SMBus controllers a moment to come back.
                later(Duration::from_millis(1200), Message::RestoreOutput)
            }
            ServiceEvent::Tray(action) => match action {
                TrayAction::ShowWindow => self.bring_to_front(),
                TrayAction::OpenSettings => {
                    self.page = Page::Settings;
                    for (i, s) in self.nav.iter_mut().enumerate() {
                        s.snap(if i == Page::Settings.index() {
                            1.0
                        } else {
                            0.0
                        });
                    }
                    self.bring_to_front()
                }
                TrayAction::SetEffect(e) => {
                    self.select_effect(e);
                    Task::none()
                }
                TrayAction::SetBrightness(b) => self.update(Message::SetBrightness(b)),
                TrayAction::SetOutput(on) => self.update(Message::SetOutput(on)),
                TrayAction::Quit => self.begin_quit(),
            },
            ServiceEvent::TrayAvailable(available) => {
                self.tray_available = available;
                Task::none()
            }
            ServiceEvent::Audio(status) => {
                let task = match &status {
                    CaptureStatus::Failed(e) => {
                        self.snackbar(trf!("Capture audio impossible : {}", e))
                    }
                    _ => Task::none(),
                };
                self.audio_status = status;
                task
            }
            ServiceEvent::Screen(status) => {
                let task = match &status {
                    CaptureStatus::Failed(e) => {
                        self.snackbar(trf!("Capture d'écran impossible : {}", e))
                    }
                    CaptureStatus::Cancelled => self.snackbar("Partage d'écran refusé"),
                    _ => Task::none(),
                };
                self.screen_status = status;
                task
            }
            ServiceEvent::Shader(status) => {
                let task = match &status {
                    CaptureStatus::Failed(e) => self.snackbar(trf!("Shader : {}", e)),
                    _ => Task::none(),
                };
                self.shader_status = status;
                task
            }
            ServiceEvent::Media(now) => {
                use crate::media::CoverStatus;
                // A new thumbnail only when the picture changed (the image
                // cache of the renderer keys on the handle).
                let thumbnail = now.as_ref().and_then(|n| match &n.cover {
                    CoverStatus::Shown { thumbnail, .. } => Some(thumbnail),
                    _ => None,
                });
                let old = self.now_playing.as_ref().and_then(|n| match &n.cover {
                    CoverStatus::Shown { thumbnail, .. } => Some(thumbnail),
                    _ => None,
                });
                if thumbnail != old {
                    self.now_playing_image = thumbnail.map(|t| {
                        iced::widget::image::Handle::from_rgba(t.width, t.height, t.rgba.to_vec())
                    });
                }
                self.now_playing = now;
                Task::none()
            }
            ServiceEvent::ScreencastToken(token) => {
                if token.is_some() && token != self.config.screencast_token {
                    self.config.screencast_token = token;
                    self.mark_dirty();
                }
                Task::none()
            }
            ServiceEvent::Stopped => iced::exit(),
        }
    }
}
