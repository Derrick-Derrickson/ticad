//! Tests for the drill map generator (T2.568, ARCH_OUT_003).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ticad_fab::drill::map::{DrillMap, DrillMapGenerator, DrillMapPrimitive};
use ticad_fab::drill::report::{build_report_rows, render_text, ReportUnits};
use ticad_fab::drill::DrillTable;
use ticad_fab::framework::{Generator, OutputSink, Registry, Settings, Snapshot};
use ticad_fab::gerber_read::{rasterise, read_flashes};
use ticad_model::board::{Board, Drill, DrillInfo, Footprint, Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, Via};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::Padstack;
use ticad_model::stack::LayerStack;
use ticad_model::units::Point;

fn make_pad(
    number: &str,
    kind: PadKind,
    pos: Point,
    drill_size: (i64, i64),
    info: DrillInfo,
) -> Pad {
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
    let mut b = Board::new();
    b.stack = LayerStack::default_for(&["F.Cu".into(), "B.Cu".into()], 1_600_000);

    // Rectangular board outline: 0..40 mm x 0..25 mm (y-down).
    b.graphics.push(Graphic {
        uuid: "outline-rect".into(),
        layer: LayerId::EDGE_CUTS,
        net: NetId::NONE,
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(0, 0),
            b: Point::new(40_000_000, 25_000_000),
        }),
        width: 150_000,
        filled: false,
    });

    // Two 0.4 mm vias and one 0.6 mm via.
    for (i, (x, y, drill)) in [
        (5_000_000, 5_000_000, 400_000),
        (10_000_000, 5_000_000, 400_000),
        (15_000_000, 5_000_000, 600_000),
    ]
    .into_iter()
    .enumerate()
    {
        b.vias.push(Via {
            pos: Point::new(x, y),
            size: drill + 400_000,
            drill,
            drill_info: DrillInfo::default(),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: NetId::NONE,
            padstack: Padstack::default(),
            locked: false,
            unused: Default::default(),
            uuid: format!("via-{i}"),
        });
    }

    // Footprint with 0.8 mm PTH pads (explicit symbol "A"), 1.0 mm NPTH pad, and 1.5x0.8 mm slot.
    let pth_info = DrillInfo {
        tolerance: Some((50_000, 20_000)),
        symbol: "A".into(),
    };
    b.footprints.push(Footprint {
        lib_id: "Test:FP".into(),
        reference: "J1".into(),
        value: "CONN".into(),
        layer: LayerId::F_CU,
        pos: Point::ZERO,
        angle: 0.0,
        locked: false,
        pads: vec![
            make_pad(
                "1",
                PadKind::ThruHole,
                Point::new(10_000_000, 15_000_000),
                (800_000, 800_000),
                pth_info.clone(),
            ),
            make_pad(
                "2",
                PadKind::ThruHole,
                Point::new(15_000_000, 15_000_000),
                (800_000, 800_000),
                pth_info,
            ),
            make_pad(
                "3",
                PadKind::NpThruHole,
                Point::new(25_000_000, 15_000_000),
                (1_000_000, 1_000_000),
                DrillInfo::default(),
            ),
            make_pad(
                "4",
                PadKind::ThruHole,
                Point::new(32_000_000, 15_000_000),
                (1_500_000, 800_000),
                DrillInfo::default(),
            ),
        ],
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
        uuid: "fp-j1".into(),
    });

    b
}

#[test]
fn drill_map_gerber_marks_each_hole_with_symbol_per_tool() {
    let board = sample_board();
    let table = DrillTable::from_board(&board, 0);
    let map = DrillMap::from_board(&board, &table, ReportUnits::Mm);
    let gerber = map.to_gerber("test-board").expect("drill map gerber");

    // Read back flashes with the Gerber reader: symbol count must equal hole count.
    let flashes = read_flashes(&gerber);
    assert_eq!(
        flashes.len(),
        table.total_holes(),
        "Gerber flash count must equal total hole count"
    );

    // Every tool must map to a unique aperture code, and every hole hit must match a flash.
    let mut tool_apertures: BTreeMap<usize, BTreeSet<u32>> = BTreeMap::new();
    let mut all_apertures: BTreeSet<u32> = BTreeSet::new();
    for tool in table.tools() {
        for hit in &tool.hits {
            let hx = hit.pos.x as f64 / 1_000_000.0;
            let hy = -(hit.pos.y as f64) / 1_000_000.0;
            let matched = flashes
                .iter()
                .find(|f| (f.x_mm - hx).abs() < 1e-3 && (f.y_mm - hy).abs() < 1e-3)
                .unwrap_or_else(|| {
                    panic!(
                        "missing flash for tool {} ({}) at ({hx}, {hy})",
                        tool.number, tool.symbol
                    )
                });
            tool_apertures
                .entry(tool.number)
                .or_default()
                .insert(matched.aperture);
            all_apertures.insert(matched.aperture);
        }
    }
    assert_eq!(
        all_apertures.len(),
        table.tools().len(),
        "each tool should have its own distinct aperture macro"
    );
    for (tool_num, aps) in &tool_apertures {
        assert_eq!(
            aps.len(),
            1,
            "tool {tool_num} should use a single consistent aperture"
        );
    }

    // Rasterise with gerber_read and verify every hole location is marked and symbols differ in monochrome.
    let (w, h) = (400u32, 300u32);
    let (x0, y0, span) = (-2.0, -27.0, 44.0);
    let img = rasterise(&gerber, x0, y0, span, w, h);
    let px_per_mm = w as f64 / span;

    let sample_patch = |hx_mm: f64, hy_mm: f64| -> Vec<u8> {
        let cx = ((hx_mm - x0) * px_per_mm).round() as i32;
        let cy = (h as f64 - (hy_mm - y0) * px_per_mm).round() as i32;
        let mut patch = Vec::new();
        for dy in -6..=6 {
            for dx in -6..=6 {
                let x = (cx + dx).clamp(0, w as i32 - 1) as u32;
                let y = (cy + dy).clamp(0, h as i32 - 1) as u32;
                patch.push(img[(y * w + x) as usize]);
            }
        }
        patch
    };

    let mut tool_patches: Vec<Vec<u8>> = Vec::new();
    for tool in table.tools() {
        let mut first_patch: Option<Vec<u8>> = None;
        for hit in &tool.hits {
            let hx = hit.pos.x as f64 / 1_000_000.0;
            let hy = -(hit.pos.y as f64) / 1_000_000.0;
            let patch = sample_patch(hx, hy);
            assert!(
                patch.iter().any(|&v| v > 0),
                "hole at ({hx}, {hy}) for tool {} has no rendered coverage",
                tool.number
            );
            if first_patch.is_none() {
                first_patch = Some(patch);
            }
        }
        tool_patches.push(first_patch.unwrap());
    }
    for i in 0..tool_patches.len() {
        for j in (i + 1)..tool_patches.len() {
            assert_ne!(
                tool_patches[i], tool_patches[j],
                "tools {} and {} should be distinguishable in monochrome",
                table.tools()[i].number,
                table.tools()[j].number
            );
        }
    }
}

#[test]
fn symbols_match_drill_report() {
    let board = sample_board();
    let table = DrillTable::from_board(&board, 0);
    let map = DrillMap::from_board(&board, &table, ReportUnits::Mm);

    let report_rows = build_report_rows(&table, ReportUnits::Mm);
    let report_text = render_text(&table, "test-board", ReportUnits::Mm);

    // Every hole symbol primitive in the DrillMap must match the corresponding DrillReportRow symbol.
    let hole_symbols: Vec<(usize, &str)> = map
        .primitives
        .iter()
        .filter_map(|p| match p {
            DrillMapPrimitive::Symbol {
                tool_number,
                symbol,
                is_hole: true,
                ..
            } => Some((*tool_number, symbol.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(hole_symbols.len(), table.total_holes());

    for (tool, row) in table.tools().iter().zip(report_rows.iter()) {
        assert_eq!(tool.symbol, row.symbol);
        assert!(report_text.contains(&row.symbol));
        let count_in_map = hole_symbols
            .iter()
            .filter(|(num, sym)| *num == tool.number && *sym == row.symbol)
            .count();
        assert_eq!(
            count_in_map, tool.quantity,
            "drill map symbol count for {} ({}) must match drill report quantity",
            row.tool, row.symbol
        );
    }

    // Legend must also contain a non-hole Symbol primitive for each tool matching the report symbol.
    let legend_symbols: Vec<(usize, &str)> = map
        .primitives
        .iter()
        .filter_map(|p| match p {
            DrillMapPrimitive::Symbol {
                tool_number,
                symbol,
                is_hole: false,
                ..
            } => Some((*tool_number, symbol.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(legend_symbols.len(), report_rows.len());
    for ((num, sym), row) in legend_symbols.iter().zip(report_rows.iter()) {
        assert_eq!(format!("T{num}"), row.tool);
        assert_eq!(*sym, row.symbol);
    }

    // Generator integration and determinism check.
    let reg = Registry::with_defaults();
    assert!(
        reg.get("drill_map").is_some(),
        "drill_map generator should be registered"
    );
    let snap = Snapshot::new(Arc::new(board), "test-board");
    let mut sink1 = OutputSink::new();
    let mut sink2 = OutputSink::new();
    DrillMapGenerator
        .generate(&snap, &Settings::default(), &mut sink1)
        .unwrap();
    DrillMapGenerator
        .generate(&snap, &Settings::default(), &mut sink2)
        .unwrap();
    let files1 = sink1.into_files();
    let files2 = sink2.into_files();
    assert_eq!(files1.len(), 1);
    assert_eq!(files1[0].name, "test-board-drill-map.gbr");
    assert_eq!(files1, files2, "drill map output must be deterministic");
}
