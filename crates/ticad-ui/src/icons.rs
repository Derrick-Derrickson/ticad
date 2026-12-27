//! Monochrome SVG icon set and run-time token recolouring (T2.034, ARCH_UI_011,
//! UIG-035 to UIG-038).
//!
//! Icons are bundled as monochrome Breeze-style SVGs under `assets/icons/`, recoloured at
//! run time from [`Tokens`] (`fg_text` or status tokens), and rasterised at the display
//! scale factor via `tiny-skia`.

use std::collections::HashMap;

use crate::scale::{icon_pixel_size, IconBitmap, MIN_SCALE_FACTOR};
use crate::tokens::Tokens;

/// Logical icon sizes mandated by UIG-035.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconSize {
    /// Menu items and command palette rows (16 logical px).
    Menu,
    /// Toolbar, toolbox, and panel-header buttons (22 logical px).
    Toolbar,
    /// List rows without a subtitle (22 logical px).
    List,
    /// List rows with a subtitle (32 logical px).
    ListSubtitle,
}

impl IconSize {
    /// Return the logical pixel edge length for this icon role (UIG-035).
    pub const fn logical_px(self) -> u32 {
        match self {
            Self::Menu => 16,
            Self::Toolbar | Self::List => 22,
            Self::ListSubtitle => 32,
        }
    }
}

/// Semantic colour token role used to recolour a monochrome icon (UIG-036).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconColorRole {
    /// Standard foreground text (`tokens.fg_text`).
    #[default]
    Text,
    /// Disabled or inactive control (`tokens.fg_inactive`).
    Inactive,
    /// Active tool or highlighted selection (`tokens.accent`).
    Accent,
    /// Error / destructive status (`tokens.fg_negative`).
    Negative,
    /// Warning / neutral status (`tokens.fg_neutral`).
    Neutral,
    /// Success / positive status (`tokens.fg_positive`).
    Positive,
}

impl IconColorRole {
    /// Resolve this role to a concrete `egui::Color32` from `tokens`.
    pub const fn resolve(self, tokens: &Tokens) -> egui::Color32 {
        match self {
            Self::Text => tokens.fg_text,
            Self::Inactive => tokens.fg_inactive,
            Self::Accent => tokens.accent,
            Self::Negative => tokens.fg_negative,
            Self::Neutral => tokens.fg_neutral,
            Self::Positive => tokens.fg_positive,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct BundledIcon {
    svg_22: &'static str,
    svg_16: &'static str,
}

impl BundledIcon {
    const fn for_size(self, size: IconSize) -> &'static str {
        match size {
            IconSize::Menu | IconSize::ListSubtitle => self.svg_16,
            IconSize::Toolbar | IconSize::List => self.svg_22,
        }
    }
}

macro_rules! bundled_icons {
    ($($name:literal),* $(,)?) => {
        &[
            $(($name, BundledIcon {
                svg_22: include_str!(concat!("../assets/icons/", $name, ".svg")),
                svg_16: include_str!(concat!("../assets/icons/16/", $name, ".svg")),
            }),)*
        ]
    };
}

const BUNDLED_SVGS: &[(&str, BundledIcon)] = bundled_icons![
    "select",
    "select-lasso",
    "route",
    "sketch-route",
    "drag",
    "differential-pair",
    "via",
    "zone",
    "vertex",
    "wire-bond",
    "rule-area",
    "length-tuning",
    "flip-board",
    "measure",
    "inspect",
    "place",
    "zoom-in",
    "zoom-out",
    "zoom-fit",
    "undo",
    "redo",
    "save",
    "open",
    "new",
    "settings",
    "overview",
    "layers",
    "select-filter",
    "query-builder",
    "properties",
    "object-list",
    "search",
    "nets",
    "console",
    "history",
    "route-settings",
    "violations",
    "design-status",
    "status-error",
    "status-warning",
    "status-info",
    "status-ok",
    "more",
    "nav-prev",
    "nav-next",
];

/// Return all bundled icon names in registration order.
pub fn icon_names() -> Vec<&'static str> {
    BUNDLED_SVGS.iter().map(|(name, _)| *name).collect()
}

/// Compute 1–2 uppercase initials for a toolbar command that has no icon.
pub fn command_initials(title: &str, id: &str) -> String {
    let source = if title.trim().is_empty() { id } else { title };
    let words: Vec<&str> = source
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    match words.as_slice() {
        [] => String::new(),
        [single] => single
            .chars()
            .take(2)
            .map(|c| c.to_ascii_uppercase())
            .collect(),
        [first, second, ..] => {
            let mut out = String::with_capacity(2);
            if let Some(c) = first.chars().next() {
                out.push(c.to_ascii_uppercase());
            }
            if let Some(c) = second.chars().next() {
                out.push(c.to_ascii_uppercase());
            }
            out
        }
    }
}

/// Monochrome SVG icon loader and rasteriser.
#[derive(Clone, Debug)]
pub struct IconLoader {
    svgs: HashMap<&'static str, BundledIcon>,
}

impl Default for IconLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl IconLoader {
    /// Create a loader backed by the bundled Breeze-style monochrome SVG set.
    pub fn new() -> Self {
        let mut svgs = HashMap::with_capacity(BUNDLED_SVGS.len());
        for &(name, src) in BUNDLED_SVGS {
            svgs.insert(name, src);
        }
        Self { svgs }
    }

    /// Return `true` if an icon named `name` (or its normalised form) exists.
    pub fn has_icon(&self, name: &str) -> bool {
        self.resolve_name(name).is_some()
    }

    /// Resolve a command's optional `icon` metadata or command `id` to a bundled icon name.
    ///
    /// Commands without an `icon` field or a matching command-id mapping return `None`
    /// so menus show no icon and toolbars fall back to [`command_initials`].
    pub fn resolve_command_icon(&self, icon: Option<&str>, id: &str) -> Option<&'static str> {
        if let Some(canonical) = icon.and_then(|key| self.resolve_name(key)) {
            return Some(canonical);
        }
        if let Some(canonical) = self.resolve_name(id) {
            return Some(canonical);
        }
        let mapped = match id {
            "zone.add" => "zone",
            "zone.keepout" | "area.add" => "rule-area",
            "place.flip" => "flip-board",
            "place.move" | "place.table" => "place",
            "route.optimise" | "route.track" => "route",
            "route.drag" => "drag",
            "route.diff_pair" => "differential-pair",
            "route.length_tune" => "length-tuning",
            "route.via" => "via",
            "route.settings" => "route-settings",
            "check.drc" | "check.integrity" => "violations",
            "inspect.distance" => "measure",
            "inspect.report" | "inspect.report_copy" => "inspect",
            "view.back" | "view.forward" => "history",
            "select.all" | "select.filter" => "select-filter",
            "ui.theme" | "view.theme" | "prefs.get" | "prefs.set" | "prefs.reset" => "settings",
            "panel.show" => "overview",
            _ => return None,
        };
        self.resolve_name(mapped)
    }

    /// Normalise an icon key (for example `"zoom_in"` or `"view.zoom-in"`) to a bundled name.
    pub fn resolve_name(&self, key: &str) -> Option<&'static str> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase().replace('_', "-");
        if let Some((&canonical, _)) = self.svgs.get_key_value(lower.as_str()) {
            return Some(canonical);
        }
        if let Some((_, tail)) = lower.rsplit_once('.')
            && let Some((&canonical, _)) = self.svgs.get_key_value(tail)
        {
            return Some(canonical);
        }
        None
    }

    /// Rasterise `name` at `size` and `display_scale`, recoloured to `color`.
    pub fn rasterize(
        &self,
        name: &str,
        size: IconSize,
        display_scale: f32,
        color: egui::Color32,
    ) -> Option<IconBitmap> {
        let canonical = self.resolve_name(name)?;
        let bundle = self.svgs.get(canonical)?;
        let svg_src = bundle.for_size(size);
        let px = icon_pixel_size(size.logical_px(), display_scale.max(MIN_SCALE_FACTOR));
        rasterize_monochrome_svg(svg_src, px, color)
    }
}

const MAX_CACHE_ENTRIES: usize = 256;

/// Run-time cache of rasterised icon bitmaps and `egui` textures keyed by scale and colour token.
#[derive(Default)]
pub struct IconCache {
    loader: IconLoader,
    bitmaps: HashMap<(String, u32, u32, egui::Color32), IconBitmap>,
    textures: HashMap<(String, u32, u32, egui::Color32), egui::TextureHandle>,
    rasterizations: u64,
}

impl IconCache {
    /// Create an empty icon cache with the bundled SVG loader.
    pub fn new() -> Self {
        Self::default()
    }

    /// Access the underlying [`IconLoader`].
    pub fn loader(&self) -> &IconLoader {
        &self.loader
    }

    /// Total number of SVG rasterisation passes performed (for scale/theme cache tests).
    pub fn rasterizations(&self) -> u64 {
        self.rasterizations
    }

    /// Number of currently cached bitmaps.
    pub fn cached_bitmap_count(&self) -> usize {
        self.bitmaps.len()
    }

    /// Return a cached [`IconBitmap`] or rasterise it at `(size, display_scale, color)`.
    pub fn get_or_rasterize(
        &mut self,
        name: &str,
        size: IconSize,
        display_scale: f32,
        color: egui::Color32,
    ) -> Option<&IconBitmap> {
        let canonical = self.loader.resolve_name(name)?;
        let scale_key = (display_scale.max(MIN_SCALE_FACTOR) * 1000.0).round() as u32;
        let key = (
            canonical.to_string(),
            size.logical_px(),
            scale_key,
            color,
        );
        if !self.bitmaps.contains_key(&key) {
            if self.bitmaps.len() >= MAX_CACHE_ENTRIES {
                self.bitmaps.clear();
            }
            let bmp = self.loader.rasterize(canonical, size, display_scale, color)?;
            self.bitmaps.insert(key.clone(), bmp);
            self.rasterizations += 1;
        }
        self.bitmaps.get(&key)
    }

    /// Return a cached `egui::TextureHandle` for `name`, uploading it to `ctx` on first use.
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        size: IconSize,
        display_scale: f32,
        color: egui::Color32,
    ) -> Option<egui::TextureHandle> {
        let canonical = self.loader.resolve_name(name)?;
        let scale_key = (display_scale.max(MIN_SCALE_FACTOR) * 1000.0).round() as u32;
        let key = (
            canonical.to_string(),
            size.logical_px(),
            scale_key,
            color,
        );
        if let Some(tex) = self.textures.get(&key) {
            return Some(tex.clone());
        }
        let bmp = self.get_or_rasterize(canonical, size, display_scale, color)?.clone();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [bmp.width as usize, bmp.height as usize],
            &bmp.rgba,
        );
        let tex_name = format!(
            "ticad-icon:{canonical}:{}:{scale_key}:{:02x}{:02x}{:02x}{:02x}",
            size.logical_px(),
            color.r(),
            color.g(),
            color.b(),
            color.a()
        );
        let handle = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
        if self.textures.len() >= MAX_CACHE_ENTRIES {
            self.textures.clear();
        }
        self.textures.insert(key, handle.clone());
        Some(handle)
    }

    /// Build an `egui::Image` for `name` at `size` and `color` using `ui`'s display scale.
    pub fn image(
        &mut self,
        ui: &egui::Ui,
        name: &str,
        size: IconSize,
        color: egui::Color32,
    ) -> Option<egui::Image<'static>> {
        let scale = ui.ctx().pixels_per_point();
        let tex = self.texture(ui.ctx(), name, size, scale, color)?;
        let px = size.logical_px() as f32;
        Some(egui::Image::new((tex.id(), egui::vec2(px, px))))
    }
}

fn rasterize_monochrome_svg(
    svg_src: &str,
    pixel_size: u32,
    color: egui::Color32,
) -> Option<IconBitmap> {
    let mut pixmap = tiny_skia::Pixmap::new(pixel_size, pixel_size)?;
    let (vb_w, vb_h) = parse_view_box(svg_src).unwrap_or((22.0, 22.0));
    let transform = tiny_skia::Transform::from_scale(
        (pixel_size as f32) / vb_w.max(1.0),
        (pixel_size as f32) / vb_h.max(1.0),
    );

    let [tr, tg, tb, ta] = color.to_array();
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(tr, tg, tb, ta);
    paint.anti_alias = true;

    for tag in iter_svg_elements(svg_src) {
        let (kind, attrs) = tag;
        let path = match kind {
            "path" => attr(attrs, "d").and_then(parse_svg_path),
            "rect" => parse_rect_path(attrs),
            "circle" => parse_circle_path(attrs),
            _ => None,
        };
        let Some(path) = path else {
            continue;
        };

        let fill_attr = attr(attrs, "fill");
        let stroke_attr = attr(attrs, "stroke");

        if fill_attr != Some("none") && (fill_attr.is_some() || stroke_attr.is_none()) {
            pixmap.fill_path(
                &path,
                &paint,
                tiny_skia::FillRule::Winding,
                transform,
                None,
            );
        }

        if let Some(stroke_val) = stroke_attr
            && stroke_val != "none"
        {
            let width = attr(attrs, "stroke-width")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(1.0);
            let line_cap = match attr(attrs, "stroke-linecap") {
                Some("round") => tiny_skia::LineCap::Round,
                Some("square") => tiny_skia::LineCap::Square,
                _ => tiny_skia::LineCap::Butt,
            };
            let line_join = match attr(attrs, "stroke-linejoin") {
                Some("round") => tiny_skia::LineJoin::Round,
                Some("bevel") => tiny_skia::LineJoin::Bevel,
                _ => tiny_skia::LineJoin::Miter,
            };
            let stroke = tiny_skia::Stroke {
                width,
                line_cap,
                line_join,
                ..tiny_skia::Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
        }
    }

    // Convert premultiplied pixmap to straight RGBA8 preserving exact theme token RGB.
    let mut rgba = vec![0u8; (pixel_size as usize) * (pixel_size as usize) * 4];
    for (dst, src) in rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pixmap.data().as_chunks::<4>().0.iter())
    {
        let a = src[3];
        if a > 0 {
            dst[0] = tr;
            dst[1] = tg;
            dst[2] = tb;
            dst[3] = a;
        }
    }

    Some(IconBitmap {
        width: pixel_size,
        height: pixel_size,
        rgba,
    })
}

fn parse_view_box(svg_src: &str) -> Option<(f32, f32)> {
    let raw = attr(svg_src, "viewBox")?;
    let nums: Vec<f32> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    if nums.len() == 4 {
        Some((nums[2], nums[3]))
    } else {
        None
    }
}

fn iter_svg_elements(svg_src: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = svg_src;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let tag_body = rest[..end].trim();
        rest = &rest[end + 1..];
        if tag_body.starts_with('/') || tag_body.starts_with('!') || tag_body.starts_with('?') {
            continue;
        }
        let tag_body = tag_body.trim_end_matches('/').trim();
        let split_idx = tag_body
            .find(char::is_whitespace)
            .unwrap_or(tag_body.len());
        let name = &tag_body[..split_idx];
        let attrs = &tag_body[split_idx..];
        if matches!(name, "path" | "rect" | "circle") {
            out.push((name, attrs));
        }
    }
    out
}

fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = attrs;
    while let Some(idx) = rest.find(key) {
        let before_ok = idx == 0
            || rest.as_bytes()[idx - 1].is_ascii_whitespace()
            || rest.as_bytes()[idx - 1] == b'<';
        let after = &rest[idx + key.len()..];
        if before_ok && let Some(after_eq) = after.trim_start().strip_prefix('=') {
            let after_eq = after_eq.trim_start();
            if let Some(quote) = after_eq.chars().next()
                && (quote == '"' || quote == '\'')
            {
                let inner = &after_eq[1..];
                if let Some(close) = inner.find(quote) {
                    return Some(&inner[..close]);
                }
            }
        }
        rest = &rest[idx + key.len()..];
    }
    None
}

fn parse_rect_path(attrs: &str) -> Option<tiny_skia::Path> {
    let x = attr(attrs, "x").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
    let y = attr(attrs, "y").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
    let w = attr(attrs, "width").and_then(|s| s.parse::<f32>().ok())?;
    let h = attr(attrs, "height").and_then(|s| s.parse::<f32>().ok())?;
    let rect = tiny_skia::Rect::from_xywh(x, y, w, h)?;
    Some(tiny_skia::PathBuilder::from_rect(rect))
}

fn parse_circle_path(attrs: &str) -> Option<tiny_skia::Path> {
    let cx = attr(attrs, "cx").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
    let cy = attr(attrs, "cy").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
    let r = attr(attrs, "r").and_then(|s| s.parse::<f32>().ok())?;
    tiny_skia::PathBuilder::from_circle(cx, cy, r)
}

fn parse_svg_path(d: &str) -> Option<tiny_skia::Path> {
    let tokens = tokenize_path(d);
    let mut pb = tiny_skia::PathBuilder::new();
    let mut i = 0usize;
    let mut cmd = '\0';
    let mut cur = (0.0_f32, 0.0_f32);
    let mut start = (0.0_f32, 0.0_f32);

    while i < tokens.len() {
        match tokens[i] {
            PathToken::Cmd(c) => {
                cmd = c;
                i += 1;
                if cmd == 'Z' || cmd == 'z' {
                    pb.close();
                    cur = start;
                }
            }
            PathToken::Num(_) => {
                let is_rel = cmd.is_ascii_lowercase();
                let upper = cmd.to_ascii_uppercase();
                match upper {
                    'M' => {
                        let x = next_num(&tokens, &mut i)?;
                        let y = next_num(&tokens, &mut i)?;
                        let pt = if is_rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                        pb.move_to(pt.0, pt.1);
                        cur = pt;
                        start = pt;
                        cmd = if is_rel { 'l' } else { 'L' };
                    }
                    'L' => {
                        let x = next_num(&tokens, &mut i)?;
                        let y = next_num(&tokens, &mut i)?;
                        let pt = if is_rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                        pb.line_to(pt.0, pt.1);
                        cur = pt;
                    }
                    'H' => {
                        let x = next_num(&tokens, &mut i)?;
                        let nx = if is_rel { cur.0 + x } else { x };
                        pb.line_to(nx, cur.1);
                        cur.0 = nx;
                    }
                    'V' => {
                        let y = next_num(&tokens, &mut i)?;
                        let ny = if is_rel { cur.1 + y } else { y };
                        pb.line_to(cur.0, ny);
                        cur.1 = ny;
                    }
                    'C' => {
                        let x1 = next_num(&tokens, &mut i)?;
                        let y1 = next_num(&tokens, &mut i)?;
                        let x2 = next_num(&tokens, &mut i)?;
                        let y2 = next_num(&tokens, &mut i)?;
                        let x = next_num(&tokens, &mut i)?;
                        let y = next_num(&tokens, &mut i)?;
                        let (ax1, ay1, ax2, ay2, ax, ay) = if is_rel {
                            (cur.0 + x1, cur.1 + y1, cur.0 + x2, cur.1 + y2, cur.0 + x, cur.1 + y)
                        } else {
                            (x1, y1, x2, y2, x, y)
                        };
                        pb.cubic_to(ax1, ay1, ax2, ay2, ax, ay);
                        cur = (ax, ay);
                    }
                    'Q' => {
                        let x1 = next_num(&tokens, &mut i)?;
                        let y1 = next_num(&tokens, &mut i)?;
                        let x = next_num(&tokens, &mut i)?;
                        let y = next_num(&tokens, &mut i)?;
                        let (ax1, ay1, ax, ay) = if is_rel {
                            (cur.0 + x1, cur.1 + y1, cur.0 + x, cur.1 + y)
                        } else {
                            (x1, y1, x, y)
                        };
                        pb.quad_to(ax1, ay1, ax, ay);
                        cur = (ax, ay);
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
        }
    }

    pb.finish()
}

#[derive(Clone, Copy)]
enum PathToken {
    Cmd(char),
    Num(f32),
}

fn next_num(tokens: &[PathToken], i: &mut usize) -> Option<f32> {
    if let Some(PathToken::Num(v)) = tokens.get(*i).copied() {
        *i += 1;
        Some(v)
    } else {
        None
    }
}

fn tokenize_path(d: &str) -> Vec<PathToken> {
    let mut tokens = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
        } else if b.is_ascii_alphabetic() {
            tokens.push(PathToken::Cmd(b as char));
            i += 1;
        } else {
            let start = i;
            if bytes[i] == b'-' || bytes[i] == b'+' {
                i += 1;
            }
            let mut seen_dot = false;
            while i < bytes.len() {
                let c = bytes[i];
                if c.is_ascii_digit() {
                    i += 1;
                } else if c == b'.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            if let Ok(v) = d[start..i].parse::<f32>() {
                tokens.push(PathToken::Num(v));
            } else {
                i += 1;
            }
        }
    }
    tokens
}
