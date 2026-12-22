//! Acceptance tests for DrillReportGenerator and back-drill data in drill tables (T2.536).

use std::sync::Arc;
use ticad_fab::drill::report::{render_csv, render_text, DrillReportGenerator, ReportUnits};
use ticad_fab::drill::DrillTable;
use ticad_fab::framework::{Generator, OutputSink, Registry, Settings, Snapshot};
use ticad_model::board::{Board, Drill, DrillInfo, Footprint, NetId, Pad, PadKind, PadShape, Via};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{BackDrill, BackDrillCut, BackDrillStop, Padstack};
use ticad_model::stack::LayerStack;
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
    b
}

fn make_pad(number: &str, kind: PadKind, pos: Point, drill_size: (i64, i64), info: DrillInfo) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: number.into(),
        kind,
        shape: if drill_size.0 == drill_size.1 {
            PadShape::Circle
        } else {
            PadShape::Oval
        },
        pos,
        angle: 0.0,
        size: (drill_size.0 + 800_000, drill_size.1 + 800_000),
        drill: Some(Drill {
            size: drill_size,
            offset: Point::ZERO,
            info,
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
        uuid: format!("pad-{number}"),
    }
}

fn sample_board() -> Board {
    let mut b = four_layer_board();
    let pth_info = DrillInfo {
        tolerance: Some((50_000, 20_000)),
        symbol: "A".into(),
    };
    let pad1 = make_pad(
        "1",
        PadKind::ThruHole,
        Point::new(1_000_000, 1_000_000),
        (800_000, 800_000),
        pth_info.clone(),
    );
    let pad2 = make_pad(
        "2",
        PadKind::ThruHole,
        Point::new(3_000_000, 1_000_000),
        (800_000, 800_000),
        pth_info,
    );
    let npth_pad = make_pad(
        "3",
        PadKind::NpThruHole,
        Point::new(5_000_000, 1_000_000),
        (1_000_000, 1_000_000),
        DrillInfo::default(),
    );
    let slot_pad = make_pad(
        "4",
        PadKind::ThruHole,
        Point::new(7_000_000, 1_000_000),
        (1_500_000, 800_000),
        DrillInfo::default(),
    );

    b.footprints.push(Footprint {
        lib_id: "Test:FP".into(),
        reference: "J1".into(),
        value: "CONN".into(),
        layer: LayerId::F_CU,
        pos: Point::ZERO,
        angle: 0.0,
        locked: false,
        pads: vec![pad1, pad2, npth_pad, slot_pad],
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
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-1".into(),
    });

    b.vias.push(Via {
        pos: Point::new(2_000_000, 2_000_000),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::inner(1)),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-1".into(),
        drill_info: DrillInfo {
            tolerance: Some((30_000, 30_000)),
            symbol: String::new(),
        },
    });
    b
}

// req: REQ_OUT_027
#[test]
fn req_out_027_report_lists_symbol_finished_size_tolerance_plating_quantity_and_span_per_tool() {
    let b = sample_board();
    let snap = Snapshot::new(Arc::new(b), "sample");

    // Registered in default Registry.
    let reg = Registry::with_defaults();
    assert!(reg.get("drill_report").is_some(), "drill_report must be registered");

    // Default settings emit both text and CSV reports.
    let mut settings = Settings::new();
    settings.set("plating_allowance", toml::Value::Float(0.1));
    let mut sink = OutputSink::new();
    DrillReportGenerator
        .generate(&snap, &settings, &mut sink)
        .unwrap();
    let files = sink.into_files();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].name, "sample-drill-report.txt");
    assert_eq!(files[1].name, "sample-drill-report.csv");

    let text = String::from_utf8(files[0].bytes.clone()).unwrap();
    let csv = String::from_utf8(files[1].bytes.clone()).unwrap();

    // Check CSV header has all required columns.
    let csv_lines: Vec<&str> = csv.lines().collect();
    assert_eq!(csv_lines.len(), 5, "header + 4 tools: {csv}");
    let header = csv_lines[0];
    for col in [
        "Tool",
        "Symbol",
        "Finished Size",
        "Tool Size",
        "Tolerance",
        "Plating",
        "Quantity",
        "Span",
    ] {
        assert!(header.contains(col), "missing header `{col}` in: {header}");
    }

    // Verify each tool's fields in both text and CSV:
    // 1) Blind via 0.3000 mm, tool 0.4000 mm, ±0.0300 mm, PTH, qty 1, span F.Cu - In1.Cu
    for body in [&text, &csv] {
        assert!(body.contains("0.3000 mm"), "missing via finished size: {body}");
        assert!(body.contains("0.4000 mm"), "missing via tool size: {body}");
        assert!(body.contains("±0.0300 mm"), "missing symmetric tolerance: {body}");
        assert!(body.contains("F.Cu - In1.Cu"), "missing blind via span: {body}");

        // 2) PTH pads 0.8000 mm, tool 0.9000 mm, symbol A, +0.0500/-0.0200 mm, PTH, qty 2, F.Cu - B.Cu
        assert!(body.contains("0.8000 mm"), "missing pad finished size: {body}");
        assert!(body.contains("0.9000 mm"), "missing pad tool size: {body}");
        assert!(body.contains("+0.0500/-0.0200 mm"), "missing asymmetric tolerance: {body}");
        assert!(body.contains("F.Cu - B.Cu"), "missing through span: {body}");
        assert!(body.contains("PTH"), "missing PTH: {body}");

        // 3) NPTH pad 1.0000 mm, NPTH, qty 1
        assert!(body.contains("1.0000 mm"), "missing NPTH finished size: {body}");
        assert!(body.contains("NPTH"), "missing NPTH: {body}");
    }

    // Check the 2-hole PTH pad row in CSV explicitly has symbol "A" and quantity "2".
    let pth_row = csv_lines
        .iter()
        .find(|l| l.contains("+0.0500/-0.0200 mm"))
        .expect("pth pad row");
    assert!(pth_row.contains(",A,"), "expected symbol A in row: {pth_row}");
    assert!(pth_row.contains(",2,"), "expected quantity 2 in row: {pth_row}");

    // Check format = "csv" emits only CSV, and units = "mil" / "in" follow UIG-124/125.
    let mut mil_settings = Settings::new();
    mil_settings.set("format", toml::Value::String("csv".into()));
    mil_settings.set("units", toml::Value::String("mil".into()));
    let mut mil_sink = OutputSink::new();
    DrillReportGenerator
        .generate(&snap, &mil_settings, &mut mil_sink)
        .unwrap();
    let mil_files = mil_sink.into_files();
    assert_eq!(mil_files.len(), 1);
    assert_eq!(mil_files[0].name, "sample-drill-report.csv");
    let mil_csv = String::from_utf8(mil_files[0].bytes.clone()).unwrap();
    assert!(mil_csv.contains(" mil"), "expected space before mil unit: {mil_csv}");
}

// req: REQ_OUT_032
#[test]
fn req_out_032_backdrill_depth_or_stop_layer_listed_in_drill_table() {
    let mut b = four_layer_board();
    let in1_uid = b.stack.layer("In1.Cu").unwrap().uid;

    // Via 1: back-drilled from Top, stopping at layer In1.Cu.
    b.vias.push(Via {
        pos: Point::new(2_000_000, 2_000_000),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack {
            back_drill: BackDrill {
                top: Some(BackDrillCut {
                    stop: BackDrillStop::Layer(in1_uid),
                    size: 500_000,
                }),
                bottom: None,
            },
            ..Default::default()
        },
        uuid: "via-bd-layer".into(),
        drill_info: DrillInfo::default(),
    });

    // Via 2: back-drilled from Bottom with a stub of 0.15 mm (depth computed from stack).
    b.vias.push(Via {
        pos: Point::new(4_000_000, 2_000_000),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack {
            back_drill: BackDrill {
                top: None,
                bottom: Some(BackDrillCut {
                    stop: BackDrillStop::Stub(150_000),
                    size: 550_000,
                }),
            },
            ..Default::default()
        },
        uuid: "via-bd-stub".into(),
        drill_info: DrillInfo::default(),
    });

    let table = DrillTable::from_board(&b, 0);
    let bd_tools: Vec<_> = table
        .tools()
        .iter()
        .filter(|t| t.back_drill.is_some())
        .collect();
    assert_eq!(bd_tools.len(), 2, "expected 2 back-drill tools");

    let text = render_text(&table, "bd-board", ReportUnits::Mm);
    let csv = render_csv(&table, ReportUnits::Mm);

    for body in [&text, &csv] {
        assert!(
            body.contains("In1.Cu"),
            "back-drill stop layer In1.Cu missing from report:\n{body}"
        );
        assert!(
            body.contains("Top") && body.contains("stop"),
            "back-drill face/stop missing from report:\n{body}"
        );
        assert!(
            body.contains("Bottom") && body.contains("depth"),
            "back-drill depth missing from report:\n{body}"
        );
        assert!(
            body.contains(" mm"),
            "back-drill depth unit missing space before mm:\n{body}"
        );
    }
}

#[test]
fn report_is_deterministic() {
    let b1 = sample_board();
    let mut b2 = b1.clone();
    b2.footprints[0].pads.reverse();

    let snap1 = Snapshot::new(Arc::new(b1), "det");
    let snap2 = Snapshot::new(Arc::new(b2), "det");

    let mut s1 = OutputSink::new();
    let mut s2 = OutputSink::new();
    DrillReportGenerator
        .generate(&snap1, &Settings::new(), &mut s1)
        .unwrap();
    DrillReportGenerator
        .generate(&snap2, &Settings::new(), &mut s2)
        .unwrap();

    assert_eq!(s1.into_files(), s2.into_files());

    // Thread-count independence (1 vs 4 threads).
    let pool1 = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let pool4 = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .unwrap();
    let out1 = pool1.install(|| {
        let mut sink = OutputSink::new();
        DrillReportGenerator
            .generate(&snap1, &Settings::new(), &mut sink)
            .unwrap();
        sink.into_files()
    });
    let out4 = pool4.install(|| {
        let mut sink = OutputSink::new();
        DrillReportGenerator
            .generate(&snap1, &Settings::new(), &mut sink)
            .unwrap();
        sink.into_files()
    });
    assert_eq!(out1, out4);
}
