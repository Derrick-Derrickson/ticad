//! Online DRC mode (`block`, `highlight`, `ignore`) and bounded single-edit check
//! for interactive routing, moving, and placement (REQ_RUL_172, ARCH_UI_006, ARCH_DRC_001, UIG-059).

use std::sync::{Arc, Mutex};

use ticad_core::Snapshot;
use ticad_drc::{describe, edge_prims, fmt_mm_readout, DRC_EPSILON};
use ticad_engine::Reply;
use ticad_geom::index::{pad_prims, track_prims, via_layers};
use ticad_geom::prim::{gap, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::{
    Board, Footprint, LayerId, LayerSet, NetId, Nm, PadKind, PadShape, Point, Rect, TrackGeom,
};
use ticad_rules::{Resolver, Subject};

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::state::RuleMode;

/// Shared, switchable per-session handle for the active online DRC mode.
#[derive(Clone, Debug, Default)]
pub struct OnlineDrcHandle(Arc<Mutex<RuleMode>>);

impl OnlineDrcHandle {
    pub fn get(&self) -> RuleMode {
        *self.0.lock().unwrap()
    }

    pub fn set(&self, mode: RuleMode) {
        *self.0.lock().unwrap() = mode;
    }
}

/// Interactive edit step checked before a tool confirms a route, move, or placement.
#[derive(Clone, Debug, PartialEq)]
pub enum EditStep {
    /// A proposed copper track segment.
    RouteTrack {
        net: NetId,
        layer: LayerId,
        start: Point,
        end: Point,
        width: Nm,
    },
    /// A proposed via.
    RouteVia {
        net: NetId,
        pos: Point,
        size: Nm,
        drill: Nm,
        layers: LayerSet,
    },
    /// Moving existing board items by `delta`.
    Move {
        items: Vec<ItemRef>,
        delta: Point,
    },
    /// Placing a footprint at its configured position and orientation.
    PlaceFootprint {
        footprint: Box<Footprint>,
    },
    /// General single-primitive check on `layers`, ignoring `ignore` items.
    Custom {
        net: NetId,
        prim: Prim,
        layers: Vec<LayerId>,
        is_via: bool,
        ignore: Vec<ItemRef>,
    },
}

/// A single design-rule violation found by [`check_step`].
#[derive(Clone, Debug, PartialEq)]
pub struct StepViolation {
    pub item: Option<ItemRef>,
    pub rule: String,
    pub what: String,
    pub required: Nm,
    pub actual: Nm,
    pub at: Point,
}

impl StepViolation {
    /// Deficit in nanometres (`required - actual`, or `1` for zero-clearance keepouts).
    fn deficit(&self) -> i64 {
        (self.required - self.actual).max(1)
    }

    /// One-line cursor reason giving the rule, required value, and actual value (UIG-059).
    pub fn format_reason(&self) -> String {
        if self.required > 0 {
            format!(
                "{}: {} (required {}, actual {})",
                self.rule,
                self.what,
                fmt_mm_readout(self.required),
                fmt_mm_readout(self.actual)
            )
        } else {
            format!("{}: {}", self.rule, self.what)
        }
    }
}

/// Result of [`check_step`] under the active [`RuleMode`].
#[derive(Clone, Debug, PartialEq)]
pub enum StepOutcome {
    /// Step is allowed cleanly (no violations, or mode is `Ignore`).
    Allow,
    /// Step is allowed with violations to highlight on the canvas (`Highlight` mode).
    AllowWithViolations { violations: Vec<StepViolation> },
    /// Step is rejected with the worst blocking item and optional furthest legal point (`Block` mode).
    Reject {
        blocker: StepViolation,
        furthest: Option<Point>,
    },
}

/// Check a single interactive edit `step` against `snapshot` under `mode`.
///
/// Uses the snapshot's [`CopperIndex`] for bounded spatial queries when available (UIG-107).
/// When `snapshot.index()` is `None` (for example right after an edit before a new index is
/// published), it falls back to a bounded scan limited to the step's inflated bounding box
/// over tracks, vias, and pads so `Block` and `Highlight` modes never fail open.
pub fn check_step(mode: RuleMode, step: &EditStep, snapshot: &Snapshot) -> StepOutcome {
    if mode == RuleMode::Ignore {
        return StepOutcome::Allow;
    }

    let board = &snapshot.board;
    let cfg = ticad_drc::DrcConfig::from_board(board);
    let idx_arc = snapshot.index();
    let idx: Option<&CopperIndex> = idx_arc.map(|v| &**v);
    let mut res = Resolver::new_for_mode(board, true);
    let max_clear = res.max_clearance(board) + 1_000_000;
    let edges = if cfg.is_enabled("copper_edge_clearance", ticad_drc::DrcMode::Online) {
        edge_prims(board)
    } else {
        Vec::new()
    };
    let mut violations = Vec::new();

    match step {
        EditStep::RouteTrack {
            net,
            layer,
            start,
            end,
            width,
        } => {
            let prim = Prim::cap(*start, *end, *width / 2);
            check_prim(
                board,
                idx,
                &mut res,
                max_clear,
                &edges,
                *net,
                &prim,
                &[*layer],
                false,
                &[],
                &mut violations,
            );
        }
        EditStep::RouteVia {
            net,
            pos,
            size,
            drill: _,
            layers,
        } => {
            let prim = Prim::cap(*pos, *pos, *size / 2);
            let layer_vec: Vec<LayerId> = layers.iter().collect();
            check_prim(
                board,
                idx,
                &mut res,
                max_clear,
                &edges,
                *net,
                &prim,
                &layer_vec,
                true,
                &[],
                &mut violations,
            );
        }
        EditStep::Move { items, delta } => {
            check_move(
                board,
                idx,
                &mut res,
                max_clear,
                &edges,
                items,
                *delta,
                &mut violations,
            );
        }
        EditStep::PlaceFootprint { footprint } => {
            for pad in &footprint.pads {
                let layers: Vec<LayerId> = pad.layers.iter().collect();
                for prim in pad_prims(pad) {
                    check_prim(
                        board,
                        idx,
                        &mut res,
                        max_clear,
                        &edges,
                        pad.net,
                        &prim,
                        &layers,
                        false,
                        &[],
                        &mut violations,
                    );
                }
            }
        }
        EditStep::Custom {
            net,
            prim,
            layers,
            is_via,
            ignore,
        } => {
            check_prim(
                board,
                idx,
                &mut res,
                max_clear,
                &edges,
                *net,
                prim,
                layers,
                *is_via,
                ignore,
                &mut violations,
            );
        }
    }

    let copper_on = cfg.is_enabled("copper_clearance", ticad_drc::DrcMode::Online);
    violations.retain(|v| {
        (copper_on || !matches!(v.rule.as_str(), "clearance" | "shorting_items"))
            && cfg.is_enabled(&v.rule, ticad_drc::DrcMode::Online)
            && !board.rules.ignored.iter().any(|k| k == &v.rule)
            && board
                .rules
                .rule_severities
                .get(&v.rule)
                .and_then(|s| ticad_drc::config::parse_severity(s))
                != Some(ticad_drc::Severity::Ignore)
    });

    if violations.is_empty() {
        return StepOutcome::Allow;
    }

    match mode {
        RuleMode::Ignore => StepOutcome::Allow,
        RuleMode::Highlight => StepOutcome::AllowWithViolations { violations },
        RuleMode::Block => {
            let blocker = violations
                .into_iter()
                .max_by_key(StepViolation::deficit)
                .expect("violations non-empty");
            let furthest = match step {
                EditStep::RouteTrack {
                    net,
                    layer,
                    start,
                    end,
                    width,
                } => Some(furthest_legal_point(
                    board,
                    idx,
                    &mut res,
                    max_clear,
                    &edges,
                    *net,
                    *layer,
                    *start,
                    *end,
                    *width,
                )),
                _ => None,
            };
            StepOutcome::Reject { blocker, furthest }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_prim(
    b: &Board,
    idx: Option<&CopperIndex>,
    res: &mut Resolver,
    max_clear: Nm,
    edges: &[Prim],
    net: NetId,
    prim: &Prim,
    layers: &[LayerId],
    is_via: bool,
    ignore: &[ItemRef],
    out: &mut Vec<StepViolation>,
) {
    if layers.is_empty() {
        return;
    }
    let bb = prim.bbox();
    let search_bb = bb.inflate(max_clear);
    let me_item = if is_via {
        ItemRef::Via(u32::MAX)
    } else {
        ItemRef::Track(u32::MAX)
    };
    let me_subj = Subject {
        item: me_item,
        net,
        prims: std::slice::from_ref(prim),
    };

    if let Some(idx) = idx {
        let cands: Vec<u32> = layers
            .iter()
            .flat_map(|&l| idx.query_items(l, &search_bb))
            .collect();
        res.prime_items(b, idx, &cands);

        for &l in layers {
            for j in idx.query_items(l, &search_bb) {
                let it = &idx.items[j as usize];
                if ignore.contains(&it.item) {
                    continue;
                }
                if it.has_net(net) && !it.hole_only {
                    continue;
                }
                if it.fill.is_some() {
                    continue;
                }
                let them = Subject {
                    item: it.item,
                    net: it.net,
                    prims: &it.prims,
                };
                let req = if it.hole_only {
                    res.hole_clearance(b, me_subj, is_via, them, true, Some(l))
                } else {
                    res.clearance(b, me_subj, them, Some(l))
                };
                let g = idx.gap_prims_item(std::slice::from_ref(prim), l, j, req as f64);
                push_clearance_violation(b, l, it.item, it.bbox.center(), req, g, out);
            }
        }
    } else {
        let cands = collect_unindexed_candidates(b, &search_bb, layers, net, ignore);
        let subs: Vec<Subject<'_>> = cands
            .iter()
            .map(|c| Subject {
                item: c.item,
                net: c.net,
                prims: &c.prims,
            })
            .collect();
        res.prime_areas(b, &subs);

        for &l in layers {
            for c in &cands {
                if !c.layers.contains(l) {
                    continue;
                }
                let them = Subject {
                    item: c.item,
                    net: c.net,
                    prims: &c.prims,
                };
                let req = res.clearance(b, me_subj, them, Some(l));
                let g = c
                    .prims
                    .iter()
                    .map(|q| gap(prim, q))
                    .fold(f64::INFINITY, f64::min);
                push_clearance_violation(b, l, c.item, c.bbox.center(), req, g, out);
            }
        }
    }

    for &l in layers {
        for z in &b.zones {
            let Some(k) = &z.keepout else { continue };
            if !z.layers.contains(l) || !(if is_via { k.vias } else { k.tracks }) {
                continue;
            }
            for ring in &z.outline {
                let poly = Prim::Poly {
                    pts: ring.iter().map(|p| P::from(*p)).collect(),
                };
                if gap(prim, &poly) <= 0.0 {
                    let kind = if is_via { "vias" } else { "tracks" };
                    out.push(StepViolation {
                        item: None,
                        rule: "keepout".into(),
                        what: format!("rule area '{}' on {l} (no {kind} allowed)", z.name),
                        required: 0,
                        actual: 0,
                        at: ring[0],
                    });
                }
            }
        }
    }

    let edge_req = res.edge_clearance(b, me_item, false);
    for e in edges {
        let g = gap(prim, e);
        if g < edge_req as f64 - DRC_EPSILON {
            let a = e.anchor();
            out.push(StepViolation {
                item: None,
                rule: "copper_edge_clearance".into(),
                what: "board edge (Edge.Cuts)".into(),
                required: edge_req,
                actual: g.max(0.0) as Nm,
                at: Point::new(a.x as i64, a.y as i64),
            });
        }
    }
}

struct UnindexedCandidate {
    item: ItemRef,
    net: NetId,
    layers: LayerSet,
    prims: Vec<Prim>,
    bbox: Rect,
}

fn prims_bbox(prims: &[Prim]) -> Rect {
    prims
        .iter()
        .map(|p| p.bbox())
        .fold(Rect::EMPTY, |acc, r| acc.union(&r))
}

fn collect_unindexed_candidates(
    b: &Board,
    search_bb: &Rect,
    layers: &[LayerId],
    net: NetId,
    ignore: &[ItemRef],
) -> Vec<UnindexedCandidate> {
    let mut out = Vec::new();
    let same_net = |item_net: NetId| !net.is_none() && item_net == net;

    for (i, t) in b.tracks.iter().enumerate() {
        if !layers.contains(&t.layer) || same_net(t.net) {
            continue;
        }
        let item = ItemRef::Track(i as u32);
        if ignore.contains(&item) {
            continue;
        }
        let (prims, bb) = match t.geom {
            TrackGeom::Segment { a, b: end } => {
                let mut r = Rect::EMPTY;
                r.add_point(a);
                r.add_point(end);
                let bb = r.inflate(t.width / 2);
                if !bb.intersects(search_bb) {
                    continue;
                }
                (track_prims(t), bb)
            }
            TrackGeom::Arc { .. } => {
                let prims = track_prims(t);
                let bb = prims_bbox(&prims);
                if !bb.intersects(search_bb) {
                    continue;
                }
                (prims, bb)
            }
        };
        out.push(UnindexedCandidate {
            item,
            net: t.net,
            layers: LayerSet::single(t.layer),
            prims,
            bbox: bb,
        });
    }

    if !b.vias.is_empty() {
        let stack = b.copper_stack();
        for (i, v) in b.vias.iter().enumerate() {
            if same_net(v.net) {
                continue;
            }
            let item = ItemRef::Via(i as u32);
            if ignore.contains(&item) {
                continue;
            }
            let v_layers = via_layers(&stack, v);
            if !layers.iter().any(|&l| v_layers.contains(l)) {
                continue;
            }
            let r = v.size / 2;
            let bb = Rect::from_points(
                Point::new(v.pos.x - r, v.pos.y - r),
                Point::new(v.pos.x + r, v.pos.y + r),
            );
            if !bb.intersects(search_bb) {
                continue;
            }
            out.push(UnindexedCandidate {
                item,
                net: v.net,
                layers: v_layers,
                prims: vec![Prim::cap(v.pos, v.pos, r)],
                bbox: bb,
            });
        }
    }

    if !b.footprints.is_empty() {
        let copper = b.copper_layers();
        for (fi, f) in b.footprints.iter().enumerate() {
            for (pi, p) in f.pads.iter().enumerate() {
                if same_net(p.net)
                    || p.kind == PadKind::NpThruHole
                    || p.kind.is_aperture_only()
                {
                    continue;
                }
                let p_layers = p.layers.intersect(copper);
                if p_layers.is_empty() || !layers.iter().any(|&l| p_layers.contains(l)) {
                    continue;
                }
                let item = ItemRef::Pad {
                    fp: fi as u32,
                    pad: pi as u32,
                };
                if ignore.contains(&item) {
                    continue;
                }
                if !matches!(p.shape, PadShape::Custom { .. }) && !p.padstack.is_per_layer() {
                    let half = p.size.0.abs().max(p.size.1.abs());
                    let approx = Rect::from_points(
                        Point::new(p.pos.x - half, p.pos.y - half),
                        Point::new(p.pos.x + half, p.pos.y + half),
                    );
                    if !approx.intersects(search_bb) {
                        continue;
                    }
                }
                let prims = pad_prims(p);
                let bb = prims_bbox(&prims);
                if !bb.intersects(search_bb) {
                    continue;
                }
                out.push(UnindexedCandidate {
                    item,
                    net: p.net,
                    layers: p_layers,
                    prims,
                    bbox: bb,
                });
            }
        }
    }

    out
}

fn push_clearance_violation(
    b: &Board,
    l: LayerId,
    item: ItemRef,
    at: Point,
    req: Nm,
    g: f64,
    out: &mut Vec<StepViolation>,
) {
    if g < req as f64 - DRC_EPSILON {
        let rule = if g <= 0.0 {
            "shorting_items"
        } else {
            "clearance"
        };
        out.push(StepViolation {
            item: Some(item),
            rule: rule.into(),
            what: format!("{} on {l}", describe(b, item)),
            required: req,
            actual: g.max(0.0) as Nm,
            at,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn check_move(
    b: &Board,
    idx: Option<&CopperIndex>,
    res: &mut Resolver,
    max_clear: Nm,
    edges: &[Prim],
    items: &[ItemRef],
    delta: Point,
    out: &mut Vec<StepViolation>,
) {
    for &item in items {
        match item {
            ItemRef::Track(ti) => {
                if (ti as usize) < b.tracks.len() {
                    let t = &b.tracks[ti as usize];
                    let prim = match t.geom {
                        TrackGeom::Segment { a, b } => {
                            Prim::cap(a + delta, b + delta, t.width / 2)
                        }
                        TrackGeom::Arc { start, mid, end } => {
                            Prim::arc(start + delta, mid + delta, end + delta, t.width / 2)
                        }
                    };
                    check_prim(
                        b,
                        idx,
                        res,
                        max_clear,
                        edges,
                        t.net,
                        &prim,
                        &[t.layer],
                        false,
                        items,
                        out,
                    );
                }
            }
            ItemRef::Via(vi) => {
                if (vi as usize) < b.vias.len() {
                    let v = &b.vias[vi as usize];
                    let prim = Prim::cap(v.pos + delta, v.pos + delta, v.size / 2);
                    let layers = if v.layers.0 == v.layers.1 {
                        vec![v.layers.0]
                    } else {
                        vec![v.layers.0, v.layers.1]
                    };
                    check_prim(
                        b, idx, res, max_clear, edges, v.net, &prim, &layers, true, items, out,
                    );
                }
            }
            ItemRef::Pad { fp, pad } => {
                if (fp as usize) < b.footprints.len()
                    && let Some(p) = b.footprints[fp as usize].pads.get(pad as usize)
                {
                    let mut moved = p.clone();
                    moved.pos = moved.pos + delta;
                    let layers: Vec<LayerId> = moved.layers.iter().collect();
                    for prim in pad_prims(&moved) {
                        check_prim(
                            b,
                            idx,
                            res,
                            max_clear,
                            edges,
                            moved.net,
                            &prim,
                            &layers,
                            false,
                            items,
                            out,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn furthest_legal_point(
    b: &Board,
    idx: Option<&CopperIndex>,
    res: &mut Resolver,
    max_clear: Nm,
    edges: &[Prim],
    net: NetId,
    layer: LayerId,
    start: Point,
    end: Point,
    width: Nm,
) -> Point {
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let dx = (end.x - start.x) as f64;
    let dy = (end.y - start.y) as f64;
    let mut buf = Vec::new();

    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        let pt = Point::new(
            start.x + (dx * mid).round() as i64,
            start.y + (dy * mid).round() as i64,
        );
        let prim = Prim::cap(start, pt, width / 2);
        buf.clear();
        check_prim(
            b, idx, res, max_clear, edges, net, &prim, &[layer], false, &[], &mut buf,
        );
        if buf.is_empty() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Point::new(
        start.x + (dx * lo).round() as i64,
        start.y + (dy * lo).round() as i64,
    )
}

/// Register `drc.online_mode` in `r`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let handle = r.online_drc();
    let mut cmd = CommandSpec::new("drc.online_mode", "Set online DRC mode");
    cmd.description =
        "Set the interactive online DRC enforcement mode (block, highlight, or ignore).".into();
    cmd.keywords = vec![
        "drc".into(),
        "online".into(),
        "rule".into(),
        "block".into(),
        "highlight".into(),
        "ignore".into(),
    ];
    cmd.menu = Some("Tools/Online DRC Mode".into());
    cmd.mcp_name = Some("drc_online_mode".into());
    cmd.example = Some("drc.online_mode block".into());
    cmd.read_only = true;
    cmd.params = vec![ParamSpec::required("mode", ParamType::Text)
        .doc("Online DRC mode: \"block\", \"highlight\", or \"ignore\".")];

    r.register(
        cmd,
        Box::new(move |_, p| {
            let Some(mode_str) = p.str("mode") else {
                return Reply::error("drc.online_mode: missing required parameter 'mode'");
            };
            match RuleMode::parse(mode_str) {
                Ok(mode) => {
                    handle.set(mode);
                    Reply::text(format!("online DRC mode: {}", mode.as_str()))
                }
                Err(e) => Reply::error(format!("drc.online_mode: {e}")),
            }
        }),
    )
}
