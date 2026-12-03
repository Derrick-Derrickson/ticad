//! T2.429: Boolean operations on closed shapes (`shape.merge`, `shape.subtract`, `shape.intersect`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::shape_boolean::ShapeBoolOp;
use ticad_engine::{Engine, Outline};
use ticad_geom::contour::chain;
use ticad_geom::poly::ring_area;
use ticad_geom::prim::P;
use ticad_model::board::{Graphic, GraphicGeom, Shape};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_shape_boolean_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_empty_board(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    (dir, e)
}

fn new_rect_board(tag: &str, w: f64, h: f64, r: f64) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: w, y1: h, r }),
    )
    .unwrap();
    (dir, e)
}

fn add_rect_graphic(e: &mut Engine, layer: LayerId, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    let uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(x0, y0),
            b: Point::mm(x1, y1),
        }),
        layer,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    uuid
}

fn add_circle_graphic(e: &mut Engine, layer: LayerId, cx: f64, cy: f64, radius_mm: f64) -> String {
    let uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Simple(Shape::Circle {
            center: Point::mm(cx, cy),
            radius: (radius_mm * 1e6).round() as i64,
        }),
        layer,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    uuid
}

fn graphic_area_mm2(g: &Graphic) -> f64 {
    let pts: Vec<P> = match &g.geom {
        GraphicGeom::Simple(Shape::Rect { a, b }) => vec![
            P::from(*a),
            P::from(Point::new(b.x, a.y)),
            P::from(*b),
            P::from(Point::new(a.x, b.y)),
        ],
        GraphicGeom::Poly(pts) => pts.iter().map(|&p| P::from(p)).collect(),
        _ => panic!("expected Rect or Poly graphic, got {:?}", g.geom),
    };
    ring_area(&pts).abs() / 1e12
}

// req: REQ_BRD_011
#[test]
fn req_brd_011_merge_subtract_and_intersect_give_expected_areas() {
    // Merge: [0,0]..[20,10] (200 mm2) + [10,0]..[30,10] (200 mm2) => 300 mm2.
    {
        let (_dir, mut e) = new_empty_board("merge");
        let u1 = add_rect_graphic(&mut e, LayerId::F_SILKS, 0.0, 0.0, 20.0, 10.0);
        let u2 = add_rect_graphic(&mut e, LayerId::F_SILKS, 10.0, 0.0, 30.0, 10.0);
        let before_count = e.board().unwrap().graphics.len();

        e.shape_boolean(&[u1.clone(), u2.clone()], ShapeBoolOp::Merge).unwrap();
        let b = e.board().unwrap();
        assert_eq!(b.graphics.len(), before_count - 1);
        let res = b.graphics.iter().find(|g| g.uuid != u1 && g.uuid != u2).unwrap();
        assert_eq!(res.layer, LayerId::F_SILKS);
        assert!((graphic_area_mm2(res) - 300.0).abs() < 1e-4);

        // One undo step restores the two original shapes.
        e.undo().unwrap();
        let b = e.board().unwrap();
        assert_eq!(b.graphics.len(), before_count);
        assert!(b.graphics.iter().any(|g| g.uuid == u1));
        assert!(b.graphics.iter().any(|g| g.uuid == u2));
    }

    // Subtract: [0,0]..[20,10] minus [10,0]..[30,10] => [0,0]..[10,10] (100 mm2).
    // Reversing selection order makes the second shape the minuend => [20,0]..[30,10] (100 mm2).
    {
        let (_dir, mut e) = new_empty_board("subtract");
        let u1 = add_rect_graphic(&mut e, LayerId::F_SILKS, 0.0, 0.0, 20.0, 10.0);
        let u2 = add_rect_graphic(&mut e, LayerId::F_SILKS, 10.0, 0.0, 30.0, 10.0);

        e.shape_boolean(&[u1.clone(), u2.clone()], ShapeBoolOp::Subtract).unwrap();
        let b = e.board().unwrap();
        assert_eq!(b.graphics.len(), 1);
        let res = b.graphics.iter().next().unwrap();
        assert!((graphic_area_mm2(res) - 100.0).abs() < 1e-4);
        if let GraphicGeom::Poly(pts) = &res.geom {
            let max_x = pts.iter().map(|p| p.x).max().unwrap();
            assert!((max_x as f64 / 1e6 - 10.0).abs() < 1e-4);
        }

        // Undo and subtract in reverse order: u2 - u1.
        e.undo().unwrap();
        e.shape_boolean(&[u2, u1], ShapeBoolOp::Subtract).unwrap();
        let b = e.board().unwrap();
        assert_eq!(b.graphics.len(), 1);
        let res = b.graphics.iter().next().unwrap();
        assert!((graphic_area_mm2(res) - 100.0).abs() < 1e-4);
        if let GraphicGeom::Poly(pts) = &res.geom {
            let min_x = pts.iter().map(|p| p.x).min().unwrap();
            assert!((min_x as f64 / 1e6 - 20.0).abs() < 1e-4);
        }
    }

    // Intersect: [0,0]..[20,10] & [10,0]..[30,10] => [10,0]..[20,10] (100 mm2).
    {
        let (_dir, mut e) = new_empty_board("intersect");
        let u1 = add_rect_graphic(&mut e, LayerId::F_SILKS, 0.0, 0.0, 20.0, 10.0);
        let u2 = add_rect_graphic(&mut e, LayerId::F_SILKS, 10.0, 0.0, 30.0, 10.0);

        e.shape_boolean(&[u1, u2], ShapeBoolOp::Intersect).unwrap();
        let b = e.board().unwrap();
        assert_eq!(b.graphics.len(), 1);
        let res = b.graphics.iter().next().unwrap();
        assert!((graphic_area_mm2(res) - 100.0).abs() < 1e-4);
    }
}

// req: REQ_BRD_011
#[test]
fn req_brd_011_subtract_inside_outline_makes_cutout() {
    let (_dir, mut e) = new_rect_board("cutout", 80.0, 60.0, 0.0);
    let outline_uuids: Vec<String> = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .map(|g| g.uuid.clone())
        .collect();
    assert!(!outline_uuids.is_empty());

    let hole_uuid = add_rect_graphic(&mut e, LayerId::EDGE_CUTS, 20.0, 20.0, 40.0, 30.0);

    let mut selection = outline_uuids;
    selection.push(hole_uuid);
    e.shape_boolean(&selection, ShapeBoolOp::Subtract).unwrap();

    let b = e.board().unwrap();
    let outline = chain(b);
    assert!(outline.defects.is_empty(), "unexpected outline defects: {:?}", outline.defects);
    assert_eq!(outline.bodies.len(), 1);
    assert_eq!(outline.bodies[0].holes.len(), 1);
    let outer_area = ring_area(&outline.bodies[0].outer).abs() / 1e12;
    let hole_area = ring_area(&outline.bodies[0].holes[0]).abs() / 1e12;
    assert!((outer_area - 4800.0).abs() < 1e-3);
    assert!((hole_area - 200.0).abs() < 1e-3);
}

#[test]
fn arcs_kept_as_arcs_where_edge_unchanged() {
    // Rounded-rectangle outline has 4 corner arcs; subtracting an interior rect leaves all 4 arcs intact.
    let (_dir, mut e) = new_rect_board("arcs", 80.0, 60.0, 5.0);
    let orig_arcs: Vec<Shape> = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(a @ Shape::Arc { .. }) => Some(a),
            _ => None,
        })
        .collect();
    assert_eq!(orig_arcs.len(), 4);

    let mut selection: Vec<String> = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .map(|g| g.uuid.clone())
        .collect();
    let hole_uuid = add_rect_graphic(&mut e, LayerId::EDGE_CUTS, 25.0, 20.0, 55.0, 40.0);
    selection.push(hole_uuid);

    e.shape_boolean(&selection, ShapeBoolOp::Subtract).unwrap();

    let b = e.board().unwrap();
    let new_arcs: Vec<Shape> = b
        .graphics
        .iter()
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(a @ Shape::Arc { .. }) => Some(a),
            _ => None,
        })
        .collect();
    assert_eq!(new_arcs.len(), 4, "all 4 unchanged corner arcs must remain Shape::Arc");

    let outline = chain(b);
    assert!(outline.defects.is_empty(), "defects: {:?}", outline.defects);
    assert_eq!(outline.bodies.len(), 1);
    assert_eq!(outline.bodies[0].holes.len(), 1);
}

#[test]
fn circle_cutout_kept_as_circle() {
    let (_dir, mut e) = new_rect_board("circle_cutout", 80.0, 60.0, 0.0);
    let mut selection: Vec<String> = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .map(|g| g.uuid.clone())
        .collect();
    let hole_uuid = add_circle_graphic(&mut e, LayerId::EDGE_CUTS, 40.0, 30.0, 5.0);
    selection.push(hole_uuid);

    e.shape_boolean(&selection, ShapeBoolOp::Subtract).unwrap();

    let b = e.board().unwrap();
    let circles: Vec<(Point, i64)> = b
        .graphics
        .iter()
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(Shape::Circle { center, radius }) => Some((center, radius)),
            _ => None,
        })
        .collect();
    assert_eq!(
        circles,
        vec![(Point::mm(40.0, 30.0), 5_000_000)],
        "subtracted round hole must remain Shape::Circle"
    );

    let outline = chain(b);
    assert!(outline.defects.is_empty(), "defects: {:?}", outline.defects);
    assert_eq!(outline.bodies.len(), 1);
    assert_eq!(outline.bodies[0].holes.len(), 1);
}

#[test]
fn first_selected_layer_wins_and_rejects_invalid_inputs() {
    let (_dir, mut e) = new_empty_board("layers");
    let u1 = add_rect_graphic(&mut e, LayerId::F_SILKS, 0.0, 0.0, 10.0, 10.0);
    let u2 = add_rect_graphic(&mut e, LayerId::B_SILKS, 5.0, 0.0, 15.0, 10.0);

    // Reject single shape.
    assert!(e.shape_boolean(std::slice::from_ref(&u1), ShapeBoolOp::Merge).is_err());

    // Merge u1 (F.SilkS) with u2 (B.SilkS) -> result on F.SilkS.
    e.shape_boolean(&[u1, u2], ShapeBoolOp::Merge).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.graphics.len(), 1);
    assert_eq!(b.graphics.iter().next().unwrap().layer, LayerId::F_SILKS);
}
