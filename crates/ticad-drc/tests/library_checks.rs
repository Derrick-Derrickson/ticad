//! T2.522: Library footprint mismatch (REQ_RUL_113) and missing library footprint (REQ_RUL_114).

use std::path::Path;

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::checks::library::{LibraryComparison, LibraryFootprintStatus};
use ticad_drc::{DrcConfig, DrcMode, DrcOptions};
use ticad_geom::CopperIndex;
use ticad_model::{read, Board};
use ticad_sexpr::parse;

fn board_with_footprints() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 10 10)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Value" "10k" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000103"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000105"))
  )
  (footprint "TestLib:C_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 20 10)
    (property "Reference" "C1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
    (property "Value" "100n" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000203"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000204"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000205"))
  )
)
"#;
    read::from_sexpr(&parse(src).unwrap()).unwrap()
}

// req: REQ_RUL_113
#[test]
fn req_rul_113_footprint_differing_from_library_source_flagged_with_first_difference() {
    let mut b = board_with_footprints();
    let idx = CopperIndex::build(&b);
    let lib = LibraryComparison::new(vec![
        LibraryFootprintStatus::Mismatch("pad 1 size differs".into()),
        LibraryFootprintStatus::Match,
    ]);
    let reg = Registry::default_checks();
    let batch_opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };

    let v = reg.run(&Ctx::new(&b, &idx, &batch_opts).with_library(Some(&lib)), None);
    let mismatches: Vec<_> = v.iter().filter(|x| x.kind == "lib_footprint_mismatch").collect();
    assert_eq!(mismatches.len(), 1);
    assert!(mismatches[0].rule.contains("pad 1 size differs"), "got: {}", mismatches[0].rule);
    assert_eq!(mismatches[0].item_uuids, vec![b.footprints[0].uuid.clone()]);
    assert_eq!(mismatches[0].pos, b.footprints[0].pos);

    // Batch-only by default: skipped in online mode unless explicitly enabled.
    let online_opts = DrcOptions { mode: DrcMode::Online, ..Default::default() };
    let v_online = reg.run(&Ctx::new(&b, &idx, &online_opts).with_library(Some(&lib)), None);
    assert!(!v_online.iter().any(|x| x.kind == "lib_footprint_mismatch"));

    // Explicitly enabling online mode runs the check in online mode.
    let mut cfg = DrcConfig::from_board(&b);
    cfg.set_enabled("lib_footprint_mismatch", DrcMode::Online, true);
    b.drc_config = cfg.to_json();
    let v_online_enabled = reg.run(&Ctx::new(&b, &idx, &online_opts).with_library(Some(&lib)), None);
    assert_eq!(
        v_online_enabled.iter().filter(|x| x.kind == "lib_footprint_mismatch").count(),
        1
    );
}

// req: REQ_RUL_114
#[test]
fn req_rul_114_footprint_whose_library_source_is_missing_flagged() {
    let b = board_with_footprints();
    let idx = CopperIndex::build(&b);
    let lib = LibraryComparison::new(vec![
        LibraryFootprintStatus::Match,
        LibraryFootprintStatus::Missing,
    ]);
    let reg = Registry::default_checks();
    let batch_opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };

    let v = reg.run(&Ctx::new(&b, &idx, &batch_opts).with_library(Some(&lib)), None);
    let missing: Vec<_> = v.iter().filter(|x| x.kind == "lib_footprint_issues").collect();
    assert_eq!(missing.len(), 1);
    assert!(missing[0].rule.contains("C1"), "got: {}", missing[0].rule);
    assert_eq!(missing[0].item_uuids, vec![b.footprints[1].uuid.clone()]);
    assert_eq!(missing[0].pos, b.footprints[1].pos);

    // Batch-only by default: skipped in online mode.
    let online_opts = DrcOptions { mode: DrcMode::Online, ..Default::default() };
    let v_online = reg.run(&Ctx::new(&b, &idx, &online_opts).with_library(Some(&lib)), None);
    assert!(!v_online.iter().any(|x| x.kind == "lib_footprint_issues"));
}

#[test]
fn unmodified_corpus_footprints_not_flagged() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/interf_u/interf_u.kicad_pcb");
    let b = ticad_model::load(&p).unwrap().0;
    let idx = CopperIndex::build(&b);
    let lib = LibraryComparison::new(vec![LibraryFootprintStatus::Match; b.footprints.len()]);
    let reg = Registry::default_checks();
    let opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };

    let v = reg.run(&Ctx::new(&b, &idx, &opts).with_library(Some(&lib)), None);
    assert!(
        !v.iter().any(|x| x.kind == "lib_footprint_mismatch" || x.kind == "lib_footprint_issues"),
        "unmodified footprints should not be flagged"
    );
}
