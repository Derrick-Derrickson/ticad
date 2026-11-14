//! T1.003: item kinds, reflection and module layout.

use ticad_model::*;

fn round_trip<T: Reflect + Clone + PartialEq + std::fmt::Debug>(item: &T) {
    assert!(!T::properties().is_empty());
    let mut copy = item.clone();
    for p in T::properties() {
        let v = item.get(p.name).unwrap();
        match p.set {
            Some(_) => copy.set(p.name, v).unwrap(),
            None => assert_eq!(copy.set(p.name, v), Err(ValueError::ReadOnly(p.name))),
        }
    }
    assert_eq!(&copy, item);
}

fn pad() -> Pad {
    Pad {
        number: "3".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: Point { x: 1_000_000, y: 2_000_000 },
        angle: 90.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::EMPTY,
        net: NetId(2),
        clearance: Some(150_000),
        mask_margin: None,
        unused: UnusedLayers::default(),
        zone_connect: None,
        thermal_gap: Some(250_000),
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        uuid: "p-1".into(),
    }
}

fn footprint() -> Footprint {
    Footprint {
        lib_id: "R:0603".into(),
        reference: "R1".into(),
        value: "10k".into(),
        pos: Point { x: 5_000_000, y: 6_000_000 },
        angle: 180.0,
        layer: LayerId::B_CU,
        locked: true,
        pads: vec![pad()],
        graphics: vec![],
        net_tie_groups: vec![],
        attrs: vec![],
        props: vec![],
        uuid: "f-1".into(),
    }
}

fn track() -> Track {
    Track {
        geom: TrackGeom::Arc {
            start: Point { x: 0, y: 0 },
            mid: Point { x: 1_000_000, y: 500_000 },
            end: Point { x: 2_000_000, y: 0 },
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        locked: false,
        uuid: "t-1".into(),
    }
}

fn via() -> Via {
    Via {
        pos: Point { x: 3_000_000, y: 4_000_000 },
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId(1),
        locked: true,
        unused: UnusedLayers::default(),
        uuid: "v-1".into(),
    }
}

fn zone() -> Zone {
    Zone {
        net: NetId(1),
        layers: LayerSet::EMPTY,
        name: "gnd".into(),
        priority: 2,
        outline: vec![],
        fills: vec![],
        clearance: 200_000,
        min_thickness: 150_000,
        thermal_gap: 300_000,
        thermal_bridge_width: 400_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 2,
        min_island_area: 10.5,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "z-1".into(),
    }
}

fn graphic() -> Graphic {
    Graphic {
        geom: GraphicGeom::Poly(vec![]),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: true,
        net: NetId::NONE,
        uuid: "g-1".into(),
    }
}

#[test]
fn reflect_round_trip_existing_kinds() {
    round_trip(&track());
    round_trip(&via());
    round_trip(&pad());
    round_trip(&footprint());
    round_trip(&zone());
    round_trip(&graphic());
}

#[test]
fn reflect_set_changes_value_and_rejects_wrong_type() {
    let mut t = track();
    t.set("Width", Value::Length(300_000)).unwrap();
    assert_eq!(t.width, 300_000);
    assert!(matches!(t.set("Width", Value::Bool(true)), Err(ValueError::Type { .. })));
    assert!(matches!(t.set("Nope", Value::Bool(true)), Err(ValueError::UnknownProperty(_))));
    let w = Track::property("Width").unwrap();
    assert_eq!((w.ty, w.unit), (ValueType::Length, Unit::Length));
}

#[test]
fn item_enum_covers_every_board_field() {
    let mut b = Board::new();
    b.tracks.push(track());
    b.vias.push(via());
    b.footprints.push(footprint());
    b.zones.push(zone());
    b.graphics.push(graphic());
    b.stackups.push(Default::default());
    b.padstacks.push(Default::default());
    b.pad_shapes.push(Default::default());
    b.areas.push(Default::default());
    b.variants.push(Default::default());
    b.groups.push(Default::default());
    b.fab_notes.push(Default::default());
    b.regions.push(Default::default());
    b.texts.push(Default::default());
    b.dimensions.push(Default::default());
    b.tables.push(Default::default());
    b.barcodes.push(Default::default());
    let mut seen = std::collections::HashSet::new();
    for kind in ItemKind::ALL {
        let ids = b.item_ids(kind);
        assert_eq!(ids.len(), 1, "{kind:?}");
        let item = b.item(ids[0]).unwrap_or_else(|| panic!("{kind:?} missing"));
        assert_eq!(item.kind(), kind);
        seen.insert(kind);
    }
    assert_eq!(seen.len(), ItemKind::ALL.len());
    assert_eq!(b.item(ItemId::pad(0, 0)).unwrap().uuid(), "p-1");
    assert!(b.item(ItemId::new(ItemKind::Track, 5)).is_none());
}
