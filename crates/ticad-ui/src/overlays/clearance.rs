//! Clearance outline canvas overlay provider (ARCH_REND_004, REQ_UI_015, REQ_RTE_042).
//!
//! Draws clearance outlines around pads, tracks, and vias according to [`ClearanceOutlineMode`]
//! (`never`, `while_routing`, `while_routing_and_editing`, or `always`). While routing, draws
//! the clearance envelope of the track being routed and of bounded nearby obstacles around the
//! route head using resolved clearances from [`ticad_rules::Resolver`]. Uses dashed/dotted
//! stroke patterns so clearance outlines are distinct from solid copper outlines (UIG-045).

use super::OverlayProvider;
use std::collections::HashSet;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_edit::tool::OverlayPrimitive as ToolPrimitive;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{Board, Track, TrackGeom, Via};
use ticad_model::geom::{pad_bbox, track_bbox};
use ticad_model::units::Point;
use ticad_model::{Footprint, LayerId, LayerSet, NetId, Nm, Pad, PadShape, Rect, to_mm};
use ticad_render::View;
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayToken, StrokePattern};
use ticad_render::scene::SceneLayer;
use ticad_rules::Resolver;
use ticad_rules::resolver::copper_subject;
use ticad_rules::scope::Subject;

/// Default per-frame cap on board-wide clearance outlines.
pub const DEFAULT_MAX_CLEARANCE_ITEMS: usize = 512;

/// Default per-frame cap on nearby obstacle clearance outlines while routing.
pub const DEFAULT_MAX_OBSTACLES: usize = 128;

/// Default query radius around the route head in millimetres.
pub const DEFAULT_HEAD_RADIUS_MM: f64 = 10.0;

/// Stroke pattern for general pad/track/via clearance outlines (distinct from solid copper, UIG-045).
pub const CLEARANCE_OUTLINE_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 3.0,
    gap_px: 3.0,
};

/// Stroke pattern for the active routed track clearance envelope (UIG-045).
pub const ROUTE_ENVELOPE_PATTERN: StrokePattern = StrokePattern::Dotted { step_px: 4.0 };

const OUTLINE_STROKE_WIDTH_PX: f32 = 1.2;
const ARC_STEPS: usize = 8;
const CORNER_STEPS: usize = 4;

/// When clearance outlines are drawn on the canvas (REQ_UI_015).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClearanceOutlineMode {
    Never,
    #[default]
    WhileRouting,
    WhileRoutingAndEditing,
    Always,
}

impl ClearanceOutlineMode {
    /// Parse a clearance outline mode identifier.
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "never" => Ok(Self::Never),
            "while_routing" | "routing" => Ok(Self::WhileRouting),
            "while_routing_and_editing" | "routing_and_editing" | "editing" => {
                Ok(Self::WhileRoutingAndEditing)
            }
            "always" => Ok(Self::Always),
            other => Err(format!(
                "unknown clearance outline mode '{other}' (expected never, while_routing, while_routing_and_editing, or always)"
            )),
        }
    }

    /// Canonical lowercase identifier for this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::WhileRouting => "while_routing",
            Self::WhileRoutingAndEditing => "while_routing_and_editing",
            Self::Always => "always",
        }
    }
}

/// Configuration for [`ClearanceProvider`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClearanceSettings {
    pub mode: ClearanceOutlineMode,
    pub max_items: usize,
    pub max_obstacles: usize,
    pub head_radius_mm: f64,
}

impl Default for ClearanceSettings {
    fn default() -> Self {
        Self {
            mode: ClearanceOutlineMode::default(),
            max_items: DEFAULT_MAX_CLEARANCE_ITEMS,
            max_obstacles: DEFAULT_MAX_OBSTACLES,
            head_radius_mm: DEFAULT_HEAD_RADIUS_MM,
        }
    }
}

/// Thread-safe handle to [`ClearanceSettings`], shared between UI controls and [`ClearanceProvider`].
#[derive(Clone, Debug, Default)]
pub struct ClearanceSettingsHandle {
    inner: Arc<Mutex<ClearanceSettings>>,
}

impl ClearanceSettingsHandle {
    /// Create a handle with default settings (`WhileRouting`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a handle with an initial mode.
    pub fn with_mode(mode: ClearanceOutlineMode) -> Self {
        Self {
            inner: Arc::new(Mutex::new(ClearanceSettings {
                mode,
                ..ClearanceSettings::default()
            })),
        }
    }

    /// Read a snapshot of the current settings.
    pub fn get(&self) -> ClearanceSettings {
        *self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Replace all settings.
    pub fn set(&self, settings: ClearanceSettings) {
        *self.inner.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }

    /// Read the active display mode.
    pub fn mode(&self) -> ClearanceOutlineMode {
        self.get().mode
    }

    /// Set the active display mode.
    pub fn set_mode(&self, mode: ClearanceOutlineMode) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).mode = mode;
    }
}

/// Overlay provider emitting clearance outlines around pads, tracks, vias, and active routes.
#[derive(Clone, Debug, Default)]
pub struct ClearanceProvider {
    settings: ClearanceSettingsHandle,
}

impl ClearanceProvider {
    /// Create a provider with default [`ClearanceSettingsHandle`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a provider sharing `settings`.
    pub fn with_handle(settings: ClearanceSettingsHandle) -> Self {
        Self { settings }
    }

    /// Access the shared settings handle.
    pub fn settings(&self) -> &ClearanceSettingsHandle {
        &self.settings
    }
}

impl OverlayProvider for ClearanceProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        let settings = self.settings.get();
        if settings.mode == ClearanceOutlineMode::Never {
            return;
        }

        let routing = is_routing(editor);
        let editing = is_editing(editor, routing);

        let draw_route = routing;
        let draw_board = match settings.mode {
            ClearanceOutlineMode::Never => false,
            ClearanceOutlineMode::WhileRouting => false,
            ClearanceOutlineMode::WhileRoutingAndEditing => editing,
            ClearanceOutlineMode::Always => true,
        };

        if !draw_route && !draw_board {
            return;
        }

        let Some(bounds_mm) = view_bounds_mm(view) else {
            return;
        };

        let board = &snapshot.board;
        let resolver = Resolver::new(board);
        let outline_color: OverlayColor = OverlayToken::Info.into();
        let envelope_color: OverlayColor = OverlayToken::Hover.into();

        let mut emitted_items: HashSet<ItemKey> = HashSet::new();

        if draw_route {
            emit_routing_envelopes(
                board,
                snapshot.index().map(Arc::as_ref),
                editor,
                view,
                &resolver,
                &settings,
                envelope_color,
                outline_color,
                &mut emitted_items,
                out,
            );
        }

        if draw_board {
            emit_board_outlines(
                board,
                snapshot.index().map(Arc::as_ref),
                view,
                bounds_mm,
                &resolver,
                settings.max_items,
                outline_color,
                &mut emitted_items,
                out,
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ItemKey {
    Track(u32),
    Via(u32),
    Pad(u32, u32),
}

fn is_routing(editor: &EditorState) -> bool {
    editor.route_status().is_some()
        || editor
            .active_tool_id()
            .is_some_and(|id| id == "route" || id.starts_with("route."))
}

fn is_editing(editor: &EditorState, routing: bool) -> bool {
    routing
        || editor.operation_in_progress()
        || editor.tools.depth() > 1
        || editor
            .active_tool_id()
            .is_some_and(|id| !matches!(id, "select" | "target" | "view.fit" | "measure"))
}

#[allow(clippy::too_many_arguments)]
fn emit_routing_envelopes(
    board: &Board,
    index: Option<&CopperIndex>,
    editor: &EditorState,
    view: &View,
    resolver: &Resolver,
    settings: &ClearanceSettings,
    envelope_color: OverlayColor,
    obstacle_color: OverlayColor,
    emitted: &mut HashSet<ItemKey>,
    out: &mut OverlayList,
) {
    let status = editor.route_status();
    let route_net = status
        .and_then(|s| board.net(&s.net))
        .unwrap_or(NetId::NONE);
    let route_layer = status.and_then(|s| LayerId::from_name(&s.layer));
    let route_subject = Subject {
        item: ItemRef::Track(u32::MAX),
        net: route_net,
        prims: &[],
    };
    let route_clr = resolver.clearance_bound(board, route_subject);
    let default_width = status.map_or(board.rules.track_width, |s| s.width_nm);

    let mut drew_segment = false;
    let preview = editor.preview();
    for prim in preview.primitives {
        match prim {
            ToolPrimitive::Line { a, b, width_nm, .. } => {
                let w = if width_nm > 0 { width_nm } else { default_width };
                let offset_mm = to_mm(w / 2 + route_clr);
                emit_capsule(
                    out,
                    (to_mm(a.x), to_mm(a.y)),
                    (to_mm(b.x), to_mm(b.y)),
                    offset_mm,
                    envelope_color,
                    ROUTE_ENVELOPE_PATTERN,
                );
                drew_segment = true;
            }
            ToolPrimitive::Polyline {
                points, width_nm, ..
            } => {
                let w = if width_nm > 0 { width_nm } else { default_width };
                let offset_mm = to_mm(w / 2 + route_clr);
                for pair in points.windows(2) {
                    emit_capsule(
                        out,
                        (to_mm(pair[0].x), to_mm(pair[0].y)),
                        (to_mm(pair[1].x), to_mm(pair[1].y)),
                        offset_mm,
                        envelope_color,
                        ROUTE_ENVELOPE_PATTERN,
                    );
                    drew_segment = true;
                }
            }
            _ => {}
        }
    }

    let Some(head) = status.map(|s| s.head) else {
        return;
    };

    if !drew_segment {
        let radius_mm = to_mm(default_width / 2 + route_clr);
        if radius_mm > 0.0 {
            out.circle(
                (to_mm(head.x), to_mm(head.y)),
                radius_mm,
                Some(envelope_color),
                None,
                OUTLINE_STROKE_WIDTH_PX,
                ROUTE_ENVELOPE_PATTERN,
            );
        }
    }

    let radius_nm = (settings.head_radius_mm.max(0.1) * 1_000_000.0).round() as Nm;
    let query_rect = Rect::from_points(
        Point::new(head.x - radius_nm, head.y - radius_nm),
        Point::new(head.x + radius_nm, head.y + radius_nm),
    );

    let mut count = 0usize;
    if let Some(idx) = index {
        let layers = target_copper_layers(board, view, route_layer);
        for layer in layers {
            for item_id in idx.query_items(layer, &query_rect) {
                if count >= settings.max_obstacles {
                    return;
                }
                let it = &idx.items[item_id as usize];
                if !route_net.is_none() && it.has_net(route_net) {
                    continue;
                }
                let Some(key) = item_key(it.item) else {
                    continue;
                };
                if !emitted.insert(key) {
                    continue;
                }
                let clr = resolver.clearance(board, route_subject, copper_subject(it), Some(layer));
                if emit_item_ref_outline(board, it.item, clr, obstacle_color, out) {
                    count += 1;
                }
            }
        }
    } else {
        emit_fallback_region(
            board,
            view,
            &query_rect,
            resolver,
            Some((route_subject, route_layer)),
            settings.max_obstacles,
            obstacle_color,
            emitted,
            out,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_board_outlines(
    board: &Board,
    index: Option<&CopperIndex>,
    view: &View,
    bounds_mm: (f64, f64, f64, f64),
    resolver: &Resolver,
    max_items: usize,
    color: OverlayColor,
    emitted: &mut HashSet<ItemKey>,
    out: &mut OverlayList,
) {
    let view_rect = mm_bounds_to_rect(bounds_mm);
    if let Some(idx) = index {
        let mut count = 0usize;
        for layer in target_copper_layers(board, view, None) {
            for item_id in idx.query_items(layer, &view_rect) {
                if count >= max_items {
                    return;
                }
                let it = &idx.items[item_id as usize];
                let Some(key) = item_key(it.item) else {
                    continue;
                };
                if !emitted.insert(key) {
                    continue;
                }
                let clr = resolver.clearance_bound(board, copper_subject(it));
                if emit_item_ref_outline(board, it.item, clr, color, out) {
                    count += 1;
                }
            }
        }
    } else {
        emit_fallback_region(
            board,
            view,
            &view_rect,
            resolver,
            None,
            max_items,
            color,
            emitted,
            out,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_fallback_region(
    board: &Board,
    view: &View,
    region: &Rect,
    resolver: &Resolver,
    route_ctx: Option<(Subject<'_>, Option<LayerId>)>,
    max_items: usize,
    color: OverlayColor,
    emitted: &mut HashSet<ItemKey>,
    out: &mut OverlayList,
) {
    let mut count = 0usize;
    let copper = board.copper_stack();

    for (ti, trk) in board.tracks.iter().enumerate() {
        if count >= max_items {
            return;
        }
        if !layer_visible(view, trk.layer) || !track_bbox(trk).intersects(region) {
            continue;
        }
        let item_ref = ItemRef::Track(ti as u32);
        let key = ItemKey::Track(ti as u32);
        if !emitted.insert(key) {
            continue;
        }
        let sub = Subject {
            item: item_ref,
            net: trk.net,
            prims: &[],
        };
        if let Some((route_sub, _)) = route_ctx
            && !route_sub.net.is_none()
            && route_sub.net == trk.net
        {
            continue;
        }
        let clr = match route_ctx {
            Some((route_sub, layer)) => resolver.clearance(board, route_sub, sub, layer),
            None => resolver.clearance_bound(board, sub),
        };
        emit_track_outline(trk, clr, color, out);
        count += 1;
    }

    for (vi, via) in board.vias.iter().enumerate() {
        if count >= max_items {
            return;
        }
        if !via_visible(view, &copper, via.layers) {
            continue;
        }
        let r = via.size / 2;
        let bbox = Rect::from_points(
            Point::new(via.pos.x - r, via.pos.y - r),
            Point::new(via.pos.x + r, via.pos.y + r),
        );
        if !bbox.intersects(region) {
            continue;
        }
        let item_ref = ItemRef::Via(vi as u32);
        let key = ItemKey::Via(vi as u32);
        if !emitted.insert(key) {
            continue;
        }
        let sub = Subject {
            item: item_ref,
            net: via.net,
            prims: &[],
        };
        if let Some((route_sub, _)) = route_ctx
            && !route_sub.net.is_none()
            && route_sub.net == via.net
        {
            continue;
        }
        let clr = match route_ctx {
            Some((route_sub, layer)) => resolver.clearance(board, route_sub, sub, layer),
            None => resolver.clearance_bound(board, sub),
        };
        emit_via_outline(via, clr, color, out);
        count += 1;
    }

    for (fi, fp) in board.footprints.iter().enumerate() {
        for (pi, pad) in fp.pads.iter().enumerate() {
            if count >= max_items {
                return;
            }
            if !any_layer_visible(view, pad.layers) || !pad_bbox(pad).intersects(region) {
                continue;
            }
            let item_ref = ItemRef::Pad {
                fp: fi as u32,
                pad: pi as u32,
            };
            let key = ItemKey::Pad(fi as u32, pi as u32);
            if !emitted.insert(key) {
                continue;
            }
            let sub = Subject {
                item: item_ref,
                net: pad.net,
                prims: &[],
            };
            if let Some((route_sub, _)) = route_ctx
                && !route_sub.net.is_none()
                && route_sub.net == pad.net
            {
                continue;
            }
            let clr = match route_ctx {
                Some((route_sub, layer)) => resolver.clearance(board, route_sub, sub, layer),
                None => resolver.clearance_bound(board, sub),
            };
            emit_pad_outline(fp, pad, clr, color, out);
            count += 1;
        }
    }
}

fn item_key(item: ItemRef) -> Option<ItemKey> {
    match item {
        ItemRef::Track(i) => Some(ItemKey::Track(i)),
        ItemRef::Via(i) => Some(ItemKey::Via(i)),
        ItemRef::Pad { fp, pad } => Some(ItemKey::Pad(fp, pad)),
        _ => None,
    }
}

fn emit_item_ref_outline(
    board: &Board,
    item: ItemRef,
    clearance_nm: Nm,
    color: OverlayColor,
    out: &mut OverlayList,
) -> bool {
    match item {
        ItemRef::Track(i) => {
            if let Some(trk) = board.tracks.nth(i as usize) {
                emit_track_outline(trk, clearance_nm, color, out);
                true
            } else {
                false
            }
        }
        ItemRef::Via(i) => {
            if let Some(via) = board.vias.nth(i as usize) {
                emit_via_outline(via, clearance_nm, color, out);
                true
            } else {
                false
            }
        }
        ItemRef::Pad { fp, pad } => {
            if let Some(footprint) = board.footprints.nth(fp as usize)
                && let Some(p) = footprint.pads.get(pad as usize)
            {
                emit_pad_outline(footprint, p, clearance_nm, color, out);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

fn emit_via_outline(via: &Via, clearance_nm: Nm, color: OverlayColor, out: &mut OverlayList) {
    let radius_mm = to_mm(via.size / 2 + clearance_nm);
    if radius_mm <= 0.0 {
        return;
    }
    out.circle(
        (to_mm(via.pos.x), to_mm(via.pos.y)),
        radius_mm,
        Some(color),
        None,
        OUTLINE_STROKE_WIDTH_PX,
        CLEARANCE_OUTLINE_PATTERN,
    );
}

fn emit_track_outline(trk: &Track, clearance_nm: Nm, color: OverlayColor, out: &mut OverlayList) {
    let offset_mm = to_mm(trk.width / 2 + clearance_nm);
    if offset_mm <= 0.0 {
        return;
    }
    match trk.geom {
        TrackGeom::Segment { a, b } => {
            emit_capsule(
                out,
                (to_mm(a.x), to_mm(a.y)),
                (to_mm(b.x), to_mm(b.y)),
                offset_mm,
                color,
                CLEARANCE_OUTLINE_PATTERN,
            );
        }
        TrackGeom::Arc { start, mid, end } => {
            let pts = [
                (to_mm(start.x), to_mm(start.y)),
                (to_mm(mid.x), to_mm(mid.y)),
                (to_mm(end.x), to_mm(end.y)),
            ];
            for pair in pts.windows(2) {
                emit_capsule(
                    out,
                    pair[0],
                    pair[1],
                    offset_mm,
                    color,
                    CLEARANCE_OUTLINE_PATTERN,
                );
            }
        }
    }
}

fn emit_pad_outline(
    _fp: &Footprint,
    pad: &Pad,
    clearance_nm: Nm,
    color: OverlayColor,
    out: &mut OverlayList,
) {
    let cx = to_mm(pad.pos.x);
    let cy = to_mm(pad.pos.y);
    let clr_mm = to_mm(clearance_nm);
    let hw = to_mm(pad.size.0) * 0.5;
    let hh = to_mm(pad.size.1) * 0.5;
    let angle_rad = pad.angle.to_radians();

    match pad.shape {
        PadShape::Circle => {
            let r = hw.max(hh) + clr_mm;
            if r > 0.0 {
                out.circle(
                    (cx, cy),
                    r,
                    Some(color),
                    None,
                    OUTLINE_STROKE_WIDTH_PX,
                    CLEARANCE_OUTLINE_PATTERN,
                );
            }
        }
        PadShape::Oval => {
            let (major, minor, along_x) = if hw >= hh {
                (hw, hh, true)
            } else {
                (hh, hw, false)
            };
            let span = (major - minor).max(0.0);
            if span <= 1e-6 {
                out.circle(
                    (cx, cy),
                    minor + clr_mm,
                    Some(color),
                    None,
                    OUTLINE_STROKE_WIDTH_PX,
                    CLEARANCE_OUTLINE_PATTERN,
                );
            } else {
                let (dx, dy) = if along_x {
                    (span * angle_rad.cos(), span * angle_rad.sin())
                } else {
                    (-span * angle_rad.sin(), span * angle_rad.cos())
                };
                emit_capsule(
                    out,
                    (cx - dx, cy - dy),
                    (cx + dx, cy + dy),
                    minor + clr_mm,
                    color,
                    CLEARANCE_OUTLINE_PATTERN,
                );
            }
        }
        PadShape::RoundRect { rratio } => {
            let base_r = hw.min(hh) * 2.0 * rratio.clamp(0.0, 0.5);
            emit_rounded_rect_outline(
                out,
                (cx, cy),
                hw + clr_mm,
                hh + clr_mm,
                base_r + clr_mm,
                angle_rad,
                color,
                CLEARANCE_OUTLINE_PATTERN,
            );
        }
        PadShape::RoundRectAbs { radius } => {
            let base_r = to_mm(radius).min(hw).min(hh);
            emit_rounded_rect_outline(
                out,
                (cx, cy),
                hw + clr_mm,
                hh + clr_mm,
                base_r + clr_mm,
                angle_rad,
                color,
                CLEARANCE_OUTLINE_PATTERN,
            );
        }
        _ => {
            emit_rounded_rect_outline(
                out,
                (cx, cy),
                hw + clr_mm,
                hh + clr_mm,
                clr_mm,
                angle_rad,
                color,
                CLEARANCE_OUTLINE_PATTERN,
            );
        }
    }
}

fn emit_capsule(
    out: &mut OverlayList,
    a: (f64, f64),
    b: (f64, f64),
    radius_mm: f64,
    color: OverlayColor,
    pattern: StrokePattern,
) {
    if !radius_mm.is_finite() || radius_mm <= 0.0 {
        return;
    }
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1e-6 {
        out.circle(a, radius_mm, Some(color), None, OUTLINE_STROKE_WIDTH_PX, pattern);
        return;
    }
    let base_angle = dy.atan2(dx);
    let mut pts = Vec::with_capacity((ARC_STEPS + 1) * 2);
    // Semicircle around `b` from -PI/2 to +PI/2 relative to `a -> b`.
    for i in 0..=ARC_STEPS {
        let theta = base_angle - PI * 0.5 + PI * (i as f64 / ARC_STEPS as f64);
        pts.push((b.0 + radius_mm * theta.cos(), b.1 + radius_mm * theta.sin()));
    }
    // Semicircle around `a` from +PI/2 to +3*PI/2 relative to `a -> b`.
    for i in 0..=ARC_STEPS {
        let theta = base_angle + PI * 0.5 + PI * (i as f64 / ARC_STEPS as f64);
        pts.push((a.0 + radius_mm * theta.cos(), a.1 + radius_mm * theta.sin()));
    }
    out.polyline(pts, true, color, OUTLINE_STROKE_WIDTH_PX, pattern);
}

#[allow(clippy::too_many_arguments)]
fn emit_rounded_rect_outline(
    out: &mut OverlayList,
    center: (f64, f64),
    half_w: f64,
    half_h: f64,
    corner_r: f64,
    angle_rad: f64,
    color: OverlayColor,
    pattern: StrokePattern,
) {
    if half_w <= 0.0 || half_h <= 0.0 {
        return;
    }
    let r = corner_r.max(0.0).min(half_w).min(half_h);
    let (cos_a, sin_a) = (angle_rad.cos(), angle_rad.sin());
    let rot = |lx: f64, ly: f64| -> (f64, f64) {
        (
            center.0 + lx * cos_a - ly * sin_a,
            center.1 + lx * sin_a + ly * cos_a,
        )
    };
    if r <= 1e-6 {
        let pts = vec![
            rot(-half_w, -half_h),
            rot(half_w, -half_h),
            rot(half_w, half_h),
            rot(-half_w, half_h),
        ];
        out.polyline(pts, true, color, OUTLINE_STROKE_WIDTH_PX, pattern);
        return;
    }
    let ix = half_w - r;
    let iy = half_h - r;
    let corners = [
        (ix, iy, 0.0),
        (-ix, iy, PI * 0.5),
        (-ix, -iy, PI),
        (ix, -iy, PI * 1.5),
    ];
    let mut pts = Vec::with_capacity(4 * (CORNER_STEPS + 1));
    for &(cx, cy, start) in &corners {
        for i in 0..=CORNER_STEPS {
            let theta = start + (PI * 0.5) * (i as f64 / CORNER_STEPS as f64);
            pts.push(rot(cx + r * theta.cos(), cy + r * theta.sin()));
        }
    }
    out.polyline(pts, true, color, OUTLINE_STROKE_WIDTH_PX, pattern);
}

fn target_copper_layers(
    board: &Board,
    view: &View,
    only: Option<LayerId>,
) -> Vec<LayerId> {
    if let Some(layer) = only {
        return vec![layer];
    }
    if view.layers.is_empty() {
        return board.copper_stack();
    }
    view.layers
        .iter()
        .filter_map(|(sl, rgba)| match sl {
            SceneLayer::Board(id) if id.is_copper() && rgba[3] > 0.0 => Some(*id),
            _ => None,
        })
        .collect()
}

fn view_bounds_mm(view: &View) -> Option<(f64, f64, f64, f64)> {
    if !view.size_mm.0.is_finite()
        || !view.size_mm.1.is_finite()
        || view.size_mm.0 <= 0.0
        || view.size_mm.1 <= 0.0
        || view.px.0 == 0
        || view.px.1 == 0
    {
        return None;
    }
    let hx = view.size_mm.0 * 0.5;
    let hy = view.size_mm.1 * 0.5;
    Some((
        view.center_mm.0 - hx,
        view.center_mm.1 - hy,
        view.center_mm.0 + hx,
        view.center_mm.1 + hy,
    ))
}

fn mm_bounds_to_rect(bounds_mm: (f64, f64, f64, f64)) -> Rect {
    let to_nm = |v: f64| -> Nm { (v * 1_000_000.0).round() as Nm };
    Rect::from_points(
        Point::new(to_nm(bounds_mm.0), to_nm(bounds_mm.1)),
        Point::new(to_nm(bounds_mm.2), to_nm(bounds_mm.3)),
    )
}

fn layer_visible(view: &View, layer: LayerId) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    view.layers
        .iter()
        .any(|(sl, rgba)| *sl == SceneLayer::Board(layer) && rgba[3] > 0.0)
}

fn any_layer_visible(view: &View, layers: LayerSet) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    layers.iter().any(|l| layer_visible(view, l))
}

fn via_visible(view: &View, copper: &[LayerId], layers: (LayerId, LayerId)) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    let a = copper.iter().position(|&l| l == layers.0);
    let b = copper.iter().position(|&l| l == layers.1);
    match (a, b) {
        (Some(ia), Some(ib)) => {
            let (lo, hi) = if ia <= ib { (ia, ib) } else { (ib, ia) };
            copper[lo..=hi].iter().any(|&l| layer_visible(view, l))
        }
        _ => layer_visible(view, layers.0) || layer_visible(view, layers.1),
    }
}
