//! Acceptance tests for outline corner fillets, chamfers, and dog-bones (T2.428).

use std::collections::HashSet;
use std::path::PathBuf;

use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, Op};
use ticad_engine::Engine;
use ticad_geom::contour::chain;
use ticad_geom::corner::{apply_corner_op, CornerOp};
use ticad_geom::prim::{ArcC, P};
use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape};
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64 as mm, Point};
use ticad_model::{Item, ItemKind};

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("ticad-corner-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }

    fn open_engine(&self) -> Engine {
        let p = self.0.join("board.kicad_pcb");
        std::fs::write(&p, BLANK).unwrap();
        let mut e = Engine::new();
        e.open(&p).unwrap();
        e
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn edge_seg(x0_mm: f64, y0_mm: f64, x1_mm: f64, y1_mm: f64) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point { x: mm(x0_mm), y: mm(y0_mm) },
            b: Point { x: mm(x1_mm), y: mm(y1_mm) },
        }),
        layer: LayerId::EDGE_CUTS,
        width: mm(0.05),
        filled: false,
        net: NetId::default(),
        uuid: new_uuid(),
    }
}

fn add_rect_segments(e: &mut Engine, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<String> {
    let segs = vec![
        edge_seg(x0, y0, x1, y0),
        edge_seg(x1, y0, x1, y1),
        edge_seg(x1, y1, x0, y1),
        edge_seg(x0, y1, x0, y0),
    ];
    let uuids: Vec<String> = segs.iter().map(|g| g.uuid.clone()).collect();
    let ops: Vec<Op> = segs.into_iter().map(|g| Op::Add(Item::Graphic(g))).collect();
    e.apply(ops).unwrap();
    uuids
}

fn apply_op_to_engine(
    e: &mut Engine,
    op: CornerOp,
    selected: Option<&HashSet<String>>,
) -> ticad_geom::corner::CornerReport {
    let board = e.board().unwrap();
    let plan = apply_corner_op(board.graphics.iter(), selected, op);
    if !plan.removed_uuids.is_empty() || !plan.added_graphics.is_empty() {
        let mut ops: Vec<Op> = plan
            .removed_uuids
            .iter()
            .map(|u| Op::Remove(ItemRef::new(ItemKind::Graphic, u.clone())))
            .collect();
        for mut g in plan.added_graphics {
            g.uuid = new_uuid();
            ops.push(Op::Add(Item::Graphic(g)));
        }
        e.apply(ops).unwrap();
    }
    plan.report
}

fn edge_graphics(e: &Engine) -> Vec<&Graphic> {
    e.board()
        .unwrap()
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .collect()
}

// req: REQ_BRD_008
#[test]
fn req_brd_008_fillet_inserts_tangent_arc_of_radius() {
    let s = Scratch::new("fillet");
    let mut e = s.open_engine();
    let uuids = add_rect_segments(&mut e, 0.0, 0.0, 40.0, 30.0);
    let before_graphics = e.board().unwrap().graphics.clone();

    // Fillet only one selected corner (first two adjacent segments).
    let mut sel = HashSet::new();
    sel.insert(uuids[0].clone());
    sel.insert(uuids[1].clone());

    let radius = mm(3.0);
    let report = apply_op_to_engine(&mut e, CornerOp::Fillet { radius }, Some(&sel));
    assert_eq!(report.applied, 1);
    assert_eq!(report.skipped_short, 0);

    let edges = edge_graphics(&e);
    let arcs: Vec<_> = edges
        .iter()
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => Some((start, mid, end)),
            _ => None,
        })
        .collect();
    assert_eq!(arcs.len(), 1, "expected 1 fillet arc");

    let (start, mid, end) = arcs[0];
    let arc_c = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)).unwrap();
    assert!(
        (arc_c.r - radius as f64).abs() <= 1.0,
        "arc radius {} differs from {radius} by more than 1 nm",
        arc_c.r
    );

    // Tangency exact to 1 nm: centre at (40 - 3, 0 + 3) = (37, 3) mm,
    // perpendicular distance to top edge (y=0) and right edge (x=40) equals radius within 1 nm.
    assert!((arc_c.c.y - radius as f64).abs() <= 1.0);
    assert!(((mm(40.0) as f64 - arc_c.c.x) - radius as f64).abs() <= 1.0);

    // Too-short corner is skipped and reported.
    let too_big = mm(50.0);
    let report_short = apply_op_to_engine(&mut e, CornerOp::Fillet { radius: too_big }, None);
    assert!(report_short.skipped_short > 0);
    assert_eq!(report_short.applied, 0);

    // Undo restores the exact original segments, not approximations.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().graphics, before_graphics);
}

// req: REQ_BRD_009
#[test]
fn req_brd_009_chamfer_cuts_both_edges_by_distance() {
    let s = Scratch::new("chamfer");
    let mut e = s.open_engine();
    let uuids = add_rect_segments(&mut e, 0.0, 0.0, 40.0, 30.0);
    let before_graphics = e.board().unwrap().graphics.clone();

    // Chamfer only the corner between seg 0 (top) and seg 1 (right) at (40, 0).
    let mut sel = HashSet::new();
    sel.insert(uuids[0].clone());
    sel.insert(uuids[1].clone());

    let dist = mm(4.0);
    let report = apply_op_to_engine(&mut e, CornerOp::Chamfer { distance: dist }, Some(&sel));
    assert_eq!(report.applied, 1);
    assert_eq!(report.skipped_short, 0);

    let edges = edge_graphics(&e);
    assert_eq!(edges.len(), 5, "4 segments + 1 chamfer segment = 5");

    // Verify the chamfer segment connects (36, 0) mm and (40, 4) mm within 1 nm.
    let p_top = Point { x: mm(36.0), y: mm(0.0) };
    let p_right = Point { x: mm(40.0), y: mm(4.0) };
    let has_chamfer = edges.iter().any(|g| match g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            (a == p_top && b == p_right) || (a == p_right && b == p_top)
        }
        _ => false,
    });
    assert!(has_chamfer, "expected chamfer segment between (36,0) and (40,4) mm");

    // Too-short corner is skipped and reported.
    let report_short = apply_op_to_engine(&mut e, CornerOp::Chamfer { distance: mm(50.0) }, None);
    assert!(report_short.skipped_short > 0);
    assert_eq!(report_short.applied, 0);

    // Undo restores the exact original segments.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().graphics, before_graphics);
}

// req: REQ_BRD_010
#[test]
fn req_brd_010_dogbone_added_to_internal_slot_corners_only() {
    let s = Scratch::new("dogbone");
    let mut e = s.open_engine();
    // Outer board 0..60 x 0..40 mm (4 external convex corners).
    add_rect_segments(&mut e, 0.0, 0.0, 60.0, 40.0);
    // Internal routed slot 20..30 x 15..25 mm (4 internal corners).
    add_rect_segments(&mut e, 20.0, 15.0, 30.0, 25.0);
    let before_graphics = e.board().unwrap().graphics.clone();

    let tool_d = mm(2.0);
    let report = apply_op_to_engine(&mut e, CornerOp::Dogbone { tool_diameter: tool_d }, None);
    assert_eq!(report.applied, 4, "only the 4 internal slot corners should get dog-bones");

    let edges = edge_graphics(&e);
    let arcs: Vec<_> = edges
        .iter()
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => Some((start, mid, end)),
            _ => None,
        })
        .collect();
    assert_eq!(arcs.len(), 4);

    let expected_r = tool_d as f64 / 2.0;
    for (start, mid, end) in arcs {
        let arc_c = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)).unwrap();
        assert!(
            (arc_c.r - expected_r).abs() <= 1.0,
            "dog-bone arc radius {} differs from {expected_r}",
            arc_c.r
        );
        // Every dog-bone arc must be on the internal slot (x in [18, 32], y in [13, 27] mm),
        // never on the outer board corners.
        assert!(mid.x >= mm(19.0) && mid.x <= mm(31.0));
        assert!(mid.y >= mm(14.0) && mid.y <= mm(26.0));
    }

    // Undo restores the exact original segments.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().graphics, before_graphics);
}

#[test]
fn contour_stays_closed_after_each() {
    let s = Scratch::new("closed");
    let mut e = s.open_engine();
    // Outer board 0..80 x 0..60 mm + internal slot 20..40 x 20..35 mm.
    add_rect_segments(&mut e, 0.0, 0.0, 80.0, 60.0);
    add_rect_segments(&mut e, 20.0, 20.0, 40.0, 35.0);

    // 1. Fillet all corners by 2 mm.
    let r1 = apply_op_to_engine(&mut e, CornerOp::Fillet { radius: mm(2.0) }, None);
    assert_eq!(r1.applied, 8);
    let o1 = chain(e.board().unwrap());
    assert!(o1.defects.is_empty(), "defects after fillet: {:?}", o1.defects);
    assert_eq!(o1.bodies.len(), 1);
    assert_eq!(o1.bodies[0].holes.len(), 1);

    // 2. Undo and chamfer all corners by 2 mm.
    e.undo().unwrap();
    let r2 = apply_op_to_engine(&mut e, CornerOp::Chamfer { distance: mm(2.0) }, None);
    assert_eq!(r2.applied, 8);
    let o2 = chain(e.board().unwrap());
    assert!(o2.defects.is_empty(), "defects after chamfer: {:?}", o2.defects);
    assert_eq!(o2.bodies.len(), 1);
    assert_eq!(o2.bodies[0].holes.len(), 1);

    // 3. Undo and dog-bone internal slot corners with 2 mm tool diameter.
    e.undo().unwrap();
    let r3 = apply_op_to_engine(&mut e, CornerOp::Dogbone { tool_diameter: mm(2.0) }, None);
    assert_eq!(r3.applied, 4);
    let o3 = chain(e.board().unwrap());
    assert!(o3.defects.is_empty(), "defects after dog-bone: {:?}", o3.defects);
    assert_eq!(o3.bodies.len(), 1);
    assert_eq!(o3.bodies[0].holes.len(), 1);
}
