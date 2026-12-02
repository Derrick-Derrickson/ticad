//! High-DPI scaling, display scale overrides, and font scaling (ARCH_UI_011, ARCH_UI_001,
//! REQ_UI_004, REQ_UI_005, REQ_UI_266, UIG-032, UIG-033, UIG-132).

use std::collections::HashMap;
use ticad_edit::prefs::{PrefValue, PrefsHandle, Schema, SettingDef};

/// Preference path for the canvas resolution scale (`"auto"` or a numeric factor).
pub const PREF_CANVAS_SCALE: &str = "display.canvas_scale";
/// Preference path for the icon rasterisation scale (`"auto"` or a numeric factor).
pub const PREF_ICON_SCALE: &str = "display.icon_scale";
/// Preference path for the UI font scale (`"auto"` or a numeric factor).
pub const PREF_FONT_SCALE: &str = "display.font_scale";

/// Minimum supported user scale factor.
pub const MIN_SCALE_FACTOR: f32 = 0.25;
/// Maximum supported user scale factor.
pub const MAX_SCALE_FACTOR: f32 = 4.0;

/// Register `display.canvas_scale`, `display.icon_scale`, and `display.font_scale` in `Schema`.
pub fn register_scale_prefs(schema: &mut Schema) {
    let settings = [
        SettingDef::new(
            PREF_CANVAS_SCALE,
            "Display",
            "Canvas scale",
            "Canvas render scale: 'auto' matches the display DPI, or a factor like 1.0 or 2.0.",
            PrefValue::String("auto".into()),
        ),
        SettingDef::new(
            PREF_ICON_SCALE,
            "Display",
            "Icon scale",
            "Toolbar and menu icon rasterisation scale: 'auto' matches the display DPI, or a factor.",
            PrefValue::String("auto".into()),
        ),
        SettingDef::new(
            PREF_FONT_SCALE,
            "Display",
            "Font scale",
            "UI font scale factor: 'auto' (1.0) or a factor such as 1.5 or 2.0 (200%).",
            PrefValue::String("auto".into()),
        ),
    ];
    for def in settings {
        if schema.get(&def.path).is_none() {
            let _ = schema.register(def);
        }
    }
}

/// A display scale setting: either automatic (follows OS/default) or an explicit factor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ScaleSetting {
    #[default]
    Auto,
    Factor(f32),
}

impl ScaleSetting {
    /// Parse `"auto"`, `"automatic"`, a percentage (`"200%"`), or a float (`"1.5"`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") || s.eq_ignore_ascii_case("automatic") {
            return Ok(Self::Auto);
        }
        let val = if let Some(pct) = s.strip_suffix('%') {
            pct.trim()
                .parse::<f32>()
                .map(|p| p / 100.0)
                .map_err(|e| format!("invalid percentage '{raw}': {e}"))?
        } else {
            s.parse::<f32>()
                .map_err(|e| format!("invalid scale factor '{raw}': {e}"))?
        };
        if !val.is_finite() || val <= 0.0 {
            return Err(format!("scale factor must be positive and finite, got '{raw}'"));
        }
        Ok(Self::Factor(val.clamp(MIN_SCALE_FACTOR, MAX_SCALE_FACTOR)))
    }

    /// Decode a [`PrefValue`] into a [`ScaleSetting`], falling back to `Auto` on invalid input.
    pub fn from_pref_value(v: &PrefValue) -> Self {
        match v {
            PrefValue::String(s) => Self::parse(s).unwrap_or(Self::Auto),
            PrefValue::Float(f) if f.is_finite() && *f > 0.0 => {
                Self::Factor((*f as f32).clamp(MIN_SCALE_FACTOR, MAX_SCALE_FACTOR))
            }
            _ => Self::Auto,
        }
    }
}

/// Resolved window and preference-driven scale state for the UI shell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayScale {
    /// Native window scale factor (`pixels_per_point` reported by the platform).
    pub window_scale: f32,
    /// User setting for canvas target resolution.
    pub canvas_scale: ScaleSetting,
    /// User setting for icon rasterisation resolution.
    pub icon_scale: ScaleSetting,
    /// User setting for UI font size multiplier.
    pub font_scale: ScaleSetting,
}

impl Default for DisplayScale {
    fn default() -> Self {
        Self {
            window_scale: 1.0,
            canvas_scale: ScaleSetting::Auto,
            icon_scale: ScaleSetting::Auto,
            font_scale: ScaleSetting::Auto,
        }
    }
}

impl DisplayScale {
    /// Effective pixel-per-logical-point scale for the offscreen canvas target.
    pub fn effective_canvas_scale(&self) -> f32 {
        match self.canvas_scale {
            ScaleSetting::Auto => self.window_scale.max(MIN_SCALE_FACTOR),
            ScaleSetting::Factor(f) => f,
        }
    }

    /// Effective pixel-per-logical-point scale for rasterising icons.
    pub fn effective_icon_scale(&self) -> f32 {
        match self.icon_scale {
            ScaleSetting::Auto => self.window_scale.max(MIN_SCALE_FACTOR),
            ScaleSetting::Factor(f) => f,
        }
    }

    /// Effective multiplier applied to base typography tokens (1.0 when `Auto`).
    pub fn effective_font_scale(&self) -> f32 {
        match self.font_scale {
            ScaleSetting::Auto => 1.0,
            ScaleSetting::Factor(f) => f,
        }
    }

    /// Physical pixel dimensions for a canvas widget of `logical_size` points.
    pub fn canvas_target_px(&self, logical_size: egui::Vec2) -> (u32, u32) {
        let s = self.effective_canvas_scale();
        (
            (logical_size.x * s).round().max(0.0) as u32,
            (logical_size.y * s).round().max(0.0) as u32,
        )
    }

    /// Synchronise `canvas_scale`, `icon_scale`, and `font_scale` from `prefs`.
    /// Returns `true` if any setting changed.
    pub fn sync_from_prefs(&mut self, prefs: &PrefsHandle) -> bool {
        let next_canvas = prefs
            .get(PREF_CANVAS_SCALE)
            .map(|v| ScaleSetting::from_pref_value(&v))
            .unwrap_or(ScaleSetting::Auto);
        let next_icon = prefs
            .get(PREF_ICON_SCALE)
            .map(|v| ScaleSetting::from_pref_value(&v))
            .unwrap_or(ScaleSetting::Auto);
        let next_font = prefs
            .get(PREF_FONT_SCALE)
            .map(|v| ScaleSetting::from_pref_value(&v))
            .unwrap_or(ScaleSetting::Auto);

        let changed = next_canvas != self.canvas_scale
            || next_icon != self.icon_scale
            || next_font != self.font_scale;
        self.canvas_scale = next_canvas;
        self.icon_scale = next_icon;
        self.font_scale = next_font;
        changed
    }
}

/// Logical point width corresponding to exactly one physical pixel at `pixels_per_point`.
pub fn one_physical_pixel(pixels_per_point: f32) -> f32 {
    1.0 / pixels_per_point.max(MIN_SCALE_FACTOR)
}

/// Physical pixel edge length for a square icon of `logical_px` at `icon_scale`.
pub fn icon_pixel_size(logical_px: u32, icon_scale: f32) -> u32 {
    ((logical_px as f32) * icon_scale.max(MIN_SCALE_FACTOR))
        .round()
        .max(1.0) as u32
}

/// Rasterised RGBA8 icon bitmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Rasterise a crisp, pixel-aligned monochrome vector icon (1-physical-pixel border and
/// crosshair) at `(logical_px * icon_scale)` physical pixels.
pub fn rasterize_test_icon(logical_px: u32, icon_scale: f32, color: egui::Color32) -> IconBitmap {
    let size = icon_pixel_size(logical_px, icon_scale);
    let mut rgba = vec![0u8; (size as usize) * (size as usize) * 4];
    let [r, g, b, a] = color.to_array();
    let mut put = |x: u32, y: u32| {
        if x < size && y < size {
            let idx = ((y * size + x) * 4) as usize;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    };

    // 1-physical-pixel outer frame inset by 1 px, plus a 1-physical-pixel crosshair.
    let min = 1.min(size.saturating_sub(1));
    let max = size.saturating_sub(2).max(min);
    let mid = size / 2;
    for x in min..=max {
        put(x, min);
        put(x, max);
        put(x, mid);
    }
    for y in min..=max {
        put(min, y);
        put(max, y);
        put(mid, y);
    }

    IconBitmap {
        width: size,
        height: size,
        rgba,
    }
}

/// Scale-aware icon rasterisation cache that automatically re-rasterises when `icon_scale` changes.
#[derive(Default)]
pub struct IconScaleCache {
    last_scale: Option<f32>,
    re_rasterizations: u64,
    entries: HashMap<(String, u32, egui::Color32), IconBitmap>,
}

impl IconScaleCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of rasterisation passes performed so far.
    pub fn re_rasterizations(&self) -> u64 {
        self.re_rasterizations
    }

    /// Return a cached icon at `icon_scale`, invalidating and re-rasterising if `icon_scale` changed.
    pub fn get_or_rasterize(
        &mut self,
        name: &str,
        logical_px: u32,
        icon_scale: f32,
        color: egui::Color32,
    ) -> &IconBitmap {
        if self
            .last_scale
            .is_some_and(|prev| (prev - icon_scale).abs() > 1e-4)
        {
            self.entries.clear();
        }
        self.last_scale = Some(icon_scale);

        let key = (name.to_string(), logical_px, color);
        if !self.entries.contains_key(&key) {
            let bmp = rasterize_test_icon(logical_px, icon_scale, color);
            self.entries.insert(key.clone(), bmp);
            self.re_rasterizations += 1;
        }
        &self.entries[&key]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_setting_parses_auto_percent_and_float() {
        assert_eq!(ScaleSetting::parse("auto"), Ok(ScaleSetting::Auto));
        assert_eq!(ScaleSetting::parse(" AUTO "), Ok(ScaleSetting::Auto));
        assert_eq!(ScaleSetting::parse("automatic"), Ok(ScaleSetting::Auto));
        assert_eq!(ScaleSetting::parse("1.5"), Ok(ScaleSetting::Factor(1.5)));
        assert_eq!(ScaleSetting::parse("200%"), Ok(ScaleSetting::Factor(2.0)));
        assert_eq!(ScaleSetting::parse("10.0"), Ok(ScaleSetting::Factor(MAX_SCALE_FACTOR)));
        assert!(ScaleSetting::parse("0").is_err());
        assert!(ScaleSetting::parse("-1").is_err());
        assert!(ScaleSetting::parse("bogus").is_err());
    }

    #[test]
    fn display_scale_resolves_auto_and_overrides() {
        let mut s = DisplayScale {
            window_scale: 2.0,
            ..DisplayScale::default()
        };
        assert_eq!(s.effective_canvas_scale(), 2.0);
        assert_eq!(s.effective_icon_scale(), 2.0);
        assert_eq!(s.effective_font_scale(), 1.0);
        assert_eq!(s.canvas_target_px(egui::vec2(500.0, 300.0)), (1000, 600));

        s.canvas_scale = ScaleSetting::Factor(1.0);
        s.icon_scale = ScaleSetting::Factor(1.5);
        s.font_scale = ScaleSetting::Factor(2.0);
        assert_eq!(s.effective_canvas_scale(), 1.0);
        assert_eq!(s.effective_icon_scale(), 1.5);
        assert_eq!(s.effective_font_scale(), 2.0);
        assert_eq!(s.canvas_target_px(egui::vec2(500.0, 300.0)), (500, 300));
    }
}
