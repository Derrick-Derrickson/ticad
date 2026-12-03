//! Acceptance tests for T2.530 Per-file layer composition (REQ_OUT_010).

use std::sync::Arc;
use ticad_fab::compose::{FileLayers, LayerComposition};
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::{fab_files, gerber_layer, gerber_layers};
use ticad_model::{Board, LayerId};

fn sample_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 5 5) (end 15 5) (stroke (width 0.2) (type solid)) (layer "F.SilkS"))
  (segment (start 10 10) (end 30 10) (width 0.25) (layer "F.Cu") (net 1))
  (segment (start 10 20) (end 30 20) (width 0.25) (layer "B.Cu") (net 1))
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

fn run_gerber(board: &Board, settings: Settings) -> Result<Vec<(String, String)>, String> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
    let defs = vec![OutputDef {
        generator: "gerber".to_string(),
        settings,
        name: None,
    }];
    let files = run_outputs(&snap, &reg, &defs, None)?;
    Ok(files
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 gerber")))
        .collect())
}

// req: REQ_OUT_010
#[test]
fn req_out_010_any_set_of_layers_combined_in_one_file() {
    let board = sample_board();

    // Combine F.Cu, F.SilkS, and Edge.Cuts into a single file via `files` setting (array of tables).
    let mut settings = Settings::new();
    let mut entry = toml::map::Map::new();
    entry.insert("name".into(), toml::Value::String("top_assy".into()));
    entry.insert(
        "layers".into(),
        toml::Value::Array(vec![
            toml::Value::String("F.Cu".into()),
            toml::Value::String("F.SilkS".into()),
            toml::Value::String("Edge.Cuts".into()),
        ]),
    );
    settings.set("files", toml::Value::Array(vec![toml::Value::Table(entry)]));

    let out = run_gerber(&board, settings).expect("run combined gerber");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, "board-top_assy.gbr");

    let combined = &out[0].1;
    // Matches direct gerber_layers call with the same layer order.
    let direct = gerber_layers(
        &board,
        &[LayerId::F_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS],
        "board",
    );
    assert_eq!(combined, &direct);

    // Features from all three layers are present in the single file in fixed draw order:
    // F.Cu segment (10,10)-(30,10) -> F.SilkS line (5,5)-(15,5) -> Edge.Cuts rect (0,0)-(40,30).
    let pos_fcu = combined
        .find("X10000000Y-10000000D02*")
        .expect("F.Cu segment missing");
    let pos_silks = combined
        .find("X5000000Y-5000000D02*")
        .expect("F.SilkS line missing");
    let pos_edge = combined
        .find("X0Y0D02*")
        .expect("Edge.Cuts rect missing");
    assert!(pos_fcu < pos_silks && pos_silks < pos_edge);

    // B.Cu segment (10,20)-(30,20) is NOT in this file.
    assert!(!combined.contains("X10000000Y-20000000D02*"));
}

// req: REQ_OUT_010
#[test]
fn req_out_010_layer_added_to_every_output_file() {
    let board = sample_board();

    let mut settings = Settings::new();
    settings.set(
        "layers",
        toml::Value::Array(vec![
            toml::Value::String("F_Cu".into()),
            toml::Value::String("B_Cu".into()),
            toml::Value::String("Edge_Cuts".into()),
        ]),
    );
    settings.set(
        "add_to_all",
        toml::Value::Array(vec![toml::Value::String("Edge.Cuts".into())]),
    );

    let out = run_gerber(&board, settings).expect("run gerber with add_to_all");
    assert_eq!(out.len(), 3);

    // F_Cu file now includes Edge.Cuts outline geometry after F.Cu.
    let f_cu = &out.iter().find(|(n, _)| n == "board-F_Cu.gbr").unwrap().1;
    assert!(f_cu.contains("X10000000Y-10000000D02*"));
    assert!(f_cu.contains("X0Y0D02*"));

    // B_Cu file also includes Edge.Cuts outline geometry after B.Cu.
    let b_cu = &out.iter().find(|(n, _)| n == "board-B_Cu.gbr").unwrap().1;
    assert!(b_cu.contains("X10000000Y-20000000D02*"));
    assert!(b_cu.contains("X0Y0D02*"));

    // Edge_Cuts file is not duplicated: Edge.Cuts appears only once.
    let edge = &out
        .iter()
        .find(|(n, _)| n == "board-Edge_Cuts.gbr")
        .unwrap()
        .1;
    assert_eq!(edge, &gerber_layer(&board, LayerId::EDGE_CUTS, "board"));
}

#[test]
fn default_composition_reproduces_current_files() {
    let board = sample_board();

    let comp = LayerComposition::default_for_board(&board);
    let composed = comp.compose();
    assert_eq!(
        composed,
        vec![
            FileLayers {
                stem: "F_Cu".into(),
                layers: vec![LayerId::F_CU],
            },
            FileLayers {
                stem: "B_Cu".into(),
                layers: vec![LayerId::B_CU],
            },
            FileLayers {
                stem: "F_Mask".into(),
                layers: vec![LayerId::F_MASK],
            },
            FileLayers {
                stem: "B_Mask".into(),
                layers: vec![LayerId::B_MASK],
            },
            FileLayers {
                stem: "F_Silkscreen".into(),
                layers: vec![LayerId::F_SILKS],
            },
            FileLayers {
                stem: "B_Silkscreen".into(),
                layers: vec![LayerId::B_SILKS],
            },
            FileLayers {
                stem: "F_Paste".into(),
                layers: vec![LayerId::F_PASTE],
            },
            FileLayers {
                stem: "B_Paste".into(),
                layers: vec![LayerId::B_PASTE],
            },
            FileLayers {
                stem: "Edge_Cuts".into(),
                layers: vec![LayerId::EDGE_CUTS],
            },
        ]
    );

    // Default GerberGenerator output matches fab_files Gerber outputs byte-for-byte.
    let out = run_gerber(&board, Settings::new()).expect("default gerber");
    let expected: Vec<(String, String)> = fab_files(&board, "board")
        .into_iter()
        .filter(|f| f.name.ends_with(".gbr"))
        .map(|f| (f.name, f.text))
        .collect();
    assert_eq!(out, expected);
}
