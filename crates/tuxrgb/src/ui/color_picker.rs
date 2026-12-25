//! HSV colour picker drawn on a canvas: saturation/value pad + hue rail.

use crate::app::Message;
use crate::theme::{Roles, light, to_iced, with_alpha};
use iced::mouse::{self, Cursor};
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke, gradient};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, border};
use tuxrgb_core::Rgb;

pub struct ColorPicker {
    pub color: Rgb,
    pub roles: Roles,
}

#[derive(Default)]
pub struct PickerState {
    drag: Option<Area>,
    /// Hue kept separately so it survives fully desaturated colours.
    hue: Option<f32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Area {
    Pad,
    Hue,
}

const RAIL_W: f32 = 28.0;
const GAP: f32 = 12.0;
/// What the rail's handle needs on each side of the rail.
const RAIL_MARGIN: f32 = 4.0;
/// Half of the pad's handle, and half the height of the rail's.
const PAD_HANDLE: f32 = 11.5;
const RAIL_HANDLE: f32 = 6.0;
/// Hues of the rail, from red to red.
const HUES: usize = 6;

fn with_stops(
    gradient: gradient::Linear,
    stops: impl IntoIterator<Item = (f32, Color)>,
) -> gradient::Linear {
    stops
        .into_iter()
        .fold(gradient, |g, (at, color)| g.add_stop(at, color))
}

fn layout(b: Size) -> (Rectangle, Rectangle) {
    let pad = Rectangle {
        x: 0.0,
        y: 0.0,
        width: (b.width - RAIL_W - GAP - RAIL_MARGIN).max(10.0),
        height: b.height,
    };
    let rail = Rectangle {
        x: pad.width + GAP,
        y: 0.0,
        width: RAIL_W,
        height: b.height,
    };
    (pad, rail)
}

/// Where a handle is drawn: whole, even for a colour on the edge, where
/// every pure one is and where the canvas would cut it.
fn inside(at: f32, start: f32, length: f32, half: f32) -> f32 {
    at.min(start + length - half).max(start + half)
}

impl ColorPicker {
    fn hsv(&self, state: &PickerState) -> (f32, f32, f32) {
        let (h, s, v) = self.color.to_hsv();
        (
            state.hue.filter(|_| s < 0.02 || v < 0.02).unwrap_or(h),
            s,
            v,
        )
    }
}

impl canvas::Program<Message> for ColorPicker {
    type State = PickerState;

    fn update(
        &self,
        state: &mut PickerState,
        event: &Event,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Option<canvas::Action<Message>> {
        let (pad, rail) = layout(bounds.size());
        let pos = || {
            cursor
                .position()
                .map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                state.drag = if pad.contains(p) {
                    Some(Area::Pad)
                } else if rail.contains(p) {
                    Some(Area::Hue)
                } else {
                    None
                };
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.drag = None;
                return None;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.drag.is_some() => {}
            _ => return None,
        }
        let p = pos()?;
        let (h, s, v) = self.hsv(state);
        let new = match state.drag? {
            Area::Pad => {
                let s = ((p.x - pad.x) / pad.width).clamp(0.0, 1.0);
                let v = 1.0 - ((p.y - pad.y) / pad.height).clamp(0.0, 1.0);
                Rgb::from_hsv(h, s, v)
            }
            Area::Hue => {
                let h = ((p.y - rail.y) / rail.height).clamp(0.0, 0.999);
                state.hue = Some(h);
                Rgb::from_hsv(h, s.max(0.05), v.max(0.05))
            }
        };
        Some(canvas::Action::publish(Message::PickerChanged(new)).and_capture())
    }

    fn draw(
        &self,
        state: &PickerState,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: Cursor,
    ) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (pad, rail) = layout(bounds.size());
        let (h, s, v) = self.hsv(state);
        let radius = border::Radius::new(16.0);

        // Saturation (left→right) over the pure hue, then value (top→bottom).
        let pad_path = Path::rounded_rectangle(pad.position(), pad.size(), radius);
        let across = gradient::Linear::new(pad.position(), Point::new(pad.x + pad.width, pad.y));
        let down = gradient::Linear::new(pad.position(), Point::new(pad.x, pad.y + pad.height));
        let pure = to_iced(Rgb::from_hsv(h, 1.0, 1.0));
        f.fill(
            &pad_path,
            with_stops(across, light::ramp(Color::WHITE, pure)),
        );
        f.fill(&pad_path, with_stops(down, light::shadow_ramp()));
        // Hue rail.
        let hue = |i: usize| to_iced(Rgb::from_hsv((i as f32 / HUES as f32).min(0.999), 1.0, 1.0));
        let at = |i: usize| Point::new(rail.x, rail.y + rail.height * i as f32 / HUES as f32);
        let round = RAIL_W / 2.0;
        if light::software() {
            // One hue after the other: a gradient has eight stops at most.
            for i in 0..HUES {
                let ends = border::Radius {
                    top_left: if i == 0 { round } else { 0.0 },
                    top_right: if i == 0 { round } else { 0.0 },
                    bottom_right: if i == HUES - 1 { round } else { 0.0 },
                    bottom_left: if i == HUES - 1 { round } else { 0.0 },
                };
                // (One pixel under the next one: no seam between the two.)
                let under = if i == HUES - 1 { 0.0 } else { 1.0 };
                let part = Size::new(rail.width, at(i + 1).y - at(i).y + under);
                f.fill(
                    &Path::rounded_rectangle(at(i), part, ends),
                    with_stops(
                        gradient::Linear::new(at(i), at(i + 1)),
                        light::ramp(hue(i), hue(i + 1)),
                    ),
                );
            }
        } else {
            f.fill(
                &Path::rounded_rectangle(rail.position(), rail.size(), border::Radius::new(round)),
                with_stops(
                    gradient::Linear::new(at(0), at(HUES)),
                    (0..=HUES).map(|i| (i as f32 / HUES as f32, hue(i))),
                ),
            );
        }
        // Handles.
        let pad_handle = Point::new(
            inside(pad.x + s * pad.width, pad.x, pad.width, PAD_HANDLE),
            inside(
                pad.y + (1.0 - v) * pad.height,
                pad.y,
                pad.height,
                PAD_HANDLE,
            ),
        );
        f.fill(&Path::circle(pad_handle, 11.0), Color::WHITE);
        f.fill(&Path::circle(pad_handle, 8.0), to_iced(self.color));
        f.stroke(
            &Path::circle(pad_handle, 11.0),
            Stroke::default()
                .with_width(1.0)
                .with_color(with_alpha(Color::BLACK, 0.3)),
        );
        let hy = inside(rail.y + h * rail.height, rail.y, rail.height, RAIL_HANDLE);
        let knob = Path::rounded_rectangle(
            Point::new(rail.x - 3.0, hy - 5.0),
            Size::new(RAIL_W + 6.0, 10.0),
            border::Radius::new(5.0),
        );
        f.fill(&knob, self.roles.surface_container_lowest);
        f.stroke(
            &knob,
            Stroke::default()
                .with_width(2.0)
                .with_color(self.roles.on_surface),
        );
        vec![f.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &PickerState,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> mouse::Interaction {
        if state.drag.is_some() || cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}
