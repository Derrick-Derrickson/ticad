//! Acceptance tests for T2.567 Gerber X2 drill files
//! (REQ_OUT_019, ARCH_OUT_003).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_fab::drill::excellon::ExcellonSettings;
use ticad_fab::drill::gerber_drill::{
    GerberDrillGenerator, GerberDrillSettings, generate_gerber_drill_files,
};
use ticad_fab::drill::spans::generate_drill_files;
use ticad_fab::framework::{OutputDef, Registry, Settings, Snapshot, run_outputs};
use ticad_fab::gerber_read::read_flashes;
use ticad_model::board::{
    Board, Drill, DrillInfo, Footprint, LayerDef, NetId, Pad, PadKind, PadShape, Via,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{BackDrill, BackDrillCut, BackDrillStop, Padstack};
use ticad_model::stack::{LayerStack, ViaKind, ViaSpan};
use ticad_model::units::Point;

fn four_layer_board() -> Board {
    let mut b = Board::new();
    b.stack = LayerStack::default_for(
        &[
            "F.Cu".into(),
            "In1.Cu".into(),
            "In2.Cu".into(),
            "B.Cu".into(),
        ],
        1_600_000,
    );
    let f_cu = b.stack.layer("F.Cu").unwrap().uid;
    let in1 = b.stack.layer("In1.Cu").unwrap().uid;
    let in2 = b.stack.layer("In2.Cu").unwrap().uid;
    let in1_id = LayerId::from_name("In1.Cu").unwrap();
    let in2_id = LayerId::from_name("In2.Cu").unwrap();
    for id in [LayerId::F_CU, in1_id, in2_id, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }

    b.stack
        .add_span(ViaSpan {
            name: "micro-top".into(),
            kind: ViaKind::Micro,
            from: f_cu,
            to: in1,
        })
        .expect("valid micro span");
    b.stack
        .add_span(ViaSpan {
            name: "blind-top".into(),
            kind: ViaKind::Blind,
            from: f_cu,
            to: in2,
        })
        .expect("valid blind span");
    b.stack
        .add_span(ViaSpan {
            name: "buried-mid".into(),
            kind: ViaKind::Buried,
            from: in1,
            to: in2,
        })
        .expect("valid buried span");

    let pth_pad = Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos: Point::new(10_000_000, 15_000_000),
        angle: 0.0,
        size: (1_600_000, 1_600_000),
        drill: Some(Drill {
            size: (800_000, 800_000),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        layers: LayerSet::all_copper(),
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
        fab_property: Default::default(),
        uuid: "pad-pth".into(),
    };
    let npth_pad = Pad {
        number: "2".into(),
        kind: PadKind::NpThruHole,
        pos: Point::new(20_000_000, 25_000_000),
        drill: Some(Drill {
            size: (1_200_000, 1_200_000),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        uuid: "pad-npth".into(),
        ..pth_pad.clone()
    };
    let slot_pad = Pad {
        number: "3".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Oval,
        pos: Point::new(30_000_000, 10_000_000),
        size: (2_600_000, 1_400_000),
        drill: Some(Drill {
            size: (2_000_000, 800_000),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        uuid: "pad-slot".into(),
        ..pth_pad.clone()
    };

    b.footprints.push(Footprint {
        lib_id: "Test:FP".into(),
        reference: "J1".into(),
        value: "CONN".into(),
        layer: LayerId::F_CU,
        pos: Point::ZERO,
        angle: 0.0,
        locked: false,
        pads: vec![pth_pad, npth_pad, slot_pad],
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
        uuid: "fp-1".into(),
    });

    // Through via (same drill size as pth_pad to verify distinct ViaDrill vs ComponentDrill apertures).
    b.vias.push(Via {
        pos: Point::new(12_500_000, 18_000_000),
        size: 1_400_000,
        drill: 800_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        drill_info: DrillInfo::default(),
        padstack: Padstack::default(),
        locked: false,
        unused: Default::default(),
        uuid: "via-through".into(),
    });

    // Micro via (F.Cu - In1.Cu).
    b.vias.push(Via {
        pos: Point::new(35_000_000, 26_000_000),
        size: 300_000,
        drill: 150_000,
        layers: (LayerId::F_CU, in1_id),
        net: NetId::NONE,
        drill_info: DrillInfo::default(),
        padstack: Padstack::default(),
        locked: false,
        unused: Default::default(),
        uuid: "via-micro".into(),
    });

    // Blind via with back-drill from bottom stopping at In2.Cu.
    let bd_padstack = Padstack {
        back_drill: BackDrill {
            top: None,
            bottom: Some(BackDrillCut {
                size: 600_000,
                stop: BackDrillStop::Layer(in2),
            }),
        },
        ..Padstack::default()
    };
    b.vias.push(Via {
        pos: Point::new(40_000_000, 22_000_000),
        size: 700_000,
        drill: 350_000,
        layers: (LayerId::F_CU, in2_id),
        net: NetId::NONE,
        drill_info: DrillInfo::default(),
        padstack: bd_padstack,
        locked: false,
        unused: Default::default(),
        uuid: "via-blind-bd".into(),
    });

    // Buried via.
    b.vias.push(Via {
        pos: Point::new(45_000_000, 30_000_000),
        size: 600_000,
        drill: 300_000,
        layers: (in1_id, in2_id),
        net: NetId::NONE,
        drill_info: DrillInfo::default(),
        padstack: Padstack::default(),
        locked: false,
        unused: Default::default(),
        uuid: "via-buried".into(),
    });

    b
}

/// Parse all `(x_mm, y_mm)` hole positions from an Excellon drill file.
fn parse_excellon_positions(src: &str) -> Vec<(f64, f64)> {
    let mut in_body = false;
    let mut out = Vec::new();
    for line in src.lines().map(str::trim) {
        if line == "%" {
            in_body = true;
            continue;
        }
        if !in_body
            || line.starts_with(';')
            || line.starts_with('T')
            || line == "G90"
            || line == "G05"
            || line == "M30"
        {
            continue;
        }
        if line.contains("G85") {
            // Slot: X..Y..G85X..Y..
            if let Some((a, b)) = line.split_once("G85") {
                for part in [a, b] {
                    if let (Some(x), Some(y)) = (
                        parse_excellon_coord(part, 'X'),
                        parse_excellon_coord(part, 'Y'),
                    ) {
                        out.push((x, y));
                    }
                }
            }
            continue;
        }
        if let (Some(x), Some(y)) = (
            parse_excellon_coord(line, 'X'),
            parse_excellon_coord(line, 'Y'),
        ) {
            out.push((x, y));
        }
    }
    out
}

fn parse_excellon_coord(line: &str, key: char) -> Option<f64> {
    let i = line.find(key)?;
    let rest = &line[i + 1..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

/// Parse all `(x_mm, y_mm)` draw endpoints (`D01`/`D02`) from a 4.6 mm Gerber file.
fn parse_gerber_draws(src: &str) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for raw in src
        .split(['*', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if raw.starts_with('%') || raw.starts_with("G04") {
            continue;
        }
        if (raw.contains("D01") || raw.contains("D02"))
            && let (Some(x), Some(y)) = (parse_gerber_coord(raw, 'X'), parse_gerber_coord(raw, 'Y'))
        {
            out.push((x / 1_000_000.0, y / 1_000_000.0));
        }
    }
    out
}

fn parse_gerber_coord(line: &str, key: char) -> Option<f64> {
    let i = line.find(key)?;
    let rest = &line[i + 1..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '+'))
        .unwrap_or(rest.len());
    rest[..end].parse::<i64>().ok().map(|v| v as f64)
}

// req: REQ_OUT_019
#[test]
fn req_out_019_drill_and_route_data_as_gerber_x2_with_plated_non_plated_via_component_and_backdrill_attributes()
 {
    let board = four_layer_board();
    let files = generate_gerber_drill_files(
        &board,
        "board",
        Point::ZERO,
        &GerberDrillSettings::default(),
    )
    .expect("generate gerber drill files");

    let by_name: BTreeMap<&str, &str> = files
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_str()))
        .collect();

    // Plated through-hole file carries Plated FileFunction, ViaDrill, and ComponentDrill.
    let pth = by_name
        .get("board-PTH-drl.gbr")
        .expect("missing board-PTH-drl.gbr");
    assert!(
        pth.contains("%TF.FileFunction,Plated,1,4,PTH*%"),
        "expected Plated FileFunction in PTH file:\n{pth}"
    );
    assert!(
        pth.contains("%TA.AperFunction,ViaDrill*%"),
        "expected ViaDrill AperFunction in PTH file:\n{pth}"
    );
    assert!(
        pth.contains("%TA.AperFunction,ComponentDrill*%"),
        "expected ComponentDrill AperFunction in PTH file:\n{pth}"
    );
    // Slot is written as a draw (D02 then D01) with a round aperture.
    assert!(
        pth.contains("D02*") && pth.contains("D01*"),
        "expected slot drawn with D02/D01 in PTH file:\n{pth}"
    );
    assert!(
        pth.contains("%ADD") && pth.contains("C,0.8*%"),
        "expected round aperture for 0.8 mm slot/drill in PTH file:\n{pth}"
    );

    // Non-plated through-hole file carries NonPlated FileFunction and MechanicalDrill.
    let npth = by_name
        .get("board-NPTH-drl.gbr")
        .expect("missing board-NPTH-drl.gbr");
    assert!(
        npth.contains("%TF.FileFunction,NonPlated,1,4,NPTH*%"),
        "expected NonPlated FileFunction in NPTH file:\n{npth}"
    );
    assert!(
        npth.contains("%TA.AperFunction,MechanicalDrill*%"),
        "expected MechanicalDrill AperFunction in NPTH file:\n{npth}"
    );

    // Micro-via span is mapped to Plated Blind (since F.Cu is outer) and ViaDrill.
    let micro = by_name
        .get("board-F_Cu-In1_Cu-drl.gbr")
        .expect("missing micro-via span gerber drill file");
    assert!(
        micro.contains("%TF.FileFunction,Plated,1,2,Blind*%"),
        "expected Plated Blind FileFunction for micro-via:\n{micro}"
    );
    assert!(micro.contains("%TA.AperFunction,ViaDrill*%"));

    // Blind and buried spans are separate files with Plated FileFunction and ViaDrill.
    let blind = by_name
        .get("board-F_Cu-In2_Cu-drl.gbr")
        .expect("missing blind span gerber drill file");
    assert!(blind.contains("%TF.FileFunction,Plated,1,3,Blind*%"));
    assert!(blind.contains("%TA.AperFunction,ViaDrill*%"));

    let buried = by_name
        .get("board-In1_Cu-In2_Cu-drl.gbr")
        .expect("missing buried span gerber drill file");
    assert!(buried.contains("%TF.FileFunction,Plated,2,3,Buried*%"));
    assert!(buried.contains("%TA.AperFunction,ViaDrill*%"));

    // Back-drill file carries NonPlated Blind/Buried FileFunction and BackDrill AperFunction.
    let bd = by_name
        .get("board-In2_Cu-B_Cu-backdrill-drl.gbr")
        .expect("missing backdrill gerber drill file");
    assert!(
        bd.contains("%TF.FileFunction,NonPlated,3,4,Blind*%"),
        "expected NonPlated Blind FileFunction:\n{bd}"
    );
    assert!(
        bd.contains("%TA.AperFunction,BackDrill*%"),
        "expected BackDrill AperFunction:\n{bd}"
    );
}

#[test]
fn hole_positions_equal_excellon_output() {
    let board = four_layer_board();
    let gbr_files = generate_gerber_drill_files(
        &board,
        "board",
        Point::ZERO,
        &GerberDrillSettings::default(),
    )
    .expect("gerber drill");
    let drl_files =
        generate_drill_files(&board, "board", Point::ZERO, &ExcellonSettings::default())
            .expect("excellon drill");

    assert_eq!(gbr_files.len(), drl_files.len());

    let mut gbr_pts: Vec<(f64, f64)> = Vec::new();
    for (_, content) in &gbr_files {
        for f in read_flashes(content) {
            gbr_pts.push((f.x_mm, f.y_mm));
        }
        gbr_pts.extend(parse_gerber_draws(content));
    }

    let mut drl_pts: Vec<(f64, f64)> = Vec::new();
    for (_, content) in &drl_files {
        drl_pts.extend(parse_excellon_positions(content));
    }

    gbr_pts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    drl_pts.sort_by(|a, b| a.partial_cmp(b).unwrap());

    assert_eq!(gbr_pts.len(), drl_pts.len());
    for (g, d) in gbr_pts.iter().zip(drl_pts.iter()) {
        assert!(
            (g.0 - d.0).abs() < 1e-4 && (g.1 - d.1).abs() < 1e-4,
            "position mismatch: gerber={g:?} excellon={d:?}"
        );
    }
}

#[test]
fn gerber_drill_generator_registered_and_deterministic() {
    let board = four_layer_board();
    let snap = Snapshot::new(Arc::new(board), "board".to_string());
    let reg = Registry::with_defaults();
    assert!(reg.get("gerber_drill").is_some());
    assert_eq!(
        <GerberDrillGenerator as ticad_fab::framework::Generator>::id(&GerberDrillGenerator),
        "gerber_drill"
    );

    let defs = vec![OutputDef {
        generator: "gerber_drill".to_string(),
        settings: Settings::new(),
        name: None,
    }];
    let out1 = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| run_outputs(&snap, &reg, &defs, None))
        .unwrap();
    let out8 = rayon::ThreadPoolBuilder::new()
        .num_threads(8)
        .build()
        .unwrap()
        .install(|| run_outputs(&snap, &reg, &defs, None))
        .unwrap();
    assert_eq!(out1, out8);
}
