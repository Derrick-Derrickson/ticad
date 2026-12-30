//! Push-and-shove: a new segment pushes other nets' tracks aside instead of being rejected.
//!
//! The model follows KiCad's interactive router. A *line* is a chain of same-net,
//! same-layer tracks between fixed points (pads, vias, branch points, free ends). A line in
//! the way is reshaped around an octagonal hull of the pushing segment, inflated by the
//! required clearance plus half of both widths, on the side the line already lies. Its ends
//! never move, so connectivity is unchanged. Whatever the moved line now hits is found with a
//! region DRC (exact rules, custom rules included): another net's track is pushed in turn;
//! anything fixed (pad, locked item, the route being drawn) makes the push fail.
//!
//! A via in the way (or one holding the end of a line that must move) is moved straight away
//! from the pusher until it clears, taking the ends of its attached tracks with it; a moved via
//! pushes whatever it then hits, like a moved line.

use crate::locked::is_protected;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;
use crate::line::{self, f, pt, Line, ReshapeError};

/// The edit a successful push makes.
#[derive(Debug, Clone, Default)]
pub struct Pushed {
    /// Uuids of the original tracks that were reshaped away.
    pub removed: Vec<String>,
    /// Their replacements.
    pub added: Vec<Track>,
    /// Nets whose tracks moved.
    pub nets: Vec<NetId>,
    /// Lines reshaped.
    pub lines: usize,
    /// Uuids of the original vias that moved.
    pub removed_vias: Vec<String>,
    /// The vias at their new positions.
    pub added_vias: Vec<Via>,
}

/// Options for [`push_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShoveOptions {
    /// Maximum number of lines or vias to push in one operation.
    pub max_lines: usize,
    /// Whether vias may be moved as part of a push (when `false`, vias are fixed obstacles).
    pub shove_vias: bool,
}

impl Default for ShoveOptions {
    fn default() -> Self {
        Self { max_lines: 6, shove_vias: true }
    }
}

/// Push other nets' tracks out of the way of `seg`. `pending` are the route's uncommitted
/// tracks and vias (fixed: they may not be pushed). At most `max_lines` lines are reshaped.
pub fn push(b: &Board, pending: &[Track], pending_vias: &[Via], seg: &Track, max_lines: usize) -> Result<Pushed, String> {
    push_with_options(b, pending, pending_vias, seg, ShoveOptions { max_lines, shove_vias: true })
}

/// Push other nets' tracks (and optionally vias) out of the way of `seg`.
pub fn push_with_options(
    b: &Board,
    pending: &[Track],
    pending_vias: &[Via],
    seg: &Track,
    options: ShoveOptions,
) -> Result<Pushed, String> {
    push_movers(
        b,
        pending,
        pending_vias,
        std::slice::from_ref(seg),
        &[],
        options,
    )
}

/// Push other nets' tracks (and optionally vias) out of the way of a set of moving
/// `mover_tracks` and `mover_vias` (all treated as depth-0 pushers that do not push each other).
pub fn push_movers(
    b: &Board,
    fixed_tracks: &[Track],
    fixed_vias: &[Via],
    mover_tracks: &[Track],
    mover_vias: &[Via],
    options: ShoveOptions,
) -> Result<Pushed, String> {
    push_movers_inner(b, fixed_tracks, fixed_vias, mover_tracks, mover_vias, options, false)
}

/// Push other nets' tracks (and optionally vias) out of the way of a coupled set of
/// `mover_tracks` and `mover_vias` treated as one, so members are never pushed apart and a
/// shared obstacle is reshaped once for the entire set.
pub fn push_set(
    b: &Board,
    fixed_tracks: &[Track],
    fixed_vias: &[Via],
    mover_tracks: &[Track],
    mover_vias: &[Via],
    options: ShoveOptions,
) -> Result<Pushed, String> {
    push_movers_inner(b, fixed_tracks, fixed_vias, mover_tracks, mover_vias, options, true)
}

fn push_movers_inner(
    b: &Board,
    fixed_tracks: &[Track],
    fixed_vias: &[Via],
    mover_tracks: &[Track],
    mover_vias: &[Via],
    options: ShoveOptions,
    couple_set: bool,
) -> Result<Pushed, String> {
    if mover_tracks.is_empty() && mover_vias.is_empty() {
        return Ok(Pushed::default());
    }
    let max_lines = options.max_lines;
    let mut work = b.clone();
    let mut fixed: HashSet<String> = HashSet::new();
    let mut initial_movers: HashSet<String> = HashSet::new();
    let mut movers: HashMap<String, usize> = HashMap::new();
    for t in fixed_tracks {
        let mut t = t.clone();
        if t.uuid.is_empty() {
            t.uuid = new_uuid();
        }
        fixed.insert(t.uuid.clone());
        work.tracks.push(t);
    }
    for v in fixed_vias {
        let mut v = v.clone();
        if v.uuid.is_empty() {
            v.uuid = new_uuid();
        }
        fixed.insert(v.uuid.clone());
        work.vias.push(v);
    }
    let mut area = Rect::EMPTY;
    for t in mover_tracks {
        let mut t = t.clone();
        if t.uuid.is_empty() {
            t.uuid = new_uuid();
        }
        area = area.union(&ticad_model::geom::track_bbox(&t));
        initial_movers.insert(t.uuid.clone());
        movers.insert(t.uuid.clone(), 0);
        work.tracks.push(t);
    }
    for v in mover_vias {
        let mut v = v.clone();
        if v.uuid.is_empty() {
            v.uuid = new_uuid();
        }
        area = area.union(&Rect::from_points(v.pos, v.pos).inflate(v.size));
        initial_movers.insert(v.uuid.clone());
        movers.insert(v.uuid.clone(), 0);
        work.vias.push(v);
    }

    let original: HashSet<String> = b.tracks.iter().map(|t| t.uuid.clone()).collect();
    let original_vias: HashSet<String> = b.vias.iter().map(|v| v.uuid.clone()).collect();
    let mut removed: Vec<String> = Vec::new();
    let mut removed_vias: Vec<String> = Vec::new();
    let mut nets: Vec<NetId> = Vec::new();
    let (mut lines, mut vias_moved) = (0, 0);
    let copper_on = ticad_drc::DrcConfig::from_board(&work)
        .is_enabled("copper_clearance", ticad_drc::DrcMode::Online);
    for _ in 0..max_lines * 3 + 3 {
        let viol = if copper_on {
            let idx = CopperIndex::build(&work);
            let opt = ticad_drc::DrcOptions {
                region: Some(area.inflate(1_000_000)),
                skip_unconnected: true,
                mode: ticad_drc::DrcMode::Online,
            };
            ticad_drc::copper_clearance(&work, &idx, &opt)
        } else {
            Vec::new()
        };
        let uuid_of = |it: ItemRef| match it {
            ItemRef::Track(i) => Some(work.tracks[i as usize].uuid.as_str()),
            ItemRef::Via(i) => Some(work.vias[i as usize].uuid.as_str()),
            _ => None,
        };
        // A violation between something that moved and something else.
        // Zone fills are not obstacles while routing (they are refilled afterwards).
        let hit = viol.iter().filter(|v| !v.items.iter().any(|i| matches!(i, ItemRef::ZoneFill { .. }))).find_map(|v| {
            let (a, c) = (v.items[0], v.items[1]);
            let ad = uuid_of(a).and_then(|u| movers.get(u).copied());
            let cd = uuid_of(c).and_then(|u| movers.get(u).copied());
            match (ad, cd) {
                (Some(da), None) => Some((a, c, v.required.unwrap_or(0), v.kind, da)),
                (None, Some(dc)) => Some((c, a, v.required.unwrap_or(0), v.kind, dc)),
                // Two moved items: the lower-depth (closer to seg) item always pushes the deeper one.
                (Some(da), Some(dc)) if dc < da => Some((c, a, v.required.unwrap_or(0), v.kind, dc)),
                (Some(da), Some(_)) => Some((a, c, v.required.unwrap_or(0), v.kind, da)),
                _ => None,
            }
        });
        let Some((mover, other, req, kind, mover_depth)) = hit else {
            // Clean: everything that moved clears everything else. A pushed net must still be
            // connected exactly as before (a track attached mid-segment would come loose).
            let mut check = work.clone();
            check.tracks.retain(|t| !fixed.contains(&t.uuid) && !initial_movers.contains(&t.uuid));
            check.vias.retain(|v| !fixed.contains(&v.uuid) && !initial_movers.contains(&v.uuid));
            let count = |bd: &Board, n: NetId| ticad_conn::ratsnest(bd).iter().filter(|e| e.net == n).count();
            for &n in &nets {
                if count(&check, n) != count(b, n) {
                    return Err(format!("pushing [{}] would disconnect it (something joins it mid-track)", b.net_name(n)));
                }
            }
            let added: Vec<Track> = work.tracks.iter().filter(|t| movers.contains_key(&t.uuid) && !initial_movers.contains(&t.uuid)).cloned().collect();
            let added_vias: Vec<Via> = work.vias.iter().filter(|v| movers.contains_key(&v.uuid) && !initial_movers.contains(&v.uuid)).cloned().collect();
            let snap = Snapshot::new(0, Arc::new(b.clone()));
            let mut ops_list: Vec<Op> = Vec::new();
            for u in &removed {
                ops_list.push(Op::RemoveTrack { uuid: u.clone() });
            }
            for u in &removed_vias {
                ops_list.push(Op::RemoveVia { uuid: u.clone() });
            }
            for t in work.tracks.iter().filter(|t| fixed.contains(&t.uuid) || movers.contains_key(&t.uuid)) {
                ops_list.push(Op::AddTrack(t.clone()));
            }
            for v in work.vias.iter().filter(|v| fixed.contains(&v.uuid) || movers.contains_key(&v.uuid)) {
                ops_list.push(Op::AddVia(v.clone()));
            }
            let viols = line::verify(&snap, &ops_list, area.inflate(1_000_000))?;
            if let Some(v) = viols
                .iter()
                .filter(|v| !v.items.iter().any(|i| matches!(i, ItemRef::ZoneFill { .. })))
                .find(|v| v.item_uuids.iter().any(|u| movers.contains_key(u)))
            {
                let owned = work.footprints.iter().any(|f| {
                    work.mechanical_owner.contains(&f.uuid) && f.pads.iter().any(|p| v.item_uuids.contains(&p.uuid))
                });
                let why = if owned { "blocked by a mechanically owned footprint: " } else { "" };
                return Err(format!("{why}push verification failed: {}", v.describe()));
            }
            return Ok(Pushed { removed, added, nets, lines, removed_vias, added_vias });
        };
        // The pushing item as a track (a via pushes as a dot as wide as its pad).
        let pusher = match mover {
            ItemRef::Track(mi) => work.tracks[mi as usize].clone(),
            ItemRef::Via(vi) => {
                let v = &work.vias[vi as usize];
                Track { geom: TrackGeom::Segment { a: v.pos, b: v.pos }, width: v.size, layer: v.layers.0, net: v.net, locked: false, uuid: v.uuid.clone() }
            }
            _ => return Err("a moved item is neither a track nor a via".into()),
        };
        let mut st = State { fixed: &fixed, initial_movers: &initial_movers, original: &original, original_vias: &original_vias, movers: &mut movers, child_depth: mover_depth + 1, removed: &mut removed, removed_vias: &mut removed_vias, area: &mut area };
        if let ItemRef::Via(vi) = other {
            if !options.shove_vias {
                return Err(format!("blocked by {} (via shoving is off)", ticad_drc::describe(&work, other)));
            }
            if lines + vias_moved >= max_lines {
                return Err(format!("would need to push more than {max_lines} lines"));
            }
            // A hole clearance is measured to the via's drill, anything else to its pad.
            let v = &work.vias[vi as usize];
            let r = if kind == "hole_clearance" { v.drill / 2 } else { v.size / 2 };
            let net = v.net;
            if couple_set && mover_depth == 0 {
                push_via_from_set(
                    &mut work,
                    vi as usize,
                    mover_tracks,
                    mover_vias,
                    &pusher,
                    req,
                    r,
                    &mut st,
                )?;
            } else {
                push_via(&mut work, vi as usize, &pusher, req as f64 + (pusher.width / 2 + r) as f64 + 20_000.0, &mut st)?;
            }
            if !nets.contains(&net) {
                nets.push(net);
            }
            vias_moved += 1;
            continue;
        }
        let ItemRef::Track(oi) = other else {
            let why = match other {
                ItemRef::Pad { fp, .. } if work.mechanical_owner.contains(&work.footprints[fp as usize].uuid) => "mechanically owned ",
                _ => "",
            };
            return Err(format!("blocked by {why}{}", ticad_drc::describe(&work, other)));
        };
        let o = &work.tracks[oi as usize];
        // Fixed geometry (the route, locked tracks, the new segment) cannot move; a line that was
        // already pushed can be pushed again.
        let owned = work.mechanical_owner.contains(&o.uuid);
        if fixed.contains(&o.uuid) || initial_movers.contains(&o.uuid) || is_protected(&work, o) {
            let why = if owned { "mechanically owned " } else if is_protected(&work, o) { "locked " } else if initial_movers.contains(&o.uuid) { "the dragged copper itself: " } else { "the route's own " };
            return Err(format!("blocked by {why}{}", ticad_drc::describe(&work, other)));
        }
        if lines + vias_moved >= max_lines {
            return Err(format!("would need to push more than {max_lines} lines"));
        }
        let line = Line::assemble_segments(&work, oi as usize);
        let reshape_res = if couple_set && mover_depth == 0 {
            reshape_around_set(&line, mover_tracks, mover_vias, &work.copper_stack(), req)
        } else {
            line::reshape(&line, &pusher, req)
        };
        let new_pts = match reshape_res {
            Ok(p) => p,
            Err(ReshapeError::EndHeld(end)) => {
                // The line's end sits too close to the pusher. If a via of its own net holds it
                // there, move the via (and the line's end with it) and look again.
                let (net, w) = (o.net, o.width);
                let Some(vi) = work.vias.iter().position(|v| v.net == net && v.pos.dist(end) <= (v.size / 2) as f64) else {
                    return Err("the pushed track ends too close to the new segment (a pad holds it)".into());
                };
                if !options.shove_vias {
                    return Err(format!("blocked by {} (via shoving is off)", ticad_drc::describe(&work, ItemRef::Via(vi as u32))));
                }
                let r = work.vias[vi].size / 2;
                // Far enough for both the via and the track leaving it.
                if couple_set && mover_depth == 0 {
                    push_via_from_set(
                        &mut work,
                        vi,
                        mover_tracks,
                        mover_vias,
                        &pusher,
                        req,
                        r.max(w / 2),
                        &mut st,
                    )?;
                } else {
                    let d = req as f64 + (pusher.width / 2 + r.max(w / 2)) as f64 + 20_000.0;
                    push_via(&mut work, vi, &pusher, d, &mut st)?;
                }
                if !nets.contains(&net) {
                    nets.push(net);
                }
                vias_moved += 1;
                continue;
            }
            Err(ReshapeError::Failed(why)) => return Err(why),
        };
        // Replace the line's tracks with the reshaped polyline.
        let proto = work.tracks[oi as usize].clone();
        let gone: HashSet<String> = line.tracks.iter().map(|&i| work.tracks[i].uuid.clone()).collect();
        for u in &gone {
            movers.remove(u);
            if original.contains(u) {
                removed.push(u.clone());
            }
        }
        work.tracks.retain(|t| !gone.contains(&t.uuid));
        for t in line::reassemble(&proto, &new_pts) {
            area = area.union(&ticad_model::geom::track_bbox(&t));
            movers.insert(t.uuid.clone(), mover_depth + 1);
            work.tracks.push(t);
        }
        if !nets.contains(&proto.net) {
            nets.push(proto.net);
        }
        lines += 1;
    }
    Err("push did not converge".into())
}

/// Bookkeeping shared by the push steps.
struct State<'a> {
    fixed: &'a HashSet<String>,
    initial_movers: &'a HashSet<String>,
    original: &'a HashSet<String>,
    original_vias: &'a HashSet<String>,
    movers: &'a mut HashMap<String, usize>,
    child_depth: usize,
    removed: &'a mut Vec<String>,
    removed_vias: &'a mut Vec<String>,
    area: &'a mut Rect,
}

/// Move via `vi` straight away from `pusher` until its centre is `d` from the pusher's axis,
/// dragging the ends of the tracks attached to it.
fn push_via(work: &mut Board, vi: usize, pusher: &Track, d: f64, st: &mut State) -> Result<(), String> {
    let v = work.vias[vi].clone();
    let owned = work.mechanical_owner.contains(&v.uuid);
    if st.fixed.contains(&v.uuid) || st.initial_movers.contains(&v.uuid) || is_protected(work, &v) {
        let why = if owned { "mechanically owned " } else if is_protected(work, &v) { "locked " } else if st.initial_movers.contains(&v.uuid) { "the dragged via itself: " } else { "the route's own " };
        return Err(format!("blocked by {why}{}", ticad_drc::describe(work, ItemRef::Via(vi as u32))));
    }
    let (pa, pb) = pusher.endpoints();
    let (a, b, c) = (f(pa), f(pb), f(v.pos));
    // Closest point of the pusher's axis to the via.
    let ab = (b.0 - a.0, b.1 - a.1);
    let l2 = ab.0 * ab.0 + ab.1 * ab.1;
    let t = if l2 > 0.0 { (((c.0 - a.0) * ab.0 + (c.1 - a.1) * ab.1) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = (a.0 + t * ab.0, a.1 + t * ab.1);
    let mut n = (c.0 - q.0, c.1 - q.1);
    let len = (n.0 * n.0 + n.1 * n.1).sqrt();
    if len < 1.0 {
        // Dead centre: go sideways from the pusher's direction.
        let al = l2.sqrt();
        if al < 1.0 {
            return Err("the via sits exactly on the pushing via".into());
        }
        n = (-ab.1 / al, ab.0 / al);
    } else {
        n = (n.0 / len, n.1 / len);
    }
    let new_pos = pt((q.0 + n.0 * d, q.1 + n.1 * d));
    move_via_to(work, vi, new_pos, st)
}

/// Move via `vi` away from the entire coupled mover set so it clears all members in one step.
#[allow(clippy::too_many_arguments)]
fn push_via_from_set(
    work: &mut Board,
    vi: usize,
    mover_tracks: &[Track],
    mover_vias: &[Via],
    fallback_pusher: &Track,
    req: Nm,
    via_radius: Nm,
    st: &mut State,
) -> Result<(), String> {
    let v = work.vias[vi].clone();
    let owned = work.mechanical_owner.contains(&v.uuid);
    if st.fixed.contains(&v.uuid) || st.initial_movers.contains(&v.uuid) || is_protected(work, &v) {
        let why = if owned { "mechanically owned " } else if is_protected(work, &v) { "locked " } else if st.initial_movers.contains(&v.uuid) { "the dragged via itself: " } else { "the route's own " };
        return Err(format!("blocked by {why}{}", ticad_drc::describe(work, ItemRef::Via(vi as u32))));
    }
    let stack = work.copper_stack();
    let v_span = ticad_geom::index::via_layers(&stack, &v);
    let c = f(v.pos);

    let active_tracks: Vec<&Track> = mover_tracks
        .iter()
        .filter(|t| v_span.contains(t.layer))
        .collect();
    let active_vias: Vec<&Via> = mover_vias
        .iter()
        .filter(|mv| !ticad_geom::index::via_layers(&stack, mv).intersect(v_span).is_empty())
        .collect();

    let (axis_a, axis_b) = set_axis(&active_tracks)
        .unwrap_or_else(|| {
            let (pa, pb) = fallback_pusher.endpoints();
            (f(pa), f(pb))
        });
    let ab = (axis_b.0 - axis_a.0, axis_b.1 - axis_a.1);
    let l2 = ab.0 * ab.0 + ab.1 * ab.1;
    let t = if l2 > 0.0 {
        (((c.0 - axis_a.0) * ab.0 + (c.1 - axis_a.1) * ab.1) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = (axis_a.0 + t * ab.0, axis_a.1 + t * ab.1);
    let mut n = (c.0 - q.0, c.1 - q.1);
    let len = (n.0 * n.0 + n.1 * n.1).sqrt();
    if len < 1.0 {
        let al = l2.sqrt();
        if al < 1.0 {
            return Err("the via sits exactly on the pushing via".into());
        }
        n = (-ab.1 / al, ab.0 / al);
    } else {
        n = (n.0 / len, n.1 / len);
    }

    // Find the largest shift along `n` needed to clear every active member in the set.
    let mut best_shift = 0.0_f64;
    for mt in &active_tracks {
        let (ma, mb) = mt.endpoints();
        let (fa, fb) = (f(ma), f(mb));
        let mab = (fb.0 - fa.0, fb.1 - fa.1);
        let ml2 = mab.0 * mab.0 + mab.1 * mab.1;
        let mt_t = if ml2 > 0.0 {
            (((c.0 - fa.0) * mab.0 + (c.1 - fa.1) * mab.1) / ml2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mq = (fa.0 + mt_t * mab.0, fa.1 + mt_t * mab.1);
        let d = req as f64 + (mt.width / 2 + via_radius) as f64 + 20_000.0;
        let proj = (c.0 - mq.0) * n.0 + (c.1 - mq.1) * n.1;
        let needed = d - proj;
        if needed > best_shift {
            best_shift = needed;
        }
    }
    for mv in &active_vias {
        let mc = f(mv.pos);
        let d = req as f64 + (mv.size / 2 + via_radius) as f64 + 20_000.0;
        let proj = (c.0 - mc.0) * n.0 + (c.1 - mc.1) * n.1;
        let needed = d - proj;
        if needed > best_shift {
            best_shift = needed;
        }
    }
    if best_shift <= 0.0 {
        best_shift = req as f64 + (fallback_pusher.width / 2 + via_radius) as f64 + 20_000.0;
    }

    let new_pos = pt((c.0 + n.0 * best_shift, c.1 + n.1 * best_shift));
    move_via_to(work, vi, new_pos, st)
}

fn move_via_to(work: &mut Board, vi: usize, new_pos: Point, st: &mut State) -> Result<(), String> {
    let v = work.vias[vi].clone();
    let delta = new_pos - v.pos;
    // Tracks of the via's net ending on it follow it.
    let stack = work.copper_stack();
    let span = ticad_geom::index::via_layers(&stack, &v);
    let mut moved: Vec<Track> = Vec::new();
    let mut gone: HashSet<String> = HashSet::new();
    for t in work.tracks.iter().filter(|t| t.net == v.net && span.contains(t.layer)) {
        let (ta, tb) = t.endpoints();
        let r = (v.size / 2) as f64;
        let (ma, mb) = (ta.dist(v.pos) <= r, tb.dist(v.pos) <= r);
        if !ma && !mb {
            continue;
        }
        if st.fixed.contains(&t.uuid) || st.initial_movers.contains(&t.uuid) || is_protected(work, t) {
            return Err(format!("blocked by {}: a fixed track ends on the via that would have to move", ticad_drc::describe(work, ItemRef::Via(vi as u32))));
        }
        let TrackGeom::Segment { .. } = t.geom else {
            return Err("an arc ends on the via that would have to move".into());
        };
        let na = if ma { ta + delta } else { ta };
        let nb = if mb { tb + delta } else { tb };
        gone.insert(t.uuid.clone());
        if na != nb {
            moved.push(Track { geom: TrackGeom::Segment { a: na, b: nb }, uuid: new_uuid(), locked: false, ..t.clone() });
        }
    }
    for u in &gone {
        st.movers.remove(u);
        if st.original.contains(u) {
            st.removed.push(u.clone());
        }
    }
    work.tracks.retain(|t| !gone.contains(&t.uuid));
    for t in moved {
        *st.area = st.area.union(&ticad_model::geom::track_bbox(&t));
        st.movers.insert(t.uuid.clone(), st.child_depth);
        work.tracks.push(t);
    }
    if st.original_vias.contains(&v.uuid) {
        st.removed_vias.push(v.uuid.clone());
    }
    st.movers.remove(&v.uuid);
    let nv = Via { pos: new_pos, uuid: new_uuid(), locked: false, ..v };
    *st.area = st.area.union(&Rect::from_points(nv.pos, nv.pos).inflate(nv.size));
    st.movers.insert(nv.uuid.clone(), st.child_depth);
    let id = work.vias.id_at(vi).expect("via index in range");
    work.vias.replace(id, nv);
    Ok(())
}

/// Compute an average directed axis `(a, b)` for a set of tracks on the same layer.
fn set_axis(tracks: &[&Track]) -> Option<(line::F, line::F)> {
    let first = tracks.first()?;
    let (fa, fb) = first.endpoints();
    let (p0, p1) = (f(fa), f(fb));
    let ref_dir = (p1.0 - p0.0, p1.1 - p0.1);
    let (mut sx0, mut sy0, mut sx1, mut sy1) = (0.0, 0.0, 0.0, 0.0);
    let mut count = 0.0;
    for t in tracks {
        let (ta, tb) = t.endpoints();
        let (mut a, mut b) = (f(ta), f(tb));
        let d = (b.0 - a.0, b.1 - a.1);
        if d.0 * ref_dir.0 + d.1 * ref_dir.1 < 0.0 {
            std::mem::swap(&mut a, &mut b);
        }
        sx0 += a.0;
        sy0 += a.1;
        sx1 += b.0;
        sy1 += b.1;
        count += 1.0;
    }
    if count > 0.0 {
        Some(((sx0 / count, sy0 / count), (sx1 / count, sy1 / count)))
    } else {
        None
    }
}

/// Counter-clockwise convex hull of 2D points.
fn convex_hull(mut v: Vec<line::F>) -> Vec<line::F> {
    v.sort_by(|p, q| p.partial_cmp(q).unwrap());
    v.dedup();
    let mut lower: Vec<line::F> = Vec::new();
    for &p in &v {
        while lower.len() >= 2 && line::cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<line::F> = Vec::new();
    for &p in v.iter().rev() {
        while upper.len() >= 2 && line::cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Reshape `line` around the combined convex hull of all coupled mover tracks and vias on `line.layer`.
fn reshape_around_set(
    line: &Line,
    mover_tracks: &[Track],
    mover_vias: &[Via],
    stack: &[LayerId],
    req: Nm,
) -> Result<Vec<Point>, ReshapeError> {
    if line.pts.len() < 2 {
        return Err(ReshapeError::Failed("empty line".into()));
    }
    let active_tracks: Vec<&Track> = mover_tracks
        .iter()
        .filter(|t| t.layer == line.layer)
        .collect();
    let active_vias: Vec<&Via> = mover_vias
        .iter()
        .filter(|v| ticad_geom::index::via_layers(stack, v).contains(line.layer))
        .collect();

    if active_tracks.len() == 1 && active_vias.is_empty() {
        return line::reshape(line, active_tracks[0], req);
    }

    let mut hull_pts: Vec<line::F> = Vec::new();
    for t in &active_tracks {
        let (pa, pb) = t.endpoints();
        let d = req as f64 + (line.width as f64 + t.width as f64) / 2.0 + 20_000.0;
        hull_pts.extend(line::hull(f(pa), f(pb), d));
    }
    for v in &active_vias {
        let c = f(v.pos);
        let d = req as f64 + (line.width as f64 + v.size as f64) / 2.0 + 20_000.0;
        hull_pts.extend(line::hull(c, c, d));
    }
    if hull_pts.is_empty() {
        return Err(ReshapeError::Failed("no active mover geometry on layer".into()));
    }

    let h = convex_hull(hull_pts);
    let pts: Vec<line::F> = line.pts.iter().map(|&p| f(p)).collect();
    if line::inside(&h, pts[0]) {
        return Err(ReshapeError::EndHeld(line.pts[0]));
    }
    if line::inside(&h, *pts.last().unwrap()) {
        return Err(ReshapeError::EndHeld(*line.pts.last().unwrap()));
    }

    let mut xs: Vec<(usize, f64, usize, line::F)> = Vec::new();
    for i in 0..pts.len() - 1 {
        for e in 0..h.len() {
            if let Some((t, _)) = line::seg_x(pts[i], pts[i + 1], h[e], h[(e + 1) % h.len()]) {
                let p = (
                    pts[i].0 + t * (pts[i + 1].0 - pts[i].0),
                    pts[i].1 + t * (pts[i + 1].1 - pts[i].1),
                );
                xs.push((i, t, e, p));
            }
        }
    }
    xs.sort_by(|a, c| (a.0, a.1).partial_cmp(&(c.0, c.1)).unwrap());
    if xs.len() < 2 {
        return Err(ReshapeError::Failed(
            "could not find where the track meets the push hull".into(),
        ));
    }

    let (ein, eout) = (xs[0], *xs.last().unwrap());
    let n = h.len();
    let ccw: Vec<line::F> = {
        let mut v = vec![ein.3];
        let mut e = ein.2;
        while e != eout.2 {
            e = (e + 1) % n;
            v.push(h[e]);
        }
        v.push(eout.3);
        v
    };
    let cw: Vec<line::F> = {
        let mut v = vec![ein.3];
        let mut e = ein.2;
        while e != eout.2 {
            v.push(h[e]);
            e = (e + n - 1) % n;
        }
        v.push(eout.3);
        v
    };

    let removed: Vec<line::F> = pts[ein.0 + 1..=eout.0].to_vec();
    let len = |v: &[line::F]| {
        v.windows(2)
            .map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt())
            .sum::<f64>()
    };
    let around = if let Some((axis_a, axis_b)) = set_axis(&active_tracks)
        && axis_a != axis_b
        && !removed.is_empty()
    {
        let side = |v: &[line::F]| {
            let m = v.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
            let m = (m.0 / v.len() as f64, m.1 / v.len() as f64);
            line::cross(axis_a, axis_b, m)
        };
        let line_side = side(&removed);
        let path_side = |v: &[line::F]| {
            if v.len() > 2 {
                side(&v[1..v.len() - 1])
            } else {
                side(v)
            }
        };
        if line_side.abs() > 1.0 {
            if path_side(&ccw).signum() == line_side.signum() {
                ccw
            } else {
                cw
            }
        } else if len(&ccw) <= len(&cw) {
            ccw
        } else {
            cw
        }
    } else if len(&ccw) <= len(&cw) {
        ccw
    } else {
        cw
    };

    let mut out: Vec<line::F> = pts[..=ein.0].to_vec();
    out.extend(around);
    out.extend_from_slice(&pts[eout.0 + 1..]);

    let mut ip: Vec<Point> = Vec::new();
    for p in out {
        let q = pt(p);
        if ip.last() != Some(&q) {
            ip.push(q);
        }
    }
    let mut k = 1;
    while k + 1 < ip.len() {
        let (a, m, c) = (f(ip[k - 1]), f(ip[k]), f(ip[k + 1]));
        let l = ((c.0 - a.0).powi(2) + (c.1 - a.1).powi(2)).sqrt().max(1.0);
        if (line::cross(a, m, c) / l).abs() < 5.0 {
            ip.remove(k);
        } else {
            k += 1;
        }
    }
    *ip.first_mut().unwrap() = line.pts[0];
    *ip.last_mut().unwrap() = *line.pts.last().unwrap();
    Ok(ip)
}
