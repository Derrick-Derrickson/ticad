//! Zone outline corner smoothing tests (T2.465, REQ_RTE_132).

use std::path::PathBuf;
use ticad_geom::poly::{self, Polys, Rule};
use ticad_geom::prim::{pt_in_poly, P};
use ticad_model::board::{Board, Graphic, GraphicGeom, NetId, Shape, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::{Nm, Point};
use ticad_zone::smooth::{smooth, CornerSmoothing};

const MM: i64 = 1_000_000;
const MM_F: f64 = 1_000_000.0;

fn rect_pts(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

fn make_zone(net: NetId, layers: LayerSet, outline: Vec<Vec<Point>>, smoothing: Option<(String, Nm)>) -> Zone {
    Zone {
        net,
        layers,
        name: "z".into(),
        priority: 0,
        outline,
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing,
        uuid: "z-uuid".into(),
    }
}

fn board_with_zone(outline: Vec<Point>, smoothing: Option<(String, Nm)>) -> Board {
    let mut b = Board::new();
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a: p(-2, -2), b: p(14, 14) }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "edge".into(),
    });
    let net = b.intern_net("GND");
    let layers = LayerSet::single(LayerId::F_CU);
    b.zones.push(make_zone(net, layers, vec![outline], smoothing));
    b
}

fn fill_area_mm2(fills: &[(LayerId, Vec<Point>)]) -> f64 {
    let rings: Vec<Vec<P>> = fills.iter().map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect()).collect();
    let polys = Polys::from(rings);
    polys.rings().iter().map(|r| poly::ring_area(r)).sum::<f64>() / (MM_F * MM_F)
}

fn filled_at(fills: &[(LayerId, Vec<Point>)], x_mm: f64, y_mm: f64) -> bool {
    let pt = P::new(x_mm * MM_F, y_mm * MM_F);
    let mut inside = false;
    for (_, ring) in fills {
        let r: Vec<P> = ring.iter().map(|p| P::from(*p)).collect();
        if pt_in_poly(pt, &r) {
            inside = !inside;
        }
    }
    inside
}

fn corpus(rel: &str) -> Option<PathBuf> {
    let mut d = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        let c = d.join("corpus/boards").join(rel);
        if c.exists() {
            return Some(c);
        }
        if !d.pop() {
            return None;
        }
    }
}

// req: REQ_RTE_132
#[test]
fn req_rte_132_zone_corners_chamfered_and_filleted_by_set_amount() {
    let outline = rect_pts(0, 0, 10, 10);

    // 1. None: square corners, 100 mm².
    let b_none = board_with_zone(outline.clone(), None);
    let (fills_none, _) = ticad_zone::fill_all(&b_none);
    assert_eq!(fills_none[0].len(), 1);
    assert_eq!(fills_none[0][0].1.len(), 4);
    assert!((fill_area_mm2(&fills_none[0]) - 100.0).abs() < 1e-3);
    assert!(filled_at(&fills_none[0], 0.2, 0.2));

    // Explicit "none" behaves identically.
    let b_explicit_none = board_with_zone(outline.clone(), Some(("none".into(), MM)));
    let (fills_explicit_none, _) = ticad_zone::fill_all(&b_explicit_none);
    assert_eq!(fills_explicit_none[0][0].1.len(), 4);
    assert!((fill_area_mm2(&fills_explicit_none[0]) - 100.0).abs() < 1e-3);

    // 2. Chamfer by 1 mm: stored outline keeps its 4 vertices; fill has 8 vertices and 98 mm².
    let b_chamfer = board_with_zone(outline.clone(), Some(("chamfer".into(), MM)));
    let (fills_chamfer, _) = ticad_zone::fill_all(&b_chamfer);
    assert_eq!(b_chamfer.zones[0].outline[0], outline, "stored outline must keep its vertices");
    assert_eq!(fills_chamfer[0].len(), 1);
    assert_eq!(fills_chamfer[0][0].1.len(), 8);
    assert!((fill_area_mm2(&fills_chamfer[0]) - 98.0).abs() < 1e-3);
    assert!(!filled_at(&fills_chamfer[0], 0.2, 0.2), "chamfered corner should be outside fill");
    assert!(filled_at(&fills_chamfer[0], 0.6, 0.6), "interior past chamfer should be inside fill");

    // 3. Fillet by 1 mm: stored outline keeps its 4 vertices; corners rounded with radius 1 mm.
    let b_fillet = board_with_zone(outline.clone(), Some(("fillet".into(), MM)));
    let (fills_fillet, _) = ticad_zone::fill_all(&b_fillet);
    assert_eq!(b_fillet.zones[0].outline[0], outline, "stored outline must keep its vertices");
    assert_eq!(fills_fillet[0].len(), 1);
    assert!(fills_fillet[0][0].1.len() > 8);
    assert!(!filled_at(&fills_fillet[0], 0.2, 0.2), "filleted corner should be outside fill");
    assert!(filled_at(&fills_fillet[0], 0.5, 0.5), "point inside fillet arc should be inside fill");

    let max_err_mm = 0.005; // MAX_ERR = 5 µm
    let expected_area = 100.0 - 4.0 * (1.0 - std::f64::consts::FRAC_PI_4);
    let area_tol = 2.0 * std::f64::consts::PI * 1.0 * max_err_mm;
    let actual_area = fill_area_mm2(&fills_fillet[0]);
    assert!(
        (actual_area - expected_area).abs() < area_tol,
        "fillet area {actual_area:.6} mm² differs from expected {expected_area:.6} mm² by more than {area_tol:.6} mm²"
    );

    // Every fill vertex on each corner arc must lie within MAX_ERR of radius 1 mm from its arc centre.
    let corners = [
        (0.0_f64, 0.0_f64, 1.0_f64, 1.0_f64),
        (10.0, 0.0, 9.0, 1.0),
        (10.0, 10.0, 9.0, 9.0),
        (0.0, 10.0, 1.0, 9.0),
    ];
    for (kx, ky, cx, cy) in corners {
        let mut arc_pts = 0usize;
        for pt in &fills_fillet[0][0].1 {
            let x = pt.x as f64 / MM_F;
            let y = pt.y as f64 / MM_F;
            if (x - kx).abs() <= 1.0 + 1e-6 && (y - ky).abs() <= 1.0 + 1e-6 {
                let dist = (x - cx).hypot(y - cy);
                assert!(
                    (dist - 1.0).abs() <= max_err_mm,
                    "corner ({kx},{ky}) vertex ({x:.6},{y:.6}) has radius {dist:.6} mm (expected 1.0 ± {max_err_mm})"
                );
                arc_pts += 1;
            }
        }
        assert!(arc_pts >= 9, "corner ({kx},{ky}) only had {arc_pts} arc vertices (expected >= 9 for MAX_ERR)");
    }

    // Direct check of smooth() arc geometry for 1 mm fillet on (0,0)-(10,0)-(10,10)-(0,10).
    let pts: Vec<P> = outline.iter().map(|p| P::from(*p)).collect();
    let smoothed = smooth(&pts, Some(&("fillet".into(), MM)));
    assert!(smoothed.len() >= 36);
    assert_eq!(CornerSmoothing::from_zone(Some(&("fillet".into(), MM))), CornerSmoothing::Fillet(MM));
}

#[test]
fn smoothing_larger_than_edge_is_clamped() {
    // 2 mm x 10 mm rectangle; half of short edge is 1 mm. Request 5 mm smoothing.
    let outline = rect_pts(0, 0, 2, 10);

    let b_chamfer = board_with_zone(outline.clone(), Some(("chamfer".into(), 5 * MM)));
    let (fills_chamfer, _) = ticad_zone::fill_all(&b_chamfer);
    assert_eq!(b_chamfer.zones[0].outline[0], outline);
    let area_c = fill_area_mm2(&fills_chamfer[0]);
    // 20 mm² minus four 1x1 right triangles (2 mm²) = 18 mm².
    assert!((area_c - 18.0).abs() < 1e-3, "clamped chamfer area was {area_c}");
    assert!(filled_at(&fills_chamfer[0], 1.0, 5.0));
    assert!(!filled_at(&fills_chamfer[0], 0.2, 0.2));

    let b_fillet = board_with_zone(outline.clone(), Some(("fillet".into(), 5 * MM)));
    let (fills_fillet, _) = ticad_zone::fill_all(&b_fillet);
    assert_eq!(b_fillet.zones[0].outline[0], outline);
    let area_f = fill_area_mm2(&fills_fillet[0]);
    assert!(area_f > 18.0 && area_f < 20.0, "clamped fillet area was {area_f}");
    assert!(filled_at(&fills_fillet[0], 1.0, 5.0));
    assert!(!filled_at(&fills_fillet[0], 0.2, 0.2));
}

#[test]
fn matches_kicad_smoothing_on_corpus_zone() {
    let path = corpus("cm5_minima/CM5_MINIMA_3.kicad_pcb").expect("cm5_minima corpus board not found");
    let (b, _) = ticad_model::load(&path).expect("load CM5_MINIMA_3");
    let (zi, z) = b
        .zones
        .iter()
        .enumerate()
        .find(|(_, z)| z.uuid == "6982730d-f914-45c3-b1d8-d359d85cdfb5")
        .expect("smoothed M2_3V3 zone on CM5_MINIMA_3");
    let r_nm = z.smoothing.as_ref().expect("smoothing").1 as f64;
    assert!(r_nm >= 400_000.0, "expected >= 0.4 mm fillet radius, got {r_nm} nm");

    let (fills, _) = ticad_zone::fill_all(&b);
    let layer = LayerId::F_CU;
    let our_polys = Polys::from(
        fills[zi]
            .iter()
            .filter(|(l, _)| *l == layer)
            .map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
    );
    let kicad_polys = Polys::from(
        z.fills
            .iter()
            .filter(|(l, _)| *l == layer)
            .map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
    );

    // Compare locally in a window around each outline corner using XOR area.
    // An unsmoothed corner differs from a 0.5 mm fillet by ~0.0537 mm², and a 2-segment arc
    // differs by ~0.0196 mm²; with MAX_ERR = 5 µm segmentation, XOR area per corner is < 0.005 mm².
    let max_err_mm = 0.005;
    let r_mm = r_nm / MM_F;
    let corner_xor_tol_mm2 = std::f64::consts::FRAC_PI_2 * r_mm * max_err_mm;
    let win_half = r_nm * 1.5;

    let mut checked_corners = 0usize;
    for corner in &z.outline[0] {
        let cx = corner.x as f64;
        let cy = corner.y as f64;
        let win = Polys::from(vec![vec![
            P::new(cx - win_half, cy - win_half),
            P::new(cx + win_half, cy - win_half),
            P::new(cx + win_half, cy + win_half),
            P::new(cx - win_half, cy + win_half),
        ]]);
        let our_win = poly::intersection(our_polys.clone(), win.clone(), Rule::EvenOdd);
        let kicad_win = poly::intersection(kicad_polys.clone(), win, Rule::EvenOdd);
        if kicad_win.rings().is_empty() {
            continue;
        }
        checked_corners += 1;
        let xor = poly::union(
            poly::difference(our_win.clone(), kicad_win.clone(), Rule::EvenOdd),
            poly::difference(kicad_win, our_win, Rule::EvenOdd),
            Rule::EvenOdd,
        );
        let xor_area_mm2: f64 = xor.rings().iter().map(|r| poly::ring_area(r).abs()).sum::<f64>() / (MM_F * MM_F);
        assert!(
            xor_area_mm2 < corner_xor_tol_mm2,
            "corner ({:.2}, {:.2}) XOR area {xor_area_mm2:.6} mm² exceeds tolerance {corner_xor_tol_mm2:.6} mm²",
            cx / MM_F,
            cy / MM_F,
        );
    }
    assert!(checked_corners >= 2, "expected at least 2 filled outline corners, got {checked_corners}");
}
