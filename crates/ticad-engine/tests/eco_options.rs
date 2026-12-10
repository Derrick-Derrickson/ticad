//! Tests for T2.447: netlist update options (REQ_LIB_155), per-change exclusions
//! (REQ_LIB_156), and preserving board-only components (REQ_BRD_201).

use std::path::{Path, PathBuf};
use ticad_core::lock;
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_engine::eco::{plan_update, ChangeKind, MatchBy, PlanOptions};
use ticad_engine::structure::{parse_netlist, read_netlist};
use ticad_engine::Engine;
use ticad_model::item::ItemKind;
use ticad_model::{LayerId, Point};

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

const FP_A: &str = r#"(footprint "FP_A"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const FP_B: &str = r#"(footprint "FP_B"
	(layer "F.Cu")
	(pad "1" smd rect (at -1.2 0) (size 1.0 1.0) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 1.2 0) (size 1.0 1.0) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-eco-opts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

fn setup_libs(dir: &Path) -> Vec<PathBuf> {
    let lib = dir.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP_A.kicad_mod"), FP_A).unwrap();
    std::fs::write(lib.join("FP_B.kicad_mod"), FP_B).unwrap();
    vec![dir.join("libs")]
}

fn seed_board(dir: &Path, libs: &[PathBuf], netlist_src: &str) -> (PathBuf, Engine) {
    let board = dir.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();
    let net_path = dir.join("seed.net");
    std::fs::write(&net_path, netlist_src).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    let nl = read_netlist(&net_path).unwrap();
    let opts = PlanOptions {
        libs: libs.to_vec(),
        board_path: Some(board.clone()),
        ..Default::default()
    };
    let eco = plan_update(&e.snapshot().unwrap(), &nl, &opts).unwrap();
    eco.apply(&mut e).unwrap();
    (board, e)
}

// req: REQ_LIB_155
#[test]
fn req_lib_155_each_update_option_changes_the_plan_as_documented() {
    let d = Scratch::new("req_lib_155");
    let libs = setup_libs(&d);

    let initial_net = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A")
      (property (name "MPN") (value "RC0603-10K"))
      (property (name "OldField") (value "drop-me"))
      (path "/00001001"))
    (comp (ref "R_EXTRA") (value "1k") (footprint "Custom:FP_A")
      (path "/00001002")))
  (nets
    (net (code "1") (name "VCC")
      (node (ref "R1") (pin "1"))
      (node (ref "R_EXTRA") (pin "1")))))
"#;
    let (board, mut e) = seed_board(&d, &libs, initial_net);

    // 1. match_by: PersistentId vs Reference
    // Schematic re-annotates R1 -> R10 keeping path "/00001001".
    let reannotated_net = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R10") (value "10k") (footprint "Custom:FP_A")
      (property (name "MPN") (value "RC0603-10K"))
      (property (name "OldField") (value "drop-me"))
      (path "/00001001"))
    (comp (ref "R_EXTRA") (value "1k") (footprint "Custom:FP_A")
      (path "/00001002"))))
"#,
    )
    .unwrap();
    let eco_by_id = plan_update(
        &e.snapshot().unwrap(),
        &reannotated_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            match_by: MatchBy::PersistentId,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        eco_by_id.changes.iter().any(|c| matches!(&c.kind, ChangeKind::ChangeReference { old_ref, new_ref, .. } if old_ref == "R1" && new_ref == "R10")),
        "PersistentId should match R1 and plan rename to R10"
    );

    let eco_by_ref = plan_update(
        &e.snapshot().unwrap(),
        &reannotated_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            match_by: MatchBy::Reference,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        eco_by_ref.changes.iter().any(|c| matches!(&c.kind, ChangeKind::AddFootprint { reference, .. } if reference == "R10")),
        "Reference mode should not match R10 by path and instead plan adding R10"
    );

    // 2. replace_footprints: false keeps FP_A, true plans ReplaceFootprint to FP_B
    let fp_changed_net = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_B")
      (property (name "MPN") (value "RC0603-20K"))
      (path "/00001001"))
    (comp (ref "R_EXTRA") (value "1k") (footprint "Custom:FP_A")
      (path "/00001002"))))
"#,
    )
    .unwrap();
    let eco_keep_fp = plan_update(
        &e.snapshot().unwrap(),
        &fp_changed_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            replace_footprints: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!eco_keep_fp.changes.iter().any(|c| matches!(c.kind, ChangeKind::ReplaceFootprint { .. })));
    assert!(!eco_keep_fp.fp_mismatch.is_empty());

    let eco_replace_fp = plan_update(
        &e.snapshot().unwrap(),
        &fp_changed_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            replace_footprints: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(eco_replace_fp.changes.iter().any(|c| matches!(&c.kind, ChangeKind::ReplaceFootprint { reference, new_lib_id, .. } if reference == "R1" && new_lib_id == "Custom:FP_B")));

    // 3. remove_extra: false keeps R_EXTRA, true plans RemoveFootprint
    let no_extra_net = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A")
      (property (name "MPN") (value "RC0603-10K"))
      (property (name "OldField") (value "drop-me"))
      (path "/00001001"))))
"#,
    )
    .unwrap();
    let eco_keep_extra = plan_update(
        &e.snapshot().unwrap(),
        &no_extra_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            remove_extra: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!eco_keep_extra.changes.iter().any(|c| matches!(c.kind, ChangeKind::RemoveFootprint { .. })));
    assert_eq!(eco_keep_extra.extra, vec!["R_EXTRA"]);

    let eco_remove_extra = plan_update(
        &e.snapshot().unwrap(),
        &no_extra_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            remove_extra: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(eco_remove_extra.changes.iter().any(|c| matches!(&c.kind, ChangeKind::RemoveFootprint { reference, .. } if reference == "R_EXTRA")));

    // 4. override_locks: false skips locked footprint removal/replacement; true includes it
    let r_extra_uuid = e.board().unwrap().footprint("R_EXTRA").unwrap().uuid.clone();
    e.apply(vec![Op::SetLocked {
        items: vec![ItemRef::new(ItemKind::Footprint, &r_extra_uuid)],
        locked: true,
    }])
    .unwrap();
    assert!(lock::is_locked(e.board().unwrap(), &r_extra_uuid));

    let eco_respect_lock = plan_update(
        &e.snapshot().unwrap(),
        &no_extra_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            remove_extra: true,
            override_locks: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !eco_respect_lock.changes.iter().any(|c| matches!(&c.kind, ChangeKind::RemoveFootprint { reference, .. } if reference == "R_EXTRA")),
        "locked footprint must not be planned for removal when override_locks is false"
    );

    let eco_override_lock = plan_update(
        &e.snapshot().unwrap(),
        &no_extra_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            remove_extra: true,
            override_locks: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        eco_override_lock.changes.iter().any(|c| matches!(&c.kind, ChangeKind::RemoveFootprint { reference, .. } if reference == "R_EXTRA")),
        "locked footprint should be planned for removal when override_locks is true"
    );

    // 5. update_fields & 6. remove_extra_fields
    let fields_net = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A")
      (property (name "MPN") (value "RC0603-NEW"))
      (path "/00001001"))
    (comp (ref "R_EXTRA") (value "1k") (footprint "Custom:FP_A")
      (path "/00001002"))))
"#,
    )
    .unwrap();
    let eco_no_field_update = plan_update(
        &e.snapshot().unwrap(),
        &fields_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            update_fields: false,
            remove_extra_fields: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!eco_no_field_update.changes.iter().any(|c| matches!(c.kind, ChangeKind::ChangeField { .. } | ChangeKind::RemoveField { .. })));

    let eco_update_and_rm_fields = plan_update(
        &e.snapshot().unwrap(),
        &fields_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            update_fields: true,
            remove_extra_fields: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(eco_update_and_rm_fields.changes.iter().any(|c| matches!(&c.kind, ChangeKind::ChangeField { name, new_value, .. } if name == "MPN" && new_value == "RC0603-NEW")));
    assert!(eco_update_and_rm_fields.changes.iter().any(|c| matches!(&c.kind, ChangeKind::RemoveField { name, .. } if name == "OldField")));

    // 7. transfer_groups: false skips groups, true plans TransferGroup
    let grouped_net = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A")
      (group "PowerStage")
      (path "/00001001"))
    (comp (ref "R_EXTRA") (value "1k") (footprint "Custom:FP_A")
      (path "/00001002"))))
"#,
    )
    .unwrap();
    let eco_no_groups = plan_update(
        &e.snapshot().unwrap(),
        &grouped_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            transfer_groups: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!eco_no_groups.changes.iter().any(|c| matches!(c.kind, ChangeKind::TransferGroup { .. })));

    let eco_with_groups = plan_update(
        &e.snapshot().unwrap(),
        &grouped_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            transfer_groups: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(eco_with_groups.changes.iter().any(|c| matches!(&c.kind, ChangeKind::TransferGroup { group_name, reference, .. } if group_name == "PowerStage" && reference == "R1")));
    eco_with_groups.apply(&mut e).unwrap();
    let r1_uuid = e.board().unwrap().footprint("R1").unwrap().uuid.clone();
    assert!(
        e.board().unwrap().groups.iter().any(|g| g.name == "PowerStage" && g.members.contains(&r1_uuid)),
        "TransferGroup should add R1 to group PowerStage"
    );

    // 8. apply_design_blocks: false skips block layout, true plans ApplyDesignBlockLayout
    let block_net = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A")
      (path "/00001001"))
    (comp (ref "R_EXTRA") (value "1k") (footprint "Custom:FP_A")
      (path "/00001002")))
  (design_blocks
    (design_block (name "PowerStage")
      (comp (ref "R1") (at 25.0 15.0 90.0) (layer "F.Cu")))))
"#,
    )
    .unwrap();
    let eco_no_block = plan_update(
        &e.snapshot().unwrap(),
        &block_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            apply_design_blocks: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!eco_no_block.changes.iter().any(|c| matches!(c.kind, ChangeKind::ApplyDesignBlockLayout { .. })));

    let eco_with_block = plan_update(
        &e.snapshot().unwrap(),
        &block_net,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            apply_design_blocks: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(eco_with_block.changes.iter().any(|c| matches!(&c.kind, ChangeKind::ApplyDesignBlockLayout { block_name, reference, .. } if block_name == "PowerStage" && reference == "R1")));
    eco_with_block.apply(&mut e).unwrap();
    let r1 = e.board().unwrap().footprint("R1").unwrap();
    assert_eq!(r1.pos, Point::mm(25.0, 15.0));
    assert_eq!(r1.angle, 90.0);
    assert_eq!(r1.layer, LayerId::F_CU);
}

// req: REQ_LIB_156
#[test]
fn req_lib_156_excluded_change_is_not_applied() {
    let d = Scratch::new("req_lib_156");
    let libs = setup_libs(&d);
    let initial_net = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A") (path "/00001001")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))))
"#;
    let (board, mut e) = seed_board(&d, &libs, initial_net);

    // Update changes R1 value, adds R2 (with net VCC on pin 1), and changes R1.2 net.
    let next_net = d.join("next.net");
    std::fs::write(
        &next_net,
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "22k") (footprint "Custom:FP_A") (path "/00001001"))
    (comp (ref "R2") (value "4k7") (footprint "Custom:FP_A") (path "/00001002")))
  (nets
    (net (code "1") (name "VCC")
      (node (ref "R1") (pin "1"))
      (node (ref "R2") (pin "1")))
    (net (code "2") (name "GND")
      (node (ref "R1") (pin "2")))))
"#,
    )
    .unwrap();

    // Plan via Engine and exclude both R1 value change and adding R2 (whose dependent net change
    // on R2.1 must also be excluded).
    let nl = read_netlist(&next_net).unwrap();
    let mut eco = plan_update(
        &e.snapshot().unwrap(),
        &nl,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board),
            ..Default::default()
        },
    )
    .unwrap();
    let r1_val_id = eco
        .changes
        .iter()
        .find(|c| matches!(&c.kind, ChangeKind::ChangeValue { reference, .. } if reference == "R1"))
        .unwrap()
        .id
        .0
        .clone();
    let r2_add_id = eco
        .changes
        .iter()
        .find(|c| matches!(&c.kind, ChangeKind::AddFootprint { reference, .. } if reference == "R2"))
        .unwrap()
        .id
        .0
        .clone();

    eco.exclude(&[&r1_val_id, &r2_add_id]);
    // Excluding AddFootprint(R2) must also exclude R2's dependent pad-net change.
    assert!(
        eco.changes
            .iter()
            .filter(|c| matches!(&c.kind, ChangeKind::ChangeNet { reference, .. } if reference == "R2"))
            .all(|c| !c.included),
        "dependent net change on excluded AddFootprint must also be excluded"
    );

    eco.apply(&mut e).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.footprint("R1").unwrap().value, "10k", "excluded value change must not apply");
    assert!(b.footprint("R2").is_none(), "excluded AddFootprint must not apply");
    let (_, pi) = b.find_pad("R1.2").unwrap();
    assert_eq!(b.net_name(b.footprint("R1").unwrap().pads[pi].net), "GND", "non-excluded change must apply");
}

// req: REQ_BRD_201
#[test]
fn req_brd_201_board_only_components_survive_update_with_delete_extra() {
    let d = Scratch::new("req_brd_201");
    let libs = setup_libs(&d);

    let board_with_fiducial = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(footprint "Fiducial:Fiducial_1mm_Mask2mm"
		(layer "F.Cu")
		(uuid "fid-1")
		(at 5 5)
		(attr board_only)
		(property "Reference" "FID1")
		(property "Value" "Fiducial")
	)
	(footprint "Custom:FP_A"
		(layer "F.Cu")
		(uuid "extra-r99")
		(at 20 5)
		(property "Reference" "R99")
		(property "Value" "1k")
	)
)
"#;
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, board_with_fiducial).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();

    let nl = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A") (path "/00001001"))))
"#,
    )
    .unwrap();

    let eco = plan_update(
        &e.snapshot().unwrap(),
        &nl,
        &PlanOptions {
            libs,
            board_path: Some(board),
            remove_extra: true,
            ..Default::default()
        },
    )
    .unwrap();

    assert!(
        !eco.changes.iter().any(|c| matches!(&c.kind, ChangeKind::RemoveFootprint { reference, .. } if reference == "FID1")),
        "board-only component FID1 must never be proposed for removal"
    );
    assert!(
        eco.changes.iter().any(|c| matches!(&c.kind, ChangeKind::RemoveFootprint { reference, .. } if reference == "R99")),
        "ordinary extra component R99 should be proposed for removal when remove_extra is true"
    );

    eco.apply(&mut e).unwrap();
    let b = e.board().unwrap();
    assert!(b.footprint("FID1").is_some(), "board-only component must survive update");
    assert!(b.footprint("R99").is_none(), "extra non-board-only component should be removed");
}

// A footprint replaced from a library keeps the part's Altium schematic link (UNIQUEID and
// SOURCE* fields), so Altium's Update PCB still matches it to its schematic part.
#[test]
fn replace_footprint_keeps_altium_schematic_link() {
    let d = Scratch::new("altium_link");
    let libs = setup_libs(&d);
    let initial_net = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A")
      (path "/00001001"))))
"#;
    let (board, e) = seed_board(&d, &libs, initial_net);
    let mut snap = (*e.snapshot().unwrap()).clone();
    {
        let b = std::sync::Arc::make_mut(&mut snap.board);
        let fp = b.footprints.iter_mut().find(|f| f.reference == "R1").unwrap();
        fp.set_prop("altium:SOURCEUNIQUEID", "\\IMJRJHOQ");
        fp.set_prop("altium:UNIQUEID", "KEQNDSFV");
        fp.set_prop("altium:body.0", "LAYER=MECHANICAL13|VX0=0mil|VY0=0mil");
        fp.set_prop("altium:SOURCEFOOTPRINTLIBRARY", "Old.PcbLib");
    }
    let changed = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_B")
      (path "/00001001"))))
"#,
    )
    .unwrap();
    let eco = plan_update(
        &snap,
        &changed,
        &PlanOptions {
            libs: libs.clone(),
            board_path: Some(board.clone()),
            replace_footprints: true,
            ..Default::default()
        },
    )
    .unwrap();
    let new_fp = eco
        .changes
        .iter()
        .find_map(|c| match &c.kind {
            ChangeKind::ReplaceFootprint { footprint, .. } => Some(footprint),
            _ => None,
        })
        .expect("a footprint replacement");
    assert_eq!(new_fp.prop("altium:SOURCEUNIQUEID"), Some("\\IMJRJHOQ"));
    assert_eq!(new_fp.prop("altium:UNIQUEID"), Some("KEQNDSFV"));
    // The old drawing's 3D body does not fit the new footprint.
    assert_eq!(new_fp.prop("altium:body.0"), None);
    // The old footprint's library is not the new one's.
    assert_eq!(new_fp.prop("altium:SOURCEFOOTPRINTLIBRARY"), None);
}
