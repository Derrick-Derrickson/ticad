//! Interactive canvas vertex and edge handle tool for selected outlines,
//! zones, rule areas, and graphic polygons (`VertexTool`, T2.548,
//! REQ_BRD_004, REQ_RTE_126, ARCH_EDIT_002, ARCH_ZONE_002, ARCH_UI_006).

use crate::params::{ParamSpec, ParamType};
use crate::selection::Selection;
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolStep,
};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::board::{Board, GraphicGeom, Shape};
use ticad_model::units::{Nm, Point};
use ticad_model::LayerId;

/// Stable tool identifier for the interactive vertex/edge handle tool.
pub const VERTEX_TOOL_ID: &str = "vertex";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const DEFAULT_PREVIEW_WIDTH_NM: Nm = 150_000;
const CHAIN_EPS_NM: f64 = 10_000.0;

const VERTEX_HANDLE_COLOR: OverlayColor = OverlayColor::rgba(90, 200, 255, 235);
const EDGE_HANDLE_COLOR: OverlayColor = OverlayColor::rgba(95, 220, 140, 235);
const ACTIVE_HANDLE_COLOR: OverlayColor = OverlayColor::rgba(255, 210, 90, 255);
const PREVIEW_LINE_COLOR: OverlayColor = OverlayColor::rgba(255, 210, 90, 225);

#[derive(Clone, Debug)]
struct EditableTarget {
    item_id: String,
    vertices: Vec<Point>,
    edge_mids: Vec<Option<Point>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandleKind {
    Vertex(usize),
    EdgeMid(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HandleRef {
    target_idx: usize,
    kind: HandleKind,
    pos: Point,
}

#[derive(Clone, Debug)]
struct DragState {
    target_idx: usize,
    kind: HandleKind,
    orig_pos: Point,
    current_pos: Point,
}

/// Interactive canvas tool showing vertex and edge-midpoint handles on selected
/// outlines, zones, rule areas, and graphic polygons (`"vertex"`).
pub struct VertexTool {
    selection: Arc<Mutex<Selection>>,
    arc_mode: bool,
    pick_radius_nm: Nm,
    targets: Vec<EditableTarget>,
    hovered: Option<HandleRef>,
    cursor: Option<Point>,
    drag: Option<DragState>,
    status_override: Option<String>,
}

impl VertexTool {
    /// Create a vertex/edge handle tool bound to the shared `selection`.
    pub fn new(selection: Arc<Mutex<Selection>>) -> Self {
        Self {
            selection,
            arc_mode: false,
            pick_radius_nm: DEFAULT_PICK_RADIUS_NM,
            targets: Vec::new(),
            hovered: None,
            cursor: None,
            drag: None,
            status_override: None,
        }
    }

    pub fn with_arc_mode(mut self, arc: bool) -> Self {
        self.arc_mode = arc;
        self
    }

    pub fn with_pick_radius(mut self, radius_nm: Nm) -> Self {
        self.pick_radius_nm = radius_nm.max(1);
        self
    }

    /// Context commands available at the current hovered/active handle.
    pub fn context_commands(&self) -> Vec<ToolCommand> {
        let Some(h) = self.hovered else {
            return Vec::new();
        };
        let Some(target) = self.targets.get(h.target_idx) else {
            return Vec::new();
        };
        match h.kind {
            HandleKind::EdgeMid(edge) => {
                let at = self.cursor.unwrap_or(h.pos);
                vec![make_vertex_add_cmd(&target.item_id, edge, at)]
            }
            HandleKind::Vertex(index) => {
                vec![make_vertex_delete_cmd(&target.item_id, index)]
            }
        }
    }

    fn refresh_targets(&mut self, snapshot: &Snapshot) {
        let selected: Vec<String> = self
            .selection
            .lock()
            .map(|s| s.items().to_vec())
            .unwrap_or_default();
        self.targets = extract_selected_targets(&snapshot.board, &selected);
        if let Some(pt) = self.cursor {
            self.hovered = self.hit_test(pt);
        } else {
            self.hovered = None;
        }
    }

    fn hit_test(&self, pt: Point) -> Option<HandleRef> {
        let max_d2 = (self.pick_radius_nm as f64) * (self.pick_radius_nm as f64);
        let mut best_vertex: Option<(f64, HandleRef)> = None;
        let mut best_edge: Option<(f64, HandleRef)> = None;

        for (ti, target) in self.targets.iter().enumerate() {
            let n = target.vertices.len();
            if n < 3 {
                continue;
            }
            for (vi, &v) in target.vertices.iter().enumerate() {
                let d2 = dist_sq(pt, v);
                if d2 <= max_d2 && best_vertex.as_ref().is_none_or(|(bd, _)| d2 < *bd) {
                    best_vertex = Some((
                        d2,
                        HandleRef {
                            target_idx: ti,
                            kind: HandleKind::Vertex(vi),
                            pos: v,
                        },
                    ));
                }
            }
            for ei in 0..n {
                let m = edge_midpoint(target, ei);
                let d2 = dist_sq(pt, m);
                if d2 <= max_d2 && best_edge.as_ref().is_none_or(|(bd, _)| d2 < *bd) {
                    best_edge = Some((
                        d2,
                        HandleRef {
                            target_idx: ti,
                            kind: HandleKind::EdgeMid(ei),
                            pos: m,
                        },
                    ));
                }
            }
        }

        // Prefer vertex handles when both a vertex and an edge midpoint are within pick radius.
        best_vertex.or(best_edge).map(|(_, h)| h)
    }

    fn finish_drag(&mut self, end_pt: Point, modifiers: Modifiers) -> ToolStep {
        let Some(drag) = self.drag.take() else {
            return ToolStep::cont();
        };
        self.status_override = None;
        let Some(target) = self.targets.get(drag.target_idx) else {
            return ToolStep::cont();
        };

        let cmd = match drag.kind {
            HandleKind::Vertex(index) => make_vertex_move_cmd(&target.item_id, index, end_pt),
            HandleKind::EdgeMid(edge) => {
                let use_arc = self.arc_mode || modifiers.shift;
                if use_arc {
                    let n = target.vertices.len();
                    let a = target.vertices[edge];
                    let b = target.vertices[(edge + 1) % n];
                    let height_nm = signed_sagitta_nm(a, b, end_pt);
                    make_edge_to_arc_cmd(&target.item_id, edge, height_nm)
                } else {
                    let delta = Point {
                        x: end_pt.x - drag.orig_pos.x,
                        y: end_pt.y - drag.orig_pos.y,
                    };
                    make_edge_move_cmd(&target.item_id, edge, delta)
                }
            }
        };
        ToolStep::emit(cmd)
    }

    fn invoke_context_command(&mut self, name: &str) -> ToolStep {
        let Some(h) = self.hovered else {
            return ToolStep::cont();
        };
        let Some(target) = self.targets.get(h.target_idx) else {
            return ToolStep::cont();
        };
        match (name.trim(), h.kind) {
            ("vertex.add", HandleKind::EdgeMid(edge)) => {
                let at = self.cursor.unwrap_or(h.pos);
                ToolStep::emit(make_vertex_add_cmd(&target.item_id, edge, at))
            }
            ("vertex.delete", HandleKind::Vertex(index)) => {
                ToolStep::emit(make_vertex_delete_cmd(&target.item_id, index))
            }
            _ => ToolStep::cont(),
        }
    }
}

impl Tool for VertexTool {
    fn id(&self) -> &str {
        VERTEX_TOOL_ID
    }

    fn title(&self) -> &str {
        "Vertex Editor"
    }

    fn activate(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.drag = None;
        self.status_override = None;
        self.refresh_targets(snapshot);
        if self.targets.is_empty() {
            ToolStep::cont().with_hint("Select an outline, zone, rule area, or polygon to edit vertices")
        } else {
            ToolStep::cont().with_hint("Drag a vertex or edge midpoint handle; Delete removes vertex")
        }
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerMove { point, .. } => {
                self.cursor = Some(*point);
                if let Some(drag) = &mut self.drag {
                    drag.current_pos = *point;
                } else {
                    self.refresh_targets(snapshot);
                    self.hovered = self.hit_test(*point);
                }
                ToolStep::cont()
            }
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                ..
            } => {
                self.cursor = Some(*point);
                self.refresh_targets(snapshot);
                if let Some(h) = self.hit_test(*point) {
                    self.hovered = Some(h);
                    self.drag = Some(DragState {
                        target_idx: h.target_idx,
                        kind: h.kind,
                        orig_pos: h.pos,
                        current_pos: *point,
                    });
                    let hint = match h.kind {
                        HandleKind::Vertex(i) => format!("Moving vertex {i}"),
                        HandleKind::EdgeMid(e) => {
                            if self.arc_mode {
                                format!("Converting edge {e} to arc")
                            } else {
                                format!("Moving edge {e}")
                            }
                        }
                    };
                    self.status_override = Some(hint.clone());
                    ToolStep::cont().with_hint(hint)
                } else {
                    ToolStep::cont()
                }
            }
            Input::PointerUp {
                point,
                button: MouseButton::Left,
                modifiers,
            } => {
                self.cursor = Some(*point);
                if self.drag.is_some() {
                    self.finish_drag(*point, *modifiers)
                } else {
                    ToolStep::cont()
                }
            }
            Input::Point(point) => {
                self.cursor = Some(*point);
                if self.drag.is_some() {
                    self.finish_drag(*point, Modifiers::NONE)
                } else if let Some(h) = self.hovered {
                    self.drag = Some(DragState {
                        target_idx: h.target_idx,
                        kind: h.kind,
                        orig_pos: h.pos,
                        current_pos: *point,
                    });
                    self.finish_drag(*point, Modifiers::NONE)
                } else {
                    ToolStep::cont()
                }
            }
            Input::Key {
                key: Key::Escape, ..
            } => self.cancel(),
            Input::Key {
                key: Key::Delete | Key::Backspace,
                ..
            } => {
                if self.drag.is_none() {
                    self.refresh_targets(snapshot);
                    self.invoke_context_command("vertex.delete")
                } else {
                    ToolStep::cont()
                }
            }
            Input::Key {
                key: Key::Enter,
                modifiers,
            } => {
                if let Some(drag) = &self.drag {
                    let pt = drag.current_pos;
                    self.finish_drag(pt, *modifiers)
                } else {
                    self.finish(snapshot)
                }
            }
            Input::Value { name, value } => {
                match (name.as_str(), value) {
                    ("arc", Value::Bool(b)) => self.arc_mode = *b,
                    ("arc", Value::Text(s)) => {
                        if let Ok(b) = s.trim().parse::<bool>() {
                            self.arc_mode = b;
                        }
                    }
                    ("pick_radius", Value::Length(nm)) => {
                        self.pick_radius_nm = (*nm).max(1);
                    }
                    ("context_command", Value::Text(cmd)) => {
                        self.refresh_targets(snapshot);
                        return self.invoke_context_command(cmd);
                    }
                    _ => {}
                }
                ToolStep::cont()
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();

        for (ti, target) in self.targets.iter().enumerate() {
            let n = target.vertices.len();
            if n < 3 {
                continue;
            }
            for (vi, &v) in target.vertices.iter().enumerate() {
                let is_active = self.drag.as_ref().is_some_and(|d| {
                    d.target_idx == ti && d.kind == HandleKind::Vertex(vi)
                }) || self.hovered.is_some_and(|h| {
                    h.target_idx == ti && h.kind == HandleKind::Vertex(vi)
                });
                let color = if is_active {
                    ACTIVE_HANDLE_COLOR
                } else {
                    VERTEX_HANDLE_COLOR
                };
                ov.push(OverlayPrimitive::Marker {
                    at: v,
                    label: None,
                    color,
                });
            }
            for ei in 0..n {
                let m = edge_midpoint(target, ei);
                let is_active = self.drag.as_ref().is_some_and(|d| {
                    d.target_idx == ti && d.kind == HandleKind::EdgeMid(ei)
                }) || self.hovered.is_some_and(|h| {
                    h.target_idx == ti && h.kind == HandleKind::EdgeMid(ei)
                });
                let color = if is_active {
                    ACTIVE_HANDLE_COLOR
                } else {
                    EDGE_HANDLE_COLOR
                };
                ov.push(OverlayPrimitive::Marker {
                    at: m,
                    label: None,
                    color,
                });
            }
        }

        if let Some(drag) = &self.drag
            && let Some(target) = self.targets.get(drag.target_idx)
        {
            let n = target.vertices.len();
            if n >= 3 {
                match drag.kind {
                    HandleKind::Vertex(vi) => {
                        let prev = target.vertices[(vi + n - 1) % n];
                        let next = target.vertices[(vi + 1) % n];
                        ov.push(OverlayPrimitive::Line {
                            a: prev,
                            b: drag.current_pos,
                            width_nm: DEFAULT_PREVIEW_WIDTH_NM,
                            color: PREVIEW_LINE_COLOR,
                        });
                        ov.push(OverlayPrimitive::Line {
                            a: drag.current_pos,
                            b: next,
                            width_nm: DEFAULT_PREVIEW_WIDTH_NM,
                            color: PREVIEW_LINE_COLOR,
                        });
                        ov.push(OverlayPrimitive::Marker {
                            at: drag.current_pos,
                            label: None,
                            color: ACTIVE_HANDLE_COLOR,
                        });
                    }
                    HandleKind::EdgeMid(ei) => {
                        let a = target.vertices[ei];
                        let b = target.vertices[(ei + 1) % n];
                        if self.arc_mode {
                            let height_nm = signed_sagitta_nm(a, b, drag.current_pos);
                            let mid = arc_midpoint_preview(a, b, height_nm);
                            if height_nm == 0 {
                                ov.push(OverlayPrimitive::Line {
                                    a,
                                    b,
                                    width_nm: DEFAULT_PREVIEW_WIDTH_NM,
                                    color: PREVIEW_LINE_COLOR,
                                });
                            } else {
                                ov.push(OverlayPrimitive::Arc {
                                    start: a,
                                    mid,
                                    end: b,
                                    width_nm: DEFAULT_PREVIEW_WIDTH_NM,
                                    color: PREVIEW_LINE_COLOR,
                                });
                            }
                            ov.push(OverlayPrimitive::Marker {
                                at: mid,
                                label: None,
                                color: ACTIVE_HANDLE_COLOR,
                            });
                        } else {
                            let dx = drag.current_pos.x - drag.orig_pos.x;
                            let dy = drag.current_pos.y - drag.orig_pos.y;
                            let na = Point {
                                x: a.x + dx,
                                y: a.y + dy,
                            };
                            let nb = Point {
                                x: b.x + dx,
                                y: b.y + dy,
                            };
                            let prev = target.vertices[(ei + n - 1) % n];
                            let next = target.vertices[(ei + 2) % n];
                            ov.push(OverlayPrimitive::Line {
                                a: prev,
                                b: na,
                                width_nm: DEFAULT_PREVIEW_WIDTH_NM,
                                color: PREVIEW_LINE_COLOR,
                            });
                            ov.push(OverlayPrimitive::Line {
                                a: na,
                                b: nb,
                                width_nm: DEFAULT_PREVIEW_WIDTH_NM,
                                color: PREVIEW_LINE_COLOR,
                            });
                            ov.push(OverlayPrimitive::Line {
                                a: nb,
                                b: next,
                                width_nm: DEFAULT_PREVIEW_WIDTH_NM,
                                color: PREVIEW_LINE_COLOR,
                            });
                            ov.push(OverlayPrimitive::Marker {
                                at: drag.current_pos,
                                label: None,
                                color: ACTIVE_HANDLE_COLOR,
                            });
                        }
                    }
                }
            }
        }

        ov
    }

    fn options(&self) -> Schema {
        Schema::new()
            .with(
                ParamSpec::optional("arc", ParamType::Bool, Value::Bool(false))
                    .doc("Convert dragged edge midpoint to a circular arc."),
            )
            .with(
                ParamSpec::optional("pick_radius", ParamType::Length, Value::Length(DEFAULT_PICK_RADIUS_NM))
                    .unit("mm")
                    .doc("Handle hit-test radius."),
            )
    }

    fn status_hint(&self) -> Option<String> {
        self.status_override.clone()
    }

    fn cancel(&mut self) -> ToolStep {
        if self.drag.take().is_some() {
            self.status_override = None;
            ToolStep::cont().with_hint("Cancelled handle drag")
        } else {
            ToolStep::cancel()
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.drag.is_some()
    }
}

fn make_vertex_move_cmd(item: &str, index: usize, at: Point) -> ToolCommand {
    let mut params = Params::new();
    params.0.insert("item".into(), Value::Text(item.to_string()));
    params.0.insert("index".into(), Value::Int(index as i64));
    params.0.insert("at".into(), Value::Text(format_point_mm(at)));
    ToolCommand::new("vertex.move", params)
}

fn make_vertex_add_cmd(item: &str, edge: usize, at: Point) -> ToolCommand {
    let mut params = Params::new();
    params.0.insert("item".into(), Value::Text(item.to_string()));
    params.0.insert("edge".into(), Value::Int(edge as i64));
    params.0.insert("at".into(), Value::Text(format_point_mm(at)));
    ToolCommand::new("vertex.add", params)
}

fn make_vertex_delete_cmd(item: &str, index: usize) -> ToolCommand {
    let mut params = Params::new();
    params.0.insert("item".into(), Value::Text(item.to_string()));
    params.0.insert("index".into(), Value::Int(index as i64));
    ToolCommand::new("vertex.delete", params)
}

fn make_edge_move_cmd(item: &str, edge: usize, delta: Point) -> ToolCommand {
    let mut params = Params::new();
    params.0.insert("item".into(), Value::Text(item.to_string()));
    params.0.insert("edge".into(), Value::Int(edge as i64));
    params.0.insert("delta".into(), Value::Text(format_point_mm(delta)));
    ToolCommand::new("edge.move", params)
}

fn make_edge_to_arc_cmd(item: &str, edge: usize, height_nm: Nm) -> ToolCommand {
    let mut params = Params::new();
    params.0.insert("item".into(), Value::Text(item.to_string()));
    params.0.insert("edge".into(), Value::Int(edge as i64));
    params.0.insert("height".into(), Value::Length(height_nm));
    ToolCommand::new("edge.to_arc", params)
}

fn format_nm_mm(nm: Nm) -> String {
    if nm % 1_000_000 == 0 {
        return format!("{}", nm / 1_000_000);
    }
    let s = format!("{:.6}", nm as f64 / 1_000_000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn format_point_mm(p: Point) -> String {
    format!("{},{}", format_nm_mm(p.x), format_nm_mm(p.y))
}

fn dist_sq(a: Point, b: Point) -> f64 {
    let dx = (a.x - b.x) as f64;
    let dy = (a.y - b.y) as f64;
    dx * dx + dy * dy
}

fn straight_midpoint(a: Point, b: Point) -> Point {
    Point {
        x: ((a.x as i128 + b.x as i128) / 2) as Nm,
        y: ((a.y as i128 + b.y as i128) / 2) as Nm,
    }
}

fn edge_midpoint(target: &EditableTarget, edge: usize) -> Point {
    if let Some(Some(mid)) = target.edge_mids.get(edge) {
        return *mid;
    }
    let n = target.vertices.len();
    straight_midpoint(target.vertices[edge], target.vertices[(edge + 1) % n])
}

fn signed_sagitta_nm(a: Point, b: Point, cursor: Point) -> Nm {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len = dx.hypot(dy);
    if len < 1.0 {
        return 0;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let mx = (a.x as f64 + b.x as f64) * 0.5;
    let my = (a.y as f64 + b.y as f64) * 0.5;
    ((cursor.x as f64 - mx) * nx + (cursor.y as f64 - my) * ny).round() as Nm
}

fn arc_midpoint_preview(a: Point, b: Point, height_nm: Nm) -> Point {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len = dx.hypot(dy);
    if len < 1.0 {
        return straight_midpoint(a, b);
    }
    let nx = -dy / len;
    let ny = dx / len;
    let mx = (a.x as f64 + b.x as f64) * 0.5 + nx * (height_nm as f64);
    let my = (a.y as f64 + b.y as f64) * 0.5 + ny * (height_nm as f64);
    Point {
        x: mx.round() as Nm,
        y: my.round() as Nm,
    }
}

fn rect_vertices(a: Point, b: Point) -> Vec<Point> {
    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
    let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
    vec![
        Point { x: x0, y: y0 },
        Point { x: x1, y: y0 },
        Point { x: x1, y: y1 },
        Point { x: x0, y: y1 },
    ]
}

fn close_pts(a: Point, b: Point) -> bool {
    (a.x as f64 - b.x as f64).abs() < CHAIN_EPS_NM
        && (a.y as f64 - b.y as f64).abs() < CHAIN_EPS_NM
}

fn cell_pt(p: Point) -> (i64, i64) {
    (
        (p.x as f64 / CHAIN_EPS_NM).floor() as i64,
        (p.y as f64 / CHAIN_EPS_NM).floor() as i64,
    )
}

struct ChainEntry {
    graphic_idx: usize,
    start: Point,
    mid: Option<Point>,
}

fn extract_chained_loops(board: &Board, layer: LayerId) -> Vec<Vec<ChainEntry>> {
    struct RawSeg {
        graphic_idx: usize,
        a: Point,
        b: Point,
        mid: Option<Point>,
    }

    let mut raw = Vec::new();
    for (idx, g) in board.graphics.iter().enumerate() {
        if g.layer != layer {
            continue;
        }
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                raw.push(RawSeg {
                    graphic_idx: idx,
                    a: *a,
                    b: *b,
                    mid: None,
                });
            }
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                raw.push(RawSeg {
                    graphic_idx: idx,
                    a: *start,
                    b: *end,
                    mid: Some(*mid),
                });
            }
            _ => {}
        }
    }

    let mut grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, s) in raw.iter().enumerate() {
        grid.entry(cell_pt(s.a)).or_default().push(i);
        grid.entry(cell_pt(s.b)).or_default().push(i);
    }

    let mut used = vec![false; raw.len()];
    let mut loops = Vec::new();

    for start_i in 0..raw.len() {
        if used[start_i] {
            continue;
        }
        used[start_i] = true;
        let first = &raw[start_i];
        let mut chain = vec![ChainEntry {
            graphic_idx: first.graphic_idx,
            start: first.a,
            mid: first.mid,
        }];
        let loop_start = first.a;
        let mut cur = first.b;

        loop {
            if chain.len() >= 3 && close_pts(cur, loop_start) {
                loops.push(chain);
                break;
            }
            let c = cell_pt(cur);
            let mut next_seg = None;
            'search: for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(cands) = grid.get(&(c.0 + dx, c.1 + dy)) {
                        for &cand in cands {
                            if used[cand] {
                                continue;
                            }
                            let r = &raw[cand];
                            if close_pts(cur, r.a) {
                                next_seg = Some((cand, false));
                                break 'search;
                            }
                            if close_pts(cur, r.b) {
                                next_seg = Some((cand, true));
                                break 'search;
                            }
                        }
                    }
                }
            }
            let Some((cand, rev)) = next_seg else {
                break;
            };
            used[cand] = true;
            let r = &raw[cand];
            let (s, e) = if rev { (r.b, r.a) } else { (r.a, r.b) };
            chain.push(ChainEntry {
                graphic_idx: r.graphic_idx,
                start: s,
                mid: r.mid,
            });
            cur = e;
        }
    }

    loops
}

fn extract_selected_targets(board: &Board, selected: &[String]) -> Vec<EditableTarget> {
    let mut out = Vec::new();
    let mut seen_items: HashSet<String> = HashSet::new();
    let mut seen_graphics: HashSet<usize> = HashSet::new();

    for uuid in selected {
        if let Some(z) = board.zones.iter().find(|z| &z.uuid == uuid) {
            if seen_items.insert(z.uuid.clone())
                && let Some(ring) = z.outline.first()
                && ring.len() >= 3
            {
                out.push(EditableTarget {
                    item_id: z.uuid.clone(),
                    vertices: ring.clone(),
                    edge_mids: vec![None; ring.len()],
                });
            }
            continue;
        }

        if let Some((gi, g)) = board
            .graphics
            .iter()
            .enumerate()
            .find(|(_, g)| &g.uuid == uuid)
        {
            if seen_graphics.contains(&gi) {
                continue;
            }
            match &g.geom {
                GraphicGeom::Poly(pts) if pts.len() >= 3 => {
                    seen_graphics.insert(gi);
                    if seen_items.insert(g.uuid.clone()) {
                        out.push(EditableTarget {
                            item_id: g.uuid.clone(),
                            vertices: pts.clone(),
                            edge_mids: vec![None; pts.len()],
                        });
                    }
                }
                GraphicGeom::Simple(Shape::Rect { a, b }) => {
                    seen_graphics.insert(gi);
                    if seen_items.insert(g.uuid.clone()) {
                        let pts = rect_vertices(*a, *b);
                        out.push(EditableTarget {
                            item_id: g.uuid.clone(),
                            edge_mids: vec![None; pts.len()],
                            vertices: pts,
                        });
                    }
                }
                GraphicGeom::Simple(Shape::Segment { .. } | Shape::Arc { .. }) => {
                    for lp in extract_chained_loops(board, g.layer) {
                        if lp.iter().any(|s| s.graphic_idx == gi) {
                            for s in &lp {
                                seen_graphics.insert(s.graphic_idx);
                            }
                            let item_id = board.graphics[lp[0].graphic_idx].uuid.clone();
                            if seen_items.insert(item_id.clone()) {
                                let vertices = lp.iter().map(|s| s.start).collect();
                                let edge_mids = lp.iter().map(|s| s.mid).collect();
                                out.push(EditableTarget {
                                    item_id,
                                    vertices,
                                    edge_mids,
                                });
                            }
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    out
}
