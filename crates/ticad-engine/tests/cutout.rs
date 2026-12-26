//! T2.427: Internal cut-outs (`outline.cutout`) and routed slots (`outline.slot`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::cutout::CutoutShape;
use ticad_engine::{Engine, Outline};
use ticad_fab::drill::table::{DrillTable, HoleShape};
use ticad_fab::outputs::{render_output, Kind, OutputSpec, Quote};
use ticad_geom::contour::chain;
use ticad_geom::poly::{contains, Polys};
use ticad_geom::prim::P;
use ticad_model::board::{PadKind, PadShape, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_cutout_{}_{}_{}",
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

fn add_copper_zone(e: &mut Engine, w: f64, h: f64, layers: LayerSet) {
    let z = Zone {
        net: NetId::NONE,
        layers,
        name: "pour".into(),
        priority: 0,
        outline: vec![vec![
            Point::mm(0.0, 0.0),
            Point::mm(w, 0.0),
            Point::mm(w, h),
            Point::mm(0.0, h),
        ]],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 250_000,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: ticad_core::new_uuid(),
    };
    e.apply(vec![Op::Add(Item::Zone(z))]).unwrap();
}

// req: REQ_BRD_006
#[test]
fn req_brd_006_arbitrary_cutout_is_hole_in_body() {
    let (dir, mut e) = new_rect_board("req_brd_006", 80.0, 60.0);

    // Add a full-board copper zone on F.Cu.
    add_copper_zone(&mut e, 80.0, 60.0, LayerSet::single(LayerId::F_CU));

    // Add an arbitrary L-shaped internal cut-out inside the 80 x 60 mm body.
    let l_poly = vec![
        (20.0, 20.0),
        (45.0, 20.0),
        (45.0, 30.0),
        (30.0, 30.0),
        (30.0, 45.0),
        (20.0, 45.0),
    ];
    e.add_cutout(CutoutShape::Poly(l_poly)).unwrap();

    // Contour chaining must see 1 body with 1 hole.
    let outline = chain(e.board().unwrap());
    assert!(outline.defects.is_empty(), "unexpected outline defects: {:?}", outline.defects);
    assert_eq!(outline.bodies.len(), 1, "expected 1 board body");
    assert_eq!(outline.bodies[0].holes.len(), 1, "expected 1 hole in body");

    // Zone fill must avoid the cutout at edge clearance (at least 0.3 mm).
    let edge_clear_mm = (e.board().unwrap().rules.min_copper_edge_clearance as f64) / 1e6;
    assert!(edge_clear_mm > 0.0, "expected positive edge clearance");
    e.fill_zones().unwrap();

    let b = e.board().unwrap();
    assert!(!b.zones.is_empty() && !b.zones[0].fills.is_empty(), "zone must have fills");

    // Sample points inside the L-cutout and within edge_clearance of its boundary must not be covered by zone fill.
    let fill_polys = {
        let mut p = Polys::new();
        for (_, ring) in b.zones[0].fills.iter() {
            let pts: Vec<P> = ring.iter().map(|pt| P::from(*pt)).collect();
            p.push_ring(&pts);
        }
        p
    };
    let interior_pts = [(25.0, 25.0), (40.0, 25.0), (25.0, 40.0)];
    for (x, y) in interior_pts {
        assert!(
            !contains(&fill_polys, P::from(Point::mm(x, y))),
            "zone fill must not cover interior of cutout at ({x}, {y})"
        );
    }
    // A point at 0.9 * min_copper_edge_clearance outside the cutout's left edge (x = 20.0) must be cleared.
    let near_cutout = P::from(Point::mm(20.0 - 0.9 * edge_clear_mm, 25.0));
    assert!(
        !contains(&fill_polys, near_cutout),
        "zone fill must avoid cutout by edge clearance ({edge_clear_mm} mm)"
    );
    // Far from the cutout inside the board must be filled.
    assert!(
        contains(&fill_polys, P::from(Point::mm(10.0, 10.0))),
        "zone fill must still fill board area away from cutout"
    );

    // DRC must be clean (no copper_edge_clearance violation).
    let idx = ticad_geom::CopperIndex::build(b);
    let viols = ticad_drc::run_with(b, &idx, &Default::default(), None);
    assert!(viols.is_empty(), "expected clean DRC after zone fill around cutout, got: {viols:?}");

    // Fabrication Edge_Cuts Gerber must be produced cleanly.
    let fab_dir = dir.0.join("fab");
    e.fab_export(&fab_dir).unwrap();
    assert!(
        std::fs::read_dir(&fab_dir)
            .unwrap()
            .filter_map(|r| r.ok())
            .any(|ent| ent.file_name().to_string_lossy().contains("Edge_Cuts")),
        "Edge_Cuts Gerber must be exported"
    );
}

// req: REQ_BRD_007
#[test]
fn req_brd_007_plated_and_unplated_slot_created_and_reloaded() {
    let (dir, mut e) = new_rect_board("req_brd_007", 80.0, 60.0);

    // Add a plated slot from (15, 20) to (25, 20) with width 2.0 mm.
    e.add_slot((15.0, 20.0), (25.0, 20.0), 2_000_000, true).unwrap();
    // Add an unplated slot from (40, 35) to (40, 45) with width 1.5 mm.
    e.add_slot((40.0, 35.0), (40.0, 45.0), 1_500_000, false).unwrap();

    // Add a full-board copper zone and fill it; zone fill and DRC must respect both slots.
    add_copper_zone(&mut e, 80.0, 60.0, LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU)));
    e.fill_zones().unwrap();
    assert!(!e.board().unwrap().zones[0].fills.is_empty(), "zone must have fills");

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let viols = ticad_drc::run_with(b, &idx, &Default::default(), None);
    assert!(viols.is_empty(), "expected clean DRC with plated & unplated slots, got: {viols:?}");

    // Verify fabrication drill table sees each slot exactly once with the right plating.
    let table = DrillTable::from_board(b, 0);
    let pth_slots: Vec<_> = table.tools().iter().filter(|t| t.plated && t.shape == HoleShape::Slot).collect();
    let npth_slots: Vec<_> = table.tools().iter().filter(|t| !t.plated && t.shape == HoleShape::Slot).collect();
    assert_eq!(pth_slots.len(), 1, "expected exactly 1 plated slot tool in drill table");
    assert_eq!(pth_slots[0].quantity, 1);
    assert_eq!(npth_slots.len(), 1, "expected exactly 1 unplated slot tool in drill table");
    assert_eq!(npth_slots[0].quantity, 1);
    assert_eq!(pth_slots[0].finished_size, 2_000_000);
    assert_eq!(npth_slots[0].finished_size, 1_500_000);

    // Slots must be excluded from pick-and-place and BOM outputs, and appear once each in drill files.
    let pos_csv = ticad_fab::position_csv(b);
    assert!(!pos_csv.contains("SLOT1") && !pos_csv.contains("SLOT2"), "position_csv must omit slots:\n{pos_csv}");

    let bom_spec = OutputSpec {
        file: "{board}-bom.csv".into(),
        kind: Kind::Bom,
        columns: vec![("Ref".into(), "{refs}".into()), ("Val".into(), "{value}".into())],
        group_by: vec![],
        skip: vec!["dnp".into(), "exclude_from_bom".into()],
        only: vec![],
        sort: None,
        separator: ",".into(),
        quote: Quote::Needed,
        refs_separator: ",".into(),
        name: None,
        origin: None,
    };
    let (_, bom_csv) = render_output(b, "board", &bom_spec).unwrap();
    assert!(!bom_csv.contains("SLOT1") && !bom_csv.contains("SLOT2"), "BOM must omit slots:\n{bom_csv}");

    let pth_drl = ticad_fab::excellon(b, true);
    let npth_drl = ticad_fab::excellon(b, false);
    assert_eq!(pth_drl.lines().filter(|l| l.contains("G85")).count(), 1, "PTH drill file must have 1 slot:\n{pth_drl}");
    assert_eq!(npth_drl.lines().filter(|l| l.contains("G85")).count(), 1, "NPTH drill file must have 1 slot:\n{npth_drl}");

    let fab_dir = dir.0.join("fab");
    e.fab_export(&fab_dir).unwrap();
    let exported_pos = std::fs::read_to_string(fab_dir.join("board-pos.csv")).unwrap();
    assert!(!exported_pos.contains("SLOT1") && !exported_pos.contains("SLOT2"), "exported pos.csv must omit slots");
    let exported_pth = std::fs::read_to_string(fab_dir.join("board-PTH.drl")).unwrap();
    let exported_npth = std::fs::read_to_string(fab_dir.join("board-NPTH.drl")).unwrap();
    assert_eq!(exported_pth.lines().filter(|l| l.contains("G85")).count(), 1);
    assert_eq!(exported_npth.lines().filter(|l| l.contains("G85")).count(), 1);

    // Save to KiCad .kicad_pcb and reload in a fresh Engine.
    let saved_path = dir.0.join("reloaded.kicad_pcb");
    e.save(Some(&saved_path)).unwrap();

    let mut e2 = Engine::new();
    e2.open(&saved_path).unwrap();
    let b2 = e2.board().unwrap();

    let pads: Vec<_> = b2.footprints.iter().flat_map(|f| f.pads.iter()).collect();
    let plated_pad = pads.iter().find(|p| p.kind == PadKind::ThruHole).expect("plated slot pad must survive reload");
    let unplated_pad = pads.iter().find(|p| p.kind == PadKind::NpThruHole).expect("unplated slot pad must survive reload");

    assert_eq!(plated_pad.shape, PadShape::Oval);
    assert!(plated_pad.is_plated());
    let pd = plated_pad.drill.as_ref().expect("plated slot must have drill");
    assert_eq!(pd.size, (12_000_000, 2_000_000));
    assert!(plated_pad.size.0 > pd.size.0 && plated_pad.size.1 > pd.size.1, "plated slot must have copper ring larger than drill");

    assert_eq!(unplated_pad.shape, PadShape::Oval);
    assert!(!unplated_pad.is_plated());
    let ud = unplated_pad.drill.as_ref().expect("unplated slot must have drill");
    assert_eq!(ud.size, (11_500_000, 1_500_000));

    // Drill table, position_csv and BOM after reload still exclude slots and keep 1 PTH + 1 NPTH slot.
    let table2 = DrillTable::from_board(b2, 0);
    assert_eq!(table2.tools().iter().filter(|t| t.plated && t.shape == HoleShape::Slot).map(|t| t.quantity).sum::<usize>(), 1);
    assert_eq!(table2.tools().iter().filter(|t| !t.plated && t.shape == HoleShape::Slot).map(|t| t.quantity).sum::<usize>(), 1);
    let pos_csv2 = ticad_fab::position_csv(b2);
    assert!(!pos_csv2.contains("SLOT1") && !pos_csv2.contains("SLOT2"));
    let (_, bom_csv2) = render_output(b2, "board", &bom_spec).unwrap();
    assert!(!bom_csv2.contains("SLOT1") && !bom_csv2.contains("SLOT2"));
}

#[test]
fn cutout_outside_every_body_reported() {
    let (_dir, mut e) = new_rect_board("outside_body", 80.0, 60.0);

    // Cutout completely outside the 80 x 60 mm body.
    let err = e
        .add_cutout(CutoutShape::Rect { x0: 100.0, y0: 10.0, x1: 110.0, y1: 20.0 })
        .expect_err("cutout outside body must fail");
    assert!(
        err.0.to_lowercase().contains("outside") || err.0.to_lowercase().contains("body"),
        "expected error mentioning outside/body, got: {}",
        err.0
    );

    // Board must remain unchanged (no extra Edge.Cuts graphic added).
    let outline = chain(e.board().unwrap());
    assert_eq!(outline.bodies.len(), 1);
    assert_eq!(outline.bodies[0].holes.len(), 0);

    // Cutout straddling the edge of the body must also fail.
    let err2 = e
        .add_cutout(CutoutShape::Circle { cx: 80.0, cy: 30.0, radius: 5.0 })
        .expect_err("cutout straddling body edge must fail");
    assert!(
        err2.0.to_lowercase().contains("outside") || err2.0.to_lowercase().contains("body"),
        "expected error mentioning outside/body, got: {}",
        err2.0
    );

    // Slot whose endpoints are inside the body but whose width crosses the edge must fail.
    let err3 = e
        .add_slot((10.0, 0.5), (30.0, 0.5), 2_000_000, false)
        .expect_err("slot whose width crosses board edge must fail");
    assert!(
        err3.0.to_lowercase().contains("outside") || err3.0.to_lowercase().contains("body"),
        "expected error mentioning outside/body, got: {}",
        err3.0
    );
}
