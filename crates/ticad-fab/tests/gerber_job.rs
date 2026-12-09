//! Acceptance tests for T2.561 Gerber job file (REQ_OUT_005, ARCH_OUT_002).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_fab::framework::{
    run_outputs, Generator, OutputDef, OutputSink, Registry, Settings, Snapshot,
};
use ticad_fab::gerber::{push_gerber_job, GerberGenerator};
use ticad_fab::drill::excellon::ExcellonGenerator;
use ticad_model::Board;

const BOARD_SRC: &str = r#"(kicad_pcb (version 20240108) (generator "ticad")
  (general (thickness 1.6))
  (title_block
    (title "TestJobBoard")
    (date "2025-02-14")
    (rev "B")
  )
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user)
    (37 "F.SilkS" user)
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (setup
    (stackup
      (layer "F.SilkS" (type "Top Silk Screen") (color "White"))
      (layer "F.Paste" (type "Top Solder Paste"))
      (layer "F.Mask" (type "Top Solder Mask") (thickness 0.01) (color "Green"))
      (layer "F.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 1" (type "core") (thickness 0.2) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02))
      (layer "In1.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 2" (type "prepreg") (thickness 1.0) (material "FR4") (epsilon_r 4.4))
      (layer "In2.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 3" (type "core") (thickness 0.2) (material "FR4") (epsilon_r 4.5))
      (layer "B.Cu" (type "copper") (thickness 0.035))
      (layer "B.Mask" (type "Bottom Solder Mask") (thickness 0.01) (color "Green"))
      (layer "B.Paste" (type "Bottom Solder Paste"))
      (layer "B.SilkS" (type "Bottom Silk Screen") (color "White"))
      (copper_finish "ENIG")
    )
    (pad_to_mask_clearance 0.05)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 50 30) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (footprint "R_0603" (layer "F.Cu") (at 20 15)
    (pad "1" smd rect (at -1 0) (size 1.2 1.0) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "SIG"))
    (pad "2" smd circle (at 1 0) (size 1.0 1.0) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "SIG"))
  )
  (segment (start 10 10) (end 30 10) (width 0.25) (layer "F.Cu") (net 1))
  (via (at 30 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
)"#;

fn parse_board_with_rules() -> Board {
    let sx = ticad_sexpr::parse(BOARD_SRC).expect("parse sexpr");
    let mut board = ticad_model::read::from_sexpr(&sx).expect("from_sexpr");
    let rules = Arc::make_mut(&mut board.rules);
    rules.min_track_width = 127_000;
    rules.min_clearance = 150_000;
    rules.min_annular_ring = 100_000;
    rules.min_through_hole = 300_000;
    board
}

fn approx_eq(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-4
}

// req: REQ_OUT_005
#[test]
fn req_out_005_job_file_lists_every_generated_file_with_function_and_polarity_and_board_data() {
    let board = parse_board_with_rules();
    let snap = Snapshot::new(Arc::new(board), "testboard".to_string());

    // 1. Direct OutputSink workflow: run gerber + excellon, then append job file.
    let mut sink = OutputSink::new();
    GerberGenerator
        .generate(&snap, &Settings::new(), &mut sink)
        .expect("gerber");
    ExcellonGenerator
        .generate(&snap, &Settings::new(), &mut sink)
        .expect("excellon");
    let expected_file_names: Vec<String> = sink.files().iter().map(|f| f.name.clone()).collect();
    push_gerber_job(&snap, &mut sink).expect("push_gerber_job");

    let job_file = sink
        .files()
        .iter()
        .find(|f| f.name == "testboard-job.gbrjob")
        .expect("gbrjob file emitted");
    let job: serde_json::Value =
        serde_json::from_slice(&job_file.bytes).expect("parse gbrjob JSON");

    // Header uses stored board date normalised to ISO 8601 date-time, not wall-clock.
    assert_eq!(
        job["Header"]["CreationDate"].as_str(),
        Some("2025-02-14T00:00:00+00:00")
    );

    // FilesAttributes lists every generated file with function and polarity.
    let files_attr = job["FilesAttributes"]
        .as_array()
        .expect("FilesAttributes array");
    let by_path: BTreeMap<&str, &serde_json::Value> = files_attr
        .iter()
        .map(|entry| {
            (
                entry["Path"].as_str().expect("Path string"),
                entry,
            )
        })
        .collect();
    assert_eq!(
        by_path.len(),
        expected_file_names.len(),
        "every generated file must appear in FilesAttributes"
    );
    for name in &expected_file_names {
        let entry = by_path
            .get(name.as_str())
            .unwrap_or_else(|| panic!("missing {name} in FilesAttributes"));
        assert!(
            !entry["FileFunction"]
                .as_str()
                .unwrap_or_default()
                .is_empty(),
            "{name} missing FileFunction"
        );
        let pol = entry["FilePolarity"].as_str().unwrap_or_default();
        assert!(
            pol == "Positive" || pol == "Negative",
            "{name} invalid FilePolarity: {pol}"
        );
    }
    assert_eq!(
        by_path["testboard-F_Cu.gbr"]["FileFunction"].as_str(),
        Some("Copper,L1,Top")
    );
    assert_eq!(
        by_path["testboard-F_Cu.gbr"]["FilePolarity"].as_str(),
        Some("Positive")
    );
    assert_eq!(
        by_path["testboard-F_Mask.gbr"]["FileFunction"].as_str(),
        Some("Soldermask,Top")
    );
    assert_eq!(
        by_path["testboard-F_Mask.gbr"]["FilePolarity"].as_str(),
        Some("Negative")
    );
    assert_eq!(
        by_path["testboard-Edge_Cuts.gbr"]["FileFunction"].as_str(),
        Some("Profile,NP")
    );
    assert_eq!(
        by_path["testboard-PTH.drl"]["FileFunction"].as_str(),
        Some("Plated,1,4,PTH")
    );

    // GeneralSpecs: size, layer count, finish, board thickness.
    let specs = &job["GeneralSpecs"];
    let size_x = specs["Size"]["X"].as_f64().unwrap();
    let size_y = specs["Size"]["Y"].as_f64().unwrap();
    assert!(approx_eq(size_x, 50.15), "unexpected Size.X: {size_x}");
    assert!(approx_eq(size_y, 30.15), "unexpected Size.Y: {size_y}");
    assert_eq!(specs["LayerNumber"].as_u64(), Some(4));
    assert_eq!(specs["Finish"].as_str(), Some("ENIG"));
    assert!(specs["BoardThickness"].as_f64().unwrap() > 1.0);

    // MaterialStackup: stack layers with type, name, thickness, material/color.
    let stackup = job["MaterialStackup"]
        .as_array()
        .expect("MaterialStackup array");
    assert!(stackup.len() >= 10, "expected full 4-layer stackup");
    assert!(stackup
        .iter()
        .any(|l| l["Type"] == "Copper" && l["Name"] == "F.Cu"));
    assert!(stackup
        .iter()
        .any(|l| l["Type"] == "Dielectric" && l["Material"] == "FR4"));
    assert!(stackup
        .iter()
        .any(|l| l["Type"] == "SolderMask" && l["Color"] == "Green"));

    // DesignRules: minimum track, clearance, annular ring, drill.
    let rules = job["DesignRules"].as_array().expect("DesignRules array");
    assert!(!rules.is_empty());
    let r0 = &rules[0];
    assert_eq!(r0["Layers"].as_str(), Some("All"));
    assert!(approx_eq(r0["MinLineWidth"].as_f64().unwrap(), 0.127));
    assert!(approx_eq(r0["TrackToTrack"].as_f64().unwrap(), 0.15));
    assert!(approx_eq(r0["PadToPad"].as_f64().unwrap(), 0.15));
    assert!(approx_eq(r0["PadToTrack"].as_f64().unwrap(), 0.15));
    assert!(approx_eq(r0["MinAnnularRing"].as_f64().unwrap(), 0.1));
    assert!(approx_eq(r0["MinHole"].as_f64().unwrap(), 0.3));

    // 2. Framework run_outputs workflow: gerber_job runs after other generators in the run.
    let reg = Registry::with_defaults();
    let defs = vec![
        OutputDef {
            generator: "gerber".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "excellon".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "gerber_job".to_string(),
            settings: Settings::new(),
            name: None,
        },
    ];
    let fw_files = run_outputs(&snap, &reg, &defs, None).expect("run_outputs");
    let fw_job = fw_files
        .iter()
        .find(|f| f.name == "testboard-job.gbrjob")
        .expect("framework gbrjob");
    assert_eq!(
        fw_job.bytes, job_file.bytes,
        "framework gerber_job output must match direct OutputSink output"
    );
}

#[test]
fn job_file_is_valid_json_and_deterministic() {
    let board = parse_board_with_rules();
    let snap = Snapshot::new(Arc::new(board), "detboard".to_string());
    let reg = Registry::with_defaults();
    let defs = vec![
        OutputDef {
            generator: "gerber".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "excellon".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "gerber_job".to_string(),
            settings: Settings::new(),
            name: None,
        },
    ];

    let first = run_outputs(&snap, &reg, &defs, None).expect("first run");
    let second = run_outputs(&snap, &reg, &defs, None).expect("second run");
    let j1 = first
        .iter()
        .find(|f| f.name == "detboard-job.gbrjob")
        .expect("first job");
    let j2 = second
        .iter()
        .find(|f| f.name == "detboard-job.gbrjob")
        .expect("second job");

    let parsed: serde_json::Value = serde_json::from_slice(&j1.bytes).expect("valid JSON");
    assert!(parsed.is_object());
    assert_eq!(j1.bytes, j2.bytes, "job file must be deterministic");
}

#[test]
fn job_file_excludes_non_gerber_and_non_drill_files() {
    let board = parse_board_with_rules();
    let snap = Snapshot::new(Arc::new(board), "mixedboard".to_string());
    let reg = Registry::with_defaults();
    let defs = vec![
        OutputDef {
            generator: "gerber".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "excellon".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "position".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "gerber_job".to_string(),
            settings: Settings::new(),
            name: None,
        },
    ];

    let files = run_outputs(&snap, &reg, &defs, None).expect("run_outputs");
    assert!(
        files.iter().any(|f| f.name.ends_with(".csv")),
        "bom/position should emit CSV files in the run"
    );

    let job_file = files
        .iter()
        .find(|f| f.name == "mixedboard-job.gbrjob")
        .expect("gbrjob file emitted");
    let job: serde_json::Value =
        serde_json::from_slice(&job_file.bytes).expect("parse gbrjob JSON");
    let attrs = job["FilesAttributes"]
        .as_array()
        .expect("FilesAttributes array");

    assert!(!attrs.is_empty());
    for entry in attrs {
        let path = entry["Path"].as_str().unwrap_or_default();
        assert!(
            !path.ends_with(".csv") && !path.ends_with(".gbrjob"),
            "non-image file {path} must not appear in FilesAttributes"
        );
    }
    assert!(attrs
        .iter()
        .any(|e| e["Path"] == "mixedboard-F_Cu.gbr"));
    assert!(attrs
        .iter()
        .any(|e| e["Path"] == "mixedboard-PTH.drl"));
}

#[test]
fn job_file_normalises_creation_date() {
    let reg = Registry::with_defaults();
    let defs = vec![
        OutputDef {
            generator: "gerber".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "gerber_job".to_string(),
            settings: Settings::new(),
            name: None,
        },
    ];

    for (input_date, expected) in [
        ("2025-02-14", "2025-02-14T00:00:00+00:00"),
        ("2025-02-14T12:30:00+02:00", "2025-02-14T12:30:00+02:00"),
        ("2025-02-14T12:30:0é+00:00", "1970-01-01T00:00:00+00:00"),
        ("14 Feb 2025", "1970-01-01T00:00:00+00:00"),
        ("", "1970-01-01T00:00:00+00:00"),
    ] {
        let mut board = parse_board_with_rules();
        board.vars.date = input_date.to_string();
        let snap = Snapshot::new(Arc::new(board), "dateboard".to_string());
        let files = run_outputs(&snap, &reg, &defs, None).expect("run_outputs");
        let job_file = files
            .iter()
            .find(|f| f.name == "dateboard-job.gbrjob")
            .expect("gbrjob file emitted");
        let job: serde_json::Value =
            serde_json::from_slice(&job_file.bytes).expect("parse gbrjob JSON");
        assert_eq!(
            job["Header"]["CreationDate"].as_str(),
            Some(expected),
            "unexpected CreationDate for input {input_date:?}"
        );
    }
}
