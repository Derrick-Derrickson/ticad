//! Track and via cleanup operations with preview list (REQ_RTE_095, REQ_RTE_096, ARCH_ROUTE_006).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ticad_core::mech_owner::is_owned;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_geom::index::{pad_prims, track_prims, via_layers, CopperIndex, CopperItem};
use ticad_geom::net_tie::copper_item_connectable_from;
use ticad_geom::prim::{gap, pt_in_poly, pt_seg, ArcC};
use ticad_geom::{ItemRef, Prim, P};
use ticad_model::board::{Board, Pad, PadKind, Track, TrackGeom, Via};
use ticad_model::{LayerId, NetId, Point, Rect};

/// Target scope / filter for [`cleanup`] and [`cleanup_with_report`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CleanupScope {
    /// Clean up the entire board.
    #[default]
    Board,
    /// Clean up only items on the given net.
    Net(NetId),
    /// Clean up only items whose net belongs to the given net class name.
    NetClass(String),
    /// Clean up only items on the given copper layer.
    Layer(LayerId),
    /// Clean up only items whose UUIDs are in the selection.
    Selection(Vec<String>),
}

/// Options controlling which cleanup rules are enabled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupOptions {
    pub remove_single_layer_vias: bool,
    pub remove_dangling_tracks: bool,
    pub remove_tracks_inside_pads: bool,
    pub remove_duplicate_and_zero_length: bool,
    pub merge_collinear: bool,
    pub remove_shorting_tracks: bool,
}

impl Default for CleanupOptions {
    fn default() -> Self {
        Self {
            remove_single_layer_vias: true,
            remove_dangling_tracks: true,
            remove_tracks_inside_pads: true,
            remove_duplicate_and_zero_length: true,
            merge_collinear: true,
            remove_shorting_tracks: true,
        }
    }
}

/// Reason an item was flagged for cleanup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CleanupReason {
    SingleLayerVia,
    DanglingTrack,
    TrackInsidePad,
    DuplicateSegment,
    ZeroLengthSegment,
    CollinearMerge,
    ShortingNets,
}

impl CleanupReason {
    /// Human-readable label for the cleanup reason.
    pub fn label(self) -> &'static str {
        match self {
            Self::SingleLayerVia => "Single-layer via",
            Self::DanglingTrack => "Dangling track",
            Self::TrackInsidePad => "Track inside pad",
            Self::DuplicateSegment => "Duplicate segment",
            Self::ZeroLengthSegment => "Zero-length segment",
            Self::CollinearMerge => "Collinear merge",
            Self::ShortingNets => "Shorting nets",
        }
    }
}

/// Kind of copper item flagged by cleanup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CleanupItemKind {
    Track,
    Via,
}

impl CleanupItemKind {
    /// Human-readable label for the item kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::Track => "Track",
            Self::Via => "Via",
        }
    }
}

/// A single item in the cleanup preview list (REQ_RTE_096).
#[derive(Clone, Debug, PartialEq)]
pub struct CleanupItem {
    pub uuid: String,
    pub kind: CleanupItemKind,
    pub reason: CleanupReason,
    pub layer: String,
    pub net: String,
    pub bounds: Rect,
    pub endpoints: (Point, Point),
    pub summary: String,
}

/// Result of [`cleanup_with_report`]: preview items, operations to apply, and the skipped locked
/// and mechanically owned UUIDs.
#[derive(Clone, Debug, PartialEq)]
pub struct CleanupReport {
    pub items: Vec<CleanupItem>,
    pub ops: Vec<Op>,
    pub skipped_locked: Vec<String>,
    pub skipped_owned: Vec<String>,
}

/// Compute the cleanup operations for `scope` on `snapshot`, skipping locked and mechanically
/// owned items.
pub fn cleanup(snapshot: &Snapshot, scope: &CleanupScope, opts: &CleanupOptions) -> Vec<Op> {
    cleanup_with_report(snapshot, scope, opts).ops
}

/// Compute both the preview list and the exact operations to apply for `scope` on `snapshot`.
pub fn cleanup_with_report(
    snapshot: &Snapshot,
    scope: &CleanupScope,
    opts: &CleanupOptions,
) -> CleanupReport {
    let orig = &snapshot.board;
    let stack = orig.copper_stack();
    let orig_track_uuids: HashSet<String> = orig.tracks.iter().map(|t| t.uuid.clone()).collect();
    let orig_via_uuids: HashSet<String> = orig.vias.iter().map(|v| v.uuid.clone()).collect();

    let mut board = (**orig).clone();
    // Mechanically owned copper stays as locked copper does. The flag is set on the working
    // copy only; the operations come from the uuids that went or are new.
    for t in board.tracks.iter_mut() {
        t.locked |= is_owned(orig, &t.uuid);
    }
    for v in board.vias.iter_mut() {
        v.locked |= is_owned(orig, &v.uuid);
    }
    let scope_filter = ScopeFilter::from_scope(scope);
    let mut items: Vec<CleanupItem> = Vec::new();
    let mut skipped_locked_set: HashSet<String> = HashSet::new();
    let mut skipped_locked: Vec<String> = Vec::new();

    let mut record_locked = |uuid: &str| {
        if skipped_locked_set.insert(uuid.to_owned()) {
            skipped_locked.push(uuid.to_owned());
        }
    };

    // Phase A: Iterative removal passes until fixed point.
    let mut first_pass = true;
    loop {
        let mut changed = false;
        let idx: Arc<CopperIndex> = if first_pass {
            first_pass = false;
            snapshot
                .index()
                .cloned()
                .unwrap_or_else(|| Arc::new(CopperIndex::build(&board)))
        } else {
            Arc::new(CopperIndex::build(&board))
        };

        let mut rm_tracks = vec![false; board.tracks.len()];
        let mut rm_vias = vec![false; board.vias.len()];

        // 1. Zero-length and duplicate segments.
        if opts.remove_duplicate_and_zero_length {
            let mut seen: HashMap<TrackKey, usize> = HashMap::new();
            for (ti, t) in board.tracks.iter().enumerate() {
                if !track_in_scope(&board, t, &scope_filter) {
                    continue;
                }
                if is_zero_length(t) {
                    if t.locked {
                        record_locked(&t.uuid);
                        continue;
                    }
                    rm_tracks[ti] = true;
                    changed = true;
                    if orig_track_uuids.contains(&t.uuid) {
                        items.push(make_track_item(&board, t, CleanupReason::ZeroLengthSegment));
                    }
                    continue;
                }
                let key = TrackKey::from_track(t);
                if let Some(&prev_idx) = seen.get(&key) {
                    let prev = &board.tracks[prev_idx];
                    // Prefer keeping the locked or wider track.
                    let drop_curr = if prev.locked && !t.locked {
                        true
                    } else if t.locked && !prev.locked {
                        false
                    } else {
                        prev.width >= t.width
                    };
                    if drop_curr {
                        if t.locked {
                            record_locked(&t.uuid);
                        } else {
                            rm_tracks[ti] = true;
                            changed = true;
                            if orig_track_uuids.contains(&t.uuid) {
                                items.push(make_track_item(
                                    &board,
                                    t,
                                    CleanupReason::DuplicateSegment,
                                ));
                            }
                        }
                    } else if !prev.locked && track_in_scope(&board, prev, &scope_filter) {
                        rm_tracks[prev_idx] = true;
                        seen.insert(key, ti);
                        changed = true;
                        if orig_track_uuids.contains(&prev.uuid) {
                            items.push(make_track_item(
                                &board,
                                prev,
                                CleanupReason::DuplicateSegment,
                            ));
                        }
                    }
                } else {
                    seen.insert(key, ti);
                }
            }
        }

        // 2. Tracks shorting two nets.
        if opts.remove_shorting_tracks {
            for (ti, t) in board.tracks.iter().enumerate() {
                if rm_tracks[ti] || !track_in_scope(&board, t, &scope_filter) {
                    continue;
                }
                if track_shorts_nets(&board, &idx, ti, t, &rm_tracks, &rm_vias) {
                    if t.locked {
                        record_locked(&t.uuid);
                        continue;
                    }
                    rm_tracks[ti] = true;
                    changed = true;
                    if orig_track_uuids.contains(&t.uuid) {
                        items.push(make_track_item(&board, t, CleanupReason::ShortingNets));
                    }
                }
            }
        }

        // 3. Tracks wholly inside a pad.
        if opts.remove_tracks_inside_pads {
            for (ti, t) in board.tracks.iter().enumerate() {
                if rm_tracks[ti] || !track_in_scope(&board, t, &scope_filter) {
                    continue;
                }
                if track_inside_any_pad(&board, t) {
                    if t.locked {
                        record_locked(&t.uuid);
                        continue;
                    }
                    rm_tracks[ti] = true;
                    changed = true;
                    if orig_track_uuids.contains(&t.uuid) {
                        items.push(make_track_item(&board, t, CleanupReason::TrackInsidePad));
                    }
                }
            }
        }

        // 4. Vias joining copper on one layer only.
        if opts.remove_single_layer_vias {
            for (vi, v) in board.vias.iter().enumerate() {
                if rm_vias[vi] || !via_in_scope(&board, &stack, v, &scope_filter) {
                    continue;
                }
                if via_is_redundant(&board, &stack, &idx, vi, v, &rm_tracks, &rm_vias) {
                    if v.locked {
                        record_locked(&v.uuid);
                        continue;
                    }
                    rm_vias[vi] = true;
                    changed = true;
                    if orig_via_uuids.contains(&v.uuid) {
                        items.push(make_via_item(&board, v, CleanupReason::SingleLayerVia));
                    }
                }
            }
        }

        // 5. Dangling tracks.
        if opts.remove_dangling_tracks {
            for (ti, t) in board.tracks.iter().enumerate() {
                if rm_tracks[ti] || !track_in_scope(&board, t, &scope_filter) {
                    continue;
                }
                if track_is_dangling(&board, &stack, &idx, ti, t, &rm_tracks, &rm_vias) {
                    if t.locked {
                        record_locked(&t.uuid);
                        continue;
                    }
                    rm_tracks[ti] = true;
                    changed = true;
                    if orig_track_uuids.contains(&t.uuid) {
                        items.push(make_track_item(&board, t, CleanupReason::DanglingTrack));
                    }
                }
            }
        }

        if !changed {
            break;
        }

        // Apply removals to working board for next iteration.
        let mut ti = 0;
        board.tracks.retain(|_| {
            let keep = !rm_tracks[ti];
            ti += 1;
            keep
        });
        let mut vi = 0;
        board.vias.retain(|_| {
            let keep = !rm_vias[vi];
            vi += 1;
            keep
        });
    }

    // Phase B: Collinear segment merges.
    if opts.merge_collinear {
        let idx = CopperIndex::build(&board);
        let merged_uuids = merge_collinear_chains(&mut board, &stack, &idx, &scope_filter);
        for (t, uuid) in merged_uuids {
            if orig_track_uuids.contains(&uuid) {
                items.push(make_track_item(&board, &t, CleanupReason::CollinearMerge));
            }
        }
    }

    // Build exact Op list from diff between orig and working board.
    let final_track_uuids: HashSet<&str> = board.tracks.iter().map(|t| t.uuid.as_str()).collect();
    let final_via_uuids: HashSet<&str> = board.vias.iter().map(|v| v.uuid.as_str()).collect();

    let mut ops = Vec::new();
    for t in &orig.tracks {
        if !final_track_uuids.contains(t.uuid.as_str()) {
            ops.push(Op::RemoveTrack {
                uuid: t.uuid.clone(),
            });
        }
    }
    for v in &orig.vias {
        if !final_via_uuids.contains(v.uuid.as_str()) {
            ops.push(Op::RemoveVia {
                uuid: v.uuid.clone(),
            });
        }
    }
    for t in &board.tracks {
        if !orig_track_uuids.contains(&t.uuid) {
            ops.push(Op::AddTrack(t.clone()));
        }
    }

    // An item that is locked itself is reported as locked.
    let locked: HashSet<&str> = orig
        .tracks
        .iter()
        .filter(|t| t.locked)
        .map(|t| t.uuid.as_str())
        .chain(orig.vias.iter().filter(|v| v.locked).map(|v| v.uuid.as_str()))
        .collect();
    let (skipped_owned, skipped_locked) = skipped_locked
        .into_iter()
        .partition(|u| is_owned(orig, u) && !locked.contains(u.as_str()));

    CleanupReport {
        items,
        ops,
        skipped_locked,
        skipped_owned,
    }
}

enum ScopeFilter<'a> {
    Board,
    Net(NetId),
    NetClass(&'a str),
    Layer(LayerId),
    Selection(HashSet<&'a str>),
}

impl<'a> ScopeFilter<'a> {
    fn from_scope(scope: &'a CleanupScope) -> Self {
        match scope {
            CleanupScope::Board => Self::Board,
            CleanupScope::Net(n) => Self::Net(*n),
            CleanupScope::NetClass(s) => Self::NetClass(s.as_str()),
            CleanupScope::Layer(l) => Self::Layer(*l),
            CleanupScope::Selection(uuids) => {
                Self::Selection(uuids.iter().map(String::as_str).collect())
            }
        }
    }
}

fn track_in_scope(b: &Board, t: &Track, scope: &ScopeFilter<'_>) -> bool {
    match scope {
        ScopeFilter::Board => true,
        ScopeFilter::Net(net) => t.net == *net,
        ScopeFilter::NetClass(name) => b.netclass_for(t.net).is_some_and(|nc| nc.name == *name),
        ScopeFilter::Layer(layer) => t.layer == *layer,
        ScopeFilter::Selection(uuids) => uuids.contains(t.uuid.as_str()),
    }
}

fn via_in_scope(b: &Board, stack: &[LayerId], v: &Via, scope: &ScopeFilter<'_>) -> bool {
    match scope {
        ScopeFilter::Board => true,
        ScopeFilter::Net(net) => v.net == *net,
        ScopeFilter::NetClass(name) => b.netclass_for(v.net).is_some_and(|nc| nc.name == *name),
        ScopeFilter::Layer(layer) => via_layers(stack, v).contains(*layer),
        ScopeFilter::Selection(uuids) => uuids.contains(v.uuid.as_str()),
    }
}

fn is_zero_length(t: &Track) -> bool {
    match t.geom {
        TrackGeom::Segment { a, b } => a == b,
        TrackGeom::Arc { start, mid, end } => start == mid && mid == end,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TrackKey {
    Segment {
        layer: LayerId,
        net: NetId,
        a: Point,
        b: Point,
    },
    Arc {
        layer: LayerId,
        net: NetId,
        start: Point,
        mid: Point,
        end: Point,
    },
}

impl TrackKey {
    fn from_track(t: &Track) -> Self {
        match t.geom {
            TrackGeom::Segment { a, b } => {
                let (p0, p1) = if (a.x, a.y) <= (b.x, b.y) {
                    (a, b)
                } else {
                    (b, a)
                };
                Self::Segment {
                    layer: t.layer,
                    net: t.net,
                    a: p0,
                    b: p1,
                }
            }
            TrackGeom::Arc { start, mid, end } => {
                let (s, e) = if (start.x, start.y) <= (end.x, end.y) {
                    (start, end)
                } else {
                    (end, start)
                };
                Self::Arc {
                    layer: t.layer,
                    net: t.net,
                    start: s,
                    mid,
                    end: e,
                }
            }
        }
    }
}

fn track_bbox(t: &Track) -> Rect {
    let prims = track_prims(t);
    let mut r = prims[0].bbox();
    for p in &prims[1..] {
        r = r.union(&p.bbox());
    }
    r
}

fn via_bbox(v: &Via) -> Rect {
    let r = v.size / 2;
    Rect {
        min: Point::new(v.pos.x - r, v.pos.y - r),
        max: Point::new(v.pos.x + r, v.pos.y + r),
    }
}

fn point_inside_pad_prim(p: P, margin: f64, prim: &Prim) -> bool {
    match prim {
        Prim::Cap { a, b, r } => pt_seg(p, *a, *b) + margin <= *r + 1.0,
        Prim::Poly { pts } => {
            if !pt_in_poly(p, pts) {
                return false;
            }
            if margin <= 0.0 {
                return true;
            }
            let n = pts.len();
            for i in 0..n {
                let j = (i + 1) % n;
                if pt_seg(p, pts[i], pts[j]) + 1.0 < margin {
                    return false;
                }
            }
            true
        }
        Prim::Arc { .. } => false,
    }
}

fn track_inside_pad(t: &Track, pad: &Pad) -> bool {
    if pad.net != t.net
        || pad.kind == PadKind::NpThruHole
        || pad.kind.is_aperture_only()
        || !pad.layers.contains(t.layer)
    {
        return false;
    }
    let prims = pad_prims(pad);
    let half_w = t.width as f64 / 2.0;
    match t.geom {
        TrackGeom::Segment { a, b } => {
            let pa: P = a.into();
            let pb: P = b.into();
            prims.iter().any(|prim| {
                point_inside_pad_prim(pa, half_w, prim) && point_inside_pad_prim(pb, half_w, prim)
            })
        }
        TrackGeom::Arc { start, mid, end } => {
            let Some(arc) = ArcC::from_3pts(start.into(), mid.into(), end.into()) else {
                let pa: P = start.into();
                let pb: P = end.into();
                return prims.iter().any(|prim| {
                    point_inside_pad_prim(pa, half_w, prim)
                        && point_inside_pad_prim(pb, half_w, prim)
                });
            };
            prims.iter().any(|prim| {
                (0..=8).all(|k| {
                    let pt = arc.point(k as f64 / 8.0);
                    point_inside_pad_prim(pt, half_w, prim)
                })
            })
        }
    }
}

fn track_inside_any_pad(b: &Board, t: &Track) -> bool {
    for fp in &b.footprints {
        for pad in &fp.pads {
            if track_inside_pad(t, pad) {
                return true;
            }
        }
    }
    false
}

fn is_active_item(ci: &CopperItem, rm_tracks: &[bool], rm_vias: &[bool]) -> bool {
    match ci.item {
        ItemRef::Track(i) => !rm_tracks[i as usize],
        ItemRef::Via(i) => !rm_vias[i as usize],
        _ => true,
    }
}

/// A via is redundant when it joins copper on at most one layer and everything it touches on
/// that layer stays joined without it.
fn via_is_redundant(
    b: &Board,
    stack: &[LayerId],
    idx: &CopperIndex,
    vi: usize,
    v: &Via,
    rm_tracks: &[bool],
    rm_vias: &[bool],
) -> bool {
    let span = via_layers(stack, v);
    let self_ref = ItemRef::Via(vi as u32);
    let bbox = via_bbox(v);
    let pos: P = v.pos.into();
    let mut connected: Option<(LayerId, Vec<usize>, bool)> = None;

    for &layer in stack {
        if !span.contains(layer) {
            continue;
        }
        let r = v.size_on(layer).max(v.drill) as f64 / 2.0;
        let v_prim = Prim::Cap { a: pos, b: pos, r };
        let mut touched = touched_copper(
            idx,
            layer,
            v.net,
            self_ref,
            std::slice::from_ref(&v_prim),
            bbox,
            rm_tracks,
            rm_vias,
        );
        touched.extend(idx.net_fills_containing(layer, v.net, pos).map(|fi| fi as usize));
        let in_zone = in_net_zone_outline(b, layer, v.net, pos);

        if touched.is_empty() && !in_zone {
            continue;
        }
        if connected.is_some() {
            return false;
        }
        connected = Some((layer, touched, in_zone));
    }

    connected.is_none_or(|(layer, touched, in_zone)| {
        !removal_disconnects(b, idx, layer, v.net, &touched, in_zone)
    })
}

fn point_in_zone_outline(z: &ticad_model::board::Zone, p: P) -> bool {
    let Some(outer) = z.outline.first() else {
        return false;
    };
    let outer_p: Vec<P> = outer.iter().copied().map(Into::into).collect();
    if !pt_in_poly(p, &outer_p) {
        return false;
    }
    !z.outline[1..].iter().any(|hole| {
        let hole_p: Vec<P> = hole.iter().copied().map(Into::into).collect();
        pt_in_poly(p, &hole_p)
    })
}

fn in_net_zone_outline(b: &Board, layer: LayerId, net: NetId, p: P) -> bool {
    b.zones.iter().any(|z| {
        z.keepout.is_none()
            && z.net == net
            && z.layers.contains(layer)
            && point_in_zone_outline(z, p)
    })
}

fn net_zone_contains(b: &Board, idx: &CopperIndex, layer: LayerId, net: NetId, pt: Point) -> bool {
    let p: P = pt.into();
    idx.net_fills_containing(layer, net, p).next().is_some() || in_net_zone_outline(b, layer, net, p)
}

fn endpoint_connected(
    b: &Board,
    idx: &CopperIndex,
    t: &Track,
    ti: usize,
    pt: Point,
    rm_tracks: &[bool],
    rm_vias: &[bool],
) -> bool {
    let r = (t.width as f64 / 2.0).max(1.0);
    let pt_prim = Prim::Cap {
        a: pt.into(),
        b: pt.into(),
        r,
    };
    let bbox = pt_prim.bbox();
    let self_ref = ItemRef::Track(ti as u32);
    let mut entries = Vec::new();
    idx.query_nonfill(t.layer, &bbox, &mut entries);
    if entries.iter().any(|&(item_idx, prim_idx)| {
        let ci = &idx.items[item_idx as usize];
        ci.item != self_ref
            && ci.net == t.net
            && is_active_item(ci, rm_tracks, rm_vias)
            && gap(&pt_prim, &ci.prims[prim_idx as usize]) <= 0.0
    }) {
        return true;
    }
    net_zone_contains(b, idx, t.layer, t.net, pt)
}

fn items_touch(a: &CopperItem, b: &CopperItem) -> bool {
    // Zone fills carry their outline in `fill` rather than in `prims`.
    let fill_prim = |ci: &CopperItem| {
        ci.fill.as_ref().map(|f| Prim::Poly { pts: f.pts.clone() })
    };
    let (fa, fb) = (fill_prim(a), fill_prim(b));
    let pa = fa.as_ref().map_or(a.prims.as_slice(), std::slice::from_ref);
    let pb = fb.as_ref().map_or(b.prims.as_slice(), std::slice::from_ref);
    pa.iter().any(|x| pb.iter().any(|y| gap(x, y) <= 0.0))
}

/// Indices of the active same-net non-fill items on `layer` that `prims` touch.
#[allow(clippy::too_many_arguments)]
fn touched_copper(
    idx: &CopperIndex,
    layer: LayerId,
    net: NetId,
    self_ref: ItemRef,
    prims: &[Prim],
    bbox: Rect,
    rm_tracks: &[bool],
    rm_vias: &[bool],
) -> Vec<usize> {
    let mut entries = Vec::new();
    idx.query_nonfill(layer, &bbox, &mut entries);

    let mut touched: Vec<usize> = Vec::new();
    let mut seen_refs: Vec<ItemRef> = Vec::new();
    for &(item_idx, prim_idx) in &entries {
        let ci = &idx.items[item_idx as usize];
        if ci.item == self_ref || ci.net != net || !is_active_item(ci, rm_tracks, rm_vias) {
            continue;
        }
        if prims
            .iter()
            .any(|p| gap(p, &ci.prims[prim_idx as usize]) <= 0.0)
            && !seen_refs.contains(&ci.item)
        {
            seen_refs.push(ci.item);
            touched.push(item_idx as usize);
        }
    }
    touched
}

/// Whether removing an item would disconnect the `touched` copper (and, with `in_zone`, the
/// not yet filled same-net zone) that it touches on `layer`.
fn removal_disconnects(
    b: &Board,
    idx: &CopperIndex,
    layer: LayerId,
    net: NetId,
    touched: &[usize],
    in_zone: bool,
) -> bool {
    let n = touched.len();
    if n == 0 || (n == 1 && !in_zone) {
        return false;
    }
    if n == 1 {
        let ci = &idx.items[touched[0]];
        if matches!(ci.item, ItemRef::ZoneFill { .. }) {
            return false;
        }
        let item_pt = ci.prims.first().map(|p| match p {
            Prim::Cap { a, .. } => *a,
            Prim::Arc { c, rad, a0, .. } => P::new(c.x + rad * a0.cos(), c.y + rad * a0.sin()),
            Prim::Poly { pts } => pts.first().copied().unwrap_or(P::new(0.0, 0.0)),
        });
        return !item_pt.is_some_and(|p| in_net_zone_outline(b, layer, net, p));
    }

    // Check if all touched copper items are already connected to each other
    // by direct contact (e.g. a pad and a track meeting at the same junction
    // where a stub branches off).
    let mut visited = vec![false; n];
    let mut stack = vec![0usize];
    visited[0] = true;
    let mut count = 1usize;
    while let Some(u) = stack.pop() {
        let cu = &idx.items[touched[u]];
        for v in 0..n {
            if !visited[v] && items_touch(cu, &idx.items[touched[v]]) {
                visited[v] = true;
                count += 1;
                stack.push(v);
            }
        }
    }
    count < n
}

fn track_bridges_disconnected_copper(
    b: &Board,
    idx: &CopperIndex,
    ti: usize,
    t: &Track,
    rm_tracks: &[bool],
    rm_vias: &[bool],
) -> bool {
    let mut touched = touched_copper(
        idx,
        t.layer,
        t.net,
        ItemRef::Track(ti as u32),
        &track_prims(t),
        track_bbox(t),
        rm_tracks,
        rm_vias,
    );

    let (a, b_pt) = t.endpoints();
    let mid = match t.geom {
        TrackGeom::Segment { a, b } => Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
        TrackGeom::Arc { mid, .. } => mid,
    };
    let mut in_zone = false;
    for pt in [a, mid, b_pt] {
        for fi in idx.net_fills_containing(t.layer, t.net, pt.into()) {
            if !touched.contains(&(fi as usize)) {
                touched.push(fi as usize);
            }
        }
        in_zone = in_zone || in_net_zone_outline(b, t.layer, t.net, pt.into());
    }

    removal_disconnects(b, idx, t.layer, t.net, &touched, in_zone)
}

fn track_is_dangling(
    b: &Board,
    _stack: &[LayerId],
    idx: &CopperIndex,
    ti: usize,
    t: &Track,
    rm_tracks: &[bool],
    rm_vias: &[bool],
) -> bool {
    let (a, b_pt) = t.endpoints();
    let a_conn = endpoint_connected(b, idx, t, ti, a, rm_tracks, rm_vias);
    let b_conn = endpoint_connected(b, idx, t, ti, b_pt, rm_tracks, rm_vias);
    if a_conn && b_conn {
        return false;
    }
    !track_bridges_disconnected_copper(b, idx, ti, t, rm_tracks, rm_vias)
}

fn track_shorts_nets(
    b: &Board,
    idx: &CopperIndex,
    ti: usize,
    t: &Track,
    rm_tracks: &[bool],
    rm_vias: &[bool],
) -> bool {
    let prims = track_prims(t);
    let bbox = track_bbox(t);
    let self_ref = ItemRef::Track(ti as u32);
    let mut entries = Vec::new();
    idx.query_nonfill(t.layer, &bbox, &mut entries);

    for &(item_idx, prim_idx) in &entries {
        let ci = &idx.items[item_idx as usize];
        if ci.item == self_ref || ci.net == t.net || !is_active_item(ci, rm_tracks, rm_vias) {
            continue;
        }
        if copper_item_connectable_from(b, ci, t.net) {
            continue;
        }
        if prims.iter().any(|tp| gap(tp, &ci.prims[prim_idx as usize]) <= 0.0) {
            return true;
        }
    }

    // Zone fills are not shorts: a current fill is cut back from other-net copper, so overlap
    // only means the fill is stale and needs a refill.
    false
}

fn merge_collinear_chains(
    board: &mut Board,
    _stack: &[LayerId],
    idx: &CopperIndex,
    scope: &ScopeFilter<'_>,
) -> Vec<(Track, String)> {
    // Map (layer, point) -> indices of tracks in `board.tracks` having that endpoint.
    let mut endpoint_tracks: HashMap<(LayerId, Point), Vec<usize>> = HashMap::new();
    for (ti, t) in board.tracks.iter().enumerate() {
        let (a, b) = t.endpoints();
        endpoint_tracks.entry((t.layer, a)).or_default().push(ti);
        if b != a {
            endpoint_tracks.entry((t.layer, b)).or_default().push(ti);
        }
    }

    let mut consumed = vec![false; board.tracks.len()];
    let mut removed_originals: Vec<(Track, String)> = Vec::new();
    let mut new_tracks: Vec<Track> = Vec::new();

    // Helper: check if any pad, via, or zone fill touches `pt` on `layer` (if so, don't merge across it).
    let has_non_track_junction = |layer: LayerId, net: NetId, pt: Point| -> bool {
        let pt_prim = Prim::Cap {
            a: pt.into(),
            b: pt.into(),
            r: 1.0,
        };
        let mut entries = Vec::new();
        idx.query_nonfill(layer, &pt_prim.bbox(), &mut entries);
        entries.iter().any(|&(item_idx, prim_idx)| {
            let ci = &idx.items[item_idx as usize];
            !matches!(ci.item, ItemRef::Track(_))
                && ci.net == net
                && gap(&pt_prim, &ci.prims[prim_idx as usize]) <= 0.0
        })
    };

    for start_idx in 0..board.tracks.len() {
        if consumed[start_idx] {
            continue;
        }
        let t0 = &board.tracks[start_idx];
        let TrackGeom::Segment { a, b } = t0.geom else {
            continue;
        };
        if a == b || t0.locked || !track_in_scope(board, t0, scope) {
            continue;
        }

        // Try extending from both ends (a and b).
        let mut chain = vec![start_idx];
        let mut end_a = a;
        let mut end_b = b;
        consumed[start_idx] = true;

        loop {
            let mut extended = false;
            // Extend from end_b
            if let Some(cands) = endpoint_tracks.get(&(t0.layer, end_b))
                && cands.len() == 2
                && !has_non_track_junction(t0.layer, t0.net, end_b)
            {
                for &ci in cands {
                    if consumed[ci] {
                        continue;
                    }
                    let tc = &board.tracks[ci];
                    if let TrackGeom::Segment { a: ca, b: cb } = tc.geom
                        && !tc.locked
                        && tc.layer == t0.layer
                        && tc.net == t0.net
                        && tc.width == t0.width
                        && track_in_scope(board, tc, scope)
                    {
                        let next_pt = if ca == end_b { cb } else { ca };
                        if are_collinear_same_dir(end_a, end_b, next_pt) {
                            consumed[ci] = true;
                            chain.push(ci);
                            end_b = next_pt;
                            extended = true;
                            break;
                        }
                    }
                }
            }
            // Extend from end_a
            if let Some(cands) = endpoint_tracks.get(&(t0.layer, end_a))
                && cands.len() == 2
                && !has_non_track_junction(t0.layer, t0.net, end_a)
            {
                for &ci in cands {
                    if consumed[ci] {
                        continue;
                    }
                    let tc = &board.tracks[ci];
                    if let TrackGeom::Segment { a: ca, b: cb } = tc.geom
                        && !tc.locked
                        && tc.layer == t0.layer
                        && tc.net == t0.net
                        && tc.width == t0.width
                        && track_in_scope(board, tc, scope)
                    {
                        let prev_pt = if ca == end_a { cb } else { ca };
                        if are_collinear_same_dir(prev_pt, end_a, end_b) {
                            consumed[ci] = true;
                            chain.push(ci);
                            end_a = prev_pt;
                            extended = true;
                            break;
                        }
                    }
                }
            }
            if !extended {
                break;
            }
        }

        if chain.len() > 1 {
            for &ci in &chain {
                let orig_t = board.tracks[ci].clone();
                let uuid = orig_t.uuid.clone();
                removed_originals.push((orig_t, uuid));
            }
            new_tracks.push(Track {
                geom: TrackGeom::Segment { a: end_a, b: end_b },
                width: t0.width,
                layer: t0.layer,
                net: t0.net,
                locked: false,
                uuid: new_uuid(),
            });
        } else {
            consumed[start_idx] = false;
        }
    }

    if !new_tracks.is_empty() {
        let mut ti = 0;
        board.tracks.retain(|_| {
            let keep = !consumed[ti];
            ti += 1;
            keep
        });
        for t in new_tracks {
            board.tracks.push(t);
        }
    }

    removed_originals
}

fn are_collinear_same_dir(a: Point, b: Point, c: Point) -> bool {
    let dx1 = (b.x - a.x) as f64;
    let dy1 = (b.y - a.y) as f64;
    let dx2 = (c.x - b.x) as f64;
    let dy2 = (c.y - b.y) as f64;
    let len1 = dx1.hypot(dy1);
    let len2 = dx2.hypot(dy2);
    if len1 == 0.0 || len2 == 0.0 {
        return false;
    }
    let cross = (dx1 * dy2 - dy1 * dx2).abs();
    let dot = dx1 * dx2 + dy1 * dy2;
    dot > 0.0 && cross <= 1e-6 * len1 * len2
}

fn net_display_name(b: &Board, net: NetId) -> String {
    b.net_name(net).to_owned()
}

fn make_track_item(b: &Board, t: &Track, reason: CleanupReason) -> CleanupItem {
    let (a, b_pt) = t.endpoints();
    let summary = format!(
        "Track ({:.2}, {:.2}) -> ({:.2}, {:.2})",
        a.x as f64 / 1e6,
        a.y as f64 / 1e6,
        b_pt.x as f64 / 1e6,
        b_pt.y as f64 / 1e6,
    );
    CleanupItem {
        uuid: t.uuid.clone(),
        kind: CleanupItemKind::Track,
        reason,
        layer: t.layer.name().to_owned(),
        net: net_display_name(b, t.net),
        bounds: track_bbox(t),
        endpoints: (a, b_pt),
        summary,
    }
}

fn make_via_item(b: &Board, v: &Via, reason: CleanupReason) -> CleanupItem {
    let summary = format!(
        "Via at ({:.2}, {:.2})",
        v.pos.x as f64 / 1e6,
        v.pos.y as f64 / 1e6,
    );
    CleanupItem {
        uuid: v.uuid.clone(),
        kind: CleanupItemKind::Via,
        reason,
        layer: format!("{}-{}", v.layers.0.name(), v.layers.1.name()),
        net: net_display_name(b, v.net),
        bounds: via_bbox(v),
        endpoints: (v.pos, v.pos),
        summary,
    }
}
