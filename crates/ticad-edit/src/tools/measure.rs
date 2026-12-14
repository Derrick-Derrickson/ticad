//! Interactive Measure tool (`MeasureTool`, REQ_UI_139, REQ_UI_140, REQ_RUL_184, ARCH_UI_009).
//!
//! Supports two modes:
//! - `point` (default): pick two points (snapping to object hotspots) and report distance, `dx`,
//!   `dy`, and angle on the canvas and in the status bar.
//! - `object`: pick two objects and report their minimum edge-to-edge gap (and track-to-track gap
//!   when both objects are tracks).
//!
//! The measurement stays visible until `Escape` and never modifies the board.

use crate::appearance::AppearanceHandle;
use crate::inspect_report::{format_angle_readout, format_length_readout};
use crate::measure_objects::{measure_selected_distance, ObjectDistance};
use crate::params::{ParamSpec, ParamType};
use crate::pick::{pick, Candidate, Filter};
use crate::prefs::PrefsHandle;
use crate::snap::{SnapContext, SnapKind, SnapResult, Snapper};
use crate::snap_objects::ObjectHotspotSource;
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolStep,
};
use crate::units::UnitsHandle;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::item::ItemKind;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{Nm, Point};

/// Stable tool identifier for the interactive Measure tool.
pub const MEASURE_TOOL_ID: &str = "measure";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const LINE_WIDTH_NM: Nm = 50_000;
const MEASURE_COLOR: OverlayColor = OverlayColor::rgba(80, 220, 160, 235);
const HOTSPOT_COLOR: OverlayColor = OverlayColor::rgba(255, 210, 90, 235);

/// Measurement mode for [`MeasureTool`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeasureMode {
    /// Measure distance, dx, dy, and angle between two picked points.
    #[default]
    Point,
    /// Measure minimum edge-to-edge gap between two picked objects (or track-to-track gap).
    Object,
}

impl MeasureMode {
    /// Parse a mode name from tool options.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "point" | "points" | "p2p" => Some(Self::Point),
            "object" | "objects" | "gap" | "clearance" => Some(Self::Object),
            _ => None,
        }
    }

    /// Canonical option string for this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Object => "object",
        }
    }
}

/// Exact point-to-point measurement computed from integer board coordinates (`Nm`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointMeasurement {
    pub a: Point,
    pub b: Point,
    pub dx_nm: i64,
    pub dy_nm: i64,
    pub distance_nm: f64,
    pub distance_rounded_nm: Nm,
    pub angle_deg: f64,
}

impl PointMeasurement {
    /// Compute exact deltas, Euclidean distance, and angle from two integer `Point`s.
    pub fn from_points(a: Point, b: Point) -> Self {
        let dx_nm = b.x - a.x;
        let dy_nm = b.y - a.y;
        let distance_nm = (dx_nm as f64).hypot(dy_nm as f64);
        let distance_rounded_nm = distance_nm.round() as Nm;
        let angle_deg = if dx_nm == 0 && dy_nm == 0 {
            0.0
        } else {
            (-dy_nm as f64).atan2(dx_nm as f64).to_degrees()
        };
        Self {
            a,
            b,
            dx_nm,
            dy_nm,
            distance_nm,
            distance_rounded_nm,
            angle_deg,
        }
    }

    /// Format distance, dx, dy, and angle per UIG-124 and UIG-126.
    pub fn format_readout(&self, unit: LengthUnit) -> String {
        format!(
            "d: {}  dx: {}  dy: {}  {}",
            format_length_readout(self.distance_rounded_nm, unit),
            format_length_readout(self.dx_nm, unit),
            format_length_readout(self.dy_nm, unit),
            format_angle_readout(self.angle_deg),
        )
    }
}

/// Object-to-object minimum gap measurement, noting when both objects are tracks.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectMeasurement {
    pub distance: ObjectDistance,
    pub is_track_to_track: bool,
}

impl ObjectMeasurement {
    /// Format the minimum gap (or track-to-track gap) per UIG-124 and UIG-126.
    pub fn format_readout(&self, unit: LengthUnit) -> String {
        let label = if self.is_track_to_track {
            "Track gap"
        } else {
            "Min gap"
        };
        let edge = format_length_readout(self.distance.edge_to_edge_nm.round() as Nm, unit);
        let centre = format_length_readout(self.distance.centre_to_centre_nm.round() as Nm, unit);
        if self.distance.shares_layer {
            format!("{label}: {edge} (centre: {centre})")
        } else {
            format!("{label}: {edge} (centre: {centre}, 2D XY)")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PickedObject {
    uuid: String,
    kind: ItemKind,
    at: Point,
}

impl PickedObject {
    fn from_candidate(c: &Candidate, at: Point) -> Self {
        Self {
            uuid: c.uuid.clone(),
            kind: c.kind,
            at,
        }
    }
}

fn default_snapper(appearance: &AppearanceHandle) -> Arc<Snapper> {
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(
        ObjectHotspotSource::new().with_appearance(appearance.clone()),
    ));
    Arc::new(snapper)
}

/// Interactive headless Measure tool (`"measure"`).
pub struct MeasureTool {
    appearance: AppearanceHandle,
    units: UnitsHandle,
    snapper: Arc<Snapper>,
    mode: MeasureMode,
    pick_radius_nm: Nm,
    first_point: Option<Point>,
    second_point: Option<Point>,
    cursor: Option<Point>,
    last_snap: Option<SnapResult>,
    first_object: Option<PickedObject>,
    second_object: Option<PickedObject>,
    object_measurement: Option<ObjectMeasurement>,
}

impl Default for MeasureTool {
    fn default() -> Self {
        Self::new(AppearanceHandle::default())
    }
}

impl MeasureTool {
    /// Create a Measure tool with object hotspot snapping enabled.
    pub fn new(appearance: AppearanceHandle) -> Self {
        let snapper = default_snapper(&appearance);
        Self {
            appearance,
            units: UnitsHandle::default(),
            snapper,
            mode: MeasureMode::Point,
            pick_radius_nm: DEFAULT_PICK_RADIUS_NM,
            first_point: None,
            second_point: None,
            cursor: None,
            last_snap: None,
            first_object: None,
            second_object: None,
            object_measurement: None,
        }
    }

    /// Attach a [`UnitsHandle`] for unit-aware readouts (UIG-124, UIG-126).
    pub fn with_units(mut self, units: UnitsHandle) -> Self {
        self.units = units;
        self
    }

    /// Override the [`Snapper`] used for point snapping.
    pub fn with_snapper(mut self, snapper: Arc<Snapper>) -> Self {
        self.snapper = snapper;
        self
    }

    /// Configure snapping from user preferences [`PrefsHandle`].
    pub fn with_prefs(mut self, prefs: PrefsHandle) -> Self {
        let mut snapper = Snapper::with_prefs(prefs.clone());
        snapper.add_source(Box::new(
            ObjectHotspotSource::with_prefs(prefs).with_appearance(self.appearance.clone()),
        ));
        self.snapper = Arc::new(snapper);
        self
    }

    /// Set the initial [`MeasureMode`].
    pub fn with_mode(mut self, mode: MeasureMode) -> Self {
        self.mode = mode;
        self
    }

    /// Override the object pick radius in nanometres.
    pub fn with_pick_radius(mut self, radius_nm: Nm) -> Self {
        self.pick_radius_nm = radius_nm.max(1);
        self
    }

    /// Active measurement mode.
    pub fn mode(&self) -> MeasureMode {
        self.mode
    }

    /// Completed two-point measurement, if both points have been picked.
    pub fn point_measurement(&self) -> Option<PointMeasurement> {
        match (self.first_point, self.second_point) {
            (Some(a), Some(b)) => Some(PointMeasurement::from_points(a, b)),
            _ => None,
        }
    }

    /// Completed or live (first-point-to-cursor) point measurement.
    pub fn live_point_measurement(&self) -> Option<PointMeasurement> {
        if let Some(m) = self.point_measurement() {
            return Some(m);
        }
        match (self.first_point, self.cursor) {
            (Some(a), Some(b)) => Some(PointMeasurement::from_points(a, b)),
            _ => None,
        }
    }

    /// Completed object-to-object (or track-to-track) measurement, if two objects were picked.
    pub fn object_measurement(&self) -> Option<&ObjectMeasurement> {
        self.object_measurement.as_ref()
    }

    /// Most recent snap result from pointer movement or click.
    pub fn last_snap(&self) -> Option<&SnapResult> {
        self.last_snap.as_ref()
    }

    /// Whether a completed or in-progress measurement is currently held.
    pub fn has_measurement(&self) -> bool {
        self.first_point.is_some()
            || self.first_object.is_some()
            || self.object_measurement.is_some()
    }

    /// Clear any held points, picked objects, and measurement results.
    pub fn clear(&mut self) {
        self.first_point = None;
        self.second_point = None;
        self.cursor = None;
        self.last_snap = None;
        self.first_object = None;
        self.second_object = None;
        self.object_measurement = None;
    }

    fn snap_point(&self, raw: Point, modifiers: Modifiers, snapshot: &Snapshot) -> SnapResult {
        let mut ctx = SnapContext::cursor(modifiers).with_active_layer(self.appearance.active_layer());
        if let Some(first) = self.first_point {
            ctx = ctx.with_reference_point(first);
        }
        self.snapper.snap(raw, &ctx, snapshot)
    }

    fn confirm_point(&mut self, pt: Point) {
        if self.first_point.is_none() || self.second_point.is_some() {
            self.first_point = Some(pt);
            self.second_point = None;
        } else {
            self.second_point = Some(pt);
        }
        self.cursor = Some(pt);
    }

    fn pick_object(&mut self, pt: Point, snapshot: &Snapshot) -> Option<ToolCommand> {
        let candidates = pick(
            pt,
            self.pick_radius_nm,
            &Filter::all(),
            &self.appearance.get(),
            snapshot,
        );
        if candidates.is_empty() {
            return None;
        }

        if self.first_object.is_none() || self.second_object.is_some() {
            self.first_object = Some(PickedObject::from_candidate(&candidates[0], pt));
            self.second_object = None;
            self.object_measurement = None;
            return None;
        }

        let first = self.first_object.as_ref().unwrap();
        let second_cand = candidates
            .iter()
            .find(|c| c.uuid != first.uuid)
            .unwrap_or(&candidates[0]);
        let second = PickedObject::from_candidate(second_cand, pt);
        if let Ok(distance) =
            measure_selected_distance(&snapshot.board, &first.uuid, &second.uuid)
        {
            let is_track_to_track =
                first.kind == ItemKind::Track && second.kind == ItemKind::Track;
            let cmd = ToolCommand::new(
                "inspect.distance",
                Params::new()
                    .text("a", &first.uuid)
                    .text("b", &second.uuid),
            );
            self.second_object = Some(second);
            self.object_measurement = Some(ObjectMeasurement {
                distance,
                is_track_to_track,
            });
            return Some(cmd);
        }
        None
    }
}

impl Tool for MeasureTool {
    fn id(&self) -> &str {
        MEASURE_TOOL_ID
    }

    fn title(&self) -> &str {
        "Measure"
    }

    fn options(&self) -> Schema {
        Schema::new().with(
            ParamSpec::optional(
                "mode",
                ParamType::Text,
                Value::Text(self.mode.as_str().into()),
            )
            .choices(["point", "object"])
            .doc("Measure mode: point or object."),
        )
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::Value { name, value } if name == "mode" => {
                if let Value::Text(raw) = value
                    && let Some(new_mode) = MeasureMode::parse(raw)
                    && new_mode != self.mode
                {
                    self.clear();
                    self.mode = new_mode;
                }
                ToolStep::cont()
            }
            Input::Key {
                key: Key::Escape, ..
            } => self.cancel(),
            Input::Key {
                key: Key::Backspace,
                ..
            } => {
                self.step_back();
                ToolStep::cont()
            }
            Input::PointerMove { point, modifiers } => {
                match self.mode {
                    MeasureMode::Point => {
                        let snapped = self.snap_point(*point, *modifiers, snapshot);
                        self.cursor = Some(snapped.point);
                        self.last_snap = Some(snapped);
                    }
                    MeasureMode::Object => {
                        self.cursor = Some(*point);
                    }
                }
                ToolStep::cont()
            }
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                modifiers,
            } => {
                match self.mode {
                    MeasureMode::Point => {
                        let snapped = self.snap_point(*point, *modifiers, snapshot);
                        self.last_snap = Some(snapped.clone());
                        self.confirm_point(snapped.point);
                    }
                    MeasureMode::Object => {
                        if let Some(cmd) = self.pick_object(*point, snapshot) {
                            return ToolStep::emit(cmd);
                        }
                    }
                }
                ToolStep::cont()
            }
            Input::Point(point) => {
                if self.mode == MeasureMode::Point {
                    self.last_snap = None;
                    self.confirm_point(*point);
                }
                ToolStep::cont()
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        let unit = self.units.get().unit;

        match self.mode {
            MeasureMode::Point => {
                if let Some(m) = self.live_point_measurement() {
                    ov.push(OverlayPrimitive::Line {
                        a: m.a,
                        b: m.b,
                        width_nm: LINE_WIDTH_NM,
                        color: MEASURE_COLOR,
                    });
                    ov.push(OverlayPrimitive::Marker {
                        at: m.a,
                        label: None,
                        color: MEASURE_COLOR,
                    });
                    ov.push(OverlayPrimitive::Marker {
                        at: m.b,
                        label: None,
                        color: MEASURE_COLOR,
                    });
                    let mid = Point::new((m.a.x + m.b.x) / 2, (m.a.y + m.b.y) / 2);
                    ov.push(OverlayPrimitive::Text {
                        at: mid,
                        text: m.format_readout(unit),
                        color: MEASURE_COLOR,
                        cursor_anchored: false,
                    });
                } else if let Some(first) = self.first_point {
                    ov.push(OverlayPrimitive::Marker {
                        at: first,
                        label: None,
                        color: MEASURE_COLOR,
                    });
                }

                if let Some(snap) = &self.last_snap
                    && snap.kind == SnapKind::ObjectHotspot
                {
                    let label = snap.guides.first().and_then(|g| g.label.clone());
                    ov.push(OverlayPrimitive::Marker {
                        at: snap.point,
                        label,
                        color: HOTSPOT_COLOR,
                    });
                }
            }
            MeasureMode::Object => {
                if let Some(om) = &self.object_measurement {
                    ov.extend(om.distance.overlay());
                    let mid = Point::new(
                        (om.distance.closest_a.x + om.distance.closest_b.x) / 2,
                        (om.distance.closest_a.y + om.distance.closest_b.y) / 2,
                    );
                    ov.push(OverlayPrimitive::Text {
                        at: mid,
                        text: om.format_readout(unit),
                        color: MEASURE_COLOR,
                        cursor_anchored: false,
                    });
                } else if let Some(first) = &self.first_object {
                    ov.push(OverlayPrimitive::Marker {
                        at: first.at,
                        label: Some("1".into()),
                        color: MEASURE_COLOR,
                    });
                }
            }
        }

        ov
    }

    fn step_back(&mut self) -> bool {
        match self.mode {
            MeasureMode::Point => {
                if self.second_point.take().is_some() {
                    return true;
                }
                if self.first_point.take().is_some() {
                    return true;
                }
                false
            }
            MeasureMode::Object => {
                if self.second_object.take().is_some() {
                    self.object_measurement = None;
                    return true;
                }
                self.first_object.take().is_some()
            }
        }
    }

    fn can_step_back(&self) -> bool {
        self.has_measurement()
    }

    fn last_point(&self) -> Option<Point> {
        self.second_point.or(self.first_point)
    }

    fn status_hint(&self) -> Option<String> {
        let unit = self.units.get().unit;
        match self.mode {
            MeasureMode::Point => {
                if let Some(m) = self.point_measurement() {
                    Some(format!("{}  |  Esc clear", m.format_readout(unit)))
                } else if let Some(m) = self.live_point_measurement() {
                    Some(format!(
                        "{}  |  Click second point  |  Esc clear",
                        m.format_readout(unit)
                    ))
                } else {
                    Some("Measure: click first point  |  Esc cancel".into())
                }
            }
            MeasureMode::Object => {
                if let Some(om) = &self.object_measurement {
                    Some(format!("{}  |  Esc clear", om.format_readout(unit)))
                } else if self.first_object.is_some() {
                    Some("Measure: click second object  |  Esc clear".into())
                } else {
                    Some("Measure: click first object  |  Esc cancel".into())
                }
            }
        }
    }

    fn cancel(&mut self) -> ToolStep {
        if self.operation_in_progress() {
            self.clear();
            ToolStep::cont()
        } else {
            ToolStep::cancel()
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.has_measurement()
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_measurement_exact_integer_math_and_formatting() {
        let m = PointMeasurement::from_points(Point::new(0, 0), Point::new(3_000_000, -4_000_000));
        assert_eq!(m.dx_nm, 3_000_000);
        assert_eq!(m.dy_nm, -4_000_000);
        assert_eq!(m.distance_rounded_nm, 5_000_000);
        assert!((m.angle_deg - 53.13010235415598).abs() < 1e-9);

        let mm = m.format_readout(LengthUnit::Mm);
        assert!(mm.contains("5.0000 mm") && mm.contains("-4.0000 mm") && mm.contains(" 53.1°"));

        let mil = m.format_readout(LengthUnit::Mil);
        assert!(mil.contains("196.85 mil"));

        let inch = m.format_readout(LengthUnit::In);
        assert!(inch.contains("0.19685 in"));

        let um = m.format_readout(LengthUnit::Um);
        assert!(um.contains("5000.0 µm"));
    }

    #[test]
    fn step_back_and_mode_switch_clear_state() {
        let snap = Snapshot::new(0, Arc::new(ticad_model::Board::new()));
        let mut tool = MeasureTool::default();
        assert!(!tool.step_back());

        tool.on_input(&Input::Point(Point::mm(1.0, 2.0)), &snap);
        tool.on_input(&Input::Point(Point::mm(4.0, 6.0)), &snap);
        assert!(tool.point_measurement().is_some());
        assert!(tool.step_back());
        assert!(tool.point_measurement().is_none());
        assert_eq!(tool.last_point(), Some(Point::mm(1.0, 2.0)));

        tool.on_input(
            &Input::Value {
                name: "mode".into(),
                value: Value::Text("object".into()),
            },
            &snap,
        );
        assert_eq!(tool.mode(), MeasureMode::Object);
        assert!(!tool.has_measurement());
    }
}
