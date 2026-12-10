//! Component move with attached tracks: stretch and re-route (T2.542, REQ_BRD_104,
//! REQ_BRD_105, REQ_RTE_082, ARCH_ROUTE_002, ARCH_PLACE_001).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use ticad_core::{new_uuid, ops, Op, Snapshot};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::geom::{pad_bbox, track_bbox};
use ticad_model::item::Item;
use ticad_model::{Board, LayerId, NetId, Point, Rect, Track, TrackGeom, Via};

use crate::line::{self, Line};
use crate::session::plan_waypoints;
use crate::settings::{ConflictMode, CornerStyle, Posture, RouteOptions, RouteSettings};
use crate::shove;
use crate::walk::{self, Pending};

/// How tracks attached to a moved component's pads are handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackMoveMode {
    /// Leave attached tracks in place (default for `edit.move`).
    #[default]
    Leave,
    /// Move track endpoints on the component's pads with it, re-angling only the last segments.
    Stretch,
    /// Drag the attached lines with the router's drag so the result is re-legalised against rules.
    Reroute,
}

/// Parse a `tracks` parameter value (`leave`, `stretch`, or `reroute`).
pub fn parse_track_move_mode(raw: &str) -> Result<TrackMoveMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "leave" => Ok(TrackMoveMode::Leave),
        "stretch" => Ok(TrackMoveMode::Stretch),
        "reroute" | "re-route" => Ok(TrackMoveMode::Reroute),
        other => Err(format!(
            "tracks must be 'leave', 'stretch', or 'reroute', not '{other}'"
        )),
    }
}

/// Output of [`drag_component`]: operations for one commit and any non-fatal warnings.
#[derive(Debug, Clone, Default)]
pub struct DragComponentResult {
    pub ops: Vec<Op>,
    pub warnings: Vec<String>,
}

/// Update tracks attached to `moved_footprints` (pairs of `(footprint_uuid, delta)`),
/// returning the track/via operations for one commit and any warnings.
///
/// Tracks in `already_moved_tracks` (e.g. moved as part of a room or multi-selection) are skipped.
/// Locked tracks are never modified and are reported in `warnings`.
/// In `Reroute` mode, if re-routing fails for a line, its attached tracks are left stretched
/// and reported in `warnings` — never deleted.
pub fn drag_component(
    snapshot: &Snapshot,
    moved_footprints: &[(String, Point)],
    already_moved_tracks: &HashSet<String>,
    mode: TrackMoveMode,
    conflict: ConflictMode,
) -> Result<DragComponentResult, String> {
    if mode == TrackMoveMode::Leave || moved_footprints.is_empty() {
        return Ok(DragComponentResult::default());
    }

    let orig = &*snapshot.board;
    let mut delta_by_fp: HashMap<&str, Point> = HashMap::new();
    for (uuid, delta) in moved_footprints {
        if *delta != Point::ZERO {
            delta_by_fp.insert(uuid.as_str(), *delta);
        }
    }
    if delta_by_fp.is_empty() {
        return Ok(DragComponentResult::default());
    }

    let endpoint_delta = |net: NetId, layer: LayerId, p: Point| -> Option<Point> {
        for (fp_uuid, &delta) in &delta_by_fp {
            let Some(idx) = orig.footprints.by_uuid(fp_uuid) else {
                continue;
            };
            let fp = &orig.footprints[idx];
            if fp.pads.iter().any(|pd| {
                pd.net == net && pd.layers.contains(layer) && pad_bbox(pd).contains(p)
            }) {
                return Some(delta);
            }
        }
        None
    };

    if mode == TrackMoveMode::Stretch {
        let mut out = DragComponentResult::default();
        for t in &orig.tracks {
            if already_moved_tracks.contains(&t.uuid) {
                continue;
            }
            let (a, b) = t.endpoints();
            let da = endpoint_delta(t.net, t.layer, a);
            let db = endpoint_delta(t.net, t.layer, b);
            if da.is_none() && db.is_none() {
                continue;
            }
            if t.locked {
                out.warnings
                    .push(format!("track '{}' is locked; left in place", t.uuid));
                continue;
            }
            out.ops.push(Op::Replace(Item::Track(stretch_track(
                t,
                da.unwrap_or(Point::ZERO),
                db.unwrap_or(Point::ZERO),
            ))));
        }
        return Ok(out);
    }

    // Reroute mode: build a working board with the moved footprints already at their new positions.
    let mut work = orig.clone();
    for (fp_uuid, &delta) in &delta_by_fp {
        if let Some(idx) = work.footprints.by_uuid(fp_uuid) {
            let mut fp = work.footprints[idx].clone();
            fp.pos = fp.pos + delta;
            for p in &mut fp.pads {
                p.pos = p.pos + delta;
            }
            work.footprints.replace(idx, fp);
        }
    }

    let orig_track_uuids: HashSet<String> = orig.tracks.iter().map(|t| t.uuid.clone()).collect();
    let orig_via_uuids: HashSet<String> = orig.vias.iter().map(|v| v.uuid.clone()).collect();

    let mut handled_tracks = already_moved_tracks.clone();
    let mut warnings = Vec::new();
    let mut acc = OpAccumulator::new(orig_track_uuids, orig_via_uuids);

    for ti in 0..orig.tracks.len() {
        let t = &orig.tracks[ti];
        if handled_tracks.contains(&t.uuid) {
            continue;
        }
        let (a, b) = t.endpoints();
        let da = endpoint_delta(t.net, t.layer, a);
        let db = endpoint_delta(t.net, t.layer, b);
        if da.is_none() && db.is_none() {
            continue;
        }
        if t.locked {
            handled_tracks.insert(t.uuid.clone());
            warnings.push(format!("track '{}' is locked; left in place", t.uuid));
            continue;
        }

        let line = Line::assemble(orig, ti);
        if line.tracks.is_empty() {
            handled_tracks.insert(t.uuid.clone());
            continue;
        }
        let line_uuids: Vec<String> = line
            .tracks
            .iter()
            .map(|&idx| orig.tracks[idx].uuid.clone())
            .collect();
        for u in &line_uuids {
            handled_tracks.insert(u.clone());
        }

        let orig_start = line.pts[0];
        let orig_end = *line.pts.last().unwrap();
        let d_start = endpoint_delta(line.net, line.layer, orig_start).unwrap_or(Point::ZERO);
        let d_end = endpoint_delta(line.net, line.layer, orig_end).unwrap_or(Point::ZERO);
        if d_start == Point::ZERO && d_end == Point::ZERO {
            continue;
        }
        let new_start = orig_start + d_start;
        let new_end = orig_end + d_end;

        let proto = orig.tracks[line.tracks[0]].clone();
        let reroute_res = if new_start == new_end {
            Err("moved pad coincides with far endpoint".to_string())
        } else {
            try_reroute_line(&work, snapshot.rev, &line_uuids, &proto, new_start, new_end, conflict)
        };

        match reroute_res {
            Ok(line_ops) => {
                for op in &line_ops {
                    ops::apply(&mut work, op.clone())
                        .map_err(|e| format!("component reroute op failed: {e}"))?;
                }
                acc.extend(line_ops);
            }
            Err(reason) => {
                // Fallback: leave attached tracks stretched and report, never delete.
                let mut stretched_any = false;
                for &idx in &line.tracks {
                    let lt = &orig.tracks[idx];
                    let (la, lb) = lt.endpoints();
                    let lda = endpoint_delta(lt.net, lt.layer, la).unwrap_or(Point::ZERO);
                    let ldb = endpoint_delta(lt.net, lt.layer, lb).unwrap_or(Point::ZERO);
                    if lda != Point::ZERO || ldb != Point::ZERO {
                        let stretched = stretch_track(lt, lda, ldb);
                        let op = Op::Replace(Item::Track(stretched));
                        ops::apply(&mut work, op.clone())
                            .map_err(|e| format!("component stretch fallback failed: {e}"))?;
                        acc.push(op);
                        stretched_any = true;
                    }
                }
                if stretched_any {
                    warnings.push(format!(
                        "could not reroute track '{}' ({reason}); left stretched",
                        t.uuid
                    ));
                }
            }
        }
    }

    Ok(DragComponentResult {
        ops: acc.into_ops(),
        warnings,
    })
}

fn stretch_track(t: &Track, da: Point, db: Point) -> Track {
    let mut next = t.clone();
    next.geom = match &t.geom {
        TrackGeom::Segment { a, b } => TrackGeom::Segment {
            a: *a + da,
            b: *b + db,
        },
        TrackGeom::Arc { start, mid, end } => {
            if da == db {
                TrackGeom::Arc {
                    start: *start + da,
                    mid: *mid + da,
                    end: *end + db,
                }
            } else {
                TrackGeom::Segment {
                    a: *start + da,
                    b: *end + db,
                }
            }
        }
    };
    next
}

fn simplify_pts(pts: Vec<Point>) -> Vec<Point> {
    let mut dedup: Vec<Point> = Vec::with_capacity(pts.len());
    for p in pts {
        if dedup.last() != Some(&p) {
            dedup.push(p);
        }
    }
    dedup
}

fn line_region(b: &Board, removed_uuids: &[String], new_tracks: &[Track]) -> Rect {
    let mut region = Rect::EMPTY;
    for u in removed_uuids {
        if let Some(t) = b.tracks.iter().find(|t| &t.uuid == u) {
            region = region.union(&track_bbox(t));
        }
    }
    for t in new_tracks {
        region = region.union(&track_bbox(t));
    }
    region.inflate(2_000_000)
}

fn verify_line_ops(
    work_snap: &Snapshot,
    ops_list: &[Op],
    region: Rect,
    watch_uuids: &HashSet<String>,
) -> Result<(), String> {
    let viols = line::verify(work_snap, ops_list, region)?;
    if let Some(v) = viols
        .iter()
        .filter(|v| !v.items.iter().any(|i| matches!(i, ItemRef::ZoneFill { .. })))
        .find(|v| v.item_uuids.iter().any(|u| watch_uuids.contains(u)))
    {
        return Err(v.describe());
    }
    Ok(())
}

fn try_reroute_line(
    work: &Board,
    rev: u64,
    removed_uuids: &[String],
    proto: &Track,
    new_start: Point,
    new_end: Point,
    conflict: ConflictMode,
) -> Result<Vec<Op>, String> {
    let work_snap = Snapshot::new(rev, Arc::new(work.clone()));

    let mut raw_pts = vec![new_start];
    raw_pts.extend(plan_waypoints(
        new_start,
        new_end,
        CornerStyle::Deg45,
        Posture::Auto,
    ));
    let pts = simplify_pts(raw_pts);
    if pts.len() < 2 {
        return Err("empty reroute path".into());
    }
    let direct_tracks = line::reassemble(proto, &pts);
    let region = line_region(work, removed_uuids, &direct_tracks);

    // 1. Try direct 45-degree waypoints first (avoids unnecessary shoves).
    let mut direct_ops: Vec<Op> = removed_uuids
        .iter()
        .cloned()
        .map(|uuid| Op::RemoveTrack { uuid })
        .collect();
    let direct_watch: HashSet<String> = direct_tracks.iter().map(|t| t.uuid.clone()).collect();
    direct_ops.extend(direct_tracks.iter().cloned().map(Op::AddTrack));
    if verify_line_ops(&work_snap, &direct_ops, region, &direct_watch).is_ok() {
        return Ok(direct_ops);
    }

    if conflict == ConflictMode::Reject || conflict == ConflictMode::Stop {
        return Err("reroute path blocked".into());
    }

    // 2. Try push-and-shove if enabled.
    if matches!(conflict, ConflictMode::Shove | ConflictMode::HugAndPush)
        && let Ok(shoved_ops) = try_shove_line(work, &work_snap, removed_uuids, &direct_tracks, region)
    {
        return Ok(shoved_ops);
    }

    // 3. Fall back to walkaround (try both directions).
    try_walk_line(work, &work_snap, removed_uuids, proto, new_start, new_end)
        .or_else(|_| try_walk_line(work, &work_snap, removed_uuids, proto, new_end, new_start))
}

fn try_shove_line(
    work: &Board,
    work_snap: &Snapshot,
    removed_uuids: &[String],
    new_tracks: &[Track],
    mut region: Rect,
) -> Result<Vec<Op>, String> {
    let orig_track_uuids: HashSet<String> = work.tracks.iter().map(|t| t.uuid.clone()).collect();
    let orig_via_uuids: HashSet<String> = work.vias.iter().map(|v| v.uuid.clone()).collect();
    let removed_set: HashSet<String> = removed_uuids.iter().cloned().collect();

    let mut shove_board = work.clone();
    shove_board.tracks.retain(|t| !removed_set.contains(&t.uuid));

    let mut placed: Vec<Track> = Vec::new();
    let mut all_removed_tracks: Vec<String> = removed_uuids.to_vec();
    let mut all_removed_vias: Vec<String> = Vec::new();
    let mut extra_tracks: Vec<Track> = Vec::new();
    let mut extra_vias: Vec<Via> = Vec::new();

    for seg in new_tracks {
        let p = shove::push(&shove_board, &placed, &[], seg, 8)?;
        for u in &p.removed {
            shove_board.tracks.retain(|t| &t.uuid != u);
            extra_tracks.retain(|t| &t.uuid != u);
            if orig_track_uuids.contains(u) && !all_removed_tracks.contains(u) {
                all_removed_tracks.push(u.clone());
            }
        }
        for u in &p.removed_vias {
            shove_board.vias.retain(|v| &v.uuid != u);
            extra_vias.retain(|v| &v.uuid != u);
            if orig_via_uuids.contains(u) && !all_removed_vias.contains(u) {
                all_removed_vias.push(u.clone());
            }
        }
        for t in p.added {
            region = region.union(&track_bbox(&t));
            shove_board.tracks.push(t.clone());
            if let Some(pos) = extra_tracks.iter().position(|x| x.uuid == t.uuid) {
                extra_tracks[pos] = t;
            } else {
                extra_tracks.push(t);
            }
        }
        for v in p.added_vias {
            shove_board.vias.push(v.clone());
            if let Some(pos) = extra_vias.iter().position(|x| x.uuid == v.uuid) {
                extra_vias[pos] = v;
            } else {
                extra_vias.push(v);
            }
        }
        placed.push(seg.clone());
    }

    let mut ops_list: Vec<Op> = Vec::new();
    for uuid in all_removed_tracks {
        ops_list.push(Op::RemoveTrack { uuid });
    }
    for uuid in all_removed_vias {
        ops_list.push(Op::RemoveVia { uuid });
    }
    let mut watch: HashSet<String> = HashSet::new();
    for t in new_tracks {
        watch.insert(t.uuid.clone());
        ops_list.push(Op::AddTrack(t.clone()));
    }
    for t in extra_tracks {
        watch.insert(t.uuid.clone());
        ops_list.push(Op::AddTrack(t));
    }
    for v in extra_vias {
        watch.insert(v.uuid.clone());
        ops_list.push(Op::AddVia(v));
    }
    verify_line_ops(work_snap, &ops_list, region.inflate(1_000_000), &watch)?;
    Ok(ops_list)
}

fn try_walk_line(
    work: &Board,
    work_snap: &Snapshot,
    removed_uuids: &[String],
    proto: &Track,
    start: Point,
    end: Point,
) -> Result<Vec<Op>, String> {
    let removed_set: HashSet<String> = removed_uuids.iter().cloned().collect();
    let mut walk_board = work.clone();
    walk_board.tracks.retain(|t| !removed_set.contains(&t.uuid));
    let idx = CopperIndex::build(&walk_board);
    let opts = RouteOptions::default();
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Walkaround,
        corner_style: CornerStyle::Deg45,
        ..RouteSettings::default()
    };
    let pending = Pending {
        net: proto.net,
        layer: proto.layer,
        width: proto.width,
        tracks: &[],
        vias: &[],
        opts: &opts,
    };
    let res = walk::around_board(&walk_board, &idx, &pending, start, end, &settings);
    if !res.reached {
        return Err(res
            .blocker
            .map(|bl| bl.what)
            .unwrap_or_else(|| "walkaround blocked".into()));
    }

    let mut region = line_region(work, removed_uuids, &res.tracks);
    let mut walked_tracks: Vec<Track> = Vec::with_capacity(res.tracks.len());
    for mut t in res.tracks {
        if t.uuid.is_empty() {
            t.uuid = new_uuid();
        }
        region = region.union(&track_bbox(&t));
        walked_tracks.push(t);
    }

    let mut ops_list: Vec<Op> = removed_uuids
        .iter()
        .cloned()
        .map(|uuid| Op::RemoveTrack { uuid })
        .collect();
    let watch: HashSet<String> = walked_tracks.iter().map(|t| t.uuid.clone()).collect();
    ops_list.extend(walked_tracks.into_iter().map(Op::AddTrack));
    verify_line_ops(work_snap, &ops_list, region.inflate(1_000_000), &watch)?;
    Ok(ops_list)
}

/// Accumulates operations across multiple rerouted lines so that removing a track or via
/// added by an earlier line cancels out its `Add*` rather than emitting an invalid `Remove*`.
struct OpAccumulator {
    orig_tracks: HashSet<String>,
    orig_vias: HashSet<String>,
    ops: Vec<Op>,
}

impl OpAccumulator {
    fn new(orig_tracks: HashSet<String>, orig_vias: HashSet<String>) -> Self {
        Self {
            orig_tracks,
            orig_vias,
            ops: Vec::new(),
        }
    }

    fn extend(&mut self, list: Vec<Op>) {
        for op in list {
            self.push(op);
        }
    }

    fn push(&mut self, op: Op) {
        match &op {
            Op::RemoveTrack { uuid } if !self.orig_tracks.contains(uuid) => {
                self.ops
                    .retain(|o| !matches!(o, Op::AddTrack(t) if &t.uuid == uuid));
            }
            Op::RemoveVia { uuid } if !self.orig_vias.contains(uuid) => {
                self.ops
                    .retain(|o| !matches!(o, Op::AddVia(v) if &v.uuid == uuid));
            }
            _ => self.ops.push(op),
        }
    }

    fn into_ops(self) -> Vec<Op> {
        self.ops
    }
}
