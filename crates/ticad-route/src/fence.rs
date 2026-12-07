//! Via fencing along routes (T2.492, REQ_RTE_119).
//!
//! Places rows of ground vias on both sides of a selected route or net at a
//! given lateral offset and pitch, using offset paths from `ticad_geom::poly`
//! and filtering each candidate through the route step check. The placed vias
//! are grouped into one [`Group`] so group commands apply to them as a whole.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_drc::DRC_EPSILON;
use ticad_geom::poly::{stroke, union, End, Join, Polys, Rule};
use ticad_geom::prim::{gap, pt_seg, ArcC, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::group::Group;
use ticad_model::{Board, Item, LayerId, NetId, Nm, Point, TrackGeom, Via};
use ticad_rules::Resolver;

use crate::session::{Route, RouteError, Start};
use crate::settings::RouteSettings;
use crate::via::via_for_board;

/// Target route(s) to fence.
#[derive(Clone, Debug)]
pub enum FenceTarget<'a> {
    /// Fence all tracks belonging to this net name.
    Net(&'a str),
    /// Fence the connected route(s) containing these track UUIDs.
    Tracks(&'a [String]),
}

/// Parameters controlling via fencing.
#[derive(Clone, Debug)]
pub struct FenceOptions {
    /// Name of the ground/shielding net for the placed vias.
    pub ground_net: String,
    /// Lateral offset from the route centreline to each row of vias (nm).
    pub offset: Nm,
    /// Spacing between consecutive vias along each fence row (nm).
    pub pitch: Nm,
    /// Optional explicit via pad diameter (nm). `None` or `<= 0` uses the rule-selected size.
    pub via_size: Option<Nm>,
    /// Optional explicit via drill diameter (nm). `None` or `<= 0` uses the rule-selected drill.
    pub via_drill: Option<Nm>,
    /// Optional copper layer span `(from, to)`. `None` uses a through-board via.
    pub layers: Option<(LayerId, LayerId)>,
}

/// Result of [`fence`].
#[derive(Clone, Debug)]
pub struct FenceResult {
    /// Operations to apply in one commit (`AddVia`s followed by `Add(Item::Group)`).
    pub ops: Vec<Op>,
    /// The generated group owning all placed fence vias.
    pub group: Group,
    /// Number of vias placed.
    pub placed: usize,
    /// Number of candidate positions rejected by the step check.
    pub skipped: usize,
}

/// Place rows of ground vias along both sides of `target` at `opts.offset` and `opts.pitch`.
pub fn fence(
    snap: &Arc<Snapshot>,
    target: FenceTarget<'_>,
    opts: &FenceOptions,
) -> Result<FenceResult, RouteError> {
    let b = &snap.board;
    if opts.offset <= 0 {
        return Err(RouteError("fence offset must be positive".into()));
    }
    if opts.pitch <= 0 {
        return Err(RouteError("fence pitch must be positive".into()));
    }
    let ground_net = b
        .net(&opts.ground_net)
        .ok_or_else(|| RouteError(format!("unknown ground net '{}'", opts.ground_net)))?;

    let seed_indices = resolve_target_tracks(b, &target)?;
    if seed_indices.is_empty() {
        return Err(RouteError("no tracks found for fence target".into()));
    }

    let chains = assemble_chains(b, &seed_indices);
    if chains.is_empty() {
        return Err(RouteError("no route geometry found for fence target".into()));
    }

    let polylines: Vec<Vec<P>> = chains
        .iter()
        .map(|chain| chain_to_polyline(chain))
        .filter(|p| p.len() >= 2)
        .collect();
    if polylines.is_empty() {
        return Err(RouteError("route has zero length".into()));
    }

    let candidates = offset_candidates(&polylines, opts.offset as f64, opts.pitch as f64);

    let stack = b.copper_stack();
    if stack.is_empty() {
        return Err(RouteError("board has no copper layers".into()));
    }
    let (from_layer, to_layer) = opts
        .layers
        .unwrap_or_else(|| (stack[0], stack[stack.len() - 1]));

    let route = Route::begin_on(
        snap.clone(),
        Start::Point {
            at: Point::new(0, 0),
            layer: from_layer,
            net: Some(&opts.ground_net),
        },
        None,
        None,
        RouteSettings::default(),
    )?;
    let built_idx;
    let idx = match snap.index() {
        Some(i) => i,
        None => {
            built_idx = CopperIndex::build(b);
            &built_idx
        }
    };

    let existing_holes = ticad_drc::holes(b);
    let edges = ticad_drc::edge_prims(b);
    let res = Resolver::new(b);
    let min_h2h = b.rules.min_hole_to_hole as f64;
    let hole_edge_req = res.edge_clearance(b, ItemRef::Via(u32::MAX), true) as f64;

    let mut placed_vias: Vec<Via> = Vec::new();
    let mut placed_tracks: Vec<ticad_model::Track> = Vec::new();
    let mut chain_groups: Vec<Group> = Vec::new();
    let mut skipped = 0usize;
    let chain_style = crate::microvia::needs_microvia_chain(b, from_layer, to_layer);

    for pos in candidates {
        if let Some(style) = chain_style {
            let offset = match style {
                crate::microvia::MicroviaStyle::Stacked => Point::ZERO,
                crate::microvia::MicroviaStyle::Staggered => {
                    crate::microvia::default_stagger_offset(b, ground_net, pos)
                }
            };
            let mut chain = crate::microvia::microvia_chain_board(b, ground_net, from_layer, to_layer, pos, style, offset)?;
            for v in &mut chain.vias {
                if let Some(sz) = opts.via_size.filter(|&s| s > 0) {
                    v.size = sz;
                }
                if let Some(dr) = opts.via_drill.filter(|&d| d > 0) {
                    v.drill = dr;
                }
            }
            let ok = chain.vias.iter().all(|v| {
                let via_layers = crate::via::span_layers_of(&stack, v.layers);
                let prim = Prim::cap(v.pos, v.pos, v.size / 2);
                crate::limits_net::check_via_limit(b, &res, ground_net, &placed_vias, v.pos, &prim).is_none()
                    && route.check_item(b, idx, &prim, &via_layers, true).is_none()
                    && (hole_edge_req <= 0.0 || {
                        let hp = Prim::cap(v.pos, v.pos, v.drill / 2);
                        edges.iter().all(|e| gap(&hp, e) >= hole_edge_req - DRC_EPSILON)
                    })
                    && {
                        let hp = P::from(v.pos);
                        let my_r = v.drill as f64 / 2.0;
                        existing_holes.iter().all(|&(_, a, c, r)| pt_seg(hp, a, c) - r - my_r >= min_h2h - DRC_EPSILON)
                            && placed_vias.iter().all(|pv| {
                                let vp = P::from(pv.pos);
                                let r = pv.drill as f64 / 2.0;
                                hp.sub(vp).len() - r - my_r >= min_h2h - DRC_EPSILON
                            })
                    }
            }) && chain.tracks.iter().all(|t| {
                let (a, c) = t.endpoints();
                let prim = Prim::cap(a, c, t.width / 2);
                route.check_item(b, idx, &prim, &[t.layer], false).is_none()
            });
            if ok {
                placed_vias.extend(chain.vias);
                placed_tracks.extend(chain.tracks);
                chain_groups.push(chain.group);
            } else {
                skipped += 1;
            }
        } else if check_via_candidate(
            b,
            idx,
            &route,
            &res,
            &edges,
            &existing_holes,
            min_h2h,
            hole_edge_req,
            &stack,
            ground_net,
            from_layer,
            to_layer,
            opts,
            pos,
            &placed_vias,
        ) {
            let pad = resolve_padstack(b, ground_net, from_layer, to_layer, pos, opts)?;
            placed_vias.push(pad.to_via(pos, ground_net, new_uuid()));
        } else {
            skipped += 1;
        }
    }

    let group_name = unique_fence_group_name(b, &opts.ground_net);
    let members: Vec<String> = if chain_groups.is_empty() {
        placed_vias.iter().map(|v| v.uuid.clone()).collect()
    } else {
        chain_groups.iter().map(|g| g.uuid.clone()).collect()
    };
    let group = Group {
        name: group_name,
        uuid: new_uuid(),
        members,
    };

    let mut ops = Vec::with_capacity(
        placed_vias.len() + placed_tracks.len() + chain_groups.len() + 1,
    );
    for v in &placed_vias {
        ops.push(Op::AddVia(v.clone()));
    }
    for t in &placed_tracks {
        ops.push(Op::AddTrack(t.clone()));
    }
    for cg in &chain_groups {
        ops.push(Op::Add(Item::Group(cg.clone())));
    }
    if !placed_vias.is_empty() {
        ops.push(Op::Add(Item::Group(group.clone())));
    }

    Ok(FenceResult {
        placed: placed_vias.len(),
        skipped,
        ops,
        group,
    })
}

fn resolve_target_tracks(b: &Board, target: &FenceTarget<'_>) -> Result<Vec<usize>, RouteError> {
    match target {
        FenceTarget::Net(name) => {
            let net_id = b
                .net(name)
                .ok_or_else(|| RouteError(format!("unknown net '{name}'")))?;
            Ok(b.tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.net == net_id)
                .map(|(i, _)| i)
                .collect())
        }
        FenceTarget::Tracks(uuids) => {
            let mut out = Vec::with_capacity(uuids.len());
            for u in *uuids {
                let idx = b
                    .tracks
                    .iter()
                    .position(|t| &t.uuid == u)
                    .ok_or_else(|| RouteError(format!("unknown track '{u}'")))?;
                out.push(idx);
            }
            Ok(out)
        }
    }
}

fn geom_ends(g: &TrackGeom) -> (Point, Point) {
    match *g {
        TrackGeom::Segment { a, b } => (a, b),
        TrackGeom::Arc { start, end, .. } => (start, end),
    }
}

fn reverse_geom(g: &TrackGeom) -> TrackGeom {
    match *g {
        TrackGeom::Segment { a, b } => TrackGeom::Segment { a: b, b: a },
        TrackGeom::Arc { start, mid, end } => TrackGeom::Arc { start: end, mid, end: start },
    }
}

/// Assemble connected same-net, same-layer track chains starting from `seeds`.
fn assemble_chains(b: &Board, seeds: &[usize]) -> Vec<Vec<TrackGeom>> {
    // Index all tracks by (net, layer, endpoint) for fast connected-component traversal.
    let mut adj: HashMap<(NetId, LayerId, Point), Vec<usize>> = HashMap::new();
    for (i, t) in b.tracks.iter().enumerate() {
        let (a, z) = geom_ends(&t.geom);
        adj.entry((t.net, t.layer, a)).or_default().push(i);
        adj.entry((t.net, t.layer, z)).or_default().push(i);
    }

    // Expand seeds to their connected components on (net, layer).
    let mut in_scope = HashSet::new();
    let mut queue = VecDeque::new();
    for &s in seeds {
        if in_scope.insert(s) {
            queue.push_back(s);
        }
    }
    while let Some(cur) = queue.pop_front() {
        let t = &b.tracks[cur];
        let (a, z) = geom_ends(&t.geom);
        for end in [a, z] {
            if let Some(neigh) = adj.get(&(t.net, t.layer, end)) {
                for &n in neigh {
                    if in_scope.insert(n) {
                        queue.push_back(n);
                    }
                }
            }
        }
    }

    // Build ordered chains greedily from unvisited tracks in `in_scope`,
    // stopping at degree != 2 junctions so each chain is a clean polyline.
    let mut visited = HashSet::new();
    let mut chains = Vec::new();
    let mut ordered_scope: Vec<usize> = in_scope.iter().copied().collect();
    ordered_scope.sort_unstable();

    let scope_neighbors = |pt: Point, net: NetId, layer: LayerId| -> Vec<usize> {
        adj.get(&(net, layer, pt))
            .map(|v| v.iter().copied().filter(|i| in_scope.contains(i)).collect())
            .unwrap_or_default()
    };

    for &start in &ordered_scope {
        if visited.contains(&start) {
            continue;
        }
        visited.insert(start);
        let t0 = &b.tracks[start];
        let (net, layer) = (t0.net, t0.layer);
        let mut deque = VecDeque::new();
        deque.push_back(t0.geom.clone());
        let (mut head_pt, mut tail_pt) = geom_ends(&t0.geom);

        // Extend forward from tail_pt
        loop {
            let nbrs = scope_neighbors(tail_pt, net, layer);
            if nbrs.len() != 2 {
                break;
            }
            let next = nbrs.into_iter().find(|i| !visited.contains(i));
            let Some(ni) = next else { break };
            visited.insert(ni);
            let g = &b.tracks[ni].geom;
            let (ga, gb) = geom_ends(g);
            if ga == tail_pt {
                deque.push_back(g.clone());
                tail_pt = gb;
            } else {
                deque.push_back(reverse_geom(g));
                tail_pt = ga;
            }
        }

        // Extend backward from head_pt
        loop {
            let nbrs = scope_neighbors(head_pt, net, layer);
            if nbrs.len() != 2 {
                break;
            }
            let prev = nbrs.into_iter().find(|i| !visited.contains(i));
            let Some(pi) = prev else { break };
            visited.insert(pi);
            let g = &b.tracks[pi].geom;
            let (ga, gb) = geom_ends(g);
            if gb == head_pt {
                deque.push_front(g.clone());
                head_pt = ga;
            } else {
                deque.push_front(reverse_geom(g));
                head_pt = gb;
            }
        }

        chains.push(deque.into_iter().collect());
    }

    chains
}

fn chain_to_polyline(chain: &[TrackGeom]) -> Vec<P> {
    const CHORD_STEP_NM: f64 = 100_000.0; // 0.1 mm arc tessellation step
    let mut pts = Vec::new();
    for (idx, g) in chain.iter().enumerate() {
        match *g {
            TrackGeom::Segment { a, b } => {
                if idx == 0 {
                    pts.push(P::from(a));
                }
                pts.push(P::from(b));
            }
            TrackGeom::Arc { start, mid, end } => {
                if idx == 0 {
                    pts.push(P::from(start));
                }
                if let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) {
                    let arc_len = arc.r * arc.sweep.abs();
                    let steps = (arc_len / CHORD_STEP_NM).ceil().clamp(4.0, 256.0) as usize;
                    for s in 1..=steps {
                        pts.push(arc.point(s as f64 / steps as f64));
                    }
                } else {
                    pts.push(P::from(end));
                }
            }
        }
    }
    pts.dedup_by(|a, b| a.sub(*b).len() < 1.0);
    pts
}

fn dist_to_polylines(p: P, polylines: &[Vec<P>]) -> f64 {
    let mut best = f64::INFINITY;
    for poly in polylines {
        for w in poly.windows(2) {
            let d = pt_seg(p, w[0], w[1]);
            if d < best {
                best = d;
            }
        }
    }
    best
}

/// Generate candidate via positions along both offset sides of `polylines` using `ticad_geom::poly`.
fn offset_candidates(polylines: &[Vec<P>], offset: f64, pitch: f64) -> Vec<Point> {
    let mut strokes = Polys::new();
    for poly in polylines {
        let s = stroke(poly, offset, Join::Round, End::Butt);
        strokes = if strokes.is_empty() {
            s
        } else {
            union(strokes, s, Rule::NonZero)
        };
    }

    let min_keep_dist = offset * 0.92;
    let mut out = Vec::new();

    for ring_pts in strokes.rings() {
        let n = ring_pts.len();
        if n < 2 {
            continue;
        }

        // Classify each edge of the ring: kept if its midpoint is at ~offset from the route
        // (butt-end caps cross the route endpoint so their midpoints are closer than offset).
        let kept: Vec<bool> = (0..n)
            .map(|i| {
                let a = ring_pts[i];
                let b = ring_pts[(i + 1) % n];
                let mid = P::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                dist_to_polylines(mid, polylines) >= min_keep_dist
            })
            .collect();

        // Split ring into maximal contiguous chains of kept edges.
        let mut chains: Vec<Vec<P>> = Vec::new();
        let mut current: Option<Vec<P>> = None;
        for i in 0..n {
            if kept[i] {
                let a = ring_pts[i];
                let b = ring_pts[(i + 1) % n];
                match &mut current {
                    Some(c) => c.push(b),
                    None => current = Some(vec![a, b]),
                }
            } else if let Some(c) = current.take() {
                chains.push(c);
            }
        }
        if let Some(last) = current.take() {
            if kept[0] && !chains.is_empty() {
                // Merge wrap-around chain with the first chain.
                let mut merged = last;
                merged.extend_from_slice(&chains[0][1..]);
                chains[0] = merged;
            } else {
                chains.push(last);
            }
        }

        for chain in chains {
            sample_polyline(&chain, pitch, &mut out);
        }
    }

    out
}

fn sample_polyline(pts: &[P], pitch: f64, out: &mut Vec<Point>) {
    if pts.len() < 2 {
        return;
    }
    out.push(Point::new(pts[0].x.round() as i64, pts[0].y.round() as i64));
    let mut next_target = pitch;
    let mut accum = 0.0;

    for w in pts.windows(2) {
        let a = w[0];
        let b = w[1];
        let seg_len = b.sub(a).len();
        if seg_len < 1e-3 {
            continue;
        }
        while accum + seg_len >= next_target - 1e-3 {
            let t = ((next_target - accum) / seg_len).clamp(0.0, 1.0);
            let p = a.add(b.sub(a).mul(t));
            out.push(Point::new(p.x.round() as i64, p.y.round() as i64));
            next_target += pitch;
        }
        accum += seg_len;
    }
}

fn resolve_padstack(
    b: &Board,
    ground_net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    pos: Point,
    opts: &FenceOptions,
) -> Result<crate::via::Padstack, RouteError> {
    let mut pad = via_for_board(b, ground_net, from_layer, to_layer, pos)?;
    if let Some(sz) = opts.via_size.filter(|&s| s > 0) {
        pad.size = sz;
    }
    if let Some(dr) = opts.via_drill.filter(|&d| d > 0) {
        pad.drill = dr;
    }
    Ok(pad)
}

#[allow(clippy::too_many_arguments)]
fn check_via_candidate(
    b: &Board,
    idx: &CopperIndex,
    route: &Route,
    res: &Resolver,
    edges: &[Prim],
    existing_holes: &[(ItemRef, P, P, f64)],
    min_h2h: f64,
    hole_edge_req: f64,
    stack: &[LayerId],
    ground_net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    opts: &FenceOptions,
    pos: Point,
    placed_vias: &[Via],
) -> bool {
    let Ok(pad) = resolve_padstack(b, ground_net, from_layer, to_layer, pos, opts) else {
        return false;
    };
    let via_layers = pad.span_layers(stack);
    let prim = Prim::cap(pos, pos, pad.size / 2);

    if crate::limits_net::check_via_limit(b, res, ground_net, placed_vias, pos, &prim).is_some() {
        return false;
    }
    if route.check_item(b, idx, &prim, &via_layers, true).is_some() {
        return false;
    }

    // Hole-to-edge clearance check (when hole edge clearance exceeds copper edge clearance).
    if hole_edge_req > 0.0 {
        let hole_prim = Prim::cap(pos, pos, pad.drill / 2);
        for e in edges {
            if gap(&hole_prim, e) < hole_edge_req - DRC_EPSILON {
                return false;
            }
        }
    }

    // Hole-to-hole clearance against existing board holes and already-placed fence vias.
    let hp = P::from(pos);
    let my_r = pad.drill as f64 / 2.0;
    for &(_, a, c, r) in existing_holes {
        let d = pt_seg(hp, a, c) - r - my_r;
        if d < min_h2h - DRC_EPSILON {
            return false;
        }
    }
    for pv in placed_vias {
        let vp = P::from(pv.pos);
        let r = pv.drill as f64 / 2.0;
        let d = hp.sub(vp).len() - r - my_r;
        if d < min_h2h - DRC_EPSILON {
            return false;
        }
    }

    true
}

fn unique_fence_group_name(b: &Board, ground_net: &str) -> String {
    let base = if ground_net.is_empty() {
        "fence".to_owned()
    } else {
        format!("fence_{ground_net}")
    };
    let mut n = 1usize;
    loop {
        let candidate = format!("{base}_{n}");
        if !b.groups.iter().any(|g| g.name == candidate) {
            return candidate;
        }
        n += 1;
    }
}
