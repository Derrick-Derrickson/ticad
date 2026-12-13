//! Lasso, line, and outside-area selection tools and commands (REQ_UI_111, REQ_UI_112,
//! REQ_UI_113, ARCH_UI_008).
//!
//! Uses exact geometry primitives and distance/containment queries from `ticad_geom::prim`
//! rather than bounding boxes.

use crate::appearance::{Appearance, AppearanceHandle, ObjectClass, ZoneDisplayMode};
use crate::params::{ParamSpec, ParamType};
use crate::pick::Filter;
use crate::prefs::PrefsHandle;
use crate::registry::{CommandSpec, Registry};
use crate::select_filter::SelectFilterHandle;
use crate::selection::SelectionHandle;
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool,
    ToolCommand, ToolStep,
};
use crate::tools::select_rect::{apply_selection_op, SelectModifiers, SelectionOp};
use std::collections::BTreeSet;
use ticad_core::lock::is_locked;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_geom::index::{graphic_prims, pad_prims, text_prims, track_prims, via_layers};
use ticad_geom::prim::{gap, pt_in_poly, seg_arc, seg_intersect, seg_seg, Prim, P};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::{Board, LayerId, LayerSet, PadKind, Point, Rect};

const LASSO_PREVIEW_COLOR: OverlayColor = OverlayColor::rgba(80, 170, 255, 220);
const LINE_PREVIEW_COLOR: OverlayColor = OverlayColor::rgba(100, 220, 140, 220);
const OUTSIDE_PREVIEW_COLOR: OverlayColor = OverlayColor::rgba(255, 180, 80, 220);

fn copper_stack(board: &Board) -> Vec<LayerId> {
    let mut stack: Vec<LayerId> = board
        .layers
        .iter()
        .filter(|l| l.id.is_copper())
        .map(|l| l.id)
        .collect();
    if stack.is_empty() {
        stack.push(LayerId::F_CU);
        stack.push(LayerId::B_CU);
    }
    stack
}

fn layer_visible_and_filtered(
    layers: LayerSet,
    appearance: &Appearance,
    filter: &Filter,
) -> bool {
    layers
        .iter()
        .any(|l| appearance.is_layer_visible(l) && filter.matches_layer(l))
}

fn rect_to_poly_prim(r: &Rect) -> Prim {
    Prim::Poly {
        pts: vec![
            P::from(r.min),
            P::new(r.max.x as f64, r.min.y as f64),
            P::from(r.max),
            P::new(r.min.x as f64, r.max.y as f64),
        ],
    }
}

fn push_if_visible(
    out: &mut Vec<(String, Vec<Prim>)>,
    board: &Board,
    uuid: &str,
    filter: &Filter,
    prims: Vec<(LayerSet, Prim)>,
    appearance: &Appearance,
) {
    if !filter.matches_locked(is_locked(board, uuid)) {
        return;
    }
    let visible_prims: Vec<Prim> = prims
        .into_iter()
        .filter(|(layers, _)| layer_visible_and_filtered(*layers, appearance, filter))
        .map(|(_, p)| p)
        .collect();
    if !visible_prims.is_empty() {
        out.push((uuid.to_string(), visible_prims));
    }
}

fn collect_visible_candidates(
    board: &Board,
    filter: &Filter,
    appearance: &Appearance,
) -> Vec<(String, Vec<Prim>)> {
    let mut out = Vec::new();
    let stack = copper_stack(board);

    if filter.tracks && appearance.is_class_visible(ObjectClass::Track) {
        for t in &board.tracks {
            let ls = LayerSet::single(t.layer);
            let prims = track_prims(t).into_iter().map(|p| (ls, p)).collect();
            push_if_visible(&mut out, board, &t.uuid, filter, prims, appearance);
        }
    }

    if filter.vias && appearance.is_class_visible(ObjectClass::Via) {
        for v in &board.vias {
            let layers = via_layers(&stack, v);
            let prims = if v.padstack.is_per_layer() {
                layers
                    .iter()
                    .map(|l| (LayerSet::single(l), Prim::cap(v.pos, v.pos, v.size_on(l) / 2)))
                    .collect()
            } else {
                vec![(layers, Prim::cap(v.pos, v.pos, v.size / 2))]
            };
            push_if_visible(&mut out, board, &v.uuid, filter, prims, appearance);
        }
    }

    for fp in &board.footprints {
        let fp_cls = if fp.layer == LayerId::B_CU {
            ObjectClass::FootprintBack
        } else {
            ObjectClass::FootprintFront
        };
        let mut fp_prims = Vec::new();

        for p in &fp.pads {
            let pad_cls = match p.kind {
                PadKind::ThruHole | PadKind::NpThruHole => ObjectClass::PadThru,
                PadKind::Smd | PadKind::Connect | PadKind::Aperture => {
                    if p.layers.contains(LayerId::B_CU) && !p.layers.contains(LayerId::F_CU) {
                        ObjectClass::PadBack
                    } else {
                        ObjectClass::PadFront
                    }
                }
            };
            let p_prims: Vec<(LayerSet, Prim)> = if p.padstack.is_per_layer() {
                p.layers
                    .iter()
                    .flat_map(|l| {
                        let ls = LayerSet::single(l);
                        pad_prims(&p.on_layer(l))
                            .into_iter()
                            .map(move |gp| (ls, gp))
                    })
                    .collect()
            } else {
                pad_prims(p).into_iter().map(|gp| (p.layers, gp)).collect()
            };
            if filter.footprints && appearance.is_class_visible(fp_cls) {
                fp_prims.extend(p_prims.iter().cloned());
            }
            if filter.pads && appearance.is_class_visible(pad_cls) {
                push_if_visible(&mut out, board, &p.uuid, filter, p_prims, appearance);
            }
        }

        if filter.footprints && appearance.is_class_visible(fp_cls) {
            for g in &fp.graphics {
                let rg = resolved_graphic(board, Some(fp), g);
                let ls = LayerSet::single(g.layer);
                for gp in graphic_prims(&rg) {
                    fp_prims.push((ls, gp));
                }
            }
            push_if_visible(&mut out, board, &fp.uuid, filter, fp_prims, appearance);
        }
    }

    if filter.zones
        && appearance.is_class_visible(ObjectClass::Zone)
        && appearance.zone_display() != ZoneDisplayMode::Hidden
    {
        for z in &board.zones {
            let mut prims = Vec::new();
            if !z.fills.is_empty() {
                for (layer, poly) in z.fills.iter() {
                    if poly.len() >= 3 {
                        prims.push((
                            LayerSet::single(*layer),
                            Prim::Poly { pts: poly.iter().map(|p| P::from(*p)).collect() },
                        ));
                    }
                }
            } else {
                for ring in &z.outline {
                    if ring.len() >= 3 {
                        prims.push((
                            z.layers,
                            Prim::Poly { pts: ring.iter().map(|p| P::from(*p)).collect() },
                        ));
                    }
                }
            }
            push_if_visible(&mut out, board, &z.uuid, filter, prims, appearance);
        }
    }

    if filter.graphics && appearance.is_class_visible(ObjectClass::Graphic) {
        for g in &board.graphics {
            let rg = resolved_graphic(board, None, g);
            let ls = LayerSet::single(g.layer);
            let prims = graphic_prims(&rg).into_iter().map(|p| (ls, p)).collect();
            push_if_visible(&mut out, board, &g.uuid, filter, prims, appearance);
        }
    }

    if filter.text && appearance.is_class_visible(ObjectClass::Text) {
        for t in &board.texts {
            let rt = resolved_text(board, None, t);
            let ls = LayerSet::single(t.layer);
            let prims = text_prims(&rt).into_iter().map(|p| (ls, p)).collect();
            push_if_visible(&mut out, board, &t.uuid, filter, prims, appearance);
        }
    }

    if filter.rule_areas && appearance.is_class_visible(ObjectClass::Zone) {
        for a in board.areas() {
            let prims = a
                .outline
                .iter()
                .filter(|ring| ring.len() >= 3)
                .map(|ring| (a.layers, Prim::Poly { pts: ring.iter().map(|p| P::from(*p)).collect() }))
                .collect();
            push_if_visible(&mut out, board, &a.uuid, filter, prims, appearance);
        }
    }

    if filter.dimensions && appearance.is_class_visible(ObjectClass::Text) {
        for dim in &board.dimensions {
            let ls = LayerSet::single(dim.layer);
            let layout = dim.layout(board);
            let prims = layout
                .lines
                .iter()
                .map(|(a, b)| (ls, Prim::cap(*a, *b, 0)))
                .collect();
            push_if_visible(&mut out, board, &dim.uuid, filter, prims, appearance);
        }
    }

    if filter.other && filter.barcodes && appearance.is_class_visible(ObjectClass::Graphic) {
        for b in &board.barcodes {
            if let Ok(layout) = b.layout_in(board, None) {
                let ls = LayerSet::single(b.layer);
                let prims = layout
                    .polygons
                    .iter()
                    .filter(|poly| poly.len() >= 3)
                    .map(|poly| (ls, Prim::Poly { pts: poly.iter().map(|p| P::from(*p)).collect() }))
                    .collect();
                push_if_visible(&mut out, board, &b.uuid, filter, prims, appearance);
            }
        }
    }

    out
}

fn poly_edges(pts: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    let n = pts.len();
    (0..n).map(move |i| (pts[i], pts[(i + 1) % n]))
}

/// Exact kernel test: is `prim` completely enclosed by `poly`?
pub fn prim_enclosed_by_poly(prim: &Prim, poly: &[P]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    match prim {
        Prim::Cap { a, b, r } => {
            pt_in_poly(*a, poly)
                && pt_in_poly(*b, poly)
                && poly_edges(poly)
                    .all(|(c, d)| !seg_intersect(*a, *b, c, d) && seg_seg(*a, *b, c, d) >= *r)
        }
        Prim::Poly { pts } => {
            !pts.is_empty()
                && pts.iter().all(|&v| pt_in_poly(v, poly))
                && poly_edges(pts)
                    .all(|(a, b)| poly_edges(poly).all(|(c, d)| !seg_intersect(a, b, c, d)))
        }
        Prim::Arc { w, .. } => {
            let Some(arc) = prim.arc_c() else {
                return false;
            };
            pt_in_poly(arc.start(), poly)
                && pt_in_poly(arc.end(), poly)
                && pt_in_poly(arc.point(0.5), poly)
                && poly_edges(poly)
                    .all(|(c, d)| seg_arc(c, d, &arc) >= *w && (*w > 0.0 || seg_arc(c, d, &arc) > 0.0))
        }
    }
}

/// Select all visible, filter-matching object UUIDs completely enclosed by `polygon`.
pub fn lasso_select_uuids(
    polygon: &[Point],
    filter: &Filter,
    appearance: &Appearance,
    snapshot: &Snapshot,
) -> Vec<String> {
    if polygon.len() < 3 {
        return Vec::new();
    }
    let poly: Vec<P> = polygon.iter().copied().map(P::from).collect();
    let mut out = BTreeSet::new();
    for (uuid, prims) in collect_visible_candidates(&snapshot.board, filter, appearance) {
        if !prims.is_empty() && prims.iter().all(|p| prim_enclosed_by_poly(p, &poly)) {
            out.insert(uuid);
        }
    }
    out.into_iter().collect()
}

/// Select all visible, filter-matching object UUIDs crossed by any segment of `line`.
pub fn line_select_uuids(
    line: &[Point],
    filter: &Filter,
    appearance: &Appearance,
    snapshot: &Snapshot,
) -> Vec<String> {
    if line.len() < 2 {
        return Vec::new();
    }
    let segs: Vec<Prim> = line
        .windows(2)
        .map(|w| Prim::Cap { a: P::from(w[0]), b: P::from(w[1]), r: 0.0 })
        .collect();
    let mut out = BTreeSet::new();
    for (uuid, prims) in collect_visible_candidates(&snapshot.board, filter, appearance) {
        if prims.iter().any(|p| segs.iter().any(|s| gap(s, p) <= 0.0)) {
            out.insert(uuid);
        }
    }
    out.into_iter().collect()
}

fn area_to_poly_prim(area: &[Point]) -> Option<Prim> {
    match area.len() {
        0 | 1 => None,
        2 => {
            let r = Rect::from_points(area[0], area[1]);
            Some(rect_to_poly_prim(&r))
        }
        _ => Some(Prim::Poly { pts: area.iter().copied().map(P::from).collect() }),
    }
}

/// Select all visible, filter-matching object UUIDs completely outside `area`.
///
/// A 2-point `area` is treated as an axis-aligned rectangle; 3+ points define a polygon.
pub fn outside_select_uuids(
    area: &[Point],
    filter: &Filter,
    appearance: &Appearance,
    snapshot: &Snapshot,
) -> Vec<String> {
    let Some(area_prim) = area_to_poly_prim(area) else {
        return Vec::new();
    };
    let mut out = BTreeSet::new();
    for (uuid, prims) in collect_visible_candidates(&snapshot.board, filter, appearance) {
        if !prims.is_empty() && prims.iter().all(|p| gap(&area_prim, p) > 0.0) {
            out.insert(uuid);
        }
    }
    out.into_iter().collect()
}

fn resolve_op(prefs: &PrefsHandle, modifiers: Modifiers) -> SelectionOp {
    SelectModifiers::from_prefs(prefs).resolve(modifiers)
}

fn apply_uuids(selection: &SelectionHandle, uuids: Vec<String>, op: SelectionOp) {
    let mut sel = selection.inner().lock().unwrap();
    apply_selection_op(&mut sel, uuids, op);
}

/// Interactive lasso selection tool (`"select.lasso"`).
pub struct SelectLassoTool {
    selection: SelectionHandle,
    appearance: AppearanceHandle,
    prefs: PrefsHandle,
    select_filter: SelectFilterHandle,
    points: Vec<Point>,
    cursor: Option<Point>,
    dragging: bool,
    modifiers: Modifiers,
}

impl SelectLassoTool {
    pub fn new(
        selection: SelectionHandle,
        appearance: AppearanceHandle,
        prefs: PrefsHandle,
        select_filter: SelectFilterHandle,
    ) -> Self {
        Self {
            selection,
            appearance,
            prefs,
            select_filter,
            points: Vec::new(),
            cursor: None,
            dragging: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn commit(&mut self, snapshot: &Snapshot) -> ToolStep {
        let pts = std::mem::take(&mut self.points);
        self.cursor = None;
        self.dragging = false;
        if pts.len() < 3 {
            return ToolStep::cancel();
        }
        let op = resolve_op(&self.prefs, self.modifiers);
        let uuids = lasso_select_uuids(
            &pts,
            &self.select_filter.get(),
            &self.appearance.get(),
            snapshot,
        );
        if op != SelectionOp::Toggle {
            apply_uuids(&self.selection, uuids, op);
        }
        let points_str = pts
            .iter()
            .map(|p| {
                format!(
                    "{:.4},{:.4}",
                    p.x as f64 / 1_000_000.0,
                    p.y as f64 / 1_000_000.0
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mode_str = match op {
            SelectionOp::Replace => "replace",
            SelectionOp::Add => "add",
            SelectionOp::Remove => "remove",
            SelectionOp::Toggle => "toggle",
        };
        ToolStep::finish(vec![ToolCommand::new(
            "select.lasso",
            Params::new()
                .text("points", &points_str)
                .text("mode", mode_str),
        )])
    }
}

impl Tool for SelectLassoTool {
    fn id(&self) -> &str {
        "select.lasso"
    }

    fn title(&self) -> &str {
        "Lasso Select"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown { point, button: MouseButton::Left, modifiers } => {
                self.points.clear();
                self.points.push(*point);
                self.cursor = Some(*point);
                self.dragging = true;
                self.modifiers = *modifiers;
                ToolStep::cont()
            }
            Input::PointerMove { point, modifiers } => {
                self.cursor = Some(*point);
                if self.dragging {
                    self.modifiers = *modifiers;
                    if self.points.last() != Some(point) {
                        self.points.push(*point);
                    }
                }
                ToolStep::cont()
            }
            Input::PointerUp { point, button: MouseButton::Left, modifiers } if self.dragging => {
                self.modifiers = *modifiers;
                if self.points.last() != Some(point) {
                    self.points.push(*point);
                }
                self.commit(snapshot)
            }
            Input::Point(point) => {
                self.dragging = false;
                if self.points.last() != Some(point) {
                    self.points.push(*point);
                }
                self.cursor = Some(*point);
                ToolStep::cont()
            }
            Input::Key { key: Key::Enter, modifiers } if !self.points.is_empty() => {
                self.modifiers = *modifiers;
                self.commit(snapshot)
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        let mut pts = self.points.clone();
        if !self.dragging
            && let Some(c) = self.cursor
            && pts.last() != Some(&c)
        {
            pts.push(c);
        }
        if pts.len() >= 2 {
            ov.push(OverlayPrimitive::Polyline {
                points: pts,
                closed: true,
                width_nm: 0,
                color: LASSO_PREVIEW_COLOR,
            });
        }
        ov
    }

    fn cancel(&mut self) -> ToolStep {
        if !self.points.is_empty() || self.dragging {
            self.points.clear();
            self.cursor = None;
            self.dragging = false;
            ToolStep::cont()
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.commit(snapshot)
    }

    fn operation_in_progress(&self) -> bool {
        self.dragging || !self.points.is_empty()
    }
}

/// Interactive line-crossing selection tool (`"select.line"`).
pub struct SelectLineTool {
    selection: SelectionHandle,
    appearance: AppearanceHandle,
    prefs: PrefsHandle,
    select_filter: SelectFilterHandle,
    start: Option<Point>,
    current: Option<Point>,
    dragging: bool,
    modifiers: Modifiers,
}

impl SelectLineTool {
    pub fn new(
        selection: SelectionHandle,
        appearance: AppearanceHandle,
        prefs: PrefsHandle,
        select_filter: SelectFilterHandle,
    ) -> Self {
        Self {
            selection,
            appearance,
            prefs,
            select_filter,
            start: None,
            current: None,
            dragging: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn commit(&mut self, snapshot: &Snapshot) -> ToolStep {
        let (Some(a), Some(b)) = (self.start.take(), self.current.take()) else {
            self.dragging = false;
            return ToolStep::cancel();
        };
        self.dragging = false;
        let op = resolve_op(&self.prefs, self.modifiers);
        let uuids = line_select_uuids(
            &[a, b],
            &self.select_filter.get(),
            &self.appearance.get(),
            snapshot,
        );
        apply_uuids(&self.selection, uuids, op);
        ToolStep::finish(Vec::new())
    }
}

impl Tool for SelectLineTool {
    fn id(&self) -> &str {
        "select.line"
    }

    fn title(&self) -> &str {
        "Select by Line"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown { point, button: MouseButton::Left, modifiers } => {
                self.start = Some(*point);
                self.current = Some(*point);
                self.dragging = true;
                self.modifiers = *modifiers;
                ToolStep::cont()
            }
            Input::PointerMove { point, modifiers } => {
                if self.dragging || self.start.is_some() {
                    self.current = Some(*point);
                    self.modifiers = *modifiers;
                }
                ToolStep::cont()
            }
            Input::PointerUp { point, button: MouseButton::Left, modifiers } if self.dragging => {
                self.current = Some(*point);
                self.modifiers = *modifiers;
                self.commit(snapshot)
            }
            Input::Point(point) => {
                self.dragging = false;
                if self.start.is_none() {
                    self.start = Some(*point);
                    self.current = Some(*point);
                    ToolStep::cont()
                } else {
                    self.current = Some(*point);
                    self.commit(snapshot)
                }
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        if let (Some(a), Some(b)) = (self.start, self.current) {
            ov.push(OverlayPrimitive::Line {
                a,
                b,
                width_nm: 0,
                color: LINE_PREVIEW_COLOR,
            });
        }
        ov
    }

    fn cancel(&mut self) -> ToolStep {
        if self.start.is_some() || self.dragging {
            self.start = None;
            self.current = None;
            self.dragging = false;
            ToolStep::cont()
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.commit(snapshot)
    }

    fn operation_in_progress(&self) -> bool {
        self.start.is_some()
    }
}

/// Interactive outside-area selection tool (`"select.outside"`).
pub struct SelectOutsideTool {
    selection: SelectionHandle,
    appearance: AppearanceHandle,
    prefs: PrefsHandle,
    select_filter: SelectFilterHandle,
    points: Vec<Point>,
    cursor: Option<Point>,
    dragging: bool,
    modifiers: Modifiers,
}

impl SelectOutsideTool {
    pub fn new(
        selection: SelectionHandle,
        appearance: AppearanceHandle,
        prefs: PrefsHandle,
        select_filter: SelectFilterHandle,
    ) -> Self {
        Self {
            selection,
            appearance,
            prefs,
            select_filter,
            points: Vec::new(),
            cursor: None,
            dragging: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn commit(&mut self, snapshot: &Snapshot) -> ToolStep {
        let pts = std::mem::take(&mut self.points);
        self.cursor = None;
        self.dragging = false;
        if pts.len() < 2 {
            return ToolStep::cancel();
        }
        let op = resolve_op(&self.prefs, self.modifiers);
        let uuids = outside_select_uuids(
            &pts,
            &self.select_filter.get(),
            &self.appearance.get(),
            snapshot,
        );
        apply_uuids(&self.selection, uuids, op);
        ToolStep::finish(Vec::new())
    }
}

impl Tool for SelectOutsideTool {
    fn id(&self) -> &str {
        "select.outside"
    }

    fn title(&self) -> &str {
        "Select Outside Area"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown { point, button: MouseButton::Left, modifiers } => {
                self.points = vec![*point];
                self.cursor = Some(*point);
                self.dragging = true;
                self.modifiers = *modifiers;
                ToolStep::cont()
            }
            Input::PointerMove { point, modifiers } => {
                self.cursor = Some(*point);
                if self.dragging {
                    self.modifiers = *modifiers;
                    if self.points.len() == 1 {
                        self.points.push(*point);
                    } else if let Some(last) = self.points.last_mut() {
                        *last = *point;
                    }
                }
                ToolStep::cont()
            }
            Input::PointerUp { point, button: MouseButton::Left, modifiers } if self.dragging => {
                self.modifiers = *modifiers;
                if self.points.len() == 1 {
                    self.points.push(*point);
                } else if let Some(last) = self.points.last_mut() {
                    *last = *point;
                }
                self.commit(snapshot)
            }
            Input::Point(point) => {
                self.dragging = false;
                if self.points.last() != Some(point) {
                    self.points.push(*point);
                }
                self.cursor = Some(*point);
                ToolStep::cont()
            }
            Input::Key { key: Key::Enter, modifiers } if self.points.len() >= 2 => {
                self.modifiers = *modifiers;
                self.commit(snapshot)
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        if self.dragging && self.points.len() == 2 {
            ov.push(OverlayPrimitive::DashedRect {
                a: self.points[0],
                b: self.points[1],
                color: OUTSIDE_PREVIEW_COLOR,
            });
            return ov;
        }
        let mut pts = self.points.clone();
        if !self.dragging
            && let Some(c) = self.cursor
            && pts.last() != Some(&c)
        {
            pts.push(c);
        }
        if pts.len() == 2 {
            ov.push(OverlayPrimitive::DashedRect {
                a: pts[0],
                b: pts[1],
                color: OUTSIDE_PREVIEW_COLOR,
            });
        } else if pts.len() >= 3 {
            ov.push(OverlayPrimitive::Polyline {
                points: pts,
                closed: true,
                width_nm: 0,
                color: OUTSIDE_PREVIEW_COLOR,
            });
        }
        ov
    }

    fn cancel(&mut self) -> ToolStep {
        if !self.points.is_empty() || self.dragging {
            self.points.clear();
            self.cursor = None;
            self.dragging = false;
            ToolStep::cont()
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.commit(snapshot)
    }

    fn operation_in_progress(&self) -> bool {
        self.dragging || !self.points.is_empty()
    }
}

fn parse_points(raw: &str, min_points: usize) -> Result<Vec<Point>, String> {
    let mut pts = Vec::new();
    for tok in raw.split_whitespace() {
        let (xs, ys) = tok
            .split_once(',')
            .ok_or_else(|| format!("expected 'x,y' point in mm, got '{tok}'"))?;
        let x: f64 = xs
            .trim()
            .parse()
            .map_err(|_| format!("invalid x coordinate '{xs}'"))?;
        let y: f64 = ys
            .trim()
            .parse()
            .map_err(|_| format!("invalid y coordinate '{ys}'"))?;
        pts.push(Point::mm(x, y));
    }
    if pts.len() < min_points {
        return Err(format!(
            "expected at least {min_points} 'x,y' points in mm, got {}",
            pts.len()
        ));
    }
    Ok(pts)
}

fn parse_mode(raw: Option<&str>) -> Result<SelectionOp, String> {
    match raw.unwrap_or("replace").trim().to_ascii_lowercase().as_str() {
        "" | "replace" => Ok(SelectionOp::Replace),
        "add" => Ok(SelectionOp::Add),
        "remove" => Ok(SelectionOp::Remove),
        "toggle" => Ok(SelectionOp::Toggle),
        other => Err(format!(
            "unknown selection mode '{other}' (expected replace, add, remove, or toggle)"
        )),
    }
}

fn select_shape_spec(
    id: &str,
    title: &str,
    description: &str,
    keywords: &[&str],
    menu: &str,
    points_doc: &str,
    example: &str,
) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = keywords.iter().map(|k| (*k).into()).collect();
    s.menu = Some(menu.into());
    s.params = vec![
        ParamSpec::required("points", ParamType::PointList)
            .rest()
            .doc(points_doc),
        ParamSpec::optional("mode", ParamType::Text, Value::Text("replace".into()))
            .doc("Selection operation: replace, add, remove, or toggle."),
    ];
    s.example = Some(example.into());
    s.read_only = true;
    s
}

/// Register `select.lasso`, `select.line`, and `select.outside` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let select_filter = r.select_filter();
    let appearance = r.appearance();
    r.register(
        select_shape_spec(
            "select.lasso",
            "Lasso Select",
            "Select objects enclosed by a freehand polygon.",
            &["lasso", "polygon", "select", "enclose"],
            "Edit/Select/Lasso",
            "Lasso polygon [[x, y], ...] or 'x,y x,y ...' in mm (at least 3 points).",
            "select.lasso 100,100 130,100 130,130 100,130",
        ),
        Box::new(move |e: &mut Engine, p| {
            let pts = match parse_points(p.str("points").unwrap_or_default(), 3) {
                Ok(v) => v,
                Err(err) => return Reply::error(format!("select.lasso: {err}")),
            };
            let op = match parse_mode(p.str("mode")) {
                Ok(v) => v,
                Err(err) => return Reply::error(format!("select.lasso: {err}")),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.lasso: {}", err.0)),
            };
            let uuids = lasso_select_uuids(
                &pts,
                &select_filter.get(),
                &appearance.get(),
                &snap,
            );
            apply_uuids(&selection, uuids, op);
            let n = selection.len();
            Reply::text(format!("selected {n} items"))
        }),
    )?;

    let selection = r.selection();
    let select_filter = r.select_filter();
    let appearance = r.appearance();
    r.register(
        select_shape_spec(
            "select.line",
            "Select by Line",
            "Select objects crossed by a drawn line or polyline.",
            &["line", "touching", "cross", "select"],
            "Edit/Select/Touching line",
            "Line endpoints or polyline [[x, y], ...] or 'x,y x,y ...' in mm (at least 2 points).",
            "select.line 100,100 130,130",
        ),
        Box::new(move |e: &mut Engine, p| {
            let pts = match parse_points(p.str("points").unwrap_or_default(), 2) {
                Ok(v) => v,
                Err(err) => return Reply::error(format!("select.line: {err}")),
            };
            let op = match parse_mode(p.str("mode")) {
                Ok(v) => v,
                Err(err) => return Reply::error(format!("select.line: {err}")),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.line: {}", err.0)),
            };
            let uuids = line_select_uuids(
                &pts,
                &select_filter.get(),
                &appearance.get(),
                &snap,
            );
            apply_uuids(&selection, uuids, op);
            let n = selection.len();
            Reply::text(format!("selected {n} items"))
        }),
    )?;

    let selection = r.selection();
    let select_filter = r.select_filter();
    let appearance = r.appearance();
    r.register(
        select_shape_spec(
            "select.outside",
            "Select Outside Area",
            "Select objects outside a drawn rectangle or polygon area.",
            &["outside", "area", "invert", "select"],
            "Edit/Select/Outside area",
            "Area corners (2 points for rectangle) or polygon [[x, y], ...] in mm (at least 2 points).",
            "select.outside 100,100 130,130",
        ),
        Box::new(move |e: &mut Engine, p| {
            let pts = match parse_points(p.str("points").unwrap_or_default(), 2) {
                Ok(v) => v,
                Err(err) => return Reply::error(format!("select.outside: {err}")),
            };
            let op = match parse_mode(p.str("mode")) {
                Ok(v) => v,
                Err(err) => return Reply::error(format!("select.outside: {err}")),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.outside: {}", err.0)),
            };
            let uuids = outside_select_uuids(
                &pts,
                &select_filter.get(),
                &appearance.get(),
                &snap,
            );
            apply_uuids(&selection, uuids, op);
            let n = selection.len();
            Reply::text(format!("selected {n} items"))
        }),
    )?;

    Ok(())
}
