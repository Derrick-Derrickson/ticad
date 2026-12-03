//! T2.466: Split planes (`plane.split`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_engine::{Engine, Outline};
use ticad_geom::prim::P;
use ticad_model::board::{DrillInfo, UnusedLayers, Via};
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_split_plane_{}_{}_{}",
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

fn new_4layer_board(tag: &str, w: f64, h: f64) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        4,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: w, y1: h, r: 0.0 }),
    )
    .unwrap();
    // Register nets on the board via vias outside the plane layer or on F.Cu/B.Cu.
    add_via_on_net(&mut e, 2.0, 2.0, "GND");
    add_via_on_net(&mut e, w - 2.0, 2.0, "+3V3");
    add_via_on_net(&mut e, w - 2.0, h - 2.0, "+5V");
    (dir, e)
}

/// Minimum X or Y gap between two filled polygon rings (axis-aligned / general segment distance).
fn min_poly_gap_nm(a: &[Point], b: &[Point]) -> f64 {
    let mut min_d = f64::INFINITY;
    for i in 0..a.len() {
        let a0 = P::from(a[i]);
        let a1 = P::from(a[(i + 1) % a.len()]);
        for j in 0..b.len() {
            let b0 = P::from(b[j]);
            let b1 = P::from(b[(j + 1) % b.len()]);
            let d = ticad_geom::prim::seg_seg(a0, a1, b0, b1);
            if d < min_d {
                min_d = d;
            }
        }
    }
    min_d
}

// req: REQ_RTE_133
#[test]
fn req_rte_133_plane_split_into_regions_of_different_nets_separated_by_gap() {
    let (_dir, mut e) = new_4layer_board("split_basic", 40.0, 20.0);
    // Draw a vertical split line at x = 20 mm across the 40x20 mm board.
    e.draw_line("Dwgs.User", (20.0, 0.0), (20.0, 20.0), None).unwrap();
    let line_uuid = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();

    let gap = mm_f64(0.6); // 0.6 mm = 600_000 nm
    let msg = e
        .split_plane(
            "In1.Cu",
            gap,
            &[line_uuid],
            &["GND".into(), "+3V3".into()],
        )
        .unwrap();
    assert!(msg.contains("2"), "expected 2 zones created, got: {msg}");

    let b = e.board().unwrap();
    let in1 = LayerId::from_name("In1.Cu").unwrap();
    let zones: Vec<_> = b
        .zones
        .iter()
        .filter(|z| z.keepout.is_none() && z.layers.contains(in1))
        .collect();
    assert_eq!(zones.len(), 2, "expected 2 positive copper zones on In1.Cu");

    let gnd_id = b.net("GND").unwrap();
    let v33_id = b.net("+3V3").unwrap();
    let z_gnd = zones.iter().find(|z| z.net == gnd_id).expect("GND zone");
    let z_v33 = zones.iter().find(|z| z.net == v33_id).expect("+3V3 zone");

    assert!(!z_gnd.fills.is_empty(), "GND zone must be filled");
    assert!(!z_v33.fills.is_empty(), "+3V3 zone must be filled");

    // Measure the actual gap between the two filled regions.
    let fill_gnd = &z_gnd.fills[0].1;
    let fill_v33 = &z_v33.fills[0].1;
    let measured_gap = min_poly_gap_nm(fill_gnd, fill_v33);
    let expected_gap = gap as f64;
    assert!(
        (measured_gap - expected_gap).abs() <= 5_000.0,
        "measured gap {measured_gap} nm should match requested {expected_gap} nm within 5 um"
    );
}

#[test]
fn moving_split_line_regenerates_zones() {
    let (_dir, mut e) = new_4layer_board("split_move", 40.0, 20.0);
    e.draw_line("Dwgs.User", (15.0, 0.0), (15.0, 20.0), None).unwrap();
    let line_uuid = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();

    let gap = mm_f64(0.5);
    e.split_plane(
        "In1.Cu",
        gap,
        std::slice::from_ref(&line_uuid),
        &["GND".into(), "+3V3".into()],
    )
    .unwrap();

    let in1 = LayerId::from_name("In1.Cu").unwrap();
    let max_x_of = |e: &Engine, net_name: &str| -> i64 {
        let b = e.board().unwrap();
        let net = b.net(net_name).unwrap();
        let z = b
            .zones
            .iter()
            .find(|z| z.keepout.is_none() && z.layers.contains(in1) && z.net == net)
            .unwrap();
        z.outline.iter().flatten().map(|p| p.x).max().unwrap()
    };

    let before_max_x = max_x_of(&e, "GND");
    // Left zone ends at 15.0 - 0.25 = 14.75 mm.
    assert!(
        (before_max_x - mm_f64(14.75)).abs() <= 1_000,
        "before move: expected max_x ~14.75 mm, got {before_max_x}"
    );

    // Move the split line +10 mm in X (from x=15 to x=25).
    let mut moved_graphic = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .find(|g| g.uuid == line_uuid)
        .unwrap()
        .clone();
    if let ticad_model::board::GraphicGeom::Simple(ticad_model::board::Shape::Segment { a, b }) =
        &mut moved_graphic.geom
    {
        a.x += mm_f64(10.0);
        b.x += mm_f64(10.0);
    } else {
        panic!("expected Segment graphic");
    }
    e.apply(vec![Op::Replace(Item::Graphic(moved_graphic))])
        .unwrap();

    let after_max_x = max_x_of(&e, "GND");
    // Left zone should now end at 25.0 - 0.25 = 24.75 mm.
    assert!(
        (after_max_x - mm_f64(24.75)).abs() <= 1_000,
        "after move: expected max_x ~24.75 mm, got {after_max_x}"
    );

    // Both zones should still be filled and separated by the gap.
    let b = e.board().unwrap();
    let gnd_id = b.net("GND").unwrap();
    let v33_id = b.net("+3V3").unwrap();
    let z_gnd = b.zones.iter().find(|z| z.layers.contains(in1) && z.net == gnd_id).unwrap();
    let z_v33 = b.zones.iter().find(|z| z.layers.contains(in1) && z.net == v33_id).unwrap();
    assert!(!z_gnd.fills.is_empty());
    assert!(!z_v33.fills.is_empty());

    // Undo restores both the line position and the original zones in one step.
    assert_eq!(e.undo().unwrap(), "undone");
    let undone_max_x = max_x_of(&e, "GND");
    assert!(
        (undone_max_x - mm_f64(14.75)).abs() <= 1_000,
        "after undo: expected max_x ~14.75 mm, got {undone_max_x}"
    );
}

#[test]
fn unassigned_region_is_reported_and_not_silently_filled() {
    let (_dir, mut e) = new_4layer_board("split_unassigned", 40.0, 20.0);
    // Two vertical lines create 3 regions, but only 2 nets are assigned.
    e.draw_line("Dwgs.User", (10.0, 0.0), (10.0, 20.0), None).unwrap();
    let l1 = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();
    e.draw_line("Dwgs.User", (30.0, 0.0), (30.0, 20.0), None).unwrap();
    let l2 = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();

    let msg = e
        .split_plane(
            "In1.Cu",
            mm_f64(0.5),
            &[l1, l2],
            &["GND".into(), "+3V3".into()],
        )
        .unwrap();

    assert!(
        msg.to_lowercase().contains("unassigned") || msg.to_lowercase().contains("no net"),
        "reply must report the unassigned region: {msg}"
    );

    let b = e.board().unwrap();
    let in1 = LayerId::from_name("In1.Cu").unwrap();
    let zones: Vec<_> = b
        .zones
        .iter()
        .filter(|z| z.keepout.is_none() && z.layers.contains(in1))
        .collect();
    // Only the 2 assigned regions become zones; the 3rd region is NOT silently filled.
    assert_eq!(zones.len(), 2, "unassigned region must not become a zone");
}

fn move_segment_x(e: &mut Engine, line_uuid: &str, dx_mm: f64) {
    let mut moved_graphic = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .find(|g| g.uuid == line_uuid)
        .unwrap()
        .clone();
    if let ticad_model::board::GraphicGeom::Simple(ticad_model::board::Shape::Segment { a, b }) =
        &mut moved_graphic.geom
    {
        a.x += mm_f64(dx_mm);
        b.x += mm_f64(dx_mm);
    } else {
        panic!("expected Segment graphic");
    }
    e.apply(vec![Op::Replace(Item::Graphic(moved_graphic))])
        .unwrap();
}

fn zone_max_x(e: &Engine, layer: LayerId, net_name: &str) -> i64 {
    let b = e.board().unwrap();
    let net = b.net(net_name).unwrap();
    let z = b
        .zones
        .iter()
        .find(|z| z.keepout.is_none() && z.layers.contains(layer) && z.net == net)
        .unwrap();
    z.outline.iter().flatten().map(|p| p.x).max().unwrap()
}

#[test]
fn deleting_split_line_succeeds_and_keeps_zones() {
    let (_dir, mut e) = new_4layer_board("split_delete_line", 40.0, 20.0);
    e.draw_line("Dwgs.User", (15.0, 0.0), (15.0, 20.0), None).unwrap();
    let line_uuid = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();

    e.split_plane(
        "In1.Cu",
        mm_f64(0.5),
        std::slice::from_ref(&line_uuid),
        &["GND".into(), "+3V3".into()],
    )
    .unwrap();

    // Deleting the split line must succeed even though split zones exist.
    e.apply(vec![Op::Remove(ItemRef::new(ItemKind::Graphic, line_uuid.clone()))])
        .unwrap();
    let b = e.board().unwrap();
    assert!(!b.graphics.iter().any(|g| g.uuid == line_uuid));
    let in1 = LayerId::from_name("In1.Cu").unwrap();
    assert_eq!(
        b.zones.iter().filter(|z| z.keepout.is_none() && z.layers.contains(in1)).count(),
        2,
        "existing zones must remain (stale) when split line is deleted"
    );

    // Undoing the delete restores the split line, and moving it regenerates again.
    assert_eq!(e.undo().unwrap(), "undone");
    move_segment_x(&mut e, &line_uuid, 10.0);
    assert!(
        (zone_max_x(&e, in1, "GND") - mm_f64(24.75)).abs() <= 1_000,
        "after undo of delete + move, zones must regenerate"
    );
}

#[test]
fn undo_after_regeneration_followed_by_second_move() {
    let (_dir, mut e) = new_4layer_board("split_undo_second_move", 40.0, 20.0);
    e.draw_line("Dwgs.User", (15.0, 0.0), (15.0, 20.0), None).unwrap();
    let line_uuid = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();

    e.split_plane(
        "In1.Cu",
        mm_f64(0.5),
        std::slice::from_ref(&line_uuid),
        &["GND".into(), "+3V3".into()],
    )
    .unwrap();

    let in1 = LayerId::from_name("In1.Cu").unwrap();
    assert!((zone_max_x(&e, in1, "GND") - mm_f64(14.75)).abs() <= 1_000);

    // First move: x=15 -> x=25.
    move_segment_x(&mut e, &line_uuid, 10.0);
    assert!((zone_max_x(&e, in1, "GND") - mm_f64(24.75)).abs() <= 1_000);

    // Undo restores Z1 zones and the generated object's member list.
    assert_eq!(e.undo().unwrap(), "undone");
    assert!((zone_max_x(&e, in1, "GND") - mm_f64(14.75)).abs() <= 1_000);

    // Second move: x=15 -> x=30 must still regenerate.
    move_segment_x(&mut e, &line_uuid, 15.0);
    assert!(
        (zone_max_x(&e, in1, "GND") - mm_f64(29.75)).abs() <= 1_000,
        "second move after undo must regenerate zones"
    );
}

#[test]
fn reopening_board_preserves_split_plane_regeneration() {
    let (dir, mut e) = new_4layer_board("split_reopen", 40.0, 20.0);
    let path = dir.0.join("board.kicad_pcb");
    e.draw_line("Dwgs.User", (15.0, 0.0), (15.0, 20.0), None).unwrap();
    let line_uuid = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();

    e.split_plane(
        "In1.Cu",
        mm_f64(0.5),
        std::slice::from_ref(&line_uuid),
        &["GND".into(), "+3V3".into()],
    )
    .unwrap();
    e.save(None).unwrap();

    // Open the saved board in a brand new Engine.
    let mut e2 = Engine::new();
    e2.open(&path).unwrap();
    let in1 = LayerId::from_name("In1.Cu").unwrap();
    assert!((zone_max_x(&e2, in1, "GND") - mm_f64(14.75)).abs() <= 1_000);

    // Moving the split line in the reopened engine must regenerate the zones.
    move_segment_x(&mut e2, &line_uuid, 10.0);
    assert!(
        (zone_max_x(&e2, in1, "GND") - mm_f64(24.75)).abs() <= 1_000,
        "reopened board must regenerate split plane when line moves"
    );
}

#[test]
fn editing_edge_cuts_open_outline_does_not_abort() {
    let (_dir, mut e) = new_4layer_board("split_edge_cuts_open", 40.0, 20.0);
    e.draw_line("Dwgs.User", (20.0, 0.0), (20.0, 20.0), None).unwrap();
    let line_uuid = e.board().unwrap().graphics.iter().last().unwrap().uuid.clone();

    e.split_plane(
        "In1.Cu",
        mm_f64(0.5),
        std::slice::from_ref(&line_uuid),
        &["GND".into(), "+3V3".into()],
    )
    .unwrap();

    // Delete one Edge.Cuts segment (leaving the outline open).
    let edge_uuid = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .find(|g| g.layer == LayerId::EDGE_CUTS)
        .unwrap()
        .uuid
        .clone();
    e.apply(vec![Op::Remove(ItemRef::new(ItemKind::Graphic, edge_uuid))])
        .unwrap();

    let in1 = LayerId::from_name("In1.Cu").unwrap();
    assert_eq!(
        e.board()
            .unwrap()
            .zones
            .iter()
            .filter(|z| z.keepout.is_none() && z.layers.contains(in1))
            .count(),
        2,
        "zones must remain stale while Edge.Cuts outline is open"
    );
}
