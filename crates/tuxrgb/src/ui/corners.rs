//! Rounded window corners (TuxRGB 4.7), like the windows of KDE Plasma.
//!
//! With TuxRGB's own title bar the desktop draws no frame around the
//! window, whose corners were square. The window is now opened
//! transparent and, once everything is drawn – pages, dialogs,
//! transitions, the glass backdrop –, a last layer cuts the four corners
//! out on the GPU: what lies outside the rounded outline is erased, made
//! transparent, whatever drew there.
//!
//! Only where it shows as meant: the GPU renderer (the software one hands
//! the compositor an opaque window), a surface whose transparency the
//! compositor uses – iced logs the mode it chose, [`AlphaWatch`] reads it
//! – and a window that is not maximised. Anywhere else the corners stay
//! square, never black.

use iced::wgpu;
use iced::widget::shader::{self, Viewport};
use iced::{Element, Length, Rectangle, mouse};
use std::sync::atomic::{AtomicU8, Ordering};

/// Corner radius, in logical pixels: the one of Breeze, KDE Plasma 6's
/// window decoration.
pub const RADIUS: f32 = 5.0;

const UNKNOWN: u8 = 0;
const ALPHA: u8 = 1;
const OPAQUE: u8 = 2;

/// What iced chose for the window surface (see [`note_iced_log`]).
static SURFACE: AtomicU8 = AtomicU8::new(UNKNOWN);

/// The compositor blends the window surface with what lies under it: iced
/// picked a premultiplied or postmultiplied alpha mode when it created its
/// GPU compositor. Unknown (software rendering, no log line) counts as no.
pub fn surface_has_alpha() -> bool {
    SURFACE.load(Ordering::Relaxed) == ALPHA
}

/// Reads iced's "Selected format: … with alpha mode: …" (`iced_wgpu`),
/// logged each time its GPU compositor is created, before the first frame
/// of the window is drawn.
pub fn note_iced_log(message: &str) {
    let Some(mode) = message.split("alpha mode:").nth(1) else {
        return;
    };
    let mode = mode.trim();
    let alpha = mode.starts_with("PreMultiplied") || mode.starts_with("PostMultiplied");
    let previous = SURFACE.swap(if alpha { ALPHA } else { OPAQUE }, Ordering::Relaxed);
    if previous == UNKNOWN {
        tracing::info!(mode, "window surface alpha mode");
    }
}

/// A logging layer that only listens to `iced_wgpu` (see
/// [`note_iced_log`]); the messages still go to the log as before.
pub struct AlphaWatch;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for AlphaWatch {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        struct Message(String);
        impl tracing::field::Visit for Message {
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                if field.name() == "message" {
                    value.clone_into(&mut self.0);
                }
            }
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                }
            }
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        note_iced_log(&message.0);
    }
}

/// The filter of [`AlphaWatch`]: `iced_wgpu`'s information messages only,
/// so the `log` records of everything else stay as cheap as before.
pub fn alpha_watch_filter() -> tracing_subscriber::filter::Targets {
    tracing_subscriber::filter::Targets::new().with_target("iced_wgpu", tracing::Level::INFO)
}

/// The last layer of the window: erases its four corners outside a
/// rounded outline of `radius` logical pixels. Lets every mouse event
/// through.
pub fn mask<'a, Message: 'a>(radius: f32) -> Element<'a, Message> {
    iced::widget::shader(Mask { radius })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[derive(Debug, Clone, Copy)]
struct Mask {
    radius: f32,
}

impl<Message> shader::Program<Message> for Mask {
    type State = ();
    type Primitive = MaskPrimitive;

    fn draw(&self, _state: &(), _cursor: mouse::Cursor, bounds: Rectangle) -> MaskPrimitive {
        MaskPrimitive {
            radius: self.radius,
            bounds,
        }
    }
}

#[derive(Debug)]
pub struct MaskPrimitive {
    radius: f32,
    bounds: Rectangle,
}

/// Window rectangle and radius in physical pixels, and whether the surface
/// holds linear light (an sRGB format), as the shader reads them
/// (`vec4` × 2).
fn uniforms(bounds: Rectangle, radius: f32, scale: f32, srgb: bool) -> [f32; 8] {
    let b = bounds * scale;
    // Never more than half the window (a tiny window stays a rounded
    // rectangle, not a broken shape).
    let r = (radius * scale)
        .min(b.width * 0.5)
        .min(b.height * 0.5)
        .max(0.0);
    let srgb = if srgb { 1.0 } else { 0.0 };
    [b.x, b.y, b.width, b.height, r, srgb, 0.0, 0.0]
}

impl shader::Primitive for MaskPrimitive {
    type Pipeline = MaskPipeline;

    fn prepare(
        &self,
        pipeline: &mut MaskPipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let values = uniforms(
            self.bounds,
            self.radius,
            viewport.scale_factor(),
            pipeline.srgb,
        );
        if values != pipeline.written {
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            queue.write_buffer(&pipeline.uniforms, 0, &bytes);
            pipeline.written = values;
        }
    }

    fn draw(&self, pipeline: &MaskPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if pipeline.written[4] < 0.5 {
            return true;
        }
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.bind_group, &[]);
        // Four corner squares, two triangles each.
        pass.draw(0..24, 0..1);
        true
    }
}

pub struct MaskPipeline {
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    srgb: bool,
    /// Last values written to `uniforms` (written again only on a change).
    written: [f32; 8],
}

/// Corner squares of `radius + 1` pixels; in each, how much of the pixel is
/// kept: the inside of the rounded rectangle, one pixel of antialiasing.
/// What is there is multiplied by it, colour and alpha alike (the surface is
/// premultiplied).
///
/// Compositors blend the values as they are stored, sRGB. On an sRGB format
/// the GPU multiplies linear light instead: the colour factor is converted,
/// or the edge pixels would come out too bright.
const SHADER: &str = r#"
struct Mask {
    rect: vec4<f32>,
    radius: vec4<f32>,
};
@group(0) @binding(0) var<uniform> mask: Mask;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = index / 6u;
    let v = index % 6u;
    var uv = vec2<f32>(0.0, 0.0);
    if (v == 1u || v == 4u) { uv = vec2<f32>(1.0, 0.0); }
    if (v == 2u || v == 3u) { uv = vec2<f32>(0.0, 1.0); }
    if (v == 5u) { uv = vec2<f32>(1.0, 1.0); }
    let size = mask.radius.x + 1.0;
    let w = mask.rect.z;
    let h = mask.rect.w;
    var origin = vec2<f32>(0.0, 0.0);
    if (corner == 1u || corner == 3u) { origin.x = w - size; }
    if (corner >= 2u) { origin.y = h - size; }
    let p = origin + uv * size;
    // The viewport is the window: clip space spans it.
    return vec4<f32>(p.x / w * 2.0 - 1.0, 1.0 - p.y / h * 2.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let r = mask.radius.x;
    let half = mask.rect.zw * 0.5;
    let p = position.xy - mask.rect.xy;
    let q = abs(p - half) - (half - vec2<f32>(r, r));
    let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
    let keep = clamp(0.5 - d, 0.0, 1.0);
    var light = keep;
    if (mask.radius.y > 0.5) {
        light = select(pow((keep + 0.055) / 1.055, 2.4), keep / 12.92, keep <= 0.04045);
    }
    return vec4<f32>(light, light, light, keep);
}
"#;

impl shader::Pipeline for MaskPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tuxrgb-corners"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tuxrgb-corners"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tuxrgb-corners"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tuxrgb-corners"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tuxrgb-corners"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        // Erase only: destination × what the shader keeps.
        let keep = |dst_factor| wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tuxrgb-corners"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: keep(wgpu::BlendFactor::Src),
                        alpha: keep(wgpu::BlendFactor::SrcAlpha),
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Self {
            pipeline,
            uniforms,
            bind_group,
            srgb: format.is_srgb(),
            written: [0.0; 8],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alpha_mode_comes_from_iceds_log_line() {
        SURFACE.store(UNKNOWN, Ordering::Relaxed);
        note_iced_log("Available alpha modes: [Opaque, PreMultiplied]");
        assert!(!surface_has_alpha(), "not the selection line");
        note_iced_log("Selected format: Bgra8UnormSrgb with alpha mode: PreMultiplied");
        assert!(surface_has_alpha());
        note_iced_log("Selected format: Bgra8UnormSrgb with alpha mode: Opaque");
        assert!(!surface_has_alpha(), "an opaque surface: square corners");
        note_iced_log("Selected format: Rgba8Unorm with alpha mode: PostMultiplied");
        assert!(surface_has_alpha());
        note_iced_log("Selected format: Rgba8Unorm with alpha mode: Auto");
        assert!(!surface_has_alpha());
        SURFACE.store(UNKNOWN, Ordering::Relaxed);
    }

    #[test]
    fn the_radius_follows_the_scale_and_fits_the_window() {
        let window = Rectangle::new(iced::Point::ORIGIN, iced::Size::new(1000.0, 700.0));
        let u = uniforms(window, RADIUS, 1.5, true);
        assert_eq!(&u[..4], &[0.0, 0.0, 1500.0, 1050.0]);
        assert_eq!(&u[4..6], &[RADIUS * 1.5, 1.0]);
        let tiny = Rectangle::new(iced::Point::ORIGIN, iced::Size::new(8.0, 4.0));
        assert_eq!(uniforms(tiny, RADIUS, 1.0, false)[4..6], [2.0, 0.0]);
    }
}
