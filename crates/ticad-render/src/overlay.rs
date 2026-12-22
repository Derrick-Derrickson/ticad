//! Overlays drawn over cached layer images: display list primitives, UI guide tokens,
//! stroke patterns, and the legacy labelled mm grid / markers / text labels.

use crate::classes::ObjectClass;
use crate::view::{Image, View};

/// Theme variant for resolving UI guide overlay colour tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayTheme {
    Dark,
    Light,
}

/// Semantic overlay colour tokens from the UI design guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayToken {
    Grid,
    Cursor,
    Selection,
    Hover,
    Highlight,
    Ratsnest,
    Error,
    Warning,
    Info,
    Agent,
    Origin,
}

/// Resolved RGBA8 colour palette for overlay tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayPalette {
    pub grid: [u8; 4],
    pub cursor: [u8; 4],
    pub selection: [u8; 4],
    pub hover: [u8; 4],
    pub highlight: [u8; 4],
    pub ratsnest: [u8; 4],
    pub error: [u8; 4],
    pub warning: [u8; 4],
    pub info: [u8; 4],
    pub agent: [u8; 4],
    pub origin: [u8; 4],
}

impl OverlayPalette {
    /// Standard dark-theme overlay tokens from the UI design guide.
    pub const fn dark() -> Self {
        Self {
            grid: [0x4A, 0x50, 0x55, 255],
            cursor: [0xFC, 0xFC, 0xFC, 255],
            selection: [0xFC, 0xFC, 0xFC, 255],
            hover: [0x3D, 0xAE, 0xE9, 255],
            highlight: [0x3D, 0xAE, 0xE9, 255],
            ratsnest: [0xA1, 0xA9, 0xB1, 255],
            error: [0xF0, 0x66, 0x74, 255],
            warning: [0xF6, 0x74, 0x00, 255],
            info: [0x3D, 0xAE, 0xE9, 255],
            agent: [0x9B, 0x59, 0xB6, 255],
            origin: [0xFC, 0xFC, 0xFC, 255],
        }
    }

    /// Standard light-theme overlay tokens from the UI design guide.
    pub const fn light() -> Self {
        Self {
            grid: [0xB8, 0xBC, 0xC0, 255],
            cursor: [0x23, 0x26, 0x29, 255],
            selection: [0x00, 0x00, 0x00, 255],
            hover: [0x1D, 0x6A, 0xA0, 255],
            highlight: [0x1D, 0x6A, 0xA0, 255],
            ratsnest: [0x5C, 0x66, 0x70, 255],
            error: [0xB0, 0x37, 0x45, 255],
            warning: [0xA3, 0x4C, 0x00, 255],
            info: [0x1D, 0x6A, 0xA0, 255],
            agent: [0x7B, 0x3F, 0x99, 255],
            origin: [0x23, 0x26, 0x29, 255],
        }
    }

    /// Palette for the given theme.
    pub const fn for_theme(theme: OverlayTheme) -> Self {
        match theme {
            OverlayTheme::Dark => Self::dark(),
            OverlayTheme::Light => Self::light(),
        }
    }

    /// Look up the RGBA8 colour for a semantic token.
    pub const fn color(&self, token: OverlayToken) -> [u8; 4] {
        match token {
            OverlayToken::Grid => self.grid,
            OverlayToken::Cursor => self.cursor,
            OverlayToken::Selection => self.selection,
            OverlayToken::Hover => self.hover,
            OverlayToken::Highlight => self.highlight,
            OverlayToken::Ratsnest => self.ratsnest,
            OverlayToken::Error => self.error,
            OverlayToken::Warning => self.warning,
            OverlayToken::Info => self.info,
            OverlayToken::Agent => self.agent,
            OverlayToken::Origin => self.origin,
        }
    }
}

impl Default for OverlayPalette {
    fn default() -> Self {
        Self::dark()
    }
}

/// Colour specification for an overlay primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayColor {
    Token(OverlayToken),
    TokenAlpha(OverlayToken, u8),
    Rgba([u8; 4]),
}

impl OverlayColor {
    /// Resolve to `[r, g, b, a]` against `palette`.
    pub const fn resolve(self, palette: &OverlayPalette) -> [u8; 4] {
        match self {
            Self::Token(t) => palette.color(t),
            Self::TokenAlpha(t, a) => {
                let c = palette.color(t);
                [c[0], c[1], c[2], a]
            }
            Self::Rgba(c) => c,
        }
    }
}

impl From<OverlayToken> for OverlayColor {
    fn from(t: OverlayToken) -> Self {
        Self::Token(t)
    }
}

impl From<[u8; 4]> for OverlayColor {
    fn from(c: [u8; 4]) -> Self {
        Self::Rgba(c)
    }
}

impl From<[u8; 3]> for OverlayColor {
    fn from(c: [u8; 3]) -> Self {
        Self::Rgba([c[0], c[1], c[2], 255])
    }
}

/// Stroke pattern for overlay lines, polylines, rectangles, and circles.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum StrokePattern {
    #[default]
    Solid,
    Dashed { dash_px: f32, gap_px: f32 },
    Dotted { step_px: f32 },
}

impl StrokePattern {
    fn covers(self, s_px: f32, width_px: f32) -> bool {
        match self {
            Self::Solid => true,
            Self::Dashed { dash_px, gap_px } => {
                let period = dash_px + gap_px;
                if period <= 0.0 {
                    return true;
                }
                s_px.rem_euclid(period) < dash_px
            }
            Self::Dotted { step_px } => {
                if step_px <= 0.0 {
                    return true;
                }
                let dot = width_px.max(1.5);
                s_px.rem_euclid(step_px) < dot
            }
        }
    }
}

/// Distinct constant-size glyph shapes (UIG-045, UIG-046).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphKind {
    Cross,
    Diamond,
    Triangle,
    Circle,
    Square,
    Lock,
}

/// Corner of a [`OverlayPrimitive::TextLabel`] bounding box anchored at `at_mm + offset_px`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelAnchor {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// A single primitive in an [`OverlayList`], positioned in board millimetres.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayPrimitive {
    Line {
        a_mm: (f64, f64),
        b_mm: (f64, f64),
        color: OverlayColor,
        width_px: f32,
        pattern: StrokePattern,
    },
    Polyline {
        points_mm: Vec<(f64, f64)>,
        closed: bool,
        color: OverlayColor,
        width_px: f32,
        pattern: StrokePattern,
    },
    Rect {
        min_mm: (f64, f64),
        max_mm: (f64, f64),
        stroke: Option<OverlayColor>,
        fill: Option<OverlayColor>,
        width_px: f32,
        pattern: StrokePattern,
    },
    Circle {
        center_mm: (f64, f64),
        radius_mm: f64,
        stroke: Option<OverlayColor>,
        fill: Option<OverlayColor>,
        width_px: f32,
        pattern: StrokePattern,
    },
    TextLabel {
        at_mm: (f64, f64),
        offset_px: (i64, i64),
        text: String,
        color: OverlayColor,
        bg_color: Option<OverlayColor>,
        scale: i64,
        anchor: LabelAnchor,
    },
    GlyphMarker {
        at_mm: (f64, f64),
        kind: GlyphKind,
        color: OverlayColor,
        size_px: f32,
        label: Option<String>,
        halo: bool,
    },
}

/// Per-frame display list of overlay primitives submitted from editor state.
#[derive(Clone, Debug, Default)]
pub struct OverlayList {
    pub primitives: Vec<OverlayPrimitive>,
}

impl OverlayList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self { primitives: Vec::with_capacity(cap) }
    }

    pub fn clear(&mut self) {
        self.primitives.clear();
    }

    pub fn len(&self) -> usize {
        self.primitives.len()
    }

    pub fn is_empty(&self) -> bool {
        self.primitives.is_empty()
    }

    /// Cap primitive count to keep the per-frame overlay pass bounded.
    pub fn truncate(&mut self, max: usize) {
        self.primitives.truncate(max);
    }

    pub fn push(&mut self, p: OverlayPrimitive) {
        self.primitives.push(p);
    }

    pub fn line(
        &mut self,
        a_mm: (f64, f64),
        b_mm: (f64, f64),
        color: OverlayColor,
        width_px: f32,
        pattern: StrokePattern,
    ) {
        self.primitives.push(OverlayPrimitive::Line { a_mm, b_mm, color, width_px, pattern });
    }

    pub fn polyline(
        &mut self,
        points_mm: Vec<(f64, f64)>,
        closed: bool,
        color: OverlayColor,
        width_px: f32,
        pattern: StrokePattern,
    ) {
        self.primitives.push(OverlayPrimitive::Polyline { points_mm, closed, color, width_px, pattern });
    }

    pub fn rect(
        &mut self,
        min_mm: (f64, f64),
        max_mm: (f64, f64),
        stroke: Option<OverlayColor>,
        fill: Option<OverlayColor>,
        width_px: f32,
        pattern: StrokePattern,
    ) {
        self.primitives.push(OverlayPrimitive::Rect { min_mm, max_mm, stroke, fill, width_px, pattern });
    }

    pub fn circle(
        &mut self,
        center_mm: (f64, f64),
        radius_mm: f64,
        stroke: Option<OverlayColor>,
        fill: Option<OverlayColor>,
        width_px: f32,
        pattern: StrokePattern,
    ) {
        self.primitives.push(OverlayPrimitive::Circle { center_mm, radius_mm, stroke, fill, width_px, pattern });
    }

    pub fn text_label(
        &mut self,
        at_mm: (f64, f64),
        offset_px: (i64, i64),
        text: String,
        color: OverlayColor,
        bg_color: Option<OverlayColor>,
        scale: i64,
    ) {
        self.text_label_anchored(
            at_mm,
            offset_px,
            text,
            color,
            bg_color,
            scale,
            LabelAnchor::TopLeft,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_label_anchored(
        &mut self,
        at_mm: (f64, f64),
        offset_px: (i64, i64),
        text: String,
        color: OverlayColor,
        bg_color: Option<OverlayColor>,
        scale: i64,
        anchor: LabelAnchor,
    ) {
        self.primitives.push(OverlayPrimitive::TextLabel {
            at_mm,
            offset_px,
            text,
            color,
            bg_color,
            scale,
            anchor,
        });
    }

    pub fn glyph_marker(
        &mut self,
        at_mm: (f64, f64),
        kind: GlyphKind,
        color: OverlayColor,
        size_px: f32,
        label: Option<String>,
    ) {
        self.primitives.push(OverlayPrimitive::GlyphMarker {
            at_mm,
            kind,
            color,
            size_px,
            label,
            halo: false,
        });
    }

    /// Push a [`OverlayPrimitive::GlyphMarker`] with a contrasting outline halo behind it.
    pub fn glyph_marker_with_halo(
        &mut self,
        at_mm: (f64, f64),
        kind: GlyphKind,
        color: OverlayColor,
        size_px: f32,
        label: Option<String>,
    ) {
        self.primitives.push(OverlayPrimitive::GlyphMarker {
            at_mm,
            kind,
            color,
            size_px,
            label,
            halo: true,
        });
    }
}

/// Caches the rendered board-layer [`Image`] so per-frame overlay updates do not re-render layers.
#[derive(Clone, Default)]
pub struct LayerImageCache {
    key: Option<u64>,
    image: Option<Image>,
    layer_render_count: usize,
}

impl LayerImageCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of times the layer render callback has been invoked.
    pub fn layer_render_count(&self) -> usize {
        self.layer_render_count
    }

    /// Force the next [`Self::draw_frame`] call to re-render the cached layers.
    pub fn invalidate(&mut self) {
        self.key = None;
        self.image = None;
    }

    /// Draw `list` over the cached layer image for `key`, calling `render_layers` only on a cache miss.
    pub fn draw_frame(
        &mut self,
        key: u64,
        render_layers: impl FnOnce() -> Image,
        view: &View,
        list: &OverlayList,
        palette: &OverlayPalette,
    ) -> Image {
        if self.key != Some(key) || self.image.is_none() {
            self.image = Some(render_layers());
            self.key = Some(key);
            self.layer_render_count += 1;
        }
        let base = self.image.as_ref().expect("cached image populated");
        render_over(base, view, list, palette)
    }
}

/// Clone `cached_layers` and draw `list` on top of it without modifying `cached_layers`.
pub fn render_over(
    cached_layers: &Image,
    view: &View,
    list: &OverlayList,
    palette: &OverlayPalette,
) -> Image {
    let mut out = cached_layers.clone();
    draw_overlays(&mut out, view, list, palette);
    out
}

fn overlay_class(prim: &OverlayPrimitive) -> Option<ObjectClass> {
    match prim {
        OverlayPrimitive::Line { color: OverlayColor::Token(OverlayToken::Ratsnest), .. }
        | OverlayPrimitive::Polyline { color: OverlayColor::Token(OverlayToken::Ratsnest), .. } => {
            Some(ObjectClass::Ratsnest)
        }
        OverlayPrimitive::GlyphMarker {
            color: OverlayColor::Token(OverlayToken::Error | OverlayToken::Warning),
            ..
        } => Some(ObjectClass::DrcMarker),
        _ => None,
    }
}

/// Draw all primitives in `list` onto `img` using `view` and `palette`.
pub fn draw_overlays(
    img: &mut Image,
    view: &View,
    list: &OverlayList,
    palette: &OverlayPalette,
) {
    if img.width == 0 || img.height == 0 {
        return;
    }
    for prim in &list.primitives {
        if let Some(cls) = overlay_class(prim)
            && (!view.classes.is_visible(cls) || view.classes.opacity(cls) <= 0.0)
        {
            continue;
        }
        match prim {
            OverlayPrimitive::Line { a_mm, b_mm, color, width_px, pattern } => {
                let a = mm_to_px_f32(view, *a_mm);
                let b = mm_to_px_f32(view, *b_mm);
                draw_line_px(img, a, b, color.resolve(palette), *width_px, *pattern);
            }
            OverlayPrimitive::Polyline { points_mm, closed, color, width_px, pattern } => {
                if points_mm.len() < 2 {
                    continue;
                }
                let rgba = color.resolve(palette);
                for w in points_mm.windows(2) {
                    let a = mm_to_px_f32(view, w[0]);
                    let b = mm_to_px_f32(view, w[1]);
                    draw_line_px(img, a, b, rgba, *width_px, *pattern);
                }
                if *closed && points_mm.len() >= 3 {
                    let a = mm_to_px_f32(view, *points_mm.last().unwrap());
                    let b = mm_to_px_f32(view, points_mm[0]);
                    draw_line_px(img, a, b, rgba, *width_px, *pattern);
                }
            }
            OverlayPrimitive::Rect { min_mm, max_mm, stroke, fill, width_px, pattern } => {
                let p0 = mm_to_px_f32(view, *min_mm);
                let p1 = mm_to_px_f32(view, *max_mm);
                let (x0, x1) = (p0.0.min(p1.0), p0.0.max(p1.0));
                let (y0, y1) = (p0.1.min(p1.1), p0.1.max(p1.1));
                if let Some(fc) = fill {
                    fill_rect_px(img, x0, y0, x1, y1, fc.resolve(palette));
                }
                if let Some(sc) = stroke {
                    let rgba = sc.resolve(palette);
                    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
                    for i in 0..4 {
                        draw_line_px(img, corners[i], corners[(i + 1) % 4], rgba, *width_px, *pattern);
                    }
                }
            }
            OverlayPrimitive::Circle { center_mm, radius_mm, stroke, fill, width_px, pattern } => {
                if *radius_mm <= 0.0 {
                    continue;
                }
                let c = mm_to_px_f32(view, *center_mm);
                let r_px = (*radius_mm / view.mm_per_px().abs()) as f32;
                if let Some(fc) = fill {
                    fill_circle_px(img, c, r_px, fc.resolve(palette));
                }
                if let Some(sc) = stroke {
                    stroke_circle_px(img, c, r_px, sc.resolve(palette), *width_px, *pattern);
                }
            }
            OverlayPrimitive::TextLabel { at_mm, offset_px, text, color, bg_color, scale, anchor } => {
                let p = mm_to_px_f32(view, *at_mm);
                let x = p.0.round() as i64 + offset_px.0;
                let y = p.1.round() as i64 + offset_px.1;
                let fg = color.resolve(palette);
                let bg = bg_color.map(|c| c.resolve(palette));
                draw_label_rgba(img, x, y, text, fg, bg, (*scale).max(1), *anchor);
            }
            OverlayPrimitive::GlyphMarker { at_mm, kind, color, size_px, label, halo } => {
                let c = mm_to_px_f32(view, *at_mm);
                let rgba = color.resolve(palette);
                let sz = size_px.clamp(4.0, 64.0);
                draw_glyph_px(img, c, *kind, rgba, sz, *halo);
                if let Some(l) = label {
                    let x = (c.0 + sz * 0.5 + 3.0).round() as i64;
                    let y = (c.1 - 4.0).round() as i64;
                    draw_label_rgba(img, x, y, l, rgba, Some([0, 0, 0, 180]), 1, LabelAnchor::TopLeft);
                }
            }
        }
    }
}

fn mm_to_px_f32(view: &View, p_mm: (f64, f64)) -> (f32, f32) {
    let (px, py) = view.mm_to_px(p_mm.0, p_mm.1);
    (px as f32, py as f32)
}

/// Liang-Barsky clip of `(a, b)` to `[min_x, max_x] x [min_y, max_y]`.
/// Returns clipped `(t0, t1)` in `[0.0, 1.0]`, or `None` if completely outside.
fn clip_segment(
    a: (f32, f32),
    b: (f32, f32),
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> Option<(f32, f32)> {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    let checks = [(-dx, a.0 - min_x), (dx, max_x - a.0), (-dy, a.1 - min_y), (dy, max_y - a.1)];
    for (p, q) in checks {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    Some((t0, t1))
}

fn draw_line_px(
    img: &mut Image,
    a: (f32, f32),
    b: (f32, f32),
    rgba: [u8; 4],
    width_px: f32,
    pattern: StrokePattern,
) {
    if rgba[3] == 0 {
        return;
    }
    let radius = (width_px.max(0.5) * 0.5).max(0.5);
    let margin = radius + 1.5;
    let w = img.width as f32;
    let h = img.height as f32;
    let Some((t0, t1)) = clip_segment(a, b, -margin, -margin, w + margin, h + margin) else {
        return;
    };

    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let len = (abx * abx + aby * aby).sqrt();
    let ca = (a.0 + abx * t0, a.1 + aby * t0);
    let cb = (a.0 + abx * t1, a.1 + aby * t1);

    let y_min = (ca.1.min(cb.1) - margin).floor().max(0.0) as i64;
    let y_max = (ca.1.max(cb.1) + margin).ceil().min(h - 1.0) as i64;
    let x_bound_min = (ca.0.min(cb.0) - margin).floor().max(0.0) as i64;
    let x_bound_max = (ca.0.max(cb.0) + margin).ceil().min(w - 1.0) as i64;

    let l2 = abx * abx + aby * aby;
    let rgb = [rgba[0], rgba[1], rgba[2]];
    let alpha = rgba[3] as f32 / 255.0;
    let dy_clipped = cb.1 - ca.1;

    for py in y_min..=y_max {
        let fy = py as f32 + 0.5;
        let (x0, x1) = if dy_clipped.abs() > 1e-3 {
            let t = ((fy - ca.1) / dy_clipped).clamp(0.0, 1.0);
            let xc = ca.0 + (cb.0 - ca.0) * t;
            let slope_pad = margin * (len / aby.abs().max(1e-3)).min(1e4);
            let span = slope_pad.min(w);
            (
                ((xc - span).floor() as i64).max(x_bound_min),
                ((xc + span).ceil() as i64).min(x_bound_max),
            )
        } else {
            (x_bound_min, x_bound_max)
        };

        for px in x0..=x1 {
            let fx = px as f32 + 0.5;
            let t = if l2 > 1e-9 {
                ((fx - a.0) * abx + (fy - a.1) * aby) / l2
            } else {
                0.0
            };
            let tc = t.clamp(0.0, 1.0);
            let proj_x = a.0 + abx * tc;
            let proj_y = a.1 + aby * tc;
            let d = ((fx - proj_x).powi(2) + (fy - proj_y).powi(2)).sqrt();
            let cov = (radius + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 && pattern.covers(tc * len, width_px) {
                img.put(px, py, rgb, alpha * cov);
            }
        }
    }
}

fn fill_rect_px(img: &mut Image, x0: f32, y0: f32, x1: f32, y1: f32, rgba: [u8; 4]) {
    if rgba[3] == 0 {
        return;
    }
    let ix0 = x0.floor().max(0.0) as i64;
    let iy0 = y0.floor().max(0.0) as i64;
    let ix1 = x1.ceil().min(img.width as f32 - 1.0) as i64;
    let iy1 = y1.ceil().min(img.height as f32 - 1.0) as i64;
    let rgb = [rgba[0], rgba[1], rgba[2]];
    let alpha = rgba[3] as f32 / 255.0;
    for py in iy0..=iy1 {
        for px in ix0..=ix1 {
            img.put(px, py, rgb, alpha);
        }
    }
}

fn fill_circle_px(img: &mut Image, center: (f32, f32), radius_px: f32, rgba: [u8; 4]) {
    if rgba[3] == 0 || radius_px <= 0.0 {
        return;
    }
    let margin = radius_px + 1.0;
    let y_min = (center.1 - margin).floor().max(0.0) as i64;
    let y_max = (center.1 + margin).ceil().min(img.height as f32 - 1.0) as i64;
    let x_min = (center.0 - margin).floor().max(0.0) as i64;
    let x_max = (center.0 + margin).ceil().min(img.width as f32 - 1.0) as i64;
    let rgb = [rgba[0], rgba[1], rgba[2]];
    let alpha = rgba[3] as f32 / 255.0;
    for py in y_min..=y_max {
        let dy = (py as f32 + 0.5) - center.1;
        for px in x_min..=x_max {
            let dx = (px as f32 + 0.5) - center.0;
            let d = (dx * dx + dy * dy).sqrt();
            let cov = (radius_px + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                img.put(px, py, rgb, alpha * cov);
            }
        }
    }
}

fn stroke_circle_px(
    img: &mut Image,
    center: (f32, f32),
    radius_px: f32,
    rgba: [u8; 4],
    width_px: f32,
    pattern: StrokePattern,
) {
    if rgba[3] == 0 || radius_px <= 0.0 {
        return;
    }
    let half_w = (width_px.max(0.5) * 0.5).max(0.5);
    let outer = radius_px + half_w + 1.0;
    let inner = (radius_px - half_w - 1.0).max(0.0);
    let y_min = (center.1 - outer).floor().max(0.0) as i64;
    let y_max = (center.1 + outer).ceil().min(img.height as f32 - 1.0) as i64;
    let w_max = img.width as i64 - 1;
    let rgb = [rgba[0], rgba[1], rgba[2]];
    let alpha = rgba[3] as f32 / 255.0;

    for py in y_min..=y_max {
        let dy = (py as f32 + 0.5) - center.1;
        let dy2 = dy * dy;
        let outer_dx = (outer * outer - dy2).max(0.0).sqrt();
        let inner_dx = if dy.abs() < inner { (inner * inner - dy2).max(0.0).sqrt() } else { 0.0 };

        let spans = if inner_dx > 0.5 {
            [
                ((center.0 - outer_dx).floor() as i64, (center.0 - inner_dx).ceil() as i64),
                ((center.0 + inner_dx).floor() as i64, (center.0 + outer_dx).ceil() as i64),
            ]
        } else {
            [
                ((center.0 - outer_dx).floor() as i64, (center.0 + outer_dx).ceil() as i64),
                (1, 0),
            ]
        };

        for (sx0, sx1) in spans {
            for px in sx0.max(0)..=sx1.min(w_max) {
                let dx = (px as f32 + 0.5) - center.0;
                let d = (dx * dx + dy2).sqrt();
                let ring_d = (d - radius_px).abs();
                let cov = (half_w + 0.5 - ring_d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let s_px = (dy.atan2(dx) + std::f32::consts::PI) * radius_px;
                    if pattern.covers(s_px, width_px) {
                        img.put(px, py, rgb, alpha * cov);
                    }
                }
            }
        }
    }
}

/// Contrasting halo RGBA colour behind violation glyphs so they maintain >= 3:1 contrast
/// against any copper layer colour in both dark and light themes.
pub fn glyph_halo_rgba(rgba: [u8; 4]) -> [u8; 4] {
    let channel = |v: u8| -> f32 {
        let s = v as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let lum = 0.2126 * channel(rgba[0]) + 0.7152 * channel(rgba[1]) + 0.0722 * channel(rgba[2]);
    if lum > 0.18 { [0x00, 0x10, 0x23, 255] } else { [0xFC, 0xFC, 0xFC, 255] }
}

fn draw_glyph_px(
    img: &mut Image,
    c: (f32, f32),
    kind: GlyphKind,
    rgba: [u8; 4],
    size_px: f32,
    halo: bool,
) {
    if halo {
        let halo_rgba = glyph_halo_rgba(rgba);
        draw_glyph_strokes(img, c, kind, halo_rgba, size_px, 4.5);
    }
    draw_glyph_strokes(img, c, kind, rgba, size_px, 1.5);
}

fn draw_glyph_strokes(
    img: &mut Image,
    c: (f32, f32),
    kind: GlyphKind,
    rgba: [u8; 4],
    size_px: f32,
    w: f32,
) {
    let half = size_px * 0.5;
    match kind {
        GlyphKind::Cross => {
            draw_line_px(img, (c.0 - half, c.1), (c.0 + half, c.1), rgba, w, StrokePattern::Solid);
            draw_line_px(img, (c.0, c.1 - half), (c.0, c.1 + half), rgba, w, StrokePattern::Solid);
        }
        GlyphKind::Diamond => {
            let pts = [(c.0, c.1 - half), (c.0 + half, c.1), (c.0, c.1 + half), (c.0 - half, c.1)];
            for i in 0..4 {
                draw_line_px(img, pts[i], pts[(i + 1) % 4], rgba, w, StrokePattern::Solid);
            }
            // "!" mark inside the diamond for error distinction (UIG-045)
            draw_line_px(img, (c.0, c.1 - half * 0.45), (c.0, c.1 + half * 0.15), rgba, w, StrokePattern::Solid);
            draw_line_px(img, (c.0, c.1 + half * 0.4), (c.0, c.1 + half * 0.45), rgba, w, StrokePattern::Solid);
        }
        GlyphKind::Triangle => {
            let pts = [
                (c.0, c.1 - half),
                (c.0 + half * 0.866, c.1 + half * 0.65),
                (c.0 - half * 0.866, c.1 + half * 0.65),
            ];
            for i in 0..3 {
                draw_line_px(img, pts[i], pts[(i + 1) % 3], rgba, w, StrokePattern::Solid);
            }
        }
        GlyphKind::Circle => {
            stroke_circle_px(img, c, half, rgba, w, StrokePattern::Solid);
        }
        GlyphKind::Square => {
            let pts = [
                (c.0 - half, c.1 - half),
                (c.0 + half, c.1 - half),
                (c.0 + half, c.1 + half),
                (c.0 - half, c.1 + half),
            ];
            for i in 0..4 {
                draw_line_px(img, pts[i], pts[(i + 1) % 4], rgba, w, StrokePattern::Solid);
            }
        }
        GlyphKind::Lock => {
            // Padlock body (bottom 60%) and U-shaped shackle (top 40%) (UIG-045).
            let body = [
                (c.0 - half * 0.65, c.1 - half * 0.05),
                (c.0 + half * 0.65, c.1 - half * 0.05),
                (c.0 + half * 0.65, c.1 + half * 0.85),
                (c.0 - half * 0.65, c.1 + half * 0.85),
            ];
            for i in 0..4 {
                draw_line_px(img, body[i], body[(i + 1) % 4], rgba, w, StrokePattern::Solid);
            }
            let shackle = [
                (c.0 - half * 0.4, c.1 - half * 0.05),
                (c.0 - half * 0.4, c.1 - half * 0.65),
                (c.0 + half * 0.4, c.1 - half * 0.65),
                (c.0 + half * 0.4, c.1 - half * 0.05),
            ];
            for seg in shackle.windows(2) {
                draw_line_px(img, seg[0], seg[1], rgba, w, StrokePattern::Solid);
            }
            draw_line_px(
                img,
                (c.0, c.1 + half * 0.25),
                (c.0, c.1 + half * 0.55),
                rgba,
                w,
                StrokePattern::Solid,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_label_rgba(
    img: &mut Image,
    x: i64,
    y: i64,
    text: &str,
    fg: [u8; 4],
    bg: Option<[u8; 4]>,
    s: i64,
    anchor: LabelAnchor,
) {
    use font8x8::UnicodeFonts;
    let lines: Vec<&str> = text.split('\n').collect();
    let line_step = 12 * s;
    let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i64;
    let w = max_chars * 8 * s;
    let h = if lines.is_empty() {
        0
    } else {
        (lines.len() as i64 - 1) * line_step + 8 * s
    };
    let x0 = match anchor {
        LabelAnchor::TopLeft | LabelAnchor::BottomLeft => x,
        LabelAnchor::TopRight | LabelAnchor::BottomRight => x - w,
    };
    let y0 = match anchor {
        LabelAnchor::TopLeft | LabelAnchor::TopRight => y,
        LabelAnchor::BottomLeft | LabelAnchor::BottomRight => y - h,
    };
    if let Some(bgc) = bg {
        let bg_rgb = [bgc[0], bgc[1], bgc[2]];
        let bg_a = bgc[3] as f32 / 255.0;
        for yy in y0 - 1..y0 + h + 1 {
            for xx in x0 - 1..x0 + w + 1 {
                img.put(xx, yy, bg_rgb, bg_a);
            }
        }
    }
    let fg_rgb = [fg[0], fg[1], fg[2]];
    let fg_a = fg[3] as f32 / 255.0;
    for (li, line) in lines.iter().enumerate() {
        let ly = y0 + (li as i64) * line_step;
        for (ci, ch) in line.chars().enumerate() {
            let Some(g) = font8x8::BASIC_FONTS.get(ch) else { continue };
            for (row, bits) in g.iter().enumerate() {
                for col in 0..8 {
                    if bits & (1 << col) != 0 {
                        for dy in 0..s {
                            for dx in 0..s {
                                img.put(
                                    x0 + ci as i64 * 8 * s + col * s + dx,
                                    ly + row as i64 * s + dy,
                                    fg_rgb,
                                    fg_a,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

/// "Nice" grid step in mm giving roughly `target` divisions across `span`.
pub fn nice_step(span: f64, target: f64) -> f64 {
    let raw = span / target;
    let p = 10f64.powf(raw.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if raw <= m * p {
            return m * p;
        }
    }
    10.0 * p
}

fn fmt_tick(v: f64, step: f64) -> String {
    let decimals = if step >= 1.0 { 0 } else { (-step.log10().floor()) as usize };
    format!("{:.*}", decimals, v)
}

/// Draw text with the 8x8 bitmap font, scale `s`, with a dark backing box.
pub fn draw_label(img: &mut Image, x: i64, y: i64, text: &str, color: [u8; 3], s: i64) {
    draw_label_rgba(
        img,
        x,
        y,
        text,
        [color[0], color[1], color[2], 255],
        Some([0, 0, 0, 179]),
        s,
        LabelAnchor::TopLeft,
    );
}

/// Grid lines every "nice" mm step with absolute-mm labels on the top and left edges.
/// Returns the grid step used (mm), or None if the image is too small for a useful grid.
pub fn draw_grid(img: &mut Image, v: &View) -> Option<f64> {
    if img.width < 96 || img.height < 96 {
        return None;
    }
    let target = (img.width.min(img.height) as f64 / 90.0).clamp(3.0, 12.0);
    let step = nice_step(v.size_mm.0.min(v.size_mm.1), target);
    let (x0, y0) = v.px_to_mm(0.0, 0.0);
    let (x1, y1) = v.px_to_mm(img.width as f64, img.height as f64);
    let gc = [90, 140, 200];
    let mut gx = (x0 / step).ceil() * step;
    while gx <= x1 {
        let (px, _) = v.mm_to_px(gx, 0.0);
        for y in 0..img.height as i64 {
            if y % 4 < 2 {
                img.put(px.round() as i64, y, gc, 0.45);
            }
        }
        draw_label(img, px.round() as i64 + 2, 1, &fmt_tick(gx, step), [170, 210, 255], 1);
        gx += step;
    }
    let mut gy = (y0 / step).ceil() * step;
    while gy <= y1 {
        let (_, py) = v.mm_to_px(0.0, gy);
        for x in 0..img.width as i64 {
            if x % 4 < 2 {
                img.put(x, py.round() as i64, gc, 0.45);
            }
        }
        draw_label(img, 1, py.round() as i64 + 2, &fmt_tick(gy, step), [170, 210, 255], 1);
        gy += step;
    }
    Some(step)
}

/// Cross marker at a board position.
pub fn draw_marker(img: &mut Image, v: &View, at_mm: (f64, f64), color: [u8; 3], label: Option<&str>) {
    let (px, py) = v.mm_to_px(at_mm.0, at_mm.1);
    let (px, py) = (px.round() as i64, py.round() as i64);
    // Arms scale down on tiny images (a 28 px route step must still show the copper).
    let arm = (img.width.min(img.height) as i64 / 16).clamp(1, 6);
    let th = if arm >= 4 { 1 } else { 0 };
    for d in -arm..=arm {
        for t in -th..=th {
            img.put(px + d, py + d + t, color, 1.0);
            img.put(px + d, py - d + t, color, 1.0);
        }
    }
    if let Some(l) = label {
        draw_label(img, px + 8, py - 4, l, color, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_tokens_match_ui_guide() {
        let dark = OverlayPalette::for_theme(OverlayTheme::Dark);
        assert_eq!(dark.color(OverlayToken::Grid), [0x4A, 0x50, 0x55, 255]);
        assert_eq!(dark.color(OverlayToken::Cursor), [0xFC, 0xFC, 0xFC, 255]);
        assert_eq!(dark.color(OverlayToken::Selection), [0xFC, 0xFC, 0xFC, 255]);
        assert_eq!(dark.color(OverlayToken::Hover), [0x3D, 0xAE, 0xE9, 255]);
        assert_eq!(dark.color(OverlayToken::Ratsnest), [0xA1, 0xA9, 0xB1, 255]);
        assert_eq!(dark.color(OverlayToken::Error), [0xF0, 0x66, 0x74, 255]);
        assert_eq!(dark.color(OverlayToken::Warning), [0xF6, 0x74, 0x00, 255]);
        assert_eq!(dark.color(OverlayToken::Info), [0x3D, 0xAE, 0xE9, 255]);
        assert_eq!(dark.color(OverlayToken::Agent), [0x9B, 0x59, 0xB6, 255]);

        let light = OverlayPalette::for_theme(OverlayTheme::Light);
        assert_eq!(light.color(OverlayToken::Grid), [0xB8, 0xBC, 0xC0, 255]);
        assert_eq!(light.color(OverlayToken::Cursor), [0x23, 0x26, 0x29, 255]);
        assert_eq!(light.color(OverlayToken::Selection), [0x00, 0x00, 0x00, 255]);
        assert_eq!(light.color(OverlayToken::Hover), [0x1D, 0x6A, 0xA0, 255]);
        assert_eq!(light.color(OverlayToken::Ratsnest), [0x5C, 0x66, 0x70, 255]);
        assert_eq!(light.color(OverlayToken::Error), [0xB0, 0x37, 0x45, 255]);
        assert_eq!(light.color(OverlayToken::Warning), [0xA3, 0x4C, 0x00, 255]);
        assert_eq!(light.color(OverlayToken::Info), [0x1D, 0x6A, 0xA0, 255]);
        assert_eq!(light.color(OverlayToken::Agent), [0x7B, 0x3F, 0x99, 255]);
    }

    #[test]
    fn stroke_patterns_alternate() {
        assert!(StrokePattern::Solid.covers(0.0, 1.0));
        assert!(StrokePattern::Solid.covers(17.5, 1.0));

        let dashed = StrokePattern::Dashed { dash_px: 6.0, gap_px: 4.0 };
        assert!(dashed.covers(2.0, 1.0));
        assert!(!dashed.covers(7.0, 1.0));
        assert!(dashed.covers(12.0, 1.0));

        let dotted = StrokePattern::Dotted { step_px: 6.0 };
        assert!(dotted.covers(0.5, 1.0));
        assert!(!dotted.covers(3.0, 1.0));
        assert!(dotted.covers(6.5, 1.0));
    }

    #[test]
    fn offscreen_clipping_and_empty_primitives_do_not_panic() {
        let view = View {
            center_mm: (50.0, 50.0),
            size_mm: (100.0, 100.0),
            px: (64, 64),
            layers: Vec::new(),
            background: [0.0, 0.0, 0.0],
            nets: Default::default(),
            classes: Default::default(),
            antialiasing: crate::aa::Antialiasing::default(),
        };
        let mut img = Image { width: 64, height: 64, rgba: vec![0; 64 * 64 * 4] };
        let mut list = OverlayList::new();
        list.line((-1e5, -1e5), (1e5, 1e5), OverlayToken::Cursor.into(), 2.0, StrokePattern::Solid);
        list.line((-500.0, -500.0), (-400.0, -400.0), OverlayToken::Cursor.into(), 2.0, StrokePattern::Solid);
        list.polyline(vec![], true, OverlayToken::Hover.into(), 1.0, StrokePattern::Solid);
        list.circle((50.0, 50.0), -1.0, Some(OverlayToken::Info.into()), None, 1.0, StrokePattern::Solid);
        draw_overlays(&mut img, &view, &list, &OverlayPalette::dark());
        assert!(img.rgba.iter().any(|&b| b != 0));
    }
}
