//! T1.047: board and footprint integrity checks.

use std::path::{Path, PathBuf};
use ticad_model::integrity::{check_integrity, check_library, Finding, Kind};
use ticad_model::*;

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

fn corpus_boards() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut out = Vec::new();
    for dir in std::fs::read_dir(&root).expect("run scripts/make-corpus.sh") {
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

    let f = check_integrity(&b);
    assert_eq!(
        pairs(&f),
        vec![
            finding(Kind::DuplicateUuid, "dup"),
            finding(Kind::ItemLayerMissing, "layer"),
            finding(Kind::NetUndefined, "#9"),
            finding(Kind::NetUnused, "ORPHAN"),
        ],
        "{f:#?}"
    );
    // Findings are sorted by kind, then by object.
    let mut sorted = f.clone();
    sorted.sort();
    assert_eq!(sorted, f);
}

// req: REQ_UI_187
#[test]
fn req_ui_187_clean_corpus_boards_have_no_findings() {
    let boards = corpus_boards();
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
