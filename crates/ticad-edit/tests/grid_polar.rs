//! T2.053: Polar grids (REQ_BRD_071, REQ_UI_048).
//! Tests use a temporary board file removed on drop; nothing touches the corpus.

use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::grid::{Grid, GridKind, GridList};
use ticad_edit::grid_polar::{PolarGrid, snap_any_grid};
use ticad_edit::grid_types::{SnapContext, snap_point};
use ticad_engine::Engine;
use ticad_engine::command::{Params, Value};
use ticad_model::numeric::UDEG_PER_DEG;
use ticad_model::units::{Point, Rect};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 0 ""))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_grid_polar_test_{}_{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_BRD_071
#[test]
fn req_brd_071_polar_grid_origin_and_steps() {
    let origin = Point::mm(10.0, 20.0);
    let polar = PolarGrid::from_degrees(origin, 1_000_000, 15.0).unwrap();
    assert_eq!(polar.origin, origin);
    assert_eq!(polar.radial_step, 1_000_000);
    assert_eq!(polar.angular_step_udeg, 15 * UDEG_PER_DEG);

    // Invalid steps are rejected.
    assert!(PolarGrid::new(origin, 0, 15 * UDEG_PER_DEG).is_err());
    assert!(PolarGrid::new(origin, -100, 15 * UDEG_PER_DEG).is_err());
    assert!(PolarGrid::new(origin, 1_000_000, 0).is_err());
    assert!(PolarGrid::new(origin, 1_000_000, -1).is_err());
    assert!(PolarGrid::new(origin, 1_000_000, 361 * UDEG_PER_DEG).is_err());
    assert!(PolarGrid::from_degrees(origin, 1_000_000, f64::NAN).is_err());

    // Usable as a board grid: convert to Grid(GridKind::Polar), store in GridList, and snap.
    let grid: Grid = polar.to_grid("polar-15deg");
    assert_eq!(grid.kind, GridKind::Polar);
    assert_eq!(grid.origin, origin);
    assert_eq!(grid.spacing_x, 1_000_000);
    assert_eq!(grid.spacing_y, 15 * UDEG_PER_DEG);

    let recovered = PolarGrid::from_grid(&grid).unwrap();
    assert_eq!(recovered, polar);

    let mut list = GridList::default();
    list.add(grid.clone()).unwrap();
    list.set_active("polar-15deg").unwrap();
    let active = list.active_grid().unwrap();
    assert_eq!(
        snap_any_grid(active, Point::mm(12.1, 20.1)),
        Point::mm(12.0, 20.0)
    );

    // Board grid persists across save/open via grid.add / grid.set.
    let dir = TempDir::new("071");
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(registry()));
    engine.open(&path).unwrap();
    let r = engine.invoke(
        "grid.add",
        Params::new()
            .text("name", "polar-15deg")
            .with("x", Value::Length(polar.radial_step))
            .with("y", Value::Length(polar.angular_step_udeg))
            .with("origin_x", Value::Length(origin.x))
            .with("origin_y", Value::Length(origin.y))
            .text("kind", "polar"),
    );
    assert!(!r.is_error, "grid.add failed: {}", r.text);
    let r = engine.invoke("grid.set", Params::new().text("name", "polar-15deg"));
    assert!(!r.is_error, "grid.set failed: {}", r.text);
    assert_eq!(
        snap_point(
            &engine.board().unwrap().grids,
            Point::mm(12.1, 20.1),
            SnapContext::none()
        ),
        Point::mm(12.0, 20.0)
    );

    let saved_path = dir.0.join("saved.kicad_pcb");
    engine.save(Some(&saved_path)).unwrap();
    let mut reopened = Engine::new();
    reopened.set_dispatch(Arc::new(registry()));
    reopened.open(&saved_path).unwrap();
    let reopened_active = reopened.board().unwrap().grids.active_grid().unwrap();
    assert_eq!(reopened_active.kind, GridKind::Polar);
    assert_eq!(PolarGrid::from_grid(reopened_active).unwrap(), polar);

    // Usable as a regional grid: snaps inside the region, returns None outside.
    let region = Rect::from_points(Point::mm(5.0, 15.0), Point::mm(25.0, 35.0));
    assert_eq!(
        polar.nearest_in_region(region, Point::mm(10.0, 22.8)),
        Some(Point::mm(10.0, 23.0))
    );
    assert_eq!(polar.nearest_in_region(region, Point::mm(0.0, 0.0)), None);
}

// req: REQ_UI_048
#[test]
fn req_ui_048_radial_and_angular_snap() {
    let origin = Point::mm(5.0, -3.0);
    let polar = PolarGrid::from_degrees(origin, 2_000_000, 45.0).unwrap();

    // The centre is a grid point; points within < 0.5 * radial_step snap to the centre.
    assert_eq!(polar.nearest(origin), origin);
    assert_eq!(polar.nearest(Point::mm(5.4, -2.6)), origin);
    assert_eq!(polar.nearest(Point::mm(5.999_999, -3.0)), origin);

    // Exact half-step radial tie rounds away from the origin (0.5 * 2mm = 1mm -> ring 1 = 2mm).
    assert_eq!(polar.nearest(Point::mm(6.0, -3.0)), Point::mm(7.0, -3.0));
    // Pythagorean (3, 4, 5) tie: r = 5mm = 2.5 * 2mm -> rounds away from origin to ring 3 = 6mm.
    // Angle atan2(4, 3) ≈ 53.13° -> nearest 45° ray is 45°.
    let p_tie = origin + Point::mm(3.0, 4.0);
    let snapped_tie = polar.nearest(p_tie);
    assert_eq!(snapped_tie, polar.grid_point(3, 45 * UDEG_PER_DEG));

    // Cardinal rays produce exact integer coordinates without floating-point drift.
    assert_eq!(
        polar.nearest(Point::mm(9.2, -2.8)),
        origin + Point::mm(4.0, 0.0)
    );
    assert_eq!(
        polar.nearest(Point::mm(4.9, 1.1)),
        origin + Point::mm(0.0, 4.0)
    );
    assert_eq!(
        polar.nearest(Point::mm(0.9, -3.1)),
        origin + Point::mm(-4.0, 0.0)
    );
    assert_eq!(
        polar.nearest(Point::mm(5.1, -7.2)),
        origin + Point::mm(0.0, -4.0)
    );

    // Diagonal 45° snap and wrap-around near 360° -> 0°.
    let polar_15 = PolarGrid::from_degrees(Point::ZERO, 1_000_000, 15.0).unwrap();
    // Angle -5° (355°) is closer to 0° than 345°.
    let near_360 = Point::new(4_980_973, -435_779); // ~5mm at -5°
    assert_eq!(polar_15.nearest(near_360), Point::mm(5.0, 0.0));

    // Non-divisor angular step (25°): 356° is 4° from 0° vs 6° from 350°, so it wraps to 0°.
    let polar_25 = PolarGrid::from_degrees(Point::ZERO, 1_000_000, 25.0).unwrap();
    let angle_356 = (-4.0_f64).to_radians();
    let p_356 = Point::new(
        (3_000_000.0 * angle_356.cos()).round() as i64,
        (3_000_000.0 * angle_356.sin()).round() as i64,
    );
    assert_eq!(polar_25.nearest(p_356), Point::mm(3.0, 0.0));

    // Exact half-angular-step tie (45° on 90° grid) between 0° and 90° rounds clockwise on screen (toward +Y) to 90°.
    let polar_90 = PolarGrid::from_degrees(Point::ZERO, 1_000_000, 90.0).unwrap();
    assert_eq!(polar_90.nearest(Point::mm(2.0, 2.0)), Point::mm(0.0, 3.0));

    // Deterministic across repeated calls.
    let sample = Point::mm(7.3, -0.7);
    assert_eq!(polar.nearest(sample), polar.nearest(sample));
}
