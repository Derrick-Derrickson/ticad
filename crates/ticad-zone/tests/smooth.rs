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
    assert!(fill_area_mm2(&fills_fillet[0]) > 98.0 && fill_area_mm2(&fills_fillet[0]) < 100.0);

    // Direct check of smooth() arc geometry for 1 mm fillet on (0,0)-(10,0)-(10,10)-(0,10).
    let pts: Vec<P> = outline.iter().map(|p| P::from(*p)).collect();
    let smoothed = smooth(&pts, Some(&("fillet".into(), MM)));
    assert!(smoothed.len() > 8);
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
    let path = corpus("stickhub/StickHub.kicad_pcb").expect("StickHub corpus board not found");
    let (b, _) = ticad_model::load(&path).expect("load StickHub");
    let (zi, z) = b
        .zones
        .iter()
        .enumerate()
        .find(|(_, z)| z.smoothing.is_some() && !z.fills.is_empty() && b.net_name(z.net) == "+1V8")
        .expect("smoothed +1V8 zone on StickHub");

    let (fills, _) = ticad_zone::fill_all(&b);
    let our_polys = Polys::from(
        fills[zi]
            .iter()
            .map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
    );
    let kicad_polys = Polys::from(
        z.fills
            .iter()
            .map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
    );

    // Rasterize both fills over the zone's bounding box on a 25 µm grid and compare IoU.
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for r in &z.outline {
        for p in r {
            min_x = min_x.min(p.x as f64);
            min_y = min_y.min(p.y as f64);
            max_x = max_x.max(p.x as f64);
            max_y = max_y.max(p.y as f64);
        }
    }
    let step = 25_000.0; // 25 µm
    let mut inter = 0usize;
    let mut union = 0usize;
    let in_polys = |polys: &Polys, pt: P| -> bool {
        let mut inside = false;
        for r in polys.rings() {
            if pt_in_poly(pt, &r) {
                inside = !inside;
            }
        }
        inside
    };
    let mut y = min_y;
    while y <= max_y {
        let mut x = min_x;
        while x <= max_x {
            let pt = P::new(x, y);
            let a = in_polys(&our_polys, pt);
            let b_in = in_polys(&kicad_polys, pt);
            if a && b_in {
                inter += 1;
            }
            if a || b_in {
                union += 1;
            }
            x += step;
        }
        y += step;
    }
    assert!(union > 0);
    let iou = inter as f64 / union as f64;
    let xor = poly::union(
        poly::difference(our_polys.clone(), kicad_polys.clone(), Rule::EvenOdd),
        poly::difference(kicad_polys, our_polys, Rule::EvenOdd),
        Rule::EvenOdd,
    );
    let xor_area_mm2: f64 = xor.rings().iter().map(|r| poly::ring_area(r).abs()).sum::<f64>() / (MM_F * MM_F);
    assert!(iou > 0.98, "raster IoU {iou:.4} too low (xor area {xor_area_mm2:.4} mm²)");
}
