//! T1.094: a board's tables load from KiCad's `table` node, reach the scene as their rules and
//! cell text, and survive a save. A 3 by 4 table with a merged cell goes through all three.
use ticad_core::save::update_tree;
use ticad_model::annot::{Cell, Table};
use ticad_model::board::Board;
use ticad_model::layer::LayerId;
use ticad_model::read::board_from_tree;
use ticad_model::units::{mm_f64, Point};
use ticad_render::{Scene, SceneLayer};
use ticad_sexpr::{parse, to_compact};

/// A 3 column by 4 row table with its first two cells of row 0 merged. The first cell holds the
/// board variable `${TITLE}`.
fn table(text: &str) -> Table {
    let mut t = Table {
        uuid: "tb1".into(),
        at: Point::mm(10.0, 20.0),
        layer: LayerId::CMTS_USER,
        column_widths: vec![mm_f64(20.0), mm_f64(30.0), mm_f64(25.0)],
        row_heights: vec![mm_f64(8.0), mm_f64(6.0), mm_f64(6.0), mm_f64(6.0)],
        cells: vec![Cell::new(""); 12],
        header_line: true,
        ..Default::default()
    };
    t.cells[0] = Cell::new(text);
    for (i, s) in ["A", "B", "C", "D", "E", "F", "G", "H", "I"].iter().enumerate() {
        t.cells[3 + i] = Cell::new(*s);
    }
    t.merge(0, 0, 1, 2).unwrap();
    t
}

fn board_text(cell: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (title_block (title "Rev A"))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (19 "Cmts.User" user))
  {}
)
"#,
        to_compact(&table(cell).to_node())
    )
}

fn load(text: &str) -> (ticad_sexpr::Sexpr, Board) {
    let tree = parse(text).unwrap();
    let b = board_from_tree(&tree, None).unwrap();
    (tree, b)
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_table_layout_render_and_round_trip() {
    // Load: the node reaches the board as a 3 by 4 table with the merge.
    let (tree, b) = load(&board_text("${TITLE}"));
    assert_eq!(b.tables.len(), 1);
    let t = b.tables.iter().next().unwrap();
    assert_eq!((t.columns(), t.rows()), (3, 4));
    assert_eq!(t.cell(0, 0).unwrap().span, (2, 1));

    // Render: the rules and the cell text are on the table's layer, and the cell's variable is
    // substituted, so the scene matches a table written with the substituted title.
    let scene = Scene::build(&b, &ticad_model::font::FontDb::none());
    let layer = &scene.layers[&SceneLayer::Board(LayerId::CMTS_USER)];
    assert!(!layer.caps.is_empty());
    let (_, literal) = load(&board_text("Rev A"));
    let literal_scene = Scene::build(&literal, &ticad_model::font::FontDb::none());
    let literal_layer = &literal_scene.layers[&SceneLayer::Board(LayerId::CMTS_USER)];
    assert_eq!(format!("{:?}", layer.caps), format!("{:?}", literal_layer.caps));

    // Save: unchanged, the table node is written back as loaded.
    let saved = update_tree(&tree, &b, &b);
    assert_eq!(to_compact(&saved.children("table").next().unwrap().clone()), to_compact(&tree.children("table").next().unwrap().clone()));

    // Save after an edit: the new cell text is written, the variable stays as written.
    let mut edited = b.clone();
    let id = edited.tables.by_uuid("tb1").unwrap();
    edited.tables.get_mut(id).unwrap().cells[0].text = "${TITLE} v2".into();
    let out = update_tree(&tree, &b, &edited);
    let text = to_compact(&out);
    assert!(text.contains("\"${TITLE} v2\""), "{text}");
    let (_, back) = load(&text);
    assert_eq!(back.tables.iter().next().unwrap().cell(0, 0).unwrap().text, "${TITLE} v2");
}
