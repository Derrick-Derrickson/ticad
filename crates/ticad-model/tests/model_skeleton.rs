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
        mask_paste: Default::default(),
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
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: Some(250_000),
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: "p-1".into(),
    }
}

fn footprint() -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "R:0603".into(),
        reference: "R1".into(),
        value: "10k".into(),
        pos: Point { x: 5_000_000, y: 6_000_000 },
        angle: 180.0,
        layer: LayerId::B_CU,
        locked: true,
        pads: vec![pad()],
        graphics: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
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
        padstack: Default::default(),
        uuid: "v-1".into(),
        drill_info: Default::default(),
    }
}

fn zone() -> Zone {
    Zone {
        net: NetId(1),
        layers: LayerSet::EMPTY,
        name: "gnd".into(),
        priority: 2,
        outline: vec![],
        fills: Default::default(),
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

/// Writes every reflected value of `src` into `dst` (which differs in every reflected field)
/// and checks each property then reads back equal; UUID must stay read-only and unchanged.
fn transfer<T: Reflect + Clone>(src: &T, dst: &T) {
    let mut d = dst.clone();
    for p in T::properties() {
        let want = src.get(p.name).unwrap();
        let before = d.get(p.name).unwrap();
        match p.set {
            Some(_) => {
                // A pad's Test_Point reads through Fab_Property, which an earlier property may have reset.
                assert!(p.name == "Test_Point" || want != before, "fixture must differ in {}", p.name);
                d.set(p.name, want.clone()).unwrap();
                assert_eq!(d.get(p.name).unwrap(), want, "{}", p.name);
            }
            None => {
                // Only UUID and the library identity (set by stamp_identity alone) are read-only.
                assert!(matches!(p.name, "UUID" | "Library_Id" | "Library_Revision"), "unexpected read-only {}", p.name);
                assert_eq!(d.set(p.name, want), Err(ValueError::ReadOnly(p.name)));
                assert_eq!(d.get(p.name).unwrap(), before);
            }
        }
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

    let mut t = track();
    t.geom = TrackGeom::Segment { a: Point { x: 9, y: 8 }, b: Point { x: 7, y: 6 } };
    t.width = 1;
    t.layer = LayerId::B_CU;
    t.net = NetId(9);
    t.locked = true;
    transfer(&track(), &t);

    let mut v = via();
    v.pos = Point { x: 1, y: 2 };
    v.size = 1;
    v.drill = 2;
    v.layers = (LayerId::B_CU, LayerId::F_CU);
    v.net = NetId(9);
    v.locked = false;
    for (k, val) in [
        ("Padstack_Mode", "front_inner_back"),
        ("Layer_Size", "F.Cu:0.6mm"),
        ("Backdrill_Top", "stub:0.5mm,size:0.4mm"),
        ("Backdrill_Bottom", "stub:0.6mm,size:0.5mm"),
        ("Post_Machining_Top", "counterbore,size:1mm,depth:0.5mm,angle:0"),
        ("Post_Machining_Bottom", "countersink,size:1mm,depth:0.5mm,angle:90"),
        ("Test_Point", "assembly:B.Cu"),
        ("Anti_Pad", "F.Cu:circle:1.4mm"),
        ("Thermal_Shape", "F.Cu:rect:1.6x1.2mm"),
        ("Keepout_Shape", "F.Cu:oval:1.8x1.2mm"),
        ("Drill_Tolerance", "+0.05/-0.02"),
        ("Drill_Symbol", "X"),
    ] {
        v.set(k, Value::Str(val.into())).unwrap();
    }
    transfer(&via(), &v);

    let mut p = pad();
    p.number = "9".into();
    p.kind = PadKind::ThruHole;
    p.pos = Point { x: 5, y: 5 };
    p.angle = 45.0;
    p.size = (1, 2);
    p.layers = LayerSet::single(LayerId::F_CU);
    p.net = NetId(9);
    p.clearance = None;
    p.mask_margin = Some(5);
    p.mask_paste = ticad_model::pad::MaskPaste {
        paste_margin: Some(3),
        paste_ratio: Some(0.25),
        mask_on: ticad_model::pad::SideSetting { front: Some(false), back: Some(true) },
        paste_on: ticad_model::pad::SideSetting { front: Some(true), back: Some(false) },
    };
    p.thermal_gap = None;
    p.thermal_bridge_width = Some(7);
    p.thermal_bridge_angle = Some(30.0);
    p.zone_connect = Some(ZoneConnection::Full);
    p.fab_property = FabProperty::Castellated;
    for (k, val) in [
        ("Padstack_Mode", "front_inner_back"),
        ("Layer_Size", "F.Cu:0.6mm"),
        ("Backdrill_Top", "stub:0.5mm,size:0.4mm"),
        ("Backdrill_Bottom", "stub:0.6mm,size:0.5mm"),
        ("Post_Machining_Top", "counterbore,size:1mm,depth:0.5mm,angle:0"),
        ("Post_Machining_Bottom", "countersink,size:1mm,depth:0.5mm,angle:90"),
        ("Test_Point", "assembly:B.Cu"),
        ("Anti_Pad", "F.Cu:circle:1.4mm"),
        ("Thermal_Shape", "F.Cu:rect:1.6x1.2mm"),
        ("Keepout_Shape", "F.Cu:oval:1.8x1.2mm"),
    ] {
        p.set(k, Value::Str(val.into())).unwrap();
    }
    p.set("Drill_Size", Value::Size(3, 4)).unwrap();
    p.set("Drill_Offset", Value::Point(Point { x: 1, y: 2 })).unwrap();
    p.set("Drill_Tolerance", Value::Str("+0.05/-0.02".into())).unwrap();
    p.set("Drill_Symbol", Value::Str("X".into())).unwrap();
    transfer(&pad(), &p);
    transfer(&p, &pad());

    let mut f = footprint();
    f.reference = "C9".into();
    f.value = "1u".into();
    f.lib_id = "C:0402".into();
    f.pos = Point { x: 1, y: 1 };
    f.angle = 0.0;
    f.layer = LayerId::F_CU;
    f.locked = false;
    // The source carries the typed parameters (T1.099) so each one differs from the destination.
    let mut src = footprint();
    // The BOM and placement-file flags (REQ_BRD_198, REQ_BRD_199) differ from the destination too.
    src.attrs.exclude_from_bom = true;
    src.attrs.exclude_from_pos_files = true;
    src.overrides.mask_margin = Some(4);
    src.overrides.paste_margin = Some(-2);
    // The net-tie and jumper pad groups (REQ_LIB_023) differ from the destination too.
    src.net_tie_groups = vec![vec!["1".into(), "2".into()]];
    src.jumper_groups = vec![vec!["3".into()], vec!["4".into(), "5".into()]];
    src.heights = ticad_model::footprint::Heights {
        footprint: Some(ticad_model::footprint::Height { min: 100_000, max: 1_500_000 }),
        regions: [("body".to_owned(), ticad_model::footprint::Height { min: 200_000, max: 1_200_000 })].into_iter().collect(),
    };
    src.mask_paste = ticad_model::pad::MaskPaste {
        paste_margin: None,
        paste_ratio: Some(-0.125),
        mask_on: ticad_model::pad::SideSetting { front: Some(true), back: Some(false) },
        paste_on: ticad_model::pad::SideSetting { front: Some(false), back: Some(true) },
    };
    component::set_param(&mut src, "Tolerance", component::ParamValue::Number(1.0)).unwrap();
    component::set_param(&mut src, "Rating", component::ParamValue::Text("0.1 W".into())).unwrap();
    component::set_param(&mut src, "Manufacturer", component::ParamValue::Text("ACME".into())).unwrap();
    component::set_param(&mut src, "Manufacturer Part Number", component::ParamValue::Text("A-1".into())).unwrap();
    transfer(&src, &f);

    let mut z = zone();
    z.net = NetId(9);
    z.layers = LayerSet::single(LayerId::F_CU);
    z.name = "pwr".into();
    z.priority = 7;
    z.clearance = 1;
    z.min_thickness = 2;
    z.thermal_gap = 3;
    z.thermal_bridge_width = 4;
    z.pad_connection = ZoneConnection::None;
    z.island_removal = 0;
    z.min_island_area = 99.0;
    z.filled = false;
    transfer(&zone(), &z);

    let mut g = graphic();
    g.layer = LayerId::F_CU;
    g.width = 1;
    g.filled = false;
    g.net = NetId(4);
    transfer(&graphic(), &g);
}

#[test]
fn pad_type_uses_rule_scope_strings() {
    let mut p = pad();
    for (kind, name) in [
        (PadKind::Smd, "SMD"),
        (PadKind::ThruHole, "Through-hole"),
        (PadKind::Connect, "Edge connector"),
        (PadKind::NpThruHole, "NPTH, mechanical"),
    ] {
        p.set("Pad_Type", Value::Str(name.into())).unwrap();
        assert_eq!(p.kind, kind);
        assert_eq!(p.get("Pad_Type").unwrap(), Value::Str(name.into()));
    }
    assert!(matches!(p.set("Pad_Type", Value::Str("smd".into())), Err(ValueError::Invalid { .. })));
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
    b.generated.push(Default::default());
    b.fab_notes.push(Default::default());
    b.regions.push(Default::default());
    b.texts.push(Default::default());
    b.dimensions.push(Default::default());
    b.tables.push(Default::default());
    b.barcodes.push(Default::default());
    b.leaders.push(ticad_model::annot::Leader {
        uuid: String::new(),
        target: None,
        callout: Default::default(),
        last: Default::default(),
    });
    b.wire_bonds.push(Default::default());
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
