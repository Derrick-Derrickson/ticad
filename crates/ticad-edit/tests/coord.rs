use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::coord::{parse_coord, TypedCoord};
use ticad_edit::tool::{Input, Key, Modifiers, Tool, ToolCommand, ToolOutcome, ToolStep};
use ticad_edit::{
    CoordDisplay, DisplayUnits, EditorState, ReadoutOrigin, SnapContext, UnitsHandle,
    YAxisDirection,
};
use ticad_engine::command::{Params, Value};
use ticad_model::layerdefs::Origins;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_model::Board;

struct SelectStub;

impl Tool for SelectStub {
    fn id(&self) -> &str {
        "select"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }
}

struct MultiPointRecorder {
    points: Vec<Point>,
    committed: Arc<Mutex<Vec<Vec<Point>>>>,
}

impl MultiPointRecorder {
    fn new(committed: Arc<Mutex<Vec<Vec<Point>>>>) -> Self {
        Self {
            points: Vec::new(),
            committed,
        }
    }
}

impl Tool for MultiPointRecorder {
    fn id(&self) -> &str {
        "draw.polyline"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::Point(p) => {
                self.points.push(*p);
                ToolStep::cont()
            }
            Input::Key { key: Key::Enter, .. } => self.finish(snapshot),
            _ => ToolStep::cont(),
        }
    }

    fn step_back(&mut self) -> bool {
        self.points.pop().is_some()
    }

    fn can_step_back(&self) -> bool {
        !self.points.is_empty()
    }

    fn operation_in_progress(&self) -> bool {
        !self.points.is_empty()
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        let pts = std::mem::take(&mut self.points);
        let count = pts.len() as i64;
        self.committed.lock().unwrap().push(pts);
        ToolStep::finish(vec![ToolCommand::new(
            "draw.commit",
            Params::new().with("count", Value::Int(count)),
        )])
    }
}

fn empty_snapshot() -> Snapshot {
    Snapshot::new(0, Arc::new(Board::new()))
}

// req: REQ_UI_066
#[test]
fn req_ui_066_typed_absolute_relative_polar_points() {
    let snap = empty_snapshot();
    let committed = Arc::new(Mutex::new(Vec::new()));
    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    // Verify that the default 1 mm grid snapper would alter this sub-millimetre point,
    // proving typed coordinates bypass snapping.
    assert_ne!(
        state
            .snap(Point::new(1_234_567, 2_345_678), &SnapContext::default(), &snap)
            .point,
        Point::new(1_234_567, 2_345_678)
    );

    let units = UnitsHandle::default();
    units.set(DisplayUnits::new(LengthUnit::Mm, 6));
    state.attach_units(units.clone());

    let display_down = CoordDisplay::default();

    state.activate_tool(Box::new(MultiPointRecorder::new(committed.clone())), &snap);

    // 1. Absolute coordinates with sub-grid nanometre precision and unit suffixes.
    let (p1, _) = state
        .submit_typed_coord("1.234567mm, 2.345678mm", &display_down, &snap)
        .expect("absolute mm");
    assert_eq!(p1, Point::new(1_234_567, 2_345_678));

    // 2. Relative Cartesian (+DX,+DY) with mixed unit suffixes (100 mil = 2.54 mm, -500 um = -0.5 mm).
    let (p2, _) = state
        .submit_typed_coord("+100mil, -500um", &display_down, &snap)
        .expect("relative mixed units");
    assert_eq!(p2, Point::new(1_234_567 + 2_540_000, 2_345_678 - 500_000));

    // 3. Polar (R<ANGLE) relative to previous point, exact cardinal angle.
    let (p3, _) = state
        .submit_typed_coord("1in<90deg", &display_down, &snap)
        .expect("polar 90deg");
    assert_eq!(p3, Point::new(p2.x, p2.y + 25_400_000));

    // 4. Polar with negative angle and bare display unit (mm).
    let (p4, _) = state
        .submit_typed_coord("3<-180", &display_down, &snap)
        .expect("polar -180");
    assert_eq!(p4, Point::new(p3.x - 3_000_000, p3.y));

    // Finish the multi-point tool with Enter.
    let end = state.on_input(
        &Input::Key {
            key: Key::Enter,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(end.outcome, ToolOutcome::Finish);
    assert_eq!(
        committed.lock().unwrap().as_slice(),
        &[vec![p1, p2, p3, p4]]
    );

    // 5. Verify displayed coordinate convention: Aux origin (10mm, 20mm) and Y-axis Up.
    let display_up = CoordDisplay {
        origins: Origins {
            aux: Point::mm(10.0, 20.0),
            grid: Point::mm(5.0, 5.0),
            ..Origins::default()
        },
        relative_origin: Point::default(),
        readout_origin: ReadoutOrigin::Aux,
        y_axis: YAxisDirection::Up,
    };
    let committed_up = Arc::new(Mutex::new(Vec::new()));
    state.activate_tool(Box::new(MultiPointRecorder::new(committed_up.clone())), &snap);

    // Absolute (5mm, 3mm) from Aux (10, 20) with Y-up => model (15mm, 17mm).
    let (q1, _) = state
        .submit_typed_coord("5,3", &display_up, &snap)
        .expect("abs in aux+y_up");
    assert_eq!(q1, Point::mm(15.0, 17.0));

    // Relative (+2mm, +4mm) with Y-up => model (+2mm, -4mm) => (17mm, 13mm).
    let (q2, _) = state
        .submit_typed_coord("+2,+4", &display_up, &snap)
        .expect("rel in y_up");
    assert_eq!(q2, Point::mm(17.0, 13.0));

    // Polar (10mm<90deg) with Y-up => displayed (0, +10mm) => model (0, -10mm) => (17mm, 3mm).
    let (q3, _) = state
        .submit_typed_coord("10mm<90", &display_up, &snap)
        .expect("polar in y_up");
    assert_eq!(q3, Point::mm(17.0, 3.0));

    state.on_input(
        &Input::Key {
            key: Key::Enter,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(
        committed_up.lock().unwrap().as_slice(),
        &[vec![q1, q2, q3]]
    );
}

#[test]
fn typed_coord_expressions_and_units() {
    assert_eq!(
        parse_coord("10mm+50mil, 2*5mm", LengthUnit::Mm).unwrap(),
        TypedCoord::Absolute {
            x: 10_000_000 + 1_270_000,
            y: 10_000_000,
        }
    );
    assert_eq!(
        parse_coord("+100/2, -250um", LengthUnit::Mil).unwrap(),
        TypedCoord::Relative {
            dx: 50 * 25_400,
            dy: -250_000,
        }
    );
    assert_eq!(
        parse_coord("10mm/2<45deg+45deg", LengthUnit::Mm).unwrap(),
        TypedCoord::Polar {
            r: 5_000_000,
            angle_udeg: 90_000_000,
            dx: 0,
            dy: 5_000_000,
        }
    );
    // Negative quadrant absolute coordinate must remain Absolute, not Relative.
    assert_eq!(
        parse_coord("-10,-20", LengthUnit::Mm).unwrap(),
        TypedCoord::Absolute {
            x: -10_000_000,
            y: -20_000_000,
        }
    );
}

#[test]
fn typed_coord_requires_previous_point_for_relative_and_polar() {
    let snap = empty_snapshot();
    let committed = Arc::new(Mutex::new(Vec::new()));
    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    let display = CoordDisplay::default();

    state.activate_tool(Box::new(MultiPointRecorder::new(committed)), &snap);

    assert!(state.submit_typed_coord("+5,5", &display, &snap).is_err());
    assert!(state.submit_typed_coord("10<45", &display, &snap).is_err());

    // After a first point, step_back removes it and relative fails again.
    state.submit_typed_coord("10,10", &display, &snap).unwrap();
    state.submit_typed_coord("20,20", &display, &snap).unwrap();
    state.step_back();
    assert_eq!(state.last_point(), Some(Point::mm(10.0, 10.0)));
    state.step_back();
    assert_eq!(state.last_point(), None);
    assert!(state.submit_typed_coord("10<0", &display, &snap).is_err());
}

#[test]
fn typed_coord_rejects_invalid_inputs() {
    for bad in [
        "",
        "   ",
        "10",
        "10,20,30",
        "10<45<90",
        "10,20<45",
        "*2,10",
        "10,/2",
        "10<*2",
        "10mm<",
        "<45",
        "10xx,20",
        "10,20yy",
        "10<45rad",
    ] {
        assert!(parse_coord(bad, LengthUnit::Mm).is_err(), "{bad:?} should fail");
    }
}

struct SnappingStub {
    confirmed: Option<Point>,
}

impl Tool for SnappingStub {
    fn id(&self) -> &str {
        "snapping.stub"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown {
                button: ticad_edit::tool::MouseButton::Left,
                ..
            } => {
                // Simulate snapping raw pointer input to the 1 mm grid.
                self.confirmed = Some(Point::mm(10.0, 20.0));
                ToolStep::cont()
            }
            Input::Point(p) => {
                self.confirmed = Some(*p);
                ToolStep::cont()
            }
            _ => ToolStep::cont(),
        }
    }

    fn last_point(&self) -> Option<Point> {
        self.confirmed
    }
}

#[test]
fn typed_coord_uses_tool_last_point_over_raw_pointer_down() {
    let snap = empty_snapshot();
    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    let display = CoordDisplay::default();

    state.activate_tool(Box::new(SnappingStub { confirmed: None }), &snap);
    // Send an off-grid PointerDown; the tool snaps it to (10mm, 20mm).
    state.on_input(
        &Input::PointerDown {
            point: Point::new(10_123_456, 20_654_321),
            button: ticad_edit::tool::MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(state.last_point(), Some(Point::mm(10.0, 20.0)));

    let (next, _) = state
        .submit_typed_coord("+5,0", &display, &snap)
        .expect("relative from snapped point");
    assert_eq!(next, Point::mm(15.0, 20.0));
}
