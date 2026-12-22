//! Acceptance tests for DrillTable: per-hole tolerance, finished vs tool size,
//! plating allowance, and deterministic tool numbering (T2.415).

use std::sync::Arc;
use ticad_fab::drill::{DrillSpan, DrillTable, HoleShape};
use ticad_fab::excellon_with_allowance;
use ticad_fab::framework::{Generator, OutputSink, Settings, Snapshot};
use ticad_fab::drill::excellon::ExcellonGenerator;
use ticad_model::board::{Board, Drill, DrillInfo, Footprint, NetId, Pad, PadKind, PadShape, Via};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{BackDrill, BackDrillCut, BackDrillStop, Padstack};
use ticad_model::reflect::{Reflect, Value};
use ticad_model::units::{Nm, Point};

fn test_board_with_holes() -> Board {
    let mut b = Board::new();
    let pth_pad = Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos: Point::new(1_000_000, 1_000_000),
        angle: 0.0,
        size: (1_600_000, 1_600_000),
        drill: Some(Drill {
            size: (800_000, 800_000),
            offset: Point::new(0, 0),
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
        uuid: "pad-pth-1".into(),
    };
    let npth_pad = Pad {
        number: "2".into(),
        kind: PadKind::NpThruHole,
        pos: Point::new(3_000_000, 1_000_000),
        drill: Some(Drill {
            size: (1_000_000, 1_000_000),
            offset: Point::new(0, 0),
            info: DrillInfo::default(),
        }),
        uuid: "pad-npth-1".into(),
        ..pth_pad.clone()
    };
    let slot_pad = Pad {
        number: "3".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Oval,
        pos: Point::new(5_000_000, 1_000_000),
        size: (2_000_000, 1_200_000),
        drill: Some(Drill {
            size: (1_500_000, 800_000),
            offset: Point::new(0, 0),
            info: DrillInfo::default(),
        }),
        uuid: "pad-slot-1".into(),
        ..pth_pad.clone()
    };
    b.footprints.push(Footprint {
        lib_id: "Test:FP".into(),
        reference: "J1".into(),
        value: "CONN".into(),
        layer: LayerId::F_CU,
        pos: Point::new(0, 0),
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
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-1".into(),
        drill_info: DrillInfo::default(),
    });
    b
}

// req: REQ_OUT_029
#[test]
fn req_out_029_hole_tolerance_stored_reloaded_and_carried_into_table() {
    let dir = std::env::temp_dir().join(format!("ticad-drill-tol-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb_path = dir.join("tol.kicad_pcb");

    let src = r#"(kicad_pcb
	(version 20240108)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(31 "B.Cu" signal)
	)
	(net 0 "")
	(footprint "Test:Pad"
		(layer "F.Cu")
		(at 0 0)
		(uuid "fp-uuid")
		(property "Reference" "J1" (at 0 0 0) (layer "F.SilkS") (uuid "ref-uuid"))
		(pad "1" thru_hole circle (at 1 1) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (uuid "pad-uuid-1"))
		(pad "2" thru_hole circle (at 3 1) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (uuid "pad-uuid-2"))
	)
	(via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 0) (uuid "via-uuid-1"))
)
"#;
    std::fs::write(&pcb_path, src).unwrap();

    // Set per-hole tolerance via Reflect (the same path `object.set` uses) and save.
    let (mut board, mut tree) = ticad_model::load(&pcb_path).unwrap();
    board.footprints[0].pads[0]
        .set("Drill_Tolerance", Value::Str("+0.05/-0.02".into()))
        .unwrap();
    board.vias[0]
        .set("Drill_Tolerance", Value::Str("±0.03".into()))
        .unwrap();
    assert_eq!(
        board.footprints[0].pads[0].get("Drill_Tolerance").unwrap(),
        Value::Str("+0.05/-0.02".into())
    );
    assert_eq!(
        board.vias[0].get("Drill_Tolerance").unwrap(),
        Value::Str("±0.03".into())
    );

    ticad_model::drill_info::write(&board, &mut tree).unwrap();
    std::fs::write(&pcb_path, ticad_sexpr::to_compact(&tree)).unwrap();

    // Reload and verify tolerances survive and appear in DrillTable as distinct tools.
    let (reloaded, _) = ticad_model::load(&pcb_path).unwrap();
    let table = DrillTable::from_board(&reloaded, 0);

    let via_tool = table
        .tools()
        .iter()
        .find(|t| t.finished_size == 300_000)
        .expect("via tool");
    assert_eq!(via_tool.tolerance, Some((30_000, 30_000)));
    assert_eq!(via_tool.quantity, 1);

    // Two 0.8 mm pads with different tolerances must produce two separate tools.
    let pad_tools: Vec<_> = table
        .tools()
        .iter()
        .filter(|t| t.finished_size == 800_000 && t.shape == HoleShape::Round)
        .collect();
    assert_eq!(pad_tools.len(), 2, "different tolerances split tools: {pad_tools:?}");
    assert!(pad_tools.iter().any(|t| t.tolerance == Some((50_000, 20_000)) && t.quantity == 1));
    assert!(pad_tools.iter().any(|t| t.tolerance.is_none() && t.quantity == 1));

    let _ = std::fs::remove_dir_all(&dir);
}

// req: REQ_OUT_030
#[test]
fn req_out_030_finished_size_reported_separately_from_tool_size() {
    let b = test_board_with_holes();
    let allowance: Nm = 100_000; // 0.1 mm plating allowance
    let table = DrillTable::from_board(&b, allowance);

    // Plated via: finished = 0.3 mm, tool = 0.4 mm.
    let via_tool = table
        .tools()
        .iter()
        .find(|t| t.finished_size == 300_000 && t.plated)
        .expect("plated via tool");
    assert_eq!(via_tool.finished_size, 300_000);
    assert_eq!(via_tool.tool_size, 400_000);

    // Plated pad: finished = 0.8 mm, tool = 0.9 mm.
    let pth_tool = table
        .tools()
        .iter()
        .find(|t| t.finished_size == 800_000 && t.shape == HoleShape::Round && t.plated)
        .expect("plated pad tool");
    assert_eq!(pth_tool.finished_size, 800_000);
    assert_eq!(pth_tool.tool_size, 900_000);

    // Non-plated pad: finished = 1.0 mm, tool = 1.0 mm (no plating allowance).
    let npth_tool = table
        .tools()
        .iter()
        .find(|t| t.finished_size == 1_000_000 && !t.plated)
        .expect("npth pad tool");
    assert_eq!(npth_tool.finished_size, 1_000_000);
    assert_eq!(npth_tool.tool_size, 1_000_000);

    // Plated slot: finished = 0.8 mm, tool = 0.9 mm, distinct from round 0.8 mm.
    let slot_tool = table
        .tools()
        .iter()
        .find(|t| t.finished_size == 800_000 && t.shape == HoleShape::Slot)
        .expect("plated slot tool");
    assert_eq!(slot_tool.finished_size, 800_000);
    assert_eq!(slot_tool.tool_size, 900_000);

    // Excellon output reads the tool size from DrillTable.
    let pth_drl = excellon_with_allowance(&b, true, allowance);
    assert!(pth_drl.contains("C0.4\n") || pth_drl.contains("C0.40"), "{pth_drl}");
    assert!(pth_drl.contains("C0.9\n") || pth_drl.contains("C0.90"), "{pth_drl}");
    assert!(!pth_drl.contains("C0.3\n"), "{pth_drl}");

    // ExcellonGenerator with plating_allowance setting also uses DrillTable.
    let snap = Snapshot::new(Arc::new(b), "test");
    let mut settings = Settings::new();
    settings.set("plating_allowance", toml::Value::Float(0.1));
    settings.set("plated", toml::Value::Boolean(true));
    let mut sink = OutputSink::new();
    ExcellonGenerator.generate(&snap, &settings, &mut sink).unwrap();
    let files = sink.into_files();
    assert_eq!(files.len(), 1);
    assert_eq!(String::from_utf8_lossy(&files[0].bytes), pth_drl);
}

#[test]
fn drill_table_numbering_is_deterministic() {
    let mut b1 = test_board_with_holes();
    // Add a back-drilled via to verify back-drill depth/stop layer is recorded.
    let in1 = b1.stack.layers.iter().find(|l| l.name == "F.Cu").unwrap().uid;
    b1.vias[0].padstack.back_drill = BackDrill {
        top: Some(BackDrillCut {
            stop: BackDrillStop::Layer(in1),
            size: 500_000,
        }),
        bottom: None,
    };

    // Build a second board with footprints, pads, and vias in reversed order.
    let via2 = Via {
        pos: Point::new(6_000_000, 6_000_000),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-2".into(),
        drill_info: DrillInfo::default(),
    };
    let mut b2 = b1.clone();
    b2.footprints[0].pads.reverse();
    let existing_vias: Vec<_> = b2.vias.iter().cloned().collect();
    b2.vias.clear();
    b2.vias.push(via2.clone());
    for v in existing_vias.into_iter().rev() {
        b2.vias.push(v);
    }
    b1.vias.push(via2);

    let t1 = DrillTable::from_board(&b1, 50_000);
    let t2 = DrillTable::from_board(&b2, 50_000);

    assert_eq!(t1.tools().len(), t2.tools().len());
    for (a, c) in t1.tools().iter().zip(t2.tools().iter()) {
        assert_eq!(a.number, c.number);
        assert_eq!(a.symbol, c.symbol);
        assert_eq!(a.finished_size, c.finished_size);
        assert_eq!(a.tool_size, c.tool_size);
        assert_eq!(a.tolerance, c.tolerance);
        assert_eq!(a.plated, c.plated);
        assert_eq!(a.span, c.span);
        assert_eq!(a.shape, c.shape);
        assert_eq!(a.quantity, c.quantity);
        assert_eq!(a.back_drill, c.back_drill);
    }

    // Tool numbers are 1..=N in order.
    for (i, tool) in t1.tools().iter().enumerate() {
        assert_eq!(tool.number, i + 1);
        assert!(!tool.symbol.is_empty());
        assert_eq!(tool.quantity, tool.hits.len());
    }

    // Back-drill tool records stop layer and depth.
    let bd = t1
        .tools()
        .iter()
        .find(|t| t.back_drill.is_some())
        .expect("back-drill tool");
    let bd_info = bd.back_drill.as_ref().unwrap();
    assert_eq!(bd_info.stop_layer.as_deref(), Some("F.Cu"));
    assert_eq!(bd_info.depth, Some(0));

    // A pad and a via at the exact same position are both counted (no hole dropped or doubled).
    let mut b3 = test_board_with_holes();
    let pad_pos = b3.footprints[0].pads[0].pos;
    b3.vias.push(Via {
        pos: pad_pos,
        size: 1_200_000,
        drill: 800_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-coincident".into(),
        drill_info: DrillInfo::default(),
    });
    let t3 = DrillTable::from_board(&b3, 0);
    assert_eq!(t3.total_holes(), 5);
    let tool_08 = t3
        .tools()
        .iter()
        .find(|t| t.finished_size == 800_000 && t.shape == HoleShape::Round && t.span == DrillSpan { start: LayerId::F_CU, end: LayerId::B_CU })
        .unwrap();
    assert_eq!(tool_08.quantity, 2);
}
