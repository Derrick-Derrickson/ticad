//! T2.052: Regional and rotated local grids with priority (REQ_BRD_070, REQ_UI_049, REQ_UI_050).

use ticad_edit::grid::{Grid, GridKind, GridList};
use ticad_edit::grid_region::{
    LocalCartesianGrid, MAX_REGIONAL_GRIDS, RegionalGrid, RegionalGridList,
};
use ticad_edit::grid_types::SnapContext;
use ticad_model::numeric::UDEG_PER_DEG;
use ticad_model::units::{Point, Rect};

fn cartesian_grid(name: &str, spacing_mm: f64) -> Grid {
    let s = (spacing_mm * 1_000_000.0).round() as i64;
    Grid {
        name: name.into(),
        spacing_x: s,
        spacing_y: s,
        origin: Point::ZERO,
        kind: GridKind::Cartesian,
    }
}

// req: REQ_BRD_070
#[test]
fn req_brd_070_local_rotated_grid_over_region() {
    let origin = Point::mm(10.0, 10.0);

    // Invalid spacings are rejected.
    assert!(LocalCartesianGrid::from_degrees(origin, 0, 1_000_000, 45.0).is_err());
    assert!(LocalCartesianGrid::from_degrees(origin, 1_000_000, -5, 45.0).is_err());
    assert!(LocalCartesianGrid::from_degrees(origin, 1_000_000, 1_000_000, f64::NAN).is_err());

    // 45° rotated local Cartesian grid with 2mm x 1mm spacing.
    let local_45 = LocalCartesianGrid::from_degrees(origin, 2_000_000, 1_000_000, 45.0).unwrap();
    assert_eq!(local_45.origin, origin);
    assert_eq!(local_45.rotation_udeg, 45 * UDEG_PER_DEG);

    // Grid point (1, 0) lies along +45° at distance 2mm from origin:
    // dx = dy = round(2_000_000 * cos(45°)) = 1_414_214 nm.
    let expected_1_0 = Point::new(origin.x + 1_414_214, origin.y + 1_414_214);
    assert_eq!(local_45.grid_point(1, 0), expected_1_0);

    // A point near (1, 0) snaps deterministically to expected_1_0.
    let near_1_0 = Point::new(expected_1_0.x + 120_000, expected_1_0.y - 80_000);
    assert_eq!(local_45.nearest(near_1_0), expected_1_0);
    assert_eq!(local_45.nearest(near_1_0), local_45.nearest(near_1_0));

    // 90° cardinal rotation uses exact integer arithmetic with zero rounding drift.
    let local_90 = LocalCartesianGrid::from_degrees(origin, 2_000_000, 1_000_000, 90.0).unwrap();
    // Local +X (spacing 2mm) points along +Y; local +Y (spacing 1mm) points along -X.
    assert_eq!(local_90.grid_point(1, 2), Point::mm(8.0, 12.0));
    assert_eq!(local_90.nearest(Point::mm(8.1, 11.9)), Point::mm(8.0, 12.0));

    // Confined to a user-defined region.
    let region = Rect::from_points(Point::mm(5.0, 5.0), Point::mm(20.0, 20.0));
    let rg = RegionalGrid::new_cartesian("rot45", region, 1, local_45).unwrap();
    let mut regions = RegionalGridList::new();
    regions.add(rg).unwrap();

    let mut board_grids = GridList::default();
    board_grids.add(cartesian_grid("board-5mm", 5.0)).unwrap();
    board_grids.set_active("board-5mm").unwrap();

    assert_eq!(
        regions.snap(&board_grids, near_1_0, SnapContext::none()),
        expected_1_0
    );
}

// req: REQ_UI_049
#[test]
fn req_ui_049_grid_confined_to_region() {
    let region = Rect::from_points(Point::mm(10.0, 10.0), Point::mm(20.0, 20.0));
    let local = LocalCartesianGrid::from_degrees(Point::mm(10.0, 10.0), 250_000, 250_000, 0.0).unwrap();

    // Empty region is rejected.
    assert!(RegionalGrid::new_cartesian("empty", Rect::EMPTY, 1, local).is_err());

    let rg = RegionalGrid::new_cartesian("fine-patch", region, 1, local).unwrap();
    let mut regions = RegionalGridList::new();
    regions.add(rg).unwrap();

    let mut board_grids = GridList::default();
    board_grids.add(cartesian_grid("board-5mm", 5.0)).unwrap();
    board_grids.set_active("board-5mm").unwrap();

    // Inside the region (and on its boundary): the regional 0.25mm grid applies.
    assert_eq!(
        regions.snap(&board_grids, Point::mm(12.2, 13.7), SnapContext::none()),
        Point::mm(12.25, 13.75)
    );
    assert_eq!(
        regions.snap(&board_grids, Point::mm(10.0, 10.0), SnapContext::none()),
        Point::mm(10.0, 10.0)
    );

    // Outside the region: the board 5mm grid applies, not the regional 0.25mm grid.
    assert_eq!(
        regions.snap(&board_grids, Point::mm(2.2, 3.7), SnapContext::none()),
        Point::mm(0.0, 5.0)
    );
    assert_eq!(
        regions.snap(&board_grids, Point::mm(22.2, 23.7), SnapContext::none()),
        Point::mm(20.0, 25.0)
    );
}

// req: REQ_UI_050
#[test]
fn req_ui_050_highest_priority_grid_wins() {
    // Two overlapping regions:
    // - "low":  [0, 0]..[20, 20], priority 1, 1.0mm grid
    // - "high": [10, 10]..[30, 30], priority 10, 0.1mm grid
    // Add "high" first and "low" second to verify priority governs, not insertion order.
    let low_grid = LocalCartesianGrid::from_degrees(Point::ZERO, 1_000_000, 1_000_000, 0.0).unwrap();
    let high_grid = LocalCartesianGrid::from_degrees(Point::ZERO, 100_000, 100_000, 0.0).unwrap();

    let low = RegionalGrid::new_cartesian(
        "low",
        Rect::from_points(Point::mm(0.0, 0.0), Point::mm(20.0, 20.0)),
        1,
        low_grid,
    )
    .unwrap();
    let high = RegionalGrid::new_cartesian(
        "high",
        Rect::from_points(Point::mm(10.0, 10.0), Point::mm(30.0, 30.0)),
        10,
        high_grid,
    )
    .unwrap();

    let mut regions = RegionalGridList::new();
    regions.add(low).unwrap();
    regions.add(high).unwrap();

    let mut board_grids = GridList::default();
    board_grids.add(cartesian_grid("board-5mm", 5.0)).unwrap();
    board_grids.set_active("board-5mm").unwrap();

    // In the overlap [10, 10]..[20, 20], highest priority ("high", 0.1mm) wins.
    let in_overlap = Point::mm(14.34, 15.66);
    assert_eq!(regions.grid_at(in_overlap).unwrap().name, "high");
    assert_eq!(
        regions.snap(&board_grids, in_overlap, SnapContext::none()),
        Point::mm(14.3, 15.7)
    );

    // In "low"-only [0, 0]..[10, 10), "low" (1.0mm) applies.
    let in_low_only = Point::mm(4.34, 5.66);
    assert_eq!(regions.grid_at(in_low_only).unwrap().name, "low");
    assert_eq!(
        regions.snap(&board_grids, in_low_only, SnapContext::none()),
        Point::mm(4.0, 6.0)
    );

    // Outside both regions, the board 5mm grid applies.
    let outside = Point::mm(42.2, 43.7);
    assert!(regions.grid_at(outside).is_none());
    assert_eq!(
        regions.snap(&board_grids, outside, SnapContext::none()),
        Point::mm(40.0, 45.0)
    );

    // Region count is bounded by MAX_REGIONAL_GRIDS.
    let mut bounded = RegionalGridList::new();
    for i in 0..MAX_REGIONAL_GRIDS {
        let r = RegionalGrid::new_cartesian(
            format!("r{i}"),
            Rect::from_points(Point::ZERO, Point::mm(1.0, 1.0)),
            i as u32,
            low_grid,
        )
        .unwrap();
        bounded.add(r).unwrap();
    }
    let extra = RegionalGrid::new_cartesian(
        "overflow",
        Rect::from_points(Point::ZERO, Point::mm(1.0, 1.0)),
        999,
        low_grid,
    )
    .unwrap();
    assert!(bounded.add(extra).is_err());
}
