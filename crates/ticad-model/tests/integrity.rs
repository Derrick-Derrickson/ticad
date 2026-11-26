//! T1.047: board and footprint integrity checks.

use std::path::{Path, PathBuf};
use ticad_model::integrity::{check_integrity, check_library, Finding, Kind};
use ticad_model::*;

/// A corpus test that found no corpus board (or no pcbnew): fails, unless `TICAD_NO_CORPUS=1`
/// is set, in which case the skip is printed. A test never passes silently without its input.
fn skip_or_fail(test: &str, why: &str) {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        eprintln!("{test}: {why}; skipped because TICAD_NO_CORPUS is set");
        return;
    }
    panic!("{test}: {why}; provide the corpus (or pcbnew) or set TICAD_NO_CORPUS=1 to skip");
}

fn layer(id: LayerId, kind: &str) -> LayerDef {
    LayerDef { id, kind: kind.to_owned(), user_name: None, function: None }
}

/// A two-copper-layer board with the layers a KiCad file would declare.
fn base_board() -> Board {
    let mut b = Board::new();
    b.layers = vec![layer(LayerId::F_CU, "signal"), layer(LayerId::B_CU, "signal"), layer(LayerId::F_SILKS, "user"), layer(LayerId::EDGE_CUTS, "user")];
    b.intern_net("GND");
    b
}

fn track(uuid: &str, layer: LayerId, net: NetId) -> Track {
    Track { geom: TrackGeom::Segment { a: Point::new(0, 0), b: Point::new(1_000_000, 0) }, width: 200_000, layer, net, locked: false, uuid: uuid.to_owned() }
}

fn finding(kind: Kind, object: &str) -> (Kind, String) {
    (kind, object.to_owned())
}

fn pairs(v: &[Finding]) -> Vec<(Kind, String)> {
    v.iter().map(|f| (f.kind, f.object.clone())).collect()
}

/// `corpus/` is checked out in the main checkout only. A linked worktree finds it there.
fn corpus_dir() -> Option<PathBuf> {
    let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    if local.is_dir() {
        return Some(local);
    }
    let out = std::process::Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    let common = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    let main = common.parent()?.join("corpus/boards");
    main.is_dir().then_some(main)
}

fn corpus_boards(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in std::fs::read_dir(root).unwrap() {
        for f in std::fs::read_dir(dir.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().and_then(|e| e.to_str()) == Some("kicad_pcb") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

// req: REQ_UI_187
#[test]
fn req_ui_187_integrity_check_finds_duplicates_and_orphans() {
    let mut b = base_board();
    // Duplicate uuid: two tracks share one id.
    b.tracks.push(track("dup", LayerId::F_CU, NetId(1)));
    b.tracks.push(track("dup", LayerId::F_CU, NetId(1)));
    // Item on a layer the board does not define (In1.Cu is not in the layer table).
    b.tracks.push(track("layer", LayerId::inner(1), NetId(1)));
    // Net used but not defined: NetId 9 is past the net table.
    b.tracks.push(track("undef", LayerId::F_CU, NetId(9)));
    // Net defined but unused: "ORPHAN" is in the table and no item uses it.
    b.intern_net("ORPHAN");
    // Footprint R1: pad 2 is on a layer the board lacks; pad 3 is a 2 mm hole in a 1 mm pad.
    let (fp, _) = ticad_model::read::read_footprint_file(FP_WITH_FAULTS).unwrap();
    b.footprints.push(fp);
    // Variant entry for a footprint uuid that is not on the board.
    let v = b.add_variant("Lite");
    b.variant_mut(&v).unwrap().set_fitted(MISSING_COMPONENT, Some(false));

    let f = check_integrity(&b);
    assert_eq!(
        pairs(&f),
        vec![
            finding(Kind::DuplicateUuid, "dup"),
            finding(Kind::ItemLayerMissing, "layer"),
            finding(Kind::PadLayerMissing, "R1 pad 2"),
            finding(Kind::PadDrillImpossible, "R1 pad 3"),
            finding(Kind::NetUndefined, "#9"),
            finding(Kind::NetUnused, "ORPHAN"),
            finding(Kind::VariantOrphan, MISSING_COMPONENT),
        ],
        "{f:#?}"
    );
    // Findings are sorted by kind, then by object.
    let mut sorted = f.clone();
    sorted.sort();
    assert_eq!(sorted, f);
}

const FP_WITH_FAULTS: &str = r#"(footprint "Lib:R"
  (layer "F.Cu")
  (uuid "55555555-5555-5555-5555-555555555555")
  (at 0 0)
  (property "Reference" "R1" (at 0 -1) (layer "F.SilkS") (uuid "55555555-5555-5555-5555-555555555556"))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (uuid "55555555-5555-5555-5555-555555555557"))
  (pad "2" smd rect (at 2 0) (size 1 1) (layers "In1.Cu") (uuid "55555555-5555-5555-5555-555555555558"))
  (pad "3" thru_hole circle (at 4 0) (size 1 1) (drill 2) (layers "F.Cu" "B.Cu") (uuid "55555555-5555-5555-5555-555555555559"))
)
"#;

/// A uuid no footprint on the fixture board has.
const MISSING_COMPONENT: &str = "99999999-9999-9999-9999-999999999999";

// req: REQ_UI_187
#[test]
fn req_ui_187_clean_corpus_boards_have_no_findings() {
    let Some(root) = corpus_dir() else {
        skip_or_fail("req_ui_187_clean_corpus_boards_have_no_findings", "corpus not checked out");
        return;
    };
    let boards = corpus_boards(&root);
    assert!(!boards.is_empty());
    for p in boards {
        let (b, _) = ticad_model::load(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let f = check_integrity(&b);
        assert!(f.is_empty(), "{}: {f:#?}", p.display());
    }
}

const LIB_WITH_FAULTS: &str = r#"(footprint "Lib:TP"
  (layer "F.Cu")
  (uuid "22222222-2222-2222-2222-222222222222")
  (at 0 0)
  (property "Reference" "TP1" (at 0 -1) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222223"))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "33333333-3333-3333-3333-333333333333"))
  (pad "2" smd rect (at 2 0) (size 1 1) (layers "In1.Cu") (uuid "33333333-3333-3333-3333-333333333333"))
)
"#;

// req: REQ_LIB_059
#[test]
fn req_lib_059_footprint_data_faults_detected_and_repaired() {
    // The library file has a duplicate pad uuid and a pad on a layer the library does not have.
    let (fp, repairs) = ticad_model::read::read_footprint_file(LIB_WITH_FAULTS).unwrap();
    assert_eq!(pairs(&repairs), vec![finding(Kind::DuplicateUuid, "33333333-3333-3333-3333-333333333333")]);
    let uuids: std::collections::HashSet<&str> = fp.pads.iter().map(|p| p.uuid.as_str()).collect();
    assert_eq!(uuids.len(), fp.pads.len(), "the load-time repair gave every pad its own uuid");

    let f = check_library(LIB_WITH_FAULTS).unwrap();
    assert_eq!(pairs(&f), vec![finding(Kind::DuplicateUuid, "33333333-3333-3333-3333-333333333333"), finding(Kind::PadLayerMissing, "TP1 pad 2"),], "{f:#?}");
}

// req: REQ_LIB_059
#[test]
fn req_lib_059_board_load_repairs_duplicate_uuids_and_notes_them() {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "44444444-4444-4444-4444-444444444444") (at 10 20))
  (footprint "Lib:R" (layer "F.Cu") (uuid "44444444-4444-4444-4444-444444444444") (at 12 20))
)
"#;
    let dir = std::env::temp_dir().join(format!("ticad-integrity-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("b.kicad_pcb");
    std::fs::write(&p, src).unwrap();
    let (b, _, notes) = ticad_model::read::load_with_notes(&p).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(notes.iter().any(|n| n.contains("duplicate uuid")), "{notes:?}");
    assert_eq!(b.footprints.len(), 2);
    let f = check_integrity(&b);
    assert!(f.iter().all(|x| x.kind != Kind::DuplicateUuid), "{f:#?}");
}

const LIB_STACKED: &str = r#"(footprint "Lib:SMD"
  (layer "F.Cu")
  (uuid "66666666-6666-6666-6666-666666666666")
  (property "Reference" "J1" (at 0 -1) (layer "F.SilkS") (uuid "66666666-6666-6666-6666-666666666667"))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "77777777-7777-7777-7777-777777777777"))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu" "B.Mask") (uuid "77777777-7777-7777-7777-777777777777"))
  (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "77777777-7777-7777-7777-777777777778"))
)
"#;

// req: REQ_LIB_059
#[test]
fn req_lib_059_stacked_pads_of_one_number_keep_their_shared_uuid() {
    // KiCad writes stacked pads of one number with one uuid on purpose: no repair, no finding.
    let (fp, repairs) = ticad_model::read::read_footprint_file(LIB_STACKED).unwrap();
    assert!(repairs.is_empty(), "{repairs:#?}");
    let uuids: Vec<&str> = fp.pads.iter().map(|p| p.uuid.as_str()).collect();
    assert_eq!(uuids, vec!["77777777-7777-7777-7777-777777777777", "77777777-7777-7777-7777-777777777777", "77777777-7777-7777-7777-777777777778"]);
    let f = check_library(LIB_STACKED).unwrap();
    assert!(f.is_empty(), "{f:#?}");
}
