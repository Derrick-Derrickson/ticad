//! wgpu renderer: uploads a [`Scene`] once, renders any [`View`] offscreen.

use crate::classes::ClassUniform;
use crate::nets::GpuNetTable;
use crate::scene::{Capsule, Scene, SceneLayer};
use crate::view::{Image, View};
use std::sync::{Arc, OnceLock};
pub use ticad_gpu::{
    BASELINE_FEATURES, DeviceInfo, DeviceKind, baseline_device_descriptor, baseline_limits, checked_features, checked_limits,
};
use wgpu::util::DeviceExt;

/// Why the last automatic selection fell back to the software adapter after a hardware adapter
/// failed to create a device, if any.
pub fn fallback_reason() -> Option<String> {
    ticad_gpu::device::fallback_reason()
}

pub(crate) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const U_STRIDE: u64 = 512;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct LayerU {
    pub(crate) origin: [f32; 2],
    pub(crate) scale: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) hl_color: [f32; 4],
    pub(crate) px_mm: f32,
    pub(crate) has_highlight: u32,
    pub(crate) dim_intensity: f32,
    pub(crate) aa_mode: u32,
    pub(crate) classes: [ClassUniform; 16],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct CompU {
    pub(crate) uv_offset: [f32; 2],
    pub(crate) uv_scale: [f32; 2],
    pub(crate) tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct TriVertex {
    pub(crate) p: [f32; 2],
    pub(crate) net: u32,
    pub(crate) class: u32,
}

/// Shared GPU device + pipelines. Cheap to clone.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    /// The adapter behind `device`, when known (devices wrapped with `from_device`), so the
    /// compute pool can find the other physical GPUs.
    pub adapter_info: Option<wgpu::AdapterInfo>,
    pub device_info: DeviceInfo,
    kind: DeviceKind,
    inner: Arc<Pipelines>,
}

struct Pipelines {
    cap_1x: wgpu::RenderPipeline,
    tri_1x: wgpu::RenderPipeline,
    cap_4x: wgpu::RenderPipeline,
    tri_4x: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    _empty_net_tex: wgpu::Texture,
    empty_net_view: wgpu::TextureView,
    comp: wgpu::RenderPipeline,
    comp_bgl: wgpu::BindGroupLayout,
    comp_sampler: wgpu::Sampler,
}

impl Pipelines {
    fn cap(&self, sample_count: u32) -> &wgpu::RenderPipeline {
        if sample_count > 1 { &self.cap_4x } else { &self.cap_1x }
    }

    fn tri(&self, sample_count: u32) -> &wgpu::RenderPipeline {
        if sample_count > 1 { &self.tri_4x } else { &self.tri_1x }
    }
}

struct GpuLayer {
    key: SceneLayer,
    generation: u64,
    caps: Option<(wgpu::Buffer, u32)>,
    outline_caps: Option<(wgpu::Buffer, u32)>,
    tris: Option<(wgpu::Buffer, u32)>,
    classes_present: u32,
    outline_classes_present: u32,
    tiles: Vec<crate::cull::Tile>,
}

use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SCENE_GEN: AtomicU64 = AtomicU64::new(1);
static NEXT_LAYER_GEN: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_layer_gen() -> u64 {
    NEXT_LAYER_GEN.fetch_add(1, Ordering::Relaxed)
}

/// A scene resident on the GPU.
pub struct GpuScene {
    pub(crate) generation: u64,
    pub(crate) last_rev: Option<u64>,
    layers: Vec<GpuLayer>,
}

impl GpuScene {
    /// Monotonic generation counter, incremented whenever layers are uploaded or modified.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Per-layer generation counters in scene order.
    pub fn layer_generations(&self) -> Vec<u64> {
        self.layers.iter().map(|l| l.generation).collect()
    }

    /// An empty GPU scene ready to be populated incrementally.
    pub fn empty() -> Self {
        Self { generation: NEXT_SCENE_GEN.fetch_add(1, Ordering::Relaxed), last_rev: None, layers: Vec::new() }
    }

    pub(crate) fn layer_index(&self, key: SceneLayer) -> Option<usize> {
        self.layers.iter().position(|l| l.key == key)
    }

    pub(crate) fn layer_has_geom(&self, idx: usize) -> bool {
        let l = &self.layers[idx];
        l.caps.is_some() || l.tris.is_some() || l.outline_caps.is_some()
    }

    pub(crate) fn layer_classes_present(&self, idx: usize) -> u32 {
        self.layers[idx].classes_present
    }

    pub(crate) fn layer_generation(&self, idx: usize) -> u64 {
        self.layers[idx].generation
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_layer(
        &mut self,
        key: SceneLayer,
        caps: Option<(wgpu::Buffer, u32)>,
        outline_caps: Option<(wgpu::Buffer, u32)>,
        tris: Option<(wgpu::Buffer, u32)>,
        classes_present: u32,
        outline_classes_present: u32,
        tiles: Vec<crate::cull::Tile>,
    ) {
        let layer_gen = next_layer_gen();
        if let Some(pos) = self.layer_index(key) {
            if caps.is_none() && tris.is_none() && outline_caps.is_none() {
                self.layers.remove(pos);
            } else {
                self.layers[pos].caps = caps;
                self.layers[pos].outline_caps = outline_caps;
                self.layers[pos].tris = tris;
                self.layers[pos].classes_present = classes_present;
                self.layers[pos].outline_classes_present = outline_classes_present;
                self.layers[pos].tiles = tiles;
                self.layers[pos].generation = layer_gen;
            }
        } else if caps.is_some() || tris.is_some() || outline_caps.is_some() {
            self.layers.push(GpuLayer {
                key,
                generation: layer_gen,
                caps,
                outline_caps,
                tris,
                classes_present,
                outline_classes_present,
                tiles,
            });
        }
        self.generation = NEXT_SCENE_GEN.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn retain_layers(&mut self, keep: &std::collections::BTreeSet<SceneLayer>) {
        let before = self.layers.len();
        self.layers.retain(|l| keep.contains(&l.key));
        if self.layers.len() != before {
            self.generation = NEXT_SCENE_GEN.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[derive(Debug)]
pub struct GpuError(pub String);
impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "gpu: {}", self.0)
    }
}
impl std::error::Error for GpuError {}

/// Summary of an available hardware GPU adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardwareAdapter {
    pub name: String,
    pub physical_key: String,
    pub discrete: bool,
}

/// All unique hardware GPU adapters available on this machine.
pub fn hardware_adapters() -> Vec<HardwareAdapter> {
    ticad_gpu::device::enumerate_unique()
        .into_iter()
        .map(|a| a.get_info())
        .filter(|i| ticad_gpu::device::kind_of(i) == DeviceKind::Hardware)
        .map(|i| HardwareAdapter {
            physical_key: ticad_gpu::device::physical_key(&i),
            name: i.name,
            discrete: i.device_type == wgpu::DeviceType::DiscreteGpu,
        })
        .collect()
}

impl Gpu {
    /// Create a headless device. `prefer` picks an adapter whose name contains the substring.
    pub fn new(prefer: Option<&str>) -> Result<Gpu, GpuError> {
        use ticad_gpu::device;
        let sel = device::select(prefer).map_err(|e| GpuError(e.to_string()))?;
        let adapter = sel.adapter.get_info();
        let (device, queue, info) = device::open_selection(sel, prefer.is_none()).map_err(|e| GpuError(e.to_string()))?;
        // After a fallback to software the device is not on `adapter`; then it is not recorded.
        let adapter_info = (info.kind == device::kind_of(&adapter)).then_some(adapter);
        let kind = info.kind;
        ticad_platform::crash::set_gpu(&info.summary());
        let name = info.name.clone();
        let inner = Arc::new(Pipelines::new(&device));
        Ok(Gpu { device, queue, adapter_name: name, adapter_info, device_info: info, kind, inner })
    }

    /// Whether this renders on hardware or on the software (CPU) adapter.
    pub fn kind(&self) -> DeviceKind {
        self.kind
    }

    /// One-line adapter, driver, and graphics API summary for start-up and `--version --verbose`.
    pub fn startup_summary(&self) -> String {
        format!("gpu: {}", self.device_info.summary())
    }

    /// Wrap an existing device (e.g. the UI's, which owns a window surface).
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue, info: &wgpu::AdapterInfo) -> Gpu {
        let inner = Arc::new(Pipelines::new(&device));
        let device_info = DeviceInfo::from_adapter_info(info);
        ticad_platform::crash::set_gpu(&device_info.summary());
        let kind = device_info.kind;
        Gpu { device, queue, adapter_name: info.name.clone(), adapter_info: Some(info.clone()), device_info, kind, inner }
    }

    /// Wrap an existing device and its adapter, so the real graphics API version is reported.
    pub fn from_adapter(device: wgpu::Device, queue: wgpu::Queue, adapter: &wgpu::Adapter) -> Gpu {
        let info = adapter.get_info();
        let inner = Arc::new(Pipelines::new(&device));
        let device_info = DeviceInfo::from_adapter(adapter);
        ticad_platform::crash::set_gpu(&device_info.summary());
        let kind = device_info.kind;
        Gpu { device, queue, adapter_name: info.name.clone(), adapter_info: Some(info), device_info, kind, inner }
    }

    /// A render target that can be drawn into repeatedly and sampled (UI) or read back.
    pub fn target(&self, w: u32, h: u32) -> Target {
        let size = wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 };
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
        let view = resolve.create_view(&Default::default());
        Target { size: (size.width, size.height), msaa: OnceLock::new(), resolve, view }
    }

    pub fn upload(&self, scene: &Scene) -> GpuScene {
        let d = &self.device;
        let layers = scene
            .layers
            .iter()
            .map(|(k, g)| {
                let built_tiles;
                let tile_idx = if g.tiles.tiles.is_empty() && (!g.caps.is_empty() || !g.tris.is_empty()) {
                    built_tiles = crate::cull::TileIndex::build(g);
                    &built_tiles
                } else {
                    &g.tiles
                };
                let caps = (!g.caps.is_empty()).then(|| {
                    let ordered: Vec<Capsule> = tile_idx.cap_order.iter().map(|&i| g.caps[i as usize]).collect();
                    let b = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("caps"),
                        contents: bytemuck::cast_slice(&ordered),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    (b, ordered.len() as u32)
                });
                let outline_caps = (!g.outline_caps.is_empty()).then(|| {
                    let b = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("outline_caps"),
                        contents: bytemuck::cast_slice(&g.outline_caps),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    (b, g.outline_caps.len() as u32)
                });
                let tris = (!g.tris.is_empty()).then(|| {
                    let mut v: Vec<TriVertex> = Vec::with_capacity(tile_idx.tri_order.len() * 3);
                    for &t_i in &tile_idx.tri_order {
                        let base = (t_i as usize) * 3;
                        for k in 0..3 {
                            v.push(TriVertex {
                                p: g.tris[base + k],
                                net: g.tri_nets[base + k],
                                class: g.tri_classes[base + k],
                            });
                        }
                    }
                    let b = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("tris"),
                        contents: bytemuck::cast_slice(&v),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    (b, v.len() as u32)
                });
                GpuLayer {
                    key: *k,
                    generation: next_layer_gen(),
                    caps,
                    outline_caps,
                    tris,
                    classes_present: g.classes_present,
                    outline_classes_present: g.outline_classes_present,
                    tiles: tile_idx.tiles.clone(),
                }
            })
            .collect();
        GpuScene { generation: NEXT_SCENE_GEN.fetch_add(1, Ordering::Relaxed), last_rev: scene.last_rev, layers }
    }

    /// Render a view offscreen and read back RGBA8 pixels.
    pub fn render(&self, scene: &GpuScene, view: &View) -> Image {
        let t = self.target(view.px.0, view.px.1);
        self.draw(scene, view, &t);
        self.read(&t)
    }

    /// Render a view offscreen without view culling or LOD (used for parity verification).
    pub fn render_unculled(&self, scene: &GpuScene, view: &View) -> Image {
        let t = self.target(view.px.0, view.px.1);
        let _ = self.draw_internal(scene, view, &t, false);
        self.read(&t)
    }

    /// Encode and submit a draw of `view` into `target` (no readback).
    pub fn draw(&self, scene: &GpuScene, view: &View, target: &Target) {
        let _ = self.draw_internal(scene, view, target, true);
    }

    /// Encode and submit a culled draw of `view` into `target`, returning culling/LOD stats.
    pub fn draw_with_stats(&self, scene: &GpuScene, view: &View, target: &Target) -> crate::cull::DrawStats {
        self.draw_internal(scene, view, target, true)
    }

    fn draw_internal(&self, scene: &GpuScene, view: &View, target: &Target, cull: bool) -> crate::cull::DrawStats {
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
        let sample_count = view.antialiasing.sample_count();
        let aa_mode = view.antialiasing.shader_mode();
        let mut udata = vec![0u8; (order.len().max(1) as u64 * U_STRIDE) as usize];
        let class_uniforms = view.classes.to_uniforms();
        let (hl_color, has_highlight, dim_intensity) = crate::nets::net_uniforms(&view.nets);
        let owned_nets;
        let net_view = if view.nets.is_empty() {
            &self.inner.empty_net_view
        } else {
            owned_nets = GpuNetTable::from_table(self, &view.nets);
            owned_nets.view()
        };
        for (slot, (_, color)) in order.iter().enumerate() {
            let lu = LayerU {
                origin,
                scale,
                color: *color,
                hl_color,
                px_mm,
                has_highlight,
                dim_intensity,
                aa_mode,
                classes: class_uniforms,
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
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &ubuf,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<LayerU>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(net_view),
                },
            ],
        });
        let cull_params = cull.then(|| (crate::cull::view_bounds_mm(view.center_mm, view.size_mm, px_mm), px_mm));
        let mut stats = crate::cull::DrawStats::default();
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let bgc = view.background;
            let clear = wgpu::Color { r: bgc[0] as f64, g: bgc[1] as f64, b: bgc[2] as f64, a: 1.0 };
            let (att_view, resolve_target, store) = if sample_count > 1 {
                (target.msaa_view(d, sample_count), Some(&target.view), wgpu::StoreOp::Discard)
            } else {
                (&target.view, None, wgpu::StoreOp::Store)
            };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("board"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: att_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let outline_mask = view.classes.outline_mask();
            for (slot, (li, _)) in order.iter().enumerate() {
                let l = &scene.layers[*li];
                pass.set_bind_group(0, &bg, &[(slot as u64 * U_STRIDE) as u32]);
                stats.add_assign(self.draw_gpu_layer(&mut pass, l, cull_params, sample_count, outline_mask));
            }
        }
        self.queue.submit([enc.finish()]);
        stats
    }

    fn draw_gpu_layer<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        l: &'a GpuLayer,
        cull: Option<([f32; 4], f32)>,
        sample_count: u32,
        outline_mask: u32,
    ) -> crate::cull::DrawStats {
        let mut stats = crate::cull::DrawStats {
            caps_total: l.caps.as_ref().map_or(0, |(_, n)| *n as u64),
            tris_total: l.tris.as_ref().map_or(0, |(_, n)| (*n / 3) as u64),
            tiles_total: l.tiles.len() as u64,
            ..Default::default()
        };

        if let Some((view_bounds, px_mm)) = cull {
            let geom_bucket = crate::cull::lod_max_bucket(crate::cull::MIN_PRIMITIVE_PX * px_mm);
            let text_bucket = crate::cull::lod_max_bucket(crate::cull::MIN_TEXT_PX * px_mm);
            let visible_tiles: Vec<&crate::cull::Tile> = l
                .tiles
                .iter()
                .filter(|t| crate::cull::rects_intersect(t.bounds_mm, view_bounds))
                .collect();
            stats.tiles_drawn = visible_tiles.len() as u64;

            if let Some((buf, _)) = &l.tris {
                pass.set_pipeline(self.inner.tri(sample_count));
                pass.set_vertex_buffer(0, buf.slice(..));
                for t in &visible_tiles {
                    let g_end = t.tri_lod_ends[geom_bucket];
                    if g_end > t.tri_start {
                        pass.draw(t.tri_start..g_end, 0..1);
                        stats.tris_drawn += ((g_end - t.tri_start) / 3) as u64;
                    }
                    let txt_end = t.text_tri_lod_ends[text_bucket];
                    if txt_end > t.text_tri_start {
                        pass.draw(t.text_tri_start..txt_end, 0..1);
                        let n = ((txt_end - t.text_tri_start) / 3) as u64;
                        stats.tris_drawn += n;
                        stats.text_tris_drawn += n;
                    }
                }
            }
            if let Some((buf, _)) = &l.caps {
                pass.set_pipeline(self.inner.cap(sample_count));
                pass.set_vertex_buffer(0, buf.slice(..));
                for t in &visible_tiles {
                    let g_end = t.cap_lod_ends[geom_bucket];
                    if g_end > t.cap_start {
                        pass.draw(0..6, t.cap_start..g_end);
                        stats.caps_drawn += (g_end - t.cap_start) as u64;
                    }
                    let txt_end = t.text_cap_lod_ends[text_bucket];
                    if txt_end > t.text_cap_start {
                        pass.draw(0..6, t.text_cap_start..txt_end);
                        let n = (txt_end - t.text_cap_start) as u64;
                        stats.caps_drawn += n;
                        stats.text_caps_drawn += n;
                    }
                }
            }
        } else {
            stats.tiles_drawn = stats.tiles_total;
            stats.caps_drawn = stats.caps_total;
            stats.tris_drawn = stats.tris_total;
            if let Some((buf, n)) = &l.tris {
                pass.set_pipeline(self.inner.tri(sample_count));
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..*n, 0..1);
            }
            if let Some((buf, n)) = &l.caps {
                pass.set_pipeline(self.inner.cap(sample_count));
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..6, 0..*n);
            }
        }
        if (l.outline_classes_present & outline_mask) != 0
            && let Some((buf, n)) = &l.outline_caps
        {
            pass.set_pipeline(self.inner.cap(sample_count));
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..6, 0..*n);
        }
        stats
    }

    /// Read a target back to the CPU.
    pub fn read(&self, t: &Target) -> Image {
        read_texture(self, &t.resolve, t.size.0, t.size.1)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_layer_pass(
        &self,
        enc: &mut wgpu::CommandEncoder,
        scene: &GpuScene,
        layer_idx: usize,
        lu: &LayerU,
        net_table_view: &wgpu::TextureView,
        msaa: Option<(&wgpu::TextureView, u32)>,
        resolve_view: &wgpu::TextureView,
    ) {
        let d = &self.device;
        let ubuf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("layer u"),
            contents: bytemuck::bytes_of(lu),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.inner.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &ubuf,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<LayerU>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(net_table_view),
                },
            ],
        });
        let (att_view, resolve_target, store, sample_count) = match msaa {
            Some((view, count)) if count > 1 => (view, Some(resolve_view), wgpu::StoreOp::Discard, count),
            _ => (resolve_view, None, wgpu::StoreOp::Store, 1),
        };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("layer cache"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: att_view,
                depth_slice: None,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let l = &scene.layers[layer_idx];
        pass.set_bind_group(0, &bg, &[0]);
        let w_mm = 2.0 / lu.scale[0];
        let h_mm = -2.0 / lu.scale[1];
        let margin = crate::cull::VIEW_MARGIN_PX * lu.px_mm.max(0.0);
        let view_bounds_mm = [
            lu.origin[0] - margin,
            lu.origin[1] - margin,
            lu.origin[0] + w_mm + margin,
            lu.origin[1] + h_mm + margin,
        ];
        let outline_mask = outline_mask_from_uniforms(&lu.classes);
        let _ = self.draw_gpu_layer(&mut pass, l, Some((view_bounds_mm, lu.px_mm)), sample_count, outline_mask);
    }

    pub(crate) fn encode_composite_pass(
        &self,
        enc: &mut wgpu::CommandEncoder,
        target: &Target,
        background: [f32; 3],
        draws: &[(&wgpu::TextureView, CompU)],
    ) {
        let d = &self.device;
        let bgs: Vec<wgpu::BindGroup> = draws
            .iter()
            .map(|(view, cu)| {
                let ubuf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("comp u"),
                    contents: bytemuck::bytes_of(cu),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.inner.comp_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &ubuf,
                                offset: 0,
                                size: wgpu::BufferSize::new(std::mem::size_of::<CompU>() as u64),
                            }),
                        },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.inner.comp_sampler) },
                    ],
                })
            })
            .collect();

        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: background[0] as f64,
                        g: background[1] as f64,
                        b: background[2] as f64,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.inner.comp);
        for bg in &bgs {
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..6, 0..1);
        }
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

/// A persistent render target (sampleable texture, with lazy MSAA attachment when needed).
pub struct Target {
    pub size: (u32, u32),
    msaa: OnceLock<(wgpu::Texture, wgpu::TextureView)>,
    pub resolve: wgpu::Texture,
    /// Resolved colour view (RGBA8 unorm), sampleable.
    pub view: wgpu::TextureView,
}

impl Target {
    /// Whether this target has allocated a multisampled attachment.
    pub fn has_msaa(&self) -> bool {
        self.msaa.get().is_some()
    }

    fn msaa_view(&self, device: &wgpu::Device, sample_count: u32) -> &wgpu::TextureView {
        &self
            .msaa
            .get_or_init(|| {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("msaa"),
                    size: wgpu::Extent3d { width: self.size.0, height: self.size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                let view = tex.create_view(&Default::default());
                (tex, view)
            })
            .1
    }
}

fn outline_mask_from_uniforms(classes: &[ClassUniform; 16]) -> u32 {
    let mut mask = 0u32;
    for (i, c) in classes.iter().take(crate::classes::ObjectClass::COUNT).enumerate() {
        if c.visible != 0 && c.opacity > 0.0 && c.outline != 0 {
            mask |= 1u32 << i;
        }
    }
    mask
}

fn build_layer_pipelines(
    d: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    target: &[Option<wgpu::ColorTargetState>],
    sample_count: u32,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let ms = wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false };
    let cap_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Uint32, 4 => Uint32];
    let cap = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("capsules"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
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
            module: shader,
            entry_point: Some("fs_cap"),
            compilation_options: Default::default(),
            targets: target,
        }),
        multiview_mask: None,
        cache: None,
    });
    let tri_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Uint32, 2 => Uint32];
    let tri = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("triangles"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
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
            module: shader,
            entry_point: Some("fs_tri"),
            compilation_options: Default::default(),
            targets: target,
        }),
        multiview_mask: None,
        cache: None,
    });
    (cap, tri)
}

impl Pipelines {
    fn new(d: &wgpu::Device) -> Pipelines {
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ticad shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<LayerU>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
        let target = [Some(wgpu::ColorTargetState { format: FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })];
        let (cap_1x, tri_1x) = build_layer_pipelines(d, &shader, &layout, &target, 1);
        let (cap_4x, tri_4x) = build_layer_pipelines(d, &shader, &layout, &target, 4);
        let comp_bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("comp"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<CompU>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let comp_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&comp_bgl)],
            immediate_size: 0,
        });
        let comp_target = [Some(wgpu::ColorTargetState {
            format: FORMAT,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let comp = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("composite"),
            layout: Some(&comp_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_comp"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_comp"),
                compilation_options: Default::default(),
                targets: &comp_target,
            }),
            multiview_mask: None,
            cache: None,
        });
        let comp_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("comp sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let (empty_net_tex, empty_net_view) = crate::nets::create_net_texture(d, (1, 1));
        Pipelines {
            cap_1x,
            tri_1x,
            cap_4x,
            tri_4x,
            bgl,
            _empty_net_tex: empty_net_tex,
            empty_net_view,
            comp,
            comp_bgl,
            comp_sampler,
        }
    }
}
