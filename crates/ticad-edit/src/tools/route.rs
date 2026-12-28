//! Interactive canvas routing tool (`RouteTool`, T2.545, REQ_RTE_001, REQ_RTE_008, REQ_RTE_025).
//!
//! Begins a route session on a click on a pad, via, track end, or ratsnest line; dispatches
//! cursor moves and confirmed steps to a preview copy of the session on the [`Jobs`] scheduler
//! (`JobClass::Interactive`, UIG-107); and translates tool actions into `route.*` registry commands
//! so canvas routing matches `tl` and MCP without mutating tool state before command results are
//! known.
//!
//! In pair mode (the `pair` tool option) a click on a pad of a differential pair starts a
//! [`PairRoute`] with `route.pair`; the session then drives both legs with the same click, via,
//! undo and commit flow. A pair route started elsewhere (menu, `tl`, MCP) is adopted the same way.
//!
//! With the `single_leg` tool option a route started on a pair net is one leg alone
//! (`route.begin single=true`, T3.129). While any one leg of a pair is routed, the preview and
//! step jobs also compute its uncoupled lengths, shown beside the pointer
//! ([`super::pair_readout`]).

use super::route_live::{Live, Target};
use crate::appearance::AppearanceHandle;
use crate::overlays::route::{build_route_tool_overlay, RouteOverlayState};
use crate::pick::{pick, Filter};
use crate::units::UnitsHandle;
use crate::snap::{SnapContext, Snapper};
use crate::params::{ParamSpec, ParamType};
use crate::tool::{
    Input, Key, Modifiers, MouseButton, OptionRange, Overlay, Schema, Tool, ToolCommand, ToolStep,
};
use std::collections::VecDeque;
use std::sync::{mpsc, Arc, Mutex};
use ticad_core::jobs::{JobClass, JobHandle, Jobs};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::grid::GridObjectType;
use ticad_model::item::ItemKind;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::{to_mm, Board, LayerId, Nm, Point, Track};
use ticad_route::endpoints::HeadRatsnest;
use ticad_route::{
    Blocker, ConflictMode, CornerStyle, LegReadout, Outcome, PairRoute, Posture, Route,
    RouteSettings, Start, ViaChoice, WidthChoice,
};

/// Stable tool identifier for interactive single-track routing.
pub const ROUTE_TOOL_ID: &str = "route";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;

enum JobResult {
    /// `result` is `None` for a job that only computes the readout.
    Preview {
        seq: u64,
        result: Option<Result<Vec<Track>, (Blocker, Point)>>,
        readout: Option<LegReadout>,
    },
    Step {
        seq: u64,
        live: Live,
        outcome: Outcome,
        head_ratsnests: Vec<Option<HeadRatsnest>>,
        readout: Option<LegReadout>,
    },
}

enum PendingOp {
    Step(Target),
    Via(LayerId),
    Undo,
    Commit,
    Abort,
}

enum ConfirmedOp {
    Step {
        target: Target,
        snapshot: Option<Arc<Snapshot>>,
    },
    Via {
        layer: LayerId,
        snapshot: Option<Arc<Snapshot>>,
    },
    Undo {
        snapshot: Option<Arc<Snapshot>>,
    },
}

struct PendingBegin {
    live: Live,
    snapshot: Arc<Snapshot>,
}

struct RouteSession {
    live: Live,
    snapshot: Arc<Snapshot>,
    preview_tracks: Vec<Track>,
    rejection: Option<(Blocker, Point)>,
    /// One per leg of the live route.
    head_ratsnests: Vec<Option<HeadRatsnest>>,
    last_cursor: Option<Target>,
    /// The uncoupled lengths, while one leg of a pair is routed.
    readout: Option<LegReadout>,
}

impl RouteSession {
    fn new(live: Live, snapshot: Arc<Snapshot>, last_cursor: Option<Target>) -> Self {
        let head_ratsnests = live.head_ratsnests();
        Self {
            live,
            snapshot,
            preview_tracks: Vec::new(),
            rejection: None,
            head_ratsnests,
            last_cursor,
            readout: None,
        }
    }
}

/// Interactive canvas routing tool (`"route"`).
pub struct RouteTool {
    appearance: AppearanceHandle,
    snapper: Option<Arc<Snapper>>,
    settings: RouteSettings,
    preferred_layer: Option<LayerId>,
    pick_radius: Nm,
    pending_begin: Option<PendingBegin>,
    pending_ops: VecDeque<PendingOp>,
    confirmed_ops: VecDeque<ConfirmedOp>,
    session: Option<RouteSession>,
    jobs: Option<Arc<Jobs>>,
    next_seq: u64,
    latest_dispatched: u64,
    last_applied: u64,
    next_step_seq: u64,
    latest_step_dispatched: u64,
    last_step_applied: u64,
    tx: mpsc::Sender<JobResult>,
    rx: Mutex<mpsc::Receiver<JobResult>>,
    pending_preview: Mutex<Option<JobHandle<()>>>,
    pending_step: Mutex<Option<JobHandle<()>>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    synced_route_rev: Option<u64>,
    synced_pair_rev: Option<u64>,
    /// The next route starts both nets of a differential pair.
    pair_mode: bool,
    /// The next route on a pair net is that leg alone.
    single_mode: bool,
    /// The board has differential pairs, so the pair options are offered.
    board_has_pairs: bool,
    units: UnitsHandle,
}

impl Default for RouteTool {
    fn default() -> Self {
        Self::new(AppearanceHandle::default())
    }
}

impl RouteTool {
    /// Create a route tool with default routing settings.
    pub fn new(appearance: AppearanceHandle) -> Self {
        Self::new_with_settings(appearance, RouteSettings::default())
    }

    /// Create a route tool with explicit initial [`RouteSettings`].
    pub fn new_with_settings(appearance: AppearanceHandle, settings: RouteSettings) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            appearance,
            snapper: None,
            settings,
            preferred_layer: None,
            pick_radius: DEFAULT_PICK_RADIUS_NM,
            pending_begin: None,
            pending_ops: VecDeque::new(),
            confirmed_ops: VecDeque::new(),
            session: None,
            jobs: None,
            next_seq: 0,
            latest_dispatched: 0,
            last_applied: 0,
            next_step_seq: 0,
            latest_step_dispatched: 0,
            last_step_applied: 0,
            tx,
            rx: Mutex::new(rx),
            pending_preview: Mutex::new(None),
            pending_step: Mutex::new(None),
            wake: None,
            synced_route_rev: None,
            synced_pair_rev: None,
            pair_mode: false,
            single_mode: false,
            board_has_pairs: false,
            units: UnitsHandle::default(),
        }
    }

    /// Show the leg readout in the display units of `units`.
    pub fn with_units(mut self, units: UnitsHandle) -> Self {
        self.units = units;
        self
    }

    /// Attach a [`Snapper`] for grid and object-hotspot snapping during routing.
    pub fn with_snapper(mut self, snapper: Arc<Snapper>) -> Self {
        self.snapper = Some(snapper);
        self
    }

    /// Attach a shared [`Jobs`] scheduler for interactive preview and step jobs.
    pub fn with_jobs(mut self, jobs: Arc<Jobs>) -> Self {
        self.jobs = Some(jobs);
        self
    }

    /// Override the pick radius used when clicking a pad, via, track end, or ratsnest line.
    pub fn with_pick_radius(mut self, radius: Nm) -> Self {
        self.pick_radius = radius.max(1);
        self
    }

    /// Active routing conflict mode.
    pub fn conflict_mode(&self) -> ConflictMode {
        self.settings.conflict_mode
    }

    /// Active corner posture.
    pub fn posture(&self) -> Posture {
        self.settings.posture
    }

    /// Active preview route session, if a single track is being routed.
    pub fn route(&self) -> Option<&Route> {
        self.session.as_ref().and_then(|s| s.live.single())
    }

    /// Active preview pair session, if a differential pair is being routed.
    pub fn pair_route(&self) -> Option<&PairRoute> {
        self.session.as_ref().and_then(|s| s.live.pair())
    }

    /// Whether the next route starts both nets of a differential pair.
    pub fn pair_mode(&self) -> bool {
        self.pair_mode
    }

    /// Latest live preview tracks returned by the background preview job.
    pub fn preview_tracks(&self) -> &[Track] {
        self.session
            .as_ref()
            .map(|s| s.preview_tracks.as_slice())
            .unwrap_or(&[])
    }

    /// Latest rejection `(blocker, furthest_legal_point)`, if any.
    pub fn rejection(&self) -> Option<&(Blocker, Point)> {
        self.session.as_ref().and_then(|s| s.rejection.as_ref())
    }

    /// Build a [`RouteOverlayState`] snapshot for [`crate::overlays::route::build_route_overlay`]:
    /// the track being routed, or the positive leg of a pair.
    pub fn overlay_state(&self) -> Option<RouteOverlayState> {
        self.overlay_states().into_iter().next()
    }

    /// The overlay state of every leg being routed: one for a track, two for a pair.
    pub fn overlay_states(&self) -> Vec<RouteOverlayState> {
        self.session
            .as_ref()
            .map(|s| {
                s.live
                    .overlay_states(&s.preview_tracks, s.rejection.as_ref(), &s.head_ratsnests)
            })
            .unwrap_or_default()
    }

    /// Wait for any in-flight background preview or step job to complete and apply its result.
    pub fn wait_for_preview(&mut self) -> bool {
        let mut any_applied = false;
        loop {
            let step_h = self.pending_step.lock().unwrap().take();
            let preview_h = self.pending_preview.lock().unwrap().take();
            if step_h.is_none() && preview_h.is_none() && self.confirmed_ops.is_empty() {
                break;
            }
            if let Some(h) = step_h {
                let _ = h.recv();
            }
            if let Some(h) = preview_h {
                let _ = h.recv();
            }
            if self.poll() {
                any_applied = true;
            }
        }
        any_applied
    }

    fn ensure_jobs(&mut self) -> Arc<Jobs> {
        if let Some(jobs) = &self.jobs {
            Arc::clone(jobs)
        } else {
            let jobs = Arc::new(Jobs::new(1));
            self.jobs = Some(Arc::clone(&jobs));
            jobs
        }
    }

    fn dispatch_preview(&mut self, target: Target) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.live.record_cursor(&target);
        session.last_cursor = Some(target.clone());
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        self.latest_dispatched = seq;

        let live_copy = session.live.clone();
        let snap = Arc::clone(&session.snapshot);
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let jobs = self.ensure_jobs();
        let handle = jobs.spawn(JobClass::Interactive, "route.preview", move |ctx| {
            if ctx.cancelled() {
                return;
            }
            let result = live_copy.preview(&target);
            if ctx.cancelled() {
                return;
            }
            let readout = live_copy.leg_readout(&snap, result.as_deref().unwrap_or(&[]));
            let _ = tx.send(JobResult::Preview { seq, result: Some(result), readout });
            if let Some(w) = wake {
                w();
            }
        });
        *self.pending_preview.lock().unwrap() = Some(handle);
    }

    /// Compute the readout of the route as it stands, in the background: there is no cursor yet
    /// to preview towards.
    fn dispatch_readout(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if !session.live.routes_a_leg(&session.snapshot) {
            return;
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        self.latest_dispatched = seq;

        let live_copy = session.live.clone();
        let snap = Arc::clone(&session.snapshot);
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let jobs = self.ensure_jobs();
        let handle = jobs.spawn(JobClass::Interactive, "route.readout", move |ctx| {
            if ctx.cancelled() {
                return;
            }
            let readout = live_copy.leg_readout(&snap, &[]);
            let _ = tx.send(JobResult::Preview { seq, result: None, readout });
            if let Some(w) = wake {
                w();
            }
        });
        *self.pending_preview.lock().unwrap() = Some(handle);
    }

    /// Run `step` on a copy of the live route in the background.
    fn dispatch_change(
        &mut self,
        step: impl FnOnce(&mut Live, &Snapshot) -> Outcome + Send + 'static,
    ) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        self.next_step_seq = self.next_step_seq.saturating_add(1);
        let seq = self.next_step_seq;
        self.latest_step_dispatched = seq;

        let mut live = session.live.clone();
        let snap = Arc::clone(&session.snapshot);
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let jobs = self.ensure_jobs();
        let key = format!("route.step.{seq}");
        let handle = jobs.spawn(JobClass::Interactive, &key, move |ctx| {
            if ctx.cancelled() {
                return;
            }
            let outcome = step(&mut live, &snap);
            let head_ratsnests = live.head_ratsnests();
            let readout = live.leg_readout(&snap, &[]);
            if ctx.cancelled() {
                return;
            }
            let _ = tx.send(JobResult::Step {
                seq,
                live,
                outcome,
                head_ratsnests,
                readout,
            });
            if let Some(w) = wake {
                w();
            }
        });
        *self.pending_step.lock().unwrap() = Some(handle);
    }

    fn clear_session(&mut self) {
        self.session = None;
        self.pending_begin = None;
        self.synced_route_rev = None;
        self.synced_pair_rev = None;
        self.pending_ops.clear();
        self.confirmed_ops.clear();
        // Advance applied watermarks so any in-flight job for the aborted/committed route is ignored.
        self.last_applied = self.latest_dispatched;
        self.last_step_applied = self.latest_step_dispatched;
        *self.pending_preview.lock().unwrap() = None;
        *self.pending_step.lock().unwrap() = None;
    }

    /// Replace the session with the engine's authoritative route.
    fn adopt(&mut self, live: Live, snapshot: Option<Arc<Snapshot>>) {
        self.pending_begin = None;
        self.pending_ops.clear();
        self.confirmed_ops.clear();
        // Ignore any in-flight local step job so it cannot overwrite the engine's route.
        self.last_step_applied = self.latest_step_dispatched;
        *self.pending_step.lock().unwrap() = None;

        let snapshot = snapshot
            .or_else(|| self.session.as_ref().map(|s| Arc::clone(&s.snapshot)))
            .unwrap_or_else(|| Arc::new(Snapshot::new(0, Arc::new(Board::new()))));
        let last_cursor = self.session.as_ref().and_then(|s| s.last_cursor.clone());
        self.session = Some(RouteSession::new(live, snapshot, last_cursor.clone()));
        match last_cursor {
            Some(target) => self.dispatch_preview(target),
            None => self.dispatch_readout(),
        }
    }

    fn step_in_flight(&self) -> bool {
        self.last_step_applied < self.latest_step_dispatched
    }

    fn enqueue_confirmed_op(&mut self, op: ConfirmedOp) {
        self.confirmed_ops.push_back(op);
        let (_, re_preview) = self.pump_confirmed_ops();
        if !self.step_in_flight()
            && self.confirmed_ops.is_empty()
            && let Some(target) = re_preview
        {
            self.dispatch_preview(target);
        }
    }

    fn pump_confirmed_ops(&mut self) -> (bool, Option<Target>) {
        let mut applied = false;
        let mut re_preview = None;
        while !self.step_in_flight() {
            let Some(op) = self.confirmed_ops.pop_front() else {
                break;
            };
            if self.session.is_none() {
                self.confirmed_ops.clear();
                break;
            }
            match op {
                ConfirmedOp::Step { target, snapshot } => {
                    if let Some(snap) = snapshot
                        && let Some(session) = self.session.as_mut()
                    {
                        session.snapshot = snap;
                    }
                    self.dispatch_change(move |live, snap| live.step(snap, &target));
                    break;
                }
                ConfirmedOp::Via { layer, snapshot } => {
                    if let Some(snap) = snapshot
                        && let Some(session) = self.session.as_mut()
                    {
                        session.snapshot = snap;
                    }
                    self.dispatch_change(move |live, snap| live.via(snap, layer));
                    break;
                }
                ConfirmedOp::Undo { snapshot } => {
                    if let Some(session) = self.session.as_mut() {
                        if let Some(snap) = snapshot {
                            session.snapshot = snap;
                        }
                        session.live.undo_step();
                        session.preview_tracks.clear();
                        session.rejection = None;
                        session.head_ratsnests = session.live.head_ratsnests();
                        re_preview = session.last_cursor.clone();
                        applied = true;
                    }
                    if re_preview.is_none() {
                        self.dispatch_readout();
                    }
                }
            }
        }
        (applied, re_preview)
    }

    /// The `REF.NUMBER` name and net of the pad at `point`, if there is one.
    fn pad_at(&self, point: Point, snapshot: &Snapshot) -> Option<(usize, usize)> {
        let filter = kind_filter(true, false, false);
        let hit = pick(point, self.pick_radius, &filter, &self.appearance.get(), snapshot)
            .into_iter()
            .next()?;
        let (fi, pi) = (hit.id.index as usize, hit.id.sub as usize);
        let found = hit.kind == ItemKind::Pad
            && fi < snapshot.board.footprints.len()
            && pi < snapshot.board.footprints[fi].pads.len();
        found.then_some((fi, pi))
    }

    /// Start a pair route on the pad at `point` (pair mode).
    fn begin_pair_at(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
        let Some(at) = self.pad_at(point, snapshot) else {
            return ToolStep::cont();
        };
        let spec = ticad_route::pad_spec(&snapshot.board, at);
        let snap_arc = Arc::new(snapshot.clone());
        let mut layer = self.preferred_layer;
        let mut begun = PairRoute::begin(&snap_arc, &spec, layer, self.settings.clone());
        if begun.is_err() && layer.is_some() {
            layer = None;
            begun = PairRoute::begin(&snap_arc, &spec, layer, self.settings.clone());
        }
        let pair = match begun {
            Ok(pair) => pair,
            Err(why) => return ToolStep::cont().with_hint(why),
        };
        let mut params = Params::new().text("from", &spec);
        if let Some(l) = layer {
            params = params.text("layer", &l.name());
        }
        self.pending_begin = Some(PendingBegin {
            live: Live::Pair(Box::new(pair)),
            snapshot: snap_arc,
        });
        let mut step = ToolStep::emit(ToolCommand::new("route.pair", params));
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }

    /// Where a step at `raw` (snapped to `snapped`) goes: while routing a pair, a pad of either
    /// net other than the start pads finishes the pair on it and its partner.
    fn target_at(&self, raw: Point, snapped: Point, snapshot: &Snapshot) -> Target {
        if let Some(pair) = self.pair_route()
            && let Some((fi, pi)) = self.pad_at(raw, snapshot)
            && pair.nets().contains(&snapshot.board.footprints[fi].pads[pi].net)
            && !pair.pads().iter().any(|p| snapshot.board.find_pad(p) == Some((fi, pi)))
        {
            return Target::Pad(ticad_route::pad_spec(&snapshot.board, (fi, pi)));
        }
        Target::Point(snapped)
    }

    fn begin_at(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
        if self.pair_mode && !self.single_mode {
            return self.begin_pair_at(point, snapshot);
        }
        let snap_arc = Arc::new(snapshot.clone());
        let app = self.appearance.get();

        // 1. Pad
        let pad_filter = kind_filter(true, false, false);
        if let Some(hit) = pick(point, self.pick_radius, &pad_filter, &app, snapshot)
            .into_iter()
            .next()
            && hit.kind == ItemKind::Pad
        {
            let fi = hit.id.index as usize;
            let pi = hit.id.sub as usize;
            if fi < snapshot.board.footprints.len() && pi < snapshot.board.footprints[fi].pads.len() {
                let f = &snapshot.board.footprints[fi];
                let p = &f.pads[pi];
                let spec = format!("{}.{}", f.reference, p.number);
                return self.start_session(
                    snap_arc,
                    Start::Pad(&spec),
                    self.preferred_layer,
                    Some(spec.clone()),
                );
            }
        }

        // 2. Via
        let via_filter = kind_filter(false, true, false);
        if let Some(hit) = pick(point, self.pick_radius, &via_filter, &app, snapshot)
            .into_iter()
            .next()
            && hit.kind == ItemKind::Via
        {
            let idx = hit.id.index as usize;
            if idx < snapshot.board.vias.len() && !snapshot.board.vias[idx].net.is_none() {
                return self.start_session(
                    snap_arc,
                    Start::Via {
                        index: idx,
                        layer: self.preferred_layer,
                    },
                    self.preferred_layer,
                    None,
                );
            }
        }

        // 3. Track end (or track body)
        let track_filter = kind_filter(false, false, true);
        if let Some(hit) = pick(point, self.pick_radius, &track_filter, &app, snapshot)
            .into_iter()
            .next()
            && hit.kind == ItemKind::Track
        {
            let idx = hit.id.index as usize;
            if idx < snapshot.board.tracks.len() && !snapshot.board.tracks[idx].net.is_none() {
                let t = &snapshot.board.tracks[idx];
                let (a, b) = t.endpoints();
                let da = a.dist(point);
                let db = b.dist(point);
                let start = if da.min(db) <= self.pick_radius as f64 {
                    Start::TrackEnd {
                        index: idx,
                        at_b: db < da,
                    }
                } else {
                    Start::Track {
                        index: idx,
                        at: point,
                    }
                };
                return self.start_session(snap_arc, start, None, None);
            }
        }

        // 4. Ratsnest line
        if let Some(conn) = snapshot.connectivity() {
            let mut best: Option<(f64, usize)> = None;
            let max_d = self.pick_radius as f64;
            for (i, e) in conn.ratsnest.iter().enumerate() {
                let d = point_to_segment_dist(point, e.a, e.b);
                if d <= max_d && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, i));
                }
            }
            if let Some((_, idx)) = best {
                return self.start_session(
                    snap_arc,
                    Start::Ratsnest {
                        index: idx,
                        near: point,
                    },
                    self.preferred_layer,
                    None,
                );
            }
        }

        ToolStep::cont()
    }

    fn start_session(
        &mut self,
        snap_arc: Arc<Snapshot>,
        start: Start<'_>,
        layer: Option<LayerId>,
        pad_spec: Option<String>,
    ) -> ToolStep {
        // In single-leg mode a start on a net of no pair is an ordinary route.
        let leg = if self.single_mode {
            Route::begin_leg(snap_arc.clone(), start, layer, None, self.settings.clone()).ok()
        } else {
            None
        };
        let begun = match leg {
            Some(route) => Ok(route),
            None => Route::begin_on(snap_arc.clone(), start, layer, None, self.settings.clone()),
        };
        let Ok(mut route) = begun else {
            return ToolStep::cont();
        };
        if layer.is_none()
            && let Some(conn) = snap_arc.resolved_connectivity()
        {
            route.prefer_shared_start_layer(conn);
            if route.is_single_leg() {
                route.refresh_sizes(&snap_arc.board);
            }
        }

        let mut params = Params::new();
        if let Some(spec) = pad_spec.or_else(|| route.start_pad.clone()) {
            params = params.text("from", &spec);
        } else {
            let from_xy = format!("{:.6},{:.6}", to_mm(route.start.x), to_mm(route.start.y));
            params = params.text("from", &from_xy);
            if !route.net.is_none() {
                let net_name = snap_arc.board.net_name(route.net);
                if !net_name.is_empty() {
                    params = params.text("net", net_name);
                }
            }
        }
        if let Some(l) = layer {
            let layer_name = l.name();
            params = params.text("layer", &layer_name);
        }
        if route.is_single_leg() {
            params = params.with("single", Value::Bool(true));
        }

        self.pending_begin = Some(PendingBegin {
            live: Live::Single(Box::new(route)),
            snapshot: snap_arc,
        });

        let mut step = ToolStep::emit(ToolCommand::new("route.begin", params));
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }

    fn snap_route_point(&self, pt: Point, modifiers: Modifiers, snapshot: &Snapshot) -> Point {
        let Some(snapper) = &self.snapper else {
            return pt;
        };
        let mut ctx = SnapContext::cursor(modifiers).with_object_type(GridObjectType::Routing);
        if let Some(session) = &self.session {
            ctx = ctx
                .with_active_layer(session.live.layer())
                .with_reference_point(session.live.head());
        } else if let Some(layer) = self.preferred_layer {
            ctx = ctx.with_active_layer(layer);
        }
        snapper.snap(pt, &ctx, snapshot).point
    }

    fn click_segment(
        &mut self,
        raw_point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        if self.session.is_none() {
            return ToolStep::cont();
        }
        let point = self.snap_route_point(raw_point, modifiers, snapshot);
        let target = self.target_at(raw_point, point, snapshot);
        let params = match &target {
            Target::Point(p) => Params::new()
                .with("x", Value::Length(p.x))
                .with("y", Value::Length(p.y)),
            Target::Pad(pad) => Params::new().text("pad", pad),
        };
        self.pending_ops.push_back(PendingOp::Step(target));
        let mut step = ToolStep::emit(ToolCommand::new("route.to", params));
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }

    fn handle_value(&mut self, name: &str, value: &Value) -> ToolStep {
        if let ("pair" | "single_leg", Value::Bool(on)) = (name, value) {
            if name == "pair" {
                self.pair_mode = *on;
            } else {
                self.single_mode = *on;
            }
            let mut step = ToolStep::cont();
            if let Some(hint) = self.status_hint() {
                step = step.with_hint(hint);
            }
            return step;
        }
        // The override of a pair route is held by the engine's session, not by the settings.
        if let (Some(dim @ ("width" | "gap" | "via_gap")), Value::Length(_)) = (name.strip_prefix("pair_"), value) {
            return ToolStep::emit(ToolCommand::new("route.pair_set", Params::new().with(dim, value.clone())));
        }
        let mut next = self.settings.clone();
        let (cmd_id, params) = match (name, value) {
            ("width", Value::Text(raw)) => {
                let Ok(choice) = parse_width_choice_str(raw) else {
                    return ToolStep::cont();
                };
                next.width_choice = choice;
                ("route.options", Params::new().text("width", raw.trim()))
            }
            ("via_size", Value::Text(raw)) => {
                let Ok(choice) = parse_via_choice_str(raw) else {
                    return ToolStep::cont();
                };
                next.via_choice = choice;
                ("route.options", Params::new().text("via", raw.trim()))
            }
            ("layer_pair", Value::Text(raw)) => {
                let trimmed = raw.trim();
                let target = if trimmed.is_empty()
                    || trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("off")
                {
                    "none"
                } else {
                    trimmed
                };
                let mut step = ToolStep::emit(ToolCommand::new(
                    "route.use_pair",
                    Params::new().text("name", target),
                ));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                return step;
            }
            ("mode", Value::Text(raw)) => {
                let Ok(mode) = ConflictMode::parse(raw) else {
                    return ToolStep::cont();
                };
                next.conflict_mode = mode;
                ("route.options", Params::new().text("mode", mode.as_str()))
            }
            ("corner", Value::Text(raw)) => {
                let Ok(corner) = CornerStyle::parse(raw) else {
                    return ToolStep::cont();
                };
                next.corner_style = corner;
                ("route.options", Params::new().text("corner", corner.as_str()))
            }
            ("posture", Value::Text(raw)) => {
                let Ok(posture) = Posture::parse(raw) else {
                    return ToolStep::cont();
                };
                next.posture = posture;
                ("route.options", Params::new().text("posture", posture.as_str()))
            }
            ("shove_vias", Value::Bool(b)) => {
                next.shove_vias = *b;
                ("route.options", Params::new().with("shove_vias", Value::Bool(*b)))
            }
            _ => return ToolStep::cont(),
        };
        self.sync_route_settings(&next);
        let mut step = ToolStep::emit(ToolCommand::new(cmd_id, params));
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers, snapshot: &Snapshot) -> ToolStep {
        if modifiers.ctrl || modifiers.alt {
            return ToolStep::cont();
        }
        match key {
            Key::Char('w') | Key::Char('W') => {
                let mut step = ToolStep::emit(ToolCommand::new("route.next_mode", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            Key::Char('/') => {
                let mut step =
                    ToolStep::emit(ToolCommand::new("route.toggle_posture", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            Key::Char('v') | Key::Char('V') if self.session.is_some() => {
                let (target_layer, explicit_layer) = {
                    let session = self.session.as_ref().unwrap();
                    if let Some(pair_target) = snapshot
                        .board
                        .route_layer_pairs
                        .toggle_target(session.live.layer())
                    {
                        (pair_target, false)
                    } else {
                        (next_via_layer(&snapshot.board, session.live.layer()), true)
                    }
                };
                self.insert_via(target_layer, explicit_layer)
            }
            // Note: in the app UI, Backspace (`tool.back`) undoes a segment because 'u' is bound
            // to `select.connected` and '.' is bound to `edit.repeat` in `DEFAULT_BINDINGS`.
            Key::Char('u') | Key::Char('U') if self.session.is_some() => {
                self.pending_ops.push_back(PendingOp::Undo);
                let mut step = ToolStep::emit(ToolCommand::new("route.undo", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            Key::Enter if self.session.is_some() => {
                self.pending_ops.push_back(PendingOp::Commit);
                let mut step = ToolStep::emit(ToolCommand::new("route.commit", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            _ => ToolStep::cont(),
        }
    }

    fn insert_via(&mut self, target_layer: LayerId, explicit_layer: bool) -> ToolStep {
        if self.session.is_none() {
            return ToolStep::cont();
        }
        self.pending_ops.push_back(PendingOp::Via(target_layer));
        let params = if explicit_layer {
            let layer_name = target_layer.name();
            Params::new().text("layer", &layer_name)
        } else {
            Params::new()
        };
        let mut step = ToolStep::emit(ToolCommand::new("route.via", params));
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }
}

impl Tool for RouteTool {
    fn id(&self) -> &str {
        ROUTE_TOOL_ID
    }

    fn title(&self) -> &str {
        "Route"
    }

    fn activate(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.board_has_pairs = has_pairs(&snapshot.board);
        let mut step = ToolStep::cont();
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerMove { point, modifiers } => {
                if self.session.is_some() {
                    let snapped = self.snap_route_point(*point, *modifiers, snapshot);
                    let target = self.target_at(*point, snapped, snapshot);
                    self.dispatch_preview(target);
                }
                ToolStep::cont()
            }
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                modifiers,
            } => {
                if self.session.is_none() {
                    self.begin_at(*point, snapshot)
                } else {
                    self.click_segment(*point, *modifiers, snapshot)
                }
            }
            Input::Point(point) => {
                if self.session.is_none() {
                    self.begin_at(*point, snapshot)
                } else {
                    self.click_segment(*point, Modifiers::NONE, snapshot)
                }
            }
            Input::Key { key, modifiers } => self.handle_key(*key, *modifiers, snapshot),
            Input::Layer(layer) => {
                self.preferred_layer = Some(*layer);
                if self.session.as_ref().is_some_and(|s| s.live.layer() != *layer) {
                    self.insert_via(*layer, true)
                } else {
                    ToolStep::cont()
                }
            }
            Input::Value { name, value } => self.handle_value(name, value),
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let Some(session) = self.session.as_ref() else {
            return Overlay::new();
        };
        let mut out = Overlay::new();
        for state in self.overlay_states() {
            let leg = build_route_tool_overlay(&session.snapshot.board, &state);
            out.primitives.extend(leg.primitives);
        }
        if let Some(readout) = &session.readout {
            out.push(super::pair_readout::primitive(session.live.head(), readout, self.units.get()));
        }
        out
    }

    fn step_back(&mut self) -> bool {
        false
    }

    fn can_step_back(&self) -> bool {
        false
    }

    fn last_point(&self) -> Option<Point> {
        self.session.as_ref().map(|s| s.live.head())
    }

    fn status_hint(&self) -> Option<String> {
        let hint = match &self.session {
            Some(s) if s.live.pair().is_some() => "Click to add a corner or finish on a pad of the pair · V via pair · / posture · W mode · U undo · Enter finish · Esc cancel",
            Some(_) => "Click to add a corner · V via · / posture · W mode · U undo · Enter finish · Esc cancel",
            None if self.single_mode => "Click a pad of a pair to route one leg · Esc cancel",
            None if self.pair_mode => "Click a pad of a differential pair to route both nets · Esc cancel",
            None => "Click a pad, via, track end, or ratsnest line to start routing · Esc cancel",
        };
        Some(hint.to_string())
    }

    fn cancel(&mut self) -> ToolStep {
        if self.session.is_some() || self.pending_begin.is_some() {
            self.pending_ops.push_back(PendingOp::Abort);
            let mut step = ToolStep::emit(ToolCommand::new("route.abort", Params::new()));
            if let Some(hint) = self.status_hint() {
                step = step.with_hint(hint);
            }
            step
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        if self.session.is_some() {
            self.pending_ops.push_back(PendingOp::Commit);
            ToolStep::finish(vec![ToolCommand::new("route.commit", Params::new())])
        } else {
            ToolStep::finish(Vec::new())
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.session.is_some()
    }

    fn options(&self) -> Schema {
        let mut schema = Schema::new();
        if self.board_has_pairs || self.pair_mode {
            schema = schema.with(
                ParamSpec::optional("pair", ParamType::Bool, Value::Bool(self.pair_mode))
                    .doc("Route both nets of a differential pair from a pad of either net."),
            );
        }
        if self.board_has_pairs || self.single_mode {
            schema = schema.with(
                ParamSpec::optional("single_leg", ParamType::Bool, Value::Bool(self.single_mode))
                    .doc("Route one leg of a differential pair alone, at the pair's width."),
            );
        }
        if let Some(pair) = self.pair_route() {
            let dims = pair.next_dims();
            for (name, value, doc) in [
                ("pair_width", dims.width, "Track width of both legs from the next step."),
                ("pair_gap", dims.gap, "Edge-to-edge gap between the legs from the next step."),
                ("pair_via_gap", dims.via_gap, "Edge-to-edge gap between the vias of the next via pair."),
            ] {
                schema = schema.with(ParamSpec::optional(name, ParamType::Length, Value::Length(value)).unit("mm").doc(doc));
            }
        }
        schema
            .with(
                ParamSpec::optional(
                    "width",
                    ParamType::Text,
                    Value::Text(format_width_choice_str(self.settings.width_choice)),
                )
                .doc("Track width: \"rule\" (from netclass) or a length in mm."),
            )
            .with(
                ParamSpec::optional(
                    "via_size",
                    ParamType::Text,
                    Value::Text(format_via_choice_str(self.settings.via_choice)),
                )
                .doc("Via size/drill: \"rule\" (from netclass) or \"<size>/<drill>\" in mm."),
            )
            .with(
                ParamSpec::optional(
                    "layer_pair",
                    ParamType::Text,
                    Value::Text("none".into()),
                )
                .doc("Active copper layer pair toggled when dropping a via, or \"none\"."),
            )
            .with(
                ParamSpec::optional(
                    "mode",
                    ParamType::Text,
                    Value::Text(self.settings.conflict_mode.as_str().into()),
                )
                .choices(["reject", "stop", "ignore", "walkaround", "shove", "hug"])
                .doc("Conflict mode: \"reject\", \"stop\", \"ignore\", \"walkaround\", \"shove\", or \"hug\"."),
            )
            .with(
                ParamSpec::optional(
                    "corner",
                    ParamType::Text,
                    Value::Text(self.settings.corner_style.as_str().into()),
                )
                .choices(["45", "90", "any", "arc45", "arc90"])
                .doc("Corner style: \"45\" (default), \"90\", \"any\", \"arc45\", or \"arc90\"."),
            )
            .with(
                ParamSpec::optional(
                    "posture",
                    ParamType::Text,
                    Value::Text(self.settings.posture.as_str().into()),
                )
                .choices(["auto", "diagonal_first", "straight_first"])
                .doc("Two-segment posture: \"auto\" (default), \"diagonal_first\", or \"straight_first\"."),
            )
            .with(
                ParamSpec::optional(
                    "shove_vias",
                    ParamType::Bool,
                    Value::Bool(self.settings.shove_vias),
                )
                .doc("Allow shoving vias in shove mode (default true)."),
            )
    }

    fn option_ranges(&self) -> Vec<OptionRange> {
        let Some(limits) = self.pair_route().map(PairRoute::limits) else {
            return Vec::new();
        };
        [("pair_width", limits.width), ("pair_gap", limits.gap), ("pair_via_gap", limits.via_gap)]
            .into_iter()
            .map(|(name, range)| OptionRange { name: name.into(), min: range.min, max: range.max })
            .collect()
    }

    fn poll(&mut self) -> bool {
        let mut applied = false;
        let mut re_preview = None;
        {
            let rx = self.rx.lock().unwrap();
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    JobResult::Preview { seq, result, readout } => {
                        if seq > self.last_applied {
                            self.last_applied = seq;
                            if let Some(session) = self.session.as_mut() {
                                session.readout = readout;
                                match result {
                                    Some(Ok(tracks)) => {
                                        session.preview_tracks = tracks;
                                        session.rejection = None;
                                    }
                                    Some(Err((blocker, furthest))) => {
                                        session.rejection = Some((blocker, furthest));
                                        session.preview_tracks =
                                            session.live.rejected_stub(furthest);
                                    }
                                    None => {}
                                }
                                applied = true;
                            }
                        }
                    }
                    JobResult::Step {
                        seq,
                        live,
                        outcome,
                        head_ratsnests,
                        readout,
                    } => {
                        if seq > self.last_step_applied {
                            self.last_step_applied = seq;
                            if let Some(session) = self.session.as_mut() {
                                match outcome {
                                    Outcome::Accepted { .. } => {
                                        session.live = live;
                                        session.live.apply_settings(&self.settings);
                                        session.preview_tracks.clear();
                                        session.rejection = None;
                                        session.head_ratsnests = head_ratsnests;
                                        session.readout = readout;
                                        re_preview = session.last_cursor.clone();
                                    }
                                    Outcome::Rejected { blocker, furthest } => {
                                        session.rejection = Some((blocker, furthest));
                                        session.preview_tracks =
                                            session.live.rejected_stub(furthest);
                                    }
                                }
                                applied = true;
                            }
                        }
                    }
                }
            }
        }
        if self.last_applied >= self.latest_dispatched {
            *self.pending_preview.lock().unwrap() = None;
        }
        if !self.step_in_flight() {
            *self.pending_step.lock().unwrap() = None;
        }
        let (pumped_applied, pumped_preview) = self.pump_confirmed_ops();
        applied |= pumped_applied;
        if pumped_preview.is_some() {
            re_preview = pumped_preview;
        }
        if !self.step_in_flight()
            && self.confirmed_ops.is_empty()
            && let Some(target) = re_preview
        {
            self.dispatch_preview(target);
        }
        applied
    }

    fn has_pending_work(&self) -> bool {
        self.last_applied < self.latest_dispatched
            || self.step_in_flight()
            || !self.confirmed_ops.is_empty()
    }

    fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn set_jobs(&mut self, jobs: Arc<Jobs>) {
        self.jobs = Some(jobs);
    }

    fn sync_route_settings(&mut self, settings: &RouteSettings) {
        let changed = self.settings != *settings;
        self.settings = settings.clone();
        if let Some(pending) = self.pending_begin.as_mut() {
            pending.live.apply_settings(settings);
        }
        let mut re_preview = None;
        if let Some(session) = self.session.as_mut() {
            session.live.apply_settings(settings);
            if changed {
                session.rejection = None;
                re_preview = session.last_cursor.clone();
            }
        }
        if let Some(target) = re_preview {
            self.dispatch_preview(target);
        }
    }

    fn sync_route(&mut self, route: Option<&Route>, snapshot: Option<&Snapshot>) {
        let Some(eng_route) = route else {
            self.synced_route_rev = None;
            if self.route().is_some() {
                self.clear_session();
            }
            return;
        };
        if self.synced_route_rev == Some(eng_route.rev()) {
            return;
        }
        self.synced_route_rev = Some(eng_route.rev());
        self.synced_pair_rev = None;
        let snapshot = snapshot
            .map(|s| Arc::new(s.clone()))
            .or_else(|| eng_route.snapshot().cloned());
        self.adopt(Live::Single(Box::new(eng_route.clone())), snapshot);
    }

    fn sync_pair_route(&mut self, pair: Option<&PairRoute>, snapshot: Option<&Snapshot>) {
        let Some(eng_pair) = pair else {
            self.synced_pair_rev = None;
            if self.pair_route().is_some() {
                self.clear_session();
            }
            return;
        };
        if self.synced_pair_rev == Some(eng_pair.rev()) {
            return;
        }
        self.synced_pair_rev = Some(eng_pair.rev());
        self.synced_route_rev = None;
        let mut live = Live::Pair(Box::new(eng_pair.clone()));
        live.apply_settings(&self.settings);
        self.adopt(live, snapshot.map(|s| Arc::new(s.clone())));
    }

    fn on_command_result(&mut self, cmd_id: &str, ok: bool, snapshot: Option<&Snapshot>) {
        match cmd_id {
            "route.begin" | "route.pair" => {
                let pending = self.pending_begin.take();
                if ok && let Some(mut b) = pending {
                    b.live.apply_settings(&self.settings);
                    let snapshot = snapshot
                        .map(|s| Arc::new(s.clone()))
                        .unwrap_or(b.snapshot);
                    self.session = Some(RouteSession::new(b.live, snapshot, None));
                    self.dispatch_readout();
                }
            }
            "route.to" => {
                let op = pop_matching(&mut self.pending_ops, |o| matches!(o, PendingOp::Step(_)));
                if ok && let Some(PendingOp::Step(target)) = op {
                    self.enqueue_confirmed_op(ConfirmedOp::Step {
                        target,
                        snapshot: snapshot.map(|s| Arc::new(s.clone())),
                    });
                }
            }
            "route.via" => {
                let op = pop_matching(&mut self.pending_ops, |o| matches!(o, PendingOp::Via(_)));
                if ok && let Some(PendingOp::Via(layer)) = op {
                    self.enqueue_confirmed_op(ConfirmedOp::Via {
                        layer,
                        snapshot: snapshot.map(|s| Arc::new(s.clone())),
                    });
                }
            }
            "route.undo" => {
                let op = pop_matching(&mut self.pending_ops, |o| matches!(o, PendingOp::Undo));
                if ok && op.is_some() {
                    self.enqueue_confirmed_op(ConfirmedOp::Undo {
                        snapshot: snapshot.map(|s| Arc::new(s.clone())),
                    });
                }
            }
            "route.commit" => {
                let _ = pop_matching(&mut self.pending_ops, |o| matches!(o, PendingOp::Commit));
                if ok {
                    self.clear_session();
                }
            }
            "route.abort" => {
                let _ = pop_matching(&mut self.pending_ops, |o| matches!(o, PendingOp::Abort));
                if ok {
                    self.clear_session();
                }
            }
            _ => {}
        }
        if let Some(snapshot) = snapshot
            && self.session.is_none()
        {
            self.board_has_pairs = has_pairs(&snapshot.board);
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

fn has_pairs(board: &Board) -> bool {
    !ticad_rules::diffpair::all_pairs(board).is_empty()
}

fn pop_matching<T>(queue: &mut VecDeque<T>, pred: impl Fn(&T) -> bool) -> Option<T> {
    let pos = queue.iter().position(pred)?;
    queue.remove(pos)
}

fn kind_filter(pads: bool, vias: bool, tracks: bool) -> Filter {
    let mut filter = Filter::all();
    filter.footprints = false;
    filter.pads = pads;
    filter.tracks = tracks;
    filter.vias = vias;
    filter.zones = false;
    filter.rule_areas = false;
    filter.text = false;
    filter.graphics = false;
    filter.dimensions = false;
    filter.points = false;
    filter.barcodes = false;
    filter.other = false;
    filter
}

fn next_via_layer(board: &Board, current: LayerId) -> LayerId {
    let copper: Vec<LayerId> = board.copper_layers().iter().collect();
    if let Some(pos) = copper.iter().position(|&l| l == current)
        && copper.len() > 1
    {
        return copper[(pos + 1) % copper.len()];
    }
    if current == LayerId::F_CU {
        LayerId::B_CU
    } else {
        LayerId::F_CU
    }
}

fn point_to_segment_dist(p: Point, a: Point, b: Point) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.0 {
        return p.dist(a);
    }
    let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0);
    let px = a.x as f64 + t * dx;
    let py = a.y as f64 + t * dy;
    ((p.x as f64 - px).powi(2) + (p.y as f64 - py).powi(2)).sqrt()
}

fn format_width_choice_str(w: WidthChoice) -> String {
    match w {
        WidthChoice::Rule => "rule".into(),
        WidthChoice::Fixed(nm) => format!("{}mm", ticad_model::units::fmt_mm(nm)),
    }
}

fn format_via_choice_str(v: ViaChoice) -> String {
    match v {
        ViaChoice::Rule => "rule".into(),
        ViaChoice::Fixed { size, drill } => {
            ticad_route::sizes::fmt_via_size(ticad_model::defaults::ViaSize {
                diameter: size,
                drill,
            })
        }
    }
}

fn parse_width_choice_str(s: &str) -> Result<WidthChoice, String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("rule") || t.eq_ignore_ascii_case("auto") {
        return Ok(WidthChoice::Rule);
    }
    let nm = parse_length(t, LengthUnit::Mm).map_err(|e| format!("invalid width '{s}': {e}"))?;
    if nm <= 0 {
        return Err(format!("width must be positive, got '{s}'"));
    }
    Ok(WidthChoice::Fixed(nm))
}

fn parse_via_choice_str(s: &str) -> Result<ViaChoice, String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("rule") || t.eq_ignore_ascii_case("auto") {
        return Ok(ViaChoice::Rule);
    }
    let Some((sz, dr)) = t.split_once('/') else {
        return Err(format!(
            "invalid via '{s}' (expected 'rule' or '<size>/<drill>' in mm)"
        ));
    };
    let size = parse_length(sz.trim(), LengthUnit::Mm).map_err(|e| format!("invalid via size: {e}"))?;
    let drill = parse_length(dr.trim(), LengthUnit::Mm).map_err(|e| format!("invalid via drill: {e}"))?;
    if size <= 0 || drill <= 0 || drill >= size {
        return Err(format!("invalid via dimensions '{s}'"));
    }
    Ok(ViaChoice::Fixed { size, drill })
}
