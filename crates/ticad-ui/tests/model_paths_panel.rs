//! The Model Paths table (T4.034): missing models are listed first with their status.

use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_ui::panels::model_paths::build_model_paths_model;
use ticad_ui::widgets::CellValue;

// req: REQ_LIB_119
#[test]
fn model_paths_table_lists_missing_models_first() {
    let text = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal))
        (footprint \"L:F\" (layer \"F.Cu\") (uuid \"a\") (at 1 1) (property \"Reference\" \"R1\" (at 0 0) (layer \"F.SilkS\"))
            (model \"kicad-embed://e.step\"))
        (footprint \"L:F\" (layer \"F.Cu\") (uuid \"b\") (at 2 2) (property \"Reference\" \"R2\" (at 0 0) (layer \"F.SilkS\"))
            (model \"/no/such/model.step\")))";
    let tree = ticad_model::read::parse_parallel(text).unwrap();
    let board = ticad_model::read::board_from_tree(&tree, None).unwrap();
    let (model, uuids) = build_model_paths_model(&Snapshot::new(1, Arc::new(board)), None, 1);
    assert_eq!(uuids, ["b", "a"]);
    let cells: Vec<Vec<&str>> = model
        .rows
        .iter()
        .map(|r| r.cells.iter().map(|c| match c { CellValue::Text(t) => t.as_str(), _ => "" }).collect())
        .collect();
    assert_eq!(cells, [["R2", "Missing", "/no/such/model.step"], ["R1", "Embedded", "kicad-embed://e.step"]]);
}
