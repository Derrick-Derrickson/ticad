use std::path::Path;

use ticad_geom::contour::{chain, DefectKind};
use ticad_geom::poly::ring_area;
use ticad_geom::prim::P;
use ticad_model::board::{Board, Graphic, GraphicGeom, NetId, Shape};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;

const MM: i64 = 1_000_000;

fn edge(geom: GraphicGeom) -> Graphic {
    Graphic {
        geom,
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: String::new(),
    }
}

fn seg(x0: i64, y0: i64, x1: i64, y1: i64) -> Graphic {
    edge(GraphicGeom::Simple(Shape::Segment {
        a: Point::new(x0, y0),
        b: Point::new(x1, y1),
    }))
}

fn near(a: P, b: P, tol: f64) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol
}

// req: REQ_BRD_002
#[test]
fn req_brd_002_closed_contours_become_outline() {
    let mut b = Board::new();
    // Body 1: 40 mm x 30 mm outer rectangle from individual segments + arc corner
    // (0,0) -> (35,0) -> arc to (40,5) -> (40,30) -> (0,30) -> (0,0)
    b.graphics.push(seg(0, 0, 35 * MM, 0));
    let r = 5.0 * MM as f64;
    let mid_x = (35.0 * MM as f64 + r * std::f64::consts::FRAC_1_SQRT_2).round() as i64;
    let mid_y = (5.0 * MM as f64 - r * std::f64::consts::FRAC_1_SQRT_2).round() as i64;
    b.graphics.push(edge(GraphicGeom::Simple(Shape::Arc {
        start: Point::new(35 * MM, 0),
        mid: Point::new(mid_x, mid_y),
        end: Point::new(40 * MM, 5 * MM),
    })));
    b.graphics.push(seg(40 * MM, 5 * MM, 40 * MM, 30 * MM));
    b.graphics.push(seg(40 * MM, 30 * MM, 0, 30 * MM));
    b.graphics.push(seg(0, 30 * MM, 0, 0));

    // Hole inside Body 1: 5 mm radius circle centered at (15 mm, 15 mm)
    b.graphics.push(edge(GraphicGeom::Simple(Shape::Circle {
        center: Point::new(15 * MM, 15 * MM),
        radius: 5 * MM,
    })));

    // Body 2: separate 20 mm x 20 mm rectangle at (60 mm, 0)..(80 mm, 20 mm)
    b.graphics.push(edge(GraphicGeom::Simple(Shape::Rect {
        a: Point::new(60 * MM, 0),
        b: Point::new(80 * MM, 20 * MM),
    })));

    let res = chain(&b);
    assert!(res.defects.is_empty(), "unexpected defects: {:?}", res.defects);
    assert_eq!(res.bodies.len(), 2, "expected 2 bodies, got {}", res.bodies.len());

    // Bodies are sorted largest outer area first: Body 1 first, Body 2 second.
    assert_eq!(res.bodies[0].holes.len(), 1, "body 1 should have 1 hole");
    assert!(ring_area(&res.bodies[0].outer) > 0.0);
    assert!(ring_area(&res.bodies[0].holes[0]) < 0.0);
    assert_eq!(res.bodies[1].holes.len(), 0, "body 2 should have 0 holes");
    assert!(ring_area(&res.bodies[1].outer) > 0.0);
}

// req: REQ_BRD_005
#[test]
fn req_brd_005_open_contour_reported_at_gap() {
    let mut b = Board::new();
    // 20 mm x 20 mm rectangle with a 1 mm gap on the left edge: (0, 1 mm) to (0, 0) is missing.
    b.graphics.push(seg(0, 0, 20 * MM, 0));
    b.graphics.push(seg(20 * MM, 0, 20 * MM, 20 * MM));
    b.graphics.push(seg(20 * MM, 20 * MM, 0, 20 * MM));
    b.graphics.push(seg(0, 20 * MM, 0, MM));

    let res = chain(&b);
    assert!(res.bodies.is_empty(), "open contour must not form a closed body");

    let open: Vec<P> = res
        .defects
        .iter()
        .filter(|d| d.kind == DefectKind::OpenEnd)
        .map(|d| d.pos)
        .collect();
    assert_eq!(open.len(), 2, "expected 2 open ends at the gap, got {:?}", open);
    assert!(
        open.iter().any(|&p| near(p, P::new(0.0, 0.0), 1.0)),
        "expected open end at (0, 0), got {:?}",
        open
    );
    assert!(
        open.iter().any(|&p| near(p, P::new(0.0, MM as f64), 1.0)),
        "expected open end at (0, 1 mm), got {:?}",
        open
    );
}

// req: REQ_BRD_005
#[test]
fn req_brd_005_self_intersection_and_overlap_reported_with_position() {
    let mut b = Board::new();
    // Bowtie self-intersection at (5 mm, 5 mm)
    b.graphics.push(edge(GraphicGeom::Poly(vec![
        Point::new(0, 0),
        Point::new(10 * MM, 10 * MM),
        Point::new(10 * MM, 0),
        Point::new(0, 10 * MM),
    ])));

    // Overlapping collinear segments on (20 mm, 0)..(35 mm, 0), overlapping on [25 mm, 30 mm] -> midpoint 27.5 mm
    b.graphics.push(seg(20 * MM, 0, 30 * MM, 0));
    b.graphics.push(seg(25 * MM, 0, 35 * MM, 0));

    let res = chain(&b);
    let self_x: Vec<P> = res
        .defects
        .iter()
        .filter(|d| d.kind == DefectKind::SelfIntersection)
        .map(|d| d.pos)
        .collect();
    assert_eq!(self_x.len(), 1, "expected 1 self-intersection, got {:?}", self_x);
    assert!(
        near(self_x[0], P::new(5.0 * MM as f64, 5.0 * MM as f64), 10.0),
        "expected self-intersection at (5 mm, 5 mm), got {:?}",
        self_x[0]
    );

    let overlaps: Vec<P> = res
        .defects
        .iter()
        .filter(|d| d.kind == DefectKind::Overlap)
        .map(|d| d.pos)
        .collect();
    assert_eq!(overlaps.len(), 1, "expected 1 overlap, got {:?}", overlaps);
    assert!(
        near(overlaps[0], P::new(27.5 * MM as f64, 0.0), 10.0),
        "expected overlap at (27.5 mm, 0), got {:?}",
        overlaps[0]
    );
}

#[test]
fn corpus_outlines_chain_as_before() {
    let corpus_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let boards = [
        "ecc83/ecc83-pp.kicad_pcb",
        "interf_u/interf_u.kicad_pcb",
        "pic_programmer/pic_programmer.kicad_pcb",
        "tiny_tapeout/tinytapeout-demo.kicad_pcb",
        "cm5_minima/CM5_MINIMA_3.kicad_pcb",
        "stickhub/StickHub.kicad_pcb",
    ];
    for rel in boards {
        let path = corpus_dir.join(rel);
        let (board, _) = ticad_model::load(&path).unwrap_or_else(|e| panic!("load {rel}: {e}"));
        let res = chain(&board);
        assert!(
            !res.bodies.is_empty(),
            "{rel}: expected at least one closed outline body, defects: {:?}",
            res.defects
        );
        assert!(
            ring_area(&res.bodies[0].outer).abs() > 1.0,
            "{rel}: outer body has zero area"
        );
    }
}
