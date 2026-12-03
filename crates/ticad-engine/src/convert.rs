//! Conversion between closed graphics, copper zones, and rule areas
//! (`convert.to_zone`, `convert.to_rule_area`, `convert.to_graphics`, T2.431).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, Op};
use ticad_geom::poly::ring_area;
use ticad_geom::prim::{ArcC, P};
use ticad_model::board::{
    Board, Graphic, GraphicGeom, Keepout, NetId, Shape, Zone, ZoneConnection,
};
use ticad_model::layer::LayerSet;
use ticad_model::units::{Nm, Point};
use ticad_model::{Item, ItemKind};

use crate::structure::ZoneSettings;
use crate::{Engine, EngineError, R};

/// Maximum chord sagitta (mm) when approximating circles or arcs into zone/rule-area polygons.
pub const ARC_APPROX_TOLERANCE_MM: f64 = 0.01;
const ARC_APPROX_TOLERANCE_NM: f64 = ARC_APPROX_TOLERANCE_MM * 1_000_000.0;
const CHAIN_EPS_NM: f64 = 10_000.0;

enum SourceItem {
    Graphic(String),
    Zone(String),
}

impl SourceItem {
    fn into_remove_op(self) -> Op {
        match self {
            SourceItem::Graphic(u) => Op::Remove(ItemRef::new(ItemKind::Graphic, u)),
            SourceItem::Zone(u) => Op::Remove(ItemRef::new(ItemKind::Zone, u)),
        }
    }
}

struct OpenPrim {
    a: Point,
    b: Point,
    mid: Option<Point>,
}

struct ExtractedOutlines {
    /// Each entry is `(outer_ring, holes...)`.
    outlines: Vec<Vec<Vec<Point>>>,
    sources: Vec<SourceItem>,
    approximated_arcs: bool,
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

fn round_point(p: P) -> Point {
    Point { x: p.x.round() as Nm, y: p.y.round() as Nm }
}

fn adaptive_steps_for_angle(radius_nm: f64, sweep_rad: f64, min_steps: usize) -> usize {
    if radius_nm <= ARC_APPROX_TOLERANCE_NM || sweep_rad.abs() <= 1e-9 {
        return min_steps;
    }
    let ratio = (1.0 - ARC_APPROX_TOLERANCE_NM / radius_nm).clamp(-1.0, 1.0);
    let max_half_step = ratio.acos().max(1e-4);
    let needed = (sweep_rad.abs() / (2.0 * max_half_step)).ceil() as usize;
    needed.clamp(min_steps, 512)
}

fn sample_circle(center: Point, radius: Nm) -> Vec<Point> {
    let r = radius as f64;
    let steps = adaptive_steps_for_angle(r, std::f64::consts::TAU, 32);
    (0..steps)
        .map(|i| {
            let ang = (i as f64) * std::f64::consts::TAU / (steps as f64);
            Point {
                x: (center.x as f64 + r * ang.cos()).round() as Nm,
                y: (center.y as f64 + r * ang.sin()).round() as Nm,
            }
        })
        .collect()
}

fn sample_arc(start: Point, mid: Point, end: Point) -> Vec<Point> {
    let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) else {
        return vec![start, end];
    };
    let steps = adaptive_steps_for_angle(arc.r, arc.sweep, 8);
    let mut pts = Vec::with_capacity(steps + 1);
    pts.push(start);
    for i in 1..steps {
        pts.push(round_point(arc.point(i as f64 / steps as f64)));
    }
    pts.push(end);
    pts
}

fn ring_area_pts(pts: &[Point]) -> f64 {
    let ps: Vec<P> = pts.iter().map(|&p| P::from(p)).collect();
    ring_area(&ps)
}

fn chain_open_prims(prims: Vec<OpenPrim>) -> R<(Vec<Vec<Vec<Point>>>, bool)> {
    if prims.is_empty() {
        return Ok((Vec::new(), false));
    }

    let mut grid: BTreeMap<(i64, i64), Vec<(usize, usize)>> = BTreeMap::new();
    for (i, p) in prims.iter().enumerate() {
        grid.entry(cell_pt(p.a)).or_default().push((i, 0));
        grid.entry(cell_pt(p.b)).or_default().push((i, 1));
    }

    let end_of = |i: usize, e: usize| if e == 0 { prims[i].a } else { prims[i].b };

    // Verify every endpoint connects to at least one other primitive within CHAIN_EPS_NM.
    let mut neighbors: Vec<[Vec<(usize, usize)>; 2]> = vec![[Vec::new(), Vec::new()]; prims.len()];
    for (i, nb) in neighbors.iter_mut().enumerate() {
        for (e, slot) in nb.iter_mut().enumerate() {
            let pt = end_of(i, e);
            let (cx, cy) = cell_pt(pt);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(bucket) = grid.get(&(cx + dx, cy + dy)) {
                        for &(j, ej) in bucket {
                            if j != i && close_pts(pt, end_of(j, ej)) {
                                slot.push((j, ej));
                            }
                        }
                    }
                }
            }
            if slot.is_empty() {
                return Err(EngineError(format!(
                    "open shape at ({:.3}, {:.3}) mm",
                    pt.x as f64 / 1e6,
                    pt.y as f64 / 1e6
                )));
            }
        }
    }

    let mut used = vec![false; prims.len()];
    let mut outlines = Vec::new();
    let mut approximated_arcs = false;

    for start in 0..prims.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut ring = Vec::new();
        if let Some(mid) = prims[start].mid {
            approximated_arcs = true;
            let s = sample_arc(prims[start].a, mid, prims[start].b);
            ring.extend_from_slice(&s[..s.len() - 1]);
        } else {
            ring.push(prims[start].a);
        }

        let start_pt = prims[start].a;
        let mut cur = start;
        let mut cur_exit = 1usize;

        loop {
            let cur_pt = end_of(cur, cur_exit);
            if ring.len() >= 3 && close_pts(cur_pt, start_pt) {
                break;
            }
            let next = neighbors[cur][cur_exit]
                .iter()
                .copied()
                .find(|&(j, _)| !used[j]);
            let Some((j, ej)) = next else {
                return Err(EngineError(format!(
                    "open shape at ({:.3}, {:.3}) mm",
                    cur_pt.x as f64 / 1e6,
                    cur_pt.y as f64 / 1e6
                )));
            };
            used[j] = true;
            let next_exit = 1 - ej;
            if let Some(mid) = prims[j].mid {
                approximated_arcs = true;
                let (a, b) = if ej == 0 {
                    (prims[j].a, prims[j].b)
                } else {
                    (prims[j].b, prims[j].a)
                };
                let s = sample_arc(a, mid, b);
                ring.extend_from_slice(&s[..s.len() - 1]);
            } else {
                ring.push(end_of(j, ej));
            }
            cur = j;
            cur_exit = next_exit;
        }

        if ring.len() < 3 || ring_area_pts(&ring).abs() <= 1.0 {
            return Err(EngineError(format!(
                "open or degenerate shape near ({:.3}, {:.3}) mm",
                start_pt.x as f64 / 1e6,
                start_pt.y as f64 / 1e6
            )));
        }
        outlines.push(vec![ring]);
    }

    Ok((outlines, approximated_arcs))
}

fn extract_outlines(board: &Board, uuids: &[String]) -> R<ExtractedOutlines> {
    let mut seen = HashSet::new();
    let mut ordered = Vec::with_capacity(uuids.len());
    for u in uuids {
        if seen.insert(u.as_str()) {
            ordered.push(u.as_str());
        }
    }
    if ordered.is_empty() {
        return Err(EngineError(
            "select one or more closed graphics, zones, or rule areas".into(),
        ));
    }

    let mut outlines = Vec::new();
    let mut sources = Vec::new();
    let mut open_prims = Vec::new();
    let mut approximated_arcs = false;

    for uuid in ordered {
        if let Some(g) = board.graphics.iter().find(|g| g.uuid == uuid) {
            sources.push(SourceItem::Graphic(g.uuid.clone()));
            match &g.geom {
                GraphicGeom::Simple(Shape::Rect { a, b }) => {
                    if a.x == b.x || a.y == b.y {
                        return Err(EngineError(format!(
                            "rectangle '{uuid}' has zero area at ({:.3}, {:.3}) mm",
                            a.x as f64 / 1e6,
                            a.y as f64 / 1e6
                        )));
                    }
                    outlines.push(vec![vec![
                        *a,
                        Point::new(b.x, a.y),
                        *b,
                        Point::new(a.x, b.y),
                    ]]);
                }
                GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                    if *radius <= 0 {
                        return Err(EngineError(format!(
                            "circle '{uuid}' must have positive radius"
                        )));
                    }
                    approximated_arcs = true;
                    outlines.push(vec![sample_circle(*center, *radius)]);
                }
                GraphicGeom::Poly(pts) => {
                    let mut ring = pts.clone();
                    if ring.len() >= 2 && ring.first() == ring.last() {
                        ring.pop();
                    }
                    if ring.len() < 3 || ring_area_pts(&ring).abs() <= 1.0 {
                        return Err(EngineError(format!(
                            "polygon '{uuid}' must have at least 3 distinct points and non-zero area"
                        )));
                    }
                    outlines.push(vec![ring]);
                }
                GraphicGeom::Simple(Shape::Segment { a, b }) => {
                    if !close_pts(*a, *b) {
                        open_prims.push(OpenPrim { a: *a, b: *b, mid: None });
                    }
                }
                GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                    open_prims.push(OpenPrim { a: *start, b: *end, mid: Some(*mid) });
                }
                GraphicGeom::Text { .. } => {
                    return Err(EngineError(format!(
                        "text graphic '{uuid}' cannot be converted to a zone or rule area"
                    )));
                }
            }
        } else if let Some(z) = board.zones.iter().find(|z| z.uuid == uuid) {
            if z.outline.is_empty() || z.outline[0].len() < 3 {
                return Err(EngineError(format!(
                    "zone or rule area '{uuid}' has an empty outline"
                )));
            }
            sources.push(SourceItem::Zone(z.uuid.clone()));
            outlines.push(z.outline.clone());
        } else {
            return Err(EngineError(format!("item '{uuid}' not found")));
        }
    }

    let (chained, chained_arcs) = chain_open_prims(open_prims)?;
    approximated_arcs |= chained_arcs;
    outlines.extend(chained);

    if outlines.is_empty() {
        return Err(EngineError("no closed shapes found to convert".into()));
    }

    Ok(ExtractedOutlines { outlines, sources, approximated_arcs })
}

fn resolve_layers(e: &Engine, layers: &[String], copper_only: bool) -> R<LayerSet> {
    if layers.is_empty() {
        return Err(EngineError("give at least one layer".into()));
    }
    let b = e.board()?;
    let mut set = LayerSet::EMPTY;
    for name in layers {
        let id = e.layer(name)?;
        if copper_only && !b.copper_stack().contains(&id) {
            return Err(EngineError(format!("{name} is not a copper layer")));
        }
        set.insert(id);
    }
    Ok(set)
}

fn arc_note(approximated: bool) -> String {
    if approximated {
        format!(" (arcs/circles approximated within {ARC_APPROX_TOLERANCE_MM:.2} mm)")
    } else {
        String::new()
    }
}

impl Engine {
    /// Convert selected closed graphics (or rule areas) into filled copper zones on `net` and `layers`.
    pub fn convert_to_zone(
        &mut self,
        uuids: &[String],
        net: &str,
        layers: &[String],
        keep_source: bool,
    ) -> R<String> {
        let b = self.board()?;
        let net_id = b.net(net).ok_or_else(|| {
            EngineError(format!(
                "no net '{net}' on the board (import the netlist first)"
            ))
        })?;
        let layer_set = resolve_layers(self, layers, true)?;
        let extracted = extract_outlines(b, uuids)?;
        let count = extracted.outlines.len();
        let zone_defaults = b.zone_defaults;
        let fill_style = ticad_model::defaults::ZoneFillStyle::from_defaults(&zone_defaults);
        let mut fill_styles = b.zone_fill_styles.clone();
        let mut styles_changed = false;

        let mut ops = Vec::with_capacity(count + extracted.sources.len() + 1);
        for outline in extracted.outlines {
            let uuid = new_uuid();
            let mut zone = Zone {
                net: net_id,
                layers: layer_set,
                name: String::new(),
                priority: 0,
                outline,
                fills: Arc::new(Vec::new()),
                clearance: zone_defaults.clearance,
                min_thickness: zone_defaults.min_width,
                thermal_gap: zone_defaults.thermal_gap,
                thermal_bridge_width: zone_defaults.thermal_bridge_width,
                keepout: None,
                pad_connection: zone_defaults.pad_connection,
                island_removal: 0,
                min_island_area: 0.0,
                filled: true,
                teardrop: false,
                smoothing: None,
                uuid: uuid.clone(),
            };
            crate::setup::zone_defaults::apply_defaults_to_new_zone(&zone_defaults, &mut zone);
            if fill_style.fill_mode == ticad_model::defaults::ZoneFillMode::Hatch
                || fill_style != ticad_model::defaults::ZoneFillStyle::default()
            {
                fill_styles.insert(uuid, fill_style);
                styles_changed = true;
            }
            ops.push(Op::Add(Item::Zone(zone)));
        }
        if styles_changed {
            ops.push(Op::SetBoardPart(ticad_core::ops::BoardPart::ZoneFillStyles(fill_styles)));
        }
        if !keep_source {
            for src in extracted.sources {
                ops.push(src.into_remove_op());
            }
        }

        let (all_ops, fill_msg) = self.with_zone_fills(ops, true)?;
        self.s_mut()?.apply(all_ops).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.route = None;
        self.invalidate_drc();

        let note = arc_note(extracted.approximated_arcs);
        Ok(format!(
            "converted to {count} zone(s) [{net}] on {}; {fill_msg}{note}. One undo step.",
            layers.join(", ")
        ))
    }

    /// Convert selected closed graphics (or zones) into rule areas on `layers` with `settings`.
    pub fn convert_to_rule_area(
        &mut self,
        uuids: &[String],
        layers: &[String],
        settings: &ZoneSettings,
        keep_source: bool,
    ) -> R<String> {
        let layer_set = resolve_layers(self, layers, false)?;
        let b = self.board()?;
        let extracted = extract_outlines(b, uuids)?;
        let count = extracted.outlines.len();

        let keepout = Keepout {
            tracks: !settings.allow_tracks.unwrap_or(false),
            vias: !settings.allow_vias.unwrap_or(false),
            pads: !settings.allow_pads.unwrap_or(true),
            copperpour: !settings.allow_pour.unwrap_or(false),
            footprints: !settings.allow_footprints.unwrap_or(true),
            keep_in: None,
            height: None,
        };

        let mut ops = Vec::with_capacity(count + extracted.sources.len());
        for outline in extracted.outlines {
            let zone = Zone {
                net: NetId::NONE,
                layers: layer_set,
                name: settings.name.clone().unwrap_or_default(),
                priority: settings.priority.unwrap_or(0),
                outline,
                fills: Arc::new(Vec::new()),
                clearance: 0,
                min_thickness: 250_000,
                thermal_gap: 500_000,
                thermal_bridge_width: 500_000,
                keepout: Some(keepout.clone()),
                pad_connection: ZoneConnection::Thermal,
                island_removal: 0,
                min_island_area: 0.0,
                filled: false,
                teardrop: false,
                smoothing: None,
                uuid: new_uuid(),
            };
            ops.push(Op::Add(Item::Zone(zone)));
        }
        if !keep_source {
            for src in extracted.sources {
                ops.push(src.into_remove_op());
            }
        }

        self.s_mut()?.apply(ops).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.route = None;
        self.invalidate_drc();

        let note = arc_note(extracted.approximated_arcs);
        Ok(format!(
            "converted to {count} rule area(s) on {}{note}. One undo step.",
            layers.join(", ")
        ))
    }

    /// Convert selected zones or rule areas back into closed polygon graphics on `layer`.
    pub fn convert_to_graphics(
        &mut self,
        uuids: &[String],
        layer: &str,
        keep_source: bool,
    ) -> R<String> {
        let layer_id = self.layer(layer)?;
        let b = self.board()?;

        let mut seen = HashSet::new();
        let mut ordered = Vec::with_capacity(uuids.len());
        for u in uuids {
            if seen.insert(u.as_str()) {
                ordered.push(u.as_str());
            }
        }
        if ordered.is_empty() {
            return Err(EngineError("select one or more zones or rule areas".into()));
        }

        let mut ops = Vec::new();
        let mut shape_count = 0usize;
        for uuid in ordered {
            let z = b
                .zones
                .iter()
                .find(|z| z.uuid == uuid)
                .ok_or_else(|| EngineError(format!("zone or rule area '{uuid}' not found")))?;
            for ring in &z.outline {
                let g = Graphic {
                    geom: GraphicGeom::Poly(ring.clone()),
                    layer: layer_id,
                    width: 100_000,
                    filled: false,
                    net: NetId::NONE,
                    uuid: new_uuid(),
                };
                ops.push(Op::Add(Item::Graphic(g)));
                shape_count += 1;
            }
            if !keep_source {
                ops.push(Op::Remove(ItemRef::new(ItemKind::Zone, z.uuid.clone())));
            }
        }

        self.s_mut()?.apply(ops).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.route = None;
        self.invalidate_drc();

        Ok(format!(
            "converted to {shape_count} closed graphic(s) on {layer}. One undo step."
        ))
    }
}
