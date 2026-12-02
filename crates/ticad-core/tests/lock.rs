//! Lock enforcement in `Session` (T2.401).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::lock;
use ticad_core::ops::ItemRef;
use ticad_core::{Op, Session};
use ticad_model::annot::TextItem;
use ticad_model::board::{Graphic, GraphicGeom, Shape, Zone};
use ticad_model::item::{Item, ItemKind};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;

struct TempBoard {
    dir: PathBuf,
    file: PathBuf,
}

impl TempBoard {
    fn copy_of(name: &str) -> TempBoard {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_core_lock_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards")
            .join(format!("{name}/{name}.kicad_pcb"));
        let file = dir.join(format!("{name}.kicad_pcb"));
        std::fs::copy(&src, &file).expect("copy corpus board");
        TempBoard { dir, file }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

// req: REQ_UI_169
#[test]
fn req_ui_169_locked_item_rejects_move_and_delete_in_session() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut s = Session::open(&tb.file).unwrap();

    let fp = s.board.footprints[0].clone();
    let trk = s.board.tracks[0].clone();
    let via = s.board.vias[0].clone();

    // Lock footprint, track, and via in one commit.
    s.apply(vec![Op::SetLocked {
        items: vec![
            ItemRef::new(ItemKind::Footprint, &fp.uuid),
            ItemRef::new(ItemKind::Track, &trk.uuid),
            ItemRef::new(ItemKind::Via, &via.uuid),
        ],
        locked: true,
    }])
    .unwrap();

    assert!(lock::is_locked(&s.board, &fp.uuid));
    assert!(lock::is_locked(&s.board, &trk.uuid));
    assert!(lock::is_locked(&s.board, &via.uuid));

    // Moving or deleting locked footprint is rejected and names the item.
    let err = s
        .apply(vec![Op::PlaceFootprint {
            reference: fp.reference.clone(),
            pos: Point::mm(10.0, 10.0),
            angle: 0.0,
        }])
        .unwrap_err();
    assert!(err.0.contains(&fp.reference) || err.0.contains(&fp.uuid), "got: {}", err.0);

    let err = s
        .apply(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, &fp.uuid))])
        .unwrap_err();
    assert!(err.0.contains(&fp.reference) || err.0.contains(&fp.uuid), "got: {}", err.0);

    // Deleting or reshaping locked track is rejected and names the track.
    let err = s
        .apply(vec![Op::RemoveTrack { uuid: trk.uuid.clone() }])
        .unwrap_err();
    assert!(err.0.contains(&trk.uuid), "got: {}", err.0);

    let mut moved_trk = trk.clone();
    moved_trk.width = 500_000;
    let err = s.apply(vec![Op::Replace(Item::Track(moved_trk))]).unwrap_err();
    assert!(err.0.contains(&trk.uuid), "got: {}", err.0);

    // Deleting or moving locked via is rejected and names the via.
    let err = s
        .apply(vec![Op::RemoveVia { uuid: via.uuid.clone() }])
        .unwrap_err();
    assert!(err.0.contains(&via.uuid), "got: {}", err.0);

    let mut moved_via = via.clone();
    moved_via.pos = Point::mm(20.0, 20.0);
    let err = s.apply(vec![Op::Replace(Item::Via(moved_via))]).unwrap_err();
    assert!(err.0.contains(&via.uuid), "got: {}", err.0);

    // Explicit override flag allows mutation (e.g. netlist update).
    s.apply_with_lock_override(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, &fp.uuid))])
        .unwrap();
    assert!(s.board.footprints.by_uuid(&fp.uuid).is_none());
}

// req: REQ_UI_169
#[test]
fn req_ui_169_unlock_restores_editing_in_session() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut s = Session::open(&tb.file).unwrap();

    let fp = s.board.footprints[0].clone();
    let trk = s.board.tracks[0].clone();

    s.apply(vec![Op::SetLocked {
        items: vec![
            ItemRef::new(ItemKind::Footprint, &fp.uuid),
            ItemRef::new(ItemKind::Track, &trk.uuid),
        ],
        locked: true,
    }])
    .unwrap();

    assert!(s
        .apply(vec![Op::PlaceFootprint {
            reference: fp.reference.clone(),
            pos: Point::mm(15.0, 15.0),
            angle: 0.0,
        }])
        .is_err());

    // Unlock restores editing.
    s.apply(vec![Op::SetLocked {
        items: vec![
            ItemRef::new(ItemKind::Footprint, &fp.uuid),
            ItemRef::new(ItemKind::Track, &trk.uuid),
        ],
        locked: false,
    }])
    .unwrap();

    assert!(!lock::is_locked(&s.board, &fp.uuid));
    assert!(!lock::is_locked(&s.board, &trk.uuid));

    s.apply(vec![Op::PlaceFootprint {
        reference: fp.reference.clone(),
        pos: Point::mm(15.0, 15.0),
        angle: 0.0,
    }])
    .unwrap();
    s.apply(vec![Op::RemoveTrack { uuid: trk.uuid.clone() }])
        .unwrap();
}

// req: REQ_BRD_110
#[test]
fn req_brd_110_bulk_lock_is_one_undo_step_in_session() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut s = Session::open(&tb.file).unwrap();

    // Ensure at least 50 mixed items exist on the board (tracks, vias, footprints, graphics, zones, texts).
    let mut mixed: Vec<ItemRef> = Vec::new();
    for f in s.board.footprints.iter().take(10) {
        mixed.push(ItemRef::new(ItemKind::Footprint, &f.uuid));
    }
    for t in s.board.tracks.iter().take(15) {
        mixed.push(ItemRef::new(ItemKind::Track, &t.uuid));
    }
    for v in s.board.vias.iter().take(10) {
        mixed.push(ItemRef::new(ItemKind::Via, &v.uuid));
    }
    let mut extra_ops = Vec::new();
    let mut idx = 0usize;
    while mixed.len() < 50 {
        idx += 1;
        let uuid = format!("bulk-lock-extra-{idx}");
        match idx % 3 {
            0 => {
                extra_ops.push(Op::Add(Item::Zone(Zone {
                    net: s.board.tracks[0].net,
                    layers: LayerSet::single(LayerId::F_CU),
                    name: format!("Z{idx}"),
                    priority: 0,
                    outline: vec![vec![Point::mm(0.0, 0.0), Point::mm(5.0, 0.0), Point::mm(5.0, 5.0)]],
                    fills: Default::default(),
                    clearance: 200_000,
                    min_thickness: 200_000,
                    thermal_gap: 200_000,
                    thermal_bridge_width: 200_000,
                    keepout: None,
                    pad_connection: Default::default(),
                    island_removal: 0,
                    min_island_area: 0.0,
                    filled: false,
                    teardrop: false,
                    smoothing: None,
                    uuid: uuid.clone(),
                })));
                mixed.push(ItemRef::new(ItemKind::Zone, uuid));
            }
            1 => {
                extra_ops.push(Op::Add(Item::Graphic(Graphic {
                    geom: GraphicGeom::Simple(Shape::Segment {
                        a: Point::mm(0.0, 0.0),
                        b: Point::mm(1.0, 1.0),
                    }),
                    layer: LayerId::F_SILKS,
                    width: 150_000,
                    filled: false,
                    net: Default::default(),
                    uuid: uuid.clone(),
                })));
                mixed.push(ItemRef::new(ItemKind::Graphic, uuid));
            }
            _ => {
                let t = TextItem { uuid: uuid.clone(), text: format!("T{idx}"), ..Default::default() };
                extra_ops.push(Op::Add(Item::Text(t)));
                mixed.push(ItemRef::new(ItemKind::Text, uuid));
            }
        }
    }
    if !extra_ops.is_empty() {
        s.apply(extra_ops).unwrap();
    }
    assert_eq!(mixed.len(), 50);

    let hist_before = s.history().len();
    s.apply(vec![Op::SetLocked {
        items: mixed.clone(),
        locked: true,
    }])
    .unwrap();
    assert_eq!(s.history().len(), hist_before + 1, "bulk lock must be one undo step");

    for r in &mixed {
        assert!(lock::is_locked(&s.board, &r.uuid), "item {} should be locked", r.uuid);
    }

    // One undo unlocks all 50 mixed items.
    assert!(s.undo());
    for r in &mixed {
        assert!(!lock::is_locked(&s.board, &r.uuid), "item {} should be unlocked after undo", r.uuid);
    }

    // One redo re-locks all 50 mixed items.
    assert!(s.redo());
    for r in &mixed {
        assert!(lock::is_locked(&s.board, &r.uuid), "item {} should be locked after redo", r.uuid);
    }
}

#[test]
fn locked_zone_and_graphic_persist_across_save_and_reload() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut s = Session::open(&tb.file).unwrap();

    let zone_uuid = "persist-locked-zone".to_string();
    let graphic_uuid = "persist-locked-graphic".to_string();
    s.apply(vec![
        Op::Add(Item::Zone(Zone {
            net: s.board.tracks[0].net,
            layers: LayerSet::single(LayerId::F_CU),
            name: "ZLOCK".into(),
            priority: 0,
            outline: vec![vec![Point::mm(0.0, 0.0), Point::mm(5.0, 0.0), Point::mm(5.0, 5.0)]],
            fills: Default::default(),
            clearance: 200_000,
            min_thickness: 200_000,
            thermal_gap: 200_000,
            thermal_bridge_width: 200_000,
            keepout: None,
            pad_connection: Default::default(),
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: zone_uuid.clone(),
        })),
        Op::Add(Item::Graphic(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment {
                a: Point::mm(0.0, 0.0),
                b: Point::mm(2.0, 2.0),
            }),
            layer: LayerId::F_SILKS,
            width: 150_000,
            filled: false,
            net: Default::default(),
            uuid: graphic_uuid.clone(),
        })),
    ])
    .unwrap();

    s.apply(vec![Op::SetLocked {
        items: vec![
            ItemRef::new(ItemKind::Zone, &zone_uuid),
            ItemRef::new(ItemKind::Graphic, &graphic_uuid),
        ],
        locked: true,
    }])
    .unwrap();
    s.save(None).unwrap();

    let mut reopened = Session::open(&tb.file).unwrap();
    assert!(lock::is_locked(&reopened.board, &zone_uuid), "locked zone must persist");
    assert!(lock::is_locked(&reopened.board, &graphic_uuid), "locked graphic must persist");

    // Unlocking also persists across save and reload.
    reopened
        .apply(vec![Op::SetLocked {
            items: vec![
                ItemRef::new(ItemKind::Zone, &zone_uuid),
                ItemRef::new(ItemKind::Graphic, &graphic_uuid),
            ],
            locked: false,
        }])
        .unwrap();
    reopened.save(None).unwrap();

    let reopened2 = Session::open(&tb.file).unwrap();
    assert!(!lock::is_locked(&reopened2.board, &zone_uuid), "unlocked zone must persist");
    assert!(!lock::is_locked(&reopened2.board, &graphic_uuid), "unlocked graphic must persist");
}

#[test]
fn property_only_replace_allowed_and_undo_for_override_not_lock_gated() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut s = Session::open(&tb.file).unwrap();
    let fp = s.board.footprints[0].clone();

    s.apply(vec![Op::SetLocked {
        items: vec![ItemRef::new(ItemKind::Footprint, &fp.uuid)],
        locked: true,
    }])
    .unwrap();

    // Property-only Replace (changing value) on a locked footprint is allowed.
    let mut prop_fp = fp.clone();
    prop_fp.value = "LOCKED_PROP_VAL".into();
    s.apply(vec![Op::Replace(Item::Footprint(prop_fp))]).unwrap();
    assert_eq!(s.board.footprints.by_uuid(&fp.uuid).map(|i| s.board.footprints[i].value.as_str()), Some("LOCKED_PROP_VAL"));

    // Override commit that moves a locked footprint can be undone and redone via undo_for/redo_for.
    let mut moved_fp = s.board.footprints[s.board.footprints.by_uuid(&fp.uuid).unwrap()].clone();
    moved_fp.pos = Point::mm(99.0, 99.0);
    s.apply_with_lock_override(vec![Op::Replace(Item::Footprint(moved_fp))])
        .unwrap();
    let user = 0;
    assert!(s.undo_for(user).unwrap(), "undo_for of override commit must succeed");
    assert_eq!(s.board.footprints[s.board.footprints.by_uuid(&fp.uuid).unwrap()].pos, fp.pos);
    assert!(s.redo_for(user).unwrap(), "redo_for of override commit must succeed");
    assert_eq!(s.board.footprints[s.board.footprints.by_uuid(&fp.uuid).unwrap()].pos, Point::mm(99.0, 99.0));

    // Refusing to lock a kind whose lock state is not persisted (e.g. Pad).
    let pad_uuid = fp.pads[0].uuid.clone();
    let err = s
        .apply(vec![Op::SetLocked {
            items: vec![ItemRef::new(ItemKind::Pad, &pad_uuid)],
            locked: true,
        }])
        .unwrap_err();
    assert!(err.0.contains("not persisted"), "got: {}", err.0);
}
