//! Teardrop generation and removal (T3.016, REQ_RTE_098, REQ_RTE_099, ARCH_ROUTE_006, ARCH_MODEL_007).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ticad_core::mech_owner::is_owned;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_geom::index::via_layers;
use ticad_geom::prim::{gap, ArcC, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::board::{Board, Pad, PadShape, Zone, ZoneConnection};
use ticad_model::geom::pad_bbox;
use ticad_model::group::Generated;
use ticad_model::{Item, ItemKind, LayerId, LayerSet, NetId, Nm, Point, Track, TrackGeom};
use ticad_rules::{Resolver, Subject};
use ticad_sexpr::Sexpr;

use crate::limits_region::check_permitted_layer;

/// Parameters controlling teardrop generation (REQ_RTE_098).
#[derive(Clone, Debug, PartialEq)]
pub struct TeardropParams {
    /// Target length as a fraction of the pad/via diameter or wider track width.
    pub best_length_ratio: f64,
    /// Maximum teardrop extension length in nanometres.
    pub max_length: Nm,
    /// Target base width as a fraction of the pad/via diameter or wider track width.
    pub best_width_ratio: f64,
    /// Maximum teardrop base width in nanometres.
    pub max_width: Nm,
    /// Whether to use curved (filleted) edges instead of straight edges.
    pub curved_edges: bool,
    /// Minimum ratio `target_size / track_width` required to generate a teardrop.
    /// Junctions below this threshold are suppressed.
    pub size_ratio_threshold: f64,
}

impl Default for TeardropParams {
    fn default() -> Self {
        Self {
            best_length_ratio: 0.5,
            max_length: 1_000_000,
            best_width_ratio: 1.0,
            max_width: 2_000_000,
            curved_edges: false,
            size_ratio_threshold: 1.1,
        }
    }
}

impl TeardropParams {
    /// The parameter nodes stored in a teardrop's generated object, so that it can be
    /// regenerated as it was made.
    fn to_nodes(&self) -> Vec<Sexpr> {
        [
            ("length_ratio", self.best_length_ratio.to_string()),
            ("max_length", self.max_length.to_string()),
            ("width_ratio", self.best_width_ratio.to_string()),
            ("max_width", self.max_width.to_string()),
            ("curved", u8::from(self.curved_edges).to_string()),
            ("min_ratio", self.size_ratio_threshold.to_string()),
        ]
        .into_iter()
        .map(|(name, v)| Sexpr::List(vec![Sexpr::atom(name), Sexpr::atom(v)]))
        .collect()
    }

    /// The parameters stored in `nodes`; a value that is not there keeps its default.
    pub(super) fn from_nodes(nodes: &[Sexpr]) -> Self {
        let mut p = Self::default();
        for n in nodes {
            let Some(v) = n.args().first().and_then(Sexpr::as_str) else {
                continue;
            };
            let num = v.parse::<f64>().ok();
            let len = v.parse::<Nm>().ok();
            if n.is("length_ratio") {
                p.best_length_ratio = num.unwrap_or(p.best_length_ratio);
            } else if n.is("max_length") {
                p.max_length = len.unwrap_or(p.max_length);
            } else if n.is("width_ratio") {
                p.best_width_ratio = num.unwrap_or(p.best_width_ratio);
            } else if n.is("max_width") {
                p.max_width = len.unwrap_or(p.max_width);
            } else if n.is("curved") {
                p.curved_edges = v == "1";
            } else if n.is("min_ratio") {
                p.size_ratio_threshold = num.unwrap_or(p.size_ratio_threshold);
            }
        }
        p
    }
}

/// Scope for teardrop generation or removal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeardropScope {
    Board,
    Selection(Vec<String>),
}

/// A teardrop candidate that was skipped due to region or clearance constraints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeardropSkip {
    pub at: Point,
    pub layer: LayerId,
    pub reason: String,
}

/// Summary of a teardrop generation pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeardropReport {
    pub added: usize,
    pub skipped: Vec<TeardropSkip>,
}

/// Generate teardrops at pad, via, and track-width-change junctions in `scope`.
pub fn teardrops(snapshot: &Snapshot, scope: &TeardropScope, params: &TeardropParams) -> Vec<Op> {
    teardrops_with_report(snapshot, scope, params).0
}

/// Like [`teardrops`], also returning a [`TeardropReport`] with added and skipped counts.
pub fn teardrops_with_report(
    snapshot: &Snapshot,
    scope: &TeardropScope,
    params: &TeardropParams,
) -> (Vec<Op>, TeardropReport) {
    let mut report = TeardropReport::default();
    let board = &snapshot.board;
    if let TeardropScope::Selection(uuids) = scope
        && uuids.is_empty()
    {
        return (Vec::new(), report);
    }

    let selected: HashSet<&str> = match scope {
        TeardropScope::Board => HashSet::new(),
        TeardropScope::Selection(uuids) => uuids.iter().map(String::as_str).collect(),
    };
    let in_scope = |track_uuid: &str, target_uuid: &str, fp_uuid: Option<&str>| -> bool {
        match scope {
            TeardropScope::Board => true,
            TeardropScope::Selection(_) => {
                selected.contains(track_uuid)
                    || selected.contains(target_uuid)
                    || fp_uuid.is_some_and(|u| selected.contains(u))
            }
        }
    };

    let existing = existing_teardrop_keys(board);
    let ownerless = ownerless_teardrop_zones(board);
    let candidates = collect_candidates(board, None);
    let idx = CopperIndex::build(board);
    let mut res = Resolver::new(board);

    let mut ops = Vec::new();
    let mut accepted_prims: Vec<(LayerId, NetId, Prim)> = Vec::new();
    let mut next_name_idx = next_teardrop_index(board);

    for cand in candidates {
        if !in_scope(
            &cand.track_uuid,
            &cand.target_uuid,
            cand.footprint_uuid.as_deref(),
        ) {
            continue;
        }
        let key = (
            cand.track_uuid.clone(),
            cand.target_uuid.clone(),
            cand.layer.name(),
        );
        if existing.contains(&key) {
            continue;
        }

        let Some((poly_pts, tip_dist)) = build_teardrop_polygon(&cand, params) else {
            continue;
        };
        if covered_by_ownerless(&cand, tip_dist, &ownerless) {
            continue;
        }
        let poly_prim = Prim::Poly {
            pts: poly_pts.iter().map(|p| P::from(*p)).collect(),
        };

        if let Some(reason) = check_teardrop_region(
            board,
            &idx,
            &mut res,
            cand.net,
            cand.layer,
            cand.junction,
            &poly_prim,
            &accepted_prims,
            &|_| false,
        ) {
            report.skipped.push(TeardropSkip {
                at: cand.junction,
                layer: cand.layer,
                reason,
            });
            continue;
        }

        accepted_prims.push((cand.layer, cand.net, poly_prim));
        let zone_uuid = new_uuid();
        let gen_uuid = new_uuid();

        let zone = Zone {
            net: cand.net,
            layers: LayerSet::single(cand.layer),
            name: String::new(),
            priority: 0,
            outline: vec![poly_pts.clone()],
            fills: Arc::new(vec![(cand.layer, poly_pts)]),
            clearance: 0,
            min_thickness: 100_000,
            thermal_gap: 500_000,
            thermal_bridge_width: 500_000,
            keepout: None,
            pad_connection: ZoneConnection::Full,
            island_removal: 0,
            min_island_area: 0.0,
            filled: true,
            teardrop: true,
            smoothing: None,
            uuid: zone_uuid.clone(),
        };

        let mut generated = Generated {
            uuid: gen_uuid,
            kind: "teardrop".to_owned(),
            name: format!("teardrop_{next_name_idx}"),
            params: vec![
                Sexpr::List(vec![
                    Sexpr::atom("layer"),
                    Sexpr::string(cand.layer.name()),
                ]),
                Sexpr::List(vec![
                    Sexpr::atom("track"),
                    Sexpr::string(&cand.track_uuid),
                ]),
                Sexpr::List(vec![
                    Sexpr::atom("target"),
                    Sexpr::string(&cand.target_uuid),
                ]),
                Sexpr::List(vec![
                    Sexpr::atom("type"),
                    Sexpr::atom(if cand.is_pad_or_via {
                        "padvia"
                    } else {
                        "track_end"
                    }),
                ]),
            ],
            members: vec![zone_uuid],
        };
        generated.params.extend(params.to_nodes());

        ops.push(Op::Add(Item::Zone(zone)));
        ops.push(Op::Add(Item::Generated(generated)));
        report.added += 1;
        next_name_idx += 1;
    }

    (ops, report)
}

/// Remove teardrops for the selection or the whole board (REQ_RTE_099).
pub fn teardrops_remove(snapshot: &Snapshot, scope: &TeardropScope) -> Vec<Op> {
    teardrops_remove_with_report(snapshot, scope).0
}

/// Like [`teardrops_remove`], also returning the number of teardrops removed.
pub fn teardrops_remove_with_report(
    snapshot: &Snapshot,
    scope: &TeardropScope,
) -> (Vec<Op>, usize) {
    let (ops, count, _owned) = teardrops_remove_leaving_owned(snapshot, scope);
    (ops, count)
}

/// Like [`teardrops_remove_with_report`], also returning the uuids of the mechanically owned
/// objects whose teardrops were left.
pub fn teardrops_remove_leaving_owned(
    snapshot: &Snapshot,
    scope: &TeardropScope,
) -> (Vec<Op>, usize, Vec<String>) {
    let board = &snapshot.board;
    if let TeardropScope::Selection(uuids) = scope
        && uuids.is_empty()
    {
        return (Vec::new(), 0, Vec::new());
    }

    let selected: HashSet<&str> = match scope {
        TeardropScope::Board => HashSet::new(),
        TeardropScope::Selection(uuids) => uuids.iter().map(String::as_str).collect(),
    };

    // Map pad_uuid -> footprint_uuid so selecting a footprint also removes its pads' teardrops.
    let mut pad_to_fp: HashMap<&str, &str> = HashMap::new();
    for fp in &board.footprints {
        for pad in &fp.pads {
            pad_to_fp.insert(pad.uuid.as_str(), fp.uuid.as_str());
        }
    }

    let mut ops = Vec::new();
    let mut removed_zones: HashSet<String> = HashSet::new();
    let mut count = 0usize;
    let mut owned = Vec::new();

    for g in &board.generated {
        if g.kind != "teardrop" {
            continue;
        }
        let matches = match scope {
            TeardropScope::Board => true,
            TeardropScope::Selection(_) => {
                let track_u = g.params.iter().find_map(|p| {
                    p.is("track")
                        .then(|| p.args().first().and_then(Sexpr::as_str))
                        .flatten()
                });
                let target_u = g.params.iter().find_map(|p| {
                    p.is("target")
                        .then(|| p.args().first().and_then(Sexpr::as_str))
                        .flatten()
                });
                selected.contains(g.uuid.as_str())
                    || g.members.iter().any(|m| selected.contains(m.as_str()))
                    || track_u.is_some_and(|u| selected.contains(u))
                    || target_u.is_some_and(|u| {
                        selected.contains(u)
                            || pad_to_fp.get(u).is_some_and(|fp| selected.contains(fp))
                    })
            }
        };
        if !matches {
            continue;
        }
        // A teardrop with a mechanically owned member stays whole.
        let kept: Vec<&String> = g.members.iter().filter(|m| is_owned(board, m)).collect();
        if !kept.is_empty() {
            removed_zones.extend(g.members.iter().cloned());
            owned.extend(kept.into_iter().cloned());
            continue;
        }
        ops.push(Op::Remove(ticad_core::ops::ItemRef::new(
            ItemKind::Generated,
            g.uuid.clone(),
        )));
        for m in &g.members {
            if board.zones.by_uuid(m).is_some() && removed_zones.insert(m.clone()) {
                ops.push(Op::Remove(ticad_core::ops::ItemRef::new(
                    ItemKind::Zone,
                    m.clone(),
                )));
            }
        }
        count += 1;
    }

    // Also remove any standalone KiCad teardrop zones without a Generated owner.
    for z in &board.zones {
        if !z.teardrop || removed_zones.contains(&z.uuid) {
            continue;
        }
        let matches = match scope {
            TeardropScope::Board => true,
            TeardropScope::Selection(_) => selected.contains(z.uuid.as_str()),
        };
        if matches && is_owned(board, &z.uuid) {
            owned.push(z.uuid.clone());
        } else if matches {
            removed_zones.insert(z.uuid.clone());
            ops.push(Op::Remove(ticad_core::ops::ItemRef::new(
                ItemKind::Zone,
                z.uuid.clone(),
            )));
            count += 1;
        }
    }

    (ops, count, owned)
}

#[derive(Clone, Debug)]
pub(super) struct Candidate {
    pub(super) layer: LayerId,
    pub(super) net: NetId,
    pub(super) junction: Point,
    dir_u: (f64, f64),
    track_len: f64,
    track_width: Nm,
    target_size: Nm,
    base_offset: f64,
    pub(super) is_pad_or_via: bool,
    pub(super) track_uuid: String,
    pub(super) target_uuid: String,
    footprint_uuid: Option<String>,
}

fn next_teardrop_index(board: &Board) -> usize {
    board
        .generated
        .iter()
        .filter(|g| g.kind == "teardrop")
        .filter_map(|g| g.name.strip_prefix("teardrop_")?.parse::<usize>().ok())
        .max()
        .unwrap_or(0)
        + 1
}

fn ownerless_teardrop_zones(board: &Board) -> Vec<(LayerSet, NetId, Vec<Prim>)> {
    let owned: HashSet<&str> = board
        .generated
        .iter()
        .filter(|g| g.kind == "teardrop")
        .flat_map(|g| g.members.iter().map(String::as_str))
        .collect();
    let mut out = Vec::new();
    for z in &board.zones {
        if !z.teardrop || owned.contains(z.uuid.as_str()) {
            continue;
        }
        let mut prims: Vec<Prim> = z
            .outline
            .iter()
            .filter(|r| r.len() >= 3)
            .map(|r| Prim::Poly {
                pts: r.iter().map(|p| P::from(*p)).collect(),
            })
            .collect();
        if prims.is_empty() {
            for (_, ring) in z.fills.iter() {
                if ring.len() >= 3 {
                    prims.push(Prim::Poly {
                        pts: ring.iter().map(|p| P::from(*p)).collect(),
                    });
                }
            }
        }
        if !prims.is_empty() {
            out.push((z.layers, z.net, prims));
        }
    }
    out
}

fn covered_by_ownerless(
    cand: &Candidate,
    tip_dist: f64,
    ownerless: &[(LayerSet, NetId, Vec<Prim>)],
) -> bool {
    if ownerless.is_empty() {
        return false;
    }
    let probe_s = cand.base_offset + (tip_dist - cand.base_offset) * 0.2;
    let probe = P::new(
        cand.junction.x as f64 + cand.dir_u.0 * probe_s,
        cand.junction.y as f64 + cand.dir_u.1 * probe_s,
    );
    let probe_prim = Prim::Cap {
        a: probe,
        b: probe,
        r: 0.0,
    };
    let tol = (cand.track_width as f64) * 0.25;
    ownerless.iter().any(|(layers, net, prims)| {
        *net == cand.net
            && layers.contains(cand.layer)
            && prims.iter().any(|zp| gap(&probe_prim, zp) <= tol)
    })
}

fn pad_extents_for_track(pad: &Pad, layer: LayerId, dir_u: (f64, f64)) -> (f64, f64) {
    let layer_shape = pad.padstack.layer_shape(layer);
    let (w, h) = layer_shape
        .map(|s| s.size)
        .filter(|&(w, h)| w > 0 && h > 0)
        .unwrap_or(pad.size);
    let shape = layer_shape.map(|s| &s.shape).unwrap_or(&pad.shape);
    let (w, h) = (w as f64, h as f64);
    if matches!(shape, PadShape::Circle) {
        let d = w.max(h);
        return (d, d);
    }

    let d = pad.angle.rem_euclid(360.0);
    let (ex, ey) = match d {
        0.0 => ((1.0, 0.0), (0.0, 1.0)),
        90.0 => ((0.0, -1.0), (1.0, 0.0)),
        180.0 => ((-1.0, 0.0), (0.0, -1.0)),
        270.0 => ((0.0, 1.0), (-1.0, 0.0)),
        _ => {
            let (s, c) = d.to_radians().sin_cos();
            ((c, -s), (s, c))
        }
    };
    let (ux, uy) = dir_u;
    let (nx, ny) = (-uy, ux);
    let u_lx = (ux * ex.0 + uy * ex.1).abs();
    let u_ly = (ux * ey.0 + uy * ey.1).abs();
    let n_lx = (nx * ex.0 + ny * ex.1).abs();
    let n_ly = (nx * ey.0 + ny * ey.1).abs();

    if matches!(shape, PadShape::Oval) {
        let (major_u, major_n, minor, major) = if w >= h {
            (u_lx, n_lx, h, w)
        } else {
            (u_ly, n_ly, w, h)
        };
        let along = (major - minor) * major_u + minor;
        let across = (major - minor) * major_n + minor;
        return (along, across);
    }

    (w * u_lx + h * u_ly, w * n_lx + h * n_ly)
}

fn existing_teardrop_keys(board: &Board) -> HashSet<(String, String, String)> {
    let mut keys = HashSet::new();
    for g in &board.generated {
        if g.kind != "teardrop" {
            continue;
        }
        let layer = g.params.iter().find_map(|p| {
            p.is("layer")
                .then(|| p.args().first().and_then(Sexpr::as_str))
                .flatten()
        });
        let track = g.params.iter().find_map(|p| {
            p.is("track")
                .then(|| p.args().first().and_then(Sexpr::as_str))
                .flatten()
        });
        let target = g.params.iter().find_map(|p| {
            p.is("target")
                .then(|| p.args().first().and_then(Sexpr::as_str))
                .flatten()
        });
        if let (Some(l), Some(tr), Some(tg)) = (layer, track, target) {
            keys.insert((tr.to_owned(), tg.to_owned(), l.to_owned()));
        }
    }
    keys
}

fn track_endpoint_info(t: &Track, at_start: bool) -> Option<(Point, (f64, f64), f64)> {
    match t.geom {
        TrackGeom::Segment { a, b } => {
            let (p, q) = if at_start { (a, b) } else { (b, a) };
            let dx = (q.x - p.x) as f64;
            let dy = (q.y - p.y) as f64;
            let len = dx.hypot(dy);
            if len < 1.0 {
                return None;
            }
            Some((p, (dx / len, dy / len), len))
        }
        TrackGeom::Arc { start, mid, end } => {
            let arc = ArcC::from_3pts(start.into(), mid.into(), end.into())?;
            let p = if at_start { start } else { end };
            let rx = p.x as f64 - arc.c.x;
            let ry = p.y as f64 - arc.c.y;
            let r = rx.hypot(ry);
            if r < 1.0 {
                return None;
            }
            // Tangent direction along the arc away from `p`.
            let (tx, ty) = if (at_start && arc.sweep >= 0.0) || (!at_start && arc.sweep < 0.0) {
                (-ry / r, rx / r)
            } else {
                (ry / r, -rx / r)
            };
            let len = arc.r * arc.sweep.abs();
            Some((p, (tx, ty), len))
        }
    }
}

/// The junctions of `board`, in a fixed order; only those of the tracks at the positions in
/// `only`, when it is given.
pub(super) fn collect_candidates(board: &Board, only: Option<&HashSet<usize>>) -> Vec<Candidate> {
    let stack = board.copper_stack();

    // Index tracks by (layer, net, endpoint) for width-change detection.
    let mut by_end: HashMap<(LayerId, NetId, Point), Vec<usize>> = HashMap::new();
    for (ti, t) in board.tracks.iter().enumerate() {
        if t.net.is_none() {
            continue;
        }
        let (a, b) = t.endpoints();
        by_end.entry((t.layer, t.net, a)).or_default().push(ti);
        if b != a {
            by_end.entry((t.layer, t.net, b)).or_default().push(ti);
        }
    }

    let mut cands = Vec::new();
    for (ti, t) in board.tracks.iter().enumerate() {
        if t.net.is_none() || only.is_some_and(|o| !o.contains(&ti)) {
            continue;
        }
        for at_start in [true, false] {
            let Some((p, dir_u, track_len)) = track_endpoint_info(t, at_start) else {
                continue;
            };

            // 1. Check pad at `p`.
            let mut matched_pad_or_via = false;
            for fp in &board.footprints {
                for pad in &fp.pads {
                    if pad.net == t.net && pad.layers.contains(t.layer) && pad_bbox(pad).contains(p)
                    {
                        let (along, across) = pad_extents_for_track(pad, t.layer, dir_u);
                        let s_pad = (pad.pos.x - p.x) as f64 * dir_u.0
                            + (pad.pos.y - p.y) as f64 * dir_u.1;
                        let base_offset = (0.5 * along + s_pad).max(0.0);
                        cands.push(Candidate {
                            layer: t.layer,
                            net: t.net,
                            junction: p,
                            dir_u,
                            track_len,
                            track_width: t.width,
                            target_size: across.round() as Nm,
                            base_offset,
                            is_pad_or_via: true,
                            track_uuid: t.uuid.clone(),
                            target_uuid: pad.uuid.clone(),
                            footprint_uuid: Some(fp.uuid.clone()),
                        });
                        matched_pad_or_via = true;
                        break;
                    }
                }
                if matched_pad_or_via {
                    break;
                }
            }
            if matched_pad_or_via {
                continue;
            }

            // 2. Check via at `p`.
            for v in &board.vias {
                if v.net == t.net && v.pos == p && via_layers(&stack, v).contains(t.layer) {
                    let target_size = v.size_on(t.layer);
                    cands.push(Candidate {
                        layer: t.layer,
                        net: t.net,
                        junction: p,
                        dir_u,
                        track_len,
                        track_width: t.width,
                        target_size,
                        base_offset: (target_size as f64) * 0.5,
                        is_pad_or_via: true,
                        track_uuid: t.uuid.clone(),
                        target_uuid: v.uuid.clone(),
                        footprint_uuid: None,
                    });
                    matched_pad_or_via = true;
                    break;
                }
            }
            if matched_pad_or_via {
                continue;
            }

            // 3. Check track-width-change junction at `p` (exactly 2 tracks meeting).
            if let Some(indices) = by_end.get(&(t.layer, t.net, p))
                && indices.len() == 2
            {
                let other_idx = if indices[0] == ti {
                    indices[1]
                } else {
                    indices[0]
                };
                let other = &board.tracks[other_idx];
                if other.width > t.width {
                    cands.push(Candidate {
                        layer: t.layer,
                        net: t.net,
                        junction: p,
                        dir_u,
                        track_len,
                        track_width: t.width,
                        target_size: other.width,
                        base_offset: 0.0,
                        is_pad_or_via: false,
                        track_uuid: t.uuid.clone(),
                        target_uuid: other.uuid.clone(),
                        footprint_uuid: None,
                    });
                }
            }
        }
    }

    // Sort deterministically.
    cands.sort_by(|a, b| {
        (
            a.layer.0,
            a.junction.x,
            a.junction.y,
            &a.track_uuid,
            &a.target_uuid,
        )
            .cmp(&(
                b.layer.0,
                b.junction.x,
                b.junction.y,
                &b.track_uuid,
                &b.target_uuid,
            ))
    });
    cands
}

pub(super) fn build_teardrop_polygon(cand: &Candidate, params: &TeardropParams) -> Option<(Vec<Point>, f64)> {
    if cand.track_width <= 0 || cand.target_size <= cand.track_width {
        return None;
    }
    let ratio = (cand.target_size as f64) / (cand.track_width as f64);
    if ratio < params.size_ratio_threshold {
        return None;
    }

    let target_w = ((cand.target_size as f64) * params.best_width_ratio)
        .min(params.max_width as f64)
        .min(cand.target_size as f64);
    if target_w <= cand.track_width as f64 {
        return None;
    }

    let raw_len = ((cand.target_size as f64) * params.best_length_ratio)
        .min(params.max_length as f64);
    let base_offset = cand.base_offset;
    let tip_dist = (base_offset + raw_len).min(cand.track_len * 0.9);
    if tip_dist <= base_offset + 1_000.0 {
        return None;
    }

    let hw_base = target_w * 0.5;
    let hw_tip = (cand.track_width as f64) * 0.5;
    let (ux, uy) = cand.dir_u;
    let (nx, ny) = (-uy, ux);
    let px = cand.junction.x as f64;
    let py = cand.junction.y as f64;

    let pt = |s: f64, d: f64| -> Point {
        Point::new(
            (px + ux * s + nx * d).round() as Nm,
            (py + uy * s + ny * d).round() as Nm,
        )
    };

    if !params.curved_edges {
        return Some((
            vec![
                pt(0.0, -hw_base),
                pt(0.0, hw_base),
                pt(tip_dist, hw_tip),
                pt(tip_dist, -hw_tip),
            ],
            tip_dist,
        ));
    }

    // Curved edges: quadratic Bezier from base to tip, tangent to the track at the tip.
    const STEPS: usize = 6;
    let ctrl_s = tip_dist * 0.45;
    let bezier = |t: f64, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)| -> Point {
        let u = 1.0 - t;
        let s = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
        let d = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
        pt(s, d)
    };

    let mut pts = Vec::with_capacity(2 * (STEPS + 1));
    for i in 0..=STEPS {
        let t = i as f64 / STEPS as f64;
        pts.push(bezier(t, (0.0, hw_base), (ctrl_s, hw_tip), (tip_dist, hw_tip)));
    }
    for i in 0..=STEPS {
        let t = i as f64 / STEPS as f64;
        pts.push(bezier(
            t,
            (tip_dist, -hw_tip),
            (ctrl_s, -hw_tip),
            (0.0, -hw_base),
        ));
    }
    Some((pts, tip_dist))
}

/// Why the teardrop `prim` may not be placed, if it may not. Copper for which `ignore` holds
/// is left out of the clearance check.
#[allow(clippy::too_many_arguments)]
pub(super) fn check_teardrop_region(
    board: &Board,
    idx: &CopperIndex,
    res: &mut Resolver,
    net: NetId,
    layer: LayerId,
    at: Point,
    prim: &Prim,
    accepted_prims: &[(LayerId, NetId, Prim)],
    ignore: &dyn Fn(ItemRef) -> bool,
) -> Option<String> {
    if let Some(blocker) = check_permitted_layer(board, res, net, layer, at, prim) {
        return Some(blocker.what);
    }

    for area in board.areas() {
        if !area.layers.contains(layer) || !area.forbids.track {
            continue;
        }
        let Some(outer) = area.outline.first().filter(|r| r.len() >= 3) else {
            continue;
        };
        let outer_poly = Prim::Poly {
            pts: outer.iter().map(|p| P::from(*p)).collect(),
        };
        if gap(prim, &outer_poly) <= 0.0 {
            return Some("keepout area forbids tracks".into());
        }
    }

    let bbox = prim.bbox();
    let max_clear = res.max_clearance(board) + 1_000_000;
    let cands = idx.query_items(layer, &bbox.inflate(max_clear));
    res.prime_items(board, idx, &cands);

    let me_prims = std::slice::from_ref(prim);
    let me = Subject {
        item: ItemRef::Track(u32::MAX),
        net,
        prims: me_prims,
    };

    for j in cands {
        let it = &idx.items[j as usize];
        if ignore(it.item) || crate::net_tie::copper_item_connectable_from(board, it, net) {
            continue;
        }
        let them = Subject {
            item: it.item,
            net: it.net,
            prims: &it.prims,
        };
        let req = if it.hole_only {
            res.hole_clearance(board, me, false, them, true, Some(layer))
        } else {
            res.clearance(board, me, them, Some(layer))
        };
        let g = idx.gap_prims_item(me_prims, layer, j, req as f64);
        if g < req as f64 - ticad_drc::DRC_EPSILON {
            let desc = ticad_drc::describe(board, it.item);
            return Some(format!("clearance violation with {desc} on {layer}"));
        }
    }

    for (other_layer, other_net, other_prim) in accepted_prims {
        if *other_layer != layer || *other_net == net {
            continue;
        }
        let them = Subject {
            item: ItemRef::Track(u32::MAX),
            net: *other_net,
            prims: std::slice::from_ref(other_prim),
        };
        let req = res.clearance(board, me, them, Some(layer));
        if gap(prim, other_prim) < req as f64 - ticad_drc::DRC_EPSILON {
            return Some(format!("clearance violation with another teardrop on {layer}"));
        }
    }

    None
}
