//! The canvas tool of `place.footprint` (T3.140, REQ_BRD_085, ARCH_PLACE_001, ARCH_UI_006): the
//! chosen library footprint follows the cursor, rotates and flips, and is placed on the click.
//!
//! The footprint is loaded off the UI thread. It is carried by a [`MoveTool`] on a copy of the
//! board that has it added, so that snapping, the courtyard overlaps and the preview are those of
//! moving a component. The click runs `place.footprint`, the only change made to the board.

use crate::appearance::AppearanceHandle;
use crate::commands::place_footprint::{instantiate, load_footprint, COMMAND_ID, FLIP_AXIS};
use crate::selection::Selection;
use crate::snap::{SnapContext, Snapper};
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool,
    ToolCommand, ToolStep,
};
use crate::tools::move_tool::MoveTool;
use crate::units::UnitsHandle;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use ticad_core::jobs::{JobClass, Jobs};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_engine::flip::parse_flip_axis;
use ticad_lib::LibId;
use ticad_model::geom::pad_bbox;
use ticad_model::units::{to_mm, Point};
use ticad_model::{Footprint, LayerId};

/// Stable tool identifier of the footprint placement tool.
pub const PLACE_FOOTPRINT_TOOL_ID: &str = "place_footprint";

/// Most pads of the carried footprint that are outlined, to stay within the overlay budget.
const MAX_PADS: usize = 1024;
const PAD_COLOR: OverlayColor = OverlayColor::rgba(255, 200, 80, 220);
const CURSOR_COLOR: OverlayColor = OverlayColor::rgba(255, 240, 120, 240);
/// The reference of the footprint while it is carried; the command chooses the real one.
const PREVIEW_REFERENCE: &str = "REF**";

static NEXT_JOB_KEY: AtomicU64 = AtomicU64::new(0);

type Loaded = Result<Footprint, String>;

enum State {
    Idle,
    Loading(Mutex<mpsc::Receiver<Loaded>>),
    Ready(Box<Carried>),
    Failed(String),
}

struct Carried {
    /// The footprint as its library has it.
    library: Footprint,
    mover: Option<MoveTool>,
}

/// Carries one library footprint on the cursor (`"place_footprint"`).
pub struct PlaceFootprintTool {
    footprint: String,
    reference: Option<String>,
    angle: f64,
    side: Option<LayerId>,
    rotation_step: f64,
    board_path: Option<PathBuf>,
    appearance: AppearanceHandle,
    units: UnitsHandle,
    snapper: Option<Arc<Snapper>>,
    cursor: Point,
    /// The footprint is being dragged from a panel: releasing the button places it.
    dragging: bool,
    state: State,
    snapshot: Option<Snapshot>,
    jobs: Option<Arc<Jobs>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    job_key: String,
}

impl PlaceFootprintTool {
    /// A tool that carries the library footprint `footprint` (`LIB:NAME`).
    pub fn new(footprint: &str, appearance: AppearanceHandle, units: UnitsHandle) -> Self {
        Self {
            footprint: footprint.trim().to_owned(),
            reference: None,
            angle: 0.0,
            side: None,
            rotation_step: 90.0,
            board_path: None,
            appearance,
            units,
            snapper: None,
            cursor: Point::ZERO,
            dragging: false,
            state: State::Idle,
            snapshot: None,
            jobs: None,
            wake: None,
            job_key: format!("place.footprint.{}", NEXT_JOB_KEY.fetch_add(1, Ordering::Relaxed)),
        }
    }

    /// The open board's file, beside which the project library table is.
    pub fn with_board_path(mut self, path: Option<PathBuf>) -> Self {
        self.board_path = path;
        self
    }

    pub fn with_reference(mut self, reference: Option<String>) -> Self {
        self.reference = reference;
        self
    }

    /// The starting rotation in degrees.
    pub fn with_angle(mut self, angle: f64) -> Self {
        self.angle = angle;
        self
    }

    pub fn with_side(mut self, side: Option<LayerId>) -> Self {
        self.side = side;
        self
    }

    /// The angle in degrees one rotate step turns by.
    pub fn with_rotation_step(mut self, degrees: f64) -> Self {
        self.rotation_step = degrees;
        self
    }

    pub fn with_snapper(mut self, snapper: Arc<Snapper>) -> Self {
        self.snapper = Some(snapper);
        self
    }

    /// Where the footprint appears before the pointer first moves.
    pub fn with_cursor(mut self, cursor: Point) -> Self {
        self.cursor = cursor;
        self
    }

    /// The footprint as it is shown on the cursor; `None` until it is loaded.
    pub fn preview_footprint(&self) -> Option<Footprint> {
        let State::Ready(carried) = &self.state else { return None };
        let data = carried.mover.as_ref()?.preview_data()?;
        data.moved_footprints.into_iter().next().map(|p| p.footprint)
    }

    fn start_loading(&mut self) {
        let (tx, rx) = mpsc::channel();
        let footprint = self.footprint.clone();
        let board = self.board_path.clone();
        let wake = self.wake.clone();
        let load = move || {
            let loaded = LibId::parse(&footprint)
                .map_err(|e| e.to_string())
                .and_then(|id| load_footprint(board.as_deref(), &id));
            // A closed tool no longer listens.
            let _ = tx.send(loaded);
            if let Some(wake) = wake {
                wake();
            }
        };
        match &self.jobs {
            // The result comes back on the channel, so the job handle is not kept.
            Some(jobs) => drop(jobs.spawn_titled(
                JobClass::Interactive,
                self.job_key.clone(),
                "place.load",
                move |_| load(),
            )),
            None => drop(std::thread::spawn(load)),
        }
        self.state = State::Loading(Mutex::new(rx));
    }

    /// Put the loaded footprint on the cursor, as it is now rotated and flipped, on a copy of the
    /// board that has it added.
    fn attach(&mut self) {
        let (State::Ready(carried), Some(snapshot)) = (&mut self.state, &self.snapshot) else {
            return;
        };
        let fp = instantiate(&snapshot.board, &carried.library, PREVIEW_REFERENCE, self.cursor, self.angle, self.side);
        let uuid = fp.uuid.clone();
        let mut board = (*snapshot.board).clone();
        board.footprints.push(fp);
        let shadow = Snapshot::new(snapshot.rev, Arc::new(board));
        // Its own selection: carrying a footprint leaves the user's alone.
        let mut mover = MoveTool::new(
            Arc::new(Mutex::new(Selection::new())),
            self.appearance.clone(),
            self.units.clone(),
        );
        if let Some(snapper) = &self.snapper {
            mover = mover.with_snapper(snapper.clone());
        }
        if let Some(jobs) = &self.jobs {
            mover.set_jobs(jobs.clone());
        }
        if let Some(wake) = &self.wake {
            mover.set_wake(wake.clone());
        }
        carried.mover = mover.attach_footprint(&uuid, Some(self.cursor), &shadow).ok().map(|_| mover);
    }

    /// Keep the newest board; the carried copy is rebuilt on it when it has changed.
    fn see(&mut self, snapshot: &Snapshot) {
        let changed = self.snapshot.as_ref().is_some_and(|s| !Arc::ptr_eq(&s.board, &snapshot.board));
        if changed || self.snapshot.is_none() {
            self.snapshot = Some(snapshot.clone());
            self.attach();
        }
    }

    fn follow(&mut self, point: Point, modifiers: Modifiers, snapshot: &Snapshot) {
        self.see(snapshot);
        if let State::Ready(carried) = &mut self.state
            && let Some(mover) = &mut carried.mover
        {
            let _ = mover.on_input(&Input::PointerMove { point, modifiers }, snapshot);
            if let Some(data) = mover.preview_data() {
                self.cursor = data.current_anchor;
            }
            return;
        }
        self.cursor = match &self.snapper {
            Some(snapper) => snapper.snap(point, &SnapContext::cursor(modifiers), snapshot).point,
            None => point,
        };
    }

    /// The command that places the footprint where it is shown.
    fn place(&self) -> ToolStep {
        if matches!(self.state, State::Failed(_)) {
            return ToolStep::cont();
        }
        let at = format!("{:.6}mm,{:.6}mm", to_mm(self.cursor.x), to_mm(self.cursor.y));
        let mut params = Params::new()
            .text("footprint", &self.footprint)
            .text("at", &at)
            .with("rot", Value::Angle(self.angle));
        if let Some(reference) = &self.reference {
            params = params.text("ref", reference);
        }
        if let Some(side) = self.side {
            params = params.text("side", if side == LayerId::B_CU { "back" } else { "front" });
        }
        ToolStep::finish(vec![ToolCommand::new(COMMAND_ID, params)])
    }

    /// Turn the carried footprint by one rotation step.
    fn rotate(&mut self, clockwise: bool) {
        let step = if clockwise { -self.rotation_step } else { self.rotation_step };
        self.angle = (self.angle + step).rem_euclid(360.0);
        self.attach();
    }

    /// Put the carried footprint on the other side, mirrored as `edit.flip` mirrors it.
    fn flip(&mut self) {
        let library = match &self.state {
            State::Ready(carried) => carried.library.layer,
            _ => LayerId::F_CU,
        };
        let other = if self.side.unwrap_or(library) == LayerId::B_CU { LayerId::F_CU } else { LayerId::B_CU };
        self.side = Some(other);
        if let Ok(axis) = parse_flip_axis(FLIP_AXIS) {
            self.angle = axis.angle(self.angle).rem_euclid(360.0);
        }
        self.attach();
    }
}

impl Tool for PlaceFootprintTool {
    fn id(&self) -> &str {
        PLACE_FOOTPRINT_TOOL_ID
    }

    fn title(&self) -> &str {
        "Place Footprint"
    }

    fn activate(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.see(snapshot);
        if matches!(self.state, State::Idle) {
            self.start_loading();
        }
        ToolStep::cont()
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        self.see(snapshot);
        match input {
            Input::PointerMove { point, modifiers } => {
                self.follow(*point, *modifiers, snapshot);
                ToolStep::cont()
            }
            Input::PointerDown { point, button: MouseButton::Left, modifiers } => {
                self.follow(*point, *modifiers, snapshot);
                self.place()
            }
            Input::PointerUp { point, button: MouseButton::Left, modifiers } if self.dragging => {
                self.follow(*point, *modifiers, snapshot);
                self.place()
            }
            Input::Point(point) => {
                self.follow(*point, Modifiers::NONE, snapshot);
                self.place()
            }
            Input::Key { key: Key::Enter, .. } => self.place(),
            Input::Key { key: Key::Char('r'), modifiers } => {
                self.rotate(modifiers.shift);
                ToolStep::cont()
            }
            Input::Key { key: Key::Char('f'), .. } => {
                self.flip();
                ToolStep::cont()
            }
            Input::Value { name, value } => {
                match (name.as_str(), value) {
                    ("rotate", Value::Text(direction)) => self.rotate(direction == "cw"),
                    ("flip", _) => self.flip(),
                    ("drag", Value::Bool(dragging)) => self.dragging = *dragging,
                    _ => {}
                }
                ToolStep::cont()
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut overlay = Overlay::new();
        if matches!(self.state, State::Failed(_)) {
            return overlay;
        }
        if let State::Ready(carried) = &self.state
            && let Some(mover) = &carried.mover
        {
            overlay = mover.preview();
            // The offset the move tool reads out means nothing for a new component.
            overlay.primitives.retain(|p| !matches!(p, OverlayPrimitive::Text { .. }));
        }
        match self.preview_footprint() {
            Some(fp) => {
                for pad in fp.pads.iter().take(MAX_PADS) {
                    let bbox = pad_bbox(pad);
                    overlay.push(OverlayPrimitive::Rect { a: bbox.min, b: bbox.max, filled: false, color: PAD_COLOR });
                }
            }
            None => overlay.push(OverlayPrimitive::Marker { at: self.cursor, label: None, color: CURSOR_COLOR }),
        }
        overlay
    }

    fn status_hint(&self) -> Option<String> {
        Some(match &self.state {
            State::Idle | State::Loading(_) => "Loading footprint · Esc cancel".to_owned(),
            State::Failed(why) => format!("Cannot load footprint: {why} · Esc cancel"),
            State::Ready(carried) => {
                let mut hint = "Click to place the footprint · R rotate · F flip".to_owned();
                if let Some(mover) = carried.mover.as_ref().and_then(Tool::status_hint) {
                    for part in mover.split(" · ").filter(|p| p.starts_with("Collides with ")) {
                        hint.push_str(" · ");
                        hint.push_str(part);
                    }
                }
                hint.push_str(" · Esc cancel");
                hint
            }
        })
    }

    fn cancel(&mut self) -> ToolStep {
        if let Some(jobs) = &self.jobs {
            jobs.cancel(&self.job_key);
        }
        if let State::Ready(carried) = &mut self.state
            && let Some(mover) = &mut carried.mover
        {
            let _ = mover.cancel();
        }
        self.state = State::Idle;
        ToolStep::cancel()
    }

    fn operation_in_progress(&self) -> bool {
        matches!(self.state, State::Loading(_) | State::Ready(_))
    }

    fn poll(&mut self) -> bool {
        let loaded = match &mut self.state {
            State::Loading(rx) => match rx.get_mut().map(|rx| rx.try_recv()) {
                Ok(Ok(loaded)) => loaded,
                Ok(Err(mpsc::TryRecvError::Empty)) => return false,
                _ => Err("the loading job stopped".to_owned()),
            },
            State::Ready(carried) => return carried.mover.as_mut().is_some_and(Tool::poll),
            State::Idle | State::Failed(_) => return false,
        };
        match loaded {
            Ok(library) => {
                self.state = State::Ready(Box::new(Carried { library, mover: None }));
                self.attach();
            }
            Err(why) => self.state = State::Failed(why),
        }
        true
    }

    fn has_pending_work(&self) -> bool {
        match &self.state {
            State::Loading(_) => true,
            State::Ready(carried) => carried.mover.as_ref().is_some_and(Tool::has_pending_work),
            State::Idle | State::Failed(_) => false,
        }
    }

    fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn set_jobs(&mut self, jobs: Arc<Jobs>) {
        self.jobs = Some(jobs);
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}
