//! Integrity repair (T1.100): the operations that fix `check_integrity` findings, as one commit.

use std::collections::BTreeMap;
use ticad_core::repair::{repair, MissingLayer};
use ticad_core::*;
use ticad_model::integrity::{check_integrity, Kind};
use ticad_model::netgroup::{Member, NetGroup};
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
    // A net group with one member on the board and two that are not: a net and a differential pair.
    faulty.net_groups.groups.push(NetGroup {
        name: "BUS".into(),
        members: vec![Member::Net("N1".into()), Member::Net("GONE".into()), Member::DiffPair("NO_PAIR".into())],
    });
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    let kinds: Vec<Kind> = before.iter().map(|f| f.kind).collect();
    assert_eq!(kinds, vec![Kind::DuplicateUuid, Kind::ItemLayerMissing, Kind::VariantOrphan, Kind::GroupMemberMissing, Kind::GroupMemberMissing]);

    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::F_CU));
    assert!(rep.skipped.is_empty(), "every finding has a repair: {:?}", rep.skipped);
    assert_eq!(rep.actions.len(), 5, "one reply line per fix: {:?}", rep.actions);
    assert!(rep.actions.iter().any(|a| a.contains("`GONE`")), "the dropped net is named: {:?}", rep.actions);
    assert!(rep.actions.iter().any(|a| a.contains("`NO_PAIR`")), "the dropped pair is named: {:?}", rep.actions);
    s.apply(rep.ops).unwrap();
    assert!(check_integrity(&s.board).is_empty(), "the repaired board is clean");
    assert_eq!(s.board.tracks.len(), 3, "renaming a duplicate keeps its track");
    assert_eq!(s.board.net_groups.groups[0].members, vec![Member::Net("N1".into())], "the member on the board stays");

    assert!(s.undo());
    assert_eq!(check_integrity(&s.board), before, "one undo restores the faults exactly");
}

// req: REQ_UI_188
#[test]
fn duplicate_uuid_with_no_free_copy_is_reported_as_skipped() {
    let mut s = session("ui188-skip");
    let mut faulty = s.board.clone();
    // Two pads of one footprint share a uuid, and no top-level item holds it: nothing can be renamed.
    faulty.footprints[0].pads[1].uuid = "pad-1".into();
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    assert_eq!(before.iter().map(|f| f.kind).collect::<Vec<_>>(), vec![Kind::DuplicateUuid]);
    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::F_CU));
    assert!(rep.ops.is_empty() && rep.actions.is_empty(), "the board is not changed: {:?}", rep.actions);
    assert_eq!(rep.skipped, before, "the finding is reported as not repaired");
}

// req: REQ_UI_188
#[test]
fn group_members_missing_from_one_of_two_same_named_groups_are_skipped() {
    let mut s = session("ui188-dup-group");
    let mut faulty = s.board.clone();
    // Two groups named BUS. The first has a missing net at index 0; the second has a valid net at
    // index 0, which a name-only match would wrongly drop too.
    faulty.net_groups.groups.push(NetGroup { name: "BUS".into(), members: vec![Member::Net("GONE".into()), Member::Net("N1".into())] });
    faulty.net_groups.groups.push(NetGroup { name: "BUS".into(), members: vec![Member::Net("N1".into())] });
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    assert_eq!(before.iter().map(|f| f.kind).collect::<Vec<_>>(), vec![Kind::GroupMemberMissing, Kind::GroupDefinition]);
    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::F_CU));
    assert!(rep.ops.is_empty() && rep.actions.is_empty(), "no group is changed: {:?}", rep.actions);
    assert_eq!(rep.skipped.len(), before.len(), "every finding is reported as not repaired");
    assert!(before.iter().all(|f| rep.skipped.contains(f)), "{:?}", rep.skipped);
    assert_eq!(s.board.net_groups.groups[1].members, vec![Member::Net("N1".into())], "the valid member stays");
}

fn via_on(uuid: &str, layers: (LayerId, LayerId)) -> Via {
    Via {
        pos: Point::mm(3.0, 3.0),
        size: 600_000,
        drill: 300_000,
        layers,
        net: NetId(1),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.into(),
        drill_info: Default::default(),
    }
}

fn mask() -> LayerId {
    LayerId::from_name("F.Mask").unwrap()
}

// req: REQ_UI_188
#[test]
fn three_copies_of_a_uuid_are_all_renamed_and_the_board_is_clean() {
    let mut s = session("ui188-three");
    let mut faulty = s.board.clone();
    for _ in 0..3 {
        faulty.tracks.push(track("trk-dup", LayerId::F_CU));
    }
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::F_CU));
    assert!(rep.skipped.is_empty(), "every copy can be renamed: {:?}", rep.skipped);
    assert_eq!(rep.actions.len(), 2, "two copies are renamed, the last keeps the uuid: {:?}", rep.actions);
    s.apply(rep.ops).unwrap();
    assert!(check_integrity(&s.board).is_empty(), "the repaired board is clean");
    assert_eq!(s.board.tracks.len(), 3);
    assert_eq!(s.board.tracks.iter().filter(|t| t.uuid == "trk-dup").count(), 1);
    assert!(s.board.tracks.by_uuid("trk-dup").is_some(), "the surviving copy is findable by uuid");
    assert!(s.undo());
    assert_eq!(check_integrity(&s.board), before, "one undo restores the faults exactly");
}

// req: REQ_UI_188
#[test]
fn surviving_copy_is_editable_by_uuid_after_repair() {
    let mut s = session("ui188-edit");
    let mut faulty = s.board.clone();
    faulty.tracks.push(track("trk-dup", LayerId::F_CU));
    faulty.tracks.push(track("trk-dup", LayerId::F_CU));
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::F_CU));
    s.apply(rep.ops).unwrap();
    // The copy that kept the uuid is found by it, and an edit by uuid changes that copy.
    let mut t = s.board.tracks.iter().find(|t| t.uuid == "trk-dup").unwrap().clone();
    t.width = 300_000;
    s.apply(vec![Op::Replace(Item::Track(t))]).expect("the surviving copy is found by uuid");
    s.apply(vec![Op::SetNet { uuid: "trk-dup".into(), net: "N1".into() }]).expect("the surviving copy is found by uuid");
    assert_eq!(s.board.tracks.iter().filter(|t| t.uuid == "trk-dup").count(), 1);
    assert_eq!(s.board.tracks.iter().find(|t| t.uuid == "trk-dup").unwrap().width, 300_000);
    assert!(check_integrity(&s.board).is_empty());
}

// req: REQ_UI_188
#[test]
fn via_with_two_missing_ends_gets_one_finding_and_one_fix() {
    let mut s = session("ui188-via");
    let mut faulty = s.board.clone();
    faulty.vias.push(via_on("via-bad", (mask(), LayerId::from_name("B.Mask").unwrap())));
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    assert_eq!(before.len(), 2, "one finding per missing end: {before:?}");
    let rep = repair(&s.board, &before, MissingLayer::Remove);
    assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
    assert_eq!(rep.ops.len(), 1, "one removal: {:?}", rep.ops);
    assert_eq!(rep.actions.len(), 1, "{:?}", rep.actions);
    s.apply(rep.ops).expect("the repair commit applies");
    assert!(check_integrity(&s.board).is_empty());
    assert!(s.board.vias.is_empty());
}

// req: REQ_UI_188
#[test]
fn via_with_two_missing_ends_moved_to_one_layer_is_reported() {
    let mut s = session("ui188-via-move");
    let mut faulty = s.board.clone();
    faulty.vias.push(via_on("via-bad", (mask(), mask())));
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::B_CU));
    assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
    assert_eq!(rep.ops.len(), 1, "one replace per via: {:?}", rep.ops);
    assert_eq!(rep.actions.len(), 1, "one line per via: {:?}", rep.actions);
    assert!(rep.actions[0].contains("no layer"), "the zero-length span is said: {:?}", rep.actions);
    s.apply(rep.ops).unwrap();
    assert!(check_integrity(&s.board).is_empty());
    assert_eq!(s.board.vias.iter().next().unwrap().layers, (LayerId::B_CU, LayerId::B_CU));
}

// req: REQ_UI_188
#[test]
fn duplicated_uuid_on_a_missing_layer_is_fixed_on_every_copy() {
    let mut s = session("ui188-dup-layer");
    let mut faulty = s.board.clone();
    faulty.tracks.push(track("trk-both", mask()));
    faulty.tracks.push(track("trk-both", LayerId::F_CU));
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    let rep = repair(&s.board, &before, MissingLayer::Move(LayerId::F_CU));
    assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
    s.apply(rep.ops).unwrap();
    assert!(check_integrity(&s.board).is_empty(), "the repaired board is clean");
    assert_eq!(s.board.tracks.len(), 2);
    assert!(s.board.tracks.iter().all(|t| t.layer == LayerId::F_CU), "every copy is on the target layer");
}

// req: REQ_UI_188
#[test]
fn duplicated_uuid_on_a_missing_layer_with_remove_keeps_the_other_copy() {
    let mut s = session("ui188-dup-remove");
    let mut faulty = s.board.clone();
    faulty.tracks.push(track("trk-both", LayerId::F_CU));
    faulty.tracks.push(track("trk-both", mask()));
    faulty.tracks.push(track("trk-both", LayerId::F_CU));
    s.replace_board(faulty);

    let before = check_integrity(&s.board);
    let rep = repair(&s.board, &before, MissingLayer::Remove);
    assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
    s.apply(rep.ops).expect("the repair commit applies");
    assert!(check_integrity(&s.board).is_empty());
    assert_eq!(s.board.tracks.len(), 2, "the bad copy is deleted, the two good copies stay");
}
