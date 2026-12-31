//! Drawing a [`Scene3d`] with wgpu, with simple lit shading (ARCH_3D_001).
//!
//! [`Renderer3d::upload`] makes the vertex buffers of a scene and records their draws once, so it
//! is for a worker thread; only what changed since the previous upload is made again.
//! [`Renderer3d::draw`] then draws from any camera by writing one uniform and replaying the
//! recording, whatever the size of the board.
//!
//! Opaque surfaces are drawn first; translucent ones (the solder masks, see-through model
//! materials) follow and do not write depth.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use ticad_model::LayerId;
use ticad_render::Gpu;
use wgpu::util::DeviceExt;

use crate::camera::Camera;
use crate::extrude::Mesh;
use crate::models::{Finish, Transform};
use crate::scene::{Node, NodeKey, Scene3d};

/// The format of a [`Target3d`], as the 2D canvas's.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;

/// The colour of the laminate.
pub const BODY_COLOR: [f32; 4] = [0.36, 0.40, 0.22, 1.0];
/// Component surfaces and wire bonds with no material of their own.
const DEFAULT_COLOR: [f32; 4] = [0.6, 0.6, 0.6, 1.0];
/// The opacity of a solder mask is kept in this range, so that it reads as a coat over copper.
const MASK_ALPHA: (f32, f32) = (0.35, 0.75);

/// The colours of the board's parts: RGBA in `0.0..=1.0`.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub body: [f32; 4],
    /// Copper, mask, silkscreen and paste layers.
    pub layers: BTreeMap<LayerId, [f32; 4]>,
}

impl Palette {
    /// The colour of a node that takes it from its key.
    fn color(&self, key: NodeKey) -> [f32; 4] {
        match key {
            NodeKey::Body(_) => self.body,
            NodeKey::Layer(l) => {
                let [r, g, b, a] = self.layers.get(&l).copied().unwrap_or(DEFAULT_COLOR);
                let mask = l == LayerId::F_MASK || l == LayerId::B_MASK;
                [r, g, b, if mask { a.clamp(MASK_ALPHA.0, MASK_ALPHA.1) } else { 1.0 }]
            }
            NodeKey::Model(..) | NodeKey::WireBond(_) | NodeKey::Primitive(..) => DEFAULT_COLOR,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    at: [f32; 3],
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    /// Columns.
    mvp: [[f32; 4]; 4],
    light: [f32; 4],
}

/// What a node's buffers were made from: the same again means the same buffers.
struct Source {
    parts: Vec<Arc<Mesh>>,
    placement: Option<Transform>,
    finish: Option<Finish>,
    color: [f32; 4],
}

impl Source {
    fn of(node: &Node, color: [f32; 4]) -> Source {
        Source {
            parts: node.parts.values().cloned().collect(),
            placement: node.placement,
            finish: node.finish.clone(),
            color,
        }
    }

    fn same(&self, other: &Source) -> bool {
        let finish = |a: &Finish, b: &Finish| Arc::ptr_eq(&a.surface, &b.surface) && a.opacity == b.opacity;
        self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| Arc::ptr_eq(a, b))
            && self.placement == other.placement
            && self.color == other.color
            && match (&self.finish, &other.finish) {
                (Some(a), Some(b)) => finish(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
    }
}

struct NodeBuffers {
    source: Source,
    opaque: Option<(wgpu::Buffer, u32)>,
    translucent: Option<(wgpu::Buffer, u32)>,
    bounds: Option<([f64; 3], [f64; 3])>,
}

/// A scene resident on the GPU.
pub struct SceneBuffers {
    nodes: BTreeMap<NodeKey, Arc<NodeBuffers>>,
    bounds: Option<([f64; 3], [f64; 3])>,
    uniforms: wgpu::Buffer,
    draws: wgpu::RenderBundle,
    serial: u64,
    uploaded: usize,
}

impl SceneBuffers {
    /// Different for every upload.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// The lowest and highest corner of the scene, mm.
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        self.bounds
    }

    /// How many nodes this upload made buffers for; the rest were kept.
    pub fn uploaded_nodes(&self) -> usize {
        self.uploaded
    }
}

/// The pictures a view is drawn into, `size` pixels.
pub struct Target3d {
    size: (u32, u32),
    color: wgpu::Texture,
    view: wgpu::TextureView,
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl Target3d {
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The finished picture (RGBA8), sampleable and copyable.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.color
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

/// The pipelines. Shareable between threads.
pub struct Renderer3d {
    opaque: wgpu::RenderPipeline,
    translucent: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
}

const SHADER: &str = r#"
struct Uniforms {
    mvp: mat4x4<f32>,
    light: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs(@location(0) at: vec3<f32>, @location(1) color: vec4<f32>) -> Out {
    var out: Out;
    out.clip = u.mvp * vec4<f32>(at, 1.0);
    out.world = at;
    out.color = color;
    return out;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    // Faces are flat: the normal is that of the triangle, whichever side is seen.
    let n = normalize(cross(dpdx(in.world), dpdy(in.world)));
    let diffuse = abs(dot(n, u.light.xyz));
    return vec4<f32>(in.color.rgb * (0.35 + 0.65 * diffuse), in.color.a);
}
"#;

static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

impl Renderer3d {
    pub fn new(gpu: &Gpu) -> Renderer3d {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("3d"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d uniforms"),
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
            label: Some("3d"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
        let pipeline = |translucent: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("3d"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: translucent.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    front_face: wgpu::FrontFace::Ccw,
                    // A translucent sheet is coated once, on the side that is seen.
                    cull_mode: translucent.then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!translucent),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                multiview_mask: None,
                cache: None,
            })
        };
        Renderer3d { opaque: pipeline(false), translucent: pipeline(true), bind_layout }
    }

    /// The buffers of `scene` in `palette`'s colours, keeping those of `previous` that are
    /// still right. Board-sized: not for the UI thread.
    pub fn upload(&self, gpu: &Gpu, scene: &Scene3d, palette: &Palette, previous: Option<&SceneBuffers>) -> SceneBuffers {
        let mut uploaded = 0;
        let nodes: BTreeMap<NodeKey, Arc<NodeBuffers>> = scene
            .nodes()
            .iter()
            .map(|(&key, node)| {
                let source = Source::of(node, palette.color(key));
                let kept = previous.and_then(|p| p.nodes.get(&key)).filter(|n| n.source.same(&source));
                let buffers = kept.cloned().unwrap_or_else(|| {
                    uploaded += 1;
                    Arc::new(node_buffers(gpu, node, source))
                });
                (key, buffers)
            })
            .collect();

        let bounds = nodes.values().filter_map(|n| n.bounds).reduce(|(lo, hi), (a, b)| {
            (std::array::from_fn(|i| lo[i].min(a[i])), std::array::from_fn(|i| hi[i].max(b[i])))
        });
        let uniforms = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("3d uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d uniforms"),
            layout: &self.bind_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        let mut bundle = gpu.device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
            label: Some("3d"),
            color_formats: &[Some(FORMAT)],
            depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                format: DEPTH,
                depth_read_only: false,
                stencil_read_only: true,
            }),
            sample_count: SAMPLES,
            multiview: None,
        });
        bundle.set_bind_group(0, &bind, &[]);
        bundle.set_pipeline(&self.opaque);
        for (buffer, count) in nodes.values().filter_map(|n| n.opaque.as_ref()) {
            bundle.set_vertex_buffer(0, buffer.slice(..));
            bundle.draw(0..*count, 0..1);
        }
        bundle.set_pipeline(&self.translucent);
        for (buffer, count) in nodes.values().filter_map(|n| n.translucent.as_ref()) {
            bundle.set_vertex_buffer(0, buffer.slice(..));
            bundle.draw(0..*count, 0..1);
        }
        let draws = bundle.finish(&wgpu::RenderBundleDescriptor { label: Some("3d") });
        SceneBuffers {
            nodes,
            bounds,
            uniforms,
            draws,
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            uploaded,
        }
    }

    pub fn target(&self, gpu: &Gpu, width: u32, height: u32) -> Target3d {
        let size = (width.max(1), height.max(1));
        let texture = |label, format, samples, usage| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let drawn = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let color = texture(
            "3d",
            FORMAT,
            1,
            drawn | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let msaa = texture("3d msaa", FORMAT, SAMPLES, drawn);
        let depth = texture("3d depth", DEPTH, SAMPLES, drawn);
        Target3d {
            size,
            view: color.create_view(&Default::default()),
            msaa: msaa.create_view(&Default::default()),
            depth: depth.create_view(&Default::default()),
            color,
        }
    }

    /// Draws `scene` as `camera` sees it over `background`. With no scene the target is cleared.
    pub fn draw(&self, gpu: &Gpu, scene: Option<&SceneBuffers>, camera: &Camera, background: [f32; 3], target: &Target3d) {
        if let Some(scene) = scene {
            let size = (f64::from(target.size.0), f64::from(target.size.1));
            let at = camera.target_world();
            // The furthest corner of the scene from the target bounds the depth range.
            let radius = scene.bounds.map_or(1.0, |(lo, hi)| {
                (0..3).map(|i| (at[i] - lo[i]).abs().max((hi[i] - at[i]).abs()).powi(2)).sum::<f64>().sqrt()
            });
            let rows = camera.matrix(size, radius + 1.0);
            let [right, up, back] = camera.basis();
            // A lamp by the viewer's shoulder, so that every side seen is lit.
            let lamp: [f64; 3] = std::array::from_fn(|i| back[i] + 0.35 * up[i] + 0.25 * right[i]);
            let length = lamp.iter().map(|v| v * v).sum::<f64>().sqrt();
            let uniforms = Uniforms {
                mvp: std::array::from_fn(|c| std::array::from_fn(|r| rows[r][c] as f32)),
                light: [(lamp[0] / length) as f32, (lamp[1] / length) as f32, (lamp[2] / length) as f32, 0.0],
            };
            gpu.queue.write_buffer(&scene.uniforms, 0, bytemuck::bytes_of(&uniforms));
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.msaa,
                    depth_slice: None,
                    resolve_target: Some(&target.view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(background[0]),
                            g: f64::from(background[1]),
                            b: f64::from(background[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(scene) = scene {
                pass.execute_bundles([&scene.draws]);
            }
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

fn unorm(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The triangles of a node, placed and coloured, split into opaque and translucent.
fn node_buffers(gpu: &Gpu, node: &Node, source: Source) -> NodeBuffers {
    let mut opaque = Vec::new();
    let mut translucent = Vec::new();
    let mut bounds: Option<([f64; 3], [f64; 3])> = None;
    for mesh in node.parts.values() {
        for (t, corners) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let color = match &node.finish {
                Some(finish) => {
                    let material = finish.surface.triangle_materials.get(t).and_then(|&m| finish.surface.materials.get(m as usize));
                    let [r, g, b, a] = material.map_or(source.color, |m| {
                        [m.diffuse[0], m.diffuse[1], m.diffuse[2], 1.0 - m.transparency]
                    });
                    [r, g, b, a * finish.opacity]
                }
                None => source.color,
            };
            let color = unorm(color);
            if color[3] == 0 {
                continue;
            }
            let out: &mut Vec<Vertex> = if color[3] == 255 { &mut opaque } else { &mut translucent };
            let mut placed = corners.map(|i| {
                let p = mesh.positions[i as usize];
                match &node.placement {
                    Some(place) => place.apply(p.map(f64::from)),
                    None => p.map(f64::from),
                }
            });
            // A mirroring placement turns the winding over.
            if node.placement.is_some_and(|p| mirrors(&p)) {
                placed.swap(1, 2);
            }
            for p in placed {
                let (lo, hi) = bounds.get_or_insert((p, p));
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
                out.push(Vertex { at: p.map(|v| v as f32), color });
            }
        }
    }
    let buffer = |vertices: Vec<Vertex>| {
        (!vertices.is_empty()).then(|| {
            let made = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("3d node"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (made, vertices.len() as u32)
        })
    };
    NodeBuffers { opaque: buffer(opaque), translucent: buffer(translucent), bounds, source }
}

fn mirrors(t: &Transform) -> bool {
    let m = t.0;
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
        < 0.0
}
