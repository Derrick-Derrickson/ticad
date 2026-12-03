//! T2.430: Vertex and edge editing for outlines, zones, rule areas, and graphic polygons
//! (`vertex.move`, `vertex.add`, `vertex.delete`, `edge.move`, `edge.to_arc`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_geom::contour::{chain, DefectKind};
use ticad_model::board::{DrillInfo, Graphic, GraphicGeom, Shape, UnusedLayers, Via};
use ticad_model::layer::LayerId;
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_vertex_{}_{}_{}",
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

fn new_rect_board(tag: &str, w: f64, h: f64) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: w, y1: h, r: 0.0 }),
    )
    .unwrap();
    (dir, e)
}

fn new_poly_board(tag: &str, pts: Vec<(f64, f64)>) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], Some(Outline::Poly(pts))).unwrap();
    (dir, e)
}

// req: REQ_BRD_004
#[test]
fn req_brd_004_outline_vertex_moved_added_deleted_edge_moved_and_segment_made_an_arc() {
    let (_dir, mut e) = new_poly_board(
        "outline_ops",
        vec![(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)],
    );

    // Move vertex 1 from (20, 0) to (25, 2).
    e.vertex_move("outline", 1, (25.0, 2.0)).unwrap();
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after vertex.move: {:?}", outline.defects);
    assert_eq!(outline.bodies.len(), 1);
    assert_eq!(outline.bodies[0].outer.len(), 4);

    // Add a vertex on edge 0 (between v0=(0,0) and v1=(25,2)) at (10, -3).
    e.vertex_add("outline", 0, (10.0, -3.0)).unwrap();
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after vertex.add: {:?}", outline.defects);
    assert_eq!(outline.bodies[0].outer.len(), 5);

    // Delete vertex 1 ((10, -3)), restoring 4 vertices.
    e.vertex_delete("outline", 1).unwrap();
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after vertex.delete: {:?}", outline.defects);
    assert_eq!(outline.bodies[0].outer.len(), 4);

    // Move edge 2 (between v2=(20,10) and v3=(0,10)) by (0, 5) -> y = 15.
    e.edge_move("outline", 2, (0.0, 5.0)).unwrap();
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after edge.move: {:?}", outline.defects);
    assert!(
        outline.bodies[0].outer.iter().any(|p| (p.y - 15_000_000.0).abs() < 10_000.0),
        "expected moved edge at y=15mm"
    );

    // Convert edge 0 into a circular arc with 2.0 mm sagitta height.
    e.edge_to_arc("outline", 0, 2_000_000).unwrap();
    let has_arc = e.board().unwrap().graphics.iter().any(|g| {
        g.layer == LayerId::EDGE_CUTS && matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. }))
    });
    assert!(has_arc, "expected Edge.Cuts arc after edge.to_arc");
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after edge.to_arc: {:?}", outline.defects);
}

// req: REQ_RTE_126
#[test]
fn req_rte_126_zone_outline_edited_vertex_by_vertex() {
    let (_dir, mut e) = new_rect_board("zone_vertex", 40.0, 40.0);
    let via_uuid = ticad_core::new_uuid();
    let via = Via {
        pos: Point::mm(15.0, 15.0),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: via_uuid.clone(),
        drill_info: DrillInfo::default(),
    };
    e.apply(vec![
        Op::AddVia(via),
        Op::SetNet { uuid: via_uuid, net: "GND".into() },
    ])
    .unwrap();
    let zs = ZoneSettings { name: Some("gnd_zone".into()), ..Default::default() };
    e.add_zone(
        Some("GND"),
        &["F.Cu".to_string()],
        Some(Outline::Rect { x0: 5.0, y0: 5.0, x1: 25.0, y1: 25.0, r: 0.0 }),
        &zs,
    )
    .unwrap();

    let zone_uuid = e.board().unwrap().zones[0].uuid.clone();
    assert!(e.stale_zones().unwrap().is_empty(), "newly filled zone should not be stale");

    // Move vertex 1 from (25, 5) to (30, 5).
    e.vertex_move(&zone_uuid, 1, (30.0, 5.0)).unwrap();
    let z = &e.board().unwrap().zones[0];
    assert_eq!(z.outline[0][1], Point::mm(30.0, 5.0));
    assert!(
        e.stale_zones().unwrap().contains(&zone_uuid),
        "zone must be marked out of date after vertex edit"
    );

    // Add a vertex on edge 1 (between (30,5) and (25,25)) at (32, 15).
    e.vertex_add(&zone_uuid, 1, (32.0, 15.0)).unwrap();
    let z = &e.board().unwrap().zones[0];
    assert_eq!(z.outline[0].len(), 5);
    assert_eq!(z.outline[0][2], Point::mm(32.0, 15.0));

    // Delete vertex 2 ((32, 15)).
    e.vertex_delete(&zone_uuid, 2).unwrap();
    let z = &e.board().unwrap().zones[0];
    assert_eq!(z.outline[0].len(), 4);

    // Move edge 2 by (0, 3).
    e.edge_move(&zone_uuid, 2, (0.0, 3.0)).unwrap();
    let z = &e.board().unwrap().zones[0];
    assert_eq!(z.outline[0][2], Point::mm(25.0, 28.0));
    assert_eq!(z.outline[0][3], Point::mm(5.0, 28.0));

    // Convert edge 0 to an arc (approximated into zone outline points).
    e.edge_to_arc(&zone_uuid, 0, 2_000_000).unwrap();
    let z = &e.board().unwrap().zones[0];
    assert!(z.outline[0].len() > 4, "zone outline should gain sampled arc vertices");
    assert!(e.stale_zones().unwrap().contains(&zone_uuid));
}

#[test]
fn delete_refused_below_three_vertices() {
    let (_dir, mut e) = new_poly_board("min_verts", vec![(0.0, 0.0), (10.0, 0.0), (5.0, 10.0)]);
    let err = e.vertex_delete("outline", 0).unwrap_err();
    assert!(
        err.0.to_lowercase().contains("3") || err.0.to_lowercase().contains("three"),
        "expected refusal mentioning 3 vertices, got: {}",
        err.0
    );

    // Also test on a 3-vertex graphic polygon.
    let g_uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Poly(vec![
            Point::mm(0.0, 0.0),
            Point::mm(5.0, 0.0),
            Point::mm(0.0, 5.0),
        ]),
        layer: LayerId::DWGS_USER,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: g_uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    let err = e.vertex_delete(&g_uuid, 1).unwrap_err();
    assert!(
        err.0.to_lowercase().contains("3") || err.0.to_lowercase().contains("three"),
        "expected refusal mentioning 3 vertices, got: {}",
        err.0
    );
}

#[test]
fn self_intersecting_edit_is_allowed_and_reported_by_validation() {
    let (_dir, mut e) = new_poly_board(
        "self_intersect",
        vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
    );
    // Move vertex 2 across edge 0..1 to create a bow-tie self-intersection.
    e.vertex_move("outline", 2, (2.0, -5.0)).unwrap();
    let outline = chain(e.board().unwrap());
    assert!(
        outline.defects.iter().any(|d| d.kind == DefectKind::SelfIntersection),
        "expected SelfIntersection defect in validation, got: {:?}",
        outline.defects
    );
}

#[test]
fn rule_area_and_graphic_polygon_vertex_editing() {
    let (_dir, mut e) = new_rect_board("rule_area_poly", 30.0, 30.0);

    // Add a rule area (keepout zone).
    let ks = ZoneSettings {
        name: Some("keepout_area".into()),
        allow_tracks: Some(false),
        ..Default::default()
    };
    e.add_zone(
        None,
        &["F.Cu".to_string()],
        Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 10.0, y1: 10.0, r: 0.0 }),
        &ks,
    )
    .unwrap();
    let area_uuid = e.board().unwrap().zones[0].uuid.clone();
    e.vertex_move(&area_uuid, 0, (1.0, 1.0)).unwrap();
    assert_eq!(e.board().unwrap().zones[0].outline[0][0], Point::mm(1.0, 1.0));

    // Add a graphic polygon on Dwgs.User.
    let g_uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Poly(vec![
            Point::mm(0.0, 0.0),
            Point::mm(4.0, 0.0),
            Point::mm(4.0, 4.0),
            Point::mm(0.0, 4.0),
        ]),
        layer: LayerId::DWGS_USER,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: g_uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    e.edge_move(&g_uuid, 1, (2.0, 0.0)).unwrap();
    if let GraphicGeom::Poly(pts) = &e.board().unwrap().graphics.iter().find(|g| g.uuid == g_uuid).unwrap().geom {
        assert_eq!(pts[1], Point::mm(6.0, 0.0));
        assert_eq!(pts[2], Point::mm(6.0, 4.0));
    } else {
        panic!("expected Poly graphic");
    }
}
