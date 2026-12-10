//! Component alignment guides during move (T2.133: REQ_BRD_098, ARCH_UI_007).
//!
//! [`AlignmentGuideSource`] implements [`SnapSource`] at priority [`SnapKind::AlignmentGuide`].
//! When invoked with a move [`SnapContext`] (`context.anchor.is_some()`), it resolves the moved
//! component, queries the nearest nearby components within a bounded search radius, compares edges,
//! centres, and pad centres independently along X and Y, and returns the snapped position along
//! with exact horizontal/vertical [`SnapGuide`] segments.

use crate::grid_types::GridObjectType;
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::snap::{SnapContext, SnapGuide, SnapKind, SnapResult, SnapSource};
use crate::view_fit::footprint_bbox;
use std::collections::BTreeSet;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::{ItemIndex, ItemKind as ExtraKind, ItemRef};
use ticad_model::board::Footprint;
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::{Board, LayerId};

/// Preference key for enabling/disabling component alignment guides during move.
pub const PREF_ALIGN_SNAP_ENABLED: &str = "editor.snap_align_enabled";

/// Preference key for component alignment snap distance in nanometres.
pub const PREF_ALIGN_SNAP_DISTANCE: &str = "editor.snap_align_distance_nm";

/// Preference key for aligning to component bounding-box edges.
pub const PREF_ALIGN_EDGES: &str = "editor.snap_align_edges";

/// Preference key for aligning to component bounding-box centres.
pub const PREF_ALIGN_CENTERS: &str = "editor.snap_align_centers";

/// Preference key for aligning to component pad centres.
pub const PREF_ALIGN_PAD_CENTERS: &str = "editor.snap_align_pad_centers";

/// Default alignment snap tolerance: 0.5 mm (`500_000` nm).
pub const DEFAULT_ALIGN_SNAP_DISTANCE_NM: Nm = 500_000;

/// Default search radius around the moved component for nearby components: 100 mm.
pub const DEFAULT_ALIGN_SEARCH_RADIUS_NM: Nm = 100_000_000;

/// Maximum number of nearest components compared per snap query.
pub const MAX_NEARBY_COMPONENTS: usize = 32;

/// Boards with at most this many footprints can scan `Board::footprints` directly so padless/graphicless
/// footprints are still found without building extra index entries.
const MAX_DIRECT_FOOTPRINT_SCAN: usize = 64;

const SEARCH_LAYERS: [LayerId; 6] = [
    LayerId::F_CU,
    LayerId::B_CU,
    LayerId::F_SILKS,
    LayerId::B_SILKS,
    LayerId::F_CRTYD,
    LayerId::B_CRTYD,
];

/// Configuration for [`AlignmentGuideSource`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlignmentSnapConfig {
    pub enabled: bool,
    pub radius_nm: Nm,
    pub search_radius_nm: Nm,
    pub edges: bool,
    pub centers: bool,
    pub pad_centers: bool,
    pub max_nearby_components: usize,
}

impl Default for AlignmentSnapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            radius_nm: DEFAULT_ALIGN_SNAP_DISTANCE_NM,
            search_radius_nm: DEFAULT_ALIGN_SEARCH_RADIUS_NM,
            edges: true,
            centers: true,
            pad_centers: true,
            max_nearby_components: MAX_NEARBY_COMPONENTS,
        }
    }
}

/// Register component alignment guide preferences into `schema`.
pub fn register_align_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ALIGN_SNAP_ENABLED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ALIGN_SNAP_ENABLED,
            "Editor",
            "Enable alignment guides",
            "Show and snap to alignment guides of nearby components while moving.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_ALIGN_SNAP_DISTANCE).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ALIGN_SNAP_DISTANCE,
            "Editor",
            "Alignment guide snap distance (nm)",
            "Maximum distance in nanometres for snapping to nearby component alignment guides.",
            PrefValue::Int(DEFAULT_ALIGN_SNAP_DISTANCE_NM),
        ));
    }
    for (key, title, desc) in [
        (
            PREF_ALIGN_EDGES,
            "Align to component edges",
            "Snap moved components to nearby component bounding-box edges.",
        ),
        (
            PREF_ALIGN_CENTERS,
            "Align to component centres",
            "Snap moved components to nearby component bounding-box centres.",
        ),
        (
            PREF_ALIGN_PAD_CENTERS,
            "Align to pad centres",
            "Snap moved component pad centres to nearby component pad centres.",
        ),
    ] {
        if schema.get(key).is_none() {
            let _ = schema.register(SettingDef::new(
                key,
                "Editor",
                title,
                desc,
                PrefValue::Bool(true),
            ));
        }
    }
}

/// Snap source emitting alignment guides and snapped offsets for a moved component (`REQ_BRD_098`).
pub struct AlignmentGuideSource {
    prefs: Option<PrefsHandle>,
    config: AlignmentSnapConfig,
}

impl Default for AlignmentGuideSource {
    fn default() -> Self {
        Self::new()
    }
}

impl AlignmentGuideSource {
    /// Create an alignment guide snap source with default configuration.
    pub fn new() -> Self {
        Self {
            prefs: None,
            config: AlignmentSnapConfig::default(),
        }
    }

    /// Create an alignment guide snap source with an explicit snap tolerance in nanometres.
    pub fn with_radius(radius_nm: Nm) -> Self {
        Self {
            prefs: None,
            config: AlignmentSnapConfig {
                radius_nm: radius_nm.max(0),
                ..AlignmentSnapConfig::default()
            },
        }
    }

    /// Create an alignment guide snap source with an explicit [`AlignmentSnapConfig`].
    pub fn with_config(config: AlignmentSnapConfig) -> Self {
        Self {
            prefs: None,
            config: AlignmentSnapConfig {
                radius_nm: config.radius_nm.max(0),
                search_radius_nm: config.search_radius_nm.max(0),
                ..config
            },
        }
    }

    /// Create an alignment guide snap source backed by user preferences.
    pub fn with_prefs(prefs: PrefsHandle) -> Self {
        let _ = prefs.register_schema(register_align_prefs);
        Self {
            prefs: Some(prefs),
            config: AlignmentSnapConfig::default(),
        }
    }

    fn effective_config(&self) -> AlignmentSnapConfig {
        let mut cfg = self.config;
        let Some(prefs) = &self.prefs else {
            return cfg;
        };
        if let Some(v) = prefs.get(PREF_ALIGN_SNAP_ENABLED).and_then(|v| v.as_bool()) {
            cfg.enabled = v;
        }
        if let Some(v) = prefs.get(PREF_ALIGN_SNAP_DISTANCE).and_then(|v| v.as_int()) {
            cfg.radius_nm = v.max(0);
        }
        if let Some(v) = prefs.get(PREF_ALIGN_EDGES).and_then(|v| v.as_bool()) {
            cfg.edges = v;
        }
        if let Some(v) = prefs.get(PREF_ALIGN_CENTERS).and_then(|v| v.as_bool()) {
            cfg.centers = v;
        }
        if let Some(v) = prefs.get(PREF_ALIGN_PAD_CENTERS).and_then(|v| v.as_bool()) {
            cfg.pad_centers = v;
        }
        cfg
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum AlignFeatureKind {
    Center,
    PadCenter,
    Edge,
}

impl AlignFeatureKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Center => "Centre",
            Self::PadCenter => "Pad centre",
            Self::Edge => "Edge",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct AxisCandidate {
    abs_offset: Nm,
    offset: Nm,
    kind: AlignFeatureKind,
    comp_dist_sq: i128,
    target_coord: Nm,
    fp_idx: usize,
    moved_span_min: Nm,
    moved_span_max: Nm,
    target_span_min: Nm,
    target_span_max: Nm,
}

impl AxisCandidate {
    fn is_better_than(&self, other: &Self) -> bool {
        (
            self.abs_offset,
            self.kind,
            self.comp_dist_sq,
            self.target_coord,
            self.fp_idx,
        ) < (
            other.abs_offset,
            other.kind,
            other.comp_dist_sq,
            other.target_coord,
            other.fp_idx,
        )
    }
}

fn rect_center(r: Rect) -> Point {
    let cx = ((r.min.x as i128 + r.max.x as i128) / 2) as Nm;
    let cy = ((r.min.y as i128 + r.max.y as i128) / 2) as Nm;
    Point::new(cx, cy)
}

fn translate_rect(r: Rect, delta: Point) -> Rect {
    Rect::from_points(
        Point::new(r.min.x.saturating_add(delta.x), r.min.y.saturating_add(delta.y)),
        Point::new(r.max.x.saturating_add(delta.x), r.max.y.saturating_add(delta.y)),
    )
}

fn dist_sq(a: Point, b: Point) -> i128 {
    let dx = (a.x as i128) - (b.x as i128);
    let dy = (a.y as i128) - (b.y as i128);
    dx * dx + dy * dy
}

fn resolve_moved_footprint(
    board: &Board,
    anchor: Point,
    hint: Option<usize>,
) -> Option<(usize, &Footprint)> {
    if let Some(idx) = hint {
        return board.footprints.nth(idx).map(|fp| (idx, fp));
    }
    if let Some(found) = board
        .footprints
        .iter()
        .enumerate()
        .find(|(_, fp)| fp.pos == anchor)
    {
        return Some(found);
    }
    board
        .footprints
        .iter()
        .enumerate()
        .find(|(_, fp)| fp.pads.iter().any(|p| p.pos == anchor))
}

fn collect_nearby_footprints(
    board: &Board,
    snapshot: &Snapshot,
    moved_idx: usize,
    candidate_bbox: Rect,
    candidate_center: Point,
    cfg: &AlignmentSnapConfig,
) -> Vec<(i128, usize)> {
    if cfg.max_nearby_components == 0 {
        return Vec::new();
    }
    let search_rect = candidate_bbox.inflate(cfg.search_radius_nm);
    let mut nearby: Vec<(i128, usize)> = Vec::new();

    if board.footprints.len() <= MAX_DIRECT_FOOTPRINT_SCAN {
        for (idx, fp) in board.footprints.iter().enumerate() {
            if idx == moved_idx {
                continue;
            }
            let n_bbox = footprint_bbox(fp);
            if !search_rect.intersects(&n_bbox) {
                continue;
            }
            let n_center = rect_center(n_bbox);
            nearby.push((dist_sq(candidate_center, n_center), idx));
        }
    } else {
        let idx = snapshot
            .stage(INDEX_STAGE_KEY)
            .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
            .unwrap_or_else(|| Arc::new(ItemIndex::build(board)));
        let copper_count = idx.copper_count();
        let mut fp_indices = BTreeSet::new();
        for layer in SEARCH_LAYERS {
            for item_id in idx.query(layer, &search_rect) {
                let fp_opt = if (item_id as usize) < copper_count {
                    match idx.copper().items[item_id as usize].item {
                        ItemRef::Pad { fp, .. } => Some(fp as usize),
                        _ => None,
                    }
                } else {
                    match idx.extra()[item_id as usize - copper_count].kind {
                        ExtraKind::FpGraphic { fp, .. } => Some(fp as usize),
                        _ => None,
                    }
                };
                if let Some(fp_idx) = fp_opt
                    && fp_idx != moved_idx
                {
                    fp_indices.insert(fp_idx);
                }
            }
        }
        for fp_idx in fp_indices {
            if let Some(fp) = board.footprints.nth(fp_idx) {
                let n_bbox = footprint_bbox(fp);
                if search_rect.intersects(&n_bbox) {
                    let n_center = rect_center(n_bbox);
                    nearby.push((dist_sq(candidate_center, n_center), fp_idx));
                }
            }
        }
    }

    nearby.sort_unstable();
    nearby.truncate(cfg.max_nearby_components);
    nearby
}

fn consider_candidate(best: &mut Option<AxisCandidate>, cand: AxisCandidate, radius_nm: Nm) {
    if cand.abs_offset > radius_nm {
        return;
    }
    if best.as_ref().is_none_or(|b| cand.is_better_than(b)) {
        *best = Some(cand);
    }
}

impl SnapSource for AlignmentGuideSource {
    fn kind(&self) -> SnapKind {
        SnapKind::AlignmentGuide
    }

    fn try_snap(
        &self,
        raw: Point,
        context: &SnapContext,
        snapshot: &Snapshot,
    ) -> Option<SnapResult> {
        let cfg = self.effective_config();
        if !cfg.enabled || (!cfg.edges && !cfg.centers && !cfg.pad_centers) {
            return None;
        }
        let anchor = context.anchor?;
        if let Some(obj_type) = context.object_type
            && obj_type != GridObjectType::Components
        {
            return None;
        }

        let board = &snapshot.board;
        let (moved_idx, moved_fp) = resolve_moved_footprint(board, anchor, context.moved_footprint)?;
        let delta = Point::new(
            raw.x.saturating_sub(anchor.x),
            raw.y.saturating_sub(anchor.y),
        );

        let moved_orig_bbox = footprint_bbox(moved_fp);
        let moved_orig_center = rect_center(moved_orig_bbox);
        let candidate_bbox = translate_rect(moved_orig_bbox, delta);
        let candidate_center = Point::new(
            moved_orig_center.x.saturating_add(delta.x),
            moved_orig_center.y.saturating_add(delta.y),
        );

        let nearby = collect_nearby_footprints(
            board,
            snapshot,
            moved_idx,
            candidate_bbox,
            candidate_center,
            &cfg,
        );
        if nearby.is_empty() {
            return None;
        }

        let mut best_x: Option<AxisCandidate> = None;
        let mut best_y: Option<AxisCandidate> = None;

        for (comp_dist_sq, fp_idx) in nearby {
            let Some(other_fp) = board.footprints.nth(fp_idx) else {
                continue;
            };
            let other_bbox = footprint_bbox(other_fp);
            let other_center = rect_center(other_bbox);

            if cfg.edges {
                for mx in [candidate_bbox.min.x, candidate_bbox.max.x] {
                    for nx in [other_bbox.min.x, other_bbox.max.x] {
                        let offset = nx.saturating_sub(mx);
                        consider_candidate(
                            &mut best_x,
                            AxisCandidate {
                                abs_offset: offset.abs(),
                                offset,
                                kind: AlignFeatureKind::Edge,
                                comp_dist_sq,
                                target_coord: nx,
                                fp_idx,
                                moved_span_min: moved_orig_bbox.min.y,
                                moved_span_max: moved_orig_bbox.max.y,
                                target_span_min: other_bbox.min.y,
                                target_span_max: other_bbox.max.y,
                            },
                            cfg.radius_nm,
                        );
                    }
                }
                for my in [candidate_bbox.min.y, candidate_bbox.max.y] {
                    for ny in [other_bbox.min.y, other_bbox.max.y] {
                        let offset = ny.saturating_sub(my);
                        consider_candidate(
                            &mut best_y,
                            AxisCandidate {
                                abs_offset: offset.abs(),
                                offset,
                                kind: AlignFeatureKind::Edge,
                                comp_dist_sq,
                                target_coord: ny,
                                fp_idx,
                                moved_span_min: moved_orig_bbox.min.x,
                                moved_span_max: moved_orig_bbox.max.x,
                                target_span_min: other_bbox.min.x,
                                target_span_max: other_bbox.max.x,
                            },
                            cfg.radius_nm,
                        );
                    }
                }
            }

            if cfg.centers {
                let offset_x = other_center.x.saturating_sub(candidate_center.x);
                consider_candidate(
                    &mut best_x,
                    AxisCandidate {
                        abs_offset: offset_x.abs(),
                        offset: offset_x,
                        kind: AlignFeatureKind::Center,
                        comp_dist_sq,
                        target_coord: other_center.x,
                        fp_idx,
                        moved_span_min: moved_orig_center.y,
                        moved_span_max: moved_orig_center.y,
                        target_span_min: other_center.y,
                        target_span_max: other_center.y,
                    },
                    cfg.radius_nm,
                );
                let offset_y = other_center.y.saturating_sub(candidate_center.y);
                consider_candidate(
                    &mut best_y,
                    AxisCandidate {
                        abs_offset: offset_y.abs(),
                        offset: offset_y,
                        kind: AlignFeatureKind::Center,
                        comp_dist_sq,
                        target_coord: other_center.y,
                        fp_idx,
                        moved_span_min: moved_orig_center.x,
                        moved_span_max: moved_orig_center.x,
                        target_span_min: other_center.x,
                        target_span_max: other_center.x,
                    },
                    cfg.radius_nm,
                );
            }

            if cfg.pad_centers {
                for mp in &moved_fp.pads {
                    let m_x = mp.pos.x.saturating_add(delta.x);
                    let m_y = mp.pos.y.saturating_add(delta.y);
                    for np in &other_fp.pads {
                        let offset_x = np.pos.x.saturating_sub(m_x);
                        consider_candidate(
                            &mut best_x,
                            AxisCandidate {
                                abs_offset: offset_x.abs(),
                                offset: offset_x,
                                kind: AlignFeatureKind::PadCenter,
                                comp_dist_sq,
                                target_coord: np.pos.x,
                                fp_idx,
                                moved_span_min: mp.pos.y,
                                moved_span_max: mp.pos.y,
                                target_span_min: np.pos.y,
                                target_span_max: np.pos.y,
                            },
                            cfg.radius_nm,
                        );
                        let offset_y = np.pos.y.saturating_sub(m_y);
                        consider_candidate(
                            &mut best_y,
                            AxisCandidate {
                                abs_offset: offset_y.abs(),
                                offset: offset_y,
                                kind: AlignFeatureKind::PadCenter,
                                comp_dist_sq,
                                target_coord: np.pos.y,
                                fp_idx,
                                moved_span_min: mp.pos.x,
                                moved_span_max: mp.pos.x,
                                target_span_min: np.pos.x,
                                target_span_max: np.pos.x,
                            },
                            cfg.radius_nm,
                        );
                    }
                }
            }
        }

        if best_x.is_none() && best_y.is_none() {
            return None;
        }

        let dx = best_x.map_or(0, |c| c.offset);
        let dy = best_y.map_or(0, |c| c.offset);
        let snapped_point = Point::new(raw.x.saturating_add(dx), raw.y.saturating_add(dy));
        let final_delta = Point::new(delta.x.saturating_add(dx), delta.y.saturating_add(dy));

        let mut guides = Vec::new();
        if let Some(cx) = best_x {
            let y_min = cx
                .moved_span_min
                .saturating_add(final_delta.y)
                .min(cx.target_span_min);
            let y_max = cx
                .moved_span_max
                .saturating_add(final_delta.y)
                .max(cx.target_span_max);
            guides.push(SnapGuide {
                a: Point::new(cx.target_coord, y_min),
                b: Point::new(cx.target_coord, y_max),
                label: Some(cx.kind.label().to_string()),
            });
        }
        if let Some(cy) = best_y {
            let x_min = cy
                .moved_span_min
                .saturating_add(final_delta.x)
                .min(cy.target_span_min);
            let x_max = cy
                .moved_span_max
                .saturating_add(final_delta.x)
                .max(cy.target_span_max);
            guides.push(SnapGuide {
                a: Point::new(x_min, cy.target_coord),
                b: Point::new(x_max, cy.target_coord),
                label: Some(cy.kind.label().to_string()),
            });
        }

        Some(SnapResult {
            point: snapped_point,
            kind: SnapKind::AlignmentGuide,
            guides,
        })
    }
}
