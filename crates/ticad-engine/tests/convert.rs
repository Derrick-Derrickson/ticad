//! T2.431: Conversion between graphics, zones and rule areas (`convert.to_zone`,
//! `convert.to_rule_area`, `convert.to_graphics`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::convert::ARC_APPROX_TOLERANCE_MM;
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_model::board::{DrillInfo, Graphic, GraphicGeom, Shape, UnusedLayers, Via};
use ticad_model::padstack::Padstack;
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_convert_{}_{}_{}",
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

fn add_via_on_net(e: &mut Engine, x: f64, y: f64, net: &str) {
    let uuid = ticad_core::new_uuid();
    let via = Via {
        pos: Point::mm(x, y),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: uuid.clone(),
        drill_info: DrillInfo::default(),
    };
    e.apply(vec![
        Op::AddVia(via),
        Op::SetNet { uuid, net: net.into() },
    ])
    .unwrap();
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

fn add_poly_graphic(e: &mut Engine, layer: LayerId, pts: &[(f64, f64)]) -> String {
    let uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Poly(pts.iter().map(|&(x, y)| Point::mm(x, y)).collect()),
        layer,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    uuid
}

fn add_circle_graphic(e: &mut Engine, layer: LayerId, cx: f64, cy: f64, r_mm: f64) -> String {
    let uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Simple(Shape::Circle {
            center: Point::mm(cx, cy),
            radius: mm_f64(r_mm),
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

fn add_seg_graphic(e: &mut Engine, layer: LayerId, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    let uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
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

fn add_arc_graphic(
    e: &mut Engine,
    layer: LayerId,
    start: (f64, f64),
    mid: (f64, f64),
    end: (f64, f64),
) -> String {
    let uuid = ticad_core::new_uuid();
    let g = Graphic {
        geom: GraphicGeom::Simple(Shape::Arc {
            start: Point::mm(start.0, start.1),
            mid: Point::mm(mid.0, mid.1),
            end: Point::mm(end.0, end.1),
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

// req: REQ_BRD_152
#[test]
fn req_brd_152_closed_graphics_become_rule_areas() {
    let (_dir, mut e) = new_rect_board("req_brd_152", 50.0, 40.0);
    let rect_uuid = add_rect_graphic(&mut e, LayerId::DWGS_USER, 5.0, 5.0, 20.0, 15.0);

    let settings = ZoneSettings::parse(&["tracks=no", "vias=no", "pour=no", "name=KO_1"]).unwrap();
    let msg = e
        .convert_to_rule_area(std::slice::from_ref(&rect_uuid), &["F.Cu".into()], &settings, false)
        .unwrap();
    assert!(msg.contains("rule area"), "expected rule area summary, got: {msg}");

    let b = e.board().unwrap();
    assert!(
        !b.graphics.iter().any(|g| g.uuid == rect_uuid),
        "source graphic should be deleted when keep_source=false"
    );
    assert_eq!(b.zones.len(), 1);
    let ko_zone = &b.zones[0];
    let ko = ko_zone.keepout.as_ref().expect("converted zone must be a rule area");
    assert!(ko.tracks);
    assert!(ko.vias);
    assert!(ko.copperpour);
    assert!(!ko.pads);
    assert!(!ko.footprints);
    assert_eq!(ko_zone.name, "KO_1");
    assert_eq!(ko_zone.outline.len(), 1);
    assert_eq!(ko_zone.outline[0].len(), 4);
}

// req: REQ_BRD_153
#[test]
fn req_brd_153_closed_graphics_become_zones() {
    let (_dir, mut e) = new_rect_board("req_brd_153", 50.0, 40.0);
    add_via_on_net(&mut e, 12.0, 12.0, "GND");
    let poly_uuid = add_poly_graphic(
        &mut e,
        LayerId::DWGS_USER,
        &[(5.0, 5.0), (25.0, 5.0), (25.0, 25.0), (5.0, 25.0)],
    );

    let msg = e
        .convert_to_zone(std::slice::from_ref(&poly_uuid), "GND", &["F.Cu".into()], false)
        .unwrap();
    assert!(msg.contains("zone"), "expected zone summary, got: {msg}");

    let b = e.board().unwrap();
    assert!(!b.graphics.iter().any(|g| g.uuid == poly_uuid));
    assert_eq!(b.zones.len(), 1);
    let z = &b.zones[0];
    assert!(z.keepout.is_none());
    assert_eq!(b.net_name(z.net), "GND");
    assert!(z.layers.contains(LayerId::F_CU));
    assert_eq!(z.outline[0].len(), 4);
}

// req: REQ_RTE_129
#[test]
fn req_rte_129_zone_created_from_selected_shapes_and_filled() {
    let (_dir, mut e) = new_rect_board("req_rte_129", 50.0, 40.0);
    add_via_on_net(&mut e, 15.0, 15.0, "GND");

    // Four separate line segments forming a closed 20x20 mm square around TP1.
    let s1 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 5.0, 5.0, 25.0, 5.0);
    let s2 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 25.0, 5.0, 25.0, 25.0);
    let s3 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 25.0, 25.0, 5.0, 25.0);
    let s4 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 5.0, 25.0, 5.0, 5.0);

    e.convert_to_zone(&[s1, s2, s3, s4], "GND", &["F.Cu".into()], false)
        .unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 1);
    let z = &b.zones[0];
    assert!(z.filled);
    assert!(
        !z.fills.is_empty(),
        "zone created from selected shapes must be filled at once"
    );
}

// req: REQ_BRD_154
#[test]
fn req_brd_154_zone_and_rule_area_back_to_graphics_with_same_outline() {
    let (_dir, mut e) = new_rect_board("req_brd_154", 60.0, 50.0);
    add_via_on_net(&mut e, 15.0, 15.0, "GND");

    let g_zone_src = add_poly_graphic(
        &mut e,
        LayerId::DWGS_USER,
        &[(5.0, 5.0), (25.0, 5.0), (25.0, 25.0), (5.0, 25.0)],
    );
    let g_area_src = add_rect_graphic(&mut e, LayerId::DWGS_USER, 30.0, 10.0, 50.0, 30.0);

    e.convert_to_zone(&[g_zone_src], "GND", &["F.Cu".into()], false)
        .unwrap();
    let settings = ZoneSettings::parse(&["tracks=no"]).unwrap();
    e.convert_to_rule_area(&[g_area_src], &["F.Cu".into()], &settings, false)
        .unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 2);
    let zone_uuid = b.zones[0].uuid.clone();
    let area_uuid = b.zones[1].uuid.clone();
    let expected_zone_ring = b.zones[0].outline[0].clone();
    let expected_area_ring = b.zones[1].outline[0].clone();

    e.convert_to_graphics(&[zone_uuid, area_uuid], "Cmts.User", false)
        .unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 0, "source zone and rule area should be removed");
    let cmts: Vec<&Graphic> = b
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::CMTS_USER)
        .collect();
    assert_eq!(cmts.len(), 2);
    assert_eq!(cmts[0].geom, GraphicGeom::Poly(expected_zone_ring));
    assert_eq!(cmts[1].geom, GraphicGeom::Poly(expected_area_ring));
}

#[test]
fn open_shape_refused_with_defect_position() {
    let (_dir, mut e) = new_rect_board("open_shape", 50.0, 40.0);
    add_via_on_net(&mut e, 15.0, 15.0, "GND");

    // Three segments leaving an open gap between (5, 25) and (5, 5).
    let s1 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 5.0, 5.0, 25.0, 5.0);
    let s2 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 25.0, 5.0, 25.0, 25.0);
    let s3 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 25.0, 25.0, 5.0, 25.0);

    let err = e
        .convert_to_zone(&[s1, s2, s3], "GND", &["F.Cu".into()], false)
        .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("open") && msg.contains("5.000"),
        "expected open shape error with defect position, got: {msg}"
    );
    assert_eq!(e.board().unwrap().zones.len(), 0);
}

#[test]
fn arc_chain_and_circle_approximated_with_tolerance() {
    let (_dir, mut e) = new_rect_board("arc_circle", 60.0, 60.0);
    let circle = add_circle_graphic(&mut e, LayerId::DWGS_USER, 15.0, 15.0, 5.0);

    let settings = ZoneSettings::parse(&["tracks=no"]).unwrap();
    let msg = e
        .convert_to_rule_area(&[circle], &["F.Cu".into()], &settings, false)
        .unwrap();
    assert!(
        msg.contains(&format!("{ARC_APPROX_TOLERANCE_MM:.2} mm")),
        "expected stated arc tolerance in reply, got: {msg}"
    );

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 1);
    let ring = &b.zones[0].outline[0];
    assert!(ring.len() >= 32, "circle should be sampled into >= 32 vertices");
    // Every vertex should lie on the 5 mm circle within 1 µm.
    for p in ring {
        let dx = p.x as f64 / 1e6 - 15.0;
        let dy = p.y as f64 / 1e6 - 15.0;
        let r = (dx * dx + dy * dy).sqrt();
        assert!((r - 5.0).abs() < 0.002, "vertex off circle: r={r}");
    }

    // Closed chain containing an arc + closing segment.
    let a1 = add_arc_graphic(&mut e, LayerId::DWGS_USER, (35.0, 15.0), (40.0, 20.0), (45.0, 15.0));
    let s1 = add_seg_graphic(&mut e, LayerId::DWGS_USER, 45.0, 15.0, 35.0, 15.0);
    let msg = e
        .convert_to_rule_area(&[a1, s1], &["F.Cu".into()], &settings, false)
        .unwrap();
    assert!(
        msg.contains(&format!("{ARC_APPROX_TOLERANCE_MM:.2} mm")),
        "expected stated arc tolerance in reply, got: {msg}"
    );
    assert_eq!(e.board().unwrap().zones.len(), 2);
}

#[test]
fn keep_source_option_preserves_or_deletes_and_undo_restores() {
    let (_dir, mut e) = new_rect_board("keep_source", 50.0, 40.0);
    let rect_uuid = add_rect_graphic(&mut e, LayerId::DWGS_USER, 5.0, 5.0, 20.0, 15.0);

    let settings = ZoneSettings::parse(&["tracks=no"]).unwrap();
    e.convert_to_rule_area(std::slice::from_ref(&rect_uuid), &["F.Cu".into()], &settings, true)
        .unwrap();
    let b = e.board().unwrap();
    assert!(b.graphics.iter().any(|g| g.uuid == rect_uuid), "source kept");
    assert_eq!(b.zones.len(), 1);

    // One undo step restores the board to before conversion.
    assert_eq!(e.undo().unwrap(), "undone");
    let b = e.board().unwrap();
    assert!(b.graphics.iter().any(|g| g.uuid == rect_uuid));
    assert_eq!(b.zones.len(), 0);
}
