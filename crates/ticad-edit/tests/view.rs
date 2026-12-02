use ticad_edit::{ScreenPoint, ViewState, ViewportSize};
use ticad_model::units::{Point, Rect};

#[test]
fn view_round_trip_is_exact_at_grid_points() {
    let vp = ViewportSize::new(1280.0, 720.0);
    let grid_points = [
        Point::ZERO,
        Point::mm(0.1, 0.1),
        Point::mm(0.5, -0.5),
        Point::mm(1.27, 2.54),
        Point::mm(-25.4, 50.8),
        Point::mm(120.0, 85.0),
        Point::mm(-250.0, -175.0),
        Point::new(1_234_567, -9_876_543),
    ];

    let configs = [
        (Point::ZERO, 100_000.0, 0.0, false),
        (Point::mm(50.0, 30.0), 1_000.0, 0.0, false),
        (Point::mm(123.456, -78.901), 25_000.0, 90.0, false),
        (Point::mm(-40.0, 60.0), 50_000.0, 180.0, false),
        (Point::mm(10.0, -20.0), 250_000.0, 270.0, false),
        (Point::mm(33.33, 44.44), 10_000.0, 37.5, false),
        (Point::mm(50.0, 30.0), 10_000.0, 0.0, true),
        (Point::mm(50.0, 30.0), 10_000.0, 90.0, true),
        (Point::mm(50.0, 30.0), 10_000.0, 180.0, true),
        (Point::mm(50.0, 30.0), 10_000.0, 270.0, true),
        (Point::mm(-12.5, 88.25), 15_000.0, 135.0, true),
    ];

    for (center, nm_per_px, rotation_deg, mirrored) in configs {
        let view = ViewState {
            center,
            nm_per_px,
            rotation_deg,
            mirrored,
        };
        for &pt in &grid_points {
            let screen = view.board_to_screen(pt, vp);
            let round_tripped = view.screen_to_board(screen, vp);
            assert_eq!(
                round_tripped, pt,
                "round-trip failed for {pt:?} with view {view:?} (screen={screen:?})"
            );
        }
    }
}

#[test]
fn zoom_about_cursor_keeps_point_fixed() {
    let vp = ViewportSize::new(1280.0, 720.0);
    let cursor = ScreenPoint::new(312.5, 487.25);

    let views = [
        ViewState {
            center: Point::mm(40.0, 25.0),
            nm_per_px: 50_000.0,
            rotation_deg: 0.0,
            mirrored: false,
        },
        ViewState {
            center: Point::mm(40.0, 25.0),
            nm_per_px: 50_000.0,
            rotation_deg: 90.0,
            mirrored: false,
        },
        ViewState {
            center: Point::mm(40.0, 25.0),
            nm_per_px: 50_000.0,
            rotation_deg: 45.0,
            mirrored: true,
        },
    ];

    for view in views {
        let anchor_board = view.screen_to_board(cursor, vp);

        for factor in [2.0, 1.25, 0.5, 0.8] {
            let zoomed = view.zoom_by(factor, cursor, vp);
            assert_ne!(zoomed.nm_per_px, view.nm_per_px);
            assert_eq!(zoomed.rotation_deg, view.rotation_deg);
            assert_eq!(zoomed.mirrored, view.mirrored);

            let after_board = zoomed.screen_to_board(cursor, vp);
            assert_eq!(
                after_board, anchor_board,
                "cursor board point drifted after zoom_by({factor}) on {view:?}"
            );
        }

        // Repeated zoom in and out about the same cursor must not drift the anchor point.
        let mut cur = view.clone();
        for _ in 0..20 {
            cur = cur.zoom_by(1.25, cursor, vp);
        }
        for _ in 0..20 {
            cur = cur.zoom_by(0.8, cursor, vp);
        }
        assert_eq!(cur.screen_to_board(cursor, vp), anchor_board);
    }
}

#[test]
fn pan_operations_are_pure_and_exact() {
    let vp = ViewportSize::new(1000.0, 800.0);
    let view = ViewState {
        center: Point::mm(10.0, 20.0),
        nm_per_px: 10_000.0,
        rotation_deg: 90.0,
        mirrored: true,
    };

    let panned_board = view.pan_board(Point::mm(5.0, -3.0));
    assert_eq!(view.center, Point::mm(10.0, 20.0));
    assert_eq!(panned_board.center, Point::mm(15.0, 17.0));

    let start_screen = ScreenPoint::new(250.0, 300.0);
    let board_pt = view.screen_to_board(start_screen, vp);
    let delta = ScreenPoint::new(40.0, -25.0);
    let panned_screen = view.pan_screen(delta);
    let moved_screen = panned_screen.board_to_screen(board_pt, vp);
    assert!((moved_screen.x - (start_screen.x + delta.x)).abs() < 1e-6);
    assert!((moved_screen.y - (start_screen.y + delta.y)).abs() < 1e-6);
}

#[test]
fn fit_rect_frames_bounds_within_viewport() {
    let vp = ViewportSize::new(1200.0, 800.0);
    let rect = Rect {
        min: Point::mm(-20.0, -10.0),
        max: Point::mm(80.0, 40.0),
    };
    let view = ViewState::default().fit_rect(rect, vp, 0.1);
    assert_eq!(view.center, Point::mm(30.0, 15.0));

    for corner in [
        rect.min,
        Point::new(rect.max.x, rect.min.y),
        rect.max,
        Point::new(rect.min.x, rect.max.y),
    ] {
        let s = view.board_to_screen(corner, vp);
        assert!(s.x >= 0.0 && s.x <= vp.width, "corner {corner:?} out of X: {s:?}");
        assert!(s.y >= 0.0 && s.y <= vp.height, "corner {corner:?} out of Y: {s:?}");
    }
}
