//! Hatched zone fill tests (T2.459, REQ_RTE_142).

use std::sync::Arc;

use ticad_geom::prim::{pt_in_poly, P};
use ticad_geom::CopperIndex;
use ticad_model::board::{Board, Zone, ZoneConnection};
use ticad_model::defaults::{ZoneFillMode, ZoneFillStyle};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::read::board_from_tree;
use ticad_model::units::Point;
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (37 "F.Mask" user) (39 "F.Paste" user) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "SIG")
"#;

fn board_from_text(body: &str) -> Board {
    let src = format!("{HEAD}{body})\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

fn rect_pts(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

fn hatched_zone(
    uuid: &str,
    pad_connection: ZoneConnection,
    style: ZoneFillStyle,
) -> (Zone, ZoneFillStyle) {
    let z = Zone {
        net: ticad_model::board::NetId(1),
        layers: LayerSet::single(LayerId::F_CU),
        name: uuid.into(),
        priority: 0,
        outline: vec![rect_pts(2, 2, 18, 18)],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: 300_000,
        thermal_bridge_width: 300_000,
        keepout: None,
        pad_connection,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    };
    (z, style)
}

fn point_in_fills(fills: &[(LayerId, Vec<Point>)], layer: LayerId, x_nm: f64, y_nm: f64) -> bool {
    let p = P::new(x_nm, y_nm);
    fills.iter().any(|(l, ring)| {
        if *l != layer {
            return false;
        }
        let pts: Vec<P> = ring.iter().map(|q| P::from(*q)).collect();
        pt_in_poly(p, &pts)
    })
}

/// Sample along a line `p0 + t * dir` for `t in [t_start, t_end]` at `step` nm intervals and
/// return `(copper_runs, gap_runs)` in nm for runs strictly inside `[t_start, t_end]`.
fn measure_runs(
    fills: &[(LayerId, Vec<Point>)],
    layer: LayerId,
    origin: (f64, f64),
    dir: (f64, f64),
    t_start: f64,
    t_end: f64,
    step: f64,
) -> (Vec<f64>, Vec<f64>) {
    let n = ((t_end - t_start) / step).round() as usize;
    let mut inside = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = t_start + i as f64 * step;
        let x = origin.0 + t * dir.0;
        let y = origin.1 + t * dir.1;
        inside.push(point_in_fills(fills, layer, x, y));
    }
    let mut copper_runs = Vec::new();
    let mut gap_runs = Vec::new();
    let mut i = 0;
    // Skip the partial run at the start boundary.
    let first = inside[0];
    while i < inside.len() && inside[i] == first {
        i += 1;
    }
    while i < inside.len() {
        let val = inside[i];
        let start = i;
        while i < inside.len() && inside[i] == val {
            i += 1;
        }
        // Skip the partial run at the end boundary.
        if i == inside.len() {
            break;
        }
        let len = (i - start) as f64 * step;
        if val {
            copper_runs.push(len);
        } else {
            gap_runs.push(len);
        }
    }
    (copper_runs, gap_runs)
}

// req: REQ_RTE_142
#[test]
fn req_rte_142_hatch_has_set_line_width_gap_orientation_and_offset() {
    let width = 400_000; // 0.4 mm
    let gap = 600_000; // 0.6 mm -> pitch = 1.0 mm

    // 1. Axis-aligned (0 deg), zero offset: measure line width, gap, and solid border.
    let mut b = board_from_text(
        r#"
  (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1)) (layer "Edge.Cuts"))
"#,
    );
    let style0 = ZoneFillStyle {
        fill_mode: ZoneFillMode::Hatch,
        hatch_width: width,
        hatch_gap: gap,
        hatch_orientation: 0,
        hatch_offset: (0, 0),
    };
    let (z0, st0) = hatched_zone("z-hatch-0", ZoneConnection::Full, style0);
    b.zone_fill_styles.insert(z0.uuid.clone(), st0);
    b.zones.push(z0);

    let (fills0, _) = ticad_zone::fill_all(&b);
    assert!(!fills0[0].is_empty(), "hatched zone should produce fills");

    // Solid border check: y = 10.5 mm is in the middle of a hatch gap, yet x = 2.2 mm (inside
    // the 0.4 mm border starting at x = 2.0 mm) must be copper.
    assert!(
        point_in_fills(&fills0[0], LayerId::F_CU, 2.2 * MM as f64, 10.5 * MM as f64),
        "expected solid border at x=2.2mm, y=10.5mm"
    );
    // Center of a hatch cell (10.5mm, 10.5mm) must be empty (gap).
    assert!(
        !point_in_fills(&fills0[0], LayerId::F_CU, 10.5 * MM as f64, 10.5 * MM as f64),
        "expected empty hatch cell at (10.5mm, 10.5mm)"
    );

    // Measure vertical hatch lines along y = 10.5 mm (between horizontal lines at 10.0 and 11.0).
    let (w_runs, g_runs) = measure_runs(
        &fills0[0],
        LayerId::F_CU,
        (0.0, 10.5 * MM as f64),
        (1.0, 0.0),
        4.5 * MM as f64,
        15.5 * MM as f64,
        5_000.0,
    );
    assert!(w_runs.len() >= 8, "expected >= 8 hatch lines, got {}", w_runs.len());
    assert!(g_runs.len() >= 8, "expected >= 8 hatch gaps, got {}", g_runs.len());
    for w in &w_runs {
        assert!(
            (*w - width as f64).abs() <= 15_000.0,
            "measured hatch width {w} nm differs from {width} nm"
        );
    }
    for g in &g_runs {
        assert!(
            (*g - gap as f64).abs() <= 15_000.0,
            "measured hatch gap {g} nm differs from {gap} nm"
        );
    }

    // 2. Non-zero offset: shift grid by (0.3 mm, 0.25 mm).
    let style_off = ZoneFillStyle {
        fill_mode: ZoneFillMode::Hatch,
        hatch_width: width,
        hatch_gap: gap,
        hatch_orientation: 0,
        hatch_offset: (300_000, 250_000),
    };
    b.zone_fill_styles.insert("z-hatch-0".into(), style_off);
    let (fills_off, _) = ticad_zone::fill_all(&b);
    // At y = 10.75 mm (gap between 10.25 and 11.25): x = 10.30 mm is now a line center (was gap),
    // and x = 9.80 mm is now a gap (was line edge).
    assert!(
        point_in_fills(&fills_off[0], LayerId::F_CU, 10.30 * MM as f64, 10.75 * MM as f64),
        "offset (0.3, 0.25) mm should place vertical line center at x=10.30mm"
    );
    assert!(
        !point_in_fills(&fills_off[0], LayerId::F_CU, 9.80 * MM as f64, 10.75 * MM as f64),
        "offset (0.3, 0.25) mm should place gap at x=9.80mm, y=10.75mm"
    );

    // 3. Orientation = 45 deg, offset (0, 0).
    let style_45 = ZoneFillStyle {
        fill_mode: ZoneFillMode::Hatch,
        hatch_width: width,
        hatch_gap: gap,
        hatch_orientation: 45_000_000,
        hatch_offset: (0, 0),
    };
    b.zone_fill_styles.insert("z-hatch-0".into(), style_45);
    let (fills_45, _) = ticad_zone::fill_all(&b);

    // Along u = (cos 45, -sin 45) shifted by 0.5 mm along v = (sin 45, cos 45) (mid-gap between
    // rotated lines), measure the perpendicular rotated lines.
    let s2 = std::f64::consts::FRAC_1_SQRT_2;
    let origin_45 = (10.0 * MM as f64 + 0.5 * MM as f64 * s2, 10.0 * MM as f64 + 0.5 * MM as f64 * s2);
    let (w45, g45) = measure_runs(
        &fills_45[0],
        LayerId::F_CU,
        origin_45,
        (s2, -s2),
        -5.5 * MM as f64,
        5.5 * MM as f64,
        5_000.0,
    );
    assert!(w45.len() >= 6, "expected >= 6 rotated hatch lines, got {}", w45.len());
    for w in &w45 {
        assert!(
            (*w - width as f64).abs() <= 20_000.0,
            "measured 45-deg hatch width {w} nm differs from {width} nm"
        );
    }
    for g in &g45 {
        assert!(
            (*g - gap as f64).abs() <= 20_000.0,
            "measured 45-deg hatch gap {g} nm differs from {gap} nm"
        );
    }
}

#[test]
fn hatched_zone_still_connects_its_pads() {
    let mut b = board_from_text(
        r#"
  (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1)) (layer "Edge.Cuts"))
  (footprint "R" (layer "F.Cu") (at 6 6)
    (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "GND") (zone_connect 2))
  )
  (footprint "R" (layer "F.Cu") (at 14 14)
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "GND") (zone_connect 1))
  )
  (footprint "R" (layer "F.Cu") (at 14 6)
    (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask" "F.Paste") (net 2 "SIG"))
  )
  (via (at 10.5 10.5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1 "GND"))
"#,
    );
    let style = ZoneFillStyle {
        fill_mode: ZoneFillMode::Hatch,
        hatch_width: 300_000,
        hatch_gap: 700_000,
        hatch_orientation: 0,
        hatch_offset: (0, 0),
    };
    let (z, st) = hatched_zone("z-pads", ZoneConnection::Thermal, style);
    b.zone_fill_styles.insert(z.uuid.clone(), st);
    b.zones.push(z);

    let (fills, stats) = ticad_zone::fill_all(&b);
    assert!(!fills[0].is_empty(), "hatched zone should produce fills");

    // Thermal pad (fp 1, pad 0) must keep its spokes into the hatched fill.
    let spokes = stats.spokes(0, LayerId::F_CU, 1, 0).unwrap_or(0);
    assert!(spokes > 0, "expected thermal pad to have > 0 spokes, got {spokes}");

    // Full-connect pad (fp 0, pad 0) at (6, 6) mm must have solid copper around its perimeter.
    for (dx, dy) in [(0.6, 0.0), (-0.6, 0.0), (0.0, 0.6), (0.0, -0.6)] {
        assert!(
            point_in_fills(&fills[0], LayerId::F_CU, (6.0 + dx) * MM as f64, (6.0 + dy) * MM as f64),
            "expected solid copper collar around full-connect pad at ({}, {})",
            6.0 + dx,
            6.0 + dy
        );
    }

    // Apply fills to board and verify connectivity + DRC cleanliness.
    let zid = b.zones.id_at(0).unwrap();
    b.zones.for_each_mut(&[zid], |_, z| {
        z.fills = Arc::new(fills[0].clone());
        z.filled = true;
    });

    let idx = CopperIndex::build(&b);
    let conn = ticad_conn::compute(&b, &idx);
    let idx_of = |target: ticad_geom::ItemRef| {
        idx.items
            .iter()
            .position(|it| it.item == target)
            .expect("pad in copper index")
    };
    let c_full = conn.cluster[idx_of(ticad_geom::ItemRef::Pad { fp: 0, pad: 0 })];
    let c_therm = conn.cluster[idx_of(ticad_geom::ItemRef::Pad { fp: 1, pad: 0 })];
    let c_via = conn.cluster[idx_of(ticad_geom::ItemRef::Via(0))];
    let c_zone = conn.cluster[idx_of(ticad_geom::ItemRef::ZoneFill { zone: 0, fill: 0 })];
    assert_eq!(
        c_full, c_therm,
        "full pad and thermal pad should be in the same connected cluster via the hatched zone"
    );
    assert_eq!(
        c_via, c_zone,
        "same-net via at hatch-cell centre should share a connected cluster with the hatched zone"
    );
    assert_eq!(
        c_via, c_full,
        "same-net via should connect through the hatched zone to the GND pads"
    );
    assert!(
        conn.ratsnest.is_empty(),
        "expected empty ratsnest when GND pads and via connect through hatched zone, got {:?}",
        conn.ratsnest
    );

    let opts = ticad_drc::DrcOptions::default();
    let viols = ticad_drc::check::Registry::default_checks()
        .run(&ticad_drc::check::Ctx::new(&b, &idx, &opts), None);
    let errors: Vec<_> = viols
        .iter()
        .filter(|v| v.severity == ticad_drc::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "expected 0 DRC errors on hatched board, got {errors:?}");
}

#[test]
fn hatch_identical_at_1_and_8_threads() {
    let mut b = board_from_text(
        r#"
  (gr_rect (start 0 0) (end 24 24) (stroke (width 0.1)) (layer "Edge.Cuts"))
  (footprint "R" (layer "F.Cu") (at 6 6)
    (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "GND") (zone_connect 2))
  )
  (footprint "R" (layer "F.Cu") (at 14 14)
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "GND") (zone_connect 1))
  )
"#,
    );
    let style = ZoneFillStyle {
        fill_mode: ZoneFillMode::Hatch,
        hatch_width: 350_000,
        hatch_gap: 650_000,
        hatch_orientation: 45_000_000,
        hatch_offset: (150_000, 250_000),
    };
    let (mut z, st) = hatched_zone("z-par", ZoneConnection::Thermal, style);
    z.outline = vec![rect_pts(2, 2, 22, 22)];
    b.zone_fill_styles.insert(z.uuid.clone(), st);
    b.zones.push(z);

    let p1 = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    let p8 = rayon::ThreadPoolBuilder::new().num_threads(8).build().unwrap();
    let (f1, _) = p1.install(|| ticad_zone::fill_all(&b));
    let (f8, _) = p8.install(|| ticad_zone::fill_all(&b));
    assert_eq!(f1, f8, "hatched fill must be identical at 1 and 8 threads");
}
