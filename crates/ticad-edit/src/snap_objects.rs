//! Object hotspot snapping (T2.097: REQ_UI_057, REQ_BRD_100, REQ_UI_063, ARCH_UI_007, ARCH_GEOM_002).
//!
//! Queries the spatial index (`ItemIndex`) within a user-configured distance for nearby objects on
//! the active layer, all layers, or off, extracts enabled hotspot points (pad centres, component
//! origins, track ends/midpoints, line ends/midpoints, arc/circle centres, graphic points, and
//! bounded-count pairwise intersections), and picks the nearest hotspot deterministically.

use crate::appearance::AppearanceHandle;
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::snap::{SnapContext, SnapGuide, SnapKind, SnapResult, SnapSource, SuspendModifier};
use std::collections::BTreeSet;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::{ItemIndex, ItemKind as ExtraKind, ItemRef};
use ticad_model::board::{Graphic, GraphicGeom, Shape, TrackGeom};
use ticad_model::geom::arc_center;
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::LayerId;

/// Preference key for object hotspot layer scope (`"all_layers"`, `"active_layer"`, `"off"`).
pub const PREF_OBJECT_SNAP_SCOPE: &str = "editor.snap_object_scope";

/// Preference key for object hotspot snap radius in nanometres (`REQ_UI_057`).
pub const PREF_OBJECT_SNAP_DISTANCE: &str = "editor.snap_object_distance_nm";

/// Preference key for the modifier combination that temporarily suspends object snapping (`REQ_UI_063`).
pub const PREF_OBJECT_SUSPEND_MODIFIER: &str = "editor.snap_suspend_object_modifier";

/// Preference keys for individually switchable object hotspot types (`REQ_BRD_100`).
pub const PREF_SNAP_PAD_CENTERS: &str = "editor.snap_pad_centers";
pub const PREF_SNAP_COMPONENT_ORIGINS: &str = "editor.snap_component_origins";
pub const PREF_SNAP_TRACK_ENDS: &str = "editor.snap_track_ends";
pub const PREF_SNAP_TRACK_MIDPOINTS: &str = "editor.snap_track_midpoints";
pub const PREF_SNAP_LINE_ENDS: &str = "editor.snap_line_ends";
pub const PREF_SNAP_LINE_MIDPOINTS: &str = "editor.snap_line_midpoints";
pub const PREF_SNAP_ARC_CENTERS: &str = "editor.snap_arc_centers";
pub const PREF_SNAP_GRAPHIC_POINTS: &str = "editor.snap_graphic_points";
pub const PREF_SNAP_INTERSECTIONS: &str = "editor.snap_intersections";

/// Default object hotspot snap radius: 0.5 mm (`500_000` nm).
pub const DEFAULT_OBJECT_SNAP_DISTANCE_NM: Nm = 500_000;

/// Maximum number of spatial-index neighbours inspected per snap query.
pub const MAX_QUERY_OBJECTS: usize = 64;

/// Maximum number of nearest linear/arc/circle objects considered for pairwise intersections.
pub const MAX_INTERSECTION_OBJECTS: usize = 8;

/// Layer scope for object hotspot snapping (`REQ_UI_057`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ObjectSnapScope {
    /// Snap to hotspots on any board layer.
    #[default]
    AllLayers,
    /// Snap only to hotspots on the active layer.
    ActiveLayer,
    /// Object hotspot snapping disabled.
    Off,
}

impl ObjectSnapScope {
    /// Parse a preference string (`"all_layers"`, `"active_layer"`, `"off"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "all_layers" | "all-layers" => Ok(Self::AllLayers),
            "active" | "active_layer" | "active-layer" | "current" | "current_layer" => {
                Ok(Self::ActiveLayer)
            }
            "off" | "none" | "disabled" => Ok(Self::Off),
            other => Err(format!(
                "unknown object-snap scope '{other}' (expected all_layers, active_layer, or off)"
            )),
        }
    }

    /// Canonical preference string identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AllLayers => "all_layers",
            Self::ActiveLayer => "active_layer",
            Self::Off => "off",
        }
    }
}

/// Individually switchable object hotspot types (`REQ_BRD_100`, `REQ_UI_057`).
///
/// Variant order defines deterministic tie-breaking priority when two hotspots are equidistant and
/// on the same layer priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HotspotKind {
    PadCenter,
    ComponentOrigin,
    TrackEnd,
    TrackMidpoint,
    LineEnd,
    LineMidpoint,
    ArcCenter,
    GraphicPoint,
    Intersection,
}

impl HotspotKind {
    /// Every hotspot kind in priority order.
    pub const ALL: [HotspotKind; 9] = [
        Self::PadCenter,
        Self::ComponentOrigin,
        Self::TrackEnd,
        Self::TrackMidpoint,
        Self::LineEnd,
        Self::LineMidpoint,
        Self::ArcCenter,
        Self::GraphicPoint,
        Self::Intersection,
    ];

    /// Preference key controlling this hotspot type.
    pub const fn pref_key(self) -> &'static str {
        match self {
            Self::PadCenter => PREF_SNAP_PAD_CENTERS,
            Self::ComponentOrigin => PREF_SNAP_COMPONENT_ORIGINS,
            Self::TrackEnd => PREF_SNAP_TRACK_ENDS,
            Self::TrackMidpoint => PREF_SNAP_TRACK_MIDPOINTS,
            Self::LineEnd => PREF_SNAP_LINE_ENDS,
            Self::LineMidpoint => PREF_SNAP_LINE_MIDPOINTS,
            Self::ArcCenter => PREF_SNAP_ARC_CENTERS,
            Self::GraphicPoint => PREF_SNAP_GRAPHIC_POINTS,
            Self::Intersection => PREF_SNAP_INTERSECTIONS,
        }
    }

    /// Human-readable target label for cursor overlay display.
    pub const fn label(self) -> &'static str {
        match self {
            Self::PadCenter => "Pad centre",
            Self::ComponentOrigin => "Component origin",
            Self::TrackEnd => "Track end",
            Self::TrackMidpoint => "Track midpoint",
            Self::LineEnd => "Line end",
            Self::LineMidpoint => "Line midpoint",
            Self::ArcCenter => "Arc centre",
            Self::GraphicPoint => "Graphic point",
            Self::Intersection => "Intersection",
        }
    }
}

/// Configuration for [`ObjectHotspotSource`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectSnapOptions {
    pub scope: ObjectSnapScope,
    pub distance_nm: Nm,
    pub suspend_modifier: SuspendModifier,
    pub pad_centers: bool,
    pub component_origins: bool,
    pub track_ends: bool,
    pub track_midpoints: bool,
    pub line_ends: bool,
    pub line_midpoints: bool,
    pub arc_centers: bool,
    pub graphic_points: bool,
    pub intersections: bool,
}

impl Default for ObjectSnapOptions {
    fn default() -> Self {
        Self {
            scope: ObjectSnapScope::AllLayers,
            distance_nm: DEFAULT_OBJECT_SNAP_DISTANCE_NM,
            suspend_modifier: SuspendModifier::Ctrl,
            pad_centers: true,
            component_origins: true,
            track_ends: true,
            track_midpoints: true,
            line_ends: true,
            line_midpoints: true,
            arc_centers: true,
            graphic_points: true,
            intersections: true,
        }
    }
}

impl ObjectSnapOptions {
    /// Options with only a single [`HotspotKind`] enabled (for isolated testing or modes).
    pub fn only(kind: HotspotKind) -> Self {
        let mut opts = Self {
            pad_centers: false,
            component_origins: false,
            track_ends: false,
            track_midpoints: false,
            line_ends: false,
            line_midpoints: false,
            arc_centers: false,
            graphic_points: false,
            intersections: false,
            ..Self::default()
        };
        opts.set_enabled(kind, true);
        opts
    }

    /// Whether `kind` is currently enabled.
    pub const fn is_enabled(&self, kind: HotspotKind) -> bool {
        match kind {
            HotspotKind::PadCenter => self.pad_centers,
            HotspotKind::ComponentOrigin => self.component_origins,
            HotspotKind::TrackEnd => self.track_ends,
            HotspotKind::TrackMidpoint => self.track_midpoints,
            HotspotKind::LineEnd => self.line_ends,
            HotspotKind::LineMidpoint => self.line_midpoints,
            HotspotKind::ArcCenter => self.arc_centers,
            HotspotKind::GraphicPoint => self.graphic_points,
            HotspotKind::Intersection => self.intersections,
        }
    }

    /// Enable or disable `kind`.
    pub fn set_enabled(&mut self, kind: HotspotKind, enabled: bool) {
        match kind {
            HotspotKind::PadCenter => self.pad_centers = enabled,
            HotspotKind::ComponentOrigin => self.component_origins = enabled,
            HotspotKind::TrackEnd => self.track_ends = enabled,
            HotspotKind::TrackMidpoint => self.track_midpoints = enabled,
            HotspotKind::LineEnd => self.line_ends = enabled,
            HotspotKind::LineMidpoint => self.line_midpoints = enabled,
            HotspotKind::ArcCenter => self.arc_centers = enabled,
            HotspotKind::GraphicPoint => self.graphic_points = enabled,
            HotspotKind::Intersection => self.intersections = enabled,
        }
    }

    /// Read options from `prefs`, falling back to defaults for any unset key.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let mut opts = Self::default();
        if let Some(scope) = prefs
            .get(PREF_OBJECT_SNAP_SCOPE)
            .and_then(|v| v.as_str().and_then(|s| ObjectSnapScope::parse(s).ok()))
        {
            opts.scope = scope;
        }
        if let Some(dist) = prefs.get(PREF_OBJECT_SNAP_DISTANCE).and_then(|v| v.as_int()) {
            opts.distance_nm = dist.max(0);
        }
        if let Some(mod_key) = prefs
            .get(PREF_OBJECT_SUSPEND_MODIFIER)
            .and_then(|v| v.as_str().and_then(|s| SuspendModifier::parse(s).ok()))
        {
            opts.suspend_modifier = mod_key;
        }
        for kind in HotspotKind::ALL {
            if let Some(val) = prefs.get(kind.pref_key()).and_then(|v| v.as_bool()) {
                opts.set_enabled(kind, val);
            }
        }
        opts
    }
}

/// Register object hotspot snapping preferences into `schema` (`T2.011`, `REQ_UI_057`, `REQ_BRD_100`, `REQ_UI_063`).
pub fn register_object_snap_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_OBJECT_SNAP_SCOPE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_OBJECT_SNAP_SCOPE,
                "Editor",
                "Object snap layer scope",
                "Layers searched for object hotspot snapping (all_layers, active_layer, or off).",
                PrefValue::String(ObjectSnapScope::default().as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "all_layers".into(),
                "active_layer".into(),
                "off".into(),
            ])),
        );
    }
    if schema.get(PREF_OBJECT_SNAP_DISTANCE).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_OBJECT_SNAP_DISTANCE,
            "Editor",
            "Object snap distance (nm)",
            "Maximum distance in nanometres within which the cursor snaps to object hotspots.",
            PrefValue::Int(DEFAULT_OBJECT_SNAP_DISTANCE_NM),
        ));
    }
    if schema.get(PREF_OBJECT_SUSPEND_MODIFIER).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_OBJECT_SUSPEND_MODIFIER,
                "Editor",
                "Suspend object snap modifier",
                "Modifier key or chord held to temporarily disable object hotspot snapping.",
                PrefValue::String(SuspendModifier::Ctrl.as_str().into()),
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

    let type_defs: [(HotspotKind, &str, &str); 9] = [
        (
            HotspotKind::PadCenter,
            "Snap to pad centres",
            "Snap cursor to footprint pad centres.",
        ),
        (
            HotspotKind::ComponentOrigin,
            "Snap to component origins",
            "Snap cursor to component footprint origins.",
        ),
        (
            HotspotKind::TrackEnd,
            "Snap to track ends",
            "Snap cursor to copper track endpoints.",
        ),
        (
            HotspotKind::TrackMidpoint,
            "Snap to track midpoints",
            "Snap cursor to copper track midpoints.",
        ),
        (
            HotspotKind::LineEnd,
            "Snap to line ends",
            "Snap cursor to graphic line and arc endpoints.",
        ),
        (
            HotspotKind::LineMidpoint,
            "Snap to line midpoints",
            "Snap cursor to graphic line midpoints.",
        ),
        (
            HotspotKind::ArcCenter,
            "Snap to arc and circle centres",
            "Snap cursor to arc and circle centres.",
        ),
        (
            HotspotKind::GraphicPoint,
            "Snap to graphic points",
            "Snap cursor to graphic polygon vertices, rectangle corners, and arc midpoints.",
        ),
        (
            HotspotKind::Intersection,
            "Snap to intersections",
            "Snap cursor to intersections between nearby lines, tracks, arcs, and circles.",
        ),
    ];
    for (kind, title, desc) in type_defs {
        if schema.get(kind.pref_key()).is_none() {
            let _ = schema.register(SettingDef::new(
                kind.pref_key(),
                "Editor",
                title,
                desc,
                PrefValue::Bool(true),
            ));
        }
    }
}

/// [`SnapSource`] for board object hotspots (`SnapKind::ObjectHotspot`).
pub struct ObjectHotspotSource {
    prefs: Option<PrefsHandle>,
    appearance: Option<AppearanceHandle>,
    options: ObjectSnapOptions,
}

impl Default for ObjectHotspotSource {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectHotspotSource {
    /// Create a source with default options (no prefs handle).
    pub fn new() -> Self {
        Self {
            prefs: None,
            appearance: None,
            options: ObjectSnapOptions::default(),
        }
    }

    /// Create a source with explicit static options.
    pub fn with_options(options: ObjectSnapOptions) -> Self {
        Self {
            prefs: None,
            appearance: None,
            options,
        }
    }

    /// Create a source backed by user preferences [`PrefsHandle`].
    pub fn with_prefs(prefs: PrefsHandle) -> Self {
        let _ = prefs.register_schema(register_object_snap_prefs);
        Self {
            prefs: Some(prefs),
            appearance: None,
            options: ObjectSnapOptions::default(),
        }
    }

    /// Attach an [`AppearanceHandle`] used to resolve the active layer when `SnapContext::active_layer` is `None`.
    pub fn with_appearance(mut self, appearance: AppearanceHandle) -> Self {
        self.appearance = Some(appearance);
        self
    }

    fn effective_options(&self) -> ObjectSnapOptions {
        self.prefs
            .as_ref()
            .map(ObjectSnapOptions::from_prefs)
            .unwrap_or(self.options)
    }

    fn active_layer(&self, context: &SnapContext) -> LayerId {
        context
            .active_layer
            .or_else(|| self.appearance.as_ref().map(|a| a.active_layer()))
            .unwrap_or(LayerId::F_CU)
    }
}

impl SnapSource for ObjectHotspotSource {
    fn kind(&self) -> SnapKind {
        SnapKind::ObjectHotspot
    }

    fn try_snap(
        &self,
        raw: Point,
        context: &SnapContext,
        snapshot: &Snapshot,
    ) -> Option<SnapResult> {
        let opts = self.effective_options();
        if opts.scope == ObjectSnapScope::Off
            || opts.distance_nm <= 0
            || opts.suspend_modifier.is_held(context.modifiers)
        {
            return None;
        }

        let active_layer = self.active_layer(context);
        let best = find_best_hotspot(raw, active_layer, &opts, snapshot)?;
        Some(SnapResult {
            point: best.point,
            kind: SnapKind::ObjectHotspot,
            guides: vec![SnapGuide {
                a: best.point,
                b: best.point,
                label: Some(best.kind.label().into()),
            }],
        })
    }
}

#[derive(Clone, Copy, Debug)]
struct HotspotCandidate {
    point: Point,
    kind: HotspotKind,
    on_active_layer: bool,
    dist_sq: u128,
}

impl HotspotCandidate {
    fn sort_key(&self) -> (u128, bool, HotspotKind, Nm, Nm) {
        (
            self.dist_sq,
            !self.on_active_layer,
            self.kind,
            self.point.x,
            self.point.y,
        )
    }
}

#[derive(Clone, Copy, Debug)]
enum IntersectPrim {
    Segment { a: Point, b: Point },
    Arc { start: Point, mid: Point, end: Point },
    Circle { center: Point, radius: Nm },
}

#[derive(Clone, Copy, Debug)]
struct IntersectObject {
    dist_sq: u128,
    item_id: u32,
    on_active_layer: bool,
    prim: IntersectPrim,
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
    let clamped_x = p.x.clamp(bb.min.x, bb.max.x);
    let clamped_y = p.y.clamp(bb.min.y, bb.max.y);
    dist_sq(p, Point::new(clamped_x, clamped_y))
}

fn midpoint(a: Point, b: Point) -> Point {
    Point::new(
        ((a.x as i128 + b.x as i128) / 2) as Nm,
        ((a.y as i128 + b.y as i128) / 2) as Nm,
    )
}

fn arc_midpoint(start: Point, mid: Point, end: Point) -> Point {
    let Some((cx, cy, r)) = arc_center(start, mid, end) else {
        return mid;
    };
    let ang = |p: Point| (p.y as f64 - cy).atan2(p.x as f64 - cx);
    let norm = |x: f64| x.rem_euclid(std::f64::consts::TAU);
    let (a0, am, a1) = (ang(start), ang(mid), ang(end));
    let ccw_to_end = norm(a1 - a0);
    let ccw_to_mid = norm(am - a0);
    let sweep = if ccw_to_mid <= ccw_to_end {
        ccw_to_end
    } else {
        ccw_to_end - std::f64::consts::TAU
    };
    let half = a0 + sweep * 0.5;
    Point::new(
        (cx + r * half.cos()).round() as Nm,
        (cy + r * half.sin()).round() as Nm,
    )
}

fn find_best_hotspot(
    raw: Point,
    active_layer: LayerId,
    opts: &ObjectSnapOptions,
    snapshot: &Snapshot,
) -> Option<HotspotCandidate> {
    let board = &snapshot.board;
    let r = opts.distance_nm.max(0);
    let max_dist_sq = (r as u128) * (r as u128);
    let query_rect = Rect::from_points(raw, raw).inflate(r);

    let idx = snapshot
        .stage(INDEX_STAGE_KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
        .unwrap_or_else(|| Arc::new(ItemIndex::build(board)));

    // Collect bounded spatial-index neighbours sorted by bbox distance to `raw`.
    let mut item_entries: Vec<(u128, bool, u32)> = Vec::new();
    let mut seen_ids = BTreeSet::new();

    match opts.scope {
        ObjectSnapScope::Off => return None,
        ObjectSnapScope::ActiveLayer => {
            for id in idx.query(active_layer, &query_rect) {
                if seen_ids.insert(id) {
                    let d = bbox_dist_sq(raw, &idx.bbox(id));
                    if d <= max_dist_sq {
                        item_entries.push((d, true, id));
                    }
                }
            }
        }
        ObjectSnapScope::AllLayers => {
            // Query active layer first, then all remaining layers in LayerId order.
            for id in idx.query(active_layer, &query_rect) {
                if seen_ids.insert(id) {
                    let d = bbox_dist_sq(raw, &idx.bbox(id));
                    if d <= max_dist_sq {
                        item_entries.push((d, true, id));
                    }
                }
            }
            for layer_num in 0u8..128 {
                let layer = LayerId(layer_num);
                if layer == active_layer {
                    continue;
                }
                for id in idx.query(layer, &query_rect) {
                    if seen_ids.insert(id) {
                        let d = bbox_dist_sq(raw, &idx.bbox(id));
                        if d <= max_dist_sq {
                            let on_active = idx.layers(id).contains(active_layer);
                            item_entries.push((d, on_active, id));
                        }
                    }
                }
            }
        }
    }

    item_entries.sort_unstable_by_key(|&(d, on_active, id)| (d, !on_active, id));
    item_entries.truncate(MAX_QUERY_OBJECTS);

    let mut best: Option<HotspotCandidate> = None;
    let mut consider = |point: Point, kind: HotspotKind, on_active_layer: bool| {
        if !opts.is_enabled(kind) {
            return;
        }
        let d = dist_sq(raw, point);
        if d > max_dist_sq {
            return;
        }
        let cand = HotspotCandidate {
            point,
            kind,
            on_active_layer,
            dist_sq: d,
        };
        if best.is_none_or(|b| cand.sort_key() < b.sort_key()) {
            best = Some(cand);
        }
    };

    // Component origins (footprints may have origins outside any pad/graphic bbox).
    if opts.component_origins {
        for fp in board.footprints.iter() {
            if opts.scope == ObjectSnapScope::ActiveLayer && fp.layer != active_layer {
                continue;
            }
            if query_rect.contains(fp.pos) {
                consider(
                    fp.pos,
                    HotspotKind::ComponentOrigin,
                    fp.layer == active_layer,
                );
            }
        }
    }

    let copper_count = idx.copper_count();
    let mut ix_prims: Vec<IntersectObject> = Vec::new();

    for &(bbox_d, on_active, item_id) in &item_entries {
        if (item_id as usize) < copper_count {
            let citem = &idx.copper().items[item_id as usize];
            match citem.item {
                ItemRef::Pad { fp, pad } => {
                    if let Some(p) = board.footprints.nth(fp as usize).and_then(|f| f.pads.get(pad as usize)) {
                        consider(p.pos, HotspotKind::PadCenter, on_active);
                    }
                }
                ItemRef::Track(i) => {
                    if let Some(t) = board.tracks.nth(i as usize) {
                        extract_track_hotspots(
                            &t.geom,
                            on_active,
                            bbox_d,
                            item_id,
                            &mut consider,
                            opts.intersections.then_some(&mut ix_prims),
                        );
                    }
                }
                ItemRef::Graphic(i) => {
                    if let Some(g) = board.graphics.nth(i as usize) {
                        extract_graphic_hotspots(
                            g,
                            on_active,
                            bbox_d,
                            item_id,
                            &mut consider,
                            opts.intersections.then_some(&mut ix_prims),
                        );
                    }
                }
                ItemRef::FpGraphic { fp, idx: gi } => {
                    if let Some(g) = board
                        .footprints
                        .nth(fp as usize)
                        .and_then(|f| f.graphics.get(gi as usize))
                    {
                        extract_graphic_hotspots(
                            g,
                            on_active,
                            bbox_d,
                            item_id,
                            &mut consider,
                            opts.intersections.then_some(&mut ix_prims),
                        );
                    }
                }
                _ => {}
            }
        } else {
            let extra = &idx.extra()[item_id as usize - copper_count];
            match extra.kind {
                ExtraKind::BoardGraphic(i) => {
                    if let Some(g) = board.graphics.nth(i as usize) {
                        extract_graphic_hotspots(
                            g,
                            on_active,
                            bbox_d,
                            item_id,
                            &mut consider,
                            opts.intersections.then_some(&mut ix_prims),
                        );
                    }
                }
                ExtraKind::FpGraphic { fp, idx: gi } => {
                    if let Some(g) = board
                        .footprints
                        .nth(fp as usize)
                        .and_then(|f| f.graphics.get(gi as usize))
                    {
                        extract_graphic_hotspots(
                            g,
                            on_active,
                            bbox_d,
                            item_id,
                            &mut consider,
                            opts.intersections.then_some(&mut ix_prims),
                        );
                    }
                }
                // Courtyard points come from its graphics (`FpGraphic`).
                ExtraKind::Text(_) | ExtraKind::Area(_) | ExtraKind::Courtyard { .. } => {}
            }
        }
    }

    // Intersections only among the nearest few objects (bounded O(1) pairs).
    if opts.intersections && ix_prims.len() >= 2 {
        ix_prims.sort_unstable_by_key(|o| (o.dist_sq, !o.on_active_layer, o.item_id));
        ix_prims.truncate(MAX_INTERSECTION_OBJECTS);
        for i in 0..ix_prims.len() {
            for j in (i + 1)..ix_prims.len() {
                if ix_prims[i].item_id == ix_prims[j].item_id {
                    continue;
                }
                let on_active = ix_prims[i].on_active_layer && ix_prims[j].on_active_layer;
                for pt in intersect_prims(ix_prims[i].prim, ix_prims[j].prim) {
                    consider(pt, HotspotKind::Intersection, on_active);
                }
            }
        }
    }

    best
}

fn extract_track_hotspots(
    geom: &TrackGeom,
    on_active: bool,
    bbox_d: u128,
    item_id: u32,
    consider: &mut impl FnMut(Point, HotspotKind, bool),
    ix_prims: Option<&mut Vec<IntersectObject>>,
) {
    match *geom {
        TrackGeom::Segment { a, b } => {
            consider(a, HotspotKind::TrackEnd, on_active);
            consider(b, HotspotKind::TrackEnd, on_active);
            consider(midpoint(a, b), HotspotKind::TrackMidpoint, on_active);
            if let Some(prims) = ix_prims {
                prims.push(IntersectObject {
                    dist_sq: bbox_d,
                    item_id,
                    on_active_layer: on_active,
                    prim: IntersectPrim::Segment { a, b },
                });
            }
        }
        TrackGeom::Arc { start, mid, end } => {
            consider(start, HotspotKind::TrackEnd, on_active);
            consider(end, HotspotKind::TrackEnd, on_active);
            consider(
                arc_midpoint(start, mid, end),
                HotspotKind::TrackMidpoint,
                on_active,
            );
            if let Some((cx, cy, _)) = arc_center(start, mid, end) {
                consider(
                    Point::new(cx.round() as Nm, cy.round() as Nm),
                    HotspotKind::ArcCenter,
                    on_active,
                );
            }
            if let Some(prims) = ix_prims {
                prims.push(IntersectObject {
                    dist_sq: bbox_d,
                    item_id,
                    on_active_layer: on_active,
                    prim: IntersectPrim::Arc { start, mid, end },
                });
            }
        }
    }
}

fn extract_graphic_hotspots(
    g: &Graphic,
    on_active: bool,
    bbox_d: u128,
    item_id: u32,
    consider: &mut impl FnMut(Point, HotspotKind, bool),
    mut ix_prims: Option<&mut Vec<IntersectObject>>,
) {
    match &g.geom {
        GraphicGeom::Simple(shape) => match *shape {
            Shape::Segment { a, b } => {
                consider(a, HotspotKind::LineEnd, on_active);
                consider(b, HotspotKind::LineEnd, on_active);
                consider(midpoint(a, b), HotspotKind::LineMidpoint, on_active);
                if let Some(prims) = ix_prims {
                    prims.push(IntersectObject {
                        dist_sq: bbox_d,
                        item_id,
                        on_active_layer: on_active,
                        prim: IntersectPrim::Segment { a, b },
                    });
                }
            }
            Shape::Arc { start, mid, end } => {
                consider(start, HotspotKind::LineEnd, on_active);
                consider(end, HotspotKind::LineEnd, on_active);
                consider(arc_midpoint(start, mid, end), HotspotKind::LineMidpoint, on_active);
                consider(mid, HotspotKind::GraphicPoint, on_active);
                if let Some((cx, cy, _)) = arc_center(start, mid, end) {
                    consider(
                        Point::new(cx.round() as Nm, cy.round() as Nm),
                        HotspotKind::ArcCenter,
                        on_active,
                    );
                }
                if let Some(prims) = ix_prims {
                    prims.push(IntersectObject {
                        dist_sq: bbox_d,
                        item_id,
                        on_active_layer: on_active,
                        prim: IntersectPrim::Arc { start, mid, end },
                    });
                }
            }
            Shape::Circle { center, radius } => {
                consider(center, HotspotKind::ArcCenter, on_active);
                if radius > 0 {
                    consider(
                        Point::new(center.x.saturating_add(radius), center.y),
                        HotspotKind::GraphicPoint,
                        on_active,
                    );
                    consider(
                        Point::new(center.x.saturating_sub(radius), center.y),
                        HotspotKind::GraphicPoint,
                        on_active,
                    );
                    consider(
                        Point::new(center.x, center.y.saturating_add(radius)),
                        HotspotKind::GraphicPoint,
                        on_active,
                    );
                    consider(
                        Point::new(center.x, center.y.saturating_sub(radius)),
                        HotspotKind::GraphicPoint,
                        on_active,
                    );
                    if let Some(prims) = ix_prims {
                        prims.push(IntersectObject {
                            dist_sq: bbox_d,
                            item_id,
                            on_active_layer: on_active,
                            prim: IntersectPrim::Circle { center, radius },
                        });
                    }
                }
            }
            Shape::Rect { a, b } => {
                let corners = [
                    Point::new(a.x, a.y),
                    Point::new(b.x, a.y),
                    Point::new(b.x, b.y),
                    Point::new(a.x, b.y),
                ];
                for i in 0..4 {
                    let c0 = corners[i];
                    let c1 = corners[(i + 1) % 4];
                    consider(c0, HotspotKind::GraphicPoint, on_active);
                    consider(midpoint(c0, c1), HotspotKind::LineMidpoint, on_active);
                    if let Some(prims) = ix_prims.as_deref_mut() {
                        prims.push(IntersectObject {
                            dist_sq: bbox_d,
                            item_id,
                            on_active_layer: on_active,
                            prim: IntersectPrim::Segment { a: c0, b: c1 },
                        });
                    }
                }
            }
        },
        GraphicGeom::Poly(pts) => {
            for &p in pts {
                consider(p, HotspotKind::GraphicPoint, on_active);
            }
            if pts.len() >= 2 {
                for w in pts.windows(2) {
                    consider(midpoint(w[0], w[1]), HotspotKind::LineMidpoint, on_active);
                    if let Some(prims) = ix_prims.as_deref_mut() {
                        prims.push(IntersectObject {
                            dist_sq: bbox_d,
                            item_id,
                            on_active_layer: on_active,
                            prim: IntersectPrim::Segment { a: w[0], b: w[1] },
                        });
                    }
                }
            }
        }
        GraphicGeom::Text { .. } => {}
    }
}

fn intersect_prims(a: IntersectPrim, b: IntersectPrim) -> Vec<Point> {
    match (a, b) {
        (IntersectPrim::Segment { a: p1, b: p2 }, IntersectPrim::Segment { a: p3, b: p4 }) => {
            intersect_segments(p1, p2, p3, p4).into_iter().collect()
        }
        (IntersectPrim::Segment { a: p1, b: p2 }, IntersectPrim::Circle { center, radius })
        | (IntersectPrim::Circle { center, radius }, IntersectPrim::Segment { a: p1, b: p2 }) => {
            intersect_seg_circle(p1, p2, center.x as f64, center.y as f64, radius as f64)
        }
        (
            IntersectPrim::Segment { a: p1, b: p2 },
            IntersectPrim::Arc { start, mid, end },
        )
        | (
            IntersectPrim::Arc { start, mid, end },
            IntersectPrim::Segment { a: p1, b: p2 },
        ) => {
            let Some((cx, cy, r)) = arc_center(start, mid, end) else {
                return intersect_segments(p1, p2, start, end).into_iter().collect();
            };
            intersect_seg_circle(p1, p2, cx, cy, r)
                .into_iter()
                .filter(|&p| point_on_arc_sweep(p, start, mid, end, cx, cy))
                .collect()
        }
        (
            IntersectPrim::Circle { center: c1, radius: r1 },
            IntersectPrim::Circle { center: c2, radius: r2 },
        ) => intersect_circles(c1.x as f64, c1.y as f64, r1 as f64, c2.x as f64, c2.y as f64, r2 as f64),
        (
            IntersectPrim::Circle { center, radius },
            IntersectPrim::Arc { start, mid, end },
        )
        | (
            IntersectPrim::Arc { start, mid, end },
            IntersectPrim::Circle { center, radius },
        ) => {
            let Some((cx, cy, r)) = arc_center(start, mid, end) else {
                return intersect_seg_circle(start, end, center.x as f64, center.y as f64, radius as f64);
            };
            intersect_circles(center.x as f64, center.y as f64, radius as f64, cx, cy, r)
                .into_iter()
                .filter(|&p| point_on_arc_sweep(p, start, mid, end, cx, cy))
                .collect()
        }
        (
            IntersectPrim::Arc { start: s1, mid: m1, end: e1 },
            IntersectPrim::Arc { start: s2, mid: m2, end: e2 },
        ) => {
            let (Some((cx1, cy1, r1)), Some((cx2, cy2, r2))) =
                (arc_center(s1, m1, e1), arc_center(s2, m2, e2))
            else {
                return Vec::new();
            };
            intersect_circles(cx1, cy1, r1, cx2, cy2, r2)
                .into_iter()
                .filter(|&p| {
                    point_on_arc_sweep(p, s1, m1, e1, cx1, cy1)
                        && point_on_arc_sweep(p, s2, m2, e2, cx2, cy2)
                })
                .collect()
        }
    }
}

fn intersect_segments(p1: Point, p2: Point, p3: Point, p4: Point) -> Option<Point> {
    let (x1, y1) = (p1.x as f64, p1.y as f64);
    let (x2, y2) = (p2.x as f64, p2.y as f64);
    let (x3, y3) = (p3.x as f64, p3.y as f64);
    let (x4, y4) = (p4.x as f64, p4.y as f64);

    let dx1 = x2 - x1;
    let dy1 = y2 - y1;
    let dx2 = x4 - x3;
    let dy2 = y4 - y3;
    let denom = dx1 * dy2 - dy1 * dx2;
    if denom.abs() < 1e-6 {
        return None;
    }
    let rx = x3 - x1;
    let ry = y3 - y1;
    let t = (rx * dy2 - ry * dx2) / denom;
    let u = (rx * dy1 - ry * dx1) / denom;
    let eps = 1e-9;
    if (-eps..=1.0 + eps).contains(&t) && (-eps..=1.0 + eps).contains(&u) {
        let ix = (x1 + t * dx1).round() as Nm;
        let iy = (y1 + t * dy1).round() as Nm;
        Some(Point::new(ix, iy))
    } else {
        None
    }
}

fn intersect_seg_circle(p1: Point, p2: Point, cx: f64, cy: f64, r: f64) -> Vec<Point> {
    if r <= 0.0 {
        return Vec::new();
    }
    let (x1, y1) = (p1.x as f64 - cx, p1.y as f64 - cy);
    let (x2, y2) = (p2.x as f64 - cx, p2.y as f64 - cy);
    let dx = x2 - x1;
    let dy = y2 - y1;
    let a = dx * dx + dy * dy;
    if a < 1e-6 {
        return Vec::new();
    }
    let b = 2.0 * (x1 * dx + y1 * dy);
    let c = x1 * x1 + y1 * y1 - r * r;
    let disc = b * b - 4.0 * a * c;
    if disc < -1e-3 {
        return Vec::new();
    }
    let sqrt_disc = disc.max(0.0).sqrt();
    let mut out = Vec::new();
    for t in [(-b - sqrt_disc) / (2.0 * a), (-b + sqrt_disc) / (2.0 * a)] {
        if (-1e-9..=1.0 + 1e-9).contains(&t) {
            let pt = Point::new(
                (cx + x1 + t * dx).round() as Nm,
                (cy + y1 + t * dy).round() as Nm,
            );
            if !out.contains(&pt) {
                out.push(pt);
            }
        }
    }
    out
}

fn intersect_circles(cx1: f64, cy1: f64, r1: f64, cx2: f64, cy2: f64, r2: f64) -> Vec<Point> {
    if r1 <= 0.0 || r2 <= 0.0 {
        return Vec::new();
    }
    let dx = cx2 - cx1;
    let dy = cy2 - cy1;
    let d = (dx * dx + dy * dy).sqrt();
    if d < 1e-3 || d > r1 + r2 + 1.0 || d < (r1 - r2).abs() - 1.0 {
        return Vec::new();
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h2 = (r1 * r1 - a * a).max(0.0);
    let h = h2.sqrt();
    let px = cx1 + a * dx / d;
    let py = cy1 + a * dy / d;
    let rx = -dy * (h / d);
    let ry = dx * (h / d);
    let p1 = Point::new((px + rx).round() as Nm, (py + ry).round() as Nm);
    let p2 = Point::new((px - rx).round() as Nm, (py - ry).round() as Nm);
    if p1 == p2 {
        vec![p1]
    } else {
        vec![p1, p2]
    }
}

fn point_on_arc_sweep(p: Point, start: Point, mid: Point, end: Point, cx: f64, cy: f64) -> bool {
    let ang = |pt: Point| (pt.y as f64 - cy).atan2(pt.x as f64 - cx);
    let norm = |x: f64| x.rem_euclid(std::f64::consts::TAU);
    let (a0, am, a1, ap) = (ang(start), ang(mid), ang(end), ang(p));
    let ccw_to_end = norm(a1 - a0);
    let ccw_to_mid = norm(am - a0);
    let eps = 1e-4;
    if ccw_to_mid <= ccw_to_end {
        norm(ap - a0) <= ccw_to_end + eps
    } else {
        norm(a0 - ap) <= norm(a0 - a1) + eps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::Modifiers;
    use ticad_model::board::Track;
    use ticad_model::{Board, NetId};

    #[test]
    fn scope_parse_and_round_trip() {
        for scope in [
            ObjectSnapScope::AllLayers,
            ObjectSnapScope::ActiveLayer,
            ObjectSnapScope::Off,
        ] {
            assert_eq!(ObjectSnapScope::parse(scope.as_str()).unwrap(), scope);
        }
        assert!(ObjectSnapScope::parse("bogus").is_err());
    }

    #[test]
    fn segment_and_circle_intersections() {
        let ix = intersect_segments(
            Point::new(0, 0),
            Point::new(10_000, 10_000),
            Point::new(0, 10_000),
            Point::new(10_000, 0),
        );
        assert_eq!(ix, Some(Point::new(5_000, 5_000)));

        let seg_circ = intersect_seg_circle(
            Point::new(-5_000, 0),
            Point::new(5_000, 0),
            0.0,
            0.0,
            3_000.0,
        );
        assert_eq!(
            seg_circ,
            vec![Point::new(-3_000, 0), Point::new(3_000, 0)]
        );

        let circ_circ = intersect_circles(0.0, 0.0, 5_000.0, 8_000.0, 0.0, 5_000.0);
        assert_eq!(
            circ_circ,
            vec![Point::new(4_000, 3_000), Point::new(4_000, -3_000)]
        );
    }

    #[test]
    fn arc_midpoint_lies_on_circle() {
        let start = Point::new(1_000_000, 0);
        let mid = Point::new(0, 1_000_000);
        let end = Point::new(-1_000_000, 0);
        assert_eq!(arc_midpoint(start, mid, end), mid);
    }

    #[test]
    fn bounded_neighbour_count_caps_dense_queries() {
        let mut board = Board::new();
        for i in 0..200 {
            board.tracks.push(Track {
                geom: TrackGeom::Segment {
                    a: Point::new(i * 1_000, 0),
                    b: Point::new(i * 1_000, 100_000),
                },
                width: 100_000,
                layer: LayerId::F_CU,
                net: NetId::NONE,
                locked: false,
                uuid: format!("t{i}"),
            });
        }
        let snap = Snapshot::new(1, Arc::new(board));
        let src = ObjectHotspotSource::new();
        let res = src.try_snap(
            Point::new(100_050, 100),
            &SnapContext::cursor(Modifiers::NONE),
            &snap,
        );
        let hit = res.expect("should snap to nearest track end");
        assert_eq!(hit.kind, SnapKind::ObjectHotspot);
        assert_eq!(hit.point, Point::new(100_000, 0));
    }
}
