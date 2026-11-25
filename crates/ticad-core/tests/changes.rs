//! Change sets published after each commit (T1.056, ARCH_CORE_003).

use std::collections::HashSet;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use ticad_core::ops::ItemRef;
use ticad_core::*;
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
    let dir = std::env::temp_dir().join(format!("ticad-changes-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("t.kicad_pcb");
    std::fs::write(&p, PCB).unwrap();
    let s = Session::open(&p).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    s
}

fn track(s: &mut Session, uuid: &str, net: &str) -> Track {
    let net = s.board.intern_net(net);
    Track {
        geom: TrackGeom::Segment { a: Point::mm(1.0, 1.0), b: Point::mm(4.0, 1.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: uuid.into(),
    }
}

fn via(uuid: &str) -> Via {
    Via {
        pos: Point::mm(3.0, 3.0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId(1),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.into(),
        drill_info: Default::default(),
    }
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

/// Apply one group as one commit and return the change set the subscriber received for it.
fn commit(s: &mut Session, rx: &Receiver<Arc<ChangeSet>>, group: Vec<Op>) -> Arc<ChangeSet> {
    s.apply(group).unwrap();
    rx.recv().unwrap()
}

fn set(v: &[ItemRef]) -> HashSet<ItemRef> {
    v.iter().cloned().collect()
}

fn item(kind: ItemKind, uuid: &str) -> ItemRef {
    ItemRef::new(kind, uuid)
}

/// The layers a change set touched (panics on a whole-board change).
fn layers_of(c: &ChangeSet) -> HashSet<LayerId> {
    c.layer_areas.as_ref().expect("not a whole-board change").keys().copied().collect()
}

fn layer(name: &str) -> LayerId {
    LayerId::from_name(name).unwrap()
}

#[test]
fn changeset_lists_items_nets_and_rects_for_each_op_kind() {
    let mut s = session("kinds");
    let rx = s.subscribe();

    // Added track: its net, a non-empty area, and only its own layer.
    let t = track(&mut s, "t-1", "N1");
    let c = commit(&mut s, &rx, vec![Op::AddTrack(t)]);
    assert_eq!(c.added, vec![item(ItemKind::Track, "t-1")]);
    assert!(c.removed.is_empty() && c.modified.is_empty());
    assert!(c.nets.contains("N1"));
    assert!(!c.is_whole_board() && !c.area.unwrap().is_empty());
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU]));

    // Added via (F.Cu to B.Cu gives both) and graphic (F.Cu).
    let c = commit(&mut s, &rx, vec![Op::AddVia(via("v-1")), Op::Add(Item::Graphic(graphic("g-1")))]);
    assert_eq!(set(&c.added), set(&[item(ItemKind::Via, "v-1"), item(ItemKind::Graphic, "g-1")]));
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU, LayerId::B_CU]));

    // Net change: modified track, both nets named.
    let c = commit(&mut s, &rx, vec![Op::SetNet { uuid: "t-1".into(), net: "N2".into() }]);
    assert_eq!(c.modified, vec![item(ItemKind::Track, "t-1")]);
    assert!(c.nets.contains("N1") && c.nets.contains("N2"));
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU]));

    // Footprint placement: modified footprint, on the layers of its pads and graphics, and the
    // nets of all its pads (R1's pad 1 is on N1).
    let c = commit(&mut s, &rx, vec![Op::PlaceFootprint { reference: "R1".into(), pos: Point::mm(20.0, 20.0), angle: 0.0 }]);
    assert_eq!(c.modified, vec![item(ItemKind::Footprint, "fp-1")]);
    assert!(c.nets.contains("N1"));
    // The graphics are the silk outline and the Reference/Value texts (F.SilkS, F.Fab).
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU, layer("F.SilkS"), layer("F.Fab")]));

    // Pad net: modified footprint, on the pad's layer.
    let c = commit(&mut s, &rx, vec![Op::SetPadNet { reference: "R1".into(), pad: "2".into(), net: "N1".into() }]);
    assert_eq!(c.modified, vec![item(ItemKind::Footprint, "fp-1")]);
    assert!(c.nets.contains("N1"));
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU]));

    // Pad added to the footprint.
    let mut pad = s.board.footprints[0].pads[0].clone();
    pad.uuid = "pad-3".into();
    pad.number = "3".into();
    let c = commit(&mut s, &rx, vec![Op::AddPad { footprint: "fp-1".into(), pad }]);
    assert_eq!(c.added, vec![item(ItemKind::Pad, "pad-3")]);

    // Replace a graphic in place.
    let mut g = graphic("g-1");
    g.width = 150_000;
    let c = commit(&mut s, &rx, vec![Op::Replace(Item::Graphic(g))]);
    assert_eq!(c.modified, vec![item(ItemKind::Graphic, "g-1")]);

    // Zone added, then its fills changed: the zone net is named.
    let c = commit(&mut s, &rx, vec![Op::Add(Item::Zone(zone("z-1")))]);
    assert_eq!(c.added, vec![item(ItemKind::Zone, "z-1")]);
    let c = commit(&mut s, &rx, vec![Op::SetZoneFills { uuid: "z-1".into(), fills: Default::default() }]);
    assert_eq!(c.modified, vec![item(ItemKind::Zone, "z-1")]);
    assert!(c.nets.contains("N1"));

    // Removals report the item, the net it carried, and the area and layers it occupied.
    let c = commit(&mut s, &rx, vec![Op::Remove(item(ItemKind::Graphic, "g-1"))]);
    assert_eq!(c.removed, vec![item(ItemKind::Graphic, "g-1")]);
    assert!(!c.area.unwrap().is_empty());
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU]));
    let c = commit(&mut s, &rx, vec![Op::RemoveVia { uuid: "v-1".into() }]);
    assert_eq!(c.removed, vec![item(ItemKind::Via, "v-1")]);
    assert!(c.nets.contains("N1"));
    assert!(!c.area.unwrap().is_empty());
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU, LayerId::B_CU]));
    let c = commit(&mut s, &rx, vec![Op::RemoveTrack { uuid: "t-1".into() }]);
    assert_eq!(c.removed, vec![item(ItemKind::Track, "t-1")]);
    assert!(c.nets.contains("N2"));
    assert!(!c.area.unwrap().is_empty());
    assert_eq!(layers_of(&c), HashSet::from([LayerId::F_CU]));

    // A design setting changes the whole board: explicit, not an empty rectangle.
    let c = commit(&mut s, &rx, vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(123_000) }]);
    assert!(c.is_whole_board());
    assert!(c.settings.contains("rules.clearance"));
    assert_eq!(c.rev, s.rev());
}

#[test]
fn changeset_for_undo_is_the_inverse() {
    let mut s = session("undo");
    let rx = s.subscribe();
    let t = track(&mut s, "t-1", "N1");
    let applied = commit(
        &mut s,
        &rx,
        vec![Op::AddTrack(t), Op::Add(Item::Graphic(graphic("g-1"))), Op::SetNet { uuid: "t-1".into(), net: "N2".into() }],
    );

    assert!(s.undo());
    let undone = rx.recv().unwrap();

    assert_eq!(set(&undone.removed), set(&applied.added));
    assert_eq!(set(&undone.added), set(&applied.removed));
    assert_eq!(set(&undone.modified), set(&applied.modified));
    assert_eq!(undone.nets, applied.nets);
    assert_eq!(undone.area, applied.area);
    assert_eq!(undone.layer_areas, applied.layer_areas);
    assert_eq!(undone.rev, applied.rev + 1);

    // Redo publishes the forward change again.
    assert!(s.redo());
    let redone = rx.recv().unwrap();
    assert_eq!(set(&redone.added), set(&applied.added));
    assert_eq!(set(&redone.removed), set(&applied.removed));
    assert_eq!(redone.area, applied.area);
}

#[test]
fn subscribers_each_see_every_revision_in_order() {
    let mut s = session("subs");
    let first = s.subscribe();
    let second = s.subscribe();
    let dropped = s.subscribe();
    drop(dropped);

    for i in 0..5 {
        let t = track(&mut s, &format!("t-{i}"), "N1");
        s.apply(vec![Op::AddTrack(t)]).unwrap();
    }
    assert!(s.undo());
    assert!(s.undo());
    assert!(s.redo());

    let revs = |rx: &Receiver<Arc<ChangeSet>>| -> Vec<u64> { rx.try_iter().map(|c| c.rev).collect() };
    let expected: Vec<u64> = (1..=s.rev()).collect();
    assert_eq!(expected.len(), 8);
    assert_eq!(revs(&first), expected);
    assert_eq!(revs(&second), expected);
}
