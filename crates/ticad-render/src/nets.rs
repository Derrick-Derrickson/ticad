//! Per-net rendering table: colour overrides, highlight, dimming, and masking (ARCH_REND_003).

use crate::gpu::Gpu;
use std::collections::{BTreeMap, BTreeSet};

/// Width in texels of the 2D GPU net-table texture (`Rgba8Unorm`).
pub const NET_TABLE_WIDTH: u32 = 1024;

/// Default brightness multiplier for dimmed nets (UIG-047: 30%).
pub const DEFAULT_DIM_INTENSITY: f32 = 0.30;

/// Flag bit indicating a per-net RGB colour override is present in `tex.rgb`.
pub const NET_FLAG_COLOR: u8 = 1 << 0;
/// Flag bit indicating the net is highlighted (drawn at full intensity).
pub const NET_FLAG_HIGHLIGHTED: u8 = 1 << 1;
/// Flag bit indicating the net is dimmed.
pub const NET_FLAG_DIMMED: u8 = 1 << 2;
/// Flag bit indicating the net is masked (hidden / discarded).
pub const NET_FLAG_MASKED: u8 = 1 << 3;

/// Per-net rendering style.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NetStyle {
    /// Optional RGB colour override in `0.0..=1.0`.
    pub color: Option<[f32; 3]>,
    /// Draw this net highlighted at full intensity.
    pub highlighted: bool,
    /// Dim this net by the global dim intensity.
    pub dimmed: bool,
    /// Mask (hide) all primitives belonging to this net.
    pub masked: bool,
}

impl NetStyle {
    /// Whether this style has no overrides or flags set.
    #[inline]
    pub fn is_default(&self) -> bool {
        self.color.is_none() && !self.highlighted && !self.dimmed && !self.masked
    }

    fn flags(self) -> u8 {
        let mut f = 0u8;
        if self.color.is_some() {
            f |= NET_FLAG_COLOR;
        }
        if self.highlighted {
            f |= NET_FLAG_HIGHLIGHTED;
        }
        if self.dimmed {
            f |= NET_FLAG_DIMMED;
        }
        if self.masked {
            f |= NET_FLAG_MASKED;
        }
        f
    }

    fn to_rgba8(self) -> [u8; 4] {
        let [r, g, b] = match self.color {
            Some(c) => [
                (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
            None => [0, 0, 0],
        };
        [r, g, b, self.flags()]
    }
}

/// Sparse per-net rendering table plus global highlight colour and dim intensity.
///
/// Storage scales with the number of styled nets. The GPU texture height scales with the highest
/// styled net index (`max_net / 1024 + 1` rows), and incremental [`GpuNetTable::update`] calls
/// only pack and upload rows whose entries changed.
#[derive(Clone, Debug, PartialEq)]
pub struct NetTable {
    entries: BTreeMap<u32, NetStyle>,
    dim_intensity: f32,
    highlight_color: Option<[f32; 4]>,
}

impl Default for NetTable {
    fn default() -> Self {
        Self::new()
    }
}

impl NetTable {
    /// Create an empty net table with default dim intensity (`0.30`) and no highlight colour
    /// override (highlighted nets keep their layer or per-net colour at full intensity).
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            dim_intensity: DEFAULT_DIM_INTENSITY,
            highlight_color: None,
        }
    }

    /// Create a net table with a single net highlighted (if `net != 0`).
    pub fn with_highlight(net: u32) -> Self {
        let mut t = Self::new();
        if net != 0 {
            t.set_highlighted(net, true);
        }
        t
    }

    /// Whether any per-net overrides or flags are present.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of nets with non-default styles.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Clear all per-net styles while preserving `dim_intensity` and `highlight_color`.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Style for `net` (returns [`NetStyle::default`] if not overridden).
    pub fn get(&self, net: u32) -> NetStyle {
        self.entries.get(&net).copied().unwrap_or_default()
    }

    /// Set the full style for `net`. Removes the entry if `style.is_default()`.
    pub fn set_style(&mut self, net: u32, style: NetStyle) {
        if style.is_default() {
            self.entries.remove(&net);
        } else {
            self.entries.insert(net, style);
        }
    }

    /// Set or clear the RGB colour override for `net`.
    pub fn set_color(&mut self, net: u32, color: Option<[f32; 3]>) {
        let mut s = self.get(net);
        s.color = color;
        self.set_style(net, s);
    }

    /// Set or clear the highlighted flag for `net`.
    pub fn set_highlighted(&mut self, net: u32, highlighted: bool) {
        let mut s = self.get(net);
        s.highlighted = highlighted;
        self.set_style(net, s);
    }

    /// Set or clear the dimmed flag for `net`.
    pub fn set_dimmed(&mut self, net: u32, dimmed: bool) {
        let mut s = self.get(net);
        s.dimmed = dimmed;
        self.set_style(net, s);
    }

    /// Set or clear the masked (hidden) flag for `net`.
    pub fn set_masked(&mut self, net: u32, masked: bool) {
        let mut s = self.get(net);
        s.masked = masked;
        self.set_style(net, s);
    }

    /// Whether any net is currently highlighted.
    pub fn has_highlight(&self) -> bool {
        self.entries.values().any(|s| s.highlighted)
    }

    /// Global dim intensity (`0.0..=1.0`, brightness multiplier for dimmed nets).
    #[inline]
    pub fn dim_intensity(&self) -> f32 {
        self.dim_intensity
    }

    /// Set global dim intensity (clamped to `0.0..=1.0`; `NaN` is ignored).
    pub fn set_dim_intensity(&mut self, intensity: f32) {
        if !intensity.is_nan() {
            self.dim_intensity = intensity.clamp(0.0, 1.0);
        }
    }

    /// Optional fallback RGBA colour used for highlighted nets without a per-net colour override.
    ///
    /// `None` (the default) keeps the layer or per-net colour at full intensity (UIG-047).
    #[inline]
    pub fn highlight_color(&self) -> Option<[f32; 4]> {
        self.highlight_color
    }

    /// Set or clear the fallback RGBA colour for highlighted nets without a per-net colour override.
    pub fn set_highlight_color(&mut self, color: Option<[f32; 4]>) {
        self.highlight_color = color;
    }

    /// Texture dimensions `(width, height)` required to hold all styled net indices.
    pub fn texture_extent(&self) -> (u32, u32) {
        let Some((&max_net, _)) = self.entries.last_key_value() else {
            return (1, 1);
        };
        let rows = (max_net / NET_TABLE_WIDTH).saturating_add(1);
        (NET_TABLE_WIDTH, rows)
    }

    /// Pack the net table into an `Rgba8Unorm` byte buffer and its `(width, height)` extent.
    pub fn pack_rgba8(&self) -> ((u32, u32), Vec<u8>) {
        let (w, h) = self.texture_extent();
        let mut data = vec![0u8; (w as usize) * (h as usize) * 4];
        for (&net, &style) in &self.entries {
            let off = (net as usize) * 4;
            data[off..off + 4].copy_from_slice(&style.to_rgba8());
        }
        ((w, h), data)
    }
}

/// GPU-resident `Rgba8Unorm` texture holding a [`NetTable`].
///
/// Updates reuse the existing texture in place whenever its extent matches, and only pack and
/// upload rows whose entries changed.
pub struct GpuNetTable {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
    last_entries: BTreeMap<u32, NetStyle>,
    reallocations: u64,
    rows_uploaded: u64,
}

impl GpuNetTable {
    /// Allocate an empty (`1x1`) GPU net-table texture.
    pub fn new(gpu: &Gpu) -> Self {
        let (tex, view) = create_net_texture(&gpu.device, (1, 1));
        Self {
            tex,
            view,
            size: (1, 1),
            last_entries: BTreeMap::new(),
            reallocations: 0,
            rows_uploaded: 0,
        }
    }

    /// Allocate and populate a GPU net-table texture from `table`.
    pub fn from_table(gpu: &Gpu, table: &NetTable) -> Self {
        let mut nt = Self::new(gpu);
        nt.update(gpu, table);
        nt
    }

    /// Upload `table` to the GPU texture, reallocating only if the texture extent changed and
    /// otherwise writing only the rows whose entries changed.
    pub fn update(&mut self, gpu: &Gpu, table: &NetTable) {
        let (w, h) = table.texture_extent();
        if (w, h) != self.size {
            let (tex, view) = create_net_texture(&gpu.device, (w, h));
            self.tex = tex;
            self.view = view;
            self.size = (w, h);
            self.reallocations += 1;
            let (_, data) = table.pack_rgba8();
            write_net_rows(&gpu.queue, &self.tex, 0, w, h, &data);
            self.rows_uploaded += h as u64;
            self.last_entries = table.entries.clone();
            return;
        }

        let rows = changed_rows(&self.last_entries, &table.entries);
        if rows.is_empty() {
            return;
        }
        let mut row_buf = vec![0u8; (w as usize) * 4];
        for row in rows {
            row_buf.fill(0);
            let row_start = row * NET_TABLE_WIDTH;
            let row_end = row_start.saturating_add(NET_TABLE_WIDTH);
            for (&net, &style) in table.entries.range(row_start..row_end) {
                let off = ((net - row_start) as usize) * 4;
                row_buf[off..off + 4].copy_from_slice(&style.to_rgba8());
            }
            write_net_rows(&gpu.queue, &self.tex, row, w, 1, &row_buf);
            self.rows_uploaded += 1;
        }
        self.last_entries = table.entries.clone();
    }

    /// Texture view bound to `@group(0) @binding(1)` in `shaders.wgsl`.
    #[inline]
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Current `(width, height)` of the underlying GPU texture in texels.
    #[inline]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Number of times the underlying GPU texture was reallocated due to an extent change.
    #[inline]
    pub fn reallocations(&self) -> u64 {
        self.reallocations
    }

    /// Total number of texture rows uploaded to the GPU across all updates.
    #[inline]
    pub fn rows_uploaded(&self) -> u64 {
        self.rows_uploaded
    }
}

fn changed_rows(prev: &BTreeMap<u32, NetStyle>, next: &BTreeMap<u32, NetStyle>) -> BTreeSet<u32> {
    let mut rows = BTreeSet::new();
    for (&net, &style) in prev {
        if next.get(&net) != Some(&style) {
            rows.insert(net / NET_TABLE_WIDTH);
        }
    }
    for (&net, &style) in next {
        if prev.get(&net) != Some(&style) {
            rows.insert(net / NET_TABLE_WIDTH);
        }
    }
    rows
}

fn write_net_rows(queue: &wgpu::Queue, tex: &wgpu::Texture, y: u32, w: u32, h: u32, data: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d { x: 0, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

pub(crate) fn net_uniforms(nets: &NetTable) -> ([f32; 4], u32, f32) {
    let (hl_color, has_hl_color) = match nets.highlight_color() {
        Some(c) => (c, 2u32),
        None => ([0.0, 0.0, 0.0, 0.0], 0u32),
    };
    let has_highlight = u32::from(nets.has_highlight()) | has_hl_color;
    (hl_color, has_highlight, nets.dim_intensity())
}

pub(crate) fn create_net_texture(device: &wgpu::Device, (w, h): (u32, u32)) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("net table"),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_table_packs_to_1x1_zero() {
        let t = NetTable::new();
        assert!(t.is_empty());
        assert!(!t.has_highlight());
        assert_eq!(t.highlight_color(), None);
        assert_eq!(t.dim_intensity(), DEFAULT_DIM_INTENSITY);
        assert_eq!(t.pack_rgba8(), ((1, 1), vec![0, 0, 0, 0]));
    }

    #[test]
    fn changed_rows_only_includes_modified_rows() {
        let mut a = NetTable::new();
        a.set_color(1, Some([1.0, 0.0, 0.0]));
        a.set_masked(NET_TABLE_WIDTH * 3 + 7, true);

        let mut b = a.clone();
        b.set_highlighted(NET_TABLE_WIDTH * 3 + 7, true);
        let rows = changed_rows(&a.entries, &b.entries);
        assert_eq!(rows, BTreeSet::from([3]));
        assert!(changed_rows(&b.entries, &b.entries).is_empty());
    }

    #[test]
    fn clearing_flags_removes_sparse_entry() {
        let mut t = NetTable::new();
        t.set_highlighted(42, true);
        assert_eq!(t.len(), 1);
        assert!(t.has_highlight());
        t.set_highlighted(42, false);
        assert!(t.is_empty());
        assert!(!t.has_highlight());
    }

    #[test]
    fn pack_encodes_color_and_all_flags() {
        let mut t = NetTable::new();
        t.set_color(3, Some([1.0, 0.5, 0.0]));
        t.set_highlighted(3, true);
        t.set_dimmed(3, true);
        t.set_masked(3, true);

        let ((w, h), data) = t.pack_rgba8();
        assert_eq!((w, h), (NET_TABLE_WIDTH, 1));
        assert_eq!(
            &data[12..16],
            &[255, 128, 0, NET_FLAG_COLOR | NET_FLAG_HIGHLIGHTED | NET_FLAG_DIMMED | NET_FLAG_MASKED]
        );
    }

    #[test]
    fn high_net_id_grows_rows() {
        let mut t = NetTable::new();
        let net = NET_TABLE_WIDTH * 2 + 5;
        t.set_masked(net, true);
        let ((w, h), data) = t.pack_rgba8();
        assert_eq!((w, h), (NET_TABLE_WIDTH, 3));
        let off = (net as usize) * 4;
        assert_eq!(&data[off..off + 4], &[0, 0, 0, NET_FLAG_MASKED]);
    }

    #[test]
    fn dim_intensity_clamps_and_ignores_nan() {
        let mut t = NetTable::new();
        t.set_dim_intensity(1.5);
        assert_eq!(t.dim_intensity(), 1.0);
        t.set_dim_intensity(-0.2);
        assert_eq!(t.dim_intensity(), 0.0);
        t.set_dim_intensity(0.45);
        t.set_dim_intensity(f32::NAN);
        assert_eq!(t.dim_intensity(), 0.45);
    }
}
