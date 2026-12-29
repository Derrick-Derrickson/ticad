//! Sketch routing tool (`SketchRouteTool`, REQ_RTE_031, ARCH_UI_006): drag a freehand path, or
//! click it point by point and press Enter.
//!
//! The only command it issues is `route.sketch`, with the pointer trail simplified. The
//! connections are the ones named in the tool options, else those of the selected pads and
//! footprints, else the one connection from the pad the sketch starts on that the sketch leads to.

use crate::appearance::AppearanceHandle;
use crate::params::{ParamSpec, ParamType};
use crate::pick::{pick, Filter};
use crate::selection::SelectionHandle;
use crate::tool::{
    Input, Key, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool, ToolCommand,
    ToolStep,
};
use std::collections::HashSet;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::item::ItemKind;
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_route::sketch::{connection_from, simplify, DEFAULT_TOLERANCE};

/// Stable tool identifier for the sketch routing tool.
pub const SKETCH_ROUTE_TOOL_ID: &str = "sketch_route";

/// The trail takes a new point only this far from its last one.
const MIN_STEP_NM: Nm = 50_000;
/// A stroke that stays this close to where it began is a click.
const CLICK_NM: f64 = 200_000.0;
/// How far from a pad a stroke may start and still take it.
const PICK_RADIUS_NM: Nm = 100_000;
/// The channel, drawn under the path.
const CHANNEL_COLOR: OverlayColor = OverlayColor::rgba(80, 220, 160, 50);
const PATH_COLOR: OverlayColor = OverlayColor::rgba(80, 220, 160, 235);

/// Interactive sketch routing tool (`"sketch_route"`).
pub struct SketchRouteTool {
    selection: SelectionHandle,
    appearance: AppearanceHandle,
    /// The `connections` option; empty to take them from the selection or the first pad.
    connections: String,
    tolerance: Nm,
    /// The points of the path so far.
    path: Vec<Point>,
    /// The trail of the pointer while the button is down.
    stroke: Vec<Point>,
    /// The pad the path started on.
    start_pad: Option<String>,
    cursor: Option<Point>,
    refusal: Option<&'static str>,
}

impl SketchRouteTool {
    /// A sketch tool that routes what `selection` holds and picks the pads visible in `appearance`.
    pub fn new(selection: SelectionHandle, appearance: AppearanceHandle) -> Self {
        Self {
            selection,
            appearance,
            connections: String::new(),
            tolerance: DEFAULT_TOLERANCE,
            path: Vec::new(),
            stroke: Vec::new(),
            start_pad: None,
            cursor: None,
            refusal: None,
        }
    }

    /// The UUID of the pad with a net under `point`: the one whose centre is nearest.
    fn pad_at(&self, point: Point, snapshot: &Snapshot) -> Option<String> {
        let filter = Filter {
            tracks: false,
            vias: false,
            footprints: false,
            zones: false,
            rule_areas: false,
            text: false,
            graphics: false,
            dimensions: false,
            points: false,
            other: false,
            barcodes: false,
            ..Filter::all()
        };
        let app = self.appearance.get();
        [0, PICK_RADIUS_NM].into_iter().find_map(|radius| {
            pick(point, radius, &filter, &app, snapshot)
                .into_iter()
                .filter(|c| c.kind == ItemKind::Pad && !c.uuid.is_empty())
                .filter_map(|c| {
                    let pad = snapshot.board.footprints.iter().flat_map(|f| &f.pads).find(|p| p.uuid == c.uuid)?;
                    let (dx, dy) = ((pad.pos.x - point.x) as i128, (pad.pos.y - point.y) as i128);
                    (!pad.net.is_none()).then_some((dx * dx + dy * dy, c.uuid))
                })
                .min()
                .map(|(_, uuid)| uuid)
        })
    }

    /// What to route: the option, else the selected pads and footprints, else the connection from
    /// the first pad that the path leads to.
    fn chosen(&self, snapshot: &Snapshot) -> Option<String> {
        if !self.connections.is_empty() {
            return Some(self.connections.clone());
        }
        // One pass over the board, so a large selection costs no more than a small one.
        let selected: HashSet<String> = self.selection.items().into_iter().collect();
        let mut chosen: Vec<&str> = Vec::new();
        if !selected.is_empty() {
            for f in snapshot.board.footprints.iter() {
                if selected.contains(&f.uuid) {
                    chosen.push(&f.uuid);
                } else {
                    chosen.extend(f.pads.iter().filter(|p| selected.contains(&p.uuid)).map(|p| p.uuid.as_str()));
                }
            }
        }
        if !chosen.is_empty() {
            return Some(chosen.join(","));
        }
        let start = self.start_pad.as_deref()?;
        let end = *self.path.last()?;
        let under_end = self.pad_at(end, snapshot);
        // A pad with no ratsnest line routes nothing, and the command says so.
        Some(connection_from(&snapshot.board, start, end, under_end.as_deref()).unwrap_or_else(|| start.to_owned()))
    }

    fn press(&mut self, point: Point, snapshot: &Snapshot) {
        self.refusal = None;
        if self.path.is_empty() {
            self.start_pad = self.pad_at(point, snapshot);
        }
        self.cursor = Some(point);
        self.stroke = vec![point];
    }

    fn drag(&mut self, point: Point) {
        self.cursor = Some(point);
        if self.stroke.last().is_some_and(|last| last.dist(point) >= MIN_STEP_NM as f64) {
            self.stroke.push(point);
        }
    }

    /// The button is up: a drag ends the sketch, a click adds one point to it.
    fn release(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
        self.cursor = Some(point);
        let mut stroke = std::mem::take(&mut self.stroke);
        let Some(&first) = stroke.first() else {
            return ToolStep::cont();
        };
        // The path ends where the button came up.
        if stroke.last() != Some(&point) {
            stroke.push(point);
        }
        if stroke.iter().all(|p| p.dist(first) <= CLICK_NM) {
            self.add_point(first);
            return ToolStep::cont();
        }
        self.path.extend(simplify(&stroke, self.tolerance / 8));
        self.send(snapshot)
    }

    fn add_point(&mut self, point: Point) {
        if self.path.last() != Some(&point) {
            self.path.push(point);
        }
    }

    /// Emit `route.sketch` for the path, or say why not.
    fn send(&mut self, snapshot: &Snapshot) -> ToolStep {
        if self.path.len() < 2 {
            self.refusal = Some("Sketch at least two points");
            return ToolStep::cont();
        }
        let Some(connections) = self.chosen(snapshot) else {
            self.refusal = Some("Select pads or start on a pad");
            self.path.clear();
            return ToolStep::cont();
        };
        let path = std::mem::take(&mut self.path).iter().map(|p| format!("{},{}", fmt_mm(p.x), fmt_mm(p.y))).collect::<Vec<_>>().join(" ");
        self.start_pad = None;
        let params = Params::new()
            .text("path", &path)
            .text("connections", &connections)
            .with("tolerance", Value::Length(self.tolerance));
        ToolStep::emit(ToolCommand::new("route.sketch", params))
    }

    fn set_option(&mut self, name: &str, value: &Value) {
        self.refusal = None;
        match (name, value) {
            ("tolerance", Value::Length(nm)) if *nm > 0 => self.tolerance = *nm,
            ("tolerance", _) => self.refusal = Some("Tolerance must be positive"),
            ("connections", Value::Text(text)) => self.connections = text.trim().to_owned(),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.path.clear();
        self.stroke.clear();
        self.start_pad = None;
        self.refusal = None;
    }
}

impl Tool for SketchRouteTool {
    fn id(&self) -> &str {
        SKETCH_ROUTE_TOOL_ID
    }

    fn title(&self) -> &str {
        "Sketch Route"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::Value { name, value } => {
                self.set_option(name, value);
                ToolStep::cont()
            }
            Input::Key { key: Key::Escape, .. } => self.cancel(),
            Input::Key { key: Key::Enter, .. } => self.send(snapshot),
            Input::PointerDown { point, button: MouseButton::Left, .. } => {
                self.press(*point, snapshot);
                ToolStep::cont()
            }
            Input::PointerMove { point, .. } => {
                self.drag(*point);
                ToolStep::cont()
            }
            Input::PointerUp { point, button: MouseButton::Left, .. } => self.release(*point, snapshot),
            Input::Point(point) => {
                self.refusal = None;
                if self.path.is_empty() {
                    self.start_pad = self.pad_at(*point, snapshot);
                }
                self.add_point(*point);
                ToolStep::cont()
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        let mut points: Vec<Point> = self.path.iter().chain(&self.stroke).copied().collect();
        // Between clicks the next segment follows the pointer.
        if self.stroke.is_empty() && !self.path.is_empty() {
            points.extend(self.cursor);
        }
        if points.len() >= 2 {
            let width = self.tolerance.saturating_mul(2);
            ov.push(OverlayPrimitive::Polyline { points: points.clone(), closed: false, width_nm: width, color: CHANNEL_COLOR });
            ov.push(OverlayPrimitive::Polyline { points, closed: false, width_nm: 0, color: PATH_COLOR });
        }
        if let (Some(reason), Some(at)) = (self.refusal, self.cursor) {
            ov.push(OverlayPrimitive::Text { at, text: reason.to_owned(), color: OverlayColor::CANVAS_ERROR, cursor_anchored: true });
        }
        ov
    }

    fn options(&self) -> Schema {
        Schema::new()
            .with(ParamSpec::optional("tolerance", ParamType::Length, Value::Length(self.tolerance)).unit("mm"))
            .with(ParamSpec::optional("connections", ParamType::Text, Value::Text(self.connections.clone())))
    }

    fn status_hint(&self) -> Option<String> {
        let next = if self.path.is_empty() && self.stroke.is_empty() {
            "Drag or click a path · Enter finish · Esc exit"
        } else if !self.stroke.is_empty() {
            "Release to route · Esc cancel"
        } else {
            "Click the next point · Backspace undo · Enter finish · Esc cancel"
        };
        Some(match self.refusal {
            Some(reason) => format!("{reason} · {next}"),
            None => next.to_owned(),
        })
    }

    fn step_back(&mut self) -> bool {
        self.refusal = None;
        self.path.pop().is_some()
    }

    fn can_step_back(&self) -> bool {
        !self.path.is_empty()
    }

    fn last_point(&self) -> Option<Point> {
        self.path.last().copied()
    }

    fn cancel(&mut self) -> ToolStep {
        let busy = self.operation_in_progress();
        self.reset();
        if busy {
            ToolStep::cont().with_hint("Cancelled")
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.send(snapshot)
    }

    fn operation_in_progress(&self) -> bool {
        !self.path.is_empty() || !self.stroke.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::{Modifiers, ToolOutcome};
    use std::sync::Arc;
    use ticad_model::Board;

    fn snapshot() -> Snapshot {
        Snapshot::new(0, Arc::new(Board::default()))
    }

    fn tool() -> SketchRouteTool {
        let mut t = SketchRouteTool::new(SelectionHandle::default(), AppearanceHandle::default());
        t.on_input(&Input::Value { name: "connections".into(), value: Value::Text("GND".into()) }, &snapshot());
        t
    }

    fn pointer(t: &mut SketchRouteTool, input: fn(Point) -> Input, x: f64, y: f64) -> ToolStep {
        t.on_input(&input(Point::mm(x, y)), &snapshot())
    }

    fn down(point: Point) -> Input {
        Input::PointerDown { point, button: MouseButton::Left, modifiers: Modifiers::NONE }
    }

    fn moved(point: Point) -> Input {
        Input::PointerMove { point, modifiers: Modifiers::NONE }
    }

    fn up(point: Point) -> Input {
        Input::PointerUp { point, button: MouseButton::Left, modifiers: Modifiers::NONE }
    }

    #[test]
    fn a_drag_sends_the_simplified_trail() {
        let mut t = tool();
        pointer(&mut t, down, 0.0, 0.0);
        for (x, y) in [(1.0, 0.0), (2.0, 0.05), (3.0, 0.0), (3.0, 2.0)] {
            assert!(pointer(&mut t, moved, x, y).commands.is_empty());
        }
        assert!(!t.preview().is_empty());
        let step = pointer(&mut t, up, 3.0, 4.0);
        let [cmd] = step.commands.as_slice() else { panic!("one command") };
        assert_eq!(cmd.id, "route.sketch");
        assert_eq!(cmd.params.str("path"), Some("0,0 3,0 3,4"));
        assert_eq!(cmd.params.str("connections"), Some("GND"));
        assert!(!t.operation_in_progress() && t.preview().is_empty());
    }

    #[test]
    fn clicks_build_the_path_and_enter_sends_it() {
        let mut t = tool();
        for (x, y) in [(0.0, 0.0), (5.0, 0.0), (5.0, 5.0), (9.0, 9.0)] {
            pointer(&mut t, down, x, y);
            assert!(pointer(&mut t, up, x, y).commands.is_empty());
        }
        assert!(t.step_back());
        let enter = Input::Key { key: Key::Enter, modifiers: Modifiers::NONE };
        let step = t.on_input(&enter, &snapshot());
        assert_eq!(step.commands[0].params.str("path"), Some("0,0 5,0 5,5"));
    }

    #[test]
    fn a_sketch_with_nothing_to_route_is_refused_with_the_reason() {
        let mut t = SketchRouteTool::new(SelectionHandle::default(), AppearanceHandle::default());
        pointer(&mut t, down, 0.0, 0.0);
        assert!(pointer(&mut t, up, 5.0, 0.0).commands.is_empty());
        assert!(t.status_hint().is_some_and(|h| h.starts_with("Select pads or start on a pad · ")));
        assert!(!t.operation_in_progress());
    }

    #[test]
    fn escape_clears_the_sketch_then_leaves() {
        let mut t = tool();
        pointer(&mut t, down, 0.0, 0.0);
        pointer(&mut t, moved, 5.0, 0.0);
        assert_eq!(t.cancel().outcome, ToolOutcome::Continue);
        assert!(!t.operation_in_progress());
        assert!(pointer(&mut t, up, 6.0, 0.0).commands.is_empty());
        assert_eq!(t.cancel().outcome, ToolOutcome::Cancel);
    }
}
