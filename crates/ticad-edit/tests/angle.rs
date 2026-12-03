//! Acceptance tests for angle constraint modes (T2.056).

use ticad_edit::angle::{
    angle_mode, constrain_point, AngleConstraint, AngleContext, PREF_ANGLE_MODE_GRAPHICS,
    PREF_ANGLE_MODE_PLACEMENT,
};
use ticad_edit::commands::registry;
use ticad_edit::grid::{Grid, GridKind};
use ticad_edit::keymap::{
    Context as KeyContext, Key, KeyEvent, KeySequence, Keymap, Modifiers, Resolve,
};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::units::Point;

fn params_text(pairs: &[(&str, &str)]) -> Params {
    let mut p = Params::new();
    for &(k, v) in pairs {
        p.0.insert(k.to_string(), Value::Text(v.to_string()));
    }
    p
}

fn square_grid(spacing_nm: i64) -> Grid {
    Grid {
        name: "test".into(),
        spacing_x: spacing_nm,
        spacing_y: spacing_nm,
        origin: Point::new(0, 0),
        kind: GridKind::Cartesian,
    }
}

// req: REQ_UI_064
#[test]
fn req_ui_064_free_90_45_constraint() {
    let prev = Point::new(1_000_000, 2_000_000);
    let cursor = Point::new(2_345_678, 2_987_654);

    // Free mode leaves cursor unconstrained.
    assert_eq!(
        constrain_point(prev, cursor, AngleConstraint::Free, None),
        cursor
    );

    // 90-degree mode: horizontal when |dx| >= |dy|, vertical when |dy| > |dx|.
    let horiz = constrain_point(
        prev,
        Point::new(3_500_000, 2_400_000),
        AngleConstraint::Ortho90,
        None,
    );
    assert_eq!(horiz, Point::new(3_500_000, prev.y));

    let vert = constrain_point(
        prev,
        Point::new(1_200_000, 5_000_000),
        AngleConstraint::Ortho90,
        None,
    );
    assert_eq!(vert, Point::new(prev.x, 5_000_000));

    // 90-degree mode with grid: constrained point stays on the grid when prev is on the grid.
    let grid = square_grid(500_000);
    let horiz_grid = constrain_point(
        prev,
        Point::new(3_340_000, 2_410_000),
        AngleConstraint::Ortho90,
        Some(&grid),
    );
    assert_eq!(horiz_grid, Point::new(3_500_000, prev.y));
    assert_eq!(grid.nearest(horiz_grid), horiz_grid);

    // 45-degree mode: supports horizontal, vertical, and all four diagonal quadrants.
    let diag_ne = constrain_point(
        prev,
        Point::new(3_200_000, 4_000_000),
        AngleConstraint::Diag45,
        None,
    );
    assert_eq!(diag_ne.x - prev.x, diag_ne.y - prev.y);
    assert!(diag_ne.x > prev.x && diag_ne.y > prev.y);

    let diag_nw = constrain_point(
        prev,
        Point::new(-1_200_000, 4_000_000),
        AngleConstraint::Diag45,
        None,
    );
    assert_eq!(-(diag_nw.x - prev.x), diag_nw.y - prev.y);
    assert!(diag_nw.x < prev.x && diag_nw.y > prev.y);

    let diag_sw = constrain_point(
        prev,
        Point::new(-1_200_000, 0),
        AngleConstraint::Diag45,
        None,
    );
    assert_eq!(diag_sw.x - prev.x, diag_sw.y - prev.y);
    assert!(diag_sw.x < prev.x && diag_sw.y < prev.y);

    let diag_se = constrain_point(
        prev,
        Point::new(3_200_000, 0),
        AngleConstraint::Diag45,
        None,
    );
    assert_eq!(diag_se.x - prev.x, -(diag_se.y - prev.y));
    assert!(diag_se.x > prev.x && diag_se.y < prev.y);

    // 45-degree mode with square grid: constrained point is exact 45 deg AND on the grid.
    let diag_grid = constrain_point(
        prev,
        Point::new(2_890_000, 3_810_000),
        AngleConstraint::Diag45,
        Some(&grid),
    );
    assert_eq!(diag_grid.x - prev.x, diag_grid.y - prev.y);
    assert_eq!(grid.nearest(diag_grid), diag_grid);

    // 45-degree mode with rectangular grid (1.0 mm x 0.5 mm): still lands on both grid & 45 deg.
    let rect_grid = Grid {
        name: "rect".into(),
        spacing_x: 1_000_000,
        spacing_y: 500_000,
        origin: Point::new(0, 0),
        kind: GridKind::Cartesian,
    };
    let diag_rect = constrain_point(
        prev,
        Point::new(2_900_000, 3_900_000),
        AngleConstraint::Diag45,
        Some(&rect_grid),
    );
    assert_eq!(diag_rect.x - prev.x, diag_rect.y - prev.y);
    assert_eq!(rect_grid.nearest(diag_rect), diag_rect);

    // `snap.angle MODE` command sets the mode and rejects invalid modes.
    let reg = registry();
    let prefs = reg.prefs();
    let mut engine = Engine::new();

    for (arg, expected) in [
        ("free", AngleConstraint::Free),
        ("90", AngleConstraint::Ortho90),
        ("45", AngleConstraint::Diag45),
    ] {
        let r = reg.invoke(&mut engine, "snap.angle", params_text(&[("mode", arg)]));
        assert!(!r.is_error, "unexpected error for {arg}: {}", r.text);
        assert_eq!(angle_mode(&prefs, AngleContext::Placement), expected);
        assert_eq!(angle_mode(&prefs, AngleContext::Graphics), expected);
    }

    let bad = reg.invoke(&mut engine, "snap.angle", params_text(&[("mode", "33")]));
    assert!(bad.is_error);
}

// req: REQ_UI_065
#[test]
fn req_ui_065_cycle_constraint_by_hotkey() {
    let reg = registry();
    let prefs = reg.prefs();
    let mut engine = Engine::new();

    // `snap.angle_cycle` exposes a default hotkey binding and resolves through the keymap.
    let spec = reg
        .get("snap.angle_cycle")
        .expect("snap.angle_cycle registered");
    assert!(!spec.bindings.is_empty(), "snap.angle_cycle needs a default hotkey");
    let seq = KeySequence::parse(&spec.bindings[0]).expect("valid hotkey sequence");

    let mut km = Keymap::new();
    km.bind(KeyContext::Canvas, seq, "snap.angle_cycle")
        .expect("bind hotkey");
    let Resolve::Command(resolved) = km.resolve(
        KeyEvent::new(Key::Space, Modifiers::SHIFT),
        KeyContext::Canvas,
    ) else {
        panic!("expected Shift+Space to resolve to snap.angle_cycle");
    };
    let resolved = resolved.to_string();
    assert_eq!(resolved, "snap.angle_cycle");

    // Start from Free and cycle through 90 -> 45 -> Free via hotkey invocations.
    let r = reg.invoke(&mut engine, "snap.angle", params_text(&[("mode", "free")]));
    assert!(!r.is_error, "{}", r.text);

    let expected_cycle = [
        AngleConstraint::Ortho90,
        AngleConstraint::Diag45,
        AngleConstraint::Free,
    ];
    for expected in expected_cycle {
        let r = reg.invoke(&mut engine, &resolved, Params::new());
        assert!(!r.is_error, "{}", r.text);
        assert_eq!(angle_mode(&prefs, AngleContext::Placement), expected);
        assert_eq!(angle_mode(&prefs, AngleContext::Graphics), expected);
    }
}

// req: REQ_BRD_084
#[test]
fn req_brd_084_angle_mode_for_placement_and_graphics() {
    let reg = registry();
    let prefs = reg.prefs();
    let mut engine = Engine::new();

    // Set placement independently; graphics remains at its previous value.
    let initial_gfx = angle_mode(&prefs, AngleContext::Graphics);
    let r = reg.invoke(
        &mut engine,
        "snap.angle",
        params_text(&[("mode", "90"), ("context", "placement")]),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        angle_mode(&prefs, AngleContext::Placement),
        AngleConstraint::Ortho90
    );
    assert_eq!(angle_mode(&prefs, AngleContext::Graphics), initial_gfx);

    // Set graphics independently; placement remains Ortho90.
    let r = reg.invoke(
        &mut engine,
        "snap.angle",
        params_text(&[("mode", "45"), ("context", "graphics")]),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        angle_mode(&prefs, AngleContext::Placement),
        AngleConstraint::Ortho90
    );
    assert_eq!(
        angle_mode(&prefs, AngleContext::Graphics),
        AngleConstraint::Diag45
    );

    // Cycling placement only leaves graphics untouched.
    let r = reg.invoke(
        &mut engine,
        "snap.angle_cycle",
        params_text(&[("context", "placement")]),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        angle_mode(&prefs, AngleContext::Placement),
        AngleConstraint::Diag45
    );
    assert_eq!(
        angle_mode(&prefs, AngleContext::Graphics),
        AngleConstraint::Diag45
    );

    // Underlying preference keys are registered and reflect the current modes.
    assert_eq!(
        prefs
            .get(PREF_ANGLE_MODE_PLACEMENT)
            .and_then(|v| v.as_str().map(str::to_string)),
        Some("45".to_string())
    );
    assert_eq!(
        prefs
            .get(PREF_ANGLE_MODE_GRAPHICS)
            .and_then(|v| v.as_str().map(str::to_string)),
        Some("45".to_string())
    );

    // Invalid context is rejected.
    let bad_ctx = reg.invoke(
        &mut engine,
        "snap.angle",
        params_text(&[("mode", "free"), ("context", "routing")]),
    );
    assert!(bad_ctx.is_error);
}
