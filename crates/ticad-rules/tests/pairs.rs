//! Object-pair clearance table (REQ_RUL_031, ARCH_RULE_001).

use std::sync::Arc;

use ticad_geom::ItemRef;
use ticad_model::board::{Zone, ZoneConnection};
use ticad_model::*;
use ticad_project::{ClearancePairSetting, Project};
use ticad_rules::pairs::{object_type, ObjectType, PairTable};
use ticad_rules::scope::Subject;
use ticad_rules::Resolver;

const DEFAULT: Nm = 200_000;
const MM: Nm = 1_000_000;

fn board() -> Board {
    let mut b = Board::new();
    b.layers.push(LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None });
    Arc::make_mut(&mut b.rules).clearance = DEFAULT;
    Arc::make_mut(&mut b.rules).min_clearance = 0;
    b.footprints.push(Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: String::new(),
        reference: "U1".into(),
        value: String::new(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad(PadKind::Smd, false), pad(PadKind::ThruHole, true), pad(PadKind::NpThruHole, true)],
        graphics: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: vec![],
        uuid: String::new(),
    });
    b.zones.push(zone());
    b
}

fn pad(kind: PadKind, drilled: bool) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind,
        shape: PadShape::Rect,
        pos: Point::new(0, 0),
        angle: 0.0,
        size: (600_000, 600_000),
        drill: drilled.then(|| Drill { size: (800_000, 800_000), offset: Point::new(0, 0), info: Default::default() }),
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
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: String::new(),
    }
}

fn zone() -> Zone {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "z".into(),
        priority: 0,
        outline: vec![vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "z".into(),
    }
}

/// Sets one table cell on the board's rules, by type name as the project file has it.
fn set_cell(b: &mut Board, a: &str, c: &str, v: Nm) {
    Arc::make_mut(&mut b.rules).clearance_pairs.push((a.into(), c.into(), v));
}

fn subj(item: ItemRef, net: NetId) -> Subject<'static> {
    Subject { item, net, prims: &[] }
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_clearance_by_object_type_pair() {
    let mut b = board();
    set_cell(&mut b, "via", "track", 300_000);
    set_cell(&mut b, "smd_pad", "zone", 250_000);
    let res = Resolver::new(&b);
    let via = subj(ItemRef::Via(0), NetId::NONE);
    let track = subj(ItemRef::Track(0), NetId::NONE);
    let smd = subj(ItemRef::Pad { fp: 0, pad: 0 }, NetId::NONE);
    let zfill = subj(ItemRef::ZoneFill { zone: 0, fill: 0 }, NetId::NONE);
    let l = Some(LayerId::F_CU);

    // The set cell replaces the default, in both directions; unset cells keep the default.
    assert_eq!(res.clearance(&b, via, track, l), 300_000);
    assert_eq!(res.clearance(&b, track, via, l), 300_000);
    assert_eq!(res.clearance(&b, track, track, l), DEFAULT);
    assert_eq!(res.clearance(&b, smd, track, l), DEFAULT);
    // Pad to zone fill: the cell is used for an SMD pad and a zone fill, but not for a through pad.
    assert_eq!(res.clearance(&b, smd, zfill, l), 250_000);
    assert_eq!(res.clearance(&b, zfill, smd, l), 250_000);
    assert_eq!(res.clearance(&b, subj(ItemRef::Pad { fp: 0, pad: 1 }, NetId::NONE), zfill, l), DEFAULT);
    // The broad-phase bounds cover every table value of the item's type.
    assert!(res.clearance_bound(&b, via) >= 300_000);
    assert!(res.clearance_bound(&b, smd) >= 250_000);
    // An empty table is KiCad parity: the same answers as without the table.
    let empty = board();
    assert!(PairTable::from_board(&empty).is_empty());
    assert_eq!(Resolver::new(&empty).clearance(&empty, via, track, l), DEFAULT);
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_cell_replaces_board_default_not_netclass() {
    let mut b = board();
    set_cell(&mut b, "via", "track", 300_000);
    let hv = b.intern_net("HV");
    let sig = b.intern_net("SIG");
    let class = NetClass {
        name: "HV".into(),
        clearance: Some(MM),
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    };
    Arc::make_mut(&mut b.rules).netclasses_mut().push(class);
    Arc::make_mut(&mut b.rules).net_to_class_mut().entry("HV".into()).or_default().push(0);
    let res = Resolver::new(&b);
    let l = Some(LayerId::F_CU);
    // A net class that sets its own clearance keeps it: the 0.3 mm cell cannot lower it.
    assert_eq!(res.clearance(&b, subj(ItemRef::Via(0), hv), subj(ItemRef::Track(0), sig), l), MM);
    assert_eq!(res.clearance(&b, subj(ItemRef::Via(0), sig), subj(ItemRef::Track(0), hv), l), MM);
    // Nets without a class of their own take the cell in place of the board default.
    assert_eq!(res.clearance(&b, subj(ItemRef::Via(0), sig), subj(ItemRef::Track(0), sig), l), 300_000);
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_hole_and_board_outline_cells_take_effect() {
    let mut b = board();
    set_cell(&mut b, "hole", "track", 400_000);
    set_cell(&mut b, "track", "board_outline", 800_000);
    // The NPTH pad is a hole object; its drill is typed as a hole by the caller.
    assert_eq!(object_type(&b, ItemRef::Pad { fp: 0, pad: 2 }), Some(ObjectType::Hole));
    let res = Resolver::new(&b);
    let track = subj(ItemRef::Track(0), NetId::NONE);
    let via_drill = subj(ItemRef::Via(0), NetId::NONE);
    let l = Some(LayerId::F_CU);
    // Hole against copper: the cell replaces the board hole default (250 um); unset cells keep it.
    assert_eq!(res.hole_clearance(&b, track, false, via_drill, true, l), 400_000);
    assert_eq!(res.hole_clearance(&b, via_drill, true, track, false, l), 400_000);
    assert_eq!(res.hole_clearance(&b, subj(ItemRef::Via(0), NetId::NONE), false, via_drill, true, l), b.rules.min_hole_clearance);
    // Copper against the board edge: the outline cell of the track type; other types keep the minimum.
    assert_eq!(res.edge_clearance(&b, ItemRef::Track(0), false), 800_000);
    assert_eq!(res.edge_clearance(&b, ItemRef::Via(0), false), b.rules.min_copper_edge_clearance);
    assert_eq!(res.max_edge_clearance(&b), 800_000);
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_pair_table_round_trips_through_project_file() {
    let dir = std::env::temp_dir().join(format!("ticad-pairs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("board.kicad_pro"), "{\n  \"meta\": {\"version\": 1}\n}\n").unwrap();

    let cells = [
        ClearancePairSetting { a: "via".into(), b: "track".into(), clearance: 0.3 },
        ClearancePairSetting { a: "smd_pad".into(), b: "zone".into(), clearance: 0.25 },
    ];
    let mut p = Project::open(&dir).unwrap();
    p.set_clearance_pairs(&cells);
    p.write().unwrap();

    // Reopen the saved file: the cells come back, and the other keys of the document are kept.
    let saved = std::fs::read_to_string(dir.join("board.kicad_pro")).unwrap();
    assert!(saved.contains("\"version\""));
    let re = Project::open(&dir).unwrap();
    assert_eq!(re.settings().clearance_pairs, cells.to_vec());

    let mut b = board();
    ticad_model::read::apply_settings(&mut b, &re.settings());
    let t = PairTable::from_board(&b);
    assert_eq!(t.get(ObjectType::Via, ObjectType::Track), Some(300_000));
    assert_eq!(t.get(ObjectType::Track, ObjectType::Via), Some(300_000));
    assert_eq!(t.get(ObjectType::SmdPad, ObjectType::Zone), Some(250_000));
    assert_eq!(t.get(ObjectType::Hole, ObjectType::Hole), None);
    // The resolver built from the board uses the saved cells.
    let res = Resolver::new(&b);
    assert_eq!(res.clearance(&b, subj(ItemRef::Via(0), NetId::NONE), subj(ItemRef::Track(0), NetId::NONE), Some(LayerId::F_CU)), 300_000);

    let _ = std::fs::remove_dir_all(&dir);
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_default_class_does_not_block_cell() {
    let mut b = board();
    set_cell(&mut b, "via", "track", 300_000);
    let hv = b.intern_net("HV");
    let sig = b.intern_net("SIG");
    let class = |name: &str, clearance: Nm| NetClass {
        name: name.into(),
        clearance: Some(clearance),
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    };
    // As in a KiCad project: a Default class with its own clearance, plus a non-Default HV class.
    let rules = Arc::make_mut(&mut b.rules);
    rules.netclasses_mut().push(class("Default", 200_000));
    rules.netclasses_mut().push(class("HV", MM));
    rules.net_to_class_mut().entry("HV".into()).or_default().push(1);
    let res = Resolver::new(&b);
    let l = Some(LayerId::F_CU);
    // The Default class's clearance is the board default: the cell replaces it.
    assert_eq!(res.clearance(&b, subj(ItemRef::Via(0), sig), subj(ItemRef::Track(0), sig), l), 300_000);
    // A non-Default class keeps its own value.
    assert_eq!(res.clearance(&b, subj(ItemRef::Via(0), hv), subj(ItemRef::Track(0), sig), l), MM);
}
