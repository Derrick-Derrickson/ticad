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
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "pad-2"))))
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
        fills: vec![],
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

/// A new item of `kind` (uuid "new-<kind>") for the board `b`, and a changed copy of it.
fn sample(b: &Board, kind: ItemKind) -> (Item, Item) {
    let id = format!("new-{}", kind.name());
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
                uuid: id,
            };
            (Item::Via(v.clone()), Item::Via(Via { pos: Point::mm(8.0, 8.0), ..v }))
        }
        ItemKind::Pad => {
            let p = Pad { uuid: id, number: "3".into(), pos: Point::mm(11.0, 12.0), ..b.footprints[0].pads[0].clone() };
            (Item::Pad(p.clone()), Item::Pad(Pad { pos: Point::mm(12.0, 14.0), ..p }))
        }
        ItemKind::Footprint => {
            let mut f = b.footprints[0].clone();
            f.uuid = id;
            f.reference = "R2".into();
            f.pads[0].uuid = "fp2-pad-1".into();
            f.pads[1].uuid = "fp2-pad-2".into();
            f.graphics[0].uuid = "fp2-g-1".into();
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
        ItemKind::Stackup => (Item::Stackup(stack::Stackup { uuid: id }), Item::Stackup(stack::Stackup { uuid: format!("new-{}", kind.name()) })),
        ItemKind::Padstack => same(Item::Padstack(padstack::Padstack { uuid: id })),
        ItemKind::PadShape => same(Item::PadShape(padshape::PadShapeDef { uuid: id })),
        ItemKind::Area => same(Item::Area(area::Area { uuid: id })),
        ItemKind::Variant => same(Item::Variant(variant::Variant { uuid: id })),
        ItemKind::Group => same(Item::Group(group::Group { uuid: id })),
        ItemKind::FabNote => same(Item::FabNote(fab::FabNote { uuid: id })),
        ItemKind::Region => same(Item::Region(region::Region { uuid: id })),
        ItemKind::Text => same(Item::Text(annot::TextItem { uuid: id })),
        ItemKind::Dimension => same(Item::Dimension(annot::Dimension { uuid: id })),
        ItemKind::Table => same(Item::Table(annot::Table { uuid: id })),
        ItemKind::Barcode => same(Item::Barcode(annot::Barcode { uuid: id })),
    }
}

/// Kinds that hold only a uuid today have nothing to change.
fn same(i: Item) -> (Item, Item) {
    (i.clone(), i)
}

/// Every item of a kind, sorted by uuid (undo of a removal re-appends, so order is not compared).
fn items(b: &Board, kind: ItemKind) -> Vec<Item> {
    let mut v: Vec<Item> = b.item_ids(kind).into_iter().map(|id| b.item(id).unwrap()).collect();
    v.sort_by(|a, b| a.uuid().cmp(b.uuid()));
    v
}

fn with(mut base: Vec<Item>, extra: &Item) -> Vec<Item> {
    base.push(extra.clone());
    base.sort_by(|a, b| a.uuid().cmp(b.uuid()));
    base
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
        let (new, changed) = sample(&s.board, kind);
        let r = ItemRef::new(kind, new.uuid());
        let s0 = items(&s.board, kind);
        let s1 = with(s0.clone(), &new);
        let s2 = with(s0.clone(), &changed);
        let s3 = s0.clone();
        let at = |s: &Session, want: &Vec<Item>, step: &str| assert_eq!(&items(&s.board, kind), want, "{kind:?}: {step}");

        let add = add_op(&s.board, &new);
        s.apply(vec![add]).unwrap();
        at(&s, &s1, "after add");
        s.apply(vec![Op::Replace(changed.clone())]).unwrap();
        at(&s, &s2, "after replace");
        s.apply(vec![Op::Remove(r.clone())]).unwrap();
        at(&s, &s3, "after remove");

        assert!(s.undo());
        at(&s, &s2, "undo remove");
        assert!(s.undo());
        at(&s, &s1, "undo replace");
        assert!(s.undo());
        at(&s, &s0, "undo add");
        assert!(!s.undo());

        assert!(s.redo());
        at(&s, &s1, "redo add");
        assert!(s.redo());
        at(&s, &s2, "redo replace");
        assert!(s.redo());
        at(&s, &s3, "redo remove");
        assert!(!s.redo());
    }
}

// req: REQ_UI_174
#[test]
fn req_ui_174_footprint_graphic_and_setting_undo() {
    let mut s = session("fpg");
    let all0 = s.board.footprints[0].graphics.clone();
    let g0 = all0.iter().find(|g| g.uuid == "fpg-1").unwrap().clone();
    let g1 = Graphic { width: 300_000, ..g0.clone() };
    s.apply(vec![Op::Replace(Item::Graphic(g1.clone()))]).unwrap();
    assert!(s.board.footprints[0].graphics.contains(&g1));
    s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Graphic, "fpg-1"))]).unwrap();
    assert_eq!(s.board.footprints[0].graphics.len(), all0.len() - 1);
    assert!(s.undo() && s.undo());
    assert_eq!(s.board.footprints[0].graphics, all0);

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
    let rev = s.rev();
    let t = track("t1", Point::mm(1.0, 1.0), Point::mm(2.0, 1.0));
    let r = s.apply(vec![
        Op::Add(Item::Track(t.clone())),
        Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(5) },
        Op::Remove(ItemRef::new(ItemKind::Via, "missing")),
    ]);
    assert!(r.is_err());
    assert!(s.board.tracks.is_empty());
    assert_ne!(s.board.rules.clearance, 5);
    assert_eq!(s.rev(), rev);
    // A duplicate uuid is rejected too.
    s.apply(vec![Op::Add(Item::Track(t.clone()))]).unwrap();
    assert!(s.apply(vec![Op::Add(Item::Track(t))]).is_err());
    assert_eq!(s.board.tracks.len(), 1);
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
        assert_eq!(inv2, op, "inverse of the inverse is the op");
        assert_eq!(b.tracks, state.tracks);
        assert_eq!(b.rules.min_track_width, state.rules.min_track_width);
        // Put the op back so the next one sees its effect.
        ops::apply(&mut b, op).unwrap();
    }
    assert!(b.tracks.is_empty());
    assert_eq!(b.rules.min_track_width, 77_000);
    assert_eq!(before.tracks, b.tracks);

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
