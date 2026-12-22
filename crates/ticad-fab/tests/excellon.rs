//! Acceptance tests for T2.535 Excellon drill generator
//! (REQ_OUT_018, REQ_OUT_021, ARCH_OUT_003).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use ticad_fab::drill::excellon::{CoordinateFormat, ExcellonSettings, ExcellonUnits, ZeroSuppression};
use ticad_fab::drill::DrillTable;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::origin::relative_point;
use ticad_model::board::{Board, Drill, DrillInfo, Footprint, NetId, Pad, PadKind, PadShape, Via};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::Padstack;
use ticad_model::units::{fmt_mm, Nm, Point};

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
        pad_to_die_delay: None,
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
    let pth_pad_1mm = Pad {
        number: "4".into(),
        kind: PadKind::ThruHole,
        pos: Point::new(30_000_000, 10_000_000),
        drill: Some(Drill {
            size: (1_000_000, 1_000_000),
            offset: Point::new(0, 0),
            info: DrillInfo::default(),
        }),
        uuid: "pad-pth-1mm".into(),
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
        pads: vec![pth_pad, npth_pad, pth_pad_1mm, slot_pad],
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
    let table = DrillTable::from_board(&board, 0);

    // Separate (default): two files, PTH and NPTH.
    let separate = run_excellon(&board, Settings::new());
    assert_eq!(separate.len(), 2);
    assert_eq!(separate[0].0, "board-PTH.drl");
    assert_eq!(separate[1].0, "board-NPTH.drl");
    assert!(separate[0].1.contains("TF.FileFunction,Plated,"));
    assert!(separate[1].1.contains("TF.FileFunction,NonPlated,"));

    let (_, pth_tools, pth_hits) = parse_excellon_hits(&separate[0].1);
    let (_, npth_tools, npth_hits) = parse_excellon_hits(&separate[1].1);
    assert_eq!(pth_hits.len(), 4, "via + 2 pth pads + pth slot");
    assert_eq!(npth_hits.len(), 1, "npth pad");

    // Tool numbers in both files match DrillTable::tools() (global numbering, no restart at T1).
    let expected_pth_nums: Vec<usize> = table.tools().iter().filter(|t| t.plated).map(|t| t.number).collect();
    let expected_npth_nums: Vec<usize> = table.tools().iter().filter(|t| !t.plated).map(|t| t.number).collect();
    assert_eq!(pth_tools.keys().copied().collect::<Vec<_>>(), expected_pth_nums);
    assert_eq!(npth_tools.keys().copied().collect::<Vec<_>>(), expected_npth_nums);
    assert!(
        npth_tools.keys().all(|k| !pth_tools.contains_key(k)),
        "PTH and NPTH tool numbers must not collide: pth={pth_tools:?} npth={npth_tools:?}"
    );

    // Merged: one file containing all holes from both PTH and NPTH.
    let mut merged_settings = Settings::new();
    merged_settings.set("merge_pth_npth", toml::Value::Boolean(true));
    let merged = run_excellon(&board, merged_settings);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].0, "board.drl");
    let file_func_line = merged[0]
        .1
        .lines()
        .find(|l| l.contains("TF.FileFunction"))
        .expect("FileFunction line");
    assert!(file_func_line.contains("TF.FileFunction,MixedPlating,1,"), "{file_func_line}");
    assert!(!file_func_line.ends_with(",PTH"), "mixed file must not end with ,PTH: {file_func_line}");
    assert!(merged[0].1.contains("; #@! TA.AperFunction,Plated\n"));
    assert!(merged[0].1.contains("; #@! TA.AperFunction,NonPlated\n"));

    let (_, merged_tools, merged_hits) = parse_excellon_hits(&merged[0].1);
    assert_eq!(merged_hits.len(), pth_hits.len() + npth_hits.len());

    // Equal-size 1.0 mm PTH pad (30, -10) and 1.0 mm NPTH pad (25.4, -12.7) must use different T codes.
    let pth_1mm_tool = merged_hits
        .iter()
        .find(|(_, h)| *h == ParsedHit::Round(30_000_000, -10_000_000))
        .map(|(t, _)| *t)
        .expect("1.0 mm PTH hit");
    let npth_1mm_tool = merged_hits
        .iter()
        .find(|(_, h)| *h == ParsedHit::Round(25_400_000, -12_700_000))
        .map(|(t, _)| *t)
        .expect("1.0 mm NPTH hit");
    assert_ne!(
        pth_1mm_tool, npth_1mm_tool,
        "1.0 mm PTH and 1.0 mm NPTH must be in separate tools in merged file"
    );
    assert_eq!(merged_tools[&pth_1mm_tool], 1.0);
    assert_eq!(merged_tools[&npth_1mm_tool], 1.0);
}

/// Frozen copy of `excellon_with_origin` from `main` before T2.535 (used to verify
/// `default_output_byte_identical_to_before` without circularly calling `fab_files()`).
fn frozen_main_excellon(b: &Board, plated: bool) -> String {
    use std::fmt::Write as _;
    let table = DrillTable::from_board(b, 0);
    let mut by_tool_size: BTreeMap<Nm, Vec<&ticad_fab::drill::DrillHit>> = BTreeMap::new();
    for tool in table.tools() {
        if tool.plated != plated || tool.back_drill.is_some() {
            continue;
        }
        by_tool_size.entry(tool.tool_size).or_default().extend(tool.hits.iter());
    }
    let mut s = String::new();
    s.push_str("M48\n; DRILL file {ticad} \n");
    let _ = writeln!(
        s,
        "; #@! TF.FileFunction,{},1,{},PTH",
        if plated { "Plated" } else { "NonPlated" },
        b.copper_stack().len()
    );
    s.push_str("FMAT,2\nMETRIC\n");
    for (idx, d) in by_tool_size.keys().enumerate() {
        let t = idx + 1;
        let _ = writeln!(s, "T{t}C{}", fmt_mm(*d));
    }
    s.push_str("%\nG90\nG05\n");
    for (idx, hits) in by_tool_size.into_values().enumerate() {
        let t = idx + 1;
        let _ = writeln!(s, "T{t}");
        for hit in hits {
            match hit.slot {
                None => {
                    let rel = relative_point(hit.pos, Point::ZERO);
                    let _ = writeln!(s, "X{}Y{}", fmt_mm(rel.x), fmt_mm(-rel.y));
                }
                Some((a, e)) => {
                    let ra = relative_point(a, Point::ZERO);
                    let re = relative_point(e, Point::ZERO);
                    let _ = writeln!(
                        s,
                        "X{}Y{}G85X{}Y{}",
                        fmt_mm(ra.x),
                        fmt_mm(-ra.y),
                        fmt_mm(re.x),
                        fmt_mm(-re.y)
                    );
                }
            }
        }
    }
    s.push_str("M30\n");
    s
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

    // interf_u has no NPTH holes and one tool per size, so default output is byte-identical to main.
    let interf_path = root.join("interf_u/interf_u.kicad_pcb");
    let (interf_board, _) = ticad_model::load(&interf_path).unwrap();
    let interf_got = run_excellon(&interf_board, Settings::new());
    let interf_expected = vec![
        ("board-PTH.drl".to_string(), frozen_main_excellon(&interf_board, true)),
        ("board-NPTH.drl".to_string(), frozen_main_excellon(&interf_board, false)),
    ];
    assert_eq!(interf_got, interf_expected, "interf_u: default Excellon output differs from main");

    // pic_programmer has 2 NPTH tools (T12, T13 in DrillTable): PTH.drl is byte-identical to main,
    // and NPTH.drl is byte-identical to main once global DrillTable tool numbers (T12/T13) are
    // mapped to per-file T1/T2 (conflict with plan's byte-identity note vs ARCH_OUT_003).
    let pic_path = root.join("pic_programmer/pic_programmer.kicad_pcb");
    let (pic_board, _) = ticad_model::load(&pic_path).unwrap();
    let pic_got = run_excellon(&pic_board, Settings::new());
    assert_eq!(pic_got[0].1, frozen_main_excellon(&pic_board, true), "pic_programmer PTH differs from main");
    let npth_normalized = pic_got[1]
        .1
        .replace("T12C", "T1C")
        .replace("T13C", "T2C")
        .replace("\nT12\n", "\nT1\n")
        .replace("\nT13\n", "\nT2\n");
    assert_eq!(npth_normalized, frozen_main_excellon(&pic_board, false), "pic_programmer NPTH body differs from main");
    assert!(pic_got[1].1.contains("T12C3.5\nT13C4.3\n"));
}

#[test]
fn coordinate_overflow_returns_error_in_fixed_width_modes() {
    let mut board = Board::new();
    board.vias.push(Via {
        pos: Point::new(1_000_000_000, 0), // 1000.0 mm — overflows 3.3 format
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Padstack::default(),
        uuid: "via-overflow".into(),
        drill_info: DrillInfo::default(),
    });

    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board), "overflow".to_string());
    for zero in ["trailing", "none", "leading"] {
        let mut s = Settings::new();
        s.set("zero_suppression", toml::Value::String(zero.into()));
        s.set("coordinate_format", toml::Value::String("3.3".into()));
        let defs = vec![OutputDef {
            generator: "excellon".to_string(),
            settings: s,
            name: None,
        }];
        let err = run_outputs(&snap, &reg, &defs, None).unwrap_err();
        assert!(err.contains("overflows 3.3 mm"), "{zero}: {err}");
    }

    // Decimal mode has no integer_digits cap and succeeds.
    let mut dec_s = Settings::new();
    dec_s.set("zero_suppression", toml::Value::String("decimal".into()));
    dec_s.set("coordinate_format", toml::Value::String("3.3".into()));
    let defs = vec![OutputDef {
        generator: "excellon".to_string(),
        settings: dec_s,
        name: None,
    }];
    assert!(run_outputs(&snap, &reg, &defs, None).is_ok());
}
