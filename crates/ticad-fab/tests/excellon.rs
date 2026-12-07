//! Acceptance tests for T2.535 Excellon drill generator
//! (REQ_OUT_018, REQ_OUT_021, ARCH_OUT_003).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use ticad_fab::drill::excellon::{CoordinateFormat, ExcellonSettings, ExcellonUnits, ZeroSuppression};
use ticad_fab::fab_files;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::board::{Board, Drill, DrillInfo, Footprint, NetId, Pad, PadKind, PadShape, Via};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::Padstack;
use ticad_model::units::{Nm, Point};

fn test_board() -> Board {
    let mut b = Board::new();
    let pth_pad = Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos: Point::new(10_000_000, 20_000_000),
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
        fab_property: Default::default(),
        uuid: "pad-pth".into(),
    };
    let npth_pad = Pad {
        number: "2".into(),
        kind: PadKind::NpThruHole,
        pos: Point::new(25_400_000, 12_700_000),
        drill: Some(Drill {
            size: (1_000_000, 1_000_000),
            offset: Point::new(0, 0),
            info: DrillInfo::default(),
        }),
        uuid: "pad-npth".into(),
        ..pth_pad.clone()
    };
    let slot_pad = Pad {
        number: "3".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Oval,
        pos: Point::new(15_240_000, 5_080_000),
        size: (2_500_000, 1_200_000),
        drill: Some(Drill {
            size: (2_000_000, 800_000),
            offset: Point::new(0, 0),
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
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-1".into(),
    });
    b.vias.push(Via {
        pos: Point::new(3_175_000, 6_350_000),
        size: 800_000,
        drill: 400_000,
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

fn run_excellon(board: &Board, settings: Settings) -> Vec<(String, String)> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
    let defs = vec![OutputDef {
        generator: "excellon".to_string(),
        settings,
        name: None,
    }];
    run_outputs(&snap, &reg, &defs, None)
        .expect("run excellon")
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 excellon")))
        .collect()
}

#[derive(Debug, PartialEq)]
enum ParsedHit {
    Round(Nm, Nm),
    Slot(Nm, Nm, Nm, Nm),
}

/// Minimal Excellon reader that parses the header format, tool table, and hole hits back into nm.
fn parse_excellon_hits(text: &str) -> (String, BTreeMap<usize, f64>, Vec<(usize, ParsedHit)>) {
    let mut format_line = String::new();
    let mut is_metric = true;
    let mut zero_mode = ZeroSuppression::Decimal;
    let mut int_digits = 3usize;
    let mut dec_digits = 3usize;
    let mut in_header = false;
    let mut tools = BTreeMap::new();
    let mut hits = Vec::new();
    let mut current_tool = 0usize;

    for raw in text.lines() {
        let line = raw.trim();
        if line == "M48" {
            in_header = true;
            continue;
        }
        if line == "%" {
            in_header = false;
            continue;
        }
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if in_header {
            if line.starts_with("METRIC") || line.starts_with("INCH") {
                format_line = line.to_string();
                let parts: Vec<&str> = line.split(',').collect();
                is_metric = parts[0] == "METRIC";
                let mut has_tz_lz = false;
                let mut has_mask = false;
                for &part in &parts[1..] {
                    match part {
                        "TZ" => {
                            zero_mode = ZeroSuppression::SuppressLeading;
                            has_tz_lz = true;
                        }
                        "LZ" => {
                            zero_mode = ZeroSuppression::SuppressTrailing;
                            has_tz_lz = true;
                        }
                        _ if part.contains('.') && part.chars().all(|c| c == '0' || c == '.') => {
                            let (i_s, d_s) = part.split_once('.').unwrap();
                            int_digits = i_s.len();
                            dec_digits = d_s.len();
                            has_mask = true;
                        }
                        _ => {}
                    }
                }
                if has_mask && !has_tz_lz {
                    zero_mode = ZeroSuppression::KeepZeros;
                }
            } else if let Some(rest) = line.strip_prefix('T')
                && let Some((num_s, dia_s)) = rest.split_once('C')
            {
                let num: usize = num_s.parse().expect("tool number");
                let dia: f64 = dia_s.parse().expect("tool diameter");
                tools.insert(num, dia);
            }
            continue;
        }

        if let Some(rest) = line.strip_prefix('T') {
            current_tool = rest.parse().expect("tool select");
            continue;
        }
        if !line.starts_with('X') {
            continue;
        }
        let parse_coord = |s: &str| -> Nm {
            let val_units: f64 = if s.contains('.') || zero_mode == ZeroSuppression::Decimal {
                s.parse().expect("decimal coord")
            } else {
                let neg = s.starts_with('-');
                let digits = s.strip_prefix('-').unwrap_or(s);
                let val_f = match zero_mode {
                    ZeroSuppression::SuppressLeading | ZeroSuppression::KeepZeros => {
                        let raw_i: i64 = digits.parse().expect("tz/keep digits");
                        raw_i as f64 / 10f64.powi(dec_digits as i32)
                    }
                    ZeroSuppression::SuppressTrailing => {
                        let int_len = int_digits.min(digits.len());
                        let int_part: i64 = digits[..int_len].parse().expect("lz int");
                        let frac_str = &digits[int_len..];
                        let frac_val = if frac_str.is_empty() {
                            0.0
                        } else {
                            let f_i: i64 = frac_str.parse().expect("lz frac");
                            f_i as f64 / 10f64.powi(frac_str.len() as i32)
                        };
                        int_part as f64 + frac_val
                    }
                    ZeroSuppression::Decimal => unreachable!(),
                };
                if neg { -val_f } else { val_f }
            };
            let nm_per_unit = if is_metric { 1_000_000.0 } else { 25_400_000.0 };
            (val_units * nm_per_unit).round() as Nm
        };

        let parse_xy = |pair: &str| -> (Nm, Nm) {
            let rest = pair.strip_prefix('X').expect("X");
            let (xs, ys) = rest.split_once('Y').expect("Y");
            (parse_coord(xs), parse_coord(ys))
        };

        if let Some((a, b)) = line.split_once("G85") {
            let (x1, y1) = parse_xy(a);
            let (x2, y2) = parse_xy(b);
            hits.push((current_tool, ParsedHit::Slot(x1, y1, x2, y2)));
        } else {
            let (x, y) = parse_xy(line);
            hits.push((current_tool, ParsedHit::Round(x, y)));
        }
    }

    (format_line, tools, hits)
}

// req: REQ_OUT_018
#[test]
fn req_out_018_excellon_in_each_unit_zero_suppression_and_coordinate_format() {
    let board = test_board();
    // Reference positions from default metric decimal output.
    let ref_files = run_excellon(&board, Settings::new());
    let (_, _, ref_pth_hits) = parse_excellon_hits(&ref_files[0].1);
    let (_, _, ref_npth_hits) = parse_excellon_hits(&ref_files[1].1);

    let cases = [
        ("mm", "decimal", "3.3", "METRIC"),
        ("mm", "leading", "3.3", "METRIC,TZ,000.000"),
        ("mm", "trailing", "3.3", "METRIC,LZ,000.000"),
        ("mm", "none", "4.6", "METRIC,0000.000000"),
        ("inch", "decimal", "2.4", "INCH"),
        ("inch", "leading", "2.4", "INCH,TZ,00.0000"),
        ("inch", "trailing", "2.4", "INCH,LZ,00.0000"),
        ("inch", "none", "2.5", "INCH,00.00000"),
    ];

    for (units, zero, fmt, expected_header) in cases {
        let mut s = Settings::new();
        s.set("units", toml::Value::String(units.into()));
        s.set("zero_suppression", toml::Value::String(zero.into()));
        s.set("coordinate_format", toml::Value::String(fmt.into()));
        let files = run_excellon(&board, s);
        assert_eq!(files.len(), 2, "expected PTH and NPTH for {units}/{zero}/{fmt}");

        for (file_idx, ref_hits) in [(0, &ref_pth_hits), (1, &ref_npth_hits)] {
            let (hdr, _tools, hits) = parse_excellon_hits(&files[file_idx].1);
            assert_eq!(hdr, expected_header, "header mismatch for {units}/{zero}/{fmt}");
            assert_eq!(hits.len(), ref_hits.len(), "hit count mismatch for {units}/{zero}/{fmt}");
            // Tolerance: 1 µm for mm 3.3, ~2.6 µm for inch 2.4 (0.1 mil = 2.54 µm).
            let tol: Nm = if units == "inch" { 3_000 } else { 1_000 };
            for ((t1, h1), (t2, h2)) in hits.iter().zip(ref_hits.iter()) {
                assert_eq!(t1, t2, "tool number mismatch for {units}/{zero}/{fmt}");
                match (h1, h2) {
                    (ParsedHit::Round(x1, y1), ParsedHit::Round(x2, y2)) => {
                        assert!((x1 - x2).abs() <= tol && (y1 - y2).abs() <= tol, "{h1:?} vs {h2:?}");
                    }
                    (ParsedHit::Slot(ax1, ay1, bx1, by1), ParsedHit::Slot(ax2, ay2, bx2, by2)) => {
                        assert!(
                            (ax1 - ax2).abs() <= tol
                                && (ay1 - ay2).abs() <= tol
                                && (bx1 - bx2).abs() <= tol
                                && (by1 - by2).abs() <= tol,
                            "{h1:?} vs {h2:?}"
                        );
                    }
                    _ => panic!("hit kind mismatch: {h1:?} vs {h2:?}"),
                }
            }
        }
    }
}

// req: REQ_OUT_021
#[test]
fn req_out_021_plated_and_non_plated_holes_separate_or_merged() {
    let board = test_board();

    // Separate (default): two files, PTH and NPTH.
    let separate = run_excellon(&board, Settings::new());
    assert_eq!(separate.len(), 2);
    assert_eq!(separate[0].0, "board-PTH.drl");
    assert_eq!(separate[1].0, "board-NPTH.drl");
    assert!(separate[0].1.contains("TF.FileFunction,Plated,"));
    assert!(separate[1].1.contains("TF.FileFunction,NonPlated,"));

    let (_, _, pth_hits) = parse_excellon_hits(&separate[0].1);
    let (_, _, npth_hits) = parse_excellon_hits(&separate[1].1);
    assert_eq!(pth_hits.len(), 3, "via + pth pad + pth slot");
    assert_eq!(npth_hits.len(), 1, "npth pad");

    // Merged: one file containing all holes from both PTH and NPTH.
    let mut merged_settings = Settings::new();
    merged_settings.set("merge_pth_npth", toml::Value::Boolean(true));
    let merged = run_excellon(&board, merged_settings);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].0, "board.drl");
    assert!(merged[0].1.contains("TF.FileFunction,MixedPlating,"));

    let (_, _, merged_hits) = parse_excellon_hits(&merged[0].1);
    assert_eq!(merged_hits.len(), pth_hits.len() + npth_hits.len());
}

#[test]
fn default_output_byte_identical_to_before() {
    let defaults = ExcellonSettings::default();
    assert_eq!(defaults.units, ExcellonUnits::Mm);
    assert_eq!(defaults.zero_suppression, ZeroSuppression::Decimal);
    assert!(!defaults.merge_pth_npth);
    assert_eq!(defaults.coordinate_format, None);
    assert_eq!(CoordinateFormat::default_for(ExcellonUnits::Mm), CoordinateFormat { integer_digits: 3, decimal_digits: 3 });
    assert_eq!(CoordinateFormat::default_for(ExcellonUnits::Inch), CoordinateFormat { integer_digits: 2, decimal_digits: 4 });

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    for rel in [
        "pic_programmer/pic_programmer.kicad_pcb",
        "interf_u/interf_u.kicad_pcb",
    ] {
        let path = root.join(rel);
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let (board, _) = ticad_model::load(&path).unwrap();

        let reg = Registry::with_defaults();
        let snap = Snapshot::new(Arc::new(board.clone()), name.clone());
        let defs = vec![OutputDef {
            generator: "excellon".to_string(),
            settings: Settings::new(),
            name: None,
        }];
        let got: Vec<(String, String)> = run_outputs(&snap, &reg, &defs, None)
            .unwrap()
            .into_iter()
            .map(|f| (f.name, String::from_utf8(f.bytes).unwrap()))
            .collect();
        let expected: Vec<(String, String)> = fab_files(&board, &name)
            .into_iter()
            .filter(|f| f.name.ends_with(".drl"))
            .map(|f| (f.name, f.text))
            .collect();
        assert_eq!(got, expected, "{name}: default Excellon output changed");
    }
}
