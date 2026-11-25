//! Integrity repair (T1.100): the operations that fix `check_integrity` findings, as one commit.

use std::collections::BTreeMap;
use ticad_core::repair::{repair, MissingLayer};
use ticad_core::*;
use ticad_model::integrity::{check_integrity, Kind};
use ticad_model::variant::{Overlay, Variant};
use ticad_model::*;

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "B.Silkscreen") (37 "F.SilkS" user "F.Silkscreen") (39 "F.Fab" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "10k" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "pad-2"))))
"#;

fn session(name: &str) -> Session {
    let dir = std::env::temp_dir().join(format!("ticad-repair-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("t.kicad_pcb");
    std::fs::write(&p, PCB).unwrap();
    let s = Session::open(&p).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    s
}

fn track(uuid: &str, layer: LayerId) -> Track {
    Track { geom: TrackGeom::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(5.0, 0.0) }, width: 250_000, layer, net: NetId(1), locked: false, uuid: uuid.into() }
}

// req: REQ_UI_188
#[test]
fn req_ui_188_repair_fixes_every_finding_and_is_undoable() {
    let mut s = session("ui188");
    let mut faulty = s.board.clone();
    // A duplicate uuid: two tracks with the same uuid.
    faulty.tracks.push(track("trk-dup", LayerId::F_CU));
    faulty.tracks.push(track("trk-dup", LayerId::F_CU));
    // A track on a layer the board does not define.
    faulty.tracks.push(track("trk-mask", LayerId::from_name("F.Mask").unwrap()));
    // A variant entry for a footprint that is not on the board.
    let mut overlay = BTreeMap::new();
    overlay.insert("ghost-fp".to_string(), Overlay { fitted: Some(false), ..Default::default() });
    faulty.variants.push(Variant { uuid: "var-1".into(), name: "A".into(), active: false, overlay });
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    let kinds: Vec<Kind> = before.iter().map(|f| f.kind).collect();
    assert_eq!(kinds, vec![Kind::DuplicateUuid, Kind::ItemLayerMissing, Kind::VariantOrphan]);

    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::F_CU));
    assert!(rep.skipped.is_empty(), "every finding has a repair: {:?}", rep.skipped);
    assert_eq!(rep.actions.len(), 3, "one reply line per fix: {:?}", rep.actions);
    s.apply(rep.ops).unwrap();
    assert!(check_integrity(&s.board).is_empty(), "the repaired board is clean");
    assert_eq!(s.board.tracks.len(), 3, "renaming a duplicate keeps its track");

    assert!(s.undo());
    assert_eq!(check_integrity(&s.board), before, "one undo restores the faults exactly");
}
