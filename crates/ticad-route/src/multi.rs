//! Multi-track route session core (`MultiRoute`) and coupled-set drag (`drag_set`)
//! (ARCH_ROUTE_004, ARCH_ROUTE_002).

use std::sync::Arc;
use ticad_core::Op;
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, Prim};
use ticad_model::*;

use crate::drag::{DragItem, DragMode};
use crate::line::{pt, F};
use crate::return_via::Onward;
use crate::session::{Blocker, Outcome, Route, RouteError};
use crate::settings::ConflictMode;
use crate::shove;

/// Drag a coupled set of tracks or vias together by `delta`, keeping their relative spacing
/// and pushing shared obstacles once for the whole set via [`shove::push_set`].
pub fn drag_set(
    snapshot: &Snapshot,
    items: &[DragItem],
    delta: Point,
    mode: DragMode,
) -> Result<Vec<Op>, String> {
    crate::drag_multi::drag_multi_with_push_set(snapshot, items, delta, mode, &|| false, true)
}

use ticad_core::Snapshot;

#[derive(Clone)]
struct MultiStepRecord {
    prev_centre: Point,
    prev_layer: LayerId,
    prev_dir: Option<F>,
    prev_member_ends: Vec<Option<Point>>,
    prev_offsets: Vec<Nm>,
}

/// `n` [`Route`] sessions driven by a single centre line with a signed offset per member.
#[derive(Clone)]
pub struct MultiRoute {
    routes: Vec<Route>,
    offsets: Vec<Nm>,
    centre: Point,
    layer: LayerId,
    prev_dir: Option<F>,
    history: Vec<MultiStepRecord>,
    shoves: Vec<(usize, shove::Pushed)>,
}

impl MultiRoute {
    /// Create a multi-track route session from `n` [`Route`] sessions, signed perpendicular
    /// offsets (in nanometres, positive = left of centre-line direction), and the starting
    /// centre-line point.
    pub fn new(routes: Vec<Route>, offsets: Vec<Nm>, centre: Point) -> Result<Self, RouteError> {
        if routes.is_empty() {
            return Err(RouteError("a multi-track route needs at least one track".into()));
        }
        if routes.len() != offsets.len() {
            return Err(RouteError(format!(
                "a multi-track route needs one offset for each track: {} tracks, {} offsets",
                routes.len(),
                offsets.len()
            )));
        }
        let layer = routes[0].layer;
        for (i, r) in routes.iter().enumerate().skip(1) {
            if r.layer != layer {
                return Err(RouteError(format!(
                    "member {i} is on layer {} but member 0 is on {layer}",
                    r.layer
                )));
            }
        }
        Ok(Self {
            routes,
            offsets,
            centre,
            layer,
            prev_dir: None,
            history: Vec::new(),
            shoves: Vec::new(),
        })
    }

    /// Member [`Route`] sessions.
    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// Mutable access to member [`Route`] sessions.
    pub fn routes_mut(&mut self) -> &mut [Route] {
        &mut self.routes
    }

    /// Signed perpendicular offsets per member.
    pub fn offsets(&self) -> &[Nm] {
        &self.offsets
    }

    /// Update the signed offsets per member (e.g. for mid-route bus spacing changes).
    pub fn set_offsets(&mut self, offsets: Vec<Nm>) -> Result<(), RouteError> {
        if offsets.len() != self.routes.len() {
            return Err(RouteError(format!(
                "offsets count ({}) does not match routes count ({})",
                offsets.len(),
                self.routes.len()
            )));
        }
        self.offsets = offsets;
        Ok(())
    }

    /// Change the member offsets and extend the centre line to `to` in one step, as the taper
    /// between two bus spacings. The members leave their current heads (no mitre at the change)
    /// and arrive at their new offsets. On a reject the offsets and corner state are restored.
    pub fn change_offsets(&mut self, b: &Board, idx: &CopperIndex, offsets: Vec<Nm>, to: Point) -> Outcome {
        if offsets.len() != self.routes.len() {
            return Outcome::Rejected {
                blocker: Blocker {
                    item: None,
                    what: format!("offsets count ({}) does not match routes count ({})", offsets.len(), self.routes.len()),
                    required: 0,
                    actual: 0,
                    at: self.centre,
                },
                furthest: self.centre,
            };
        }
        let old_offsets = std::mem::replace(&mut self.offsets, offsets);
        let old_dir = self.prev_dir.take();
        let steps = self.history.len();
        let out = self.to(b, idx, to);
        if matches!(out, Outcome::Rejected { .. }) || self.history.len() == steps {
            self.offsets = old_offsets;
            self.prev_dir = old_dir;
        } else if let Some(rec) = self.history.last_mut() {
            // Undoing the taper restores the spacing and corner state from before it.
            rec.prev_offsets = old_offsets;
            rec.prev_dir = old_dir;
        }
        out
    }

    /// Current head of the centre line.
    pub fn head(&self) -> Point {
        self.centre
    }

    /// Current active copper layer.
    pub fn layer(&self) -> LayerId {
        self.layer
    }

    /// Number of pending steps in this multi-route session.
    pub fn pending_len(&self) -> usize {
        self.history.len()
    }

    /// Set the conflict resolution mode on all member routes.
    pub fn set_conflict_mode(&mut self, mode: ConflictMode) {
        for r in &mut self.routes {
            r.settings.conflict_mode = mode;
        }
    }

    /// Extend all members together along the centre-line segment from `self.centre` to `to`,
    /// mitring corners so member spacing is preserved round bends.
    pub fn to(&mut self, b: &Board, idx: &CopperIndex, to: Point) -> Outcome {
        if to == self.centre {
            return Outcome::Accepted {
                head: self.centre,
                reached_pad: None,
            };
        }
        let Some(d2) = unit_dir(self.centre, to) else {
            return Outcome::Accepted {
                head: self.centre,
                reached_pad: None,
            };
        };
        let n2 = (-d2.1, d2.0);
        let eff = self.effective_board(b);
        let (eb, eidx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };

        let conflict_mode = self.routes[0].settings.conflict_mode;
        let (starts, targets, prev_ends) = self.compute_step_geometry(to, d2, n2);

        if let Some((member_idx, blocker)) =
            self.check_permitted_layer_step(eb, &starts, &targets, &prev_ends)
        {
            let furthest = self.furthest_legal_centre(eb, eidx, to, d2, n2);
            let net_name = eb.net_name(self.routes[member_idx].net);
            return Outcome::Rejected {
                blocker: Blocker {
                    what: format!("member {member_idx} [{net_name}]: {}", blocker.what),
                    ..blocker
                },
                furthest,
            };
        }

        if conflict_mode != ConflictMode::Ignore
            && let Some((member_idx, blocker)) =
                self.check_step(eb, eidx, &starts, &targets, &prev_ends)
        {
            if conflict_mode == ConflictMode::Shove {
                match self.try_shove_step(eb, &starts, &targets, &prev_ends) {
                    Ok(pushed) => {
                        match self.commit_step_to_routes(
                            eb, eidx, to, d2, &starts, &targets, &prev_ends,
                        ) {
                            Ok(()) => {
                                let step_idx = self.history.len() - 1;
                                if !pushed.removed.is_empty()
                                    || !pushed.removed_vias.is_empty()
                                    || !pushed.added.is_empty()
                                    || !pushed.added_vias.is_empty()
                                {
                                    self.shoves.push((step_idx, pushed));
                                }
                                return Outcome::Accepted {
                                    head: to,
                                    reached_pad: None,
                                };
                            }
                            Err((rej_idx, rej_blocker)) => {
                                let furthest =
                                    self.furthest_legal_centre(eb, eidx, to, d2, n2);
                                let net_name = eb.net_name(self.routes[rej_idx].net);
                                return Outcome::Rejected {
                                    blocker: Blocker {
                                        what: format!(
                                            "member {rej_idx} [{net_name}]: {}",
                                            rej_blocker.what
                                        ),
                                        ..rej_blocker
                                    },
                                    furthest,
                                };
                            }
                        }
                    }
                    Err(why) => {
                        let furthest = self.furthest_legal_centre(eb, eidx, to, d2, n2);
                        let net_name = eb.net_name(self.routes[member_idx].net);
                        return Outcome::Rejected {
                            blocker: Blocker {
                                what: format!("member {member_idx} [{net_name}]: {why}"),
                                ..blocker
                            },
                            furthest,
                        };
                    }
                }
            }
            let furthest = self.furthest_legal_centre(eb, eidx, to, d2, n2);
            let net_name = eb.net_name(self.routes[member_idx].net);
            return Outcome::Rejected {
                blocker: Blocker {
                    what: format!("member {member_idx} [{net_name}]: {}", blocker.what),
                    ..blocker
                },
                furthest,
            };
        }

        match self.commit_step_to_routes(eb, eidx, to, d2, &starts, &targets, &prev_ends) {
            Ok(()) => Outcome::Accepted {
                head: to,
                reached_pad: None,
            },
            Err((member_idx, blocker)) => {
                let furthest = self.furthest_legal_centre(eb, eidx, to, d2, n2);
                let net_name = eb.net_name(self.routes[member_idx].net);
                Outcome::Rejected {
                    blocker: Blocker {
                        what: format!("member {member_idx} [{net_name}]: {}", blocker.what),
                        ..blocker
                    },
                    furthest,
                }
            }
        }
    }

    /// Place a via for every member at its current head and switch all members to `layer`.
    pub fn via(&mut self, b: &Board, idx: &CopperIndex, layer: LayerId) -> Outcome {
        let eff = self.effective_board(b);
        let (eb, eidx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };

        let backup = self.routes.clone();
        let mut placed_vias: Vec<Via> = Vec::with_capacity(self.routes.len());

        // Return paths are added below, once every member's signal via stands.
        let steps: Vec<usize> = self.routes.iter().map(Route::pending_len).collect();
        let wanted: Vec<bool> = self.routes.iter_mut().map(|r| std::mem::take(&mut r.settings.return_via)).collect();
        for i in 0..self.routes.len() {
            let v_before = self.routes[i].vias.len();
            match self.routes[i].via(eb, eidx, layer) {
                Outcome::Accepted { .. } => {
                    if let Some(v) = self.routes[i].vias.get(v_before) {
                        placed_vias.push(v.clone());
                    }
                }
                Outcome::Rejected { blocker, .. } => {
                    let net_name = eb.net_name(self.routes[i].net);
                    self.routes = backup;
                    return Outcome::Rejected {
                        blocker: Blocker {
                            what: format!("member {i} [{net_name}]: {}", blocker.what),
                            ..blocker
                        },
                        furthest: self.centre,
                    };
                }
            }
        }

        // Verify the newly placed vias clear each other.
        if self.routes[0].settings.conflict_mode != ConflictMode::Ignore {
            let res = ticad_rules::Resolver::new(eb);
            for i in 0..placed_vias.len() {
                for j in (i + 1)..placed_vias.len() {
                    let vi = &placed_vias[i];
                    let vj = &placed_vias[j];
                    if vi.net == vj.net {
                        continue;
                    }
                    let dist = vi.pos.dist(vj.pos) - (vi.size + vj.size) as f64 / 2.0;
                    let subj_i = ticad_rules::Subject {
                        item: ticad_geom::ItemRef::Via(u32::MAX),
                        net: vi.net,
                        prims: &[],
                    };
                    let subj_j = ticad_rules::Subject {
                        item: ticad_geom::ItemRef::Via(u32::MAX),
                        net: vj.net,
                        prims: &[],
                    };
                    let req = res.clearance(eb, subj_i, subj_j, Some(layer));
                    if dist < req as f64 - ticad_drc::DRC_EPSILON {
                        let net_i = eb.net_name(vi.net);
                        let net_j = eb.net_name(vj.net);
                        self.routes = backup;
                        return Outcome::Rejected {
                            blocker: Blocker {
                                item: None,
                                what: format!(
                                    "member {i} [{net_i}]: via clearance violation with member {j} [{net_j}]"
                                ),
                                required: req,
                                actual: dist.max(0.0) as Nm,
                                at: vi.pos,
                            },
                            furthest: self.centre,
                        };
                    }
                }
            }
        }

        // The members go on together past all their vias, the way the centre line was heading.
        let onward = self.prev_dir.map(|heading| Onward { heading, from: placed_vias.iter().map(|v| v.pos).collect() });
        for (i, (&step, &on)) in steps.iter().zip(&wanted).enumerate() {
            let others: Vec<Route> =
                self.routes.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, r)| r.clone()).collect();
            self.routes[i].settings.return_via = on;
            crate::return_via::add_return_path(&mut self.routes[i], eb, eidx, step, &others, onward.as_ref());
        }

        self.history.push(MultiStepRecord {
            prev_centre: self.centre,
            prev_layer: self.layer,
            prev_dir: self.prev_dir,
            prev_member_ends: vec![None; self.routes.len()],
            prev_offsets: self.offsets.clone(),
        });
        self.layer = layer;
        self.prev_dir = None;
        Outcome::Accepted {
            head: self.centre,
            reached_pad: None,
        }
    }

    /// Record as one step a change to `layer` that the members made themselves (a pair's via
    /// structure).
    pub(crate) fn push_layer_step(&mut self, layer: LayerId) {
        self.history.push(MultiStepRecord {
            prev_centre: self.centre,
            prev_layer: self.layer,
            prev_dir: self.prev_dir,
            prev_member_ends: vec![None; self.routes.len()],
            prev_offsets: self.offsets.clone(),
        });
        self.layer = layer;
        self.prev_dir = None;
    }

    /// Undo the last `n` steps across all member routes.
    pub fn undo(&mut self, n: usize) -> usize {
        let mut undone = 0;
        while undone < n {
            let Some(rec) = self.history.pop() else {
                break;
            };
            let step_idx = self.history.len();
            self.shoves.retain(|(idx, _)| *idx < step_idx);
            for (i, r) in self.routes.iter_mut().enumerate() {
                r.undo(1);
                if let Some(old_end) = rec.prev_member_ends[i]
                    && let Some(last) = r.tracks.last_mut()
                    && let TrackGeom::Segment { a, .. } = last.geom
                {
                    last.geom = TrackGeom::Segment { a, b: old_end };
                    r.head = old_end;
                }
            }
            self.centre = rec.prev_centre;
            self.layer = rec.prev_layer;
            self.prev_dir = rec.prev_dir;
            self.offsets = rec.prev_offsets;
            undone += 1;
        }
        undone
    }

    /// Operations to commit the entire multi-track route (including any shoves) in one undo step.
    pub fn commit_ops(&self) -> Vec<Op> {
        let mut ops = self.coalesced_shove_ops();
        for r in &self.routes {
            ops.extend(r.commit_ops());
        }
        ops
    }

    /// Move the centre line to `centre` with the direction `dir` of the run arriving there, after
    /// the members were extended by themselves (a pair's breakout).
    pub(crate) fn place(&mut self, centre: Point, dir: Option<F>) {
        self.centre = centre;
        self.prev_dir = dir;
    }

    /// Record a push made outside [`MultiRoute::to`].
    pub(crate) fn push_shove(&mut self, pushed: shove::Pushed) {
        self.shoves.push((self.history.len(), pushed));
    }

    /// The board with the pushes of this route applied and every member's pending stitching
    /// capacitors placed, when there are any.
    pub(crate) fn effective_board(&self, b: &Board) -> Option<Arc<(Board, CopperIndex)>> {
        let mut capacitors = self
            .routes
            .iter()
            .flat_map(Route::pending_footprints)
            .filter(|f| b.footprints.by_uuid(&f.uuid).is_none())
            .peekable();
        if self.shoves.is_empty() && capacitors.peek().is_none() {
            return None;
        }
        let mut out = b.clone();
        for (_, pushed) in &self.shoves {
            if !pushed.removed.is_empty() {
                out.tracks
                    .retain(|t| !pushed.removed.iter().any(|u| u == &t.uuid));
            }
            if !pushed.removed_vias.is_empty() {
                out.vias
                    .retain(|v| !pushed.removed_vias.iter().any(|u| u == &v.uuid));
            }
            for t in &pushed.added {
                out.tracks.push(t.clone());
            }
            for v in &pushed.added_vias {
                out.vias.push(v.clone());
            }
        }
        for f in capacitors {
            out.footprints.push(f.clone());
        }
        let idx = CopperIndex::build(&out);
        Some(Arc::new((out, idx)))
    }

    fn coalesced_shove_ops(&self) -> Vec<Op> {
        if self.shoves.is_empty() {
            return Vec::new();
        }
        let mut removed_tracks: Vec<String> = Vec::new();
        let mut added_tracks: Vec<Track> = Vec::new();
        let mut removed_vias: Vec<String> = Vec::new();
        let mut added_vias: Vec<Via> = Vec::new();
        for (_, p) in &self.shoves {
            for u in &p.removed {
                if let Some(pos) = added_tracks.iter().position(|t| &t.uuid == u) {
                    added_tracks.remove(pos);
                } else if !removed_tracks.contains(u) {
                    removed_tracks.push(u.clone());
                }
            }
            added_tracks.extend(p.added.iter().cloned());
            for u in &p.removed_vias {
                if let Some(pos) = added_vias.iter().position(|v| &v.uuid == u) {
                    added_vias.remove(pos);
                } else if !removed_vias.contains(u) {
                    removed_vias.push(u.clone());
                }
            }
            added_vias.extend(p.added_vias.iter().cloned());
        }
        let mut ops: Vec<Op> = Vec::new();
        ops.extend(removed_tracks.into_iter().map(|uuid| Op::RemoveTrack { uuid }));
        ops.extend(removed_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
        ops.extend(added_tracks.into_iter().map(Op::AddTrack));
        ops.extend(added_vias.into_iter().map(Op::AddVia));
        ops
    }

    fn compute_step_geometry(
        &self,
        to: Point,
        d2: F,
        n2: F,
    ) -> (Vec<Point>, Vec<Point>, Vec<Option<Point>>) {
        let n = self.routes.len();
        let mut starts = Vec::with_capacity(n);
        let mut targets = Vec::with_capacity(n);
        let mut prev_ends = Vec::with_capacity(n);

        for i in 0..n {
            let off = self.offsets[i] as f64;
            let target_i = pt((to.x as f64 + n2.0 * off, to.y as f64 + n2.1 * off));
            targets.push(target_i);

            if let Some(d1) = self.prev_dir
                && let Some(last) = self.routes[i].tracks.last()
                && matches!(last.geom, TrackGeom::Segment { .. })
                && last.layer == self.layer
                && last.endpoints().1 == self.routes[i].head
            {
                let mitre_i = mitre_point(self.centre, d1, d2, off);
                prev_ends.push(Some(self.routes[i].head));
                starts.push(mitre_i);
            } else {
                prev_ends.push(None);
                starts.push(self.routes[i].head);
            }
        }
        (starts, targets, prev_ends)
    }

    fn check_permitted_layer_step(
        &self,
        b: &Board,
        starts: &[Point],
        targets: &[Point],
        prev_ends: &[Option<Point>],
    ) -> Option<(usize, Blocker)> {
        let res = ticad_rules::Resolver::new(b);
        if !res.has_routing_layer_rules() {
            return None;
        }
        for (i, r) in self.routes.iter().enumerate() {
            let rad = (r.width / 2).max(1);
            if prev_ends[i].is_some()
                && let Some(last) = r.tracks.last()
                && let TrackGeom::Segment { a, .. } = last.geom
            {
                let p_prev = Prim::cap(a, starts[i], rad);
                if let Some(blk) = crate::limits_region::check_permitted_layer(
                    b,
                    &res,
                    r.net,
                    self.layer,
                    a,
                    &p_prev,
                ) {
                    return Some((i, blk));
                }
            }
            let prim = Prim::cap(starts[i], targets[i], rad);
            if let Some(blk) = crate::limits_region::check_permitted_layer(
                b,
                &res,
                r.net,
                self.layer,
                starts[i],
                &prim,
            ) {
                return Some((i, blk));
            }
        }
        None
    }

    fn check_step(
        &self,
        b: &Board,
        idx: &CopperIndex,
        starts: &[Point],
        targets: &[Point],
        prev_ends: &[Option<Point>],
    ) -> Option<(usize, Blocker)> {
        let res = ticad_rules::Resolver::new(b);
        for i in 0..self.routes.len() {
            let r = &self.routes[i];
            let rad = (r.width / 2).max(1);
            if prev_ends[i].is_some()
                && let Some(last) = r.tracks.last()
                && let TrackGeom::Segment { a, .. } = last.geom
            {
                let p_prev = Prim::cap(a, starts[i], rad);
                if let Some(blk) = r.check(b, idx, &p_prev, &[self.layer]) {
                    return Some((i, blk));
                }
            }
            let prim = Prim::cap(starts[i], targets[i], rad);
            if let Some(blk) = r.check(b, idx, &prim, &[self.layer]) {
                return Some((i, blk));
            }
            // Return vias stand off their member's lane, so the other members must clear them too.
            let stack = b.copper_stack();
            for (j, other) in self.routes.iter().enumerate().filter(|&(j, _)| j != i) {
                for v in other.return_vias().filter(|v| v.net != r.net) {
                    if !crate::via::span_layers_of(&stack, v.layers).contains(&self.layer) {
                        continue;
                    }
                    let pv = Prim::cap(v.pos, v.pos, v.size / 2);
                    let subj = ticad_rules::Subject {
                        item: ticad_geom::ItemRef::Track(u32::MAX),
                        net: r.net,
                        prims: std::slice::from_ref(&prim),
                    };
                    let them = ticad_rules::Subject {
                        item: ticad_geom::ItemRef::Via(u32::MAX),
                        net: v.net,
                        prims: std::slice::from_ref(&pv),
                    };
                    let req = res.clearance(b, subj, them, Some(self.layer));
                    let g = gap(&prim, &pv);
                    if g < req as f64 - ticad_drc::DRC_EPSILON {
                        return Some((
                            i,
                            Blocker {
                                item: None,
                                what: format!("pending via ({}) of member {j}", b.net_name(v.net)),
                                required: req,
                                actual: g.max(0.0) as Nm,
                                at: v.pos,
                            },
                        ));
                    }
                }
            }
            // Check against other members' proposed and pending segments on this layer.
            for j in 0..self.routes.len() {
                if i == j || self.routes[i].net == self.routes[j].net {
                    continue;
                }
                let pj = Prim::cap(starts[j], targets[j], (self.routes[j].width / 2).max(1));
                let subj_i = ticad_rules::Subject {
                    item: ticad_geom::ItemRef::Track(u32::MAX),
                    net: r.net,
                    prims: std::slice::from_ref(&prim),
                };
                let subj_j = ticad_rules::Subject {
                    item: ticad_geom::ItemRef::Track(u32::MAX),
                    net: self.routes[j].net,
                    prims: std::slice::from_ref(&pj),
                };
                let req = res.clearance(b, subj_i, subj_j, Some(self.layer));
                let g = gap(&prim, &pj);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    return Some((
                        i,
                        Blocker {
                            item: None,
                            what: format!("member {j} [{}]", b.net_name(self.routes[j].net)),
                            required: req,
                            actual: g.max(0.0) as Nm,
                            at: starts[j],
                        },
                    ));
                }
            }
        }
        None
    }

    fn try_shove_step(
        &self,
        b: &Board,
        starts: &[Point],
        targets: &[Point],
        prev_ends: &[Option<Point>],
    ) -> Result<shove::Pushed, String> {
        let mut fixed_tracks: Vec<Track> = Vec::new();
        let mut fixed_vias: Vec<Via> = Vec::new();
        let mut mover_tracks: Vec<Track> = Vec::with_capacity(self.routes.len());

        for (i, r) in self.routes.iter().enumerate() {
            for (ti, t) in r.tracks.iter().enumerate() {
                let mut t = t.clone();
                if ti + 1 == r.tracks.len()
                    && prev_ends[i].is_some()
                    && let TrackGeom::Segment { a, .. } = t.geom
                {
                    t.geom = TrackGeom::Segment { a, b: starts[i] };
                }
                fixed_tracks.push(t);
            }
            fixed_vias.extend(r.vias.iter().cloned());
            if starts[i] != targets[i] {
                mover_tracks.push(Track {
                    geom: TrackGeom::Segment {
                        a: starts[i],
                        b: targets[i],
                    },
                    width: r.width,
                    layer: self.layer,
                    net: r.net,
                    locked: false,
                    uuid: ticad_core::new_uuid(),
                });
            }
        }

        let opts = shove::ShoveOptions {
            max_lines: 12,
            shove_vias: self.routes[0].settings.shove_vias,
        };
        shove::push_set(b, &fixed_tracks, &fixed_vias, &mover_tracks, &[], opts)
    }

    fn furthest_legal_centre(
        &self,
        b: &Board,
        idx: &CopperIndex,
        to: Point,
        d2: F,
        n2: F,
    ) -> Point {
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        let mut best = self.centre;
        for _ in 0..20 {
            let mid = 0.5 * (lo + hi);
            let cand = Point::new(
                (self.centre.x as f64 + mid * (to.x - self.centre.x) as f64).round() as i64,
                (self.centre.y as f64 + mid * (to.y - self.centre.y) as f64).round() as i64,
            );
            if cand == self.centre {
                lo = mid;
                continue;
            }
            let (starts, targets, prev_ends) = self.compute_step_geometry(cand, d2, n2);
            let layer_ok = self
                .check_permitted_layer_step(b, &starts, &targets, &prev_ends)
                .is_none();
            let step_ok = self.routes[0].settings.conflict_mode == ConflictMode::Ignore
                || self
                    .check_step(b, idx, &starts, &targets, &prev_ends)
                    .is_none();
            if layer_ok && step_ok {
                best = cand;
                lo = mid;
            } else {
                hi = mid;
            }
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_step_to_routes(
        &mut self,
        b: &Board,
        idx: &CopperIndex,
        to: Point,
        d2: F,
        starts: &[Point],
        targets: &[Point],
        prev_ends: &[Option<Point>],
    ) -> Result<(), (usize, Blocker)> {
        let backup = self.routes.clone();
        for (i, r) in self.routes.iter_mut().enumerate() {
            if prev_ends[i].is_some()
                && let Some(last) = r.tracks.last_mut()
                && let TrackGeom::Segment { a, .. } = last.geom
            {
                last.geom = TrackGeom::Segment { a, b: starts[i] };
                r.head = starts[i];
            }
            let saved_mode = r.settings.conflict_mode;
            r.settings.conflict_mode = ConflictMode::Ignore;
            let outcome = r.to(b, idx, targets[i]);
            r.settings.conflict_mode = saved_mode;
            if let Outcome::Rejected { blocker, .. } = outcome {
                self.routes = backup;
                return Err((i, blocker));
            }
        }
        self.history.push(MultiStepRecord {
            prev_centre: self.centre,
            prev_layer: self.layer,
            prev_dir: self.prev_dir,
            prev_member_ends: prev_ends.to_vec(),
            prev_offsets: self.offsets.clone(),
        });
        self.centre = to;
        self.prev_dir = Some(d2);
        Ok(())
    }
}

fn unit_dir(a: Point, b: Point) -> Option<F> {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        None
    } else {
        Some((dx / len, dy / len))
    }
}

/// Compute the mitre corner point where a previous segment with direction `d1` and a next
/// segment with direction `d2`, both passing `corner` at signed left-normal offset `off`, meet.
fn mitre_point(corner: Point, d1: F, d2: F, off: f64) -> Point {
    let n1 = (-d1.1, d1.0);
    let n2 = (-d2.1, d2.0);
    let denom = d1.0 * n2.0 + d1.1 * n2.1;
    let base = (corner.x as f64 + off * n1.0, corner.y as f64 + off * n1.1);
    if denom.abs() < 1e-6 {
        return pt(base);
    }
    let t = off * (1.0 - (n1.0 * n2.0 + n1.1 * n2.1)) / denom;
    let max_t = 4.0 * off.abs();
    let t = t.clamp(-max_t, max_t);
    pt((base.0 + t * d1.0, base.1 + t * d1.1))
}
