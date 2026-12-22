use std::sync::Arc;
use ticad_model::area::Area;
use ticad_model::group::Group;
use ticad_model::padstack::Padstack;
use ticad_model::stack::Stackup;
use ticad_model::store::{ItemId, INDEX_SHARDS};
use ticad_model::variant::Variant;
use ticad_model::*;

fn track(n: i64) -> Track {
    Track {
        geom: TrackGeom::Segment { a: Point::new(n, 0), b: Point::new(n, 1000) },
        width: 200_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: format!("t{n}"),
    }
}

#[test]
fn board_clone_after_track_edit_shares_chunks() {
    let mut a = Board::default();
    for i in 0..5000 {
        a.tracks.push(track(i));
    }
    let mut b = a.clone();
    assert_eq!(a.tracks.shared_chunks(&b.tracks), a.tracks.chunk_count());
    let id = b.tracks.by_uuid("t4321").unwrap();
    b.tracks.get_mut(id).unwrap().locked = true;
    assert_eq!(a.tracks.shared_chunks(&b.tracks), a.tracks.chunk_count() - 1);
    assert!(!a.tracks[id].locked && b.tracks[id].locked);
}

fn footprint_n(n: usize) -> Footprint {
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
        reference: format!("R{n}"),
        value: "10k".into(),
        pos: Point { x: n as i64 * 1_000_000, y: 0 },
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![Pad {
            mask_paste: Default::default(),
            number: "1".into(),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: Point { x: 0, y: 0 },
            angle: 0.0,
            size: (800_000, 600_000),
            drill: None,
            layers: LayerSet::EMPTY,
            net: NetId(0),
            clearance: None,
            mask_margin: None,
            unused: UnusedLayers::default(),
            padstack: Default::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
            fab_property: FabProperty::None,
            uuid: format!("p{n}"),
        }],
        graphics: vec![],
        private_layers: Vec::new(),
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: format!("f{n}"),
        component_class: vec![],
    }
}

fn zone_n(n: usize) -> Zone {
    Zone {
        net: NetId(0),
        layers: LayerSet::EMPTY,
        name: format!("z{n}"),
        priority: 0,
        outline: vec![],
        fills: Arc::new(vec![(LayerId::F_CU, vec![Point { x: n as i64, y: 0 }; 4])]),
        clearance: 200_000,
        min_thickness: 150_000,
        thermal_gap: 300_000,
        thermal_bridge_width: 400_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: format!("z{n}"),
    }
}

fn graphic_n(n: usize) -> Graphic {
    Graphic {
        geom: GraphicGeom::Poly(vec![]),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: format!("g{n}"),
    }
}

/// A board with `n` items in every kind that has a constructor here.
fn filled_board(n: usize) -> Board {
    let mut b = Board::new();
    for i in 0..n {
        b.footprints.push(footprint_n(i));
        b.zones.push(zone_n(i));
        b.graphics.push(graphic_n(i));
        b.tracks.push(track(i as i64));
        b.stackups.push(Stackup { uuid: format!("s{i}") });
        b.padstacks.push(Padstack { uuid: format!("ps{i}"), ..Default::default() });
        b.variants.push(Variant { uuid: format!("v{i}"), ..Default::default() });
        b.areas.push(Area { uuid: format!("a{i}") });
        b.groups.push(Group { uuid: format!("gr{i}"), ..Default::default() });
    }
    b
}

// Every board kind and the shared parts (nets, net table, settings, zone fills) are shared
// between a board and its clone: a clone copies no item.
#[test]
fn board_clone_is_pointer_copy_per_kind() {
    let b = filled_board(1000);
    let c = b.clone();
    macro_rules! shares {
        ($($f:ident),*) => {$(
            assert_eq!(b.$f.shared_chunks(&c.$f), b.$f.chunk_count(), stringify!($f));
            assert_eq!(b.$f.shared_index_shards(&c.$f), INDEX_SHARDS, stringify!($f));
        )*};
    }
    shares!(footprints, zones, graphics, tracks, vias, stackups, padstacks, pad_shapes, areas, variants,
        groups, fab_notes, regions, texts, dimensions, leaders, tables, barcodes);
    assert!(Arc::ptr_eq(&b.nets, &c.nets));
    assert!(Arc::ptr_eq(&b.net_index, &c.net_index));
    assert!(Arc::ptr_eq(&b.rules, &c.rules));
    for (z, w) in b.zones.iter().zip(c.zones.iter()) {
        assert!(Arc::ptr_eq(&z.fills, &w.fills));
    }
}

// The reference index follows insert, replace, remove and restore; positions stay positional.
#[test]
fn reference_index_follows_insert_remove_and_replace() {
    let mut b = filled_board(10);
    assert_eq!(b.footprint("R3").map(|f| f.uuid.as_str()), Some("f3"));
    let id = b.footprints.by_key("R3").unwrap();
    let mut renamed = b.footprints[id].clone();
    renamed.reference = "C30".into();
    b.footprints.replace(id, renamed);
    assert!(b.footprint("R3").is_none());
    assert_eq!(b.footprint("C30").map(|f| f.uuid.as_str()), Some("f3"));
    assert_eq!(b.find_pads("C30.1").len(), 1);
    assert_eq!(b.footprints.position_of(id), Some(3));
    b.footprints.remove(id);
    assert!(b.footprint("C30").is_none());
    assert!(b.find_pads("C30.1").is_empty());
    assert_eq!(b.footprints.position_of(ItemId(4)), Some(3));
    assert!(b.footprints.restore(id, footprint_n(3)).is_ok());
    assert_eq!(b.footprint("R3").map(|f| f.uuid.as_str()), Some("f3"));
    assert_eq!(b.footprints.position_of(id), Some(3));
}
