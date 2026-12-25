//! The setup canvas: SignalRGB-style 2D view of the user's rig with live LED
//! colours (the native "Visual Map"). Its items are the devices and the fans
//! of split ARGB headers ("per fan per header"). In edit mode items can be
//! dragged around, resized from their corner handle and turned to any angle
//! with the knob above them (or the rotation slider of the Devices page,
//! which also has mirroring and hiding). The selected item is drawn on
//! top of whatever overlaps it, and hidden items stay connected and lit,
//! only off the canvas. The canvas is also the screen: with Screen Sync each
//! LED takes the colour of the part of the screen it covers, which the
//! canvas shows as a screen frame and, for the selected item, the sampled
//! area of every LED.
//!
//! Behind the devices, the whole canvas glows with a soft, blurred rendering
//! of the current effect ([`super::backdrop`]); devices and LEDs are drawn
//! on top with shadows, halos and rings so they stay crisp against it.
//!
//! Three layers, from the bottom: the sheet and its glow, the grid and the
//! devices (drawn once, see [`RigCache`]), the LEDs with the names over
//! them. The LEDs, the only thing here that moves with the effect, are
//! rounded quads: the GPU draws them from a few numbers each. As shapes of
//! the canvas, their outlines were worked out again for every preview
//! frame, half of the interface thread's work (until 4.7).

use crate::app::{App, Message};
use crate::theme::{Roles, light, to_iced, with_alpha};
use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::renderer::{Quad, Renderer as _};
use iced::advanced::widget::Tree;
use iced::advanced::{Layout, Widget, layout, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::canvas::{self, Cache, Event, Frame as CFrame, Geometry, Path, Stroke, Text};
use iced::widget::{image, stack};
use iced::{
    Border, Color, Element, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, border,
};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use tuxrgb_core::engine::Frame;
use tuxrgb_core::layout::{SCENE_ASPECT, SceneDevice, SceneSegment, Target};
use tuxrgb_core::{DeviceKey, EffectKind, Placement, Scene};

/// Size of what is written on the canvas.
const NAME_SIZE: f32 = 11.0;

struct SetupCanvas<'a> {
    scene: &'a Scene,
    frame: Option<&'a Arc<Frame>>,
    roles: Roles,
    selected: Option<Target>,
    /// Items hidden on the canvas (device or fan keys).
    hidden: &'a BTreeSet<DeviceKey>,
    editable: bool,
    /// Screen Sync active: draw the screen frame and sampling areas.
    screen_hint: bool,
    cache: &'a RigCache,
    /// Blurred full-canvas rendering of the effect (preview frames).
    backdrop: Option<&'a image::Handle>,
    /// Arrival of each scene device (see [`SetupCanvas::of`]).
    appear: Vec<Appear>,
    /// Each scene device's own brightness, as a factor on its preview
    /// colours (4.1): the same curve as the global slider on [`Frame::level`].
    dim: Vec<f32>,
}

/// What only changes with the scene, the selection or the theme, drawn once
/// and kept until the app clears it: the grid and the devices, and what is
/// written over the LEDs.
#[derive(Default)]
pub struct RigCache {
    devices: Cache,
    names: Cache,
    /// The sheet and its glow (software renderer), and what they were
    /// drawn from.
    sheet: Cache,
    sheet_of: Cell<Option<(Option<iced::advanced::image::Id>, Color)>>,
    /// Drawn for the software renderer (its opacities are its own).
    software: Cell<bool>,
}

impl RigCache {
    pub fn clear(&self) {
        self.devices.clear();
        self.names.clear();
    }

    /// iced takes the software renderer by itself when no GPU works, which
    /// only shows once something was drawn.
    fn follow_renderer(&self) {
        let software = light::software();
        if self.software.replace(software) != software {
            self.clear();
        }
    }
}

/// Arrival of a device on the canvas, on the Material springs.
#[derive(Clone, Copy, Debug)]
struct Appear {
    /// Opacity, `0..=1`.
    alpha: f32,
    /// Growth into place, 1 when arrived (overshoots a little on the way).
    grow: f32,
}

impl Appear {
    const ARRIVED: Self = Self {
        alpha: 1.0,
        grow: 1.0,
    };
}

impl<'a> SetupCanvas<'a> {
    fn of(app: &'a App, selected: Option<Target>, editable: bool) -> Self {
        let exponent = app.config.led_color.level_exponent();
        let devices = &app.scene.devices;
        Self {
            scene: &app.scene,
            frame: app.preview.as_ref(),
            roles: app.roles,
            selected,
            hidden: &app.config.hidden_on_canvas,
            editable,
            screen_hint: app.config.effect == EffectKind::ScreenSync,
            cache: &app.canvas_cache,
            backdrop: app.backdrop.as_ref(),
            // Newly detected devices fade and grow into place.
            appear: devices
                .iter()
                .map(|d| {
                    let (alpha, grow) = app.device_appear(&d.info.key);
                    Appear { alpha, grow }
                })
                .collect(),
            dim: devices
                .iter()
                .map(|d| {
                    app.config
                        .device_brightness
                        .get(&d.info.key)
                        .map_or(1.0, |b| b.clamp(0.0, 1.0).powf(exponent))
                })
                .collect(),
        }
    }
}

/// Corner radius of the canvas sheet.
const SHEET_RADIUS: f32 = 28.0;

/// The setup, as large as there is room for: the devices, with what they
/// show live, `editable` with the mouse.
///
/// The glowing sheet lies underneath, the LEDs on top. The sheet is a
/// separate canvas in a lower layer: images are drawn after shapes within a
/// layer, so the glow could not sit under the device bodies otherwise. Quads
/// come before shapes: the LEDs need a layer too.
pub fn view(app: &App, selected: Option<Target>, editable: bool) -> Element<'_, Message> {
    let program = Rc::new(SetupCanvas::of(app, selected, editable));
    let sheet = Sheet {
        backdrop: program.backdrop,
        color: program.roles.surface_container_lowest,
        cache: program.cache,
    };
    program.cache.follow_renderer();
    stack![
        canvas::Canvas::new(sheet)
            .width(Length::Fill)
            .height(Length::Fill),
        canvas::Canvas::new(Devices(Rc::clone(&program)))
            .width(Length::Fill)
            .height(Length::Fill),
        Element::new(Leds(program)),
    ]
    .into()
}

/// The canvas sheet: the blurred glow of the effect, or a plain surface.
struct Sheet<'a> {
    backdrop: Option<&'a image::Handle>,
    color: Color,
    cache: &'a RigCache,
}

impl canvas::Program<Message> for Sheet<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: Cursor,
    ) -> Vec<Geometry> {
        let rect = scene_rect(bounds.size());
        let draw = |sheet: &mut CFrame| {
            let radius = border::Radius::new(SHEET_RADIUS);
            let shape = Path::rounded_rectangle(rect.position(), rect.size(), radius);
            sheet.fill(&shape, self.color);
            // The glow fades out before the edges (alpha baked in the
            // image), so the rounded sheet frames it on every renderer.
            if let Some(handle) = self.backdrop {
                let glow = canvas::Image::new(handle.clone());
                sheet.draw_image(rect, glow.filter_method(image::FilterMethod::Linear));
            }
        };
        if light::software() {
            // Kept while it is the same: the software renderer draws again
            // whatever it cannot recognise, with all that lies over it.
            let of = Some((self.backdrop.map(image::Handle::id), self.color));
            if self.cache.sheet_of.replace(of) != of {
                self.cache.sheet.clear();
            }
            return vec![self.cache.sheet.draw(renderer, bounds.size(), draw)];
        }
        let mut sheet = CFrame::new(renderer, bounds.size());
        draw(&mut sheet);
        vec![sheet.into_geometry()]
    }
}

#[derive(Default)]
pub struct DragState {
    dragging: Option<(Target, Vector)>,
    /// Resizing from the bottom-right handle.
    resizing: Option<Target>,
    /// Turning with the knob above the item.
    rotating: Option<Target>,
}

/// Radius (px) of the resize handle of the selected item.
const HANDLE: f32 = 7.0;
/// Distance (px) between the top edge of the selected item and its
/// rotation knob.
const KNOB_GAP: f32 = 22.0;

/// Draws what a component looks like inside its box (`tl`, `size`: the box
/// before its turn, the frame already turned): lines in `ink`, areas in
/// `wash`. Nothing on boxes too small to read.
fn silhouette(
    f: &mut CFrame,
    kind: Option<tuxrgb_core::DeviceKind>,
    tl: Point,
    size: Size,
    ink: Color,
    wash: Color,
) {
    use tuxrgb_core::DeviceKind as K;
    let (w, h) = (size.width, size.height);
    let short = w.min(h);
    if short < 12.0 {
        return;
    }
    let line = Stroke::default().with_width(1.0).with_color(ink);
    let at = |x: f32, y: f32| Point::new(tl.x + x * w, tl.y + y * h);
    let block = |f: &mut CFrame, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32| {
        let path = Path::rounded_rectangle(
            at(x0, y0),
            Size::new((x1 - x0) * w, (y1 - y0) * h),
            border::Radius::new(radius),
        );
        f.fill(&path, wash);
        f.stroke(&path, line);
    };
    // A fan seen from the front: hub and curved blades.
    let fan = |f: &mut CFrame, c: Point, radius: f32| {
        if radius < 5.0 {
            return;
        }
        f.stroke(&Path::circle(c, radius), line);
        let hub = radius * 0.30;
        f.fill(&Path::circle(c, hub), wash);
        f.stroke(&Path::circle(c, hub), line);
        let blades = 7;
        for i in 0..blades {
            let a = i as f32 / blades as f32 * std::f32::consts::TAU;
            let p0 = Point::new(c.x + hub * a.cos(), c.y + hub * a.sin());
            let a1 = a + 0.75;
            let p1 = Point::new(
                c.x + radius * 0.92 * a1.cos(),
                c.y + radius * 0.92 * a1.sin(),
            );
            let am = a + 0.22;
            let ctrl = Point::new(
                c.x + radius * 0.75 * am.cos(),
                c.y + radius * 0.75 * am.sin(),
            );
            f.stroke(
                &Path::new(|b| {
                    b.move_to(p0);
                    b.quadratic_curve_to(ctrl, p1);
                }),
                line,
            );
        }
    };
    let centre = Point::new(tl.x + w * 0.5, tl.y + h * 0.5);
    match kind {
        // Fans (and fan-sized coolers): blades inside their LED ring.
        Some(K::Cooler) if (w / h - 1.0).abs() < 0.4 => fan(f, centre, short * 0.30),
        Some(K::Motherboard) if short >= 30.0 => {
            // I/O shield, CPU socket, RAM slots, PCIe slots.
            block(f, 0.05, 0.06, 0.17, 0.42, 2.0);
            let side = short * 0.28;
            let sx = 0.52 - side / w * 0.5;
            let sy = 0.32 - side / h * 0.5;
            block(f, sx, sy, sx + side / w, sy + side / h, 3.0);
            let inset = side * 0.22;
            f.stroke(
                &Path::rectangle(
                    Point::new(tl.x + sx * w + inset, tl.y + sy * h + inset),
                    Size::new(side - 2.0 * inset, side - 2.0 * inset),
                ),
                line,
            );
            for i in 0..4 {
                let x = 0.74 + 0.045 * i as f32;
                block(f, x, 0.10, x + 0.018, 0.56, 1.0);
            }
            for y in [0.68, 0.84] {
                block(f, 0.10, y, 0.70, y + 0.04, 1.0);
            }
        }
        Some(K::Gpu) => {
            // Shroud fans along the card, bracket at one end.
            let (len, thick) = if w >= h { (w, h) } else { (h, w) };
            let n = ((len / thick) * 0.42).round().clamp(1.0, 3.0) as usize;
            let radius = (thick * 0.36).min(len / n as f32 * 0.4);
            for i in 0..n {
                let t = 0.14 + (0.80 - 0.14) * (i as f32 + 0.5) / n as f32;
                let c = if w >= h {
                    Point::new(tl.x + t * w, centre.y)
                } else {
                    Point::new(centre.x, tl.y + t * h)
                };
                fan(f, c, radius);
            }
            if w >= h {
                block(f, 0.015, 0.08, 0.05, 0.92, 1.0);
            } else {
                block(f, 0.08, 0.015, 0.92, 0.05, 1.0);
            }
        }
        Some(K::Dram) => {
            // Heat spreader ridges along the stick, contacts at its foot.
            if h >= w {
                for x in [0.33, 0.67] {
                    f.stroke(&Path::line(at(x, 0.10), at(x, 0.78)), line);
                }
                block(f, 0.12, 0.86, 0.88, 0.96, 1.0);
            } else {
                for y in [0.33, 0.67] {
                    f.stroke(&Path::line(at(0.10, y), at(0.78, y)), line);
                }
                block(f, 0.86, 0.12, 0.96, 0.88, 1.0);
            }
        }
        Some(K::Mouse) if short >= 18.0 => {
            // Buttons split and the wheel.
            f.stroke(&Path::line(at(0.5, 0.0), at(0.5, 0.38)), line);
            f.stroke(&Path::line(at(0.0, 0.38), at(1.0, 0.38)), line);
            block(f, 0.43, 0.10, 0.57, 0.28, 3.0);
        }
        Some(K::Headset | K::HeadsetStand) if short >= 18.0 => {
            // Headband and ear cups.
            f.stroke(
                &Path::new(|b| {
                    b.move_to(at(0.18, 0.62));
                    b.quadratic_curve_to(at(0.5, -0.25), at(0.82, 0.62));
                }),
                line,
            );
            block(f, 0.08, 0.52, 0.28, 0.92, 4.0);
            block(f, 0.72, 0.52, 0.92, 0.92, 4.0);
        }
        Some(K::Speaker) if short >= 18.0 => {
            let c = Point::new(centre.x, tl.y + h * 0.62);
            let radius = (w * 0.32).min(h * 0.26);
            f.fill(&Path::circle(c, radius), wash);
            f.stroke(&Path::circle(c, radius), line);
            f.stroke(&Path::circle(c, radius * 0.4), line);
            f.stroke(
                &Path::circle(Point::new(centre.x, tl.y + h * 0.22), radius * 0.4),
                line,
            );
        }
        Some(K::Monitor | K::Laptop) if short >= 18.0 => {
            block(f, 0.06, 0.08, 0.94, 0.82, 2.0);
        }
        _ => {}
    }
}

/// The resize handle: bottom-right corner of the turned rectangle.
fn handle_pos(r: &Rectangle, p: &Placement) -> Point {
    let (x, y) = p.point(1.0, 1.0);
    to_screen(r, x, y)
}

/// Middle of the top edge of the turned rectangle and the rotation knob
/// further out in the same direction.
fn knob_pos(r: &Rectangle, p: &Placement) -> (Point, Point) {
    let (cx, cy) = p.center();
    let (tx, ty) = p.point(0.5, 0.0);
    let c = to_screen(r, cx, cy);
    let top = to_screen(r, tx, ty);
    let (dx, dy) = (top.x - c.x, top.y - c.y);
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    (
        top,
        Point::new(top.x + dx / len * KNOB_GAP, top.y + dy / len * KNOB_GAP),
    )
}

/// The 16:9 drawing area centred inside the widget bounds.
fn scene_rect(bounds: Size) -> Rectangle {
    let (w, h) = if bounds.width / bounds.height > SCENE_ASPECT {
        (bounds.height * SCENE_ASPECT, bounds.height)
    } else {
        (bounds.width, bounds.width / SCENE_ASPECT)
    };
    Rectangle {
        x: (bounds.width - w) * 0.5,
        y: (bounds.height - h) * 0.5,
        width: w,
        height: h,
    }
}

fn to_screen(r: &Rectangle, x: f32, y: f32) -> Point {
    Point::new(r.x + x * r.width, r.y + y * r.height)
}

fn to_scene(r: &Rectangle, p: Point) -> (f32, f32) {
    ((p.x - r.x) / r.width, (p.y - r.y) / r.height)
}

impl SetupCanvas<'_> {
    /// The selected item, if it is shown.
    fn shown_selection(&self) -> Option<(Target, Placement)> {
        let t = self.selected?;
        if self.scene.is_hidden(t, self.hidden) {
            return None;
        }
        Some((t, self.scene.placement_of(t)?))
    }

    /// The items to draw, bottom first; the selected one last.
    fn items(&self, rect: Rectangle) -> impl Iterator<Item = Item<'_>> {
        let order = self.scene.draw_order(self.hidden, self.selected);
        order.into_iter().filter_map(move |t| {
            let device = self.scene.devices.get(t.device)?;
            let placement = self.scene.placement_of(t)?;
            let arrival = self
                .appear
                .get(t.device)
                .copied()
                .unwrap_or(Appear::ARRIVED);
            if arrival.alpha <= 0.001 {
                return None;
            }
            // Arrival: grows from 85 % around its centre while fading in.
            let k = 0.85 + 0.15 * arrival.grow;
            let (cx, cy) = placement.center();
            let centre = to_screen(&rect, cx, cy);
            let (x0, y0, x1, y1) = placement.bounds();
            let around = Size::new((x1 - x0) * rect.width * k, (y1 - y0) * rect.height * k);
            Some(Item {
                device,
                fan: t.segment.and_then(|s| device.segments.get(s)),
                rotation: placement.rotation,
                selected: self.selected == Some(t),
                // A fan of the selected device: outlined like a part of it.
                sibling: t.segment.is_some()
                    && self
                        .selected
                        .is_some_and(|s| s != t && s.device == t.device),
                alpha: arrival.alpha,
                centre,
                size: Size::new(placement.w * rect.width * k, placement.h * rect.height * k),
                around: Rectangle::new(
                    Point::new(
                        centre.x - around.width * 0.5,
                        centre.y - around.height * 0.5,
                    ),
                    around,
                ),
            })
        })
    }

    /// What is written on the canvas, over the LEDs: the names of the items
    /// and the numbers of the fans.
    fn names(&self, renderer: &Renderer, bounds: Size) -> Geometry {
        let r = &self.roles;
        let rect = scene_rect(bounds);
        self.cache.names.draw(renderer, bounds, |f: &mut CFrame| {
            let named = |item| (Name::of(&item, rect), item);
            let items: Vec<(Option<Name>, Item<'_>)> = self.items(rect).map(named).collect();
            // The name of the selected item is written whole: those it
            // would cover are left out.
            let chosen = items
                .iter()
                .find(|(_, item)| item.selected)
                .and_then(|(name, _)| name.as_ref().map(|n| n.at));
            for (name, item) in items {
                let covered =
                    |n: &Name| !item.selected && chosen.is_some_and(|c| c.intersects(&n.at));
                if let Some(name) = name.filter(|n| !covered(n)) {
                    let mut write = |dx: f32, dy: f32, color| {
                        f.fill_text(Text {
                            content: name.content.clone(),
                            position: name.at.position() + Vector::new(dx, dy),
                            color,
                            size: NAME_SIZE.into(),
                            ..Text::default()
                        });
                    };
                    // Halo in the canvas colour: readable on any glow.
                    let halo = with_alpha(r.surface_container_lowest, 0.75 * item.alpha);
                    for (dx, dy) in [(-0.8, 0.0), (0.8, 0.0), (0.0, -0.8), (0.0, 0.8)] {
                        write(dx, dy, halo);
                    }
                    let ink = if item.selected {
                        r.on_primary_container
                    } else {
                        r.on_surface
                    };
                    write(0.0, 0.0, with_alpha(ink, item.alpha));
                }
                // Fan number in the middle of its ring.
                let across = item.size.width.min(item.size.height);
                if let Some(s) = item.fan.filter(|s| !s.channel)
                    && across >= 22.0
                {
                    f.fill_text(Text {
                        content: (s.part + 1).to_string(),
                        position: item.centre,
                        color: with_alpha(r.on_surface_variant, 0.8 * item.alpha),
                        size: (across * 0.28).clamp(10.0, 18.0).into(),
                        align_x: iced::widget::text::Alignment::Center,
                        align_y: iced::alignment::Vertical::Center,
                        ..Text::default()
                    });
                }
            }
        })
    }

    /// The LEDs: calls `disc` with the centre (in the canvas), the radius
    /// and the colour of everything to fill, bottom first.
    fn leds(&self, bounds: Size, mut disc: impl FnMut(Point, f32, Color)) {
        let r = &self.roles;
        let rect = scene_rect(bounds);
        // Thin ring in the canvas colour around each LED: crisp dots on the
        // glow, whatever the effect.
        let ring = with_alpha(r.surface_container_lowest, 0.85);
        // The frame's colours are at full brightness (see `Frame::level`).
        let level = self.frame.map(std::convert::AsRef::as_ref);
        for (di, d) in self.scene.devices.iter().enumerate() {
            if self.hidden.contains(&d.info.key) {
                continue;
            }
            let a = self.appear.get(di).map_or(1.0, |ap| ap.alpha);
            let dim = self.dim.get(di).copied().unwrap_or(1.0);
            if a <= 0.001 {
                continue;
            }
            // LEDs of hidden fans are left out; each fan gets the LED size of
            // its own ring.
            let hidden_fans: Vec<std::ops::Range<usize>> = d
                .segments
                .iter()
                .filter(|s| self.hidden.contains(&s.key))
                .map(|s| s.leds.clone())
                .collect();
            let led_radius = |p: &Placement, n: usize| {
                // LED size adapts to density so keyboards and strips both read well.
                let area = p.w * rect.width * p.h * rect.height;
                ((area / n.max(1) as f32).sqrt() * 0.32).clamp(1.5, 7.0)
            };
            let body_r = led_radius(&d.placement, d.leds.len());
            let device_colors = level
                .and_then(|f| f.devices.iter().find(|x| x.id == d.info.id))
                .map(|x| x.colors.as_slice());
            let unlit = with_alpha(r.outline, 0.35);
            for (li, &(x, y)) in d.leds.iter().enumerate() {
                if hidden_fans.iter().any(|r| r.contains(&li)) {
                    continue;
                }
                let led_r = match d.segment_of_led(li) {
                    Some(s) => {
                        let s = &d.segments[s];
                        led_radius(&s.placement, s.leds.len()).min(5.5)
                    }
                    None => body_r,
                };
                let c = device_colors
                    .and_then(|cs| cs.get(li).copied())
                    .map_or(unlit, |c| to_iced(level.map_or(c, |f| f.shown(c)).dim(dim)));
                let centre = to_screen(&rect, x, y);
                if d.enabled && device_colors.is_some() {
                    // Glow.
                    disc(centre, led_r * 2.3, with_alpha(c, 0.2 * a));
                }
                disc(centre, led_r + 1.0, with_alpha(ring, a));
                disc(centre, led_r, with_alpha(c, a));
            }
        }
    }
}

/// An item as it is drawn.
struct Item<'a> {
    device: &'a SceneDevice,
    /// The fan or the channel of the device, when the item is one.
    fan: Option<&'a SceneSegment>,
    rotation: f32,
    selected: bool,
    sibling: bool,
    alpha: f32,
    /// Its rectangle before its turn, in pixels, drawn turned around its
    /// centre (any angle).
    centre: Point,
    size: Size,
    /// Its box on the canvas once turned, for the label under it.
    around: Rectangle,
}

/// The name of an item, on one line under it (never wrapped, never hidden
/// by the LEDs).
struct Name {
    content: String,
    at: Rectangle,
}

impl Name {
    /// Cut to the width of the item with an ellipsis, unless it is selected.
    /// None under a very narrow item (RAM sticks, small fans), nor under a
    /// fan still in its device: its number says enough, a name would cover
    /// the device's.
    fn of(item: &Item<'_>, canvas: Rectangle) -> Option<Self> {
        let info = &item.device.info;
        let name = match item.fan {
            Some(s) if !s.pinned => return None,
            Some(s) if s.channel => crate::i18n::t(&info.zones[s.zone].name).to_owned(),
            Some(s) => trf!("Ventilateur {}", s.part + 1),
            None if info.hardware_mode.is_some() => {
                let own = crate::i18n::t("effet matériel");
                format!("{} · {own}", info.display_name())
            }
            None => info.display_name().to_owned(),
        };
        let width = |text: &str| super::room::width_of(text, NAME_SIZE, iced::font::Weight::Normal);
        let mut content = name;
        let room = item.around.width;
        if !item.selected && width(&content) > room {
            let whole: Vec<char> = content.chars().collect();
            let mut kept = (whole.len() as f32 * room / width(&content)) as usize;
            loop {
                if kept < 5 {
                    return None;
                }
                let cut: String = whole[..kept].iter().collect();
                content = format!("{}…", cut.trim_end());
                if width(&content) <= room {
                    break;
                }
                kept -= 1;
            }
        }
        let size = Size::new(width(&content), NAME_SIZE * 1.3);
        // (An item at the edge: its name stays on the canvas.)
        let at = Point::new(
            (item.around.x + 2.0)
                .min(canvas.x + canvas.width - size.width - 6.0)
                .max(canvas.x + 6.0),
            (item.around.y + item.around.height + 3.0)
                .min(canvas.y + canvas.height - size.height - 3.0),
        );
        Some(Self {
            content,
            at: Rectangle::new(at, size),
        })
    }
}

/// The grid and the devices, and everything the mouse does on the canvas.
struct Devices<'a>(Rc<SetupCanvas<'a>>);

impl<'a> std::ops::Deref for Devices<'a> {
    type Target = SetupCanvas<'a>;

    fn deref(&self) -> &SetupCanvas<'a> {
        &self.0
    }
}

/// The LEDs, and the names over them.
struct Leds<'a>(Rc<SetupCanvas<'a>>);

/// (Lets every mouse event through to the canvas below.)
impl Widget<Message, Theme, Renderer> for Leds<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return;
        }
        // The software renderer draws again what changed, one place after
        // the other, each with all that lies there: hundreds of LEDs made a
        // dozen places of the canvas, and as many drawings of its glow. A
        // layer whose bounds change is one single place (4.7.3): by a hair,
        // with each frame.
        let frame = self.0.frame.filter(|_| light::software());
        let hair = frame.map_or(0.0, |f| (f.seq % 64) as f32 / 8192.0);
        renderer.with_layer(clip.expand(hair), |renderer| {
            self.0.leds(bounds.size(), |centre, radius, color| {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle {
                            x: bounds.x + centre.x - radius,
                            y: bounds.y + centre.y - radius,
                            width: radius * 2.0,
                            height: radius * 2.0,
                        },
                        border: Border {
                            radius: border::Radius::new(radius),
                            ..Border::default()
                        },
                        shadow: Shadow::default(),
                        // Where they are, not on the nearest pixels: evenly
                        // spaced, and smooth when they move.
                        snap: false,
                    },
                    color,
                );
            });
            renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
                let names = self.0.names(renderer, bounds.size());
                renderer.draw_geometry(names);
            });
        });
    }
}

impl canvas::Program<Message> for Devices<'_> {
    type State = DragState;

    fn update(
        &self,
        state: &mut DragState,
        event: &Event,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Option<canvas::Action<Message>> {
        let rect = scene_rect(bounds.size());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                if self.editable
                    && let Some((t, p)) = self.shown_selection()
                {
                    // Knob above the selected item: turn it.
                    if knob_pos(&rect, &p).1.distance(pos) <= HANDLE * 1.8 {
                        state.rotating = Some(t);
                        return Some(canvas::Action::capture());
                    }
                    // Corner handle: resize.
                    if handle_pos(&rect, &p).distance(pos) <= HANDLE * 1.8 {
                        state.resizing = Some(t);
                        return Some(canvas::Action::capture());
                    }
                }
                let (sx, sy) = to_scene(&rect, pos);
                let hit = self.scene.hit_test(sx, sy, self.hidden, self.selected);
                if let (true, Some(t)) = (self.editable, hit)
                    && let Some(p) = self.scene.placement_of(t)
                {
                    state.dragging = Some((t, Vector::new(sx - p.x, sy - p.y)));
                }
                Some(canvas::Action::publish(Message::CanvasSelect(hit)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.rotating.is_some() => {
                let t = state.rotating?;
                let pos = cursor.position_in(bounds).or_else(|| {
                    cursor
                        .position()
                        .map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
                })?;
                let (sx, sy) = to_scene(&rect, pos);
                let current = self.scene.placement_of(t)?;
                let angle = current.angle_towards(sx, sy);
                Some(canvas::Action::publish(Message::SetRotation(angle)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.resizing.is_some() => {
                let t = state.resizing?;
                let pos = cursor.position_in(bounds).or_else(|| {
                    cursor
                        .position()
                        .map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
                })?;
                let (sx, sy) = to_scene(&rect, pos);
                let current = self.scene.placement_of(t)?;
                // The opposite corner stays put, whatever the angle.
                let resized = current.resized_to(sx, sy);
                Some(canvas::Action::publish(Message::CanvasMove(t, resized)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let (t, offset) = state.dragging?;
                let pos = cursor.position_in(bounds).or_else(|| {
                    cursor
                        .position()
                        .map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
                })?;
                let (sx, sy) = to_scene(&rect, pos);
                let current = self.scene.placement_of(t)?;
                let moved = Placement {
                    x: sx - offset.x,
                    y: sy - offset.y,
                    ..current
                };
                Some(canvas::Action::publish(Message::CanvasMove(t, moved)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                // The angle is saved as it changes.
                if state.rotating.take().is_some() {
                    return Some(canvas::Action::capture());
                }
                let was_resizing = state.resizing.take().is_some();
                if state.dragging.take().is_none() && !was_resizing {
                    return None;
                }
                Some(canvas::Action::publish(Message::CanvasDragEnd).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &DragState,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: Cursor,
    ) -> Vec<Geometry> {
        let r = &self.roles;
        let rect = scene_rect(bounds.size());
        let unit = rect.height;

        let devices = self
            .cache
            .devices
            .draw(renderer, bounds.size(), |f: &mut CFrame| {
                // Dot grid (light enough to sit on the glow).
                let step = unit / 18.0;
                let dot = with_alpha(r.on_surface_variant, 0.16);
                let mut y = rect.y + step;
                while y < rect.y + rect.height - step * 0.5 {
                    let mut x = rect.x + step;
                    while x < rect.x + rect.width - step * 0.5 {
                        f.fill(&Path::circle(Point::new(x, y), 1.1), dot);
                        x += step;
                    }
                    y += step;
                }
                // The canvas is the screen (Screen Sync): a subtle frame.
                if self.screen_hint {
                    let inset = 6.0;
                    let frame_rect = Path::rounded_rectangle(
                        Point::new(rect.x + inset, rect.y + inset),
                        Size::new(rect.width - 2.0 * inset, rect.height - 2.0 * inset),
                        border::Radius::new(22.0),
                    );
                    f.stroke(
                        &frame_rect,
                        Stroke {
                            line_dash: canvas::LineDash {
                                segments: &[8.0, 6.0],
                                offset: 0,
                            },
                            ..Stroke::default()
                                .with_width(2.0)
                                .with_color(with_alpha(r.tertiary, 0.55))
                        },
                    );
                }
                for Item {
                    device: d,
                    fan,
                    rotation,
                    selected,
                    sibling,
                    alpha: a,
                    centre,
                    size,
                    ..
                } in self.items(rect)
                {
                    let tl = Point::new(-size.width * 0.5, -size.height * 0.5);
                    // Fans are round-cornered squares, devices and channels
                    // softer boxes.
                    let ring = fan.is_some_and(|s| !s.channel);
                    let radius = if ring {
                        size.width.min(size.height) * 0.42
                    } else {
                        (size.width.min(size.height) * 0.22).clamp(4.0, 20.0)
                    };
                    let body = Path::rounded_rectangle(tl, size, border::Radius::new(radius));
                    let fill = if !d.enabled || !d.info.controllable {
                        with_alpha(r.surface_container_high, 0.6)
                    } else if selected {
                        with_alpha(r.primary_container, 0.92)
                    } else if ring {
                        with_alpha(r.surface_container_highest, 0.95)
                    } else if fan.is_some() {
                        // A channel: lighter than its device, under its fans.
                        with_alpha(r.surface_container_highest, 0.70)
                    } else {
                        with_alpha(r.surface_container_high, 0.95)
                    };
                    let outline = if selected {
                        r.primary
                    } else if sibling {
                        with_alpha(r.primary, 0.6)
                    } else {
                        r.outline_variant
                    };
                    let outline_width = if selected {
                        2.5
                    } else if sibling {
                        1.5
                    } else {
                        1.0
                    };
                    f.with_save(|f| {
                        f.translate(Vector::new(centre.x, centre.y));
                        if rotation != 0.0 {
                            f.rotate(rotation.to_radians());
                        }
                        // Soft two-step shadow: lifts the item off the glow.
                        for (spread, alpha) in [(4.0f32, 0.10f32), (1.5, 0.18)] {
                            f.fill(
                                &Path::rounded_rectangle(
                                    Point::new(tl.x - spread, tl.y - spread + 2.0),
                                    Size::new(
                                        size.width + 2.0 * spread,
                                        size.height + 2.0 * spread,
                                    ),
                                    border::Radius::new(radius + spread),
                                ),
                                with_alpha(r.shadow, alpha * a),
                            );
                        }
                        f.fill(&body, with_alpha(fill, a));
                        // What the component looks like (4.0): socket and slots
                        // of a board, fans of a graphics card, ridges of a RAM
                        // stick, blades of a fan… under the LEDs, in ink.
                        let ink = if selected {
                            r.on_primary_container
                        } else {
                            r.on_surface_variant
                        };
                        silhouette(
                            f,
                            if fan.is_some_and(|s| !s.channel) {
                                Some(tuxrgb_core::DeviceKind::Cooler)
                            } else if fan.is_some() {
                                None
                            } else {
                                Some(d.info.kind)
                            },
                            tl,
                            size,
                            with_alpha(ink, 0.30 * a),
                            with_alpha(ink, 0.07 * a),
                        );
                        f.stroke(
                            &body,
                            Stroke::default()
                                .with_width(outline_width)
                                .with_color(with_alpha(outline, a)),
                        );
                    });
                }
            });

        // Selected item in edit mode: sampled areas, resize handle and knob.
        let Some((t, p)) = self.shown_selection() else {
            return vec![devices];
        };
        let mut edit = CFrame::new(renderer, bounds.size());
        if let Some(d) = self.scene.devices.get(t.device) {
            if self.screen_hint {
                let range = match t.segment.and_then(|s| d.segments.get(s)) {
                    Some(s) => s.leds.clone(),
                    None => 0..d.geometry.len(),
                };
                for g in d.geometry.get(range).unwrap_or_default() {
                    let tl = to_screen(&rect, g.x - g.rx.max(0.012), g.y - g.ry.max(0.02));
                    let br = to_screen(&rect, g.x + g.rx.max(0.012), g.y + g.ry.max(0.02));
                    edit.stroke(
                        &Path::rectangle(tl, Size::new(br.x - tl.x, br.y - tl.y)),
                        Stroke::default()
                            .with_width(1.0)
                            .with_color(with_alpha(r.tertiary, 0.45)),
                    );
                }
            }
            if self.editable {
                let h = handle_pos(&rect, &p);
                edit.fill(&Path::circle(h, HANDLE + 3.0), with_alpha(r.primary, 0.25));
                edit.fill(&Path::circle(h, HANDLE), r.primary);
                edit.fill(&Path::circle(h, HANDLE - 3.0), r.on_primary);
                // Rotation knob on its stem, above the item's top edge.
                let (top, knob) = knob_pos(&rect, &p);
                edit.stroke(
                    &Path::line(top, knob),
                    Stroke::default()
                        .with_width(2.0)
                        .with_color(with_alpha(r.primary, 0.7)),
                );
                edit.fill(
                    &Path::circle(knob, HANDLE + 3.0),
                    with_alpha(r.primary, 0.25),
                );
                edit.fill(&Path::circle(knob, HANDLE), r.primary);
                edit.stroke(
                    &Path::circle(knob, HANDLE - 3.0),
                    Stroke::default().with_width(1.5).with_color(r.on_primary),
                );
            }
        }
        vec![devices, edit.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &DragState,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> mouse::Interaction {
        if state.dragging.is_some() || state.rotating.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if state.resizing.is_some() {
            return mouse::Interaction::ResizingDiagonallyDown;
        }
        if self.editable
            && let Some(pos) = cursor.position_in(bounds)
        {
            let rect = scene_rect(bounds.size());
            if let Some((_, p)) = self.shown_selection() {
                if knob_pos(&rect, &p).1.distance(pos) <= HANDLE * 1.8 {
                    return mouse::Interaction::Grab;
                }
                if handle_pos(&rect, &p).distance(pos) <= HANDLE * 1.8 {
                    return mouse::Interaction::ResizingDiagonallyDown;
                }
            }
            let (sx, sy) = to_scene(&rect, pos);
            if self
                .scene
                .hit_test(sx, sy, self.hidden, self.selected)
                .is_some()
            {
                return mouse::Interaction::Grab;
            }
        }
        mouse::Interaction::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuxrgb_core::device::demo_devices;

    #[test]
    fn every_shown_led_is_drawn_and_hidden_ones_are_not() {
        let devices = demo_devices();
        let scene = Scene::build(&devices, &Default::default(), &Default::default());
        let cache = RigCache::default();
        let count = |hidden: &BTreeSet<DeviceKey>| {
            let canvas = SetupCanvas {
                scene: &scene,
                frame: None,
                roles: Roles::generate(
                    crate::theme::BREEZE_ACCENT,
                    true,
                    crate::config::SchemeVariant::Vibrant,
                ),
                selected: None,
                hidden,
                editable: false,
                screen_hint: false,
                cache: &cache,
                backdrop: None,
                appear: Vec::new(),
                dim: Vec::new(),
            };
            let size = Size::new(960.0, 540.0);
            let mut discs = 0;
            canvas.leds(size, |centre, radius, color| {
                assert!(Rectangle::with_size(size).contains(centre), "{centre:?}");
                assert!((1.5..=17.0).contains(&radius), "{radius}");
                assert!(color.a > 0.0);
                discs += 1;
            });
            discs
        };
        // No colours yet: a ring and a dot each, no glow.
        let all: usize = scene.devices.iter().map(|d| d.leds.len()).sum();
        assert!(all > 100, "{all}");
        assert_eq!(count(&BTreeSet::new()), all * 2);
        let first = &scene.devices[0];
        let hidden = BTreeSet::from([first.info.key.clone()]);
        assert_eq!(count(&hidden), (all - first.leds.len()) * 2);
    }
}
