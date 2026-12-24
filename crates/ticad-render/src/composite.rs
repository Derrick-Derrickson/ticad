//! Per-layer cached texture rendering and compositing (ARCH_REND_002, UIG-108).

use crate::aa::Antialiasing;
use crate::classes::ClassTable;
use crate::gpu::{CompU, Gpu, GpuScene, LayerU, Target, FORMAT};
use crate::nets::{GpuNetTable, NetTable};
use crate::scene::SceneLayer;
use crate::view::{Image, View};
use std::collections::HashMap;

/// Default total GPU texture memory budget for cached layers (256 MiB).
pub const DEFAULT_MEMORY_BUDGET_BYTES: usize = 256 * 1024 * 1024;

/// Minimum and maximum `view_px_mm / cached_px_mm` ratio treated as a small zoom change
/// that re-composites without redrawing geometry.
const SMALL_ZOOM_MIN: f64 = 0.85;
const SMALL_ZOOM_MAX: f64 = 1.18;
const MAX_OVERSCAN_PX: u32 = 256;

/// Per-layer compositing parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositeLayerParam {
    pub layer: SceneLayer,
    pub color: [f32; 4],
    pub opacity: f32,
    pub visible: bool,
    pub order: usize,
}

/// Table of per-layer compositing parameters and background colour.
#[derive(Clone, Debug, Default)]
pub struct CompositeParams {
    pub layers: Vec<CompositeLayerParam>,
    pub background: [f32; 3],
}

impl CompositeParams {
    /// Build compositing parameters from a resolved [`View`].
    pub fn from_view(view: &View) -> Self {
        let layers = view
            .layers
            .iter()
            .enumerate()
            .map(|(order, (layer, color))| CompositeLayerParam {
                layer: *layer,
                color: *color,
                opacity: 1.0,
                visible: true,
                order,
            })
            .collect();
        CompositeParams { layers, background: view.background }
    }

    /// Visible layers with non-zero opacity, sorted bottom-to-top by `order`.
    pub fn ordered_visible(&self) -> Vec<&CompositeLayerParam> {
        let mut out: Vec<&CompositeLayerParam> = self.layers.iter().filter(|l| l.visible && l.opacity > 0.0).collect();
        out.sort_by_key(|l| l.order);
        out
    }
}

/// Pass counters returned by [`LayerCache::draw`] and [`LayerCache::draw_pending`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassStats {
    pub geometry_passes: u64,
    pub composite_passes: u64,
}

struct MsaaScratch {
    size: (u32, u32),
    sample_count: u32,
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
}

struct CachedLayer {
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
    layer_gen: u64,
    px: (u32, u32),
    center_mm: (f64, f64),
    size_mm: (f64, f64),
    nets: NetTable,
    antialiasing: Antialiasing,
    baked_color: Option<[f32; 4]>,
    classes: ClassTable,
    bytes: usize,
    last_used: u64,
}

/// Caches one resolved RGBA8 texture per board layer and composites them to a target.
pub struct LayerCache {
    entries: HashMap<SceneLayer, CachedLayer>,
    pending_entries: HashMap<SceneLayer, CachedLayer>,
    msaa: Option<MsaaScratch>,
    net_table: Option<GpuNetTable>,
    memory_budget_bytes: usize,
    total_bytes: usize,
    use_clock: u64,
}

impl Default for LayerCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LayerCache {
    /// Create a layer cache with [`DEFAULT_MEMORY_BUDGET_BYTES`].
    pub fn new() -> Self {
        Self::with_budget(DEFAULT_MEMORY_BUDGET_BYTES)
    }

    /// Create a layer cache with an explicit texture memory budget in bytes.
    pub fn with_budget(memory_budget_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            pending_entries: HashMap::new(),
            msaa: None,
            net_table: None,
            memory_budget_bytes: memory_budget_bytes.max(4096),
            total_bytes: 0,
            use_clock: 0,
        }
    }

    /// Total bytes currently held by cached layer textures.
    pub fn memory_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Number of layers currently cached.
    pub fn cached_layer_count(&self) -> usize {
        self.entries.len()
    }

    /// Persistent GPU net-table texture used by this cache, if allocated.
    pub fn net_table(&self) -> Option<&GpuNetTable> {
        self.net_table.as_ref()
    }

    /// Drop all cached layer textures.
    ///
    /// Note that [`LayerCache::draw`] automatically detects newly uploaded or updated [`GpuScene`]
    /// layers via their per-layer generations, so manual invalidation is only needed to release GPU
    /// memory early or force a full re-render.
    pub fn invalidate(&mut self) {
        self.entries.clear();
        self.pending_entries.clear();
        self.total_bytes = 0;
    }

    /// Render dirty layers to their cached textures (if needed) and composite to `target`.
    ///
    /// Cached entries are keyed on each layer's [`GpuScene`] generation as well as view/highlight
    /// state, so re-uploading or incrementally updating a layer automatically triggers re-rendering
    /// of only the modified layers.
    pub fn draw(&mut self, gpu: &Gpu, scene: &GpuScene, view: &View, params: &CompositeParams, target: &Target) -> PassStats {
        self.draw_budgeted(gpu, scene, view, params, target, usize::MAX).0
    }

    /// Render at most `max_dirty_layers` stale layer textures and composite into `target`,
    /// returning `(stats, remaining_dirty_layers)`.
    pub fn draw_budgeted(
        &mut self,
        gpu: &Gpu,
        scene: &GpuScene,
        view: &View,
        params: &CompositeParams,
        target: &Target,
        max_dirty_layers: usize,
    ) -> (PassStats, usize) {
        let visible = params.ordered_visible();
        let active: Vec<(&CompositeLayerParam, usize)> = visible
            .iter()
            .filter_map(|p| scene.layer_index(p.layer).filter(|&idx| scene.layer_has_geom(idx)).map(|idx| (*p, idx)))
            .collect();

        let (cache_px, cache_size_mm) = plan_cache_region(view, active.len(), self.memory_budget_bytes);
        let planned_px_mm = cache_size_mm.0 / cache_px.0 as f64;
        let mut stats = PassStats::default();
        let mut enc = gpu.device.create_command_encoder(&Default::default());

        self.use_clock += 1;
        let clock = self.use_clock;

        let mut dirty: Vec<(&CompositeLayerParam, usize)> = Vec::new();
        for &(param, idx) in &active {
            let classes_present = scene.layer_classes_present(idx);
            let valid_pending = self
                .pending_entries
                .get(&param.layer)
                .is_some_and(|e| is_entry_valid(e, scene.layer_generation(idx), view, planned_px_mm, param.color, classes_present));
            if valid_pending {
                if let Some(e) = self.pending_entries.get_mut(&param.layer) {
                    e.last_used = clock;
                }
                continue;
            }
            if let Some(stale) = self.pending_entries.remove(&param.layer) {
                self.total_bytes = self.total_bytes.saturating_sub(stale.bytes);
            }
            let valid = self
                .entries
                .get(&param.layer)
                .is_some_and(|e| is_entry_valid(e, scene.layer_generation(idx), view, planned_px_mm, param.color, classes_present));
            if valid {
                if let Some(e) = self.entries.get_mut(&param.layer) {
                    e.last_used = clock;
                }
            } else {
                dirty.push((param, idx));
            }
        }

        let to_render = dirty.len().min(max_dirty_layers);
        let remaining = dirty.len().saturating_sub(to_render);

        if to_render > 0 {
            let sample_count = view.antialiasing.sample_count();
            let aa_mode = view.antialiasing.shader_mode();
            let msaa = if view.antialiasing.uses_msaa() {
                self.ensure_msaa(gpu, cache_px, sample_count);
                Some((&self.msaa.as_ref().expect("msaa scratch").view, sample_count))
            } else {
                self.msaa = None;
                None
            };

            let px_mm = planned_px_mm as f32;
            let origin = [
                (view.center_mm.0 - cache_size_mm.0 / 2.0) as f32,
                (view.center_mm.1 - cache_size_mm.1 / 2.0) as f32,
            ];
            let scale = [(2.0 / cache_size_mm.0) as f32, (-2.0 / cache_size_mm.1) as f32];
            let has_net_styles = !view.nets.is_empty();
            let (hl_color, has_highlight, dim_intensity) = crate::nets::net_uniforms(&view.nets);
            let net_table = self.net_table.get_or_insert_with(|| GpuNetTable::new(gpu));
            net_table.update(gpu, &view.nets);

            for (param, idx) in dirty.into_iter().take(to_render) {
                // When no net-table styles are active, cache layers in opaque white and tint
                // during compositing so colour/opacity changes avoid re-rendering geometry. Note:
                // if a layer colour has alpha < 1, overlapping shapes within that layer will not
                // accumulate alpha the way the direct render path does.
                let (color, baked_color) = if has_net_styles {
                    (param.color, Some(param.color))
                } else {
                    ([1.0, 1.0, 1.0, 1.0], None)
                };
                let lu = LayerU {
                    origin,
                    scale,
                    color,
                    hl_color,
                    px_mm,
                    has_highlight,
                    dim_intensity,
                    aa_mode,
                    classes: view.classes.to_uniforms(),
                };
                let entry = create_cached_layer(gpu, scene.layer_generation(idx), cache_px, view, cache_size_mm, baked_color, clock);
                gpu.encode_layer_pass(&mut enc, scene, idx, &lu, net_table.view(), msaa, &entry.view);
                stats.geometry_passes += 1;
                let new_bytes = entry.bytes;
                if let Some(old) = self.pending_entries.insert(param.layer, entry) {
                    self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
                }
                self.total_bytes += new_bytes;
            }
        }

        // Only commit staged layer textures and composite into `target` once every dirty layer
        // for this view/revision has rendered, so the user never sees a mix of old and new
        // revisions or highlight states (UIG-108).
        if remaining == 0 {
            for (layer, entry) in self.pending_entries.drain() {
                if entry.last_used == clock {
                    if let Some(old) = self.entries.insert(layer, entry) {
                        self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
                    }
                } else {
                    self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
                }
            }
            self.evict_over_budget(clock);
            self.encode_composite(gpu, &mut enc, view, &visible, params.background, target);
            stats.composite_passes = 1;
        }
        gpu.queue.submit([enc.finish()]);
        (stats, remaining)
    }

    /// Composite already-cached layer textures shifted and scaled to `view` without running any
    /// geometry pass (UIG-108: shown while a full re-render is pending).
    pub fn draw_pending(&mut self, gpu: &Gpu, view: &View, params: &CompositeParams, target: &Target) -> PassStats {
        let visible = params.ordered_visible();
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        self.encode_composite(gpu, &mut enc, view, &visible, params.background, target);
        gpu.queue.submit([enc.finish()]);
        PassStats { geometry_passes: 0, composite_passes: 1 }
    }

    /// Render offscreen using the layer cache and read back RGBA8 pixels.
    pub fn render(&mut self, gpu: &Gpu, scene: &GpuScene, view: &View, params: &CompositeParams) -> Image {
        let target = gpu.target(view.px.0, view.px.1);
        self.draw(gpu, scene, view, params, &target);
        gpu.read(&target)
    }

    fn ensure_msaa(&mut self, gpu: &Gpu, size: (u32, u32), sample_count: u32) {
        if self.msaa.as_ref().is_some_and(|m| m.size == size && m.sample_count == sample_count) {
            return;
        }
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("layer cache msaa"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        self.msaa = Some(MsaaScratch { size, sample_count, _tex: tex, view });
    }

    fn evict_over_budget(&mut self, current_clock: u64) {
        if self.total_bytes <= self.memory_budget_bytes {
            return;
        }
        let mut candidates: Vec<(u64, SceneLayer)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.last_used < current_clock)
            .map(|(k, e)| (e.last_used, *k))
            .collect();
        candidates.sort_by_key(|(used, layer)| (*used, *layer));
        for (_, key) in candidates {
            if self.total_bytes <= self.memory_budget_bytes {
                break;
            }
            if let Some(old) = self.entries.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
            }
        }
    }

    fn encode_composite(
        &self,
        gpu: &Gpu,
        enc: &mut wgpu::CommandEncoder,
        view: &View,
        visible: &[&CompositeLayerParam],
        background: [f32; 3],
        target: &Target,
    ) {
        let draws: Vec<(&wgpu::TextureView, CompU)> = visible
            .iter()
            .filter_map(|p| {
                let entry = self.entries.get(&p.layer)?;
                let (uv_offset, uv_scale) = uv_transform(entry.center_mm, entry.size_mm, view.center_mm, view.size_mm);
                let tint = if entry.baked_color.is_some() {
                    let op = p.opacity.clamp(0.0, 1.0);
                    [op, op, op, op]
                } else {
                    let a = (p.color[3] * p.opacity).clamp(0.0, 1.0);
                    [p.color[0] * a, p.color[1] * a, p.color[2] * a, a]
                };
                Some((&entry.view, CompU { uv_offset, uv_scale, tint }))
            })
            .collect();
        gpu.encode_composite_pass(enc, target, background, &draws);
    }
}

fn create_cached_layer(
    gpu: &Gpu,
    layer_gen: u64,
    px: (u32, u32),
    view: &View,
    size_mm: (f64, f64),
    baked_color: Option<[f32; 4]>,
    last_used: u64,
) -> CachedLayer {
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cached layer"),
        size: wgpu::Extent3d { width: px.0, height: px.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let tex_view = tex.create_view(&Default::default());
    CachedLayer {
        _tex: tex,
        view: tex_view,
        layer_gen,
        px,
        center_mm: view.center_mm,
        size_mm,
        nets: view.nets.clone(),
        antialiasing: view.antialiasing,
        baked_color,
        classes: view.classes.clone(),
        bytes: (px.0 as usize) * (px.1 as usize) * 4,
        last_used,
    }
}

/// Compute cached texture pixel dimensions and board-mm extent, respecting the memory budget.
pub(crate) fn plan_cache_region(view: &View, active_layers: usize, budget_bytes: usize) -> ((u32, u32), (f64, f64)) {
    let w = view.px.0.max(1);
    let h = view.px.1.max(1);
    let n = active_layers.max(1);

    let pad_x = (w / 4).min(MAX_OVERSCAN_PX);
    let pad_y = (h / 4).min(MAX_OVERSCAN_PX);
    let ow = w + 2 * pad_x;
    let oh = h + 2 * pad_y;
    let overscan_bytes = n.saturating_mul(ow as usize).saturating_mul(oh as usize).saturating_mul(4);
    if overscan_bytes <= budget_bytes {
        let sx = view.size_mm.0 * (ow as f64 / w as f64);
        let sy = view.size_mm.1 * (oh as f64 / h as f64);
        return ((ow, oh), (sx, sy));
    }

    let base_bytes = n.saturating_mul(w as usize).saturating_mul(h as usize).saturating_mul(4);
    if base_bytes <= budget_bytes {
        // Budget allows full view resolution with a smaller overscan margin.
        let scale = (budget_bytes as f64 / base_bytes as f64).sqrt();
        let cw = ((w as f64 * scale).floor() as u32).clamp(w, ow);
        let ch = ((h as f64 * scale).floor() as u32).clamp(h, oh);
        let sx = view.size_mm.0 * (cw as f64 / w as f64);
        let sy = view.size_mm.1 * (ch as f64 / h as f64);
        return ((cw, ch), (sx, sy));
    }

    // Budget forces reduced resolution: keep a modest overscan margin so panning
    // still re-composites without redrawing geometry.
    let tight_pad_x = (w / 20).clamp(1, MAX_OVERSCAN_PX / 2);
    let tight_pad_y = (h / 20).clamp(1, MAX_OVERSCAN_PX / 2);
    let tw = w + 2 * tight_pad_x;
    let th = h + 2 * tight_pad_y;
    let tight_bytes = n.saturating_mul(tw as usize).saturating_mul(th as usize).saturating_mul(4);
    let scale = (budget_bytes as f64 / tight_bytes as f64).sqrt();
    let cw = ((tw as f64 * scale).floor() as u32).max(1);
    let ch = ((th as f64 * scale).floor() as u32).max(1);
    let sx = view.size_mm.0 * (tw as f64 / w as f64);
    let sy = view.size_mm.1 * (th as f64 / h as f64);
    ((cw, ch), (sx, sy))
}

fn is_entry_valid(entry: &CachedLayer, layer_gen: u64, view: &View, planned_px_mm: f64, color: [f32; 4], classes_present: u32) -> bool {
    if entry.layer_gen != layer_gen || entry.nets != view.nets || entry.antialiasing != view.antialiasing {
        return false;
    }
    let changed_mask = entry.classes.diff_mask(&view.classes);
    if (classes_present & changed_mask) != 0 {
        return false;
    }
    if !view.nets.is_empty() && entry.baked_color != Some(color) {
        return false;
    }

    let entry_px_mm = entry.size_mm.0 / entry.px.0 as f64;
    let zoom_ratio = planned_px_mm / entry_px_mm;
    if !(SMALL_ZOOM_MIN..=SMALL_ZOOM_MAX).contains(&zoom_ratio) {
        return false;
    }

    let eps_x = entry.size_mm.0 * 1e-6;
    let eps_y = entry.size_mm.1 * 1e-6;
    let e_min_x = entry.center_mm.0 - entry.size_mm.0 / 2.0 - eps_x;
    let e_max_x = entry.center_mm.0 + entry.size_mm.0 / 2.0 + eps_x;
    let e_min_y = entry.center_mm.1 - entry.size_mm.1 / 2.0 - eps_y;
    let e_max_y = entry.center_mm.1 + entry.size_mm.1 / 2.0 + eps_y;

    let v_min_x = view.center_mm.0 - view.size_mm.0 / 2.0;
    let v_max_x = view.center_mm.0 + view.size_mm.0 / 2.0;
    let v_min_y = view.center_mm.1 - view.size_mm.1 / 2.0;
    let v_max_y = view.center_mm.1 + view.size_mm.1 / 2.0;

    v_min_x >= e_min_x && v_max_x <= e_max_x && v_min_y >= e_min_y && v_max_y <= e_max_y
}

pub(crate) fn uv_transform(
    old_center: (f64, f64),
    old_size: (f64, f64),
    new_center: (f64, f64),
    new_size: (f64, f64),
) -> ([f32; 2], [f32; 2]) {
    let old_min_x = old_center.0 - old_size.0 / 2.0;
    let old_min_y = old_center.1 - old_size.1 / 2.0;
    let new_min_x = new_center.0 - new_size.0 / 2.0;
    let new_min_y = new_center.1 - new_size.1 / 2.0;
    let uv_offset = [
        ((new_min_x - old_min_x) / old_size.0) as f32,
        ((new_min_y - old_min_y) / old_size.1) as f32,
    ];
    let uv_scale = [(new_size.0 / old_size.0) as f32, (new_size.1 / old_size.1) as f32];
    (uv_offset, uv_scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::LayerId;

    #[test]
    fn composite_params_order_and_visibility() {
        let params = CompositeParams {
            layers: vec![
                CompositeLayerParam { layer: SceneLayer::Holes, color: [1.0; 4], opacity: 1.0, visible: true, order: 2 },
                CompositeLayerParam { layer: SceneLayer::Board(LayerId::F_CU), color: [1.0, 0.0, 0.0, 1.0], opacity: 0.0, visible: true, order: 0 },
                CompositeLayerParam { layer: SceneLayer::Board(LayerId::B_CU), color: [0.0, 0.0, 1.0, 1.0], opacity: 0.8, visible: false, order: 1 },
                CompositeLayerParam { layer: SceneLayer::ZoneFill(LayerId::F_CU), color: [0.5; 4], opacity: 0.5, visible: true, order: 1 },
            ],
            background: [0.0; 3],
        };
        let ordered = params.ordered_visible();
        assert_eq!(ordered.len(), 2);
        assert_eq!(ordered[0].layer, SceneLayer::ZoneFill(LayerId::F_CU));
        assert_eq!(ordered[1].layer, SceneLayer::Holes);
    }

    #[test]
    fn memory_budget_bounds_50_layers() {
        let view = View {
            center_mm: (0.0, 0.0),
            size_mm: (100.0, 100.0),
            px: (3840, 2160),
            layers: vec![],
            background: [0.0; 3],
            nets: NetTable::default(),
            classes: ClassTable::default(),
            antialiasing: Antialiasing::default(),
        };
        let ((cw, ch), (sx, sy)) = plan_cache_region(&view, 50, DEFAULT_MEMORY_BUDGET_BYTES);
        let total = 50usize * (cw as usize) * (ch as usize) * 4;
        assert!(total <= DEFAULT_MEMORY_BUDGET_BYTES, "total {total} exceeds budget");
        assert!(cw < view.px.0 && ch < view.px.1, "expected reduced resolution");
        assert!(sx > view.size_mm.0 && sy > view.size_mm.1, "expected overscan margin");
    }

    #[test]
    fn tight_overscan_uses_remaining_budget() {
        let view = View {
            center_mm: (0.0, 0.0),
            size_mm: (100.0, 100.0),
            px: (1920, 1080),
            layers: vec![],
            background: [0.0; 3],
            nets: NetTable::default(),
            classes: ClassTable::default(),
            antialiasing: Antialiasing::default(),
        };
        // 20 layers at 1080p: base is ~166 MB, full overscan is ~310 MB, so 256 MiB
        // fits base resolution plus a smaller overscan margin.
        let ((cw, ch), (sx, sy)) = plan_cache_region(&view, 20, DEFAULT_MEMORY_BUDGET_BYTES);
        let total = 20usize * (cw as usize) * (ch as usize) * 4;
        assert!(total <= DEFAULT_MEMORY_BUDGET_BYTES, "total {total} exceeds budget");
        assert!(cw > view.px.0 && ch > view.px.1, "expected partial overscan, got {cw}x{ch}");
        assert!(sx > view.size_mm.0 && sy > view.size_mm.1, "expected overscan margin in mm");
    }

    #[test]
    fn uv_transform_identity_and_shift() {
        let (off, sc) = uv_transform((10.0, 20.0), (100.0, 50.0), (10.0, 20.0), (100.0, 50.0));
        assert_eq!(off, [0.0, 0.0]);
        assert_eq!(sc, [1.0, 1.0]);

        let (off2, sc2) = uv_transform((0.0, 0.0), (100.0, 100.0), (10.0, -5.0), (50.0, 50.0));
        assert!((off2[0] - 0.35).abs() < 1e-6);
        assert!((off2[1] - 0.20).abs() < 1e-6);
        assert_eq!(sc2, [0.5, 0.5]);
    }

    #[test]
    fn draw_budgeted_drops_stale_pending_when_reverted() {
        let gpu = match Gpu::new(None) {
            Ok(g) => g,
            Err(e) => {
                assert!(
                    std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(),
                    "no graphics adapter ({e}); install mesa-vulkan-drivers or set TICAD_ALLOW_NO_SOFTWARE=1"
                );
                return;
            }
        };
        let sx = ticad_sexpr::parse(
            r#"(kicad_pcb (version 20240108) (generator ticad)
                (layers
                    (0 "F.Cu" signal)
                    (31 "B.Cu" signal)
                    (37 "F.SilkS" user)
                )
                (net 0 "")
                (net 1 "SIG1")
                (net 2 "SIG2")
                (segment (start 10 15) (end 40 15) (width 4) (layer "F.Cu") (net 1))
                (gr_line (start 10 25) (end 40 25) (layer "F.SilkS") (width 2))
                (segment (start 10 35) (end 40 35) (width 4) (layer "B.Cu") (net 2))
            )"#,
        )
        .expect("parse board");
        let board = ticad_model::read::from_sexpr(&sx).expect("from_sexpr");
        let scene = crate::Scene::build(&board, &ticad_model::font::FontDb::none());
        let gs = gpu.upload(&scene);

        let view_plain = View {
            center_mm: (25.0, 25.0),
            size_mm: (50.0, 50.0),
            px: (100, 100),
            layers: vec![
                (SceneLayer::Board(LayerId::F_CU), [0.8, 0.2, 0.2, 1.0]),
                (SceneLayer::Board(LayerId::F_SILKS), [0.2, 0.8, 0.2, 1.0]),
                (SceneLayer::Board(LayerId::B_CU), [0.2, 0.2, 0.8, 1.0]),
            ],
            background: [0.0, 0.0, 0.0],
            nets: NetTable::new(),
            classes: ClassTable::default(),
            antialiasing: Antialiasing::Off,
        };
        let params = CompositeParams::from_view(&view_plain);
        let target = gpu.target(view_plain.px.0, view_plain.px.1);

        let mut fresh_cache = LayerCache::new();
        fresh_cache.draw(&gpu, &gs, &view_plain, &params, &target);
        let expected = gpu.read(&target);

        let mut cache = LayerCache::new();
        let (stats_init, rem_init) = cache.draw_budgeted(&gpu, &gs, &view_plain, &params, &target, usize::MAX);
        assert_eq!(rem_init, 0);
        assert_eq!(stats_init.composite_passes, 1);

        // Start a budgeted render with highlight ON, stopping before all 3 layers finish.
        let mut view_hl = view_plain.clone();
        view_hl.nets = NetTable::with_highlight(1);
        let (stats_hl, rem_hl) = cache.draw_budgeted(&gpu, &gs, &view_hl, &params, &target, 2);
        assert_eq!(stats_hl.geometry_passes, 2);
        assert_eq!(stats_hl.composite_passes, 0);
        assert_eq!(rem_hl, 1);
        assert_eq!(cache.pending_entries.len(), 2);

        // Revert to the original state before the batch finishes: stale pending entries must
        // be dropped rather than overwriting valid entries.
        let (stats_rev, rem_rev) = cache.draw_budgeted(&gpu, &gs, &view_plain, &params, &target, 2);
        assert_eq!(rem_rev, 0);
        assert_eq!(stats_rev.geometry_passes, 0);
        assert_eq!(stats_rev.composite_passes, 1);
        assert!(cache.pending_entries.is_empty());
        let expected_bytes: usize = cache.entries.values().map(|e| e.bytes).sum();
        assert_eq!(cache.total_bytes, expected_bytes);

        let got = gpu.read(&target);
        assert_eq!(got.rgba, expected.rgba, "reverted output must match fresh draw");
    }
}
