#![forbid(unsafe_code)]

//! GPU-resident Canvas DisplayList renderer (`NX-024`, `arquitectura/04_canvas.md`).
//! Batches `nex_ui_ir::DisplayList` rectangles, strokes, and anti-aliased TrueType glyphs
//! (via a bounded 512 KiB `R8Unorm` glyph texture atlas) into a single GPU draw call!

use crate::atlas::{GlyphAtlas, ATLAS_BUDGET_BYTES, ATLAS_HEIGHT, ATLAS_WIDTH};
use crate::GpuError;
use nex_ui_ir::{Color, DisplayList, DrawCmd, Rect};
use serde::{Deserialize, Serialize};
use std::sync::mpsc;

/// Batched textured 2D triangle shader (positions in NDC [-1, 1], atlas UV, RGBA color).
/// Solid rectangles sample the reserved 2x2 white texel (`cov = 1.0`), while text quads
/// sample their anti-aliased TrueType R8Unorm coverage — enabling 1 single draw call per frame.
pub const DISPLAY_LIST_WGSL: &str = r#"
@group(0) @binding(0) var atlas_tex: texture_2d<f32>;
@group(0) @binding(1) var atlas_samp: sampler;

struct VertexIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip_pos = vec4<f32>(v.pos, 0.0, 1.0);
    out.uv = v.uv;
    out.color = v.color;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let cov = textureSample(atlas_tex, atlas_samp, in.uv).r;
    return vec4<f32>(in.color.rgb, in.color.a * cov);
}
"#;

/// Packed 2D textured vertex (8 f32s = 32 bytes: x, y, u, v, r, g, b, a).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuadVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl QuadVertex {
    pub const STRIDE: u64 = 32;

    pub fn write_le_bytes(&self, out: &mut Vec<u8>) {
        for f in self.pos {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in self.uv {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in self.color {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuRenderStats {
    pub draw_calls: usize,
    pub vertex_count: usize,
    pub quad_count: usize,
    pub atlas_glyphs: usize,
    pub atlas_budget_bytes: usize,
    pub using_truetype: bool,
    pub width: u32,
    pub height: u32,
}

/// Shared GPU pipeline + bounded R8Unorm atlas texture + bind group used by both offscreen and swapchain renderers.
pub(crate) fn create_canvas_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::Texture, wgpu::BindGroup) {
    let atlas_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nex-glyph-atlas-r8"),
        size: wgpu::Extent3d {
            width: ATLAS_WIDTH,
            height: ATLAS_HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let atlas_view = atlas_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let atlas_samp = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("nex-glyph-atlas-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("nex-canvas-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("nex-canvas-bg"),
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&atlas_samp),
            },
        ],
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("nex-canvas-pl"),
        bind_group_layouts: &[&bgl],
        push_constant_ranges: &[],
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("nex-dl-shader"),
        source: wgpu::ShaderSource::Wgsl(DISPLAY_LIST_WGSL.into()),
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("nex-dl-pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: QuadVertex::STRIDE,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 8,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 16,
                        shader_location: 2,
                        format: wgpu::VertexFormat::Float32x4,
                    },
                ],
            }],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    });

    (pipeline, atlas_tex, bind_group)
}

pub(crate) fn upload_atlas_if_dirty(
    queue: &wgpu::Queue,
    atlas_tex: &wgpu::Texture,
    atlas: &mut GlyphAtlas,
) {
    if atlas.take_dirty() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: atlas_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            atlas.pixels(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ATLAS_WIDTH),
                rows_per_image: Some(ATLAS_HEIGHT),
            },
            wgpu::Extent3d {
                width: ATLAS_WIDTH,
                height: ATLAS_HEIGHT,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// Convenience wrapper batching a `DisplayList` using a fresh `GlyphAtlas`.
pub fn batch_display_list(dl: &DisplayList) -> Vec<QuadVertex> {
    let mut atlas = GlyphAtlas::new();
    batch_display_list_with_atlas(dl, &mut atlas)
}

/// Converts a `DisplayList` into a single batched GPU triangle list (solid quads + TrueType glyphs = 1 draw call).
pub fn batch_display_list_with_atlas(dl: &DisplayList, atlas: &mut GlyphAtlas) -> Vec<QuadVertex> {
    let mut verts = Vec::with_capacity(dl.commands.len() * 6);
    let w = dl.width.max(1.0);
    let h = dl.height.max(1.0);
    let solid = GlyphAtlas::solid_uv();

    for cmd in &dl.commands {
        match cmd {
            DrawCmd::FillRect { rect, color } => push_textured_rect(
                &mut verts,
                *rect,
                [solid[0], solid[1], solid[0], solid[1]],
                *color,
                w,
                h,
            ),
            DrawCmd::StrokeRect {
                rect,
                color,
                thickness,
            } => {
                let t = thickness.max(1.0);
                let uv = [solid[0], solid[1], solid[0], solid[1]];
                push_textured_rect(
                    &mut verts,
                    Rect {
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: t,
                    },
                    uv,
                    *color,
                    w,
                    h,
                );
                push_textured_rect(
                    &mut verts,
                    Rect {
                        x: rect.x,
                        y: rect.y + rect.h - t,
                        w: rect.w,
                        h: t,
                    },
                    uv,
                    *color,
                    w,
                    h,
                );
                push_textured_rect(
                    &mut verts,
                    Rect {
                        x: rect.x,
                        y: rect.y,
                        w: t,
                        h: rect.h,
                    },
                    uv,
                    *color,
                    w,
                    h,
                );
                push_textured_rect(
                    &mut verts,
                    Rect {
                        x: rect.x + rect.w - t,
                        y: rect.y,
                        w: t,
                        h: rect.h,
                    },
                    uv,
                    *color,
                    w,
                    h,
                );
            }
            DrawCmd::DrawText {
                x,
                y,
                text,
                color,
                scale,
            } => {
                let mut cx = *x;
                for ch in text.chars() {
                    let g = atlas.get_or_rasterize(ch, *scale);
                    if g.width > 0.0 && g.height > 0.0 {
                        push_textured_rect(
                            &mut verts,
                            Rect {
                                x: cx + g.x_offset,
                                y: *y + g.y_offset,
                                w: g.width,
                                h: g.height,
                            },
                            [g.u0, g.v0, g.u1, g.v1],
                            *color,
                            w,
                            h,
                        );
                    }
                    cx += g.advance;
                    if cx >= w {
                        break;
                    }
                }
            }
            DrawCmd::PushClip { .. } | DrawCmd::PopClip => {}
        }
    }
    verts
}

fn push_textured_rect(
    verts: &mut Vec<QuadVertex>,
    r: Rect,
    uv: [f32; 4],
    c: Color,
    vp_w: f32,
    vp_h: f32,
) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let x0 = (r.x / vp_w) * 2.0 - 1.0;
    let x1 = ((r.x + r.w) / vp_w) * 2.0 - 1.0;
    let y0 = 1.0 - (r.y / vp_h) * 2.0;
    let y1 = 1.0 - ((r.y + r.h) / vp_h) * 2.0;
    let col = [
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        c.a as f32 / 255.0,
    ];
    let tl = QuadVertex {
        pos: [x0, y0],
        uv: [uv[0], uv[1]],
        color: col,
    };
    let tr = QuadVertex {
        pos: [x1, y0],
        uv: [uv[2], uv[1]],
        color: col,
    };
    let bl = QuadVertex {
        pos: [x0, y1],
        uv: [uv[0], uv[3]],
        color: col,
    };
    let br = QuadVertex {
        pos: [x1, y1],
        uv: [uv[2], uv[3]],
        color: col,
    };
    verts.extend_from_slice(&[tl, bl, tr, tr, bl, br]);
}

/// Renders a `DisplayList` into an offscreen RGBA8 GPU texture via a single batched draw call
/// using the bounded R8Unorm TrueType glyph texture atlas.
pub fn render_display_list_offscreen(
    dl: &DisplayList,
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, GpuRenderStats), GpuError> {
    pollster::block_on(render_offscreen_async(dl, width, height))
}

async fn render_offscreen_async(
    dl: &DisplayList,
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, GpuRenderStats), GpuError> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .await
        .ok_or(GpuError::AdapterUnavailable)?;

    let (device, queue) = adapter
        .request_device(
            &wgpu::DeviceDescriptor {
                label: Some("nex-gpu-canvas-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        )
        .await
        .map_err(|e| GpuError::DeviceCreation(e.to_string()))?;

    let mut atlas = GlyphAtlas::new();
    let verts = batch_display_list_with_atlas(dl, &mut atlas);
    let mut vbytes = Vec::with_capacity(verts.len() * (QuadVertex::STRIDE as usize));
    for v in &verts {
        v.write_le_bytes(&mut vbytes);
    }

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let (pipeline, atlas_tex, bind_group) = create_canvas_pipeline(&device, format);
    upload_atlas_if_dirty(&queue, &atlas_tex, &mut atlas);

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nex-offscreen-target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nex-vbuf"),
        size: (vbytes.len().max(QuadVertex::STRIDE as usize)) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if !vbytes.is_empty() {
        queue.write_buffer(&vbuf, 0, &vbytes);
    }

    // Align bytes_per_row to 256 as required by WebGPU/wgpu
    let unpadded_bpr = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bpr = unpadded_bpr.div_ceil(align) * align;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nex-dl-staging"),
        size: (padded_bpr * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("nex-dl-enc"),
    });
    {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nex-dl-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        if !verts.is_empty() {
            rpass.set_pipeline(&pipeline);
            rpass.set_bind_group(0, &bind_group, &[]);
            rpass.set_vertex_buffer(0, vbuf.slice(..));
            rpass.draw(0..verts.len() as u32, 0..1);
        }
    }
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| GpuError::BufferReadback(e.to_string()))?
        .map_err(|e| GpuError::BufferReadback(e.to_string()))?;

    let mapped = slice.get_mapped_range();
    let mut pixels = Vec::with_capacity((unpadded_bpr * height) as usize);
    for row in 0..height as usize {
        let start = row * (padded_bpr as usize);
        let end = start + (unpadded_bpr as usize);
        pixels.extend_from_slice(&mapped[start..end]);
    }
    drop(mapped);
    staging.unmap();

    let stats = GpuRenderStats {
        draw_calls: usize::from(!verts.is_empty()),
        vertex_count: verts.len(),
        quad_count: verts.len() / 6,
        atlas_glyphs: atlas.glyph_count(),
        atlas_budget_bytes: ATLAS_BUDGET_BYTES,
        using_truetype: atlas.using_truetype(),
        width,
        height,
    };
    Ok((pixels, stats))
}
