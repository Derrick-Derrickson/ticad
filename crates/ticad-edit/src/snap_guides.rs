//! Dynamic alignment guides for the cursor (T2.132: REQ_UI_058, REQ_UI_059, ARCH_UI_007).
//!
//! When the cursor lines up horizontally or vertically with a nearby object hotspot in the current
//! view within a tolerance, [`DynamicGuideSource`] emits one or two guide lines in
//! [`SnapResult::guides`] and snaps the cursor onto the guide(s) at [`SnapKind::AlignmentGuide`]
//! priority. [`build_alignment_guides_overlay`] renders those guides with a dashed stroke pattern
//! and hotspot marker distinct from grid and selection overlays (UIG-045).

use crate::appearance::AppearanceHandle;
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::snap::{SnapContext, SnapGuide, SnapKind, SnapResult, SnapSource, SuspendModifier};
use crate::snap_objects::{HotspotKind, ObjectSnapScope};
use std::collections::BTreeSet;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::{ItemIndex, ItemKind as ExtraKind, ItemRef};
use ticad_model::board::{Graphic, GraphicGeom, Shape, TrackGeom};
use ticad_model::geom::arc_center;
use ticad_model::to_mm;
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::LayerId;
use ticad_render::overlay::{
    GlyphKind, OverlayColor, OverlayList, OverlayToken, StrokePattern,
};

/// Preference key enabling or disabling dynamic cursor alignment guides (`REQ_UI_058`, `REQ_UI_059`).
pub const PREF_ALIGN_GUIDE_ENABLED: &str = "editor.snap_alignment_guides_enabled";

/// Preference key for the alignment guide snap tolerance in nanometres (Altium "Axis Snap Range").
pub const PREF_ALIGN_GUIDE_TOLERANCE_NM: &str = "editor.snap_alignment_guide_tolerance_nm";

/// Preference key for fallback search range in nanometres when no view rectangle is provided.
pub const PREF_ALIGN_GUIDE_RANGE_NM: &str = "editor.snap_alignment_guide_range_nm";

/// Preference key for alignment guide layer scope (`"all_layers"`, `"active_layer"`, `"off"`).
pub const PREF_ALIGN_GUIDE_SCOPE: &str = "editor.snap_alignment_guide_scope";

/// Preference key for the modifier that temporarily suspends dynamic alignment guides.
pub const PREF_ALIGN_GUIDE_SUSPEND_MODIFIER: &str = "editor.snap_alignment_guide_suspend_modifier";

/// Default alignment tolerance: 0.5 mm (`500_000` nm).
pub const DEFAULT_ALIGN_GUIDE_TOLERANCE_NM: Nm = 500_000;

/// Default fallback view range when `SnapContext::view_rect` is `None`: 100 mm (`100_000_000` nm).
pub const DEFAULT_ALIGN_GUIDE_RANGE_NM: Nm = 100_000_000;

/// Maximum number of spatial-index neighbours inspected per alignment query.
pub const MAX_GUIDE_QUERY_OBJECTS: usize = 64;

/// Distinct dashed stroke pattern for dynamic alignment guides (UIG-045: differs from solid
/// selection halos and dotted grid lines).
pub const ALIGNMENT_GUIDE_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 8.0,
    gap_px: 4.0,
};

const GUIDE_HOTSPOT_GLYPH_PX: f32 = 12.0;

/// Configuration for [`DynamicGuideSource`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlignmentGuideOptions {
    pub enabled: bool,
    pub tolerance_nm: Nm,
    pub max_range_nm: Nm,
    pub scope: ObjectSnapScope,
    pub suspend_modifier: SuspendModifier,
}

impl Default for AlignmentGuideOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            tolerance_nm: DEFAULT_ALIGN_GUIDE_TOLERANCE_NM,
            max_range_nm: DEFAULT_ALIGN_GUIDE_RANGE_NM,
            scope: ObjectSnapScope::AllLayers,
            suspend_modifier: SuspendModifier::None,
        }
    }
}

impl AlignmentGuideOptions {
    /// Read alignment guide options from `prefs`, falling back to defaults for missing keys.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let def = Self::default();
        let enabled = prefs
            .get(PREF_ALIGN_GUIDE_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(def.enabled);
        let tolerance_nm = prefs
            .get(PREF_ALIGN_GUIDE_TOLERANCE_NM)
            .and_then(|v| v.as_int())
            .map(|v| v.max(0))
            .unwrap_or(def.tolerance_nm);
        let max_range_nm = prefs
            .get(PREF_ALIGN_GUIDE_RANGE_NM)
            .and_then(|v| v.as_int())
            .map(|v| v.max(0))
            .unwrap_or(def.max_range_nm);
        let scope = prefs
            .get(PREF_ALIGN_GUIDE_SCOPE)
            .and_then(|v| v.as_str().and_then(|s| ObjectSnapScope::parse(s).ok()))
            .unwrap_or(def.scope);
        let suspend_modifier = prefs
            .get(PREF_ALIGN_GUIDE_SUSPEND_MODIFIER)
            .and_then(|v| v.as_str().and_then(|s| SuspendModifier::parse(s).ok()))
            .unwrap_or(def.suspend_modifier);
        Self {
            enabled,
            tolerance_nm,
            max_range_nm,
            scope,
            suspend_modifier,
        }
    }
}

/// Register dynamic alignment guide preferences into `schema`.
pub fn register_alignment_guide_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ALIGN_GUIDE_ENABLED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ALIGN_GUIDE_ENABLED,
            "Editor",
            "Enable dynamic alignment guides",
            "Show and snap to horizontal/vertical alignment guides from nearby hotspots in view.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_ALIGN_GUIDE_TOLERANCE_NM).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ALIGN_GUIDE_TOLERANCE_NM,
            "Editor",
            "Alignment guide tolerance (nm)",
            "Maximum perpendicular distance in nanometres to snap onto a dynamic alignment guide.",
            PrefValue::Int(DEFAULT_ALIGN_GUIDE_TOLERANCE_NM),
        ));
    }
    if schema.get(PREF_ALIGN_GUIDE_RANGE_NM).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ALIGN_GUIDE_RANGE_NM,
            "Editor",
            "Alignment guide fallback range (nm)",
            "Search range in nanometres when no explicit view rectangle is supplied.",
            PrefValue::Int(DEFAULT_ALIGN_GUIDE_RANGE_NM),
        ));
    }
    if schema.get(PREF_ALIGN_GUIDE_SCOPE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_ALIGN_GUIDE_SCOPE,
                "Editor",
                "Alignment guide layer scope",
                "Which layers supply hotspots for dynamic alignment guides.",
                PrefValue::String(ObjectSnapScope::AllLayers.as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "all_layers".into(),
                "active_layer".into(),
                "off".into(),
            ])),
        );
    }
    if schema.get(PREF_ALIGN_GUIDE_SUSPEND_MODIFIER).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_ALIGN_GUIDE_SUSPEND_MODIFIER,
                "Editor",
                "Suspend alignment guide modifier",
                "Modifier key or chord held to temporarily disable dynamic alignment guides.",
                PrefValue::String(SuspendModifier::None.as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "alt".into(),
                "ctrl".into(),
                "shift".into(),
                "ctrl+shift".into(),
                "none".into(),
            ])),
        );
    }
}

/// [`SnapSource`] for dynamic horizontal/vertical cursor alignment guides (`SnapKind::AlignmentGuide`).
pub struct DynamicGuideSource {
    prefs: Option<PrefsHandle>,
    appearance: Option<AppearanceHandle>,
    options: AlignmentGuideOptions,
}

impl Default for DynamicGuideSource {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicGuideSource {
    /// Create a source with default options.
    pub fn new() -> Self {
        Self {
            prefs: None,
            appearance: None,
            options: AlignmentGuideOptions::default(),
        }
    }

    /// Create a source with explicit static options.
    pub fn with_options(options: AlignmentGuideOptions) -> Self {
        Self {
            prefs: None,
            appearance: None,
            options,
        }
    }

    /// Create a source with an explicit alignment tolerance in nanometres.
    pub fn with_tolerance(tolerance_nm: Nm) -> Self {
        Self::with_options(AlignmentGuideOptions {
            tolerance_nm: tolerance_nm.max(0),
            ..AlignmentGuideOptions::default()
        })
    }

    /// Create a source backed by user preferences [`PrefsHandle`].
    pub fn with_prefs(prefs: PrefsHandle) -> Self {
        let _ = prefs.register_schema(register_alignment_guide_prefs);
        Self {
            prefs: Some(prefs),
            appearance: None,
            options: AlignmentGuideOptions::default(),
        }
    }

    /// Attach an [`AppearanceHandle`] used to resolve the active layer when `SnapContext::active_layer` is `None`.
    pub fn with_appearance(mut self, appearance: AppearanceHandle) -> Self {
        self.appearance = Some(appearance);
        self
    }

    fn effective_options(&self) -> AlignmentGuideOptions {
        self.prefs
            .as_ref()
            .map(AlignmentGuideOptions::from_prefs)
            .unwrap_or(self.options)
    }

    fn active_layer(&self, context: &SnapContext) -> LayerId {
        context
            .active_layer
            .or_else(|| self.appearance.as_ref().map(|a| a.active_layer()))
            .unwrap_or(LayerId::F_CU)
    }
}

impl SnapSource for DynamicGuideSource {
    fn kind(&self) -> SnapKind {
        SnapKind::AlignmentGuide
    }

    fn try_snap(
        &self,
        raw: Point,
        context: &SnapContext,
        snapshot: &Snapshot,
    ) -> Option<SnapResult> {
        let opts = self.effective_options();
        if !opts.enabled
            || opts.scope == ObjectSnapScope::Off
            || opts.tolerance_nm <= 0
            || opts.suspend_modifier.is_held(context.modifiers)
        {
            return None;
        }

        let search_rect = match context.view_rect {
            Some(r) if r.is_empty() => return None,
            Some(r) => r,
            None => Rect::from_points(raw, raw).inflate(opts.max_range_nm.max(0)),
        };

        let active_layer = self.active_layer(context);
        find_alignment_guides(raw, active_layer, search_rect, &opts, snapshot)
    }
}

/// Build [`OverlayList`] primitives for dynamic alignment guides (`REQ_UI_058`, UIG-045).
///
/// Uses [`ALIGNMENT_GUIDE_PATTERN`] (dashed) with `OverlayToken::Info` and a constant-size diamond
/// marker at each guide's anchor hotspot so guides remain distinguishable from solid selection
/// halos and dotted grid lines.
pub fn build_alignment_guides_overlay(guides: &[SnapGuide], out: &mut OverlayList) {
    let color = OverlayColor::Token(OverlayToken::Info);
    for g in guides {
        out.line(
            (to_mm(g.a.x), to_mm(g.a.y)),
            (to_mm(g.b.x), to_mm(g.b.y)),
            color,
            1.0,
            ALIGNMENT_GUIDE_PATTERN,
        );
        out.glyph_marker(
            (to_mm(g.a.x), to_mm(g.a.y)),
            GlyphKind::Diamond,
            color,
            GUIDE_HOTSPOT_GLYPH_PX,
            None,
        );
    }
}

#[derive(Clone, Copy, Debug)]
struct AlignCandidate {
    point: Point,
    kind: HotspotKind,
    on_active_layer: bool,
    perp_dist: Nm,
    along_dist: Nm,
}

impl AlignCandidate {
    fn sort_key(&self) -> (Nm, bool, Nm, HotspotKind, Nm, Nm) {
        (
            self.perp_dist,
            !self.on_active_layer,
            self.along_dist,
            self.kind,
            self.point.x,
            self.point.y,
        )
    }
}

fn clip_rect(a: Rect, b: Rect) -> Option<Rect> {
    let min_x = a.min.x.max(b.min.x);
    let min_y = a.min.y.max(b.min.y);
    let max_x = a.max.x.min(b.max.x);
    let max_y = a.max.y.min(b.max.y);
    if min_x <= max_x && min_y <= max_y {
        Some(Rect::from_points(Point::new(min_x, min_y), Point::new(max_x, max_y)))
    } else {
        None
    }
}

fn dist_sq(a: Point, b: Point) -> u128 {
    let dx = a.x as i128 - b.x as i128;
    let dy = a.y as i128 - b.y as i128;
    (dx * dx + dy * dy) as u128
}

fn bbox_dist_sq(p: Point, bb: &Rect) -> u128 {
    if bb.is_empty() {
        return u128::MAX;
    }
    let cx = p.x.clamp(bb.min.x, bb.max.x);
    let cy = p.y.clamp(bb.min.y, bb.max.y);
    dist_sq(p, Point::new(cx, cy))
}

fn midpoint(a: Point, b: Point) -> Point {
    Point::new(
        ((a.x as i128 + b.x as i128) / 2) as Nm,
        ((a.y as i128 + b.y as i128) / 2) as Nm,
    )
}

fn collect_strip_items(
    idx: &ItemIndex,
    raw: Point,
    active_layer: LayerId,
    scope: ObjectSnapScope,
    strip: Rect,
    seen_ids: &mut BTreeSet<u32>,
    out: &mut Vec<(u128, bool, u32)>,
) {
    let mut query_layer = |layer: LayerId| {
        for id in idx.query(layer, &strip) {
            if seen_ids.insert(id) {
                let d = bbox_dist_sq(raw, &idx.bbox(id));
                let on_active = idx.layers(id).contains(active_layer);
                out.push((d, on_active, id));
            }
        }
    };

    match scope {
        ObjectSnapScope::Off => {}
        ObjectSnapScope::ActiveLayer => query_layer(active_layer),
        ObjectSnapScope::AllLayers => {
            query_layer(active_layer);
            for layer_num in 0u8..128 {
                let layer = LayerId(layer_num);
                if layer != active_layer {
                    query_layer(layer);
                }
            }
        }
    }
}

fn find_alignment_guides(
    raw: Point,
    active_layer: LayerId,
    search_rect: Rect,
    opts: &AlignmentGuideOptions,
    snapshot: &Snapshot,
) -> Option<SnapResult> {
    let tol = opts.tolerance_nm.max(0);
    let h_strip = clip_rect(
        search_rect,
        Rect::from_points(
            Point::new(search_rect.min.x, raw.y.saturating_sub(tol)),
            Point::new(search_rect.max.x, raw.y.saturating_add(tol)),
        ),
    );
    let v_strip = clip_rect(
        search_rect,
        Rect::from_points(
            Point::new(raw.x.saturating_sub(tol), search_rect.min.y),
            Point::new(raw.x.saturating_add(tol), search_rect.max.y),
        ),
    );
    if h_strip.is_none() && v_strip.is_none() {
        return None;
    }

    let board = &snapshot.board;
    let idx = snapshot
        .stage(INDEX_STAGE_KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
        .unwrap_or_else(|| Arc::new(ItemIndex::build(board)));

    let mut item_entries: Vec<(u128, bool, u32)> = Vec::new();
    let mut seen_ids = BTreeSet::new();
    if let Some(hs) = h_strip {
        collect_strip_items(&idx, raw, active_layer, opts.scope, hs, &mut seen_ids, &mut item_entries);
    }
    if let Some(vs) = v_strip {
        collect_strip_items(&idx, raw, active_layer, opts.scope, vs, &mut seen_ids, &mut item_entries);
    }
    item_entries.sort_unstable_by_key(|&(d, on_active, id)| (d, !on_active, id));
    item_entries.truncate(MAX_GUIDE_QUERY_OBJECTS);

    let mut best_h: Option<AlignCandidate> = None;
    let mut best_v: Option<AlignCandidate> = None;

    let mut consider = |pt: Point, kind: HotspotKind, on_active_layer: bool| {
        if !search_rect.contains(pt) {
            return;
        }
        let dx = (raw.x as i128 - pt.x as i128).abs() as Nm;
        let dy = (raw.y as i128 - pt.y as i128).abs() as Nm;
        if dy <= tol {
            let cand = AlignCandidate {
                point: pt,
                kind,
                on_active_layer,
                perp_dist: dy,
                along_dist: dx,
            };
            if best_h.is_none_or(|b| cand.sort_key() < b.sort_key()) {
                best_h = Some(cand);
            }
        }
        if dx <= tol {
            let cand = AlignCandidate {
                point: pt,
                kind,
                on_active_layer,
                perp_dist: dx,
                along_dist: dy,
            };
            if best_v.is_none_or(|b| cand.sort_key() < b.sort_key()) {
                best_v = Some(cand);
            }
        }
    };

    for fp in board.footprints.iter() {
        if opts.scope == ObjectSnapScope::ActiveLayer && fp.layer != active_layer {
            continue;
        }
        if search_rect.contains(fp.pos) {
            consider(fp.pos, HotspotKind::ComponentOrigin, fp.layer == active_layer);
        }
    }

    let copper_count = idx.copper_count();
    for &(_, on_active, item_id) in &item_entries {
        if (item_id as usize) < copper_count {
            let citem = &idx.copper().items[item_id as usize];
            match citem.item {
                ItemRef::Pad { fp, pad } => {
                    if let Some(p) = board
                        .footprints
                        .nth(fp as usize)
                        .and_then(|f| f.pads.get(pad as usize))
                    {
                        consider(p.pos, HotspotKind::PadCenter, on_active);
                    }
                }
                ItemRef::Track(i) => {
                    if let Some(t) = board.tracks.nth(i as usize) {
                        extract_track_points(&t.geom, on_active, &mut consider);
                    }
                }
                ItemRef::Graphic(i) => {
                    if let Some(g) = board.graphics.nth(i as usize) {
                        extract_graphic_points(g, on_active, &mut consider);
                    }
                }
                ItemRef::FpGraphic { fp, idx: gi } => {
                    if let Some(g) = board
                        .footprints
                        .nth(fp as usize)
                        .and_then(|f| f.graphics.get(gi as usize))
                    {
                        extract_graphic_points(g, on_active, &mut consider);
                    }
                }
                _ => {}
            }
        } else {
            let extra = &idx.extra()[item_id as usize - copper_count];
            match extra.kind {
                ExtraKind::BoardGraphic(i) => {
                    if let Some(g) = board.graphics.nth(i as usize) {
                        extract_graphic_points(g, on_active, &mut consider);
                    }
                }
                ExtraKind::FpGraphic { fp, idx: gi } => {
                    if let Some(g) = board
                        .footprints
                        .nth(fp as usize)
                        .and_then(|f| f.graphics.get(gi as usize))
                    {
                        extract_graphic_points(g, on_active, &mut consider);
                    }
                }
                // Courtyard points come from its graphics (`FpGraphic`).
                ExtraKind::Text(_) | ExtraKind::Area(_) | ExtraKind::Courtyard { .. } => {}
            }
        }
    }

    if best_h.is_none() && best_v.is_none() {
        return None;
    }

    let snapped = Point::new(
        best_v.map_or(raw.x, |c| c.point.x),
        best_h.map_or(raw.y, |c| c.point.y),
    );
    let mut guides = Vec::new();
    if let Some(h) = best_h {
        guides.push(SnapGuide {
            a: h.point,
            b: Point::new(snapped.x, h.point.y),
            label: Some(format!("Align H ({})", h.kind.label())),
        });
    }
    if let Some(v) = best_v {
        guides.push(SnapGuide {
            a: v.point,
            b: Point::new(v.point.x, snapped.y),
            label: Some(format!("Align V ({})", v.kind.label())),
        });
    }

    Some(SnapResult {
        point: snapped,
        kind: SnapKind::AlignmentGuide,
        guides,
    })
}

fn extract_track_points(
    geom: &TrackGeom,
    on_active: bool,
    consider: &mut impl FnMut(Point, HotspotKind, bool),
) {
    match *geom {
        TrackGeom::Segment { a, b } => {
            consider(a, HotspotKind::TrackEnd, on_active);
            consider(b, HotspotKind::TrackEnd, on_active);
            consider(midpoint(a, b), HotspotKind::TrackMidpoint, on_active);
        }
        TrackGeom::Arc { start, mid, end } => {
            consider(start, HotspotKind::TrackEnd, on_active);
            consider(end, HotspotKind::TrackEnd, on_active);
            if let Some((cx, cy, _)) = arc_center(start, mid, end) {
                consider(
                    Point::new(cx.round() as Nm, cy.round() as Nm),
                    HotspotKind::ArcCenter,
                    on_active,
                );
            }
        }
    }
}

fn extract_graphic_points(
    g: &Graphic,
    on_active: bool,
    consider: &mut impl FnMut(Point, HotspotKind, bool),
) {
    match &g.geom {
        GraphicGeom::Simple(shape) => match *shape {
            Shape::Segment { a, b } => {
                consider(a, HotspotKind::LineEnd, on_active);
                consider(b, HotspotKind::LineEnd, on_active);
                consider(midpoint(a, b), HotspotKind::LineMidpoint, on_active);
            }
            Shape::Arc { start, mid, end } => {
                consider(start, HotspotKind::LineEnd, on_active);
                consider(end, HotspotKind::LineEnd, on_active);
                if let Some((cx, cy, _)) = arc_center(start, mid, end) {
                    consider(
                        Point::new(cx.round() as Nm, cy.round() as Nm),
                        HotspotKind::ArcCenter,
                        on_active,
                    );
                }
            }
            Shape::Circle { center, .. } => {
                consider(center, HotspotKind::ArcCenter, on_active);
            }
            Shape::Rect { a, b } => {
                consider(a, HotspotKind::GraphicPoint, on_active);
                consider(Point::new(b.x, a.y), HotspotKind::GraphicPoint, on_active);
                consider(b, HotspotKind::GraphicPoint, on_active);
                consider(Point::new(a.x, b.y), HotspotKind::GraphicPoint, on_active);
                consider(midpoint(a, b), HotspotKind::GraphicPoint, on_active);
            }
        },
        GraphicGeom::Poly(pts) => {
            for &pt in pts {
                consider(pt, HotspotKind::GraphicPoint, on_active);
            }
        }
        GraphicGeom::Text { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_rect_handles_disjoint_and_overlapping() {
        let a = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(10.0, 10.0));
        let b = Rect::from_points(Point::mm(5.0, 5.0), Point::mm(20.0, 20.0));
        assert_eq!(
            clip_rect(a, b),
            Some(Rect::from_points(Point::mm(5.0, 5.0), Point::mm(10.0, 10.0)))
        );

        let c = Rect::from_points(Point::mm(15.0, 0.0), Point::mm(20.0, 10.0));
        assert_eq!(clip_rect(a, c), None);
    }
}
