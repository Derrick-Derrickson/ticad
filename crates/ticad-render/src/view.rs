//! View specification: region, token budget, layers, theme, highlight. Plus the image type,
//! token math and PNG encoding.

use crate::aa::Antialiasing;
use crate::classes::ClassTable;
use crate::nets::NetTable;
use crate::scene::SceneLayer;
use ticad_model::{Board, LayerId};

/// Vision-token cost model. Claude bills images at about `w*h/750` tokens; the long edge is
/// limited (larger images get downscaled server-side, wasting detail).
#[derive(Clone, Copy, Debug)]
pub struct TokenModel {
    pub px_per_token: f64,
    pub max_edge: u32,
}

impl Default for TokenModel {
    fn default() -> Self {
        TokenModel { px_per_token: 750.0, max_edge: 1568 }
    }
}

impl TokenModel {
    /// Pixel dimensions for a region aspect ratio (w/h) and a token budget.
    pub fn px_for_tokens(&self, tokens: u32, aspect: f64) -> (u32, u32) {
        let area = (tokens.max(1) as f64) * self.px_per_token;
        let mut w = (area * aspect).sqrt();
        let mut h = (area / aspect).sqrt();
        let m = w.max(h);
        if m > self.max_edge as f64 {
            let k = self.max_edge as f64 / m;
            w *= k;
            h *= k;
        }
        ((w.floor() as u32).max(1), (h.floor() as u32).max(1))
    }
    pub fn tokens_for_px(&self, w: u32, h: u32) -> u32 {
        ((w as f64 * h as f64) / self.px_per_token).ceil() as u32
    }
}

/// A fully resolved render request.
#[derive(Clone, Debug)]
pub struct View {
    pub center_mm: (f64, f64),
    pub size_mm: (f64, f64),
    pub px: (u32, u32),
    /// Draw order, bottom first, with RGBA colour.
    pub layers: Vec<(SceneLayer, [f32; 4])>,
    pub background: [f32; 3],
    pub nets: NetTable,
    pub classes: ClassTable,
    pub antialiasing: Antialiasing,
}

impl View {
    /// Pixel -> board mm.
    pub fn px_to_mm(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.center_mm.0 - self.size_mm.0 / 2.0 + x * self.size_mm.0 / self.px.0 as f64,
            self.center_mm.1 - self.size_mm.1 / 2.0 + y * self.size_mm.1 / self.px.1 as f64,
        )
    }
    /// Board mm -> pixel.
    pub fn mm_to_px(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - (self.center_mm.0 - self.size_mm.0 / 2.0)) * self.px.0 as f64 / self.size_mm.0,
            (y - (self.center_mm.1 - self.size_mm.1 / 2.0)) * self.px.1 as f64 / self.size_mm.1,
        )
    }
    pub fn mm_per_px(&self) -> f64 {
        self.size_mm.0 / self.px.0 as f64
    }
}

/// Layer filter presets.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerFilter {
    /// Copper + edge + silk + courtyard (default AI view).
    Default,
    Copper,
    All,
    /// Explicit list.
    Only(Vec<LayerId>),
}

/// High-level request, as an AI/MCP caller would phrase it.
#[derive(Clone, Debug)]
pub struct ViewRequest {
    pub center_mm: Option<(f64, f64)>,
    pub size_mm: Option<(f64, f64)>,
    pub tokens: Option<u32>,
    pub px: Option<(u32, u32)>,
    pub layers: LayerFilter,
    /// Layer drawn on top and at full brightness.
    pub active: Option<LayerId>,
    pub highlight_net: Option<u32>,
    pub grid: bool,
    /// Placement density heatmap overlay (drawn by the engine).
    pub heat: bool,
    /// Pad-number and reference labels where they fit on screen (drawn by the engine).
    pub labels: bool,
}

impl Default for ViewRequest {
    fn default() -> Self {
        ViewRequest { center_mm: None, size_mm: None, tokens: None, px: None, layers: LayerFilter::Default, active: None, highlight_net: None, grid: true, heat: false, labels: true }
    }
}

/// Distinct, high-contrast palette for copper layers (in stack order).
const COPPER: [[f32; 3]; 12] = [
    [0.86, 0.20, 0.18], // F.Cu red
    [0.95, 0.75, 0.10], // In1 gold
    [0.20, 0.75, 0.30], // In2 green
    [0.75, 0.30, 0.85], // In3 violet
    [0.10, 0.75, 0.80], // In4 cyan
    [0.95, 0.50, 0.15], // In5 orange
    [0.55, 0.85, 0.20], // In6 lime
    [0.95, 0.40, 0.65], // In7 pink
    [0.45, 0.55, 0.95], // In8 periwinkle
    [0.70, 0.55, 0.35], // In9 tan
    [0.40, 0.90, 0.70], // In10 mint
    [0.25, 0.45, 0.95], // B.Cu blue (used for last)
];

pub fn copper_color(i: usize, n: usize) -> [f32; 3] {
    if i + 1 == n && n > 1 {
        return COPPER[11];
    }
    COPPER[i.min(10)]
}

fn rgba(c: [f32; 3], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

fn mix(c: [f32; 3], bg: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k + bg[0] * (1.0 - k), c[1] * k + bg[1] * (1.0 - k), c[2] * k + bg[2] * (1.0 - k)]
}

pub const BACKGROUND: [f32; 3] = [0.02, 0.02, 0.03];

impl ViewRequest {
    /// Resolve into a concrete [`View`] for a board.
    pub fn resolve(&self, b: &Board, tm: &TokenModel) -> View {
        let margin = 1.0;
        let (center, size) = match (self.center_mm, self.size_mm) {
            (Some(c), Some(s)) => (c, s),
            (Some(c), None) => (c, (10.0, 10.0)),
            (None, s) => {
                let bb = b.bbox();
                let c = (ticad_model::to_mm(bb.center().x), ticad_model::to_mm(bb.center().y));
                let s = s.unwrap_or((ticad_model::to_mm(bb.width()) + 2.0 * margin, ticad_model::to_mm(bb.height()) + 2.0 * margin));
                (c, s)
            }
        };
        let size = (size.0.max(1e-4), size.1.max(1e-4));
        let px = match (self.px, self.tokens) {
            (Some(p), _) => p,
            (None, t) => tm.px_for_tokens(t.unwrap_or(1024), size.0 / size.1),
        };
        // Keep square pixels: adjust region to the pixel aspect.
        let mmpp = (size.0 / px.0 as f64).max(size.1 / px.1 as f64);
        let size = (mmpp * px.0 as f64, mmpp * px.1 as f64);

        let stack = b.copper_stack();
        let n = stack.len();
        let bg = BACKGROUND;
        let wanted = |l: LayerId| -> bool {
            match &self.layers {
                LayerFilter::All => true,
                LayerFilter::Copper => l.is_copper() || l == LayerId::EDGE_CUTS,
                LayerFilter::Only(v) => v.contains(&l),
                LayerFilter::Default => {
                    l.is_copper()
                        || matches!(l, LayerId::EDGE_CUTS | LayerId::F_SILKS | LayerId::B_SILKS | LayerId::F_CRTYD | LayerId::B_CRTYD)
                }
            }
        };
        let active = self.active.unwrap_or(LayerId::F_CU);
        let mut layers = Vec::new();
        // Back non-copper first.
        for (l, c) in [(LayerId::B_FAB, [0.35, 0.35, 0.55]), (LayerId::B_CRTYD, [0.45, 0.30, 0.55]), (LayerId::B_SILKS, [0.55, 0.50, 0.80])] {
            if wanted(l) {
                layers.push((SceneLayer::Board(l), rgba(c, 1.0)));
            }
        }
        // Copper, bottom of stack first, active layer last.
        let mut cu: Vec<(usize, LayerId)> = stack.iter().copied().enumerate().filter(|(_, l)| wanted(*l)).collect();
        cu.reverse();
        cu.sort_by_key(|(_, l)| *l == active);
        // Zone fills of every layer go underneath all copper, subdued, so pours never hide
        // tracks and pads on other layers.
        for &(i, l) in &cu {
            let base = copper_color(i, n);
            let k = if l == active { 0.30 } else { 0.18 };
            layers.push((SceneLayer::ZoneFill(l), rgba(mix(base, bg, k), 1.0)));
        }
        for (i, l) in cu {
            let base = copper_color(i, n);
            let c = if l == active { base } else { mix(base, bg, 0.55) };
            layers.push((SceneLayer::Board(l), rgba(c, 1.0)));
        }
        if b.copper_layers().iter().any(wanted) {
            layers.push((SceneLayer::Holes, rgba([0.75, 0.75, 0.75], 1.0)));
        }
        for (l, c) in [
            (LayerId::F_FAB, [0.60, 0.60, 0.35]),
            (LayerId::F_CRTYD, [0.85, 0.45, 0.85]),
            (LayerId::F_SILKS, [0.90, 0.90, 0.90]),
            (LayerId::DWGS_USER, [0.6, 0.6, 0.6]),
            (LayerId::CMTS_USER, [0.4, 0.5, 0.8]),
            (LayerId::MARGIN, [0.8, 0.4, 0.8]),
            (LayerId::EDGE_CUTS, [0.95, 0.90, 0.20]),
        ] {
            if wanted(l) {
                layers.push((SceneLayer::Board(l), rgba(c, 1.0)));
            }
        }
        if !b.wire_bonds.is_empty() && b.copper_layers().iter().any(wanted) {
            layers.push((SceneLayer::WireBonds, rgba([0.91, 0.77, 0.28], 1.0)));
        }
        let mut nets = NetTable::new();
        if let Some(id) = self.highlight_net.filter(|&id| id != 0) {
            nets.set_highlighted(id, true);
            nets.set_highlight_color(Some([1.0, 1.0, 1.0, 1.0]));
            nets.set_dim_intensity(0.4);
        }
        View {
            center_mm: center,
            size_mm: size,
            px,
            layers,
            background: bg,
            nets,
            classes: ClassTable::default(),
            antialiasing: Antialiasing::default(),
        }
    }
}

/// RGBA8 image.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut w = enc.write_header().expect("png header");
            let rgb: Vec<u8> = self.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            w.write_image_data(&rgb).expect("png data");
        }
        out
    }
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
    pub fn put(&mut self, x: i64, y: i64, c: [u8; 3], a: f32) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }
        let i = ((y as u32 * self.width + x as u32) * 4) as usize;
        for (dst, &src) in self.rgba[i..i + 3].iter_mut().zip(&c) {
            *dst = (*dst as f32 * (1.0 - a) + src as f32 * a).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_math() {
        let tm = TokenModel::default();
        let (w, h) = tm.px_for_tokens(1, 1.0);
        assert!((26..=28).contains(&w) && w == h);
        let (w, h) = tm.px_for_tokens(1600, 1.0);
        assert!(tm.tokens_for_px(w, h) <= 1601 && w <= 1568);
        let (w, h) = tm.px_for_tokens(100_000, 2.0);
        assert_eq!(w, 1568);
        assert_eq!(h, 784);
    }
}
