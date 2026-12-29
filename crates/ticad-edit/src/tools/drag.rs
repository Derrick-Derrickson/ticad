//! Interactive canvas drag tool for track segments, corners, and vias
//! (`DragTool`, REQ_RTE_078, ARCH_ROUTE_002, ARCH_UI_006).

use crate::appearance::AppearanceHandle;
use crate::params::{ParamSpec, ParamType};
use crate::pick::{pick, Filter};
use crate::selection::Selection;
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolStep,
};
use crate::units::{DisplayUnits, UnitsHandle};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use ticad_core::{Op, Snapshot};
use ticad_engine::command::{Params, Value};
use ticad_engine::ConflictMode;
use ticad_model::item::{Item, ItemKind};
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, LayerId, NetId, Track, TrackGeom, Via};
use ticad_route::drag::{DragItem, DragMode};
use ticad_route::locked::{protection, Protection};
use ticad_route::LegReadout;

/// Stable tool identifier for the interactive drag tool.
pub const DRAG_TOOL_ID: &str = "drag";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const DEFAULT_CORNER_RADIUS_NM: Nm = 350_000;
const PREVIEW_TRACK_COLOR: OverlayColor = OverlayColor::rgba(90, 200, 255, 220);
const PREVIEW_GUIDE_COLOR: OverlayColor = OverlayColor::rgba(255, 200, 80, 180);
const PREVIEW_ERROR_COLOR: OverlayColor = OverlayColor::rgba(235, 70, 70, 235);
const PREVIEW_TEXT_COLOR: OverlayColor = OverlayColor::rgba(240, 240, 245, 240);

/// Modifier key chosen in tool options to activate free-angle drag (UIG-088: never Alt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FreeAngleModifier {
    #[default]
    Ctrl,
    Shift,
    CtrlShift,
    None,
}

impl FreeAngleModifier {
    /// Parse a modifier name from tool options. Returns `None` for unknown values or `"alt"` (UIG-088).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Some(Self::Ctrl),
            "shift" => Some(Self::Shift),
            "ctrl+shift" | "shift+ctrl" => Some(Self::CtrlShift),
            "none" | "off" | "" => Some(Self::None),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ctrl => "ctrl",
            Self::Shift => "shift",
            Self::CtrlShift => "ctrl+shift",
            Self::None => "none",
        }
    }

    /// Whether `mods` activates free-angle mode. Never matches when `Alt` is held (UIG-088).
    pub fn matches(self, mods: Modifiers) -> bool {
        if mods.alt {
            return false;
        }
        match self {
            Self::Ctrl => mods.ctrl && !mods.shift,
            Self::Shift => mods.shift && !mods.ctrl,
            Self::CtrlShift => mods.ctrl && mods.shift,
            Self::None => false,
        }
    }
}

#[derive(Clone, Debug)]
enum DragTarget {
    Segment {
        uuid: String,
    },
    Corner {
        pos: Point,
        layer: LayerId,
        net: NetId,
    },
    Via {
        uuid: String,
    },
}

impl DragTarget {
    fn drag_item(&self) -> DragItem {
        match self {
            Self::Segment { uuid } => DragItem::segment(uuid),
            Self::Corner { pos, layer, net } => DragItem::Corner {
                pos: *pos,
                layer: Some(*layer),
                net: Some(*net),
            },
            Self::Via { uuid, .. } => DragItem::via(uuid),
        }
    }

    fn command_item(&self) -> String {
        match self {
            Self::Segment { uuid } | Self::Via { uuid, .. } => uuid.clone(),
            Self::Corner { pos, .. } => format_point_mm(*pos),
        }
    }
}

#[derive(Clone, Debug)]
struct DragOp {
    target: DragTarget,
    start: Point,
    current: Point,
    free_angle_held: bool,
    /// Whether a differential pair drags both legs.
    coupled_held: bool,
    /// The dragged item is copper of a differential pair.
    pair: bool,
    preview_tracks: Vec<Track>,
    preview_vias: Vec<Via>,
    preview_error: Option<String>,
    /// The uncoupled lengths, while one leg of a differential pair is dragged.
    preview_readout: Option<LegReadout>,
}

struct DragPreviewResult {
    gen_id: u64,
    tracks: Vec<Track>,
    vias: Vec<Via>,
    error: Option<String>,
    readout: Option<LegReadout>,
}

struct PendingDragJob {
    handle: JoinHandle<()>,
    rx: Mutex<mpsc::Receiver<DragPreviewResult>>,
}

/// Interactive canvas drag tool for track segments, corners, and vias (`"drag"`).
pub struct DragTool {
    selection: Arc<Mutex<Selection>>,
    appearance: AppearanceHandle,
    units: UnitsHandle,
    pick_radius: Nm,
    corner_radius: Nm,
    free_angle_modifier: FreeAngleModifier,
    free_angle: bool,
    coupled: bool,
    conflict_override: Option<ConflictMode>,
    op: Option<DragOp>,
    job_generation: Arc<AtomicU64>,
    pending_job: Option<PendingDragJob>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for DragTool {
    fn default() -> Self {
        Self::new(
            Arc::new(Mutex::new(Selection::new())),
            AppearanceHandle::default(),
        )
    }
}

impl DragTool {
    /// Create a drag tool bound to shared `selection` and `appearance`.
    pub fn new(selection: Arc<Mutex<Selection>>, appearance: AppearanceHandle) -> Self {
        Self {
            selection,
            appearance,
            units: UnitsHandle::default(),
            pick_radius: DEFAULT_PICK_RADIUS_NM,
            corner_radius: DEFAULT_CORNER_RADIUS_NM,
            free_angle_modifier: FreeAngleModifier::default(),
            free_angle: false,
            coupled: true,
            conflict_override: None,
            op: None,
            job_generation: Arc::new(AtomicU64::new(0)),
            pending_job: None,
            wake: None,
        }
    }

    pub fn with_units(mut self, units: UnitsHandle) -> Self {
        self.units = units;
        self
    }

    pub fn with_pick_radius(mut self, radius: Nm) -> Self {
        self.pick_radius = radius.max(0);
        self
    }

    pub fn with_conflict_mode(mut self, mode: ConflictMode) -> Self {
        self.conflict_override = Some(mode);
        self
    }

    fn effective_conflict_mode(&self) -> ConflictMode {
        self.conflict_override.unwrap_or(ConflictMode::Shove)
    }

    pub fn selection(&self) -> &Arc<Mutex<Selection>> {
        &self.selection
    }

    pub fn free_angle_modifier(&self) -> FreeAngleModifier {
        self.free_angle_modifier
    }

    fn effective_free_angle(&self, mods: Modifiers) -> bool {
        self.free_angle || self.free_angle_modifier.matches(mods)
    }

    /// Shift drags one leg of a differential pair alone, unless it is the free-angle modifier.
    fn effective_coupled(&self, mods: Modifiers) -> bool {
        let shift_taken = matches!(self.free_angle_modifier, FreeAngleModifier::Shift | FreeAngleModifier::CtrlShift);
        self.coupled && (shift_taken || mods.alt || !mods.shift)
    }

    fn copper_filter() -> Filter {
        let mut filter = Filter::all();
        filter.footprints = false;
        filter.pads = false;
        filter.zones = false;
        filter.rule_areas = false;
        filter.text = false;
        filter.graphics = false;
        filter.dimensions = false;
        filter.points = false;
        filter.other = false;
        filter.barcodes = false;
        filter.tracks = true;
        filter.vias = true;
        filter
    }

    fn pick_target(&self, point: Point, snapshot: &Snapshot) -> Option<DragTarget> {
        let app = self.appearance.get();
        let filter = Self::copper_filter();
        let candidates = pick(point, self.pick_radius, &filter, &app, snapshot);
        let board = &snapshot.board;

        for cand in candidates {
            // An owned object is still picked, so that the drag says why it is refused.
            if protection(board, &cand.uuid) == Some(Protection::Locked) {
                continue;
            }
            match cand.kind {
                ItemKind::Via => {
                    if let Some(via) = board.vias.iter().find(|v| v.uuid == cand.uuid) {
                        return Some(DragTarget::Via {
                            uuid: via.uuid.clone(),
                        });
                    }
                }
                ItemKind::Track => {
                    if let Some(track) = board.tracks.iter().find(|t| t.uuid == cand.uuid) {
                        if !matches!(track.geom, TrackGeom::Segment { .. }) {
                            continue;
                        }
                        let (a, b) = track.endpoints();
                        let corner_r = self.corner_radius.max(track.width / 2);
                        let nearest_end = [a, b]
                            .into_iter()
                            .filter(|&p| dist_sq(point, p) <= (corner_r as i128).pow(2))
                            .min_by_key(|&p| dist_sq(point, p));
                        if let Some(pos) = nearest_end
                            && !is_pad_or_via(board, track.net, track.layer, pos)
                        {
                            return Some(DragTarget::Corner {
                                pos,
                                layer: track.layer,
                                net: track.net,
                            });
                        }
                        return Some(DragTarget::Segment {
                            uuid: track.uuid.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn spawn_preview_job(&mut self, snapshot: &Snapshot) {
        let gen_id = self.job_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.pending_job = None;

        let conflict = self.effective_conflict_mode();
        let Some(op) = &mut self.op else {
            return;
        };
        let delta = Point::new(op.current.x - op.start.x, op.current.y - op.start.y);
        if delta == Point::ZERO {
            op.preview_tracks.clear();
            op.preview_vias.clear();
            op.preview_error = None;
            op.preview_readout = None;
            return;
        }

        let item = op.target.drag_item();
        let mode = DragMode::new(conflict, op.free_angle_held);
        let coupled = op.coupled_held;
        let snap = Arc::new(snapshot.clone());
        let latest_gen = self.job_generation.clone();
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::channel();

        let handle = std::thread::spawn(move || {
            let is_cancelled = || latest_gen.load(Ordering::Acquire) != gen_id;
            if is_cancelled() {
                return;
            }
            let items = [item];
            // A pair drags as `route.drag` does it.
            let leg = ticad_route::dragged_leg(&snap.board, &items);
            let (tracks, vias, error, edits) = match ticad_route::drag_pair_with_cancel(&snap, &items, delta, mode, coupled, &is_cancelled) {
                Ok(ops) => {
                    let (t, v) = extract_preview_geometry(&ops);
                    (t, v, None, ops)
                }
                Err(err) => (Vec::new(), Vec::new(), Some(err), Vec::new()),
            };
            let readout = leg.and_then(|(net, layer, at)| LegReadout::with_edits(&snap, edits, net, layer, at));
            if !is_cancelled() {
                let _ = tx.send(DragPreviewResult {
                    gen_id,
                    tracks,
                    vias,
                    error,
                    readout,
                });
                if let Some(w) = wake {
                    w();
                }
            }
        });

        self.pending_job = Some(PendingDragJob {
            handle,
            rx: Mutex::new(rx),
        });
    }

    fn clear_operation(&mut self) {
        self.job_generation.fetch_add(1, Ordering::AcqRel);
        self.pending_job = None;
        self.op = None;
    }

    fn handle_pointer_down(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        let Some(target) = self.pick_target(point, snapshot) else {
            return ToolStep::cont();
        };
        let free_angle_held = self.effective_free_angle(modifiers);
        let pair = ticad_route::dragged_leg(&snapshot.board, &[target.drag_item()]).is_some();
        self.op = Some(DragOp {
            target,
            start: point,
            current: point,
            free_angle_held,
            coupled_held: self.effective_coupled(modifiers),
            pair,
            preview_tracks: Vec::new(),
            preview_vias: Vec::new(),
            preview_error: None,
            preview_readout: None,
        });
        ToolStep::cont()
    }

    fn handle_pointer_move(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        let free_angle_held = self.effective_free_angle(modifiers);
        let coupled_held = self.effective_coupled(modifiers);
        let Some(op) = &mut self.op else {
            return ToolStep::cont();
        };
        op.current = point;
        op.free_angle_held = free_angle_held;
        op.coupled_held = coupled_held;
        self.spawn_preview_job(snapshot);
        ToolStep::cont()
    }

    fn handle_pointer_up(&mut self, point: Point, modifiers: Modifiers) -> ToolStep {
        let free_angle_held = self.effective_free_angle(modifiers);
        let coupled = self.effective_coupled(modifiers);
        let Some(op) = self.op.take() else {
            return ToolStep::cont();
        };
        self.job_generation.fetch_add(1, Ordering::AcqRel);
        self.pending_job = None;

        let delta = Point::new(point.x - op.start.x, point.y - op.start.y);
        if delta == Point::ZERO {
            return ToolStep::cont();
        }

        let mut params = Params::new()
            .text("item", &op.target.command_item())
            .text("delta", &format_point_mm(delta))
            .with("free", Value::Bool(free_angle_held))
            .text("mode", self.effective_conflict_mode().as_str());
        if !coupled {
            params = params.with("coupled", Value::Bool(false));
        }
        ToolStep::emit(ToolCommand::new("route.drag", params))
    }

    fn handle_value(&mut self, name: &str, value: &Value) -> ToolStep {
        match (name, value) {
            ("free_angle_modifier", Value::Text(raw)) => {
                if let Some(m) = FreeAngleModifier::parse(raw) {
                    self.free_angle_modifier = m;
                }
            }
            ("free_angle", Value::Bool(b)) => {
                self.free_angle = *b;
            }
            ("coupled", Value::Bool(b)) => {
                self.coupled = *b;
            }
            ("mode", Value::Text(raw)) => {
                if raw.trim().is_empty() {
                    self.conflict_override = None;
                } else if let Ok(mode) = ConflictMode::parse(raw) {
                    self.conflict_override = Some(mode);
                }
            }
            _ => {}
        }
        ToolStep::cont()
    }
}

impl Tool for DragTool {
    fn id(&self) -> &str {
        DRAG_TOOL_ID
    }

    fn title(&self) -> &str {
        "Drag"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                modifiers,
            } => self.handle_pointer_down(*point, *modifiers, snapshot),
            Input::PointerMove { point, modifiers } => {
                self.handle_pointer_move(*point, *modifiers, snapshot)
            }
            Input::PointerUp {
                point,
                button: MouseButton::Left,
                modifiers,
            } => self.handle_pointer_up(*point, *modifiers),
            Input::Key {
                key: Key::Escape, ..
            } => self.cancel(),
            Input::Value { name, value } => self.handle_value(name, value),
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        let Some(op) = &self.op else {
            return ov;
        };

        let delta = Point::new(op.current.x - op.start.x, op.current.y - op.start.y);
        let track_color = if op.preview_error.is_some() {
            PREVIEW_ERROR_COLOR
        } else {
            PREVIEW_TRACK_COLOR
        };

        if delta != Point::ZERO {
            ov.push(OverlayPrimitive::Line {
                a: op.start,
                b: op.current,
                width_nm: 0,
                color: PREVIEW_GUIDE_COLOR,
            });
        }

        for track in &op.preview_tracks {
            match &track.geom {
                TrackGeom::Segment { a, b } => {
                    ov.push(OverlayPrimitive::Line {
                        a: *a,
                        b: *b,
                        width_nm: track.width,
                        color: track_color,
                    });
                }
                TrackGeom::Arc { start, mid, end } => {
                    ov.push(OverlayPrimitive::Arc {
                        start: *start,
                        mid: *mid,
                        end: *end,
                        width_nm: track.width,
                        color: track_color,
                    });
                }
            }
        }

        for via in &op.preview_vias {
            ov.push(OverlayPrimitive::Circle {
                center: via.pos,
                radius: via.size / 2,
                filled: false,
                color: track_color,
            });
        }

        if delta != Point::ZERO {
            let mut text = format_offset_readout(delta, self.units.get());
            if let Some(readout) = &op.preview_readout {
                text.push('\n');
                text.push_str(&super::pair_readout::format_leg_readout(readout, self.units.get()));
            }
            ov.push(OverlayPrimitive::Text {
                at: op.current,
                text,
                color: if op.preview_error.is_some() {
                    PREVIEW_ERROR_COLOR
                } else {
                    PREVIEW_TEXT_COLOR
                },
                cursor_anchored: true,
            });
        }

        if let Some(err) = &op.preview_error {
            ov.push(OverlayPrimitive::Marker {
                at: op.current,
                label: Some(err.clone()),
                color: PREVIEW_ERROR_COLOR,
            });
        }

        ov
    }

    fn options(&self) -> Schema {
        Schema::new()
            .with(
                ParamSpec::optional(
                    "free_angle_modifier",
                    ParamType::Text,
                    Value::Text(self.free_angle_modifier.as_str().into()),
                )
                .choices(["ctrl", "shift", "ctrl+shift", "none"])
                .doc("Modifier key for free-angle drag: ctrl, shift, ctrl+shift, or none."),
            )
            .with(
                ParamSpec::optional("free_angle", ParamType::Bool, Value::Bool(self.free_angle))
                    .doc("Move the dragged corner freely without enforcing 45-degree geometry."),
            )
            .with(
                ParamSpec::optional("coupled", ParamType::Bool, Value::Bool(self.coupled))
                    .doc("Drag both legs of a differential pair together (Shift drags one leg)."),
            )
    }

    fn status_hint(&self) -> Option<String> {
        if let Some(op) = &self.op {
            if let Some(err) = &op.preview_error {
                return Some(err.clone());
            }
            let shift_free = matches!(self.free_angle_modifier, FreeAngleModifier::Shift | FreeAngleModifier::CtrlShift);
            let one_leg = if op.pair && self.coupled && !shift_free { " · shift one leg" } else { "" };
            Some(format!(
                "Drag to position · {} free-angle{one_leg} · Esc cancel",
                self.free_angle_modifier.as_str()
            ))
        } else {
            Some("Click and drag a track segment, corner, or via · Esc exit".into())
        }
    }

    fn cancel(&mut self) -> ToolStep {
        if self.op.is_some() {
            self.clear_operation();
            ToolStep::cont().with_hint("Cancelled")
        } else {
            ToolStep::cancel()
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.op.is_some()
    }

    fn poll(&mut self) -> bool {
        let Some(pending) = self.pending_job.take() else {
            return false;
        };
        let recv = pending.rx.lock().unwrap().try_recv();
        match recv {
            Ok(result) => {
                let _ = pending.handle.join();
                if result.gen_id != self.job_generation.load(Ordering::Acquire) {
                    return false;
                }
                let Some(op) = &mut self.op else {
                    return false;
                };
                op.preview_tracks = result.tracks;
                op.preview_vias = result.vias;
                op.preview_error = result.error;
                op.preview_readout = result.readout;
                true
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.pending_job = Some(pending);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
        }
    }

    fn has_pending_work(&self) -> bool {
        self.pending_job.is_some()
    }

    fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn persist(&self) -> Option<crate::tool_state::ToolState> {
        let op = self.op.as_ref()?;
        let target = match &op.target {
            DragTarget::Segment { uuid } => {
                crate::tool_state::DragTargetState::Segment { uuid: uuid.clone() }
            }
            DragTarget::Via { uuid } => {
                crate::tool_state::DragTargetState::Via { uuid: uuid.clone() }
            }
            DragTarget::Corner { pos, layer, net } => {
                crate::tool_state::DragTargetState::Corner {
                    pos: [pos.x, pos.y],
                    layer: layer.name().to_owned(),
                    net_id: net.0,
                }
            }
        };
        Some(crate::tool_state::ToolState::Drag(
            crate::tool_state::DragToolState {
                target,
                anchor: [op.start.x, op.start.y],
                offset: [op.current.x - op.start.x, op.current.y - op.start.y],
                free_angle: self.free_angle,
                free_angle_modifier: self.free_angle_modifier.as_str().to_owned(),
            },
        ))
    }

    fn resume(
        &mut self,
        state: crate::tool_state::ToolState,
        snapshot: &Snapshot,
    ) -> Result<(), String> {
        let crate::tool_state::ToolState::Drag(d) = state else {
            return Err("expected Drag tool state".into());
        };
        let target = match d.target {
            crate::tool_state::DragTargetState::Segment { uuid } => {
                if !snapshot.board.tracks.iter().any(|t| t.uuid == uuid) {
                    return Err(format!("drag segment '{uuid}' no longer exists"));
                }
                DragTarget::Segment { uuid }
            }
            crate::tool_state::DragTargetState::Via { uuid } => {
                if !snapshot.board.vias.iter().any(|v| v.uuid == uuid) {
                    return Err(format!("drag via '{uuid}' no longer exists"));
                }
                DragTarget::Via { uuid }
            }
            crate::tool_state::DragTargetState::Corner { pos, layer, net_id } => {
                let layer = LayerId::from_name(&layer)
                    .ok_or_else(|| format!("unknown drag corner layer '{layer}'"))?;
                DragTarget::Corner {
                    pos: Point::new(pos[0], pos[1]),
                    layer,
                    net: NetId(net_id),
                }
            }
        };
        self.free_angle = d.free_angle;
        if let Some(m) = FreeAngleModifier::parse(&d.free_angle_modifier) {
            self.free_angle_modifier = m;
        }
        let start = Point::new(d.anchor[0], d.anchor[1]);
        let current = Point::new(start.x + d.offset[0], start.y + d.offset[1]);
        let pair = ticad_route::dragged_leg(&snapshot.board, &[target.drag_item()]).is_some();
        self.op = Some(DragOp {
            target,
            start,
            current,
            free_angle_held: false,
            coupled_held: self.coupled,
            pair,
            preview_tracks: Vec::new(),
            preview_vias: Vec::new(),
            preview_error: None,
            preview_readout: None,
        });
        Ok(())
    }
}

fn extract_preview_geometry(ops: &[Op]) -> (Vec<Track>, Vec<Via>) {
    let mut tracks = Vec::new();
    let mut vias = Vec::new();
    for op in ops {
        match op {
            Op::AddTrack(t) | Op::Add(Item::Track(t)) | Op::Replace(Item::Track(t)) => {
                tracks.push(t.clone());
            }
            Op::AddVia(v) | Op::Add(Item::Via(v)) | Op::Replace(Item::Via(v)) => {
                vias.push(v.clone());
            }
            Op::Group(inner) => {
                let (it, iv) = extract_preview_geometry(inner);
                tracks.extend(it);
                vias.extend(iv);
            }
            _ => {}
        }
    }
    (tracks, vias)
}

fn dist_sq(a: Point, b: Point) -> i128 {
    let dx = (a.x - b.x) as i128;
    let dy = (a.y - b.y) as i128;
    dx * dx + dy * dy
}

fn is_pad_or_via(board: &Board, net: NetId, layer: LayerId, pos: Point) -> bool {
    board
        .vias
        .iter()
        .any(|v| v.net == net && v.pos.dist(pos) <= (v.size / 2) as f64)
        || board.footprints.iter().flat_map(|fp| fp.pads.iter()).any(|pd| {
            pd.net == net
                && pd.layers.contains(layer)
                && ticad_model::geom::pad_bbox(pd).contains(pos)
        })
}

fn format_nm_mm(nm: Nm) -> String {
    let s = format!("{:.6}", nm as f64 / 1_000_000.0);
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn format_point_mm(p: Point) -> String {
    format!("{},{}", format_nm_mm(p.x), format_nm_mm(p.y))
}

fn format_offset_readout(delta: Point, units: DisplayUnits) -> String {
    format!(
        "ΔX {}, ΔY {}",
        units.format_readout_signed(delta.x),
        units.format_readout_signed(delta.y)
    )
}
