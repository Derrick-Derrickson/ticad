//! Acceptance tests for T2.565 drill files per span and back-drill data
//! (REQ_OUT_020, REQ_OUT_031, ARCH_OUT_003).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use ticad_fab::drill::excellon::{excellon, ExcellonGenerator};
use ticad_fab::drill::report::{build_report_rows, ReportUnits};
use ticad_fab::drill::spans::{classify_span, generate_drill_files, SpanKind};
use ticad_fab::drill::{DrillSpan, DrillTable};
use ticad_fab::framework::{
    run_outputs, Generator, OutputDef, OutputSink, Registry, Settings, Snapshot,
};
use ticad_fab::gerber::{push_gerber_job, GerberGenerator};
use ticad_model::board::{
    Board, Drill, DrillInfo, Footprint, LayerDef, NetId, Pad, PadKind, PadShape, Via,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{BackDrill, BackDrillCut, BackDrillStop, Padstack};
use ticad_model::stack::{LayerStack, ViaKind, ViaSpan};
use ticad_model::units::Point;

fn four_layer_board_with_spans() -> Board {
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
    let b_cu = b.stack.layer("B.Cu").unwrap().uid;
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

    // 1. Through-hole PTH pad at (10, 10) mm and NPTH pad at (20, 10) mm.
    let pth_pad = Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos: Point::new(10_000_000, 10_000_000),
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
        pos: Point::new(20_000_000, 10_000_000),
        drill: Some(Drill {
            size: (1_200_000, 1_200_000),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        uuid: "pad-npth".into(),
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
        pads: vec![pth_pad, npth_pad],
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

    // 2. Through via at (30, 10) mm with bottom back-drill stopping at In2.Cu.
    b.vias.push(Via {
        pos: Point::new(30_000_000, 10_000_000),
        size: 700_000,
        drill: 350_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack {
            back_drill: BackDrill {
                top: None,
                bottom: Some(BackDrillCut {
                    stop: BackDrillStop::Layer(in2),
                    size: 550_000,
                }),
            },
            ..Default::default()
        },
        uuid: "via-through-bd".into(),
        drill_info: DrillInfo::default(),
    });

    // 3. Micro via (F.Cu - In1.Cu) at (40, 10) mm.
    b.vias.push(Via {
        pos: Point::new(40_000_000, 10_000_000),
        size: 300_000,
        drill: 150_000,
        layers: (LayerId::F_CU, in1_id),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-micro".into(),
        drill_info: DrillInfo::default(),
    });

    // 4. Blind via (F.Cu - In2.Cu) at (50, 10) mm.
    b.vias.push(Via {
        pos: Point::new(50_000_000, 10_000_000),
        size: 500_000,
        drill: 250_000,
        layers: (LayerId::F_CU, in2_id),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-blind".into(),
        drill_info: DrillInfo::default(),
    });

    // 5. Buried via (In1.Cu - In2.Cu) at (60, 10) mm.
    b.vias.push(Via {
        pos: Point::new(60_000_000, 10_000_000),
        size: 450_000,
        drill: 200_000,
        layers: (in1_id, in2_id),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-buried".into(),
        drill_info: DrillInfo::default(),
    });

    let _ = b_cu;
    b
}

/// Count coordinate hit lines (lines starting with `X`) in an Excellon file.
fn count_hits(drl: &str) -> usize {
    drl.lines().filter(|l| l.starts_with('X')).count()
}

/// Extract `(X, Y)` hit lines from an Excellon file.
fn hit_lines(drl: &str) -> Vec<&str> {
    drl.lines().filter(|l| l.starts_with('X')).collect()
}

// req: REQ_OUT_020
#[test]
fn req_out_020_separate_drill_file_for_each_span() {
    let b = four_layer_board_with_spans();
    let snap = Snapshot::new(Arc::new(b.clone()), "spans".to_string());
    let reg = Registry::with_defaults();
    let defs = vec![OutputDef {
        generator: "excellon".into(),
        settings: Settings::new(),
        name: None,
    }];
    let files = run_outputs(&snap, &reg, &defs, None).expect("run excellon");
    let by_name: BTreeMap<&str, &str> = files
        .iter()
        .map(|f| (f.name.as_str(), std::str::from_utf8(&f.bytes).unwrap()))
        .collect();

    let expected_names = [
        "spans-PTH.drl",
        "spans-NPTH.drl",
        "spans-F_Cu-In1_Cu.drl",
        "spans-F_Cu-In2_Cu.drl",
        "spans-In1_Cu-In2_Cu.drl",
        "spans-In2_Cu-B_Cu-backdrill.drl",
    ];
    for name in expected_names {
        assert!(
            by_name.contains_key(name),
            "missing expected span drill file {name}; got {:?}",
            by_name.keys().collect::<Vec<_>>()
        );
    }
    assert_eq!(by_name.len(), expected_names.len());

    // Classify check: micro, blind, buried, through, back-drill.
    let in1_id = LayerId::from_name("In1.Cu").unwrap();
    let in2_id = LayerId::from_name("In2.Cu").unwrap();
    assert_eq!(
        classify_span(&b, DrillSpan { start: LayerId::F_CU, end: in1_id }, false),
        SpanKind::Micro
    );
    assert_eq!(
        classify_span(&b, DrillSpan { start: LayerId::F_CU, end: in2_id }, false),
        SpanKind::Blind
    );
    assert_eq!(
        classify_span(&b, DrillSpan { start: in1_id, end: in2_id }, false),
        SpanKind::Buried
    );
    assert_eq!(
        classify_span(&b, DrillSpan { start: in2_id, end: LayerId::B_CU }, true),
        SpanKind::BackDrill
    );

    // Every hole from DrillTable appears in exactly one file (no hole in two files).
    let table = DrillTable::from_board(&b, 0);
    let total_hits: usize = by_name.values().map(|s| count_hits(s)).sum();
    assert_eq!(total_hits, table.total_holes());

    // Verify each hit coordinate belongs to a single file (note: through-via at (30, 10) has a
    // plated through-hole AND a back-drill hole at the same XY; those are distinct DrillTable
    // holes in PTH.drl and backdrill.drl).
    assert_eq!(hit_lines(by_name["spans-PTH.drl"]), vec!["X30Y-10", "X10Y-10"]);
    assert_eq!(hit_lines(by_name["spans-NPTH.drl"]), vec!["X20Y-10"]);
    assert_eq!(hit_lines(by_name["spans-F_Cu-In1_Cu.drl"]), vec!["X40Y-10"]);
    assert_eq!(hit_lines(by_name["spans-F_Cu-In2_Cu.drl"]), vec!["X50Y-10"]);
    assert_eq!(hit_lines(by_name["spans-In1_Cu-In2_Cu.drl"]), vec!["X60Y-10"]);
    assert_eq!(
        hit_lines(by_name["spans-In2_Cu-B_Cu-backdrill.drl"]),
        vec!["X30Y-10"]
    );

    // Span names agree with the drill report and the Gerber job file.
    let report_rows = build_report_rows(&table, ReportUnits::Mm);
    let report_spans: BTreeSet<&str> = report_rows.iter().map(|r| r.span.as_str()).collect();
    assert!(report_spans.contains("F.Cu - B.Cu"));
    assert!(report_spans.contains("F.Cu - In1.Cu"));
    assert!(report_spans.contains("F.Cu - In2.Cu"));
    assert!(report_spans.contains("In1.Cu - In2.Cu"));
    assert!(report_spans.contains("In2.Cu - B.Cu"));

    let mut sink = OutputSink::new();
    GerberGenerator
        .generate(&snap, &Settings::new(), &mut sink)
        .expect("gerber");
    ExcellonGenerator
        .generate(&snap, &Settings::new(), &mut sink)
        .expect("excellon");
    push_gerber_job(&snap, &mut sink).expect("gbrjob");
    let job_file = sink
        .files()
        .iter()
        .find(|f| f.name == "spans-job.gbrjob")
        .expect("gbrjob");
    let job: serde_json::Value = serde_json::from_slice(&job_file.bytes).expect("json");
    let attrs = job["FilesAttributes"].as_array().unwrap();
    let job_funcs: BTreeMap<&str, &str> = attrs
        .iter()
        .map(|e| (e["Path"].as_str().unwrap(), e["FileFunction"].as_str().unwrap()))
        .collect();
    assert_eq!(job_funcs["spans-F_Cu-In1_Cu.drl"], "Plated,1,2,Micro");
    assert_eq!(job_funcs["spans-F_Cu-In2_Cu.drl"], "Plated,1,3,Blind");
    assert_eq!(job_funcs["spans-In1_Cu-In2_Cu.drl"], "Plated,2,3,Buried");
    assert_eq!(
        job_funcs["spans-In2_Cu-B_Cu-backdrill.drl"],
        "NonPlated,3,4,Backdrill"
    );
}

// req: REQ_OUT_031
#[test]
fn req_out_031_backdrill_depth_or_stop_layer_written_in_drill_file() {
    let mut b = four_layer_board_with_spans();
    let in1 = b.stack.layer("In1.Cu").unwrap().uid;

    // Add a top back-drill stopping at In1.Cu and a bottom back-drill specified by stub.
    b.vias.push(Via {
        pos: Point::new(70_000_000, 20_000_000),
        size: 700_000,
        drill: 350_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack {
            back_drill: BackDrill {
                top: Some(BackDrillCut {
                    stop: BackDrillStop::Layer(in1),
                    size: 500_000,
                }),
                bottom: Some(BackDrillCut {
                    stop: BackDrillStop::Stub(150_000),
                    size: 600_000,
                }),
            },
            ..Default::default()
        },
        uuid: "via-bd-both".into(),
        drill_info: DrillInfo::default(),
    });

    let files = generate_drill_files(&b, "bd", Point::ZERO, &Default::default())
        .expect("generate drill files");
    let by_name: BTreeMap<&str, &str> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();

    // Top back-drill stopping at In1.Cu: must have Z depth on tool line and In1.Cu in header comment.
    let top_bd = by_name["bd-F_Cu-In1_Cu-backdrill.drl"];
    assert!(
        top_bd.contains("In1.Cu"),
        "top back-drill file must name must-not-cut/stop layer In1.Cu:\n{top_bd}"
    );
    assert!(
        top_bd.lines().any(|l| l.starts_with(';') && l.contains("In1.Cu")),
        "header comment must name must-not-cut layer In1.Cu:\n{top_bd}"
    );
    assert!(
        top_bd.lines().any(|l| l.starts_with('T') && l.contains('C') && l.contains('Z')),
        "tool definition must include Z depth:\n{top_bd}"
    );

    // Bottom back-drill by stub: must have Z depth on tool line and depth/stub in header comment.
    let stub_bd = by_name["bd-B_Cu-B_Cu-backdrill.drl"];
    assert!(
        stub_bd.lines().any(|l| l.starts_with('T') && l.contains('C') && l.contains('Z')),
        "stub back-drill tool definition must include Z depth:\n{stub_bd}"
    );
    assert!(
        stub_bd.lines().any(|l| l.starts_with(';') && l.contains("depth")),
        "stub back-drill header comment must mention depth:\n{stub_bd}"
    );
}

#[test]
fn two_layer_board_output_unchanged() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    for (dir, file) in [
        ("interf_u", "interf_u.kicad_pcb"),
        ("pic_programmer", "pic_programmer.kicad_pcb"),
    ] {
        let (board, _) = ticad_model::load(root.join(dir).join(file)).unwrap();
        let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
        let reg = Registry::with_defaults();
        let defs = vec![OutputDef {
            generator: "excellon".into(),
            settings: Settings::new(),
            name: None,
        }];
        let got = run_outputs(&snap, &reg, &defs, None).expect("run excellon");
        assert_eq!(got.len(), 2, "{dir}: expected exactly PTH and NPTH files");
        assert_eq!(got[0].name, "board-PTH.drl");
        assert_eq!(got[1].name, "board-NPTH.drl");
        assert_eq!(
            std::str::from_utf8(&got[0].bytes).unwrap(),
            excellon(&board, true),
            "{dir}: PTH output changed"
        );
        assert_eq!(
            std::str::from_utf8(&got[1].bytes).unwrap(),
            excellon(&board, false),
            "{dir}: NPTH output changed"
        );
    }
}
