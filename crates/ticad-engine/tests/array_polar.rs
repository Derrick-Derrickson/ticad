//! Acceptance and unit tests for `ticad_engine::array_polar` (T2.442, REQ_BRD_165, REQ_BRD_166).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::{new_uuid, Op};
use ticad_engine::array::ArrayMode;
use ticad_engine::array_polar::{polar_array, PolarArrayOptions};
use ticad_engine::{Engine, Outline};
use ticad_model::board::{NetId, Pad, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::group::Group;
use ticad_model::integrity::check_integrity;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_array_polar_{}_{}_{}",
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

fn new_board(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 150.0,
            y1: 150.0,
            r: 0.0,
        }),
    )
    .unwrap();
    (dir, e)
}

fn make_resistor(reference: &str, x_mm: f64, y_mm: f64) -> Footprint {
    let pos = Point::new(mm_f64(x_mm), mm_f64(y_mm));
    let pad = |num: &str, dx_mm: f64| Pad {
        number: num.into(),
        kind: PadKind::Smd,
        pos: Point::new(pos.x + mm_f64(dx_mm), pos.y),
        angle: 0.0,
        size: (mm_f64(1.0), mm_f64(1.2)),
        shape: PadShape::Rect,
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: new_uuid(),
    };
    Footprint {
        lib_id: "Resistor_SMD:R_0805".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("1", -1.0), pad("2", 1.0)],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}

// req: REQ_BRD_165
#[test]
fn req_brd_165_circular_array_duplicated_with_angle_step_count_and_start() {
    let (_dir, mut e) = new_board("dup");
    let r1 = make_resistor("R1", 60.0, 50.0);
    let r1_uuid = r1.uuid.clone();
    e.apply(vec![Op::Add(Item::Footprint(r1))]).unwrap();

    // 1) Duplicate 4 items around (50, 50) with step=90 deg, start=0 deg, rotate_items=true.
    let centre = Point::new(mm_f64(50.0), mm_f64(50.0));
    let opts = PolarArrayOptions {
        centre,
        step_deg: 90.0,
        count: 4,
        start_deg: 0.0,
        mode: ArrayMode::Duplicate,
        rotate_items: true,
    };
    let snap = e.snapshot().unwrap();
    let ops = polar_array(&snap, std::slice::from_ref(&r1_uuid), &opts).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    assert_eq!(snap.board.footprints.len(), 4);
    assert!(check_integrity(&snap.board).is_empty());

    let find_fp = |ref_name: &str| {
        snap.board
            .footprints
            .iter()
            .find(|f| f.reference == ref_name)
            .unwrap()
    };
    assert_eq!(find_fp("R1").pos, Point::new(mm_f64(60.0), mm_f64(50.0)));
    assert_eq!(find_fp("R1").angle, 0.0);
    assert_eq!(find_fp("R2").pos, Point::new(mm_f64(50.0), mm_f64(40.0)));
    assert_eq!(find_fp("R2").angle, 90.0);
    assert_eq!(find_fp("R3").pos, Point::new(mm_f64(40.0), mm_f64(50.0)));
    assert_eq!(find_fp("R3").angle, 180.0);
    assert_eq!(find_fp("R4").pos, Point::new(mm_f64(50.0), mm_f64(60.0)));
    assert_eq!(find_fp("R4").angle, -90.0);

    // Pads on R2 should also be rotated 90 deg around (50, 50).
    let r2 = find_fp("R2");
    assert_eq!(r2.pads[0].pos, Point::new(mm_f64(50.0), mm_f64(41.0)));
    assert_eq!(r2.pads[1].pos, Point::new(mm_f64(50.0), mm_f64(39.0)));

    // Single undo restores the original 1-footprint board.
    e.undo().unwrap();
    assert_eq!(e.snapshot().unwrap().board.footprints.len(), 1);

    // 2) Duplicate with non-zero start angle (start=45, step=90, count=3, rotate_items=false).
    let opts_start = PolarArrayOptions {
        centre,
        step_deg: 90.0,
        count: 3,
        start_deg: 45.0,
        mode: ArrayMode::Duplicate,
        rotate_items: false,
    };
    let snap = e.snapshot().unwrap();
    let ops = polar_array(&snap, std::slice::from_ref(&r1_uuid), &opts_start).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    assert_eq!(snap.board.footprints.len(), 4);
    for (ref_name, ang) in [("R2", 45.0_f64), ("R3", 135.0), ("R4", 225.0)] {
        let fp = snap
            .board
            .footprints
            .iter()
            .find(|f| f.reference == ref_name)
            .unwrap();
        let expected_pos = centre + Point::new(mm_f64(10.0), 0).rotated(ang);
        assert_eq!(fp.pos, expected_pos);
        // Orientation kept unchanged when rotate_items=false.
        assert_eq!(fp.angle, 0.0);
        assert_eq!(fp.pads[0].pos, fp.pos + Point::new(mm_f64(-1.0), 0));
    }
}

// req: REQ_BRD_166
#[test]
fn req_brd_166_selection_arranged_on_circle_with_and_without_item_rotation() {
    let (_dir, mut e) = new_board("arrange");
    let r1 = make_resistor("R1", 60.0, 50.0);
    let r2 = make_resistor("R2", 80.0, 80.0);
    let r3 = make_resistor("R3", 20.0, 30.0);
    let r4 = make_resistor("R4", 90.0, 20.0);
    let uuids = vec![
        r1.uuid.clone(),
        r2.uuid.clone(),
        r3.uuid.clone(),
        r4.uuid.clone(),
    ];
    e.apply(vec![
        Op::Add(Item::Footprint(r1)),
        Op::Add(Item::Footprint(r2)),
        Op::Add(Item::Footprint(r3)),
        Op::Add(Item::Footprint(r4)),
    ])
    .unwrap();

    let centre = Point::new(mm_f64(50.0), mm_f64(50.0));

    // 1) Arrange with rotate_items = true.
    let opts_rot = PolarArrayOptions {
        centre,
        step_deg: 90.0,
        count: 4,
        start_deg: 0.0,
        mode: ArrayMode::Arrange,
        rotate_items: true,
    };
    let snap = e.snapshot().unwrap();
    let ops = polar_array(&snap, &uuids, &opts_rot).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    assert_eq!(snap.board.footprints.len(), 4);
    let find_fp = |ref_name: &str| {
        snap.board
            .footprints
            .iter()
            .find(|f| f.reference == ref_name)
            .unwrap()
    };
    assert_eq!(find_fp("R1").pos, Point::new(mm_f64(60.0), mm_f64(50.0)));
    assert_eq!(find_fp("R1").angle, 0.0);
    assert_eq!(find_fp("R2").pos, Point::new(mm_f64(50.0), mm_f64(40.0)));
    assert_eq!(find_fp("R2").angle, 90.0);
    assert_eq!(find_fp("R3").pos, Point::new(mm_f64(40.0), mm_f64(50.0)));
    assert_eq!(find_fp("R3").angle, 180.0);
    assert_eq!(find_fp("R4").pos, Point::new(mm_f64(50.0), mm_f64(60.0)));
    assert_eq!(find_fp("R4").angle, -90.0);

    // Undo restores original positions and angles.
    e.undo().unwrap();
    let snap = e.snapshot().unwrap();
    assert_eq!(
        snap.board.footprints.iter().find(|f| f.reference == "R2").unwrap().pos,
        Point::new(mm_f64(80.0), mm_f64(80.0))
    );

    // 2) Arrange with rotate_items = false and start = 30, step = 60.
    let opts_keep = PolarArrayOptions {
        centre,
        step_deg: 60.0,
        count: 4,
        start_deg: 30.0,
        mode: ArrayMode::Arrange,
        rotate_items: false,
    };
    let ops = polar_array(&snap, &uuids, &opts_keep).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    for (idx, ref_name) in ["R1", "R2", "R3", "R4"].iter().enumerate() {
        let fp = snap
            .board
            .footprints
            .iter()
            .find(|f| f.reference == *ref_name)
            .unwrap();
        let ang = 30.0 + (idx as f64) * 60.0;
        let expected = centre + Point::new(mm_f64(10.0), 0).rotated(ang);
        assert_eq!(fp.pos, expected);
        assert_eq!(fp.angle, 0.0);
    }
    assert!(check_integrity(&snap.board).is_empty());
}

#[test]
fn full_circle_closes_exactly_and_groups_and_errors() {
    let (_dir, mut e) = new_board("circle_close");
    let r1 = make_resistor("R1", 60.0, 50.0);
    let r1_uuid = r1.uuid.clone();
    e.apply(vec![Op::Add(Item::Footprint(r1))]).unwrap();

    // Non-90-multiple full circle (7 steps around 360 deg, count=8 so index 7 is 360 deg).
    let centre = Point::new(mm_f64(50.0), mm_f64(50.0));
    let opts = PolarArrayOptions {
        centre,
        step_deg: 360.0 / 7.0,
        count: 8,
        start_deg: 0.0,
        mode: ArrayMode::Duplicate,
        rotate_items: true,
    };
    let snap = e.snapshot().unwrap();
    let ops = polar_array(&snap, std::slice::from_ref(&r1_uuid), &opts).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    assert_eq!(snap.board.footprints.len(), 8);
    let r8 = snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "R8")
        .unwrap();
    assert_eq!(r8.pos, Point::new(mm_f64(60.0), mm_f64(50.0)));
    assert_eq!(r8.angle, 0.0);

    // Group in arrange mode.
    e.undo().unwrap();
    let r2 = make_resistor("R2", 62.0, 50.0);
    let r2_uuid = r2.uuid.clone();
    let grp = Group {
        name: "G1".into(),
        uuid: new_uuid(),
        members: vec![r1_uuid.clone(), r2_uuid],
    };
    let grp_uuid = grp.uuid.clone();
    e.apply(vec![
        Op::Add(Item::Footprint(r2)),
        Op::Add(Item::Group(grp)),
    ])
    .unwrap();
    let snap = e.snapshot().unwrap();
    // Selecting [grp, r1] deduplicates r1 into grp -> 1 item, so capacity 1 succeeds.
    assert!(polar_array(
        &snap,
        &[grp_uuid.clone(), r1_uuid.clone()],
        &PolarArrayOptions {
            centre,
            step_deg: 90.0,
            count: 1,
            start_deg: 0.0,
            mode: ArrayMode::Arrange,
            rotate_items: true,
        },
    )
    .is_ok());
    // Selecting [r1, grp] yields 2 distinct items (r1 then r2) -> exceeds capacity 1.
    assert!(polar_array(
        &snap,
        &[r1_uuid.clone(), grp_uuid],
        &PolarArrayOptions {
            centre,
            step_deg: 90.0,
            count: 1,
            start_deg: 0.0,
            mode: ArrayMode::Arrange,
            rotate_items: true,
        },
    )
    .is_err());

    // Error cases: count = 0 and empty selection.
    assert!(polar_array(
        &snap,
        &[r1_uuid],
        &PolarArrayOptions {
            centre,
            step_deg: 90.0,
            count: 0,
            start_deg: 0.0,
            mode: ArrayMode::Duplicate,
            rotate_items: true,
        }
    )
    .is_err());
    assert!(polar_array(&snap, &[], &opts).is_err());
}
