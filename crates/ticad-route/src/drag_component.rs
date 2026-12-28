//! Component move with attached tracks: stretch and re-route (T2.542, REQ_BRD_104,
//! REQ_BRD_105, REQ_RTE_082, ARCH_ROUTE_002, ARCH_PLACE_001).

use ticad_core::mech_owner::is_owned;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use ticad_core::{ops, Op, Snapshot};
use ticad_model::geom::pad_bbox;
use ticad_model::item::Item;
use ticad_model::{Board, LayerId, NetId, Point, Track, TrackGeom};

use crate::drag::{self, DragMode};
use crate::settings::ConflictMode;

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
            if is_owned(orig, &t.uuid) {
                out.warnings
                    .push(format!("track '{}' is mechanically owned; left in place", t.uuid));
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
    let mut dragged_dests: HashSet<(NetId, LayerId, Point)> = HashSet::new();
    let mut warnings = Vec::new();
    let mut acc = OpAccumulator::new(orig_track_uuids, orig_via_uuids);

    loop {
        let next_track = work
            .tracks
            .iter()
            .find(|t| {
                if handled_tracks.contains(&t.uuid) {
                    return false;
                }
                let (a, b) = t.endpoints();
                let da = (!dragged_dests.contains(&(t.net, t.layer, a)))
                    .then(|| endpoint_delta(t.net, t.layer, a))
                    .flatten();
                let db = (!dragged_dests.contains(&(t.net, t.layer, b)))
                    .then(|| endpoint_delta(t.net, t.layer, b))
                    .flatten();
                da.is_some() || db.is_some()
            })
            .cloned();
        let Some(t) = next_track else {
            break;
        };

        if t.locked {
            handled_tracks.insert(t.uuid.clone());
            warnings.push(format!("track '{}' is locked; left in place", t.uuid));
            continue;
        }
        if is_owned(orig, &t.uuid) {
            handled_tracks.insert(t.uuid.clone());
            warnings.push(format!("track '{}' is mechanically owned; left in place", t.uuid));
            continue;
        }

        let (a, b) = t.endpoints();
        let da = (!dragged_dests.contains(&(t.net, t.layer, a)))
            .then(|| endpoint_delta(t.net, t.layer, a))
            .flatten();
        let db = (!dragged_dests.contains(&(t.net, t.layer, b)))
            .then(|| endpoint_delta(t.net, t.layer, b))
            .flatten();

        // Both ends moved by the same delta (e.g. a track between two pads of the same component):
        // translate rigidly so its shape (including arcs) is preserved.
        if let Some(d) = da
            && db == Some(d)
        {
            let op = Op::Replace(Item::Track(stretch_track(&t, d, d)));
            ops::apply(&mut work, op.clone())
                .map_err(|e| format!("component rigid track move failed: {e}"))?;
            acc.push(op);
            handled_tracks.insert(t.uuid);
            continue;
        }

        let (drag_pos, drag_delta) = if let Some(d) = da {
            (a, d)
        } else {
            (b, db.expect("at least one endpoint delta is Some"))
        };

        match drag_attached_endpoint(&work, snapshot.rev, drag_pos, t.layer, t.net, drag_delta, conflict) {
            Ok(drag_ops) => {
                dragged_dests.insert((t.net, t.layer, drag_pos + drag_delta));
                for op in &drag_ops {
                    ops::apply(&mut work, op.clone())
                        .map_err(|e| format!("component reroute op failed: {e}"))?;
                    if let Op::AddTrack(new_t) = op
                        && new_t.net == t.net
                    {
                        let (na, nb) = new_t.endpoints();
                        let far_pad_moved_differently = [na, nb].into_iter().any(|p| {
                            matches!(endpoint_delta(new_t.net, new_t.layer, p), Some(d) if d != drag_delta)
                        });
                        if !far_pad_moved_differently {
                            handled_tracks.insert(new_t.uuid.clone());
                        }
                    }
                }
                acc.extend(drag_ops);
            }
            Err(reason) => {
                // Fallback: leave attached track stretched and report, never delete.
                handled_tracks.insert(t.uuid.clone());
                let stretched = stretch_track(
                    &t,
                    da.unwrap_or(Point::ZERO),
                    db.unwrap_or(Point::ZERO),
                );
                let op = Op::Replace(Item::Track(stretched));
                ops::apply(&mut work, op.clone())
                    .map_err(|e| format!("component stretch fallback failed: {e}"))?;
                acc.push(op);
                warnings.push(format!(
                    "could not reroute track '{}' ({reason}); left stretched",
                    t.uuid
                ));
            }
        }
    }

    Ok(DragComponentResult {
        ops: acc.into_ops(),
        warnings,
    })
}

fn drag_attached_endpoint(
    work: &Board,
    rev: u64,
    pos: Point,
    layer: LayerId,
    net: NetId,
    delta: Point,
    conflict: ConflictMode,
) -> Result<Vec<Op>, String> {
    let work_snap = Snapshot::new(rev, Arc::new(work.clone()));
    let res = drag::drag_corner_exact(&work_snap, pos, layer, net, delta, DragMode::from(conflict));
    if res.is_err() && matches!(conflict, ConflictMode::Shove | ConflictMode::HugAndPush) {
        return drag::drag_corner_exact(&work_snap, pos, layer, net, delta, DragMode::walkaround());
    }
    res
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
            Op::Replace(Item::Track(t)) if !self.orig_tracks.contains(&t.uuid) => {
                if let Some(existing) = self
                    .ops
                    .iter_mut()
                    .find(|o| matches!(o, Op::AddTrack(x) if x.uuid == t.uuid))
                {
                    *existing = Op::AddTrack(t.clone());
                } else {
                    self.ops.push(op);
                }
            }
            _ => self.ops.push(op),
        }
    }

    fn into_ops(self) -> Vec<Op> {
        self.ops
    }
}
