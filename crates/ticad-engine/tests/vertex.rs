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

fn chained_outline_vertices(e: &Engine) -> Vec<Point> {
    let board = e.board().unwrap();
    let segs: Vec<(Point, Point)> = board
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .filter_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => Some((*a, *b)),
            GraphicGeom::Simple(Shape::Arc { start, end, .. }) => Some((*start, *end)),
            _ => None,
        })
        .collect();
    assert!(!segs.is_empty(), "expected Edge.Cuts segments");
    let close = |p: Point, q: Point| (p.x - q.x).abs() < 10_000 && (p.y - q.y).abs() < 10_000;
    let mut used = vec![false; segs.len()];
    used[0] = true;
    let mut verts = vec![segs[0].0];
    let mut cur = segs[0].1;
    while !close(cur, verts[0]) {
        let next = (0..segs.len())
            .find(|&i| !used[i] && (close(cur, segs[i].0) || close(cur, segs[i].1)))
            .expect("broken Edge.Cuts chain");
        used[next] = true;
        verts.push(cur);
        cur = if close(cur, segs[next].0) { segs[next].1 } else { segs[next].0 };
    }
    verts
}

// req: REQ_BRD_004
#[test]
fn req_brd_004_outline_vertex_moved_added_deleted_edge_moved_and_segment_made_an_arc() {
    let (_dir, mut e) = new_poly_board(
        "outline_ops",
        vec![(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)],
    );

    // Move vertex 1 from (20, 0) to (25, 2).
    let reply = e.vertex_move("outline", 1, (25.0, 2.0)).unwrap();
    assert!(reply.contains("4 vertices"), "expected vertex count in reply: {reply}");
    assert_eq!(
        chained_outline_vertices(&e),
        vec![Point::mm(0.0, 0.0), Point::mm(25.0, 2.0), Point::mm(20.0, 10.0), Point::mm(0.0, 10.0)]
    );
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after vertex.move: {:?}", outline.defects);
    assert_eq!(outline.bodies.len(), 1);
    assert_eq!(outline.bodies[0].outer.len(), 4);

    // Add a vertex on edge 0 (between v0=(0,0) and v1=(25,2)) at (10, -3).
    let reply = e.vertex_add("outline", 0, (10.0, -3.0)).unwrap();
    assert!(reply.contains("5 vertices"), "expected vertex count in reply: {reply}");
    assert_eq!(
        chained_outline_vertices(&e),
        vec![
            Point::mm(0.0, 0.0),
            Point::mm(10.0, -3.0),
            Point::mm(25.0, 2.0),
            Point::mm(20.0, 10.0),
            Point::mm(0.0, 10.0),
        ]
    );
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after vertex.add: {:?}", outline.defects);
    assert_eq!(outline.bodies[0].outer.len(), 5);

    // Delete vertex 1 ((10, -3)), restoring 4 vertices in original order.
    let reply = e.vertex_delete("outline", 1).unwrap();
    assert!(reply.contains("4 vertices"), "expected vertex count in reply: {reply}");
    assert_eq!(
        chained_outline_vertices(&e),
        vec![Point::mm(0.0, 0.0), Point::mm(25.0, 2.0), Point::mm(20.0, 10.0), Point::mm(0.0, 10.0)]
    );
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after vertex.delete: {:?}", outline.defects);
    assert_eq!(outline.bodies[0].outer.len(), 4);

    // Move edge 2 (between v2=(20,10) and v3=(0,10)) by (0, 5) -> y = 15.
    e.edge_move("outline", 2, (0.0, 5.0)).unwrap();
    assert_eq!(
        chained_outline_vertices(&e),
        vec![Point::mm(0.0, 0.0), Point::mm(25.0, 2.0), Point::mm(20.0, 15.0), Point::mm(0.0, 15.0)]
    );
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after edge.move: {:?}", outline.defects);

    // Convert edge 0 ((0,0) -> (25,2)) into a circular arc with 2.0 mm sagitta height.
    e.edge_to_arc("outline", 0, 2_000_000).unwrap();
    let arc_geom = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) if g.layer == LayerId::EDGE_CUTS => {
                Some((*start, *mid, *end))
            }
            _ => None,
        })
        .expect("expected Edge.Cuts arc after edge.to_arc");
    assert_eq!(arc_geom.0, Point::mm(0.0, 0.0));
    assert_eq!(arc_geom.2, Point::mm(25.0, 2.0));
    let dx = 25_000_000.0_f64;
    let dy = 2_000_000.0_f64;
    let len = dx.hypot(dy);
    let expected_mx = 12_500_000.0 + (-dy / len) * 2_000_000.0;
    let expected_my = 1_000_000.0 + (dx / len) * 2_000_000.0;
    assert!((arc_geom.1.x as f64 - expected_mx).abs() <= 1.0, "unexpected arc mid.x: {}", arc_geom.1.x);
    assert!((arc_geom.1.y as f64 - expected_my).abs() <= 1.0, "unexpected arc mid.y: {}", arc_geom.1.y);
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

#[test]
fn rounded_rect_outline_vertex_add_splits_arc_and_delete_refuses_arc() {
    let dir = TempDir::new("rounded_rect");
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 20.0, y1: 10.0, r: 2.0 }),
    )
    .unwrap();

    // Rounded rect has 4 straight edges and 4 corner arcs.
    // Find the edge index of the first corner arc in the chained outline.
    let verts = chained_outline_vertices(&e);
    assert_eq!(verts.len(), 8);
    let (arc_edge, arc_mid) = {
        let board = e.board().unwrap();
        let mut found = None;
        for (idx, v) in verts.iter().enumerate() {
            let next_v = verts[(idx + 1) % verts.len()];
            for g in &board.graphics {
                if g.layer != LayerId::EDGE_CUTS {
                    continue;
                }
                if let GraphicGeom::Simple(Shape::Arc { start, mid, end }) = &g.geom
                    && ((*start == *v && *end == next_v) || (*end == *v && *start == next_v))
                {
                    found = Some((idx, *mid));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        found.expect("expected at least one corner arc")
    };

    // Refuse vertex.add outside the arc's angular span.
    let err = e.vertex_add("outline", arc_edge, (100.0, 100.0)).unwrap_err();
    assert!(err.0.contains("angular span"), "unexpected error: {}", err.0);

    // Split the corner arc at its midpoint: both halves must remain Shape::Arc.
    let mid_mm = (arc_mid.x as f64 / 1_000_000.0, arc_mid.y as f64 / 1_000_000.0);
    let reply = e.vertex_add("outline", arc_edge, mid_mm).unwrap();
    assert!(reply.contains("9 vertices"), "expected 9 vertices in reply: {reply}");
    let arc_count = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS && matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. })))
        .count();
    assert_eq!(arc_count, 5, "splitting an arc must produce two arcs (4 -> 5 total)");
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "defects after arc split: {:?}", outline.defects);

    // Deleting a vertex adjacent to an arc must be refused rather than silently flattening it.
    let err = e.vertex_delete("outline", arc_edge).unwrap_err();
    assert!(err.0.contains("arc"), "expected arc refusal, got: {}", err.0);
}

#[test]
fn edge_to_arc_zero_height_is_noop_on_straight_and_straightens_arc() {
    let (_dir, mut e) = new_rect_board("zero_arc", 20.0, 10.0);

    // Height 0 on a gr_rect Edge.Cuts outline must not rewrite it into segments.
    let reply = e.edge_to_arc("outline", 0, 0).unwrap();
    assert!(reply.contains("unchanged"), "expected unchanged reply: {reply}");
    assert_eq!(e.board().unwrap().graphics.len(), 1);
    assert!(matches!(
        e.board().unwrap().graphics[0].geom,
        GraphicGeom::Simple(Shape::Rect { .. })
    ));

    // Convert edge 0 to an arc, then straighten it back with height 0.
    e.edge_to_arc("outline", 0, 2_000_000).unwrap();
    assert_eq!(
        e.board()
            .unwrap()
            .graphics
            .iter()
            .filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. })))
            .count(),
        1
    );
    let reply = e.edge_to_arc("outline", 0, 0).unwrap();
    assert!(reply.contains("straightened"), "expected straightened reply: {reply}");
    assert_eq!(
        e.board()
            .unwrap()
            .graphics
            .iter()
            .filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. })))
            .count(),
        0
    );
}
