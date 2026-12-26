//! Automatic loop removal (REQ_RTE_028).
//!
//! When a committed route joins two points of its net that existing tracks and vias already
//! connected (without passing through an intermediate pad or zone fill), the redundant old
//! tracks and vias are removed in the same commit. Locked and mechanically owned items and any
//! copper needed to keep all remaining items on the net connected are preserved.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::Arc;
use ticad_core::Op;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

use crate::endpoints::TrackSplit;
use crate::session::Route;

const CONTACT_EPS_NM: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NodeKind {
    OldTrack(usize),
    OldVia(usize),
    NewCopper,
    Pad,
    Zone,
}

/// Compute removal [`Op`]s for redundant old tracks and vias on `route.net` when `route` is
/// committed on `board`.
pub fn redundant_ops(board: &Board, route: &Route, start_split: Option<&TrackSplit>) -> Vec<Op> {
    if route.net.is_none()
        || (route.tracks.is_empty() && route.vias.is_empty())
        || route.start == route.head
        || !route.settings.loop_removal_for(board, route.net)
    {
        return Vec::new();
    }

    let net_board = build_net_board(board, route, start_split);
    if net_board.old_tracks.is_empty() {
        return Vec::new();
    }

    let idx = CopperIndex::build(&net_board.board);
    let n = idx.items.len();
    if n == 0 {
        return Vec::new();
    }

    let kinds: Vec<NodeKind> = idx
        .items
        .iter()
        .map(|it| match it.item {
            ItemRef::Track(i) if (i as usize) < net_board.old_tracks.len() => NodeKind::OldTrack(i as usize),
            ItemRef::Via(i) if (i as usize) < net_board.old_vias.len() => NodeKind::OldVia(i as usize),
            ItemRef::Track(_) | ItemRef::Via(_) => NodeKind::NewCopper,
            ItemRef::Pad { .. } => NodeKind::Pad,
            ItemRef::ZoneFill { .. } => NodeKind::Zone,
            _ => NodeKind::NewCopper,
        })
        .collect();

    let full_adj = build_full_adjacency(&idx);
    let (baseline_comp, num_comp) = connected_components(&full_adj, &vec![false; n]);
    let old_tv_adj = build_old_tv_adjacency(&net_board.board, &idx, &kinds, &full_adj);
    let track_end_deps = build_track_end_deps(&net_board.board, &idx, &full_adj);
    let via_layer_deps = build_via_layer_deps(&net_board.board, &idx, &full_adj);

    let start_layers = start_layers_for(route);
    let end_layers = end_layers_for(route);
    let start_attach = find_attachments(&idx, &kinds, &full_adj, route.start, start_layers);
    let end_attach = find_attachments(&idx, &kinds, &full_adj, route.head, end_layers);
    if start_attach.is_empty() || end_attach.is_empty() {
        return Vec::new();
    }

    let is_locked = |u: usize| -> bool {
        match kinds[u] {
            NodeKind::OldTrack(ti) => net_board.old_tracks[ti].1,
            NodeKind::OldVia(vi) => net_board.old_vias[vi].1,
            _ => true,
        }
    };

    let mut removed = vec![false; n];
    let mut unremovable: Vec<bool> = (0..n).map(&is_locked).collect();

    while let Some(path) = shortest_old_path(&old_tv_adj, &start_attach, &end_attach, &removed, &unremovable) {
        let mut newly_removed = Vec::new();
        let mut marked_unremovable = false;
        for (i, &u) in path.iter().enumerate() {
            if removed[u] || unremovable[u] {
                continue;
            }
            // A track the path enters and leaves at the same end is not part of the loop: only
            // its tip is, and the rest of it leads elsewhere (for example where the next route
            // will join it).
            let before = if i == 0 { Contact::Point(route.start) } else { Contact::Item(path[i - 1]) };
            let after = if i + 1 == path.len() { Contact::Point(route.head) } else { Contact::Item(path[i + 1]) };
            if let NodeKind::OldTrack(ti) = kinds[u]
                && same_track_end(&idx, &net_board.board.tracks[ti], before, after)
            {
                unremovable[u] = true;
                marked_unremovable = true;
                continue;
            }
            removed[u] = true;
            if preserves_connectivity(&full_adj, &removed, &baseline_comp, num_comp) {
                newly_removed.push(u);
            } else {
                removed[u] = false;
                unremovable[u] = true;
                marked_unremovable = true;
            }
        }
        if restore_dangling(&newly_removed, &track_end_deps, &via_layer_deps, &mut removed, &mut unremovable) {
            marked_unremovable = true;
        }
        let kept_any_removal = newly_removed.iter().any(|&u| removed[u]);
        if !kept_any_removal && !marked_unremovable {
            break;
        }
    }

    let mut ops = Vec::new();
    for (u, &is_rem) in removed.iter().enumerate() {
        if !is_rem {
            continue;
        }
        match kinds[u] {
            NodeKind::OldTrack(ti) => ops.push(Op::RemoveTrack { uuid: net_board.old_tracks[ti].0.clone() }),
            NodeKind::OldVia(vi) => ops.push(Op::RemoveVia { uuid: net_board.old_vias[vi].0.clone() }),
            _ => {}
        }
    }
    ops
}

struct NetBoard {
    board: Board,
    old_tracks: Vec<(String, bool)>,
    old_vias: Vec<(String, bool)>,
}

fn build_net_board(board: &Board, route: &Route, start_split: Option<&TrackSplit>) -> NetBoard {
    let net = route.net;
    let mut b = Board::new();
    b.layers = board.layers.clone();
    b.rules = Arc::clone(&board.rules);
    b.nets = Arc::clone(&board.nets);
    b.net_index = Arc::clone(&board.net_index);

    for fp in board.footprints.iter() {
        let pads: Vec<Pad> = fp.pads.iter().filter(|p| p.net == net).cloned().collect();
        if !pads.is_empty() {
            let mut fp_copy = fp.clone();
            fp_copy.pads = pads;
            b.footprints.push(fp_copy);
        }
    }

    let mut old_tracks_meta = Vec::new();
    for t in board.tracks.iter() {
        if t.net != net {
            continue;
        }
        if let Some(split) = start_split
            && t.uuid == split.remove_uuid
        {
            continue;
        }
        old_tracks_meta.push((t.uuid.clone(), t.locked || board.mechanical_owner.contains(&t.uuid)));
        b.tracks.push(t.clone());
    }
    if let Some(split) = start_split {
        for part in &split.parts {
            if part.net == net {
                old_tracks_meta.push((part.uuid.clone(), part.locked));
                b.tracks.push(part.clone());
            }
        }
    }

    let mut old_vias_meta = Vec::new();
    for v in board.vias.iter() {
        if v.net == net {
            old_vias_meta.push((v.uuid.clone(), v.locked || board.mechanical_owner.contains(&v.uuid)));
            b.vias.push(v.clone());
        }
    }

    for z in board.zones.iter() {
        if z.net == net && z.keepout.is_none() {
            b.zones.push(z.clone());
        }
    }

    for t in &route.tracks {
        b.tracks.push(t.clone());
    }
    for v in &route.vias {
        b.vias.push(v.clone());
    }

    NetBoard {
        board: b,
        old_tracks: old_tracks_meta,
        old_vias: old_vias_meta,
    }
}

fn build_full_adjacency(idx: &CopperIndex) -> Vec<Vec<usize>> {
    let n = idx.items.len();
    let mut adj = vec![Vec::new(); n];
    for i in 0..n {
        let it = &idx.items[i];
        let r = it.bbox.inflate(2);
        for j in (i + 1)..n {
            let jt = &idx.items[j];
            let common = it.layers.intersect(jt.layers);
            if common.is_empty() || !jt.bbox.intersects(&r) {
                continue;
            }
            let touches = common
                .iter()
                .any(|l| idx.gap_items(i as u32, j as u32, l, CONTACT_EPS_NM) <= CONTACT_EPS_NM);
            if touches {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    adj
}

fn connected_components(adj: &[Vec<usize>], removed: &[bool]) -> (Vec<usize>, usize) {
    let n = adj.len();
    let mut comp = vec![usize::MAX; n];
    let mut next_id = 0;
    let mut queue = VecDeque::new();
    for start in 0..n {
        if removed[start] || comp[start] != usize::MAX {
            continue;
        }
        let id = next_id;
        next_id += 1;
        comp[start] = id;
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            for &v in &adj[u] {
                if !removed[v] && comp[v] == usize::MAX {
                    comp[v] = id;
                    queue.push_back(v);
                }
            }
        }
    }
    (comp, next_id)
}

fn preserves_connectivity(
    adj: &[Vec<usize>],
    removed: &[bool],
    baseline_comp: &[usize],
    num_baseline: usize,
) -> bool {
    let (new_comp, _) = connected_components(adj, removed);
    let mut mapped = vec![usize::MAX; num_baseline];
    for u in 0..adj.len() {
        if removed[u] {
            continue;
        }
        let bc = baseline_comp[u];
        let nc = new_comp[u];
        if mapped[bc] == usize::MAX {
            mapped[bc] = nc;
        } else if mapped[bc] != nc {
            return false;
        }
    }
    true
}

fn build_old_tv_adjacency(
    board: &Board,
    idx: &CopperIndex,
    kinds: &[NodeKind],
    full_adj: &[Vec<usize>],
) -> Vec<Vec<usize>> {
    let n = kinds.len();
    let mut adj = vec![Vec::new(); n];
    let is_old_tv = |k: NodeKind| matches!(k, NodeKind::OldTrack(_) | NodeKind::OldVia(_));

    for u in 0..n {
        if !is_old_tv(kinds[u]) {
            continue;
        }
        for &v in &full_adj[u] {
            if v <= u || !is_old_tv(kinds[v]) {
                continue;
            }
            if !only_meet_inside_pad(board, idx, kinds, full_adj, u, v) {
                adj[u].push(v);
                adj[v].push(u);
            }
        }
    }
    adj
}

/// Returns `true` if `u` and `v` both touch a common pad `p` on a shared layer and their
/// contact points lie inside `p` (i.e. the path between `u` and `v` passes through `p`).
fn only_meet_inside_pad(
    board: &Board,
    idx: &CopperIndex,
    kinds: &[NodeKind],
    full_adj: &[Vec<usize>],
    u: usize,
    v: usize,
) -> bool {
    let common_pads: Vec<usize> = full_adj[u]
        .iter()
        .copied()
        .filter(|&w| kinds[w] == NodeKind::Pad && full_adj[v].contains(&w))
        .collect();
    if common_pads.is_empty() {
        return false;
    }

    let pts_u = item_anchor_points(board, kinds[u]);
    let pts_v = item_anchor_points(board, kinds[v]);
    let common_layers = idx.items[u].layers.intersect(idx.items[v].layers);

    for l in common_layers.iter() {
        let mut touching_pads = common_pads
            .iter()
            .copied()
            .filter(|&p| idx.items[p].layers.contains(l));
        let Some(first_pad) = touching_pads.next() else {
            continue;
        };
        let pads_on_l: Vec<usize> = std::iter::once(first_pad).chain(touching_pads).collect();

        // If any shared endpoint of u and v lies outside all common pads on `l`, they meet
        // outside the pad.
        let mut shared_outside = false;
        for &pu in &pts_u {
            for &pv in &pts_v {
                if pu == pv {
                    let probe = Prim::cap(pu, pu, 1);
                    let inside_any_pad = pads_on_l.iter().any(|&p| {
                        idx.gap_prims_item(std::slice::from_ref(&probe), l, p as u32, CONTACT_EPS_NM)
                            <= CONTACT_EPS_NM
                    });
                    if !inside_any_pad {
                        shared_outside = true;
                    }
                }
            }
        }
        if !shared_outside {
            return true;
        }
    }
    false
}

fn item_anchor_points(board: &Board, kind: NodeKind) -> Vec<Point> {
    match kind {
        NodeKind::OldTrack(ti) => {
            let (a, b) = board.tracks[ti].endpoints();
            vec![a, b]
        }
        NodeKind::OldVia(vi) => vec![board.vias[vi].pos],
        _ => Vec::new(),
    }
}

fn start_layers_for(route: &Route) -> LayerSet {
    if let Some(t) = route.tracks.first()
        && t.endpoints().0 == route.start
    {
        return LayerSet::single(t.layer);
    }
    if let Some(v) = route.vias.iter().find(|v| v.pos == route.start) {
        return LayerSet::single(v.layers.0).union(LayerSet::single(v.layers.1));
    }
    LayerSet::single(route.layer)
}

fn end_layers_for(route: &Route) -> LayerSet {
    let mut ls = LayerSet::single(route.layer);
    if let Some(v) = route.vias.iter().find(|v| v.pos == route.head) {
        ls = ls.union(LayerSet::single(v.layers.0)).union(LayerSet::single(v.layers.1));
    }
    ls
}

fn find_attachments(
    idx: &CopperIndex,
    kinds: &[NodeKind],
    full_adj: &[Vec<usize>],
    pt: Point,
    layers: LayerSet,
) -> Vec<usize> {
    let probe = Prim::cap(pt, pt, 1);
    let r = Rect::from_points(pt, pt).inflate(10);
    let mut out = Vec::new();
    let mut touched_pads = Vec::new();

    for (u, it) in idx.items.iter().enumerate() {
        let common = it.layers.intersect(layers);
        if common.is_empty() || !it.bbox.intersects(&r) {
            continue;
        }
        let touches = common.iter().any(|l| {
            idx.gap_prims_item(std::slice::from_ref(&probe), l, u as u32, CONTACT_EPS_NM)
                <= CONTACT_EPS_NM
        });
        if !touches {
            continue;
        }
        match kinds[u] {
            NodeKind::OldTrack(_) | NodeKind::OldVia(_) => out.push(u),
            NodeKind::Pad => touched_pads.push(u),
            _ => {}
        }
    }

    for p in touched_pads {
        for &w in &full_adj[p] {
            if matches!(kinds[w], NodeKind::OldTrack(_) | NodeKind::OldVia(_)) {
                out.push(w);
            }
        }
    }

    out.sort_unstable();
    out.dedup();
    out
}

/// What a path item meets on either side: a neighbouring item, or the route's own end point.
#[derive(Clone, Copy)]
enum Contact {
    Item(usize),
    Point(Point),
}

/// True when `before` and `after` both meet `track` nearest the same one of its two ends.
fn same_track_end(idx: &CopperIndex, track: &Track, before: Contact, after: Contact) -> bool {
    let (a, b) = track.endpoints();
    if a == b {
        return false;
    }
    let gap = |end: Point, c: Contact| -> f64 {
        match c {
            Contact::Point(p) => ((end.x - p.x) as f64).hypot((end.y - p.y) as f64),
            Contact::Item(v) => {
                idx.gap_prims_item(std::slice::from_ref(&Prim::cap(end, end, 1)), track.layer, v as u32, 1e9)
            }
        }
    };
    let nearer_a = |c: Contact| gap(a, c) < gap(b, c);
    let nearer_b = |c: Contact| gap(b, c) < gap(a, c);
    (nearer_a(before) && nearer_a(after)) || (nearer_b(before) && nearer_b(after))
}

fn shortest_old_path(
    adj: &[Vec<usize>],
    starts: &[usize],
    ends: &[usize],
    removed: &[bool],
    unremovable: &[bool],
) -> Option<Vec<usize>> {
    let n = adj.len();
    let mut dist = vec![u64::MAX; n];
    let mut prev = vec![usize::MAX; n];
    let mut heap = BinaryHeap::new();

    let node_cost = |u: usize| -> u64 { if unremovable[u] { 10_000 } else { 1 } };

    for &s in starts {
        if removed[s] {
            continue;
        }
        let c = node_cost(s);
        if c < dist[s] {
            dist[s] = c;
            heap.push(Reverse((c, s)));
        }
    }

    let mut best_end = None;
    while let Some(Reverse((d, u))) = heap.pop() {
        if d > dist[u] {
            continue;
        }
        if ends.binary_search(&u).is_ok() {
            best_end = Some(u);
            break;
        }
        for &v in &adj[u] {
            if removed[v] {
                continue;
            }
            let nd = d.saturating_add(node_cost(v));
            if nd < dist[v] {
                dist[v] = nd;
                prev[v] = u;
                heap.push(Reverse((nd, v)));
            }
        }
    }

    let mut cur = best_end?;
    let mut path = Vec::new();
    while cur != usize::MAX {
        path.push(cur);
        cur = prev[cur];
    }
    path.reverse();
    Some(path)
}

/// For each connected track endpoint on the net, lists the node indices of other items
/// touching that endpoint on the track's layer.
fn build_track_end_deps(board: &Board, idx: &CopperIndex, full_adj: &[Vec<usize>]) -> Vec<(usize, Vec<usize>)> {
    let mut deps = Vec::new();
    for (u, it) in idx.items.iter().enumerate() {
        let ItemRef::Track(ti) = it.item else {
            continue;
        };
        let t = &board.tracks[ti as usize];
        let (a, b) = t.endpoints();
        let radius = t.width / 2;
        let pts: &[Point] = if a == b { &[a] } else { &[a, b] };
        for &pt in pts {
            let probe = [Prim::cap(pt, pt, radius)];
            let touching: Vec<usize> = full_adj[u]
                .iter()
                .copied()
                .filter(|&j| {
                    idx.items[j].layers.contains(t.layer)
                        && !idx.items[j].hole_only
                        && idx.gap_prims_item(&probe, t.layer, j as u32, CONTACT_EPS_NM) <= CONTACT_EPS_NM
                })
                .collect();
            if !touching.is_empty() {
                deps.push((u, touching));
            }
        }
    }
    deps
}

/// For each via connected on >= 2 layers before removal, lists per-layer touching node indices.
fn build_via_layer_deps(board: &Board, idx: &CopperIndex, full_adj: &[Vec<usize>]) -> Vec<(usize, Vec<Vec<usize>>)> {
    let mut deps = Vec::new();
    for (u, it) in idx.items.iter().enumerate() {
        let ItemRef::Via(vi) = it.item else {
            continue;
        };
        let v = &board.vias[vi as usize];
        let mut layers_touching = Vec::new();
        for l in it.layers.iter() {
            let probe = [Prim::cap(v.pos, v.pos, v.size_on(l) / 2)];
            let touching: Vec<usize> = full_adj[u]
                .iter()
                .copied()
                .filter(|&j| {
                    idx.items[j].layers.contains(l)
                        && !idx.items[j].hole_only
                        && idx.gap_prims_item(&probe, l, j as u32, CONTACT_EPS_NM) <= CONTACT_EPS_NM
                })
                .collect();
            if !touching.is_empty() {
                layers_touching.push(touching);
            }
        }
        if layers_touching.len() >= 2 {
            deps.push((u, layers_touching));
        }
    }
    deps
}

/// Restore any nodes in `newly_removed` whose removal leaves a remaining track end unconnected
/// or a remaining multi-layer via connected on fewer than 2 layers.
fn restore_dangling(
    newly_removed: &[usize],
    track_end_deps: &[(usize, Vec<usize>)],
    via_layer_deps: &[(usize, Vec<Vec<usize>>)],
    removed: &mut [bool],
    unremovable: &mut [bool],
) -> bool {
    let mut marked_any = false;
    loop {
        let mut changed = false;
        for (u, touching) in track_end_deps {
            if removed[*u] || touching.iter().any(|&j| !removed[j]) {
                continue;
            }
            for &w in newly_removed {
                if removed[w] && touching.contains(&w) {
                    removed[w] = false;
                    unremovable[w] = true;
                    marked_any = true;
                    changed = true;
                }
            }
        }
        for (u, layers) in via_layer_deps {
            if removed[*u] {
                continue;
            }
            let active = layers.iter().filter(|l| l.iter().any(|&j| !removed[j])).count();
            if active >= 2 {
                continue;
            }
            for l in layers {
                if l.iter().any(|&j| !removed[j]) {
                    continue;
                }
                for &w in newly_removed {
                    if removed[w] && l.contains(&w) {
                        removed[w] = false;
                        unremovable[w] = true;
                        marked_any = true;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    marked_any
}
