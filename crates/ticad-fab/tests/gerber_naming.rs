//! Acceptance tests for T2.563 Gerber file extension convention
//! (REQ_OUT_011, ARCH_OUT_002).

use std::collections::BTreeSet;
use std::sync::Arc;
use ticad_fab::framework::{run_outputs, write_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::Board;

fn four_layer_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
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
    (40 "Dwgs.User" user)
    (44 "Edge.Cuts" user)
    (46 "B.CrtYd" user)
    (47 "F.CrtYd" user)
    (48 "B.Fab" user)
    (49 "F.Fab" user)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 2 2) (end 12 2) (stroke (width 0.2) (type solid)) (layer "F.SilkS"))
  (gr_line (start 2 4) (end 12 4) (stroke (width 0.2) (type solid)) (layer "B.SilkS"))
  (gr_line (start 3 6) (end 15 6) (stroke (width 0.15) (type solid)) (layer "F.Fab"))
  (segment (start 10 10) (end 30 10) (width 0.25) (layer "F.Cu") (net 1))
  (segment (start 10 15) (end 30 15) (width 0.25) (layer "In1.Cu") (net 1))
  (segment (start 10 18) (end 30 18) (width 0.25) (layer "In2.Cu") (net 1))
  (segment (start 10 20) (end 30 20) (width 0.25) (layer "B.Cu") (net 1))
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

fn board_32_copper_layers() -> Board {
    let mut layer_defs = String::from("    (0 \"F.Cu\" signal)\n");
    for i in 1..=30 {
        layer_defs.push_str(&format!("    ({i} \"In{i}.Cu\" signal)\n"));
    }
    layer_defs.push_str(
        r#"    (31 "B.Cu" signal)
    (36 "B.SilkS" user)
    (37 "F.SilkS" user)
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (40 "Dwgs.User" user)
    (44 "Edge.Cuts" user)
    (46 "B.CrtYd" user)
    (47 "F.CrtYd" user)
    (48 "B.Fab" user)
    (49 "F.Fab" user)
"#,
    );
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
{layer_defs}  )
  (net 0 "")
  (gr_rect (start 0 0) (end 20 20) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
)"#
    );
    let sx = ticad_sexpr::parse(&src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

fn run_gerber_names(board: &Board, name: &str, settings: Settings) -> Result<Vec<String>, String> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), name.to_string());
    let defs = vec![OutputDef {
        generator: "gerber".to_string(),
        settings,
        name: None,
    }];
    run_outputs(&snap, &reg, &defs, None).map(|files| files.into_iter().map(|f| f.name).collect())
}

// req: REQ_OUT_011
#[test]
fn req_out_011_layer_files_named_with_protel_or_standard_extensions() {
    let board = four_layer_board();

    // Standard naming (explicit and default)
    let mut std_settings = Settings::new();
    std_settings.set("naming", toml::Value::String("standard".to_string()));
    let std_names = run_gerber_names(&board, "demo", std_settings).expect("standard naming");
    let std_set: BTreeSet<String> = std_names.iter().cloned().collect();
    for expected in [
        "demo-F_Cu.gbr",
        "demo-In1_Cu.gbr",
        "demo-In2_Cu.gbr",
        "demo-B_Cu.gbr",
        "demo-F_Mask.gbr",
        "demo-B_Mask.gbr",
        "demo-F_Silkscreen.gbr",
        "demo-B_Silkscreen.gbr",
        "demo-F_Paste.gbr",
        "demo-B_Paste.gbr",
        "demo-Edge_Cuts.gbr",
    ] {
        assert!(std_set.contains(expected), "missing standard file {expected}");
    }

    // Protel-style extensions
    let mut protel_settings = Settings::new();
    protel_settings.set("naming", toml::Value::String("protel".to_string()));
    protel_settings.set("documentation", toml::Value::Boolean(true));
    let protel_names = run_gerber_names(&board, "demo", protel_settings).expect("protel naming");
    let protel_set: BTreeSet<String> = protel_names.iter().cloned().collect();
    for expected in [
        "demo.GTL",
        "demo.G1",
        "demo.G2",
        "demo.GBL",
        "demo.GTS",
        "demo.GBS",
        "demo.GTO",
        "demo.GBO",
        "demo.GTP",
        "demo.GBP",
        "demo.GKO",
        "demo-F_Fab.gbr",
        "demo-B_Fab.gbr",
        "demo-F_CrtYd.gbr",
        "demo-B_CrtYd.gbr",
        "demo-Dwgs_User.gbr",
    ] {
        assert!(
            protel_set.contains(expected),
            "missing protel file {expected}; got {protel_set:?}"
        );
    }

    // User pattern with placeholders for board name and layer
    let mut pat_settings = Settings::new();
    pat_settings.set("naming", toml::Value::String("pattern".to_string()));
    pat_settings.set(
        "pattern",
        toml::Value::String("out/{board}_{layer}.gerber".to_string()),
    );
    let pat_names = run_gerber_names(&board, "demo", pat_settings).expect("pattern naming");
    let pat_set: BTreeSet<String> = pat_names.iter().cloned().collect();
    assert!(pat_set.contains("out/demo_F_Cu.gerber"));
    assert!(pat_set.contains("out/demo_B_Cu.gerber"));
    assert!(pat_set.contains("out/demo_Edge_Cuts.gerber"));
}

#[test]
fn names_unique_for_32_copper_layers() {
    let board = board_32_copper_layers();

    for (label, mut settings) in [
        ("standard", {
            let mut s = Settings::new();
            s.set("naming", toml::Value::String("standard".to_string()));
            s
        }),
        ("protel", {
            let mut s = Settings::new();
            s.set("naming", toml::Value::String("protel".to_string()));
            s
        }),
        ("pattern", {
            let mut s = Settings::new();
            s.set(
                "pattern",
                toml::Value::String("{board}/{layer}.gbr".to_string()),
            );
            s
        }),
    ] {
        settings.set("documentation", toml::Value::Boolean(true));
        let names = run_gerber_names(&board, "big32", settings)
            .unwrap_or_else(|e| panic!("{label} failed: {e}"));
        let unique: BTreeSet<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(
            unique.len(),
            names.len(),
            "{label} produced duplicate filenames: {names:?}"
        );
        // 32 copper + 2 mask + 2 silk + 2 paste + 1 edge + 5 doc = 44 files
        assert_eq!(names.len(), 44, "{label} expected 44 files");

        if label == "protel" {
            assert!(unique.contains("big32.GTL"));
            assert!(unique.contains("big32.GBL"));
            for i in 1..=30 {
                let expected = format!("big32.G{i}");
                assert!(unique.contains(expected.as_str()), "missing {expected}");
            }
        }
    }
}

#[test]
fn invalid_naming_or_duplicate_pattern_is_rejected() {
    let board = four_layer_board();

    let mut bad_naming = Settings::new();
    bad_naming.set("naming", toml::Value::String("unknown_mode".to_string()));
    assert!(run_gerber_names(&board, "demo", bad_naming).is_err());

    let mut dup_pat = Settings::new();
    dup_pat.set("naming", toml::Value::String("{board}.gbr".to_string()));
    assert!(run_gerber_names(&board, "demo", dup_pat).is_err());
}

#[test]
fn protel_naming_with_add_to_all_keeps_primary_extension() {
    let board = four_layer_board();
    let mut settings = Settings::new();
    settings.set("naming", toml::Value::String("protel".to_string()));
    settings.set(
        "add_to_all",
        toml::Value::Array(vec![toml::Value::String("Edge.Cuts".to_string())]),
    );
    let names = run_gerber_names(&board, "demo", settings).expect("protel with add_to_all");
    let set: BTreeSet<String> = names.into_iter().collect();
    assert!(set.contains("demo.GTL"));
    assert!(set.contains("demo.GBL"));
    assert!(set.contains("demo.GKO"));
}

#[test]
fn pattern_ext_placeholder_uses_protel_or_gbr() {
    let board = four_layer_board();
    let mut settings = Settings::new();
    settings.set("naming", toml::Value::String("pattern".to_string()));
    settings.set(
        "pattern",
        toml::Value::String("{board}-{layer}.{ext}".to_string()),
    );
    settings.set("documentation", toml::Value::Boolean(true));

    let names = run_gerber_names(&board, "demo", settings).expect("pattern with {ext}");
    let set: BTreeSet<String> = names.into_iter().collect();
    assert!(set.contains("demo-F_Cu.GTL"));
    assert!(set.contains("demo-B_Cu.GBL"));
    assert!(set.contains("demo-Edge_Cuts.GKO"));
    assert!(set.contains("demo-F_Fab.gbr"));
}

#[test]
fn unsafe_pattern_paths_are_rejected() {
    let board = four_layer_board();
    for bad_pat in [
        "/tmp/{layer}.gbr",
        "\\tmp\\{layer}.gbr",
        "C:\\tmp\\{layer}.gbr",
        "../{layer}.gbr",
        "out/../../{layer}.gbr",
        "out\\..\\{layer}.gbr",
        "out/{layer}/",
    ] {
        let mut settings = Settings::new();
        settings.set("naming", toml::Value::String("pattern".to_string()));
        settings.set("pattern", toml::Value::String(bad_pat.to_string()));
        assert!(
            run_gerber_names(&board, "demo", settings).is_err(),
            "expected pattern `{bad_pat}` to be rejected"
        );
    }
}

#[test]
fn write_outputs_creates_subdirectories_for_pattern_in_temp_dir() {
    let board = four_layer_board();
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board), "demo".to_string());

    let mut settings = Settings::new();
    settings.set("naming", toml::Value::String("pattern".to_string()));
    settings.set(
        "pattern",
        toml::Value::String("out/{board}_{layer}.{ext}".to_string()),
    );
    let defs = vec![OutputDef {
        generator: "gerber".to_string(),
        settings,
        name: None,
    }];

    let dir = std::env::temp_dir().join(format!(
        "ticad-gerber-naming-write-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);

    let written = write_outputs(&snap, &dir, &reg, &defs, None).expect("write_outputs");
    assert!(written.iter().any(|p| p == &dir.join("out/demo_F_Cu.GTL")));
    assert!(dir.join("out/demo_F_Cu.GTL").is_file());
    assert!(dir.join("out/demo_Edge_Cuts.GKO").is_file());

    let _ = std::fs::remove_dir_all(&dir);
}
