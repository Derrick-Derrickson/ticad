//! Object-pair clearance table (REQ_RUL_031, ARCH_RULE_001).

use ticad_geom::ItemRef;
use ticad_model::*;
use ticad_rules::pairs::{object_type, ObjectType, PairTable};
use ticad_rules::scope::Subject;
use ticad_rules::Resolver;

const DEFAULT: Nm = 200_000;

fn board() -> Board {
    let mut b = Board::new();
    b.layers.push(LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None });
    b.rules.clearance = DEFAULT;
    b.rules.min_clearance = 0;
    b.footprints.push(Footprint {
        lib_id: String::new(),
        reference: "U1".into(),
        value: String::new(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad(PadKind::Smd, false), pad(PadKind::ThruHole, true)],
        graphics: Vec::new(),
        net_tie_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        uuid: String::new(),
    });
    b
}

fn pad(kind: PadKind, drilled: bool) -> Pad {
    Pad {
        number: "1".into(),
        kind,
        shape: PadShape::Rect,
        pos: Point::new(0, 0),
        angle: 0.0,
        size: (600_000, 600_000),
        drill: drilled.then(|| Drill { size: (800_000, 800_000), offset: Point::new(0, 0) }),
        layers: LayerSet::single(LayerId::F_CU),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        uuid: String::new(),
    }
}

fn subj(item: ItemRef) -> Subject<'static> {
    Subject { item, net: NetId::NONE, prims: &[] }
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_clearance_by_object_type_pair() {
    let b = board();
    assert_eq!(object_type(&b, ItemRef::Pad { fp: 0, pad: 0 }), Some(ObjectType::SmdPad));
    assert_eq!(object_type(&b, ItemRef::Pad { fp: 0, pad: 1 }), Some(ObjectType::ThPad));
    assert_eq!(object_type(&b, ItemRef::Via(0)), Some(ObjectType::Via));

    let mut t = PairTable::default();
    t.set(ObjectType::Via, ObjectType::Track, Some(300_000));
    t.set(ObjectType::SmdPad, ObjectType::Zone, Some(250_000));
    let res = Resolver::with_pairs(&b, t.clone());
    let via = subj(ItemRef::Via(0));
    let track = subj(ItemRef::Track(0));
    let smd = subj(ItemRef::Pad { fp: 0, pad: 0 });

    // The set cell replaces the default, in both directions; unset cells keep the default.
    assert_eq!(res.clearance(&b, via, track, Some(LayerId::F_CU)), 300_000);
    assert_eq!(res.clearance(&b, track, via, Some(LayerId::F_CU)), 300_000);
    assert_eq!(res.clearance(&b, track, track, Some(LayerId::F_CU)), DEFAULT);
    assert_eq!(res.clearance(&b, smd, track, Some(LayerId::F_CU)), DEFAULT);
    // The broad-phase bound covers every table value of the item's type.
    assert!(res.clearance_bound(&b, via) >= 300_000);
    // An empty table is KiCad parity: the same answers as without the table.
    let plain = Resolver::new(&b);
    assert_eq!(plain.clearance(&b, via, track, Some(LayerId::F_CU)), DEFAULT);
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_pair_table_round_trips_as_text() {
    assert!(PairTable::default().is_empty());
    assert_eq!(PairTable::parse("").unwrap(), PairTable::default());

    let mut t = PairTable::default();
    t.set(ObjectType::Via, ObjectType::Track, Some(300_000));
    t.set(ObjectType::Zone, ObjectType::SmdPad, Some(250_000));
    t.set(ObjectType::BoardOutline, ObjectType::Text, Some(1_000));
    assert_eq!(t.get(ObjectType::Track, ObjectType::Via), Some(300_000));
    assert_eq!(t.get(ObjectType::SmdPad, ObjectType::Zone), Some(250_000));
    assert_eq!(t.get(ObjectType::Hole, ObjectType::Hole), None);
    assert_eq!(t.max_for(ObjectType::Via), 300_000);
    let text = t.to_text();
    assert_eq!(PairTable::parse(&text).unwrap(), t);
    assert!(PairTable::parse("track nosuch 100").is_err());
    assert!(PairTable::parse("track via x").is_err());
}
