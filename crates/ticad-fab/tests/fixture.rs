//! Acceptance tests for the test fixture drill files (T4.030, REQ_OUT_087, ARCH_OUT_011).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::board::{Board, Drill, DrillInfo, Footprint, NetId, Pad, PadKind, PadShape, Via};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{Padstack, TestPoint, TestPointKind};
use ticad_model::pad::FabProperty;
use ticad_model::units::{Nm, Point};

fn pad(uuid: &str, pos: Point, size: Nm, layer: LayerId) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (size, size),
        drill: None,
        layers: LayerSet::single(layer),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        unused: Default::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::TestPoint,
        uuid: uuid.into(),
    }
}

fn hole(uuid: &str, pos: Point, diameter: Nm) -> Pad {
    Pad {
        kind: PadKind::NpThruHole,
        drill: Some(Drill {
            size: (diameter, diameter),
            offset: Point::new(0, 0),
            info: DrillInfo::default(),
        }),
        layers: LayerSet::all_copper(),
        fab_property: FabProperty::None,
        ..pad(uuid, pos, diameter, LayerId::F_CU)
    }
}

fn footprint(reference: &str, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "Test:FP".into(),
        reference: reference.into(),
        value: String::new(),
        layer: LayerId::F_CU,
        pos: Point::new(0, 0),
        angle: 0.0,
        locked: false,
        pads,
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Default::default(),
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: format!("fp-{reference}"),
    }
}

fn via(uuid: &str, pos: Point, mark: Option<LayerId>) -> Via {
    Via {
        pos,
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack {
            test_point: mark.map(|layer| TestPoint { kind: TestPointKind::Fabrication, layer }),
            ..Padstack::default()
        },
        uuid: uuid.into(),
        drill_info: DrillInfo::default(),
    }
}

/// Top: a 2 mm pad and a marked via. Bottom: a 1 mm pad and a marked via. Plus a pad and a via
/// that are not test points, and a footprint `H1` with one 3.2 mm non-plated hole.
fn board() -> Board {
    let mut b = Board::new();
    let plain = Pad {
        fab_property: FabProperty::None,
        ..pad("plain", Point::mm(50.0, 50.0), 2_000_000, LayerId::F_CU)
    };
    b.footprints.push(footprint(
        "TP1",
        vec![pad("top", Point::mm(10.0, 20.0), 2_000_000, LayerId::F_CU), plain],
    ));
    b.footprints.push(footprint(
        "TP2",
        vec![pad("bottom", Point::mm(30.0, 40.0), 1_000_000, LayerId::B_CU)],
    ));
    b.footprints.push(footprint("H1", vec![hole("h1", Point::mm(5.0, 6.0), 3_200_000)]));
    b.vias.push(via("via-top", Point::mm(11.0, 21.0), Some(LayerId::F_CU)));
    b.vias.push(via("via-bottom", Point::mm(31.0, 41.0), Some(LayerId::B_CU)));
    b.vias.push(via("via-plain", Point::mm(60.0, 60.0), None));
    b
}

fn strings(values: &[&str]) -> toml::Value {
    toml::Value::Array(values.iter().map(|s| toml::Value::String((*s).into())).collect())
}

fn settings() -> Settings {
    let mut s = Settings::new();
    s.set("probes", strings(&["0.5:1.0", "1.5:1.7"]));
    s.set("tooling_holes", strings(&["H1"]));
    s
}

fn run(board: &Board, settings: Settings) -> Result<BTreeMap<String, String>, String> {
    let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
    let defs = vec![OutputDef {
        generator: "fixture_drill".to_string(),
        settings,
        name: None,
    }];
    Ok(run_outputs(&snap, &Registry::with_defaults(), &defs, None)?
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 excellon")))
        .collect())
}

/// Hits read from an Excellon file: `(tool diameter in mm, x in nm, y in nm)`, sorted.
fn read_excellon(text: &str) -> Vec<(String, Nm, Nm)> {
    let mut tools = BTreeMap::new();
    let mut hits = Vec::new();
    let mut in_header = false;
    let mut current = String::new();
    let nm = |s: &str| (s.parse::<f64>().expect("coordinate") * 1_000_000.0).round() as Nm;
    for line in text.lines().map(str::trim) {
        match line {
            "M48" => in_header = true,
            "%" => in_header = false,
            "" | "G90" | "G05" | "M30" | "FMAT,2" | "METRIC" => {}
            _ if line.starts_with(';') => {}
            _ if line.starts_with('T') && in_header => {
                let (n, diameter) = line[1..].split_once('C').expect("tool definition");
                tools.insert(n.to_string(), diameter.to_string());
            }
            _ if line.starts_with('T') => current = tools[&line[1..]].clone(),
            _ => {
                let (x, y) = line
                    .strip_prefix('X')
                    .and_then(|r| r.split_once('Y'))
                    .expect("hit line");
                hits.push((current.clone(), nm(x), nm(y)));
            }
        }
    }
    hits.sort();
    hits
}

fn hit(tool: &str, x: f64, y: f64) -> (String, Nm, Nm) {
    let p = Point::mm(x, y);
    (tool.to_string(), p.x, p.y)
}

// req: REQ_OUT_087
#[test]
fn req_out_087_fixture_drill_file_per_side() {
    let files = run(&board(), settings()).expect("fixture drill files");
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        ["board-fixture-bottom.drl", "board-fixture-top.drl"]
    );

    // Top view, Y up. The 2 mm pad takes the 1.7 mm drill, the 0.8 mm via the 1.0 mm drill.
    let top = &files["board-fixture-top.drl"];
    assert_eq!(
        read_excellon(top),
        [hit("1", 11.0, -21.0), hit("1.7", 10.0, -20.0), hit("3.2", 5.0, -6.0)]
    );
    assert!(top.contains("; Mirror: none, coordinates are seen from the top of the board\n"));
    assert!(top.contains("; Tooling hole tools: T3\n"));

    // Bottom: X negated, tooling hole included.
    let bottom = &files["board-fixture-bottom.drl"];
    assert_eq!(
        read_excellon(bottom),
        [hit("1", -31.0, -41.0), hit("1", -30.0, -40.0), hit("3.2", -5.0, -6.0)]
    );
    assert!(bottom.contains(
        "; Mirror: X negated about the output origin, as seen from the bottom of the board\n"
    ));
    // Tool numbers are the same in both files, and each file defines only the tools it uses.
    assert!(bottom.contains("\nT1C1\nT3C3.2\n%\n"), "{bottom}");
    assert!(top.contains("\nT1C1\nT2C1.7\nT3C3.2\n%\n"), "{top}");
}

#[test]
fn fixture_drill_bottom_mirror_is_configurable_and_follows_the_origin() {
    let mut b = board();
    b.origins.drill = Point::mm(2.0, 1.0);
    let mut s = settings();
    s.set("origin", toml::Value::String("drill".into()));
    let mirrored = run(&b, s.clone()).expect("mirrored");
    assert_eq!(
        read_excellon(&mirrored["board-fixture-bottom.drl"]),
        [hit("1", -29.0, -40.0), hit("1", -28.0, -39.0), hit("3.2", -3.0, -5.0)]
    );

    s.set("mirror_bottom", toml::Value::Boolean(false));
    let plain = run(&b, s).expect("unmirrored");
    let bottom = &plain["board-fixture-bottom.drl"];
    assert_eq!(
        read_excellon(bottom),
        [hit("1", 28.0, -39.0), hit("1", 29.0, -40.0), hit("3.2", 3.0, -5.0)]
    );
    assert!(bottom.contains("; Mirror: none, coordinates are seen from the top of the board\n"));
}

#[test]
fn fixture_drill_rejects_bad_tables_and_unknown_tooling_holes() {
    let error = |key: &str, value: toml::Value| {
        let mut s = settings();
        s.set(key, value);
        run(&board(), s).expect_err("must be rejected")
    };
    let too_small = error("probes", strings(&["1.5:1.7"]));
    assert!(too_small.contains("no probe"), "{too_small}");
    assert!(error("probes", strings(&[])).contains("empty"));
    assert!(error("probes", strings(&["1.0"])).contains("1.0"));
    assert!(error("probes", strings(&["0.5:0"])).contains("0.5:0"));
    assert!(error("probes", strings(&["0.5:1", "0.5:2"])).contains("twice"));
    assert!(error("tooling_holes", strings(&["H9"])).contains("H9"));
    assert!(error("tooling_holes", strings(&["TP1"])).contains("TP1"));
    assert!(run(&board(), Settings::new()).is_err(), "the probe table is required");
}

#[test]
fn fixture_drill_writes_a_slotted_tooling_hole_as_a_slot() {
    let mut b = board();
    let mut slot = hole("slot", Point::mm(7.0, 8.0), 2_000_000);
    slot.drill.as_mut().expect("drill").size = (4_000_000, 2_000_000);
    b.footprints.push(footprint("H2", vec![slot]));
    let mut s = settings();
    s.set("tooling_holes", strings(&["H1", "H2"]));
    let files = run(&b, s).expect("fixture drill files");
    // The 4 x 2 mm slot: a 2 mm tool run 1 mm to each side of the centre, mirrored on the bottom.
    assert!(files["board-fixture-top.drl"].contains("\nX6Y-8G85X8Y-8\n"));
    assert!(files["board-fixture-bottom.drl"].contains("\nX-6Y-8G85X-8Y-8\n"));
}

#[test]
fn fixture_drill_picks_the_probe_by_the_smaller_pad_side() {
    let mut b = Board::new();
    let mut oblong = pad("oblong", Point::mm(10.0, 20.0), 2_000_000, LayerId::F_CU);
    oblong.size = (3_000_000, 1_000_000);
    // Exactly the smallest pad size of the second table entry.
    let exact = pad("exact", Point::mm(12.0, 20.0), 1_500_000, LayerId::F_CU);
    b.footprints.push(footprint("TP1", vec![oblong, exact]));
    let mut s = settings();
    s.set("tooling_holes", strings(&[]));
    let files = run(&b, s).expect("fixture drill files");
    assert_eq!(
        read_excellon(&files["board-fixture-top.drl"]),
        [hit("1", 10.0, -20.0), hit("1.7", 12.0, -20.0)]
    );
}

#[test]
fn fixture_drill_places_tooling_holes_by_drill_offset_and_rotation() {
    let mut b = board();
    let mut slot = hole("slot", Point::mm(7.0, 8.0), 2_000_000);
    slot.angle = 90.0;
    let drill = slot.drill.as_mut().expect("drill");
    drill.size = (4_000_000, 2_000_000);
    drill.offset = Point::mm(1.0, 0.0);
    // A plated hole of a tooling footprint is not a tooling hole.
    let plated = Pad { kind: PadKind::ThruHole, ..hole("plated", Point::mm(9.0, 9.0), 900_000) };
    b.footprints.push(footprint("H2", vec![slot, plated]));
    let mut s = settings();
    s.set("tooling_holes", strings(&["H2"]));
    let files = run(&b, s).expect("fixture drill files");
    let top = &files["board-fixture-top.drl"];
    // The offset (1, 0) and the long axis both turn with the pad, from X to Y.
    assert!(top.contains("\nT3\nX7Y-8G85X7Y-6\nM30\n"), "{top}");
    assert!(!top.contains("C0.9"), "{top}");
}
