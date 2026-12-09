//! Placement file generator tests (REQ_OUT_066, REQ_OUT_067, REQ_OUT_068, ARCH_OUT_006).

use std::path::Path;
use std::sync::Arc;
use ticad_fab::framework::{Generator, OutputSink, Registry, Settings, Snapshot};
use ticad_fab::outputs::{load, render_output};
use ticad_fab::placement::PositionGenerator;
use ticad_fab::position_csv;

fn corpus_board(rel: &str) -> ticad_model::Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(rel);
    ticad_model::load(p).unwrap().0
}

fn run_pos(board: ticad_model::Board, name: &str, pairs: &[(&str, toml::Value)]) -> Vec<(String, String)> {
    let snap = Snapshot::new(Arc::new(board), name.to_string());
    let mut settings = Settings::new();
    for (k, v) in pairs {
        settings.set(*k, v.clone());
    }
    let generator = PositionGenerator;
    generator.settings().validate(&settings).unwrap();
    let mut sink = OutputSink::new();
    generator.generate(&snap, &settings, &mut sink).unwrap();
    sink.into_files()
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).unwrap()))
        .collect()
}

// req: REQ_OUT_066
#[test]
fn req_out_066_placement_file_as_csv_and_fixed_column_per_side_and_combined() {
    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    // pic_programmer has both bottom (JP1) and top (C1, R1, ...) components.
    assert!(board.footprints.iter().any(|f| f.layer == ticad_model::LayerId::B_CU));
    assert!(board.footprints.iter().any(|f| f.layer == ticad_model::LayerId::F_CU));

    // 1. Combined CSV (default): matches position_csv byte-for-byte.
    let combined_csv = run_pos(board.clone(), "pic", &[]);
    assert_eq!(combined_csv.len(), 1);
    assert_eq!(combined_csv[0].0, "pic-pos.csv");
    assert_eq!(combined_csv[0].1, position_csv(&board));
    assert_eq!(
        combined_csv[0].1.lines().next().unwrap(),
        "Ref,Val,Package,PosX,PosY,Rot,Side"
    );

    // 2. Per-side CSV.
    let sep_csv = run_pos(
        board.clone(),
        "pic",
        &[
            ("format", toml::Value::String("csv".into())),
            ("side", toml::Value::String("separate".into())),
        ],
    );
    assert_eq!(sep_csv.len(), 2);
    assert_eq!(sep_csv[0].0, "pic-top-pos.csv");
    assert_eq!(sep_csv[1].0, "pic-bottom-pos.csv");
    assert!(sep_csv[0].1.lines().skip(1).all(|l| l.ends_with(",top")));
    assert!(sep_csv[1].1.lines().skip(1).all(|l| l.ends_with(",bottom")));
    assert!(sep_csv[0].1.lines().count() > 1);
    assert!(sep_csv[1].1.lines().count() > 1);

    // 3. Combined fixed-column text.
    let combined_fixed = run_pos(
        board.clone(),
        "pic",
        &[
            ("format", toml::Value::String("fixed".into())),
            ("side", toml::Value::String("both".into())),
        ],
    );
    assert_eq!(combined_fixed.len(), 1);
    assert_eq!(combined_fixed[0].0, "pic-pos.txt");
    let fixed_lines: Vec<&str> = combined_fixed[0].1.lines().collect();
    assert!(fixed_lines.iter().any(|l| l.contains("## Unit = mm")));
    assert!(fixed_lines.iter().any(|l| l.contains("## Side : All")));
    let header_idx = fixed_lines
        .iter()
        .position(|l| l.starts_with("Ref") && l.contains("PosX") && l.contains("Side"))
        .expect("fixed-column header row");
    // Fixed-column alignment: every data row has "top" or "bottom" starting at the same character column as "Side".
    let side_byte = fixed_lines[header_idx].find("Side").unwrap();
    let side_col = fixed_lines[header_idx][..side_byte].chars().count();
    for row in &fixed_lines[header_idx + 1..] {
        let slice: String = row.chars().skip(side_col).collect();
        assert!(
            slice == "top" || slice == "bottom",
            "expected Side aligned at col {side_col} in row: {row:?}"
        );
    }

    // 4. Per-side fixed-column text.
    let sep_fixed = run_pos(
        board,
        "pic",
        &[
            ("format", toml::Value::String("fixed".into())),
            ("side", toml::Value::String("separate".into())),
        ],
    );
    assert_eq!(sep_fixed.len(), 2);
    assert_eq!(sep_fixed[0].0, "pic-top-pos.txt");
    assert_eq!(sep_fixed[1].0, "pic-bottom-pos.txt");
    assert!(sep_fixed[0].1.contains("## Side : Top"));
    assert!(sep_fixed[1].1.contains("## Side : Bottom"));
    assert!(!sep_fixed[0].1.contains("bottom"));
    assert!(!sep_fixed[1].1.contains("top"));
}

// req: REQ_OUT_067
#[test]
fn req_out_067_columns_selected_and_ordered_by_user() {
    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let cols = toml::Value::Array(vec![
        toml::Value::String("side".into()),
        toml::Value::String("y".into()),
        toml::Value::String("x".into()),
        toml::Value::String("ref".into()),
    ]);
    let files = run_pos(board.clone(), "pic", &[("columns", cols.clone())]);
    assert_eq!(files.len(), 1);
    let mut lines = files[0].1.lines();
    assert_eq!(lines.next().unwrap(), "Side,PosY,PosX,Ref");
    let first_row: Vec<&str> = lines.next().unwrap().split(',').collect();
    assert_eq!(first_row.len(), 4);
    assert!(first_row[0] == "top" || first_row[0] == "bottom");
    assert!(first_row[3].starts_with('"'));

    // Also works in fixed-column format with the same column selection & order.
    let fixed = run_pos(
        board,
        "pic",
        &[
            ("format", toml::Value::String("fixed".into())),
            ("columns", cols),
        ],
    );
    let header = fixed[0]
        .1
        .lines()
        .find(|l| !l.starts_with('#'))
        .unwrap();
    let s_i = header.find("Side").unwrap();
    let y_i = header.find("PosY").unwrap();
    let x_i = header.find("PosX").unwrap();
    let r_i = header.find("Ref").unwrap();
    assert!(s_i < y_i && y_i < x_i && x_i < r_i, "header: {header}");
    assert!(!header.contains("Val") && !header.contains("Package") && !header.contains("Rot"));
}

// req: REQ_OUT_068
#[test]
fn req_out_068_placement_in_millimetres_and_inches() {
    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let c1 = board.footprints.iter().find(|f| f.reference == "C1").unwrap();
    let expected_x_mm = format!("{:.6}", c1.pos.x as f64 / 1_000_000.0);
    let expected_y_mm = format!("{:.6}", -(c1.pos.y as f64) / 1_000_000.0);
    let expected_x_in = format!("{:.6}", c1.pos.x as f64 / 25_400_000.0);
    let expected_y_in = format!("{:.6}", -(c1.pos.y as f64) / 25_400_000.0);

    let mm_files = run_pos(board.clone(), "pic", &[("units", toml::Value::String("mm".into()))]);
    let mm_row = mm_files[0]
        .1
        .lines()
        .find(|l| l.starts_with("\"C1\","))
        .unwrap();
    assert!(
        mm_row.contains(&format!(",{expected_x_mm},{expected_y_mm},")),
        "mm row: {mm_row}"
    );

    let in_files = run_pos(board.clone(), "pic", &[("units", toml::Value::String("in".into()))]);
    let in_row = in_files[0]
        .1
        .lines()
        .find(|l| l.starts_with("\"C1\","))
        .unwrap();
    assert!(
        in_row.contains(&format!(",{expected_x_in},{expected_y_in},")),
        "inch row: {in_row}"
    );

    // Fixed-column inch output also reports Unit = inches.
    let in_fixed = run_pos(
        board,
        "pic",
        &[
            ("format", toml::Value::String("fixed".into())),
            ("units", toml::Value::String("inch".into())),
        ],
    );
    assert!(in_fixed[0].1.contains("## Unit = inches"));
    let fixed_row = in_fixed[0]
        .1
        .lines()
        .find(|l| l.starts_with("C1 "))
        .unwrap();
    assert!(fixed_row.contains(&expected_x_in) && fixed_row.contains(&expected_y_in));
}

#[test]
fn registry_has_position_and_placement_and_ticad_toml_outputs_match() {
    let reg = Registry::with_defaults();
    assert!(reg.get("position").is_some());
    assert!(reg.get("placement").is_some());

    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/outputs");
    for f in ["bom-basic.toml", "assembly-bom-cpl.toml"] {
        let cfg = load(&root.join(f)).unwrap();
        let defs = ticad_fab::framework::load_outputs(&root.join(f), &reg).unwrap();
        let snap = Snapshot::new(Arc::new(board.clone()), "pic".to_string());
        let fw_files = ticad_fab::framework::run_outputs(&snap, &reg, &defs, None).unwrap();
        assert_eq!(fw_files.len(), cfg.outputs.len());
        for (spec, fw) in cfg.outputs.iter().zip(fw_files.iter()) {
            let (name, text) = render_output(&board, "pic", spec).unwrap();
            assert_eq!(fw.name, name);
            assert_eq!(String::from_utf8_lossy(&fw.bytes), text);
        }
    }
}
