//! Generic invertible operations over every item kind (T1.023).

use ticad_core::ops::{self, ItemRef};
use ticad_core::*;
use ticad_model::geom::{graphic_bbox, track_bbox};
use ticad_model::*;

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "B.Silkscreen") (37 "F.SilkS" user "F.Silkscreen") (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "10k" (at 0 1) (layer "F.Fab"))
    (fp_line (start -1 -1) (end 1 -1) (layer "F.SilkS") (width 0.12) (uuid "fpg-1"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-2"))))
"#;

fn session(name: &str) -> Session {
    let dir = std::env::temp_dir().join(format!("ticad-ops-generic-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("t.kicad_pcb");
    std::fs::write(&p, PCB).unwrap();
    let s = Session::open(&p).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    s
}

fn track(uuid: &str, a: Point, b: Point) -> Track {
    Track { geom: TrackGeom::Segment { a, b }, width: 250_000, layer: LayerId::F_CU, net: NetId(1), locked: false, uuid: uuid.into() }
}

fn graphic(uuid: &str) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(5.0, 0.0) }),
        layer: LayerId::F_CU,
        width: 120_000,
        filled: false,
        net: NetId::NONE,
        uuid: uuid.into(),
    }
}

fn zone(uuid: &str) -> Zone {
    let mut layers = LayerSet::EMPTY;
    layers.insert(LayerId::F_CU);
    Zone {
        net: NetId(1),
        layers,
        name: "z".into(),
        priority: 0,
        outline: vec![vec![Point::mm(0.0, 0.0), Point::mm(5.0, 0.0), Point::mm(5.0, 5.0)]],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 250_000,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: None,
        pad_connection: ZoneConnection::default(),
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    }
}

/// Give every pad and graphic of `f` a uuid of its own, derived from `id`.
fn reid(f: &mut Footprint, id: &str) {
    for (i, p) in f.pads.iter_mut().enumerate() {
        p.uuid = format!("{id}-pad-{i}");
    }
    for (i, g) in f.graphics.iter_mut().enumerate() {
        g.uuid = format!("{id}-g-{i}");
    }
}

/// A new item of `kind` with uuid `id` for the board `b`, and a changed copy of it.
fn sample(b: &Board, kind: ItemKind, id: &str) -> (Item, Item) {
    let id = id.to_owned();
    match kind {
        ItemKind::Track => {
            let t = track(&id, Point::mm(1.0, 1.0), Point::mm(4.0, 1.0));
            (Item::Track(t.clone()), Item::Track(Track { width: 300_000, ..t }))
        }
        ItemKind::Via => {
            let v = Via {
                pos: Point::mm(3.0, 3.0),
                size: 600_000,
                drill: 300_000,
                layers: (LayerId::F_CU, LayerId::B_CU),
                net: NetId(1),
                locked: false,
                unused: Default::default(),
                padstack: Default::default(),
                uuid: id,
                drill_info: Default::default(),
            };
            (Item::Via(v.clone()), Item::Via(Via { pos: Point::mm(8.0, 8.0), ..v }))
        }
        ItemKind::Pad => {
            let p = Pad { uuid: id, number: "3".into(), pos: Point::mm(11.0, 12.0), ..b.footprints[0].pads[0].clone() };
            (Item::Pad(p.clone()), Item::Pad(Pad { pos: Point::mm(12.0, 14.0), ..p }))
        }
        ItemKind::Footprint => {
            let mut f = b.footprints[0].clone();
            f.reference = format!("R-{id}");
            f.uuid = id.clone();
            reid(&mut f, &id);
            let mut g = f.clone();
            g.value = "22k".into();
            (Item::Footprint(f), Item::Footprint(g))
        }
        ItemKind::Zone => {
            let z = zone(&id);
            (Item::Zone(z.clone()), Item::Zone(Zone { name: "other".into(), ..z }))
        }
        ItemKind::Graphic => {
            let g = graphic(&id);
            (Item::Graphic(g.clone()), Item::Graphic(Graphic { width: 200_000, ..g }))
        }
        ItemKind::Stackup => same(Item::Stackup(stack::Stackup { uuid: id })),
        ItemKind::Padstack => same(Item::Padstack(padstack::Padstack { uuid: id, ..Default::default() })),
        ItemKind::PadShape => same(Item::PadShape(padshape::PadShapeDef { uuid: id })),
        ItemKind::Area => same(Item::Area(area::Area { uuid: id })),
        ItemKind::Variant => same(Item::Variant(variant::Variant { uuid: id, ..Default::default() })),
        ItemKind::Group => same(Item::Group(group::Group { uuid: id, ..Default::default() })),
        ItemKind::Generated => same(Item::Generated(group::Generated { uuid: id, ..Default::default() })),
        ItemKind::FabNote => same(Item::FabNote(fab::FabNote { uuid: id })),
        ItemKind::Region => same(Item::Region(region::BoardRegion { uuid: id, ..Default::default() })),
        ItemKind::Text => same(Item::Text(annot::TextItem { uuid: id, ..Default::default() })),
        ItemKind::Dimension => same(Item::Dimension(annot::Dimension { uuid: id, ..Default::default() })),
        ItemKind::Table => same(Item::Table(annot::Table { uuid: id, ..Default::default() })),
        ItemKind::Barcode => same(Item::Barcode(annot::Barcode { uuid: id, ..Default::default() })),
        ItemKind::Leader => {
            let l = annot::Leader { uuid: id, target: None, callout: annot::TextItem::default(), last: Point::mm(0.0, 0.0) };
            let mut m = l.clone();
            m.last = Point::mm(5.0, 6.0);
            (Item::Leader(l), Item::Leader(m))
        }
        ItemKind::WireBond => {
            let w = wire_bond::WireBond {
                uuid: id,
                die_pad: "pad-1".into(),
                finger_pad: "pad-2".into(),
                diameter: 25_000,
                material: "gold".into(),
                loop_profile: wire_bond::LoopProfile::default(),
                net: NetId(1),
            };
            let mut m = w.clone();
            m.diameter = 30_000;
            (Item::WireBond(w), Item::WireBond(m))
        }
    }
}

/// Kinds that hold only a uuid today have nothing to change.
fn same(i: Item) -> (Item, Item) {
    (i.clone(), i)
}

/// The whole board as text, in list order (`Board` has no `PartialEq`; the net index is a hash map
/// that is fully determined by `nets`, so it is left out).
fn snap(b: &Board) -> String {
    let mut b = b.clone();
    std::sync::Arc::make_mut(&mut b.net_index).clear();
    format!("{b:?}")
}

fn add_op(b: &Board, item: &Item) -> Op {
    match item {
        Item::Pad(p) => Op::AddPad { footprint: b.footprints[0].uuid.clone(), pad: p.clone() },
        i => Op::Add(i.clone()),
    }
}

// req: REQ_UI_174
#[test]
fn req_ui_174_undo_redo_every_item_kind() {
    for kind in ItemKind::ALL {
        let mut s = session(kind.name());
        // Two items of the kind already on the board (after any the file has), so removing the
        // first one is not removing the last.
        for id in ["seed-1", "seed-2"] {
            let (seed, _) = sample(&s.board, kind, id);
            let op = add_op(&s.board, &seed);
            ops::apply(&mut s.board, op).unwrap();
        }
        let (new, changed) = sample(&s.board, kind, "new");
        let r = ItemRef::new(kind, "seed-1");
        let name = |step: &str| format!("{kind:?}: {step}");

        let b0 = snap(&s.board);
        let add = add_op(&s.board, &new);
        s.apply(vec![add]).unwrap();
        let b1 = snap(&s.board);
        assert_ne!(b1, b0, "{}", name("add changes the board"));
        s.apply(vec![Op::Replace(changed.clone())]).unwrap();
        let b2 = snap(&s.board);
        s.apply(vec![Op::Remove(r.clone())]).unwrap();
        let b3 = snap(&s.board);
        assert_ne!(b3, b2, "{}", name("remove changes the board"));
        assert!(ops::find_item(&s.board, &r).is_none());

        assert!(s.undo());
        assert_eq!(snap(&s.board), b2, "{}", name("undo remove"));
        assert!(s.undo());
        assert_eq!(snap(&s.board), b1, "{}", name("undo replace"));
        assert!(s.undo());
        assert_eq!(snap(&s.board), b0, "{}", name("undo add"));
        assert!(!s.undo());

        assert!(s.redo());
        assert_eq!(snap(&s.board), b1, "{}", name("redo add"));
        assert!(s.redo());
        assert_eq!(snap(&s.board), b2, "{}", name("redo replace"));
        assert!(s.redo());
        assert_eq!(snap(&s.board), b3, "{}", name("redo remove"));
        assert!(!s.redo());
    }
}

// req: REQ_UI_174
#[test]
fn req_ui_174_footprint_graphic_and_setting_undo() {
    let mut s = session("fpg");
    let g2 = Graphic { uuid: "fpg-2".into(), ..graphic("x") };
    s.apply(vec![Op::Insert { item: Item::Graphic(g2), parent: Some("fp-1".into()), after: Some("fpg-1".into()), skip_unnamed: 0, slot: None, group: None }]).unwrap();
    let before = snap(&s.board);
    let all0 = s.board.footprints[0].graphics.clone();
    let g0 = all0.iter().find(|g| g.uuid == "fpg-1").unwrap().clone();
    let g1 = Graphic { width: 300_000, ..g0.clone() };
    s.apply(vec![Op::Replace(Item::Graphic(g1.clone()))]).unwrap();
    assert!(s.board.footprints[0].graphics.contains(&g1));
    s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Graphic, "fpg-1"))]).unwrap();
    assert_eq!(s.board.footprints[0].graphics.len(), all0.len() - 1);
    assert!(s.undo() && s.undo());
    assert_eq!(s.board.footprints[0].graphics, all0);
    assert_eq!(snap(&s.board), before);

    let c0 = s.board.rules.clearance;
    s.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(123_000) }]).unwrap();
    assert_eq!(s.board.rules.clearance, 123_000);
    assert!(s.undo());
    assert_eq!(s.board.rules.clearance, c0);
    assert!(s.redo());
    assert_eq!(s.board.rules.clearance, 123_000);
    assert!(s.apply(vec![Op::SetSetting { path: "rules.nope".into(), value: Value::Length(1) }]).is_err());
    assert!(s.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Bool(true) }]).is_err());
}

#[test]
fn ops_group_is_all_or_nothing() {
    let mut s = session("atomic");
    let t = |n: &str, y: f64| track(n, Point::mm(1.0, y), Point::mm(2.0, y));
    s.apply(vec![Op::Add(Item::Track(t("t0", 1.0))), Op::Add(Item::Track(t("t1", 2.0)))]).unwrap();
    let (rev, before) = (s.rev(), snap(&s.board));
    let r = s.apply(vec![
        Op::Remove(ItemRef::new(ItemKind::Track, "t0")),
        Op::Remove(ItemRef::new(ItemKind::Pad, "pad-1")),
        Op::Add(Item::Track(t("t2", 3.0))),
        Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(5) },
        Op::Remove(ItemRef::new(ItemKind::Via, "missing")),
    ]);
    assert!(r.is_err());
    assert_eq!(snap(&s.board), before);
    assert_eq!(s.rev(), rev);
    // A duplicate uuid is rejected too.
    assert!(s.apply(vec![Op::Add(Item::Track(t("t3", 4.0))), Op::Add(Item::Track(t("t1", 5.0)))]).is_err());
    assert_eq!(snap(&s.board), before);
}

#[test]
fn ops_replay_on_another_peer_gives_equal_boards() {
    let (mut a, mut b) = (session("peer-a"), session("peer-b"));
    let group = || {
        vec![
            Op::Add(Item::Track(track("t1", Point::mm(1.0, 1.0), Point::mm(2.0, 1.0)))),
            Op::AddPad { footprint: "fp-1".into(), pad: Pad { uuid: "pad-3".into(), number: "3".into(), ..a_pad() } },
            Op::Remove(ItemRef::new(ItemKind::Pad, "pad-1")),
        ]
    };
    fn a_pad() -> Pad {
        session("peer-pad").board.footprints[0].pads[0].clone()
    }
    a.apply(group()).unwrap();
    b.apply(group()).unwrap();
    assert_eq!(snap(&a.board), snap(&b.board));
    // A later Remove by uuid works on both.
    for s in [&mut a, &mut b] {
        s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Pad, "pad-3"))]).unwrap();
    }
    assert_eq!(snap(&a.board), snap(&b.board));
}

#[test]
fn ops_add_needs_a_uuid_from_the_caller() {
    let mut s = session("nouuid");
    let before = snap(&s.board);
    assert!(s.apply(vec![Op::Add(Item::Track(track("", Point::mm(1.0, 1.0), Point::mm(2.0, 1.0))))]).is_err());
    let pad = Pad { uuid: String::new(), ..s.board.footprints[0].pads[0].clone() };
    assert!(s.apply(vec![Op::AddPad { footprint: "fp-1".into(), pad }]).is_err());
    assert_eq!(snap(&s.board), before);
}

#[test]
fn ops_remove_and_replace_reject_an_empty_uuid() {
    let mut s = session("emptyuuid");
    let t = track("t0", Point::mm(1.0, 1.0), Point::mm(2.0, 1.0));
    s.apply(vec![Op::Add(Item::Track(t))]).unwrap();
    let (rev, before) = (s.rev(), snap(&s.board));
    for kind in [ItemKind::Graphic, ItemKind::Track, ItemKind::Pad] {
        assert!(s.apply(vec![Op::Remove(ItemRef::new(kind, ""))]).is_err());
    }
    assert!(s.apply(vec![Op::Replace(Item::Track(track("", Point::mm(0.0, 0.0), Point::mm(1.0, 0.0))))]).is_err());
    assert!(s.apply(vec![Op::Replace(Item::Graphic(graphic("")))]).is_err());
    // Inside a group the earlier ops are rolled back.
    let r = s.apply(vec![
        Op::Remove(ItemRef::new(ItemKind::Track, "t0")),
        Op::Remove(ItemRef::new(ItemKind::Graphic, "")),
    ]);
    assert!(r.is_err());
    assert_eq!(snap(&s.board), before);
    assert_eq!(s.rev(), rev);
}

#[test]
fn ops_footprint_child_uuids_must_be_unique() {
    let mut s = session("fpdup");
    let (new, _) = sample(&s.board, ItemKind::Footprint, "fp-2");
    let Item::Footprint(fp) = new else { unreachable!() };
    s.apply(vec![Op::Add(Item::Footprint(fp.clone()))]).unwrap();
    let before = snap(&s.board);

    let mut clash_pad = fp.clone();
    clash_pad.uuid = "fp-3".into();
    reid(&mut clash_pad, "fp-3");
    clash_pad.pads[0].uuid = "pad-1".into(); // belongs to fp-1
    assert!(s.apply(vec![Op::Add(Item::Footprint(clash_pad.clone()))]).is_err());

    let mut clash_gfx = fp.clone();
    clash_gfx.uuid = "fp-3".into();
    reid(&mut clash_gfx, "fp-3");
    clash_gfx.graphics[0].uuid = "fpg-1".into(); // belongs to fp-1
    assert!(s.apply(vec![Op::Add(Item::Footprint(clash_gfx))]).is_err());

    // Within one footprint, pads of one number may share a uuid (stacked pads); others may not.
    let mut stacked = fp.clone();
    stacked.uuid = "fp-3".into();
    reid(&mut stacked, "fp-3");
    let mut second = stacked.pads[0].clone();
    stacked.pads.push(second.clone());
    s.apply(vec![Op::Add(Item::Footprint(stacked.clone()))]).unwrap();
    assert!(s.undo());
    second.number = "99".into();
    *stacked.pads.last_mut().unwrap() = second;
    assert!(s.apply(vec![Op::Add(Item::Footprint(stacked))]).is_err());

    // Replace: a pad uuid owned by another footprint is rejected, its own are fine.
    let mut rep = fp.clone();
    rep.pads[0].uuid = "pad-2".into();
    assert!(s.apply(vec![Op::Replace(Item::Footprint(rep))]).is_err());
    assert!(s.apply(vec![Op::Replace(Item::Footprint(Footprint { value: "1u".into(), ..fp }))]).is_ok());
    assert_ne!(snap(&s.board), before);
    assert!(s.undo());
    assert_eq!(snap(&s.board), before);
}

#[test]
fn ops_inverse_of_inverse_is_original() {
    let s = session("inv");
    let mut b = s.board.clone();
    let before = b.clone();
    let t = track("t1", Point::mm(1.0, 1.0), Point::mm(2.0, 1.0));
    let t2 = Track { width: 400_000, ..t.clone() };
    let setting = |v| Op::SetSetting { path: "rules.min_track_width".into(), value: Value::Length(v) };

    // Each op is applied on its own, so its inverse is checked against the state it saw.
    let steps = vec![
        Op::Add(Item::Track(t.clone())),
        Op::Replace(Item::Track(t2.clone())),
        setting(77_000),
        Op::Remove(ItemRef::new(ItemKind::Track, "t1")),
    ];
    for op in steps {
        let state = b.clone();
        let inv = ops::apply(&mut b, op.clone()).unwrap();
        let inv2 = ops::apply(&mut b, inv).unwrap();
        match (&op, &inv2) {
            // Add inverts to Remove, whose inverse names a position: an insert of the same item.
            (Op::Add(i), Op::Insert { item, .. }) => assert_eq!(i, item),
            _ => assert_eq!(inv2, op, "inverse of the inverse is the op"),
        }
        assert_eq!(snap(&b), snap(&state));
        // Put the op back so the next one sees its effect.
        ops::apply(&mut b, op).unwrap();
    }
    assert!(b.tracks.is_empty());
    assert_eq!(b.rules.min_track_width, 77_000);
    assert_eq!(before.tracks, b.tracks);

    // Removing a pad or a footprint graphic inverts to an insert at the same place, and back.
    for r in [ItemRef::new(ItemKind::Pad, "pad-1"), ItemRef::new(ItemKind::Pad, "pad-2"), ItemRef::new(ItemKind::Graphic, "fpg-1")] {
        let state = b.clone();
        let op = Op::Remove(r);
        let inv = ops::apply(&mut b, op.clone()).unwrap();
        assert!(matches!(inv, Op::Insert { .. }), "{inv:?}");
        let inv2 = ops::apply(&mut b, inv).unwrap();
        assert_eq!(inv2, op);
        assert_eq!(snap(&b), snap(&state));
    }

    // Footprint pad edits invert too (the inverse restores the footprint as it was).
    let pad = Pad { uuid: "pad-3".into(), number: "3".into(), ..b.footprints[0].pads[0].clone() };
    let fp = b.footprints[0].clone();
    let inv = ops::apply(&mut b, Op::AddPad { footprint: "fp-1".into(), pad }).unwrap();
    assert_eq!(b.footprints[0].pads.len(), 3);
    let inv2 = ops::apply(&mut b, inv).unwrap();
    assert_eq!(b.footprints[0], fp);
    ops::apply(&mut b, inv2).unwrap();
    assert_eq!(b.footprints[0].pads.len(), 3);
}

fn covered(dirty: &[Rect], r: Rect) -> bool {
    dirty.iter().any(|d| d.contains(r.min) && d.contains(r.max))
}

#[test]
fn ops_dirty_rect_covers_old_and_new_bounds() {
    let mut s = session("dirty");
    let old = track("t1", Point::mm(1.0, 1.0), Point::mm(4.0, 1.0));
    let new = track("t1", Point::mm(30.0, 30.0), Point::mm(34.0, 30.0));
    let (old_box, new_box) = (track_bbox(&old), track_bbox(&new));

    let r0 = s.rev();
    s.apply(vec![Op::Add(Item::Track(old))]).unwrap();
    assert!(covered(&s.dirty_since(r0).unwrap(), old_box), "add covers the item");

    let r1 = s.rev();
    s.apply(vec![Op::Replace(Item::Track(new))]).unwrap();
    let d = s.dirty_since(r1).unwrap();
    assert!(covered(&d, old_box) && covered(&d, new_box), "replace covers old and new");

    let r2 = s.rev();
    s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Track, "t1"))]).unwrap();
    assert!(covered(&s.dirty_since(r2).unwrap(), new_box), "remove covers the item");

    let r3 = s.rev();
    assert!(s.undo());
    assert!(covered(&s.dirty_since(r3).unwrap(), new_box), "undo covers the item");

    // A board-level graphic uses its own bounds.
    let g = graphic("g1");
    let r4 = s.rev();
    s.apply(vec![Op::Add(Item::Graphic(g.clone()))]).unwrap();
    assert!(covered(&s.dirty_since(r4).unwrap(), graphic_bbox(&g)));

    // Settings affect the whole board: the dirty area is unknown.
    let r5 = s.rev();
    s.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(1) }]).unwrap();
    assert!(s.dirty_since(r5).is_none());
}

#[test]
fn ops_dirty_area_is_unknown_for_kinds_without_bounds() {
    let mut s = session("dirty-unknown");
    let r = s.rev();
    s.apply(vec![Op::Add(Item::Padstack(padstack::Padstack { uuid: "ps".into(), ..Default::default() }))]).unwrap();
    assert!(s.dirty_since(r).is_none());
}
