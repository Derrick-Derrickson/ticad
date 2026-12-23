//! Acceptance test for T4.028 counterbore and countersink in drill outputs
//! (REQ_BRD_045, ARCH_OUT_003).

use std::collections::BTreeMap;
use std::sync::Arc;

use ticad_fab::drill::excellon::ExcellonSettings;
use ticad_fab::drill::report::{render_csv, render_text, ReportUnits};
use ticad_fab::drill::spans::{generate_drill_files, SpanKind};
use ticad_fab::drill::{
    generate_gerber_drill_files, DrillMap, DrillMapPrimitive, DrillTable, GerberDrillSettings,
};
use ticad_fab::fabmodel::{FabModel, FabOptions};
use ticad_fab::framework::Snapshot;
use ticad_model::board::{Board, Drill, DrillInfo, Footprint, NetId, Pad, PadKind, PadShape, Via};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{Face, Padstack, PostMachining, PostMachiningMode};
use ticad_model::stack::LayerStack;
use ticad_model::units::Point;

fn pad(number: &str, x: i64, post: PostMachining) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: number.into(),
        kind: PadKind::NpThruHole,
        shape: PadShape::Circle,
        pos: Point::new(x, 10_000_000),
        angle: 0.0,
        size: (3_200_000, 3_200_000),
        drill: Some(Drill {
            size: (3_200_000, 3_200_000),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        layers: LayerSet::all_copper(),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        unused: Default::default(),
        padstack: Padstack { post_machining: vec![post], ..Padstack::default() },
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

/// Four screw holes: a counterbore and a countersink on each side.
fn board() -> Board {
    use Face::{Bottom, Top};
    use PostMachiningMode::{Counterbore, Countersink};
    let mut b = Board::new();
    b.stack = LayerStack::default_for(&["F.Cu".into(), "B.Cu".into()], 1_600_000);
    let post = |face, mode, size, depth, angle| PostMachining { face, mode, size, depth, angle };
    b.footprints.push(Footprint {
        lib_id: "Test:Screws".into(),
        reference: "H1".into(),
        value: "M3".into(),
        layer: LayerId::F_CU,
        pads: vec![
            pad("1", 10_000_000, post(Top, Counterbore, 6_000_000, 1_100_000, 0.0)),
            pad("2", 20_000_000, post(Top, Countersink, 6_400_000, 900_000, 90.0)),
            pad("3", 30_000_000, post(Bottom, Counterbore, 5_500_000, 800_000, 0.0)),
            pad("4", 40_000_000, post(Bottom, Countersink, 6_200_000, 700_000, 82.5)),
        ],
        pos: Point::ZERO,
        angle: 0.0,
        locked: false,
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
        uuid: "fp-h1".into(),
    });
    b
}

// req: REQ_BRD_045
#[test]
fn req_brd_045_counterbore_and_countersink_in_drill_files_and_table() {
    let b = board();
    let table = DrillTable::from_board(&b, 0);

    // Drill table: the screw holes keep tool 1, then one tool per feature.
    assert_eq!(table.tools().len(), 5);
    assert!(table.tools()[0].post_machining.is_none());
    assert_eq!(table.tools()[0].quantity, 4);
    let features: Vec<_> = table.tools()[1..]
        .iter()
        .map(|t| {
            let p = t.post_machining.expect("post-machining tool");
            assert!(!t.plated);
            (t.number, p.face, p.mode, t.tool_size, p.depth, p.angle_degrees())
        })
        .collect();
    use Face::{Bottom, Top};
    use PostMachiningMode::{Counterbore, Countersink};
    assert_eq!(
        features,
        vec![
            (2, Top, Counterbore, 6_000_000, 1_100_000, 0.0),
            (3, Top, Countersink, 6_400_000, 900_000, 90.0),
            (4, Bottom, Counterbore, 5_500_000, 800_000, 0.0),
            (5, Bottom, Countersink, 6_200_000, 700_000, 82.5),
        ]
    );

    // Excellon: one file per side, with the table's tool numbers, depths and angles.
    let files: BTreeMap<String, String> =
        generate_drill_files(&b, "cb", Point::ZERO, &ExcellonSettings::default())
            .expect("drill files")
            .into_iter()
            .collect();
    let top = &files["cb-top-post-machining.drl"];
    for line in [
        "; Counterbore T2: face=Top, diameter=6 mm, depth=1.1 mm\n",
        "T2C6Z1.1\n",
        "; Countersink T3: face=Top, diameter=6.4 mm, angle=90 deg, depth=0.9 mm\n",
        "T3C6.4Z0.9\n",
        "T2\nX10Y-10\n",
        "T3\nX20Y-10\n",
    ] {
        assert!(top.contains(line), "missing {line:?} in\n{top}");
    }
    assert!(!top.contains("T4") && !top.contains("T5"), "{top}");
    let bottom = &files["cb-bottom-post-machining.drl"];
    for line in [
        "; Counterbore T4: face=Bottom, diameter=5.5 mm, depth=0.8 mm\n",
        "T4C5.5Z0.8\n",
        "; Countersink T5: face=Bottom, diameter=6.2 mm, angle=82.5 deg, depth=0.7 mm\n",
        "T5C6.2Z0.7\n",
        "T4\nX30Y-10\n",
        "T5\nX40Y-10\n",
    ] {
        assert!(bottom.contains(line), "missing {line:?} in\n{bottom}");
    }
    assert!(!bottom.contains("T2") && !bottom.contains("T3"), "{bottom}");
    // The through-hole files hold the holes only.
    let npth = &files["cb-NPTH.drl"];
    assert!(npth.contains("T1C3.2\n") && !npth.contains("T2"), "{npth}");
    assert!(!files["cb-PTH.drl"].contains("C6"), "{}", files["cb-PTH.drl"]);

    // Gerber drill files: the same split per side.
    let gerber: BTreeMap<String, String> =
        generate_gerber_drill_files(&b, "cb", Point::ZERO, &GerberDrillSettings::default())
            .expect("gerber drill files")
            .into_iter()
            .collect();
    for (file, side) in [("cb-top-post-machining-drl.gbr", "Top"), ("cb-bottom-post-machining-drl.gbr", "Bot")] {
        let g = &gerber[file];
        assert!(g.contains(&format!("TF.FileFunction,Other,PostMachining,{side}")), "{g}");
        assert!(g.contains("TA.AperFunction,OtherDrill,Counterbore"), "{g}");
        assert!(g.contains("TA.AperFunction,OtherDrill,Countersink"), "{g}");
    }

    // Drill report: a row per feature, text and CSV.
    let text = render_text(&table, "cb", ReportUnits::Mm);
    let csv = render_csv(&table, ReportUnits::Mm);
    assert!(csv.lines().next().unwrap().ends_with(",Back-Drill,Feature"), "{csv}");
    for (tool, feature) in [
        ("T2", "Top counterbore, depth 1.1000 mm"),
        ("T3", "Top countersink, 90 deg, depth 0.9000 mm"),
        ("T4", "Bottom counterbore, depth 0.8000 mm"),
        ("T5", "Bottom countersink, 82.5 deg, depth 0.7000 mm"),
    ] {
        let row = text.lines().find(|l| l.starts_with(tool)).expect("text row");
        assert!(row.ends_with(feature), "{row}");
        let row = csv.lines().find(|l| l.starts_with(tool)).expect("csv row");
        assert!(row.ends_with(&format!("\"{feature}\"")), "{row}");
    }

    // Drill map: the legend has the same rows, and each feature has a symbol at its hole.
    let map = DrillMap::from_board(&b, &table, ReportUnits::Mm);
    let texts: Vec<&str> = map
        .primitives()
        .iter()
        .filter_map(|p| match p {
            DrillMapPrimitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"Feature"), "{texts:?}");
    assert!(texts.contains(&"Bottom countersink, 82.5 deg, depth 0.7000 mm"), "{texts:?}");
    for tool in &table.tools()[1..] {
        let at = tool.hits[0].pos;
        assert!(
            map.primitives().iter().any(|p| matches!(p, DrillMapPrimitive::Symbol { pos, tool_number, is_hole: true, .. }
                if *pos == at && *tool_number == tool.number)),
            "no symbol for T{}",
            tool.number
        );
    }

    // FabModel: a drill span per side, with the same tool numbers and feature fields, and each
    // hit names the pad of its hole.
    let model = FabModel::from_snapshot(&Snapshot::new(Arc::new(b), "cb"), &FabOptions::default())
        .expect("fabrication model");
    let spans: Vec<_> = model.drills.iter().filter(|s| s.kind == SpanKind::PostMachining).collect();
    assert_eq!(
        spans.iter().map(|s| (s.span.start, s.span.end)).collect::<Vec<_>>(),
        vec![(LayerId::F_CU, LayerId::F_CU), (LayerId::B_CU, LayerId::B_CU)]
    );
    let tools: Vec<_> = spans.iter().flat_map(|s| &s.tools).collect();
    assert_eq!(tools.len(), 4);
    for (tool, want) in tools.iter().zip(&table.tools()[1..]) {
        assert_eq!(
            (tool.number, tool.finished_size, tool.tool_size, tool.plated, tool.post_machining),
            (want.number, want.finished_size, want.tool_size, false, want.post_machining)
        );
        let [hit] = tool.hits.as_slice() else { panic!("one hit for T{}", tool.number) };
        assert_eq!(hit.at, want.hits[0].pos);
        assert_eq!(hit.attrs.component.as_deref(), Some("H1"));
        assert_eq!(hit.attrs.pin.as_deref(), Some((tool.number - 1).to_string().as_str()));
    }
    let holes = model.drills.iter().flat_map(|s| &s.tools).filter(|t| t.post_machining.is_none());
    assert_eq!(holes.map(|t| t.number).collect::<Vec<_>>(), vec![1]);
}

/// Vias are machined too, a countersink without an angle is not written as 0 degrees, a feature
/// that cannot be machined is left out, and a board without features keeps its old report.
// req: REQ_BRD_045
#[test]
fn req_brd_045_via_features_incomplete_features_and_boards_without_any() {
    let post = |mode, size, depth, angle| PostMachining { face: Face::Top, mode, size, depth, angle };
    let mut b = board();
    b.footprints[0].pads = vec![
        pad("1", 10_000_000, post(PostMachiningMode::Counterbore, 0, 1_000_000, 0.0)),
        pad("2", 20_000_000, post(PostMachiningMode::Counterbore, 6_000_000, 0, 0.0)),
    ];
    let plain = DrillTable::from_board(&b, 0);
    assert!(plain.tools().iter().all(|t| t.post_machining.is_none()));
    assert!(!render_text(&plain, "cb", ReportUnits::Mm).contains("Feature"));
    assert!(render_csv(&plain, ReportUnits::Mm).lines().next().unwrap().ends_with(",Back-Drill"));
    let map = DrillMap::from_board(&b, &plain, ReportUnits::Mm);
    assert!(!map.primitives().iter().any(|p| matches!(p, DrillMapPrimitive::Text { text, .. } if text == "Feature")));

    let mut via = Via {
        pos: Point::new(5_000_000, 5_000_000),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-1".into(),
        drill_info: DrillInfo::default(),
    };
    via.padstack.post_machining = vec![post(PostMachiningMode::Countersink, 800_000, 200_000, 0.0)];
    b.vias.push(via);
    let table = DrillTable::from_board(&b, 0);
    let tool = table.tools().iter().find(|t| t.post_machining.is_some()).expect("via countersink");
    assert_eq!((tool.quantity, tool.tool_size), (1, 800_000));
    let text = render_text(&table, "cb", ReportUnits::Mm);
    assert!(text.contains("Top countersink, depth 0.2000 mm") && !text.contains("deg"), "{text}");
    let files = generate_drill_files(&b, "cb", Point::ZERO, &ExcellonSettings::default()).expect("drill files");
    let (_, top) = files.iter().find(|(n, _)| n == "cb-top-post-machining.drl").expect("top file");
    assert!(top.contains("diameter=0.8 mm, depth=0.2 mm\n") && !top.contains("angle"), "{top}");
    assert!(top.contains("X5Y-5\n"), "{top}");
}

/// A countersink as `pcbnew` 10.0.9 saves one given by diameter and angle: no `depth` node. The
/// depth is that of a cone from the diameter down to the hole.
// req: REQ_BRD_045
#[test]
fn req_brd_045_kicad_countersink_without_a_depth() {
    let text = r#"(kicad_pcb (version 20260206) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(footprint "Lib:H" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
		(property "Reference" "H1" (at 0 0 0) (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222222"))
		(pad "1" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "F&B.Cu" "*.Mask")
			(front_post_machining countersink (size 6.2) (angle 90))
			(uuid "33333333-3333-3333-3333-333333333333"))))"#;
    let tree = ticad_model::read::parse_parallel(text).expect("parse");
    let b = ticad_model::read::from_sexpr(&tree).expect("board");
    let padstack = &b.footprints[0].pads[0].padstack;
    let [post] = padstack.post_machining.as_slice() else { panic!("{:?}", padstack.post_machining) };
    assert_eq!((post.size, post.depth, post.angle), (6_200_000, 0, 90.0));
    let written = format!("{:?}", padstack.post_machining_nodes());
    assert!(written.contains("size") && !written.contains("depth"), "{written}");
    use ticad_model::integrity::{check_integrity, Kind};
    assert!(!check_integrity(&b).iter().any(|f| f.kind == Kind::PostMachiningImpossible));

    // (6.2 - 3.2) / 2 / tan(45 deg)
    let table = DrillTable::from_board(&b, 0);
    let tool = table.tools().iter().find(|t| t.post_machining.is_some()).expect("countersink");
    assert_eq!(tool.post_machining.map(|p| p.depth), Some(1_500_000));
    let text = render_text(&table, "cs", ReportUnits::Mm);
    assert!(text.contains("Top countersink, 90 deg, depth 1.5000 mm"), "{text}");

    // On a slot, integrity and the drill table both take the narrow side as the hole.
    let mut slot = b.clone();
    let drill = slot.footprints[0].pads[0].drill.as_mut().expect("drill");
    drill.size = (3_200_000, 8_000_000);
    assert!(!check_integrity(&slot).iter().any(|f| f.kind == Kind::PostMachiningImpossible));
    let table = DrillTable::from_board(&slot, 0);
    assert!(table.tools().iter().any(|t| t.post_machining.is_some_and(|p| p.depth == 1_500_000)));
}
