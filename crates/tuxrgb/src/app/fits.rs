//! The pages as they are drawn (4.7.3): built and laid out for real, then
//! read in the software renderer's list of what it is about to draw.
//!
//! * Room for every text: on every page, in each language and at each size
//!   of the window, no text is cut by its pane, squeezed into a column of a
//!   few letters, nor runs over the edge of a button or a field, nor over
//!   another text; and nothing goes under the bar of a list that scrolls.
//! * Little to draw again: a page laid out again keeps its texts, and the
//!   colours of the LEDs change in one place, not in hundreds.
//!
//! `TUXRGB_FITS_SHOTS=<dir>` keeps a picture of the pages at fault, and of
//! those whose place contains `TUXRGB_FITS_OF` (« fr home », « 1000x660 »).
//! TuxRGB's own font is the one measured, the same everywhere, or the
//! installed family `TUXRGB_FITS_FONT`.

use super::*;
use iced::advanced::clipboard;
use iced::advanced::graphics::text::{Paragraph, Text, cosmic_text, paragraph};
use iced::advanced::renderer::Headless;
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{Id, Operation, operation};
use iced::{Background, Event, Point, Rectangle, alignment, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use tuxrgb_core::i18n::{self, Lang};

/// What a text may overflow by without anyone seeing it (the space around
/// the letters).
const SLACK: f32 = 1.5;

/// A text as it is drawn, and what can be seen of that place.
struct Word {
    text: String,
    at: Rectangle,
    pane: Rectangle,
    lines: usize,
}

impl Word {
    /// An icon is a letter of its own font.
    fn icon(&self) -> bool {
        self.text
            .chars()
            .all(|c| ('\u{e000}'..='\u{f8ff}').contains(&c))
    }
}

fn right(r: &Rectangle) -> f32 {
    r.x + r.width
}

fn bottom(r: &Rectangle) -> f32 {
    r.y + r.height
}

/// How far a text runs out of the box it is in, px.
fn outside(text: &Rectangle, held: &Rectangle) -> f32 {
    (right(text) - right(held))
        .max(held.x - text.x)
        .max(bottom(text) - bottom(held) - 2.0)
        .max(held.y - text.y - 2.0)
}

/// A text of the layer where it is, or `None` if it is gone.
fn word(text: &Text) -> Option<Word> {
    match text {
        Text::Paragraph {
            paragraph,
            position,
            clip_bounds,
            transformation,
            ..
        } => {
            let p = paragraph.upgrade()?;
            let lines = p.buffer().lines.iter();
            let lines: Vec<_> = lines.map(cosmic_text::BufferLine::text).collect();
            Some(Word {
                text: lines.join("\n"),
                at: Rectangle::new(*position, p.min_bounds()) * *transformation,
                pane: *clip_bounds * *transformation,
                lines: p.buffer().layout_runs().count(),
            })
        }
        Text::Cached {
            content,
            bounds,
            size,
            line_height,
            font,
            align_x,
            align_y,
            shaping,
            clip_bounds,
            ..
        } => {
            let drawn = Paragraph::with_text(text::Text {
                content: content.as_str(),
                bounds: bounds.size(),
                size: *size,
                line_height: text::LineHeight::Absolute(*line_height),
                font: *font,
                align_x: *align_x,
                align_y: *align_y,
                shaping: *shaping,
                wrapping: text::Wrapping::Word,
            })
            .min_bounds();
            let x = match align_x {
                text::Alignment::Center => bounds.x - drawn.width / 2.0,
                text::Alignment::Right => bounds.x - drawn.width,
                _ => bounds.x,
            };
            let y = match align_y {
                alignment::Vertical::Top => bounds.y,
                alignment::Vertical::Center => bounds.y - drawn.height / 2.0,
                alignment::Vertical::Bottom => bounds.y - drawn.height,
            };
            Some(Word {
                text: content.clone(),
                at: Rectangle::new(Point::new(x, y), drawn),
                pane: *clip_bounds,
                lines: 1,
            })
        }
        Text::Editor { .. } | Text::Raw { .. } => None,
    }
}

/// The lists too long for their place: where they are.
#[derive(Default)]
struct Scrolled(Vec<Rectangle>);

impl Operation for Scrolled {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _translation: iced::Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        if content.height > bounds.height {
            self.0.push(bounds);
        }
    }
}

/// How far what is drawn at `at`, in a layer of these bounds, goes under the
/// bar of the list it is in, px.
fn under_the_bar(at: &Rectangle, layer: &Rectangle, lists: &[Rectangle]) -> f32 {
    /// Width of the bar.
    const BAR: f32 = 10.0;
    let list = lists.iter().find(|l| layer.is_within(l));
    let common = list.and_then(|list| {
        let bar = Rectangle {
            x: right(list) - BAR,
            width: BAR,
            ..*list
        };
        at.intersection(&bar)
    });
    common.map_or(0.0, |c| if c.height > 3.0 { c.width } else { 0.0 })
}

/// What is wrong on the page as the renderer is about to draw it, with
/// these lists that scroll. (What is typed in a field, `typed`, may be
/// longer than the field: it scrolls.)
fn faults(renderer: &mut iced::Renderer, lists: &[Rectangle], typed: &[String]) -> Vec<String> {
    let iced::Renderer::Secondary(soft) = renderer else {
        panic!("the software renderer");
    };
    let mut found = Vec::new();
    // Every box drawn so far, the topmost last.
    let mut below: Vec<Rectangle> = Vec::new();
    for layer in soft.layers() {
        // (See `light::shadow`.)
        if layer.quads.iter().any(|(q, _)| q.shadow.color.a > 0.0) {
            found.push("a shadow, which the software renderer adds up".to_owned());
        }
        let boxes: Vec<Rectangle> = layer
            .quads
            .iter()
            .filter(|(q, background)| {
                let filled = match background {
                    Background::Color(c) => c.a > 0.02,
                    Background::Gradient(_) => true,
                };
                filled || q.border.width > 0.0 && q.border.color.a > 0.02
            })
            // (Not the lines, bars and dots.)
            .filter(|(q, _)| q.bounds.width >= 16.0 && q.bounds.height >= 16.0)
            .filter_map(|(q, _)| q.bounds.intersection(&layer.bounds))
            .collect();
        let words: Vec<Word> = layer
            .text
            .iter()
            .flat_map(|item| {
                let moved = item.transformation();
                let within = item.clip_bounds();
                item.as_slice().iter().filter_map(move |t| {
                    let w = word(t)?;
                    let pane = w.pane.intersection(&within)?;
                    Some(Word {
                        at: w.at * moved,
                        pane: (pane * moved).intersection(&layer.bounds)?,
                        ..w
                    })
                })
            })
            // (Not what is scrolled out of sight, or folded.)
            .filter(|w| !w.text.trim().is_empty() && w.at.intersects(&w.pane))
            .filter(|w| !typed.contains(&w.text))
            .collect();
        below.extend(&boxes);
        for b in &boxes {
            let under = under_the_bar(b, &layer.bounds, lists);
            if under > SLACK {
                found.push(format!("under the bar by {under:.0} px: a box {b:?}"));
            }
        }
        for (i, w) in words.iter().enumerate() {
            let (at, pane) = (&w.at, &w.pane);
            let out = (right(at) - right(pane)).max(pane.x - at.x);
            if out > SLACK {
                found.push(format!("cut by {out:.0} px: {:?}", w.text));
            }
            if w.icon() {
                continue;
            }
            if w.lines >= 4 && at.width < 85.0 {
                found.push(format!(
                    "cut by {} px: {:?} (lines) {at:?}",
                    w.lines, w.text
                ));
            }
            // Its own box (the topmost one under it), and those beside it.
            let own = below.iter().rev().find(|b| b.contains(at.center()));
            let beside = boxes.iter().filter(|b| {
                at.intersection(b)
                    .is_some_and(|common| common.width >= 2.0 && common.height >= 4.0)
            });
            // (What the end of a scrolled pane hides is not out of a box.)
            let seen = at.intersection(pane).unwrap_or(*at);
            let under = under_the_bar(&seen, &layer.bounds, lists);
            if under > SLACK {
                found.push(format!("under the bar by {under:.0} px: {:?}", w.text));
            }
            for b in own.into_iter().chain(beside) {
                let out = outside(&seen, b);
                if out > SLACK {
                    found.push(format!(
                        "over an edge by {out:.0} px: {:?} {at:?} {b:?}",
                        w.text
                    ));
                }
            }
            for other in &words[i + 1..] {
                // (The same one twice: a label and its shadow. A number: that
                // of a fan, wherever it was put.)
                let number = |t: &str| t.chars().all(|c| c.is_ascii_digit());
                if w.text != other.text
                    && !number(&w.text)
                    && !number(&other.text)
                    && let Some(common) = at.intersection(&other.at)
                    && common.width > 3.0
                    && common.height > 6.0
                {
                    found.push(format!(
                        "over another text by {:.0} px: {:?} and {:?}",
                        common.width, w.text, other.text
                    ));
                }
            }
        }
    }
    found
}

/// What is wrong on the page once everything has come to rest.
fn rest(
    app: &mut App,
    id: window::Id,
    size: Size,
    renderer: &mut iced::Renderer,
    place: &str,
) -> Vec<String> {
    let mut now = Instant::now();
    for _ in 0..400 {
        now += Duration::from_millis(50);
        let _ = app.update(Message::Tick(now));
        if !app.is_animating() {
            break;
        }
    }
    let mut ui = UserInterface::build(app.view(id), size, Cache::new(), renderer);
    for _ in 0..60 {
        now += Duration::from_millis(50);
        let redraw = Event::Window(window::Event::RedrawRequested(now));
        let _ = ui.update(
            &[redraw],
            mouse::Cursor::Unavailable,
            renderer,
            &mut clipboard::Null,
            &mut Vec::new(),
        );
    }
    ui.draw(
        renderer,
        &app.theme(id),
        &iced::advanced::renderer::Style::default(),
        mouse::Cursor::Unavailable,
    );
    let mut typed = vec![app.ai.prompt.clone(), app.net.host.clone()];
    typed.extend(app.config.ai_effects.iter().map(|e| e.name.clone()));
    let mut lists = Scrolled::default();
    ui.operate(renderer, &mut lists);
    let mut found = faults(renderer, &lists.0, &typed);
    if let Some(dir) = std::env::var_os("TUXRGB_FITS_SHOTS")
        && (!found.is_empty() || std::env::var("TUXRGB_FITS_OF").is_ok_and(|t| place.contains(&t)))
    {
        let px = Size::new(size.width as u32, size.height as u32);
        let rgba = renderer.screenshot(px, 1.0, iced::Color::BLACK);
        let file = std::path::Path::new(&dir).join(place.replace(' ', "-") + ".png");
        crate::tour::write_png(&file, px.width, px.height, &rgba).unwrap();
    }
    // Laid out again as it is, the page keeps its texts: one that is made
    // again is also drawn again, at every image.
    let texts = paragraphs(renderer);
    let _again = UserInterface::build(app.view(id), size, ui.into_cache(), renderer);
    for (text, drawn) in texts {
        if drawn.upgrade().is_none() {
            found.push(format!("made again: {text:?}"));
        }
    }
    found
}

/// The paragraphs of the page, as the renderer holds them.
fn paragraphs(renderer: &mut iced::Renderer) -> Vec<(String, paragraph::Weak)> {
    let iced::Renderer::Secondary(soft) = renderer else {
        panic!("the software renderer");
    };
    let mut found = Vec::new();
    for item in soft.layers().iter().flat_map(|layer| &layer.text) {
        for text in item.as_slice() {
            if let Text::Paragraph { paragraph, .. } = text
                && let Some(w) = word(text)
            {
                found.push((w.text, paragraph.clone()));
            }
        }
    }
    found
}

/// The demonstration setup, as the services send it for the tour.
fn hardware(app: &mut App) {
    let fans = crate::fans::demo_state(&app.config.fans, 1.0);
    let mut events = vec![
        ServiceEvent::Displays(crate::displays::demo_states()),
        ServiceEvent::Fans(fans),
    ];
    #[cfg(target_os = "linux")]
    {
        let root = crate::paths::paths().config_dir.join("fits-controllers");
        if !root.exists() {
            crate::controllers::sysfs::demo_tree(&root).unwrap();
        }
        events.push(ServiceEvent::Controllers(crate::controllers::sysfs::scan(
            &root,
        )));
    }
    #[cfg(not(target_os = "linux"))]
    events.push(ServiceEvent::Controllers(Vec::new()));
    for e in events {
        let _ = app.update(Message::Service(e));
    }
}

/// A state of the application the tour does not show: its name, and what
/// brings it about.
type Other = (String, Box<dyn Fn(&mut App)>);

/// The demonstration setup as real hardware, with the long names it has.
fn real_devices() -> Vec<DeviceInfo> {
    const NAMES: [(&str, &str); 4] = [
        ("ASUS", "ROG STRIX B650E-F GAMING WIFI"),
        ("G.Skill", "Trident Z5 RGB DDR5-6000"),
        ("Gigabyte", "GeForce RTX 4070 Ti SUPER GAMING OC"),
        ("Corsair", "K70 CORE RGB Mechanical Keyboard"),
    ];
    let mut devices = demo_devices();
    for (d, (vendor, name)) in devices.iter_mut().zip(NAMES.iter().cycle()) {
        d.is_virtual = false;
        d.vendor = (*vendor).to_owned();
        d.name = (*name).to_owned();
    }
    devices
}

/// The problems a banner tells, one after the other.
#[cfg(target_os = "linux")]
fn problems() -> Vec<Other> {
    use crate::paths::PackageKind;
    use crate::privileges::Findings;
    use crate::privileges::diagnostics::RulesState;
    fn diagnostics(rules: RulesState) -> Diagnostics {
        Diagnostics {
            package: PackageKind::AppImage,
            rules,
            rules_path: Some("/etc/udev/rules.d/60-openrgb.rules".into()),
            extra_rules: true,
            rules_outdated: false,
            world_accessible_nodes: Vec::new(),
            i2c_dev_loaded: true,
            smbus_driver: Some("piix4_smbus".into()),
            i2c_nodes: 9,
            i2c_accessible: 9,
            hidraw_nodes: 6,
            hidraw_accessible: 6,
            pkexec_available: true,
            openrgb_binary: Some("/usr/lib/tuxrgb/openrgb/openrgb".into()),
            openrgb_bundled: true,
            openrgb_origin: "fourni avec TuxRGB",
        }
    }
    let one = |name: &str, change: fn(&mut App)| -> Other { (name.into(), Box::new(change)) };
    vec![
        one("access", |app| {
            app.diagnostics = Some(Diagnostics {
                i2c_dev_loaded: false,
                hidraw_accessible: 0,
                ..diagnostics(RulesState::Missing)
            });
        }),
        one("duplicate-rules", |app| {
            app.diagnostics = Some(diagnostics(RulesState::Duplicate));
        }),
        one("old-rules", |app| {
            app.diagnostics = Some(Diagnostics {
                rules_outdated: true,
                i2c_dev_loaded: false,
                world_accessible_nodes: vec!["hidraw0".into(), "i2c-4".into()],
                ..diagnostics(RulesState::TuxRgb)
            });
        }),
        one("no-smbus", |app| {
            app.diagnostics = Some(diagnostics(RulesState::TuxRgb));
            app.config.smbus_lighting = true;
            app.findings = Some(Findings {
                smbus_unbound: true,
                ..Findings::default()
            });
        }),
        one("ram-busy", |app| {
            app.findings = None;
            app.smbus_blocked = vec!["Armoury Crate".into(), "OpenRGB".into()];
        }),
        one("restart", |app| {
            app.smbus_blocked.clear();
            app.smbus_reboot_pending = true;
        }),
        one("missing-library", |app| {
            app.smbus_reboot_pending = false;
            app.bridge_status = BridgeStatus::MissingLibrary("libOpenGL.so.0".into());
        }),
    ]
}

#[cfg(not(target_os = "linux"))]
fn problems() -> Vec<Other> {
    Vec::new()
}

fn others() -> Vec<Other> {
    fn on(app: &mut App, message: Message) {
        let _ = app.update(message);
    }
    let mut list: Vec<Other> = Vec::new();
    let mut add = |name: String, change: Box<dyn Fn(&mut App)>| list.push((name, change));
    for section in [
        SettingsSection::Engine,
        SettingsSection::Startup,
        SettingsSection::Performance,
        SettingsSection::About,
    ] {
        add(
            format!("settings-{section:?}"),
            Box::new(move |app| on(app, Message::OpenSettings(section))),
        );
    }
    for brand in Brand::ALL {
        add(
            format!("network-{brand:?}"),
            Box::new(move |app| {
                on(app, Message::OpenSettings(SettingsSection::Network));
                on(app, Message::NetBrand(brand));
            }),
        );
    }
    for kind in EffectKind::ALL {
        add(
            format!("effect-{kind:?}"),
            Box::new(move |app| {
                on(app, Message::Navigate(Page::Effects));
                on(app, Message::SelectEffect(kind));
            }),
        );
    }
    for license in [
        License::Gpl2,
        License::Lgpl3,
        License::Apache2,
        License::Mit,
    ] {
        add(
            format!("license-{license:?}"),
            Box::new(move |app| on(app, Message::ShowLicense(Some(license)))),
        );
    }
    add(
        "dialog".into(),
        Box::new(|app| {
            on(app, Message::ShowLicense(None));
            on(app, Message::AskResetAccess(true));
        }),
    );
    // Real devices: the list, each one's sheet, tab by tab, an effect of its
    // own, the LEDs of a strip.
    add(
        "real-home".into(),
        Box::new(|app| {
            on(app, Message::AskResetAccess(false));
            let devices = BridgeEvent::Devices(real_devices());
            on(app, Message::Service(ServiceEvent::Bridge(devices)));
            on(app, Message::Navigate(Page::Home));
        }),
    );
    add(
        "real-devices".into(),
        Box::new(|app| {
            on(app, Message::Navigate(Page::Devices));
            on(app, Message::CanvasSelect(None));
        }),
    );
    for (i, device) in real_devices().into_iter().enumerate() {
        for tab in [DeviceTab::Lighting, DeviceTab::Layout, DeviceTab::Headers] {
            add(
                format!("real-{i}-{tab:?}"),
                Box::new(move |app| {
                    on(app, Message::CanvasSelect(Some(Target::device(i))));
                    on(app, Message::SetDeviceTab(tab));
                }),
            );
        }
        if device.kind == tuxrgb_core::DeviceKind::LedStrip {
            let key = device.key.clone();
            let [k1, k2] = [key.clone(), key.clone()];
            add(
                "real-own".into(),
                Box::new(move |app| {
                    on(
                        app,
                        Message::SetOwnEffect(k1.clone(), 0, 0, EffectKind::Comet),
                    );
                    on(app, Message::OpenOwnEditor(k1.clone(), 0, 0));
                }),
            );
            add(
                "real-leds".into(),
                Box::new(move |app| on(app, Message::OpenLedEditor(Some(k2.clone())))),
            );
        }
    }
    add(
        "real-leds-end".into(),
        Box::new(|app| {
            on(app, Message::OpenLedEditor(None));
            on(app, Message::CanvasSelect(None));
        }),
    );
    // Without the hardware a page is about, or without the right to it.
    for access in [
        crate::fans::Access::Starting,
        crate::fans::Access::Ready,
        crate::fans::Access::ServiceMissing,
        crate::fans::Access::ServiceOutdated("4.6.0".into()),
        crate::fans::Access::NeedsAdmin,
        crate::fans::Access::NeedsPawnIo,
    ] {
        add(
            format!("fans-{access:?}"),
            Box::new(move |app| {
                on(app, Message::Navigate(Page::Fans));
                let fans = crate::fans::FansState {
                    access: access.clone(),
                    ..crate::fans::FansState::default()
                };
                on(app, Message::Service(ServiceEvent::Fans(fans)));
            }),
        );
    }
    add(
        "no-displays".into(),
        Box::new(|app| {
            on(app, Message::Navigate(Page::Displays));
            on(app, Message::Service(ServiceEvent::Displays(Vec::new())));
        }),
    );
    add(
        "no-controllers".into(),
        Box::new(|app| {
            on(app, Message::Navigate(Page::Controllers));
            on(app, Message::Service(ServiceEvent::Controllers(Vec::new())));
        }),
    );
    for (name, change) in problems() {
        add(
            format!("problem-{name}"),
            Box::new(move |app| {
                change(app);
                app.sync_banners();
                on(app, Message::Navigate(Page::Home));
            }),
        );
    }
    for status in [
        BridgeStatus::Detecting { seconds: 12 },
        BridgeStatus::NoServerBinary,
        BridgeStatus::Reconnecting("délai dépassé".into()),
        BridgeStatus::Error("le port 6742 est pris".into()),
        BridgeStatus::Stopped,
    ] {
        let shown = status.clone();
        add(
            format!("engine-{status:?}"),
            Box::new(move |app| {
                app.bridge_status = shown.clone();
                on(app, Message::OpenSettings(SettingsSection::Engine));
            }),
        );
        add(
            format!("home-{status:?}"),
            Box::new(move |app| {
                app.bridge_status = status.clone();
                app.sync_banners();
                on(app, Message::Navigate(Page::Home));
            }),
        );
    }
    for step in [WizardStep::Checks, WizardStep::Done] {
        add(
            format!("wizard-{step:?}"),
            Box::new(move |app| app.wizard = Some(Wizard::new(step, false))),
        );
    }
    // What the administrator part came to.
    let steps = vec!["règles udev installées (/etc/udev/rules.d/60-openrgb.rules)".to_owned(); 9];
    for (step, result) in [
        (WizardStep::Access, Err(HelperError::Cancelled)),
        (WizardStep::Access, Err(HelperError::NoPolkit)),
        (WizardStep::Access, Err(HelperError::NoAgent)),
        (WizardStep::Access, Err(HelperError::NotFound)),
        (
            WizardStep::Access,
            Err(HelperError::Manual(
                "ajoutez acpi_enforce_resources=lax aux paramètres du noyau".into(),
            )),
        ),
        (
            WizardStep::Access,
            Err(HelperError::Failed("aucun espace disponible".into())),
        ),
        (WizardStep::Done, Ok(HelperReport { steps })),
    ] {
        let name = match &result {
            Ok(_) => "Ok".to_owned(),
            Err(e) => format!("{e:?}").split('(').next().unwrap().to_owned(),
        };
        add(
            format!("wizard-{step:?}-{name}"),
            Box::new(move |app| {
                let mut wizard = Wizard::new(step, false);
                wizard.result = Some(result.clone());
                app.wizard = Some(wizard);
            }),
        );
    }
    for answer in [
        DevicesAnswer::AllGood,
        DevicesAnswer::Missing,
        DevicesAnswer::MissingRam,
        DevicesAnswer::MissingOther,
    ] {
        add(
            format!("wizard-{answer:?}"),
            Box::new(move |app| {
                let mut wizard = Wizard::new(WizardStep::Devices, false);
                wizard.answer = Some(answer);
                app.wizard = Some(wizard);
            }),
        );
    }
    list
}

/// The software renderer, with the interface's fonts.
fn software_renderer(runtime: &tokio::runtime::Runtime) -> iced::Renderer {
    {
        let mut fonts = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for font in [
            include_bytes!("../../assets/fonts/TuxRGBSymbols.ttf").as_slice(),
            include_bytes!("../../assets/fonts/TuxRGBSymbolsFill.ttf").as_slice(),
        ] {
            fonts.load_font(font.into());
        }
        let db = fonts.raw().db_mut();
        match std::env::var("TUXRGB_FITS_FONT") {
            Ok(family) => crate::ui::fonts::use_family(db, &family),
            Err(_) => {
                crate::ui::fonts::own(db);
            }
        }
    }
    let renderer = runtime
        .block_on(<iced::Renderer as Headless>::new(
            iced::Font::DEFAULT,
            16.0.into(),
            Some("tiny-skia"),
        ))
        .expect("the software renderer");
    crate::theme::light::drawn_by(&renderer);
    renderer
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// The LEDs of the canvas are hundreds of small shapes in a layer of their
/// own. The software renderer draws again each place where a shape changed,
/// with all that lies there: hundreds of them made a dozen drawings of the
/// canvas for every image, 5 images a second where there are now 20.
#[test]
fn new_colours_are_one_place_to_draw_again() {
    let _one = one_at_a_time();
    let runtime = runtime();
    let _inside = runtime.enter();
    let mut renderer = software_renderer(&runtime);
    let mut app = App::boot().0;
    app.wizard = None;
    let id = window::Id::unique();
    app.window = Some(id);
    let _ = app.update(Message::WindowOpened(id));
    let _ = app.update(Message::Navigate(Page::Home));
    let mut show = |seq: u64, color: Rgb| {
        let colors = |d: &DeviceInfo| tuxrgb_core::engine::DeviceFrame {
            id: d.id,
            colors: vec![color; d.led_count],
        };
        let frame = Frame {
            seq,
            level: 1.0,
            devices: demo_devices().iter().map(colors).collect(),
            ..Frame::default()
        };
        let preview = crate::services::PreviewFrame {
            frame: Arc::new(frame),
            backdrop: None,
        };
        let _ = app.update(Message::Service(ServiceEvent::Preview(preview)));
        let size = Size::new(1320.0, 860.0);
        rest(&mut app, id, size, &mut renderer, "canvas");
        // The layer of the LEDs: where it is, and what it holds.
        let iced::Renderer::Secondary(soft) = &mut renderer else {
            panic!("the software renderer");
        };
        let leds = soft.layers().iter().max_by_key(|layer| layer.quads.len());
        leds.map(|layer| (layer.bounds, layer.quads.clone()))
            .unwrap()
    };
    let (red, blue) = (Rgb::new(255, 0, 0), Rgb::new(0, 0, 255));
    let (first, second, same) = (show(1, red), show(2, blue), show(2, blue));
    assert!(first.1.len() > 200, "{} LEDs", first.1.len());
    // Other colours: another layer, compared as a whole.
    assert_ne!(first.0, second.0);
    // (By a hair: what is drawn does not move.)
    assert!((first.0.x - second.0.x).abs() < 0.01 && (first.0.width - second.0.width).abs() < 0.02);
    // The same image: nothing to draw again.
    assert_eq!(second.0, same.0);
    assert!(second.1 == same.1);
}

#[test]
fn every_text_has_its_room() {
    let _one = one_at_a_time();
    let runtime = runtime();
    let _inside = runtime.enter();
    let mut renderer = software_renderer(&runtime);
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut look = |app: &mut App, id, name: &str| {
        let style = match app.config.appearance.style {
            UiStyle::Material => "",
            UiStyle::Glass => "-glass",
        };
        // The usual window, the smallest, and one where nothing is out of
        // sight.
        for size in [
            Size::new(1320.0, 860.0),
            Size::new(1000.0, 660.0),
            Size::new(1000.0, 3200.0),
        ] {
            let lang = i18n::language().code();
            let place = format!("{lang}{style} {name} {}x{}", size.width, size.height);
            for fault in rest(app, id, size, &mut renderer, &place) {
                found.entry(fault).or_default().push(place.clone());
            }
        }
    };
    let before = i18n::language();
    // Every language, and the one with the longest words in the other look.
    let looks = Lang::ALL.map(|lang| (lang, UiStyle::Material));
    for (lang, style) in looks.into_iter().chain([(Lang::De, UiStyle::Glass)]) {
        i18n::set_language(lang);
        let mut app = App::boot().0;
        app.wizard = Some(Wizard::new(WizardStep::Welcome, false));
        let id = window::Id::unique();
        app.window = Some(id);
        let _ = app.update(Message::WindowOpened(id));
        let _ = app.update(Message::SetUiStyle(style));
        i18n::set_language(lang);
        for (i, stop) in crate::tour::STOPS.iter().enumerate() {
            hardware(&mut app);
            let _ = app.on_tour_step(i);
            hardware(&mut app);
            look(&mut app, id, stop);
        }
        for (name, change) in others() {
            change(&mut app);
            look(&mut app, id, &name);
        }
        // (Without a window: at once.)
        app.window = None;
        let _ = app.update(Message::SetUiStyle(UiStyle::Material));
    }
    i18n::set_language(before);
    for (fault, places) in &found {
        println!("{fault}\n        {}", places.join(", "));
    }
    assert!(found.is_empty(), "{} texts without room", found.len());
}
