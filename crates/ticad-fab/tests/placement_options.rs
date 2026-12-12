//! Placement rotation convention, bottom-side X handling, and component filter tests
//! (REQ_OUT_069, REQ_OUT_070, REQ_OUT_071, REQ_OUT_072, ARCH_OUT_006).

use std::path::Path;
use std::sync::Arc;
use ticad_fab::framework::{Generator, OutputSink, Settings, Snapshot};
use ticad_fab::placement::PositionGenerator;
use ticad_fab::placement_options::PlacementOptions;
use ticad_fab::position_csv;
use ticad_model::Board;

const BOARD_ROT_X: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(footprint "Lib:R_0603" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20 45)
		(property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
		(property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	)
	(footprint "Lib:C_0603" (layer "B.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 30 25 30)
		(property "Reference" "C1" (at 0 -1.5) (layer "B.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
		(property "Value" "100n" (at 0 1.5) (layer "B.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "B.Cu" "B.Paste" "B.Mask"))
	)
	(footprint "Lib:C_0603" (layer "B.Cu") (uuid "33333333-3333-3333-3333-333333333331") (at 0 15 0)
		(property "Reference" "C2" (at 0 -1.5) (layer "B.SilkS") (uuid "33333333-3333-3333-3333-333333333332"))
		(property "Value" "1u" (at 0 1.5) (layer "B.Fab") (uuid "33333333-3333-3333-3333-333333333333"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "B.Cu" "B.Paste" "B.Mask"))
	)
	(footprint "Lib:SOIC-8" (layer "F.Cu") (uuid "44444444-4444-4444-4444-444444444441") (at 50 10 90)
		(property "Reference" "U1" (at 0 -2.5) (layer "F.SilkS") (uuid "44444444-4444-4444-4444-444444444442"))
		(property "Value" "OPAMP" (at 0 2.5) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444443"))
		(attr smd)
		(pad "1" smd rect (at -2 0) (size 0.6 1.5) (layers "F.Cu" "F.Paste" "F.Mask"))
	)
)
"#;

const BOARD_FILTERS: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(footprint "Lib:R_0603" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
		(property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
		(property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	)
	(footprint "Lib:Conn_1x02" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 20 10)
		(property "Reference" "J1" (at 0 -2) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
		(property "Value" "HDR" (at 0 2) (layer "F.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
		(attr through_hole)
		(pad "1" thru_hole circle (at 0 0) (size 1.7 1.7) (drill 1.0) (layers "*.Cu" "*.Mask"))
	)
	(footprint "Lib:Conn_Unspecified" (layer "F.Cu") (uuid "33333333-3333-3333-3333-333333333331") (at 30 10)
		(property "Reference" "J2" (at 0 -2) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333332"))
		(property "Value" "HDR2" (at 0 2) (layer "F.Fab") (uuid "33333333-3333-3333-3333-333333333333"))
		(pad "1" thru_hole circle (at 0 0) (size 1.7 1.7) (drill 1.0) (layers "*.Cu" "*.Mask"))
	)
	(footprint "Lib:Fiducial_Logo" (layer "F.Cu") (uuid "44444444-4444-4444-4444-444444444441") (at 40 10)
		(property "Reference" "FID1" (at 0 -1) (layer "F.SilkS") (uuid "44444444-4444-4444-4444-444444444442"))
		(property "Value" "LOGO" (at 0 1) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444443"))
	)
	(footprint "Lib:MountingHole" (layer "F.Cu") (uuid "55555555-5555-5555-5555-555555555551") (at 50 10)
		(property "Reference" "MH1" (at 0 -2) (layer "F.SilkS") (uuid "55555555-5555-5555-5555-555555555552"))
		(property "Value" "M3" (at 0 2) (layer "F.Fab") (uuid "55555555-5555-5555-5555-555555555553"))
		(pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask"))
	)
	(footprint "Lib:ExcludedPart" (layer "F.Cu") (uuid "66666666-6666-6666-6666-666666666661") (at 60 10)
		(property "Reference" "TP1" (at 0 -1) (layer "F.SilkS") (uuid "66666666-6666-6666-6666-666666666662"))
		(property "Value" "TP" (at 0 1) (layer "F.Fab") (uuid "66666666-6666-6666-6666-666666666663"))
		(attr smd exclude_from_pos_files)
		(pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask"))
	)
)
"#;

fn parse_board(src: &str) -> Board {
    let tree = ticad_model::read::parse_parallel(src).unwrap();
    ticad_model::read::from_sexpr(&tree).unwrap()
}

fn run_pos(board: &Board, pairs: &[(&str, toml::Value)]) -> String {
    let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
    let mut settings = Settings::new();
    for (k, v) in pairs {
        settings.set(*k, v.clone());
    }
    let generator = PositionGenerator;
    generator.settings().validate(&settings).unwrap();
    let mut sink = OutputSink::new();
    generator.generate(&snap, &settings, &mut sink).unwrap();
    let files = sink.into_files();
    assert_eq!(files.len(), 1);
    String::from_utf8(files[0].bytes.clone()).unwrap()
}

fn row_for<'a>(csv: &'a str, reference: &str) -> Vec<&'a str> {
    let prefix = format!("\"{reference}\",");
    csv.lines()
        .find(|l| l.starts_with(&prefix))
        .unwrap_or_else(|| panic!("missing row for {reference} in:\n{csv}"))
        .split(',')
        .collect()
}

fn refs_in(csv: &str) -> Vec<String> {
    csv.lines()
        .skip(1)
        .filter_map(|l| l.split(',').next())
        .map(|s| s.trim_matches('"').to_string())
        .collect()
}

// req: REQ_OUT_069
#[test]
fn req_out_069_rotation_written_in_each_selectable_convention() {
    let board = parse_board(BOARD_ROT_X);

    // No built-in rotation offsets are shipped.
    assert!(PlacementOptions::default().rotation_offsets.is_empty());

    // 1. Default: counter-clockwise positive, bottom-side rotation as seen from top.
    let ccw_top = run_pos(&board, &[]);
    assert_eq!(row_for(&ccw_top, "R1")[5], "45.000000");
    assert_eq!(row_for(&ccw_top, "C1")[5], "30.000000");
    assert_eq!(row_for(&ccw_top, "U1")[5], "90.000000");

    // 2. Clockwise positive, bottom-side rotation as seen from top.
    let cw_top = run_pos(
        &board,
        &[
            ("rotation_direction", toml::Value::String("cw".into())),
            ("bottom_rotation", toml::Value::String("from_top".into())),
        ],
    );
    assert_eq!(row_for(&cw_top, "R1")[5], "-45.000000");
    assert_eq!(row_for(&cw_top, "C1")[5], "-30.000000");
    assert_eq!(row_for(&cw_top, "U1")[5], "-90.000000");

    // 3. Counter-clockwise positive, bottom-side rotation as seen from bottom.
    let ccw_bottom = run_pos(
        &board,
        &[
            ("rotation_direction", toml::Value::String("ccw".into())),
            ("bottom_rotation", toml::Value::String("from_bottom".into())),
        ],
    );
    assert_eq!(row_for(&ccw_bottom, "R1")[5], "45.000000");
    assert_eq!(row_for(&ccw_bottom, "C1")[5], "-30.000000");
    assert_eq!(row_for(&ccw_bottom, "C2")[5], "0.000000");
    assert_eq!(row_for(&ccw_bottom, "U1")[5], "90.000000");

    // 4. Clockwise positive, bottom-side rotation as seen from bottom.
    let cw_bottom = run_pos(
        &board,
        &[
            ("rotation_direction", toml::Value::String("cw".into())),
            ("bottom_rotation", toml::Value::String("from_bottom".into())),
        ],
    );
    assert_eq!(row_for(&cw_bottom, "R1")[5], "-45.000000");
    assert_eq!(row_for(&cw_bottom, "C1")[5], "30.000000");
    assert_eq!(row_for(&cw_bottom, "U1")[5], "-90.000000");

    // 5. User-supplied per-footprint rotation offset table (keyed by lib_id or package name).
    let mut offsets = toml::map::Map::new();
    offsets.insert("Lib:R_0603".into(), toml::Value::Float(90.0));
    offsets.insert("C_0603".into(), toml::Value::Integer(-30));
    let with_offsets = run_pos(
        &board,
        &[("rotation_offsets", toml::Value::Table(offsets))],
    );
    assert_eq!(row_for(&with_offsets, "R1")[5], "135.000000");
    assert_eq!(row_for(&with_offsets, "C1")[5], "0.000000");
    assert_eq!(row_for(&with_offsets, "C2")[5], "-30.000000");
    assert_eq!(row_for(&with_offsets, "U1")[5], "90.000000");
}

// req: REQ_OUT_070
#[test]
fn req_out_070_bottom_side_x_negated_or_unchanged() {
    let board = parse_board(BOARD_ROT_X);

    // 1. Default / false: bottom-side X unchanged.
    let unchanged = run_pos(&board, &[("negate_bottom_x", toml::Value::Boolean(false))]);
    assert_eq!(row_for(&unchanged, "R1")[3], "10.000000");
    assert_eq!(row_for(&unchanged, "C1")[3], "30.000000");
    assert_eq!(row_for(&unchanged, "C2")[3], "0.000000");

    // 2. negate_bottom_x = true: bottom-side X negated, top-side X unchanged, 0 stays 0.000000.
    let negated = run_pos(&board, &[("negate_bottom_x", toml::Value::Boolean(true))]);
    assert_eq!(row_for(&negated, "R1")[3], "10.000000");
    assert_eq!(row_for(&negated, "C1")[3], "-30.000000");
    assert_eq!(row_for(&negated, "C2")[3], "0.000000");
    assert_eq!(row_for(&negated, "U1")[3], "50.000000");
}

// req: REQ_OUT_071
#[test]
fn req_out_071_through_hole_and_padless_components_filtered_or_smd_only() {
    let board = parse_board(BOARD_FILTERS);

    // 1. Default: all non-excluded components included (TP1 excluded by exclude_from_pos_files).
    let all = run_pos(&board, &[]);
    assert_eq!(refs_in(&all), vec!["FID1", "J1", "J2", "MH1", "R1"]);

    // 2. Exclude through-hole components (by attribute or through-hole pads).
    let no_th = run_pos(&board, &[("exclude_through_hole", toml::Value::Boolean(true))]);
    assert_eq!(refs_in(&no_th), vec!["FID1", "MH1", "R1"]);

    // 3. Exclude components with no pad.
    let no_padless = run_pos(&board, &[("exclude_padless", toml::Value::Boolean(true))]);
    assert_eq!(refs_in(&no_padless), vec!["J1", "J2", "MH1", "R1"]);

    // 4. Exclude both through-hole and padless components.
    let no_th_or_padless = run_pos(
        &board,
        &[
            ("exclude_through_hole", toml::Value::Boolean(true)),
            ("exclude_padless", toml::Value::Boolean(true)),
        ],
    );
    assert_eq!(refs_in(&no_th_or_padless), vec!["MH1", "R1"]);

    // 5. Limit to surface-mount components only.
    let smd_only = run_pos(&board, &[("smd_only", toml::Value::Boolean(true))]);
    assert_eq!(refs_in(&smd_only), vec!["R1"]);
}

// req: REQ_OUT_072
#[test]
fn req_out_072_component_excluded_from_placement_files_omitted() {
    let board = parse_board(BOARD_FILTERS);

    let csv = run_pos(&board, &[]);
    assert!(!refs_in(&csv).contains(&"TP1".to_string()));
    assert!(refs_in(&csv).contains(&"R1".to_string()));

    let fixed = run_pos(&board, &[("format", toml::Value::String("fixed".into()))]);
    assert!(!fixed.contains("TP1"));
    assert!(fixed.contains("R1"));
}

#[test]
fn default_settings_match_position_csv_on_corpus_board() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let board = ticad_model::load(p).unwrap().0;
    let generated = run_pos(&board, &[]);
    assert_eq!(generated, position_csv(&board));
}
