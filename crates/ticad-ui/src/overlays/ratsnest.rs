//! Ratsnest canvas overlay provider (ARCH_REND_004, REQ_UI_095, REQ_UI_096, REQ_UI_099,
//! REQ_RTE_162, REQ_RTE_163, REQ_RTE_164, REQ_RTE_165).
//!
//! Reads precomputed connectivity edges from `Snapshot::connectivity()` (never computes
//! connectivity on the UI thread), filters by global, per-net, per-net-class, and local-selection
//! visibility, skips edges owned by in-progress moves (drawn by `RatsnestLiveProvider`), culls to
//! the visible viewport, caps emitted lines per frame, and draws straight or curved lines with
//! optional start/end layer colouring.

use super::OverlayProvider;
use std::collections::{HashMap, HashSet};
use ticad_conn::RatsnestEdge;
use ticad_core::Snapshot;
use ticad_edit::ratsnest_view::{RatsnestLineMode, RatsnestViewSettings};
use ticad_edit::selection::Selection;
use ticad_edit::state::EditorState;
use ticad_edit::tool::{MoveContext, TrackEnd};
use ticad_geom::ItemRef;
use ticad_model::board::TrackGeom;
use ticad_model::{Board, LayerId, NetId, Point, to_mm};
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayToken, StrokePattern};
use ticad_render::scene::SceneLayer;
use ticad_render::{ObjectClass, View};

/// Default per-frame cap on emitted ratsnest lines so large boards stay within the 5 ms budget.
pub const DEFAULT_MAX_RATSNEST_LINES: usize = 2048;

/// Number of polyline segments used to approximate a curved ratsnest arc.
const CURVE_SEGMENTS: usize = 12;

/// Number of segments used when blending two distinct layer colours along a straight edge.
const LAYER_BLEND_SEGMENTS: usize = 8;

/// Sagitta-to-chord ratio for curved ratsnest lines.
const CURVE_SAGITTA_RATIO: f64 = 0.14;

/// Maximum sagitta in millimetres so very long airwires stay tidy.
const MAX_CURVE_SAGITTA_MM: f64 = 6.0;

/// Identity of the items an in-progress move touches, for [`RatsnestWorkerKey`].
#[derive(Clone, PartialEq)]
struct MovingKey {
    footprints: Vec<String>,
    track_ends: Vec<(String, TrackEnd)>,
}

impl MovingKey {
    fn from_context(ctx: &MoveContext) -> Self {
        Self {
            footprints: ctx.footprints.clone(),
            track_ends: ctx
                .track_ends
                .iter()
                .map(|t| (t.track_uuid.clone(), t.end))
                .collect(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct RatsnestWorkerKey {
    rev: u64,
    board_ptr: usize,
    conn_ptr: usize,
    max_lines: usize,
    settings: RatsnestViewSettings,
    selection: Vec<String>,
    /// Which items an in-progress move touches (footprint UUIDs and track ends). The cached
    /// list hides the airwires of exactly these items, so a move of other items at the same
    /// revision must not reuse it. The move offset is left out: the list does not depend on it.
    moving: Option<MovingKey>,
    center_mm: (u64, u64),
    size_mm: (u64, u64),
    px: (u32, u32),
    layers: Vec<SceneLayer>,
    ratsnest_opacity: u32,
}

/// Overlay provider that draws snapshot ratsnest edges.
#[derive(Clone)]
pub struct RatsnestProvider {
    max_lines: usize,
    worker: std::sync::Arc<crate::overlays::OverlayWorker<RatsnestWorkerKey>>,
}

impl std::fmt::Debug for RatsnestProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RatsnestProvider")
            .field("max_lines", &self.max_lines)
            .finish()
    }
}

impl Default for RatsnestProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl RatsnestProvider {
    /// Create a provider with [`DEFAULT_MAX_RATSNEST_LINES`].
    pub fn new() -> Self {
        Self {
            max_lines: DEFAULT_MAX_RATSNEST_LINES,
            worker: std::sync::Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    /// Override the per-frame emitted line cap.
    pub fn with_max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = max_lines;
        self
    }
}

impl OverlayProvider for RatsnestProvider {
    fn set_wake(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.worker.set_wake(wake);
    }

    fn is_pending(&self) -> bool {
        self.worker.is_pending()
    }

    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        if !view.classes.is_visible(ObjectClass::Ratsnest)
            || view.classes.opacity(ObjectClass::Ratsnest) <= 0.0
        {
            return;
        }
        let settings = editor.ratsnest().get();
        if !settings.visible {
            return;
        }
        let Some(conn) = snapshot.resolved_connectivity() else {
            return;
        };
        let Some(bounds) = view_bounds_mm(view) else {
            return;
        };

        let board = &snapshot.board;
        if conn.ratsnest.len() <= 2048 {
            let local_sel = settings
                .local_only
                .then(|| LocalSelection::from_board(board, &editor.selection));
            let moved = editor
                .move_context()
                .map(|ctx| MovedItems::from_context(board, &ctx));
            emit_ratsnest_sync(
                board,
                conn,
                view,
                &settings,
                bounds,
                local_sel.as_ref(),
                moved.as_ref(),
                self.max_lines,
                out,
                true,
            );
            return;
        }

        let move_ctx = editor.move_context();
        let selection_items = if settings.local_only {
            editor.selection.items().to_vec()
        } else {
            Vec::new()
        };
        let key = RatsnestWorkerKey {
            rev: snapshot.rev,
            board_ptr: std::sync::Arc::as_ptr(board) as usize,
            conn_ptr: std::ptr::from_ref(conn) as usize,
            max_lines: self.max_lines,
            settings: settings.clone(),
            selection: selection_items.clone(),
            moving: move_ctx.as_ref().map(MovingKey::from_context),
            center_mm: (view.center_mm.0.to_bits(), view.center_mm.1.to_bits()),
            size_mm: (view.size_mm.0.to_bits(), view.size_mm.1.to_bits()),
            px: view.px,
            layers: view.layers.iter().map(|(l, _)| *l).collect(),
            ratsnest_opacity: view.classes.opacity(ObjectClass::Ratsnest).to_bits(),
        };
        let snap_clone = snapshot.clone();
        let view_clone = view.clone();
        let selection_clone = editor.selection.clone();
        let max_lines = self.max_lines;
        if let Some(cached) = self.worker.get_or_request(key, move || {
            let Some(conn_ref) = snap_clone.resolved_connectivity() else {
                return OverlayList::new();
            };
            let local_sel = settings
                .local_only
                .then(|| LocalSelection::from_board(&snap_clone.board, &selection_clone));
            let moved = move_ctx
                .as_ref()
                .map(|ctx| MovedItems::from_context(&snap_clone.board, ctx));
            let mut list = OverlayList::new();
            emit_ratsnest_sync(
                &snap_clone.board,
                conn_ref,
                &view_clone,
                &settings,
                bounds,
                local_sel.as_ref(),
                moved.as_ref(),
                max_lines,
                &mut list,
                false,
            );
            list
        }) {
            out.primitives.extend(cached.primitives);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_ratsnest_sync(
    board: &Board,
    conn: &ticad_conn::Connectivity,
    view: &View,
    settings: &RatsnestViewSettings,
    bounds: (f64, f64, f64, f64),
    local_sel: Option<&LocalSelection>,
    moved: Option<&MovedItems>,
    max_lines: usize,
    out: &mut OverlayList,
    record_ui_visits: bool,
) {
    let mut net_vis_cache: HashMap<NetId, bool> = HashMap::new();
    let mut emitted = 0usize;

    for edge in &conn.ratsnest {
        if emitted >= max_lines {
            break;
        }
        if record_ui_visits {
            crate::latency::record_ui_item_visit(1);
        }
        if let Some(mv) = moved
            && mv.touches_edge(edge)
        {
            continue;
        }
        if let Some(sel) = local_sel
            && !sel.matches_edge(edge)
        {
            continue;
        }
        if !is_net_visible_cached(board, settings, edge.net, &mut net_vis_cache) {
            continue;
        }
        if emit_ratsnest_edge(board, view, settings, edge, bounds, out) {
            emitted += 1;
        }
    }
}

/// Selected footprint indices and `(fp, pad)` pairs for local-ratsnest filtering (`REQ_RTE_165`).
pub(crate) struct LocalSelection {
    fps: HashSet<u32>,
    pads: HashSet<(u32, u32)>,
}

impl LocalSelection {
    pub(crate) fn from_board(board: &Board, selection: &Selection) -> Self {
        let mut fps = HashSet::new();
        let mut pads = HashSet::new();
        if selection.is_empty() {
            return Self { fps, pads };
        }
        let selected: HashSet<&str> = selection.items().iter().map(String::as_str).collect();
        for (fi, fp) in board.footprints.iter().enumerate() {
            if selected.contains(fp.uuid.as_str()) {
                fps.insert(fi as u32);
            }
            for (pi, pad) in fp.pads.iter().enumerate() {
                if selected.contains(pad.uuid.as_str()) {
                    pads.insert((fi as u32, pi as u32));
                }
            }
        }
        Self { fps, pads }
    }

    pub(crate) fn matches_edge(&self, edge: &RatsnestEdge) -> bool {
        self.matches_item(edge.a_item) || self.matches_item(edge.b_item)
    }

    fn matches_item(&self, item: ItemRef) -> bool {
        match item {
            ItemRef::Pad { fp, pad } => self.fps.contains(&fp) || self.pads.contains(&(fp, pad)),
            ItemRef::Footprint(fp) | ItemRef::FpGraphic { fp, .. } | ItemRef::FpBarcode { fp, .. } => {
                self.fps.contains(&fp)
            }
            _ => false,
        }
    }
}

/// Resolved indices of footprints and track endpoints currently being moved.
pub(crate) struct MovedItems {
    pub(crate) fp_indices: Vec<u32>,
    fp_set: HashSet<u32>,
    track_ends: Vec<(u32, Point)>,
}

impl MovedItems {
    pub(crate) fn from_context(board: &Board, ctx: &MoveContext) -> Self {
        let mut fp_indices = Vec::new();
        let mut fp_set = HashSet::new();
        if !ctx.footprints.is_empty() {
            let wanted: HashSet<&str> = ctx.footprints.iter().map(String::as_str).collect();
            for (fi, fp) in board.footprints.iter().enumerate() {
                if wanted.contains(fp.uuid.as_str()) {
                    let idx = fi as u32;
                    fp_indices.push(idx);
                    fp_set.insert(idx);
                }
            }
        }

        let mut track_ends = Vec::new();
        for mte in &ctx.track_ends {
            if let Some((ti, trk)) = board
                .tracks
                .iter()
                .enumerate()
                .find(|(_, t)| t.uuid == mte.track_uuid)
            {
                let old_pos = match (&trk.geom, mte.end) {
                    (TrackGeom::Segment { a, .. }, TrackEnd::Start) => *a,
                    (TrackGeom::Segment { b, .. }, TrackEnd::End) => *b,
                    (TrackGeom::Arc { start, .. }, TrackEnd::Start) => *start,
                    (TrackGeom::Arc { end, .. }, TrackEnd::End) => *end,
                };
                track_ends.push((ti as u32, old_pos));
            }
        }

        Self {
            fp_indices,
            fp_set,
            track_ends,
        }
    }

    pub(crate) fn touches_edge(&self, edge: &RatsnestEdge) -> bool {
        self.touches_endpoint(edge.a_item, edge.a) || self.touches_endpoint(edge.b_item, edge.b)
    }

    fn touches_endpoint(&self, item: ItemRef, pos: Point) -> bool {
        match item {
            ItemRef::Pad { fp, .. } | ItemRef::Footprint(fp) => self.fp_set.contains(&fp),
            ItemRef::Track(ti) => self
                .track_ends
                .iter()
                .any(|&(t, old_pos)| t == ti && old_pos == pos),
            _ => false,
        }
    }
}

pub(crate) fn is_net_visible_cached(
    board: &Board,
    settings: &RatsnestViewSettings,
    net: NetId,
    cache: &mut HashMap<NetId, bool>,
) -> bool {
    *cache.entry(net).or_insert_with(|| {
        let netclasses = board.rules.netclasses();
        let net_name = board.net_name(net);
        let class_indices = ticad_model::netclass::classes_of_net(board, net);
        settings.is_net_visible(
            net_name,
            class_indices
                .iter()
                .filter_map(|&i| netclasses.get(i).map(|c| c.name.as_str())),
        )
    })
}

pub(crate) fn view_bounds_mm(view: &View) -> Option<(f64, f64, f64, f64)> {
    let half_w = view.size_mm.0.abs() * 0.5;
    let half_h = view.size_mm.1.abs() * 0.5;
    if !half_w.is_finite()
        || !half_h.is_finite()
        || !view.center_mm.0.is_finite()
        || !view.center_mm.1.is_finite()
        || half_w <= 0.0
        || half_h <= 0.0
    {
        return None;
    }
    Some((
        view.center_mm.0 - half_w,
        view.center_mm.1 - half_h,
        view.center_mm.0 + half_w,
        view.center_mm.1 + half_h,
    ))
}

pub(crate) fn emit_ratsnest_edge(
    board: &Board,
    view: &View,
    settings: &RatsnestViewSettings,
    edge: &RatsnestEdge,
    bounds: (f64, f64, f64, f64),
    out: &mut OverlayList,
) -> bool {
    let a_mm = (to_mm(edge.a.x), to_mm(edge.a.y));
    let b_mm = (to_mm(edge.b.x), to_mm(edge.b.y));
    let pad = match settings.line_mode {
        RatsnestLineMode::Straight => 0.0,
        RatsnestLineMode::Curved => curve_sagitta(a_mm, b_mm),
    };
    if !segment_intersects_bounds(a_mm, b_mm, pad, bounds) {
        return false;
    }

    let thickness_px = settings.thickness_px;
    let layer_colors = if settings.colour_by_layers {
        edge_layer_colors(board, view, edge)
    } else {
        None
    };

    match (settings.line_mode, layer_colors) {
        (RatsnestLineMode::Straight, None) => {
            out.line(
                a_mm,
                b_mm,
                OverlayToken::Ratsnest.into(),
                thickness_px,
                StrokePattern::Solid,
            );
        }
        (RatsnestLineMode::Straight, Some((ca, cb))) if ca == cb => {
            out.line(
                a_mm,
                b_mm,
                OverlayColor::Rgba(ca),
                thickness_px,
                StrokePattern::Solid,
            );
        }
        (RatsnestLineMode::Straight, Some((ca, cb))) => {
            for i in 0..LAYER_BLEND_SEGMENTS {
                let t0 = i as f64 / LAYER_BLEND_SEGMENTS as f64;
                let t1 = (i + 1) as f64 / LAYER_BLEND_SEGMENTS as f64;
                let tm = 0.5 * (t0 + t1);
                let p0 = lerp_point(a_mm, b_mm, t0);
                let p1 = lerp_point(a_mm, b_mm, t1);
                out.line(
                    p0,
                    p1,
                    OverlayColor::Rgba(lerp_rgba(ca, cb, tm)),
                    thickness_px,
                    StrokePattern::Solid,
                );
            }
        }
        (RatsnestLineMode::Curved, None) => {
            let pts = curved_points(a_mm, b_mm);
            if pts.len() == 2 {
                out.line(
                    pts[0],
                    pts[1],
                    OverlayToken::Ratsnest.into(),
                    thickness_px,
                    StrokePattern::Solid,
                );
            } else {
                out.polyline(
                    pts,
                    false,
                    OverlayToken::Ratsnest.into(),
                    thickness_px,
                    StrokePattern::Solid,
                );
            }
        }
        (RatsnestLineMode::Curved, Some((ca, cb))) if ca == cb => {
            let pts = curved_points(a_mm, b_mm);
            let color = OverlayColor::Rgba(ca);
            if pts.len() == 2 {
                out.line(pts[0], pts[1], color, thickness_px, StrokePattern::Solid);
            } else {
                out.polyline(pts, false, color, thickness_px, StrokePattern::Solid);
            }
        }
        (RatsnestLineMode::Curved, Some((ca, cb))) => {
            let pts = curved_points(a_mm, b_mm);
            let segs = pts.len().saturating_sub(1).max(1);
            for (i, win) in pts.windows(2).enumerate() {
                let tm = (i as f64 + 0.5) / segs as f64;
                out.line(
                    win[0],
                    win[1],
                    OverlayColor::Rgba(lerp_rgba(ca, cb, tm)),
                    thickness_px,
                    StrokePattern::Solid,
                );
            }
        }
    }
    true
}

fn edge_layer_colors(
    board: &Board,
    view: &View,
    edge: &RatsnestEdge,
) -> Option<([u8; 4], [u8; 4])> {
    let la = item_layer(board, edge.a_item)?;
    let lb = item_layer(board, edge.b_item)?;
    let ca = lookup_layer_rgba(view, la)?;
    let cb = lookup_layer_rgba(view, lb)?;
    Some((ca, cb))
}

fn item_layer(board: &Board, item: ItemRef) -> Option<LayerId> {
    let copper = board.copper_layers();
    match item {
        ItemRef::Track(i) => board.tracks.nth(i as usize).map(|t| t.layer),
        ItemRef::Via(i) => board.vias.nth(i as usize).map(|v| v.layers.0),
        ItemRef::Pad { fp, pad } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .and_then(|p| {
                let c = p.layers.intersect(copper);
                c.iter().next().or_else(|| p.layers.iter().next())
            }),
        ItemRef::ZoneFill { zone, .. } => board
            .zones
            .nth(zone as usize)
            .and_then(|z| z.layers.intersect(copper).iter().next()),
        ItemRef::Graphic(i) => board.graphics.nth(i as usize).map(|g| g.layer),
        ItemRef::FpGraphic { fp, idx } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.graphics.get(idx as usize))
            .map(|g| g.layer),
        ItemRef::Text(i) => board.texts.nth(i as usize).map(|t| t.layer),
        ItemRef::Barcode(i) => board.barcodes.nth(i as usize).map(|b| b.layer),
        ItemRef::FpBarcode { fp, idx } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.barcodes.get(idx as usize))
            .map(|b| b.layer),
        ItemRef::Footprint(fp) => board.footprints.nth(fp as usize).map(|f| f.layer),
    }
}

fn lookup_layer_rgba(view: &View, layer: LayerId) -> Option<[u8; 4]> {
    view.layers.iter().find_map(|(sl, rgba)| match sl {
        SceneLayer::Board(id) if *id == layer => Some([
            (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8,
        ]),
        _ => None,
    })
}

fn lerp_point(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn lerp_rgba(a: [u8; 4], b: [u8; 4], t: f64) -> [u8; 4] {
    let u = 1.0 - t;
    [
        (a[0] as f64 * u + b[0] as f64 * t).round() as u8,
        (a[1] as f64 * u + b[1] as f64 * t).round() as u8,
        (a[2] as f64 * u + b[2] as f64 * t).round() as u8,
        (a[3] as f64 * u + b[3] as f64 * t).round() as u8,
    ]
}

fn segment_intersects_bounds(
    a: (f64, f64),
    b: (f64, f64),
    pad: f64,
    bounds: (f64, f64, f64, f64),
) -> bool {
    let min_x = a.0.min(b.0) - pad;
    let max_x = a.0.max(b.0) + pad;
    let min_y = a.1.min(b.1) - pad;
    let max_y = a.1.max(b.1) + pad;
    max_x >= bounds.0 && min_x <= bounds.2 && max_y >= bounds.1 && min_y <= bounds.3
}

fn curve_sagitta(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    (len * CURVE_SAGITTA_RATIO).min(MAX_CURVE_SAGITTA_MM)
}

fn curved_points(a: (f64, f64), b: (f64, f64)) -> Vec<(f64, f64)> {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return vec![a, b];
    }
    let sagitta = (len * CURVE_SAGITTA_RATIO).min(MAX_CURVE_SAGITTA_MM);
    // Deterministic perpendicular normal; quadratic Bezier peak is at 0.5 * control offset.
    let nx = -dy / len;
    let ny = dx / len;
    let cx = 0.5 * (a.0 + b.0) + nx * (sagitta * 2.0);
    let cy = 0.5 * (a.1 + b.1) + ny * (sagitta * 2.0);

    let mut pts = Vec::with_capacity(CURVE_SEGMENTS + 1);
    for i in 0..=CURVE_SEGMENTS {
        let t = i as f64 / CURVE_SEGMENTS as f64;
        let u = 1.0 - t;
        let x = u * u * a.0 + 2.0 * u * t * cx + t * t * b.0;
        let y = u * u * a.1 + 2.0 * u * t * cy + t * t * b.1;
        pts.push((x, y));
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_edit::tool::MovedTrackEnd;

    // Infrastructure test, no requirement (T3.195 review: the ratsnest worker cache is keyed by
    // which items move, so a move of other items at the same revision rebuilds the list).
    #[test]
    fn moving_key_tracks_moved_items_not_offset() {
        let ctx = |fps: &[&str], track: &str, end: TrackEnd, dx: i64| MoveContext {
            footprints: fps.iter().map(|s| (*s).to_owned()).collect(),
            offset: Point::new(dx, 0),
            track_ends: vec![MovedTrackEnd {
                track_uuid: track.to_owned(),
                end,
                new_pos: Point::new(dx, 0),
            }],
        };
        let a = MovingKey::from_context(&ctx(&["fp-a"], "t-1", TrackEnd::Start, 0));
        let a_moved_further = MovingKey::from_context(&ctx(&["fp-a"], "t-1", TrackEnd::Start, 5));
        let b = MovingKey::from_context(&ctx(&["fp-b"], "t-1", TrackEnd::Start, 0));
        let other_end = MovingKey::from_context(&ctx(&["fp-a"], "t-1", TrackEnd::End, 0));
        let other_track = MovingKey::from_context(&ctx(&["fp-a"], "t-2", TrackEnd::Start, 0));
        assert!(a == a_moved_further, "the offset alone must not invalidate the cached list");
        assert!(a != b, "a move of another footprint must not reuse the cached list");
        assert!(a != other_end, "a drag of the other track end must not reuse the cached list");
        assert!(a != other_track, "a drag of another track must not reuse the cached list");
    }
}
