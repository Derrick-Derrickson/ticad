//! Interactive canvas routing tool (`RouteTool`, T2.545, REQ_RTE_001, REQ_RTE_008, REQ_RTE_025).
//!
//! Begins a route session on a click on a pad, via, track end, or ratsnest line; dispatches
//! cursor moves to a preview copy of the session on a worker thread (UIG-107); fixes segments
//! on click; and translates tool keys into `route.next_mode`, `route.toggle_posture`,
//! `route.via`, and `route.undo` registry commands so canvas routing matches `tl` and MCP.

use crate::appearance::AppearanceHandle;
use crate::overlays::route::{format_blocker_reason, item_bbox, RouteOverlayState};
use crate::pick::{pick, Filter};
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool,
    ToolCommand, ToolStep,
};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::item::ItemKind;
use ticad_model::{to_mm, Board, LayerId, Nm, Point, Track, TrackGeom};
use ticad_route::endpoints::HeadRatsnest;
use ticad_route::{Blocker, ConflictMode, Outcome, Posture, Route, RouteSettings, Start};

/// Stable tool identifier for interactive single-track routing.
pub const ROUTE_TOOL_ID: &str = "route";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;

const PENDING_COLOR: OverlayColor = OverlayColor::rgba(255, 210, 70, 235);
const PREVIEW_COLOR: OverlayColor = OverlayColor::rgba(120, 220, 255, 220);
const CLEARANCE_COLOR: OverlayColor = OverlayColor::rgba(130, 170, 255, 130);
const RATSNEST_COLOR: OverlayColor = OverlayColor::rgba(255, 185, 90, 190);
const VIOLATION_COLOR: OverlayColor = OverlayColor::rgba(255, 175, 45, 240);
const ERROR_COLOR: OverlayColor = OverlayColor::rgba(255, 75, 75, 245);

struct PreviewJobResult {
    seq: u64,
    result: Result<Vec<Track>, (Blocker, Point)>,
}

struct RouteSession {
    route: Route,
    snapshot: Arc<Snapshot>,
    preview_tracks: Vec<Track>,
    rejection: Option<(Blocker, Point)>,
    head_ratsnest: Option<HeadRatsnest>,
    last_cursor: Option<Point>,
}

/// Interactive canvas routing tool (`"route"`).
pub struct RouteTool {
    appearance: AppearanceHandle,
    settings: RouteSettings,
    preferred_layer: Option<LayerId>,
    pick_radius: Nm,
    session: Option<RouteSession>,
    next_seq: u64,
    latest_dispatched: u64,
    last_applied: u64,
    tx: mpsc::Sender<PreviewJobResult>,
    rx: Mutex<mpsc::Receiver<PreviewJobResult>>,
    pending_handle: Mutex<Option<JoinHandle<()>>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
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
            settings,
            preferred_layer: None,
            pick_radius: DEFAULT_PICK_RADIUS_NM,
            session: None,
            next_seq: 0,
            latest_dispatched: 0,
            last_applied: 0,
            tx,
            rx: Mutex::new(rx),
            pending_handle: Mutex::new(None),
            wake: None,
        }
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

    /// Active preview route session, if routing is in progress.
    pub fn route(&self) -> Option<&Route> {
        self.session.as_ref().map(|s| &s.route)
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

    /// Build a [`RouteOverlayState`] snapshot for [`crate::overlays::route::build_route_overlay`].
    pub fn overlay_state(&self) -> Option<RouteOverlayState> {
        let s = self.session.as_ref()?;
        Some(RouteOverlayState {
            head: s.route.head,
            layer: s.route.layer,
            width_nm: s.route.width,
            clearance_nm: s.route.clearance,
            pending_tracks: s.route.tracks.clone(),
            pending_vias: s.route.vias.clone(),
            preview_tracks: s.preview_tracks.clone(),
            rejection: s.rejection.clone(),
            violations: s.route.violations(),
            head_ratsnest: s.head_ratsnest.clone(),
        })
    }

    /// Wait for any in-flight background preview job to complete and apply its result.
    pub fn wait_for_preview(&mut self) -> bool {
        let handle = self.pending_handle.lock().unwrap().take();
        if let Some(h) = handle {
            let _ = h.join();
        }
        self.poll()
    }

    fn dispatch_preview(&mut self, target: Point) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.route.record_cursor(target);
        session.last_cursor = Some(target);
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        self.latest_dispatched = seq;

        let route_copy = session.route.clone();
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let handle = std::thread::spawn(move || {
            let result = route_copy.preview(target);
            let _ = tx.send(PreviewJobResult { seq, result });
            if let Some(w) = wake {
                w();
            }
        });
        *self.pending_handle.lock().unwrap() = Some(handle);
    }

    fn clear_session(&mut self) {
        self.session = None;
        // Advance last_applied so any in-flight preview result for the aborted/committed route is ignored.
        self.last_applied = self.latest_dispatched;
        let _ = self.pending_handle.lock().unwrap().take();
    }

    fn begin_at(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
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
        let Ok(route) = Route::begin_on(snap_arc.clone(), start, layer, None, self.settings.clone())
        else {
            return ToolStep::cont();
        };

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
        let layer_name = route.layer.name();
        params = params.text("layer", &layer_name);

        let head_ratsnest = route.head_ratsnest();
        self.session = Some(RouteSession {
            route,
            snapshot: snap_arc,
            preview_tracks: Vec::new(),
            rejection: None,
            head_ratsnest,
            last_cursor: None,
        });

        let mut step = ToolStep::emit(ToolCommand::new("route.begin", params));
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }

    fn click_segment(&mut self, point: Point) -> ToolStep {
        let Some(session) = self.session.as_mut() else {
            return ToolStep::cont();
        };
        let before_len = session.route.tracks.len();
        let outcome = session.route.step(point);
        match outcome {
            Outcome::Accepted { reached_pad, .. } => {
                session.preview_tracks.clear();
                session.rejection = None;
                session.head_ratsnest = session.route.head_ratsnest();

                let mut commands = Vec::new();
                for tr in &session.route.tracks[before_len..] {
                    let (_, end) = tr.endpoints();
                    commands.push(ToolCommand::new(
                        "route.to",
                        Params::new()
                            .with("x", Value::Length(end.x))
                            .with("y", Value::Length(end.y)),
                    ));
                }

                if reached_pad.is_some() {
                    commands.push(ToolCommand::new("route.commit", Params::new()));
                    self.clear_session();
                }

                let mut step = ToolStep {
                    commands,
                    outcome: crate::tool::ToolOutcome::Continue,
                    status_hint: self.status_hint(),
                };
                if step.status_hint.is_none() {
                    step.status_hint = self.status_hint();
                }
                step
            }
            Outcome::Rejected { blocker, furthest } => {
                session.preview_tracks.clear();
                session.rejection = Some((blocker, furthest));
                let mut step = ToolStep::cont();
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
        }
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers, snapshot: &Snapshot) -> ToolStep {
        if modifiers.ctrl || modifiers.alt {
            return ToolStep::cont();
        }
        match key {
            Key::Char('w') | Key::Char('W') => {
                let next = self.settings.conflict_mode.next();
                self.settings.conflict_mode = next;
                let mut re_preview = None;
                if let Some(session) = self.session.as_mut() {
                    session.route.set_conflict_mode(next);
                    session.rejection = None;
                    re_preview = session.last_cursor;
                }
                if let Some(pt) = re_preview {
                    self.dispatch_preview(pt);
                }
                let mut step = ToolStep::emit(ToolCommand::new("route.next_mode", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            Key::Char('/') => {
                let mut re_preview = None;
                if let Some(session) = self.session.as_mut() {
                    let p = session.route.toggle_posture();
                    self.settings.posture = p;
                    re_preview = session.last_cursor;
                } else {
                    self.settings.posture = match self.settings.posture {
                        Posture::Auto | Posture::StraightFirst => Posture::DiagonalFirst,
                        Posture::DiagonalFirst => Posture::StraightFirst,
                    };
                }
                if let Some(pt) = re_preview {
                    self.dispatch_preview(pt);
                }
                let mut step =
                    ToolStep::emit(ToolCommand::new("route.toggle_posture", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            Key::Char('v') | Key::Char('V') if self.session.is_some() => {
                let target_layer = {
                    let session = self.session.as_ref().unwrap();
                    next_via_layer(&snapshot.board, session.route.layer)
                };
                self.insert_via(target_layer, snapshot)
            }
            Key::Char('u') | Key::Char('U') if self.session.is_some() => {
                let mut re_preview = None;
                if let Some(session) = self.session.as_mut() {
                    if session.route.pending_len() > 0 {
                        session.route.undo(1);
                    }
                    session.preview_tracks.clear();
                    session.rejection = None;
                    session.head_ratsnest = session.route.head_ratsnest();
                    re_preview = session.last_cursor;
                }
                if let Some(pt) = re_preview {
                    self.dispatch_preview(pt);
                }
                let mut step = ToolStep::emit(ToolCommand::new("route.undo", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            Key::Enter | Key::Char('.') if self.session.is_some() => {
                self.clear_session();
                let mut step = ToolStep::emit(ToolCommand::new("route.commit", Params::new()));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            _ => ToolStep::cont(),
        }
    }

    fn insert_via(&mut self, target_layer: LayerId, snapshot: &Snapshot) -> ToolStep {
        let Some(session) = self.session.as_mut() else {
            return ToolStep::cont();
        };
        let outcome = if let Some(idx) = snapshot.index() {
            session.route.via(&snapshot.board, idx, target_layer)
        } else {
            session.route.via_on_snapshot(target_layer)
        };
        match outcome {
            Outcome::Accepted { .. } => {
                session.preview_tracks.clear();
                session.rejection = None;
                session.head_ratsnest = session.route.head_ratsnest();
                let layer_name = target_layer.name();
                let mut step = ToolStep::emit(ToolCommand::new(
                    "route.via",
                    Params::new().text("layer", &layer_name),
                ));
                if let Some(hint) = self.status_hint() {
                    step = step.with_hint(hint);
                }
                step
            }
            Outcome::Rejected { blocker, furthest } => {
                session.rejection = Some((blocker, furthest));
                ToolStep::cont()
            }
        }
    }
}

impl Tool for RouteTool {
    fn id(&self) -> &str {
        ROUTE_TOOL_ID
    }

    fn title(&self) -> &str {
        "Route"
    }

    fn activate(&mut self, _snapshot: &Snapshot) -> ToolStep {
        let mut step = ToolStep::cont();
        if let Some(hint) = self.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerMove { point, .. } => {
                if self.session.is_some() {
                    self.dispatch_preview(*point);
                }
                ToolStep::cont()
            }
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                ..
            } => {
                if self.session.is_none() {
                    self.begin_at(*point, snapshot)
                } else {
                    self.click_segment(*point)
                }
            }
            Input::Point(point) => {
                if self.session.is_none() {
                    self.begin_at(*point, snapshot)
                } else {
                    self.click_segment(*point)
                }
            }
            Input::Key { key, modifiers } => self.handle_key(*key, *modifiers, snapshot),
            Input::Layer(layer) => {
                self.preferred_layer = Some(*layer);
                if self.session.as_ref().is_some_and(|s| s.route.layer != *layer) {
                    self.insert_via(*layer, snapshot)
                } else {
                    ToolStep::cont()
                }
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut overlay = Overlay::new();
        let Some(session) = self.session.as_ref() else {
            return overlay;
        };

        // Remaining ratsnest from the route head.
        if let Some(rat) = &session.head_ratsnest {
            overlay.push(OverlayPrimitive::Line {
                a: rat.from,
                b: rat.to,
                width_nm: 0,
                color: RATSNEST_COLOR,
            });
        }

        // Clearance envelope around pending and preview tracks.
        let env_nm = (session.route.width / 2).saturating_add(session.route.clearance);
        if env_nm > 0 {
            for tr in session
                .route
                .tracks
                .iter()
                .chain(session.preview_tracks.iter())
            {
                let (a, b) = tr.endpoints();
                overlay.push(OverlayPrimitive::Circle {
                    center: b,
                    radius: env_nm,
                    filled: false,
                    color: CLEARANCE_COLOR,
                });
                if a != b {
                    overlay.push(OverlayPrimitive::Line {
                        a,
                        b,
                        width_nm: tr.width.saturating_add(session.route.clearance.saturating_mul(2)),
                        color: CLEARANCE_COLOR,
                    });
                }
            }
        }

        // Pending (confirmed) tracks and vias.
        for tr in &session.route.tracks {
            push_track_primitive(&mut overlay, tr, PENDING_COLOR);
        }
        for via in &session.route.vias {
            overlay.push(OverlayPrimitive::Circle {
                center: via.pos,
                radius: via.size / 2,
                filled: false,
                color: PENDING_COLOR,
            });
        }

        // Live preview tracks.
        for tr in &session.preview_tracks {
            push_track_primitive(&mut overlay, tr, PREVIEW_COLOR);
        }

        // Ignore-mode violation markers.
        for v in session.route.violations() {
            overlay.push(OverlayPrimitive::Marker {
                at: v.at,
                label: Some(v.what),
                color: VIOLATION_COLOR,
            });
        }

        // Rejection blocker outline, furthest legal point marker, and reason text (UIG-059).
        if let Some((blocker, furthest)) = &session.rejection {
            if let Some(item_ref) = blocker.item
                && let Some(bbox) = item_bbox(&session.snapshot.board, item_ref)
                && !bbox.is_empty()
            {
                overlay.push(OverlayPrimitive::Rect {
                    a: bbox.min,
                    b: bbox.max,
                    filled: false,
                    color: ERROR_COLOR,
                });
            }
            overlay.push(OverlayPrimitive::Marker {
                at: *furthest,
                label: None,
                color: ERROR_COLOR,
            });
            overlay.push(OverlayPrimitive::Text {
                at: blocker.at,
                text: format_blocker_reason(blocker),
                color: ERROR_COLOR,
            });
        }

        overlay
    }

    fn step_back(&mut self) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        if session.route.pending_len() == 0 {
            return false;
        }
        session.route.undo(1);
        session.preview_tracks.clear();
        session.rejection = None;
        session.head_ratsnest = session.route.head_ratsnest();
        true
    }

    fn can_step_back(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.route.pending_len() > 0)
    }

    fn last_point(&self) -> Option<Point> {
        self.session.as_ref().map(|s| s.route.head)
    }

    fn status_hint(&self) -> Option<String> {
        if self.session.is_some() {
            Some("Click to add a corner · V via · / posture · W mode · U undo · Enter finish · Esc cancel".to_string())
        } else {
            Some("Click a pad, via, track end, or ratsnest line to start routing · Esc cancel".to_string())
        }
    }

    fn cancel(&mut self) -> ToolStep {
        if self.session.is_some() {
            self.clear_session();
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
            self.clear_session();
            ToolStep::finish(vec![ToolCommand::new("route.commit", Params::new())])
        } else {
            ToolStep::finish(Vec::new())
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.session.is_some()
    }

    fn poll(&mut self) -> bool {
        let mut applied = false;
        let rx = self.rx.lock().unwrap();
        while let Ok(msg) = rx.try_recv() {
            if msg.seq > self.last_applied {
                self.last_applied = msg.seq;
                if let Some(session) = self.session.as_mut() {
                    match msg.result {
                        Ok(tracks) => {
                            session.preview_tracks = tracks;
                            session.rejection = None;
                        }
                        Err((blocker, furthest)) => {
                            session.preview_tracks.clear();
                            session.rejection = Some((blocker, furthest));
                        }
                    }
                    applied = true;
                }
            }
        }
        if self.last_applied >= self.latest_dispatched {
            let _ = self.pending_handle.lock().unwrap().take();
        }
        applied
    }

    fn has_pending_work(&self) -> bool {
        self.last_applied < self.latest_dispatched
    }

    fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }
}

fn push_track_primitive(overlay: &mut Overlay, tr: &Track, color: OverlayColor) {
    match tr.geom {
        TrackGeom::Segment { a, b } => {
            overlay.push(OverlayPrimitive::Line {
                a,
                b,
                width_nm: tr.width,
                color,
            });
        }
        TrackGeom::Arc { start, mid, end } => {
            overlay.push(OverlayPrimitive::Arc {
                start,
                mid,
                end,
                width_nm: tr.width,
                color,
            });
        }
    }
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
