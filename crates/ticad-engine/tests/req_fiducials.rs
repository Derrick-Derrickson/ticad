//! Acceptance tests for fiducials and assembly flagging (T3.030, REQ_BRD_214, REQ_BRD_215).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_engine::mech::fiducial::{fiducial_kind, fiducial_target, place_fiducial, FiducialKind, FiducialSpec};
use ticad_engine::{Engine, Outline};
use ticad_fab::outputs::{render_output, Kind, OutputSpec, Quote};
use ticad_fab::position_csv;
use ticad_model::pad::FabProperty;
use ticad_model::units::Point;
use ticad_model::{LayerId, PadKind, PadShape};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_fiducial_{}_{}_{}",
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

fn new_rect_board(tag: &str, w: f64, h: f64) -> (TempDir, PathBuf, Engine) {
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
    (dir, path, e)
}

fn make_fp(reference: &str, value: &str, lib_id: &str, pos: Point, layer: LayerId) -> ticad_model::Footprint {
    ticad_model::Footprint {
        lib_id: lib_id.into(),
        reference: reference.into(),
        value: value.into(),
        pos,
        angle: 0.0,
        layer,
        locked: false,
        pads: Vec::new(),
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        overrides: Default::default(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: ticad_core::new_uuid(),
    }
}

// req: REQ_BRD_214
#[test]
fn req_brd_214_fiducial_has_mask_opening_and_rule_area() {
    let (_dir, path, mut e) = new_rect_board("global_fid", 100.0, 80.0);
    let snap = e.snapshot().unwrap();
    let (op, uuid) = place_fiducial(
        &snap.board,
        FiducialSpec {
            kind: FiducialKind::Global,
            pos: Some(Point::mm(10.0, 10.0)),
            ..Default::default()
        },
    )
    .unwrap();
    e.apply(vec![op]).unwrap();

    // Save and reload to verify persistence.
    e.save(None).unwrap();
    let mut reloaded = Engine::new();
    reloaded.open(&path).unwrap();
    let board = &reloaded.snapshot().unwrap().board;

    let fp = board
        .footprints
        .iter()
        .find(|f| f.uuid == uuid)
        .expect("fiducial footprint present after reload");
    assert!(fp.attrs.board_only, "fiducial must be board_only");
    assert!(fp.attrs.exclude_from_bom, "fiducial must be excluded from BOM");
    assert!(!fp.attrs.exclude_from_pos_files, "fiducial must appear in placement files");
    assert_eq!(fiducial_kind(fp), Some(FiducialKind::Global));
    assert_eq!(fiducial_target(fp), None);

    // Must have a single circular SMD copper dot with solder mask opening and no paste.
    assert_eq!(fp.pads.len(), 1);
    let pad = &fp.pads[0];
    assert_eq!(pad.kind, PadKind::Smd);
    assert_eq!(pad.shape, PadShape::Circle);
    assert_eq!(pad.fab_property, FabProperty::GlobalFiducial);
    assert!(pad.layers.contains(LayerId::F_CU));
    assert!(pad.layers.contains(LayerId::F_MASK));
    assert!(!pad.layers.contains(LayerId::F_PASTE));
    assert!(pad.mask_margin.unwrap_or(0) > 0, "fiducial pad must have positive solder mask opening");

    // Must have a copper keep-out rule area around the fiducial.
    assert_eq!(fp.zones.len(), 1);
    let areas = board.rule_areas();
    assert_eq!(areas.len(), 1);
    let area = &areas[0];
    assert!(area.layers.contains(LayerId::F_CU));
    assert!(area.forbids.track);
    assert!(area.forbids.via);
    assert!(area.forbids.zone);
    assert!(!area.forbids.pad, "rule area must not forbid its own fiducial pad");
}

// req: REQ_BRD_214
#[test]
fn req_brd_214_local_fiducial_bound_to_component() {
    let (_dir, path, mut e) = new_rect_board("local_fid", 100.0, 80.0);

    // Place a target component U1 on the bottom layer at (40, 30).
    let u1 = make_fp("U1", "QFP", "Package_QFP:LQFP-48", Point::mm(40.0, 30.0), LayerId::B_CU);
    e.apply(vec![ticad_core::Op::Add(ticad_model::Item::Footprint(u1))]).unwrap();

    // Placing a global fiducial with for=U1 must be rejected.
    let snap = e.snapshot().unwrap();
    let err = place_fiducial(
        &snap.board,
        FiducialSpec {
            kind: FiducialKind::Global,
            for_ref: Some("U1".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(err.0.contains("local"), "expected error mentioning local: {}", err.0);

    // Placing a local fiducial for an unknown reference must be rejected.
    let err = place_fiducial(
        &snap.board,
        FiducialSpec {
            kind: FiducialKind::Local,
            for_ref: Some("MISSING".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(err.0.contains("MISSING"), "expected error naming missing ref: {}", err.0);

    // Place a valid local fiducial bound to U1; side defaults to U1's layer (B.Cu).
    let (op, uuid) = place_fiducial(
        &snap.board,
        FiducialSpec {
            kind: FiducialKind::Local,
            for_ref: Some("U1".into()),
            pos: Some(Point::mm(35.0, 25.0)),
            ..Default::default()
        },
    )
    .unwrap();
    e.apply(vec![op]).unwrap();

    e.save(None).unwrap();
    let mut reloaded = Engine::new();
    reloaded.open(&path).unwrap();
    let board = &reloaded.snapshot().unwrap().board;

    let fp = board.footprints.iter().find(|f| f.uuid == uuid).unwrap();
    assert_eq!(fp.layer, LayerId::B_CU);
    assert_eq!(fiducial_kind(fp), Some(FiducialKind::Local));
    assert_eq!(fiducial_target(fp), Some("U1"));
    assert_eq!(fp.pads[0].fab_property, FabProperty::LocalFiducial);
    assert!(fp.pads[0].layers.contains(LayerId::B_CU));
    assert!(fp.pads[0].layers.contains(LayerId::B_MASK));
    assert!(fp.zones[0].layers.contains(LayerId::B_CU));
}

// req: REQ_BRD_215
#[test]
fn req_brd_215_fiducial_flagged_in_placement_file() {
    let (_dir, _path, mut e) = new_rect_board("pos_flag", 100.0, 80.0);

    // Add a normal SMD component R1.
    let mut r1 = make_fp("R1", "10k", "Resistor_SMD:R_0603", Point::mm(20.0, 20.0), LayerId::F_CU);
    r1.attrs.mount = ticad_model::footprint::MountType::Smd;
    e.apply(vec![ticad_core::Op::Add(ticad_model::Item::Footprint(r1))]).unwrap();

    // The stage 2 default placement file of a board without fiducials is unchanged, byte for byte.
    let pos_before = position_csv(&e.snapshot().unwrap().board);
    assert_eq!(
        pos_before,
        "Ref,Val,Package,PosX,PosY,Rot,Side\n\
         \"R1\",\"10k\",\"R_0603\",20.000000,-20.000000,0.000000,top\n"
    );

    // Add one global fiducial and one local fiducial.
    let snap = e.snapshot().unwrap();
    let (op_g, _) = place_fiducial(
        &snap.board,
        FiducialSpec {
            kind: FiducialKind::Global,
            pos: Some(Point::mm(5.0, 5.0)),
            ..Default::default()
        },
    )
    .unwrap();
    e.apply(vec![op_g]).unwrap();

    let snap = e.snapshot().unwrap();
    let (op_l, _) = place_fiducial(
        &snap.board,
        FiducialSpec {
            kind: FiducialKind::Local,
            for_ref: Some("R1".into()),
            pos: Some(Point::mm(22.0, 22.0)),
            ..Default::default()
        },
    )
    .unwrap();
    e.apply(vec![op_l]).unwrap();

    let board = &e.snapshot().unwrap().board;

    // 1. Type column marks fiducials vs components.
    let marked_spec = OutputSpec {
        file: "{board}-cpl.csv".into(),
        kind: Kind::Placement,
        columns: vec![
            ("Ref".into(), "{ref}".into()),
            ("Type".into(), "{type}".into()),
            ("X".into(), "{x:.2}".into()),
            ("Y".into(), "{y:.2}".into()),
            ("Side".into(), "{side}".into()),
        ],
        group_by: vec![],
        skip: vec!["exclude_from_pos_files".into()],
        only: vec![],
        sort: None,
        separator: ",".into(),
        quote: Quote::Needed,
        refs_separator: ",".into(),
        name: None,
        origin: None,
    };
    let (_, marked) = render_output(board, "test", &marked_spec).unwrap();
    assert!(marked.contains("Ref,Type,X,Y,Side\n"));
    assert!(marked.contains("R1,smd,20.00,20.00,top\n"), "got:\n{marked}");
    assert!(marked.contains("FID1,fiducial_global,5.00,5.00,top\n"), "got:\n{marked}");
    assert!(marked.contains("FID2,fiducial_local,22.00,22.00,top\n"), "got:\n{marked}");

    // 2. Template filter `only = ["fiducial"]` lists only fiducials.
    let mut only_fid = marked_spec.clone();
    only_fid.only = vec!["fiducial".into()];
    let (_, fid_only_csv) = render_output(board, "test", &only_fid).unwrap();
    assert!(!fid_only_csv.contains("R1,"), "got:\n{fid_only_csv}");
    assert!(fid_only_csv.contains("FID1,fiducial_global"), "got:\n{fid_only_csv}");
    assert!(fid_only_csv.contains("FID2,fiducial_local"), "got:\n{fid_only_csv}");

    // 3. Template filter `skip = ["fiducial"]` excludes fiducials.
    let mut skip_fid = marked_spec;
    skip_fid.skip.push("fiducial".into());
    let (_, no_fid_csv) = render_output(board, "test", &skip_fid).unwrap();
    assert!(no_fid_csv.contains("R1,"), "got:\n{no_fid_csv}");
    assert!(!no_fid_csv.contains("FID1"), "got:\n{no_fid_csv}");
    assert!(!no_fid_csv.contains("FID2"), "got:\n{no_fid_csv}");
}
