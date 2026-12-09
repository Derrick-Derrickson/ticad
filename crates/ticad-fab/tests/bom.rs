//! Bill of materials (BOM) generator tests (REQ_OUT_073, REQ_OUT_074, REQ_LIB_103, ARCH_OUT_006).

use std::path::Path;
use std::sync::Arc;
use ticad_fab::bom::{build_rows, write_csv, BomGenerator};
use ticad_fab::framework::{Generator, OutputSink, Registry, Settings, Snapshot};
use ticad_fab::outputs::{load, render_output, Kind, Quote};
use ticad_model::component::{define_param, set_param, ParamType, ParamValue};

fn corpus_board(rel: &str) -> ticad_model::Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(rel);
    ticad_model::load(p).unwrap().0
}

fn make_settings(pairs: &[(&str, toml::Value)]) -> Settings {
    let mut settings = Settings::new();
    for (k, v) in pairs {
        settings.set(*k, v.clone());
    }
    settings
}

fn run_bom(
    board: ticad_model::Board,
    name: &str,
    pairs: &[(&str, toml::Value)],
) -> (String, String) {
    let snap = Snapshot::new(Arc::new(board), name.to_string());
    let settings = make_settings(pairs);
    let generator = BomGenerator;
    generator.settings().validate(&settings).unwrap();
    let mut sink = OutputSink::new();
    generator.generate(&snap, &settings, &mut sink).unwrap();
    let mut files = sink.into_files();
    assert_eq!(files.len(), 1);
    let f = files.pop().unwrap();
    (f.name, String::from_utf8(f.bytes).unwrap())
}

// req: REQ_OUT_074
#[test]
fn req_out_074_bom_with_user_defined_columns_grouping_sorting_and_filtering() {
    let mut board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    // Ensure R2 and R10 exist or rename two resistors to test natural sorting (R2 before R10).
    let r_indices: Vec<usize> = board
        .footprints
        .iter()
        .enumerate()
        .filter(|(_, f)| f.reference.starts_with('R'))
        .map(|(i, _)| i)
        .take(3)
        .collect();
    assert!(r_indices.len() >= 3);
    board.footprints[r_indices[0]].reference = "R10".into();
    board.footprints[r_indices[0]].value = "10k".into();
    board.footprints[r_indices[0]].lib_id = "R_SMD:R_0603".into();
    board.footprints[r_indices[1]].reference = "R2".into();
    board.footprints[r_indices[1]].value = "10k".into();
    board.footprints[r_indices[1]].lib_id = "R_SMD:R_0603".into();
    // Mark a third resistor DNP so filtering can omit it.
    board.footprints[r_indices[2]].reference = "R99".into();
    board.footprints[r_indices[2]].value = "4k7".into();
    board.footprints[r_indices[2]].attrs.dnp = true;

    let columns = toml::Value::Array(vec![
        toml::Value::Array(vec!["Count".into(), "{qty}".into()]),
        toml::Value::Array(vec!["Designators".into(), "{refs}".into()]),
        toml::Value::Array(vec!["Val".into(), "{value}".into()]),
        toml::Value::Array(vec!["Pkg".into(), "{footprint_name}".into()]),
    ]);
    let settings_pairs = [
        ("file", toml::Value::String("{board}-custom-bom.csv".into())),
        ("columns", columns.clone()),
        (
            "group_by",
            toml::Value::Array(vec!["{value}".into(), "{footprint}".into()]),
        ),
        ("skip", toml::Value::Array(vec!["dnp".into()])),
        ("sort", toml::Value::String("{ref}".into())),
    ];

    // 1. Pure table rows match snapshot + settings.
    let snap = Snapshot::new(Arc::new(board.clone()), "pic".to_string());
    let settings = make_settings(&settings_pairs);
    let table = build_rows(&snap, &settings).unwrap();
    assert_eq!(table.file, "pic-custom-bom.csv");
    assert_eq!(table.headers, vec!["Count", "Designators", "Val", "Pkg"]);

    // R2 and R10 grouped together, with R2 before R10 in natural order.
    let r_row = table
        .rows
        .iter()
        .find(|r| r[2] == "10k" && r[3] == "R_0603")
        .expect("grouped 10k row");
    assert_eq!(r_row[0], "2");
    assert_eq!(r_row[1], "R2,R10");

    // R99 was filtered out by `skip = ["dnp"]`.
    assert!(
        !table.rows.iter().any(|r| r[1].contains("R99")),
        "DNP component R99 should be filtered out"
    );

    // 2. Generator CSV matches write_csv(table).
    let (file, csv) = run_bom(board.clone(), "pic", &settings_pairs);
    assert_eq!(file, "pic-custom-bom.csv");
    assert_eq!(csv, write_csv(&table, ",", Quote::Needed).unwrap());
    assert!(csv.starts_with("Count,Designators,Val,Pkg\n"));
    assert!(csv.contains("2,\"R2,R10\",10k,R_0603\n"));

    // 3. Quoting rules: always vs needed vs never.
    let always_csv = write_csv(&table, ",", Quote::Always).unwrap();
    assert!(always_csv.starts_with("\"Count\",\"Designators\",\"Val\",\"Pkg\"\n"));
    assert!(write_csv(&table, ",", Quote::Never).is_err());

    // 4. Custom sort by {value} orders rows by natural key of the Value column
    // (e.g. "0" first, "1N4004" before "2.2K", "10k" before "220uF").
    let mut sort_val_pairs = settings_pairs.to_vec();
    sort_val_pairs[4] = ("sort", toml::Value::String("{value}".into()));
    let val_settings = make_settings(&sort_val_pairs);
    let table_by_val = build_rows(&snap, &val_settings).unwrap();
    let vals: Vec<&str> = table_by_val.rows.iter().map(|r| r[2].as_str()).collect();
    assert_eq!(vals.first().copied(), Some("0"));
    let pos_1k = vals.iter().position(|&v| v == "1K").unwrap();
    let pos_10k = vals.iter().position(|&v| v == "10k").unwrap();
    let pos_220uf = vals.iter().position(|&v| v == "220uF").unwrap();
    assert!(pos_1k < pos_10k && pos_10k < pos_220uf, "vals={vals:?}");
    let (_, csv_by_val) = run_bom(board, "pic", &sort_val_pairs);
    assert_eq!(csv_by_val, write_csv(&table_by_val, ",", Quote::Needed).unwrap());
    assert_ne!(csv, csv_by_val);
}

// req: REQ_OUT_073
#[test]
fn req_out_073_component_with_exclude_from_bom_omitted() {
    let mut board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let c1_idx = board
        .footprints
        .iter()
        .position(|f| f.reference == "C1")
        .unwrap();
    let c2_idx = board
        .footprints
        .iter()
        .position(|f| f.reference == "C2")
        .unwrap();
    board.footprints[c1_idx].attrs.exclude_from_bom = true;
    board.footprints[c2_idx].attrs.exclude_from_bom = false;

    let columns = toml::Value::Array(vec![
        toml::Value::Array(vec!["Ref".into(), "{ref}".into()]),
        toml::Value::Array(vec!["Qty".into(), "{qty}".into()]),
    ]);

    // No `skip` setting at all: exclude_from_bom must still be omitted.
    let (file, csv) = run_bom(
        board.clone(),
        "pic",
        &[
            ("file", toml::Value::String("{board}-bom.csv".into())),
            ("columns", columns.clone()),
        ],
    );
    assert_eq!(file, "pic-bom.csv");
    assert!(!csv.lines().any(|l| l.starts_with("C1,")), "{csv}");
    assert!(csv.lines().any(|l| l.starts_with("C2,")), "{csv}");

    // Pure table builder also omits C1.
    let snap = Snapshot::new(Arc::new(board), "pic".to_string());
    let settings = make_settings(&[
        ("file", toml::Value::String("{board}-bom.csv".into())),
        ("columns", columns),
    ]);
    let table = build_rows(&snap, &settings).unwrap();
    assert!(!table.rows.iter().any(|r| r[0] == "C1"));
    assert!(table.rows.iter().any(|r| r[0] == "C2"));
}

// req: REQ_LIB_103
#[test]
fn req_lib_103_component_parameters_included_as_bom_columns() {
    let mut board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let r1_idx = board
        .footprints
        .iter()
        .position(|f| f.reference == "R1")
        .unwrap();

    // Set built-in and user-defined typed parameters on R1.
    set_param(
        &mut board.footprints[r1_idx],
        "Tolerance",
        ParamValue::Number(1.0),
    )
    .unwrap();
    set_param(
        &mut board.footprints[r1_idx],
        "Manufacturer",
        ParamValue::Text("Yageo".into()),
    )
    .unwrap();
    set_param(
        &mut board.footprints[r1_idx],
        "Manufacturer Part Number",
        ParamValue::Text("RC0603FR-0710KL".into()),
    )
    .unwrap();
    define_param(
        &mut board.footprints[r1_idx],
        "Voltage",
        ParamType::Number { unit: "V".into() },
    )
    .unwrap();
    set_param(
        &mut board.footprints[r1_idx],
        "Voltage",
        ParamValue::Number(50.0),
    )
    .unwrap();

    let columns = toml::Value::Array(vec![
        toml::Value::Array(vec!["Ref".into(), "{ref}".into()]),
        toml::Value::Array(vec!["Tolerance".into(), "{field:Tolerance|-}".into()]),
        toml::Value::Array(vec!["Mfr".into(), "{field:Manufacturer|-}".into()]),
        toml::Value::Array(vec![
            "MPN".into(),
            "{field:Manufacturer Part Number|-}".into(),
        ]),
        toml::Value::Array(vec!["Voltage".into(), "{field:Voltage|-}".into()]),
    ]);

    let (_, csv) = run_bom(
        board,
        "pic",
        &[
            ("file", toml::Value::String("params.csv".into())),
            ("columns", columns),
        ],
    );
    let r1_line = csv
        .lines()
        .find(|l| l.starts_with("R1,"))
        .expect("R1 row in BOM");
    assert_eq!(r1_line, "R1,1%,Yageo,RC0603FR-0710KL,50V");
    // Companion type record must never appear as a column or value.
    assert!(!csv.contains("Voltage:type"));
}

#[test]
fn existing_template_outputs_byte_identical() {
    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/outputs");
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), "pic".to_string());

    for file_name in ["bom-basic.toml", "assembly-bom-cpl.toml"] {
        let path = examples.join(file_name);
        let cfg = load(&path).unwrap();
        let defs = ticad_fab::framework::load_outputs(&path, &reg).unwrap();
        for (spec, def) in cfg.outputs.iter().zip(defs.iter()) {
            if spec.kind != Kind::Bom {
                continue;
            }
            let (expected_name, expected_text) = render_output(&board, "pic", spec).unwrap();
            let generator = reg.get(&def.generator).unwrap();
            let mut sink = OutputSink::new();
            generator.generate(&snap, &def.settings, &mut sink).unwrap();
            let files = sink.into_files();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].name, expected_name, "{file_name}");
            assert_eq!(
                String::from_utf8_lossy(&files[0].bytes),
                expected_text,
                "{file_name}: BomGenerator output must be byte-identical to render_output"
            );
        }
    }
}
