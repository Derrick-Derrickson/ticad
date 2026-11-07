//! wgpu renderer: uploads a [`Scene`] once, renders any [`View`] offscreen.

use crate::scene::{Capsule, Scene, SceneLayer};
use crate::view::{Image, View};
use std::sync::Arc;
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MSAA: u32 = 4;
const U_STRIDE: u64 = 256;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LayerU {
    origin: [f32; 2],
    scale: [f32; 2],
    color: [f32; 4],
    hl_color: [f32; 4],
    px_mm: f32,
    hl_net: u32,
    dim_others: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TriVertex {
    p: [f32; 2],
    net: u32,
}

/// Shared GPU device + pipelines. Cheap to clone.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    inner: Arc<Pipelines>,
}

struct Pipelines {
    cap: wgpu::RenderPipeline,
    tri: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
}

struct GpuLayer {
    key: SceneLayer,
    caps: Option<(wgpu::Buffer, u32)>,
    tris: Option<(wgpu::Buffer, u32)>,
}

/// A scene resident on the GPU.
pub struct GpuScene {
    layers: Vec<GpuLayer>,
}

#[derive(Debug)]
pub struct GpuError(pub String);
impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "gpu: {}", self.0)
    }
}
impl std::error::Error for GpuError {}

impl Gpu {
    /// Create a headless device. `prefer` picks an adapter whose name contains the substring.
    pub fn new(prefer: Option<&str>) -> Result<Gpu, GpuError> {
        pollster::block_on(Self::new_async(prefer))
    }

    async fn new_async(prefer: Option<&str>) -> Result<Gpu, GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = match prefer {
            Some(name) => {
                let all = instance.enumerate_adapters(wgpu::Backends::all()).await;
                all.into_iter().find(|a| a.get_info().name.to_lowercase().contains(&name.to_lowercase()))
            }
            None => None,
        };
        let adapter = match adapter {
            Some(a) => a,
            None => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    force_fallback_adapter: false,
                    compatible_surface: None,
                    ..Default::default()
                })
                .await
                .map_err(|e| GpuError(format!("no adapter: {e}")))?,
        };
        let adapter_name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("ticad"),
                required_limits: wgpu::Limits { max_buffer_size: adapter.limits().max_buffer_size, ..wgpu::Limits::default() },
                ..Default::default()
            })
            .await
            .map_err(|e| GpuError(format!("device: {e}")))?;
        let inner = Arc::new(Pipelines::new(&device));
        Ok(Gpu { device, queue, adapter_name, inner })
    }

    /// Wrap an existing device (e.g. the UI's, which owns a window surface).
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: String) -> Gpu {
        let inner = Arc::new(Pipelines::new(&device));
        Gpu { device, queue, adapter_name, inner }
    }

    /// A render target that can be drawn into repeatedly and sampled (UI) or read back.
    pub fn target(&self, w: u32, h: u32) -> Target {
        let size = wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 };
        let msaa = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("msaa"),
            size,
            mip_level_count: 1,
            sample_count: MSAA,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let resolve = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("resolve"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let msaa_view = msaa.create_view(&Default::default());
        let view = resolve.create_view(&Default::default());
        Target { size: (size.width, size.height), _msaa: msaa, msaa_view, resolve, view }
    }

    pub fn upload(&self, scene: &Scene) -> GpuScene {
        let d = &self.device;
        let layers = scene
            .layers
            .iter()
            .map(|(k, g)| {
                let caps = (!g.caps.is_empty()).then(|| {
                    let b = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("caps"),
                        contents: bytemuck::cast_slice(&g.caps),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    (b, g.caps.len() as u32)
                });
                let tris = (!g.tris.is_empty()).then(|| {
                    let v: Vec<TriVertex> = g.tris.iter().zip(&g.tri_nets).map(|(p, n)| TriVertex { p: *p, net: *n }).collect();
                    let b = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("tris"),
                        contents: bytemuck::cast_slice(&v),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    (b, v.len() as u32)
                });
                GpuLayer { key: *k, caps, tris }
            })
            .collect();
        GpuScene { layers }
    }

    /// Render a view offscreen and read back RGBA8 pixels.
    pub fn render(&self, scene: &GpuScene, view: &View) -> Image {
        let t = self.target(view.px.0, view.px.1);
        self.draw(scene, view, &t);
        self.read(&t)
    }

    /// Encode and submit a draw of `view` into `target` (no readback).
    pub fn draw(&self, scene: &GpuScene, view: &View, target: &Target) {
        let d = &self.device;
        // Draw order: as given by the view (bottom first). Only layers present in both.
        let order: Vec<(usize, [f32; 4])> = view
            .layers
            .iter()
            .filter_map(|(k, c)| scene.layers.iter().position(|l| l.key == *k).map(|i| (i, *c)))
            .collect();
        let w = target.size.0;
        let px_mm = (view.size_mm.0 / w as f64) as f32;
        let origin = [(view.center_mm.0 - view.size_mm.0 / 2.0) as f32, (view.center_mm.1 - view.size_mm.1 / 2.0) as f32];
        let scale = [(2.0 / view.size_mm.0) as f32, (-2.0 / view.size_mm.1) as f32];
        let mut udata = vec![0u8; (order.len().max(1) as u64 * U_STRIDE) as usize];
        for (slot, (_, color)) in order.iter().enumerate() {
            let lu = LayerU {
                origin,
                scale,
                color: *color,
                hl_color: view.highlight_color,
                px_mm,
                hl_net: view.highlight_net,
                dim_others: view.dim_others,
                _pad: 0.0,
            };
            let off = slot * U_STRIDE as usize;
            udata[off..off + std::mem::size_of::<LayerU>()].copy_from_slice(bytemuck::bytes_of(&lu));
        }
        let ubuf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("layer uniforms"),
            contents: &udata,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.inner.bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &ubuf,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<LayerU>() as u64),
                }),
            }],
        });
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let bgc = view.background;
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("board"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&target.view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: bgc[0] as f64, g: bgc[1] as f64, b: bgc[2] as f64, a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for (slot, (li, _)) in order.iter().enumerate() {
                let l = &scene.layers[*li];
                pass.set_bind_group(0, &bg, &[(slot as u64 * U_STRIDE) as u32]);
                if let Some((buf, n)) = &l.tris {
                    pass.set_pipeline(&self.inner.tri);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*n, 0..1);
                }
                if let Some((buf, n)) = &l.caps {
                    pass.set_pipeline(&self.inner.cap);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..6, 0..*n);
                }
            }
        }
        self.queue.submit([enc.finish()]);
    }

    /// Read a target back to the CPU.
    pub fn read(&self, t: &Target) -> Image {
        read_texture(self, &t.resolve, t.size.0, t.size.1)
    }
}

/// Read back any RGBA8 texture with COPY_SRC usage.
pub fn read_texture(gpu: &Gpu, tex: &wgpu::Texture, w: u32, h: u32) -> Image {
    {
        let d = &gpu.device;
        let row = (w * 4).div_ceil(256) * 256;
        let out = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = d.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &out,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([enc.finish()]);
        let slice = out.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = d.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().expect("mapped range");
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let s = (y * row) as usize;
            px.extend_from_slice(&data[s..s + (w * 4) as usize]);
        }
        drop(data);
        out.unmap();
        Image { width: w, height: h, rgba: px }
    }
}

/// A persistent render target (MSAA + resolved, sampleable texture).
pub struct Target {
    pub size: (u32, u32),
    _msaa: wgpu::Texture,
    msaa_view: wgpu::TextureView,
    pub resolve: wgpu::Texture,
    /// Resolved colour view (RGBA8 unorm), sampleable.
    pub view: wgpu::TextureView,
}

impl Pipelines {
    fn new(d: &wgpu::Device) -> Pipelines {
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ticad shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<LayerU>() as u64),
                },
                count: None,
            }],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
        let target = [Some(wgpu::ColorTargetState { format: FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })];
        let ms = wgpu::MultisampleState { count: MSAA, mask: !0, alpha_to_coverage_enabled: false };
        let cap_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Uint32];
        let cap = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("capsules"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_cap"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Capsule>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &cap_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: ms,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_cap"),
                compilation_options: Default::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        });
        let tri_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Uint32];
        let tri = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("triangles"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_tri"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<TriVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &tri_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: ms,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_tri"),
                compilation_options: Default::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        });
        Pipelines { cap, tri, bgl }
    }
}
