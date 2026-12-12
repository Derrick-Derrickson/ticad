//! Crosshair cursor and snap-target glyph overlay provider (REQ_UI_076, REQ_UI_077,
//! ARCH_REND_004, UIG-046, UIG-051).

use super::{DEFAULT_GLYPH_SIZE_PX, OverlayProvider, push_constant_glyph};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::prefs::{PrefType, PrefValue, PrefsHandle, Schema, SettingDef};
use ticad_edit::snap::SnapKind;
use ticad_edit::state::EditorState;
use ticad_model::to_mm;
use ticad_render::View;
use ticad_render::overlay::{GlyphKind, OverlayColor, OverlayList, OverlayToken, StrokePattern};

/// Half-arm length in logical pixels for the small 90-degree crosshair.
const SMALL_CROSSHAIR_HALF_PX: f64 = 12.0;

/// Half-arm length in logical pixels for the 45-degree diagonal crosshair.
const DIAG_CROSSHAIR_HALF_PX: f64 = 14.0;

/// Preference path selecting the canvas crosshair style (`REQ_UI_076`).
pub const PREF_CURSOR_CROSSHAIR_STYLE: &str = "display.cursor.crosshair_style";

/// Preference path controlling whether the crosshair stays visible whenever the pointer is over
/// the canvas (`REQ_UI_077`).
pub const PREF_CURSOR_ALWAYS_VISIBLE: &str = "display.cursor.always_visible";

/// Crosshair cursor styles offered over the canvas (`REQ_UI_076`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrosshairStyle {
    /// Small 90-degree (`+`) crosshair centered at the snapped cursor.
    #[default]
    Small,
    /// Full-window 90-degree (`+`) crosshair spanning the visible canvas.
    FullWindow,
    /// Small 45-degree (`×`) crosshair centered at the snapped cursor.
    Angle45,
}

impl CrosshairStyle {
    /// Parse a crosshair style preference string (`"small"`, `"full"`, or `"45_deg"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "small" => Ok(Self::Small),
            "full" | "full_window" | "full-window" => Ok(Self::FullWindow),
            "45" | "45deg" | "45_deg" | "45-deg" | "45_degree" | "45-degree" => Ok(Self::Angle45),
            other => Err(format!(
                "unknown crosshair style '{other}' (expected small, full, or 45_deg)"
            )),
        }
    }

    /// Canonical preference string for this style.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::FullWindow => "full",
            Self::Angle45 => "45_deg",
        }
    }
}

/// Register cursor and crosshair preferences into `Schema`.
pub fn register_cursor_prefs(schema: &mut Schema) {
    if schema.get(PREF_CURSOR_CROSSHAIR_STYLE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_CURSOR_CROSSHAIR_STYLE,
                "Display",
                "Crosshair cursor style",
                "Shape of the canvas crosshair cursor: small, full-window, or 45-degree.",
                PrefValue::String(CrosshairStyle::default().as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "small".into(),
                "full".into(),
                "45_deg".into(),
            ])),
        );
    }
    if schema.get(PREF_CURSOR_ALWAYS_VISIBLE).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_CURSOR_ALWAYS_VISIBLE,
            "Display",
            "Always show crosshair",
            "Keep the crosshair cursor visible whenever the pointer is over the canvas.",
            PrefValue::Bool(false),
        ));
    }
}

/// Live cursor overlay settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorSettings {
    pub style: CrosshairStyle,
    pub always_visible: bool,
}

impl CursorSettings {
    /// Read cursor settings from `prefs`, falling back to defaults for missing or invalid keys.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let style = prefs
            .get(PREF_CURSOR_CROSSHAIR_STYLE)
            .and_then(|v| v.as_str().and_then(|s| CrosshairStyle::parse(s).ok()))
            .unwrap_or_default();
        let always_visible = prefs
            .get(PREF_CURSOR_ALWAYS_VISIBLE)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Self {
            style,
            always_visible,
        }
    }
}

/// Thread-safe handle to live [`CursorSettings`] shared between the UI shell and [`CursorProvider`].
#[derive(Clone, Debug, Default)]
pub struct CursorSettingsHandle(Arc<Mutex<CursorSettings>>);

impl CursorSettingsHandle {
    pub fn new(settings: CursorSettings) -> Self {
        Self(Arc::new(Mutex::new(settings)))
    }

    pub fn get(&self) -> CursorSettings {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set(&self, settings: CursorSettings) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }

    /// Synchronise from `prefs`; returns `true` if any setting changed.
    pub fn sync_from_prefs(&self, prefs: &PrefsHandle) -> bool {
        let next = CursorSettings::from_prefs(prefs);
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != next {
            *guard = next;
            true
        } else {
            false
        }
    }
}

/// Overlay provider that draws ticad's crosshair cursor at the snapped position and a
/// constant-size snap-target glyph when a snap is active (`REQ_UI_076`, `REQ_UI_077`, UIG-046,
/// UIG-051).
#[derive(Clone, Debug, Default)]
pub struct CursorProvider {
    settings: CursorSettingsHandle,
}

impl CursorProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_handle(settings: CursorSettingsHandle) -> Self {
        Self { settings }
    }
}

impl OverlayProvider for CursorProvider {
    fn build(
        &self,
        _snapshot: &Snapshot,
        editor: &EditorState,
        view: &View,
        out: &mut OverlayList,
    ) {
        let settings = self.settings.get();
        let Some(cursor) = editor.cursor() else {
            return;
        };
        if !settings.always_visible && !editor.operation_in_progress() {
            return;
        }

        let mm_per_px = view.mm_per_px().abs();
        if !mm_per_px.is_finite() || mm_per_px <= 0.0 {
            return;
        }

        let cx = to_mm(cursor.snapped.x);
        let cy = to_mm(cursor.snapped.y);
        let color = OverlayColor::Token(OverlayToken::Cursor);

        match settings.style {
            CrosshairStyle::Small => {
                let half_mm = SMALL_CROSSHAIR_HALF_PX * mm_per_px;
                out.line((cx - half_mm, cy), (cx + half_mm, cy), color, 1.5, StrokePattern::Solid);
                out.line((cx, cy - half_mm), (cx, cy + half_mm), color, 1.5, StrokePattern::Solid);
            }
            CrosshairStyle::FullWindow => {
                let min_x = view.center_mm.0 - view.size_mm.0 * 0.5;
                let max_x = view.center_mm.0 + view.size_mm.0 * 0.5;
                let min_y = view.center_mm.1 - view.size_mm.1 * 0.5;
                let max_y = view.center_mm.1 + view.size_mm.1 * 0.5;
                out.line((min_x, cy), (max_x, cy), color, 1.0, StrokePattern::Solid);
                out.line((cx, min_y), (cx, max_y), color, 1.0, StrokePattern::Solid);
            }
            CrosshairStyle::Angle45 => {
                let d_mm = DIAG_CROSSHAIR_HALF_PX * std::f64::consts::FRAC_1_SQRT_2 * mm_per_px;
                out.line(
                    (cx - d_mm, cy - d_mm),
                    (cx + d_mm, cy + d_mm),
                    color,
                    1.5,
                    StrokePattern::Solid,
                );
                out.line(
                    (cx - d_mm, cy + d_mm),
                    (cx + d_mm, cy - d_mm),
                    color,
                    1.5,
                    StrokePattern::Solid,
                );
            }
        }

        if cursor.snap_kind != SnapKind::None && cursor.snapped != cursor.raw {
            let kind = snap_glyph_kind(cursor.snap_kind);
            let label = cursor
                .snap_target
                .clone()
                .unwrap_or_else(|| default_snap_label(cursor.snap_kind));
            push_constant_glyph(
                out,
                (cx, cy),
                kind,
                color,
                DEFAULT_GLYPH_SIZE_PX,
                Some(label),
            );
        }
    }
}

const fn snap_glyph_kind(kind: SnapKind) -> GlyphKind {
    match kind {
        SnapKind::Grid => GlyphKind::Square,
        SnapKind::ObjectHotspot => GlyphKind::Diamond,
        SnapKind::AlignmentGuide => GlyphKind::Triangle,
        SnapKind::Guide => GlyphKind::Circle,
        SnapKind::None => GlyphKind::Cross,
    }
}

fn default_snap_label(kind: SnapKind) -> String {
    match kind {
        SnapKind::Grid => crate::tr!("snap-target-grid", context: "Snap target glyph label for grid"),
        SnapKind::ObjectHotspot => {
            crate::tr!("snap-target-hotspot", context: "Snap target glyph label for object hotspot")
        }
        SnapKind::AlignmentGuide => {
            crate::tr!("snap-target-align", context: "Snap target glyph label for alignment guide")
        }
        SnapKind::Guide => crate::tr!("snap-target-guide", context: "Snap target glyph label for user guide"),
        SnapKind::None => String::new(),
    }
}
