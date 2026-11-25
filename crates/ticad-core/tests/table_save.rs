//! T1.094: a KiCad `table` node is read into the board, kept by a save when unchanged, rewritten
//! when edited, dropped when removed, and appended when added. Its generated-table source comes
//! back after a save and reload. Everything runs in memory: no file is written.
use ticad_core::save::update_tree;
use ticad_model::annot::{Cell, Table, TableSource};
use ticad_model::board::Board;
use ticad_model::layer::LayerId;
use ticad_model::read::board_from_tree;
use ticad_model::units::{mm_f64, Point};
use ticad_sexpr::{parse, to_compact, Sexpr};

/// A 3 column by 4 row table whose first two cells of row 0 are merged, written as KiCad writes it.
fn table(uuid: &str) -> Table {
    let mut t = Table {
        uuid: uuid.into(),
        at: Point::mm(10.0, 20.0),
        layer: LayerId::CMTS_USER,
        column_widths: vec![mm_f64(20.0), mm_f64(30.0), mm_f64(25.0)],
        row_heights: vec![mm_f64(8.0), mm_f64(6.0), mm_f64(6.0), mm_f64(6.0)],
        cells: vec![Cell::new(""); 12],
        header_line: true,
        ..Default::default()
    };
    t.cells[0] = Cell::new("${TITLE}");
    for (i, s) in ["A", "B", "C", "D", "E", "F", "G", "H", "I"].iter().enumerate() {
        t.cells[3 + i] = Cell::new(*s);
    }
    t.merge(0, 0, 1, 2).unwrap();
    t
}

fn board_text() -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (title_block (title "Rev A"))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (19 "Cmts.User" user))
  {}
)
"#,
        to_compact(&table("tb1").to_node())
    )
}

fn load(text: &str) -> (Sexpr, Board) {
    let tree = parse(text).unwrap();
    let b = board_from_tree(&tree, None).unwrap();
    (tree, b)
}

fn tables_of(tree: &Sexpr) -> Vec<String> {
    tree.children("table").map(to_compact).collect()
}

#[test]
fn req_brd_230_table_node_is_read_into_the_board() {
    let (_, b) = load(&board_text());
    assert_eq!(b.tables.len(), 1);
    let t = b.tables.iter().next().unwrap();
    assert_eq!((t.columns(), t.rows()), (3, 4));
    assert_eq!(t.cell(0, 0).unwrap().span, (2, 1));
    assert_eq!(t.cell(0, 0).unwrap().text, "${TITLE}");
    assert_eq!(t.layer, LayerId::CMTS_USER);
}

#[test]
fn req_brd_230_table_unchanged_save_keeps_the_node() {
    let (tree, b) = load(&board_text());
    let out = update_tree(&tree, &b, &b);
    assert_eq!(tables_of(&out), tables_of(&tree));
}

#[test]
fn req_brd_230_table_edit_rewrites_only_that_node() {
    let (tree, b0) = load(&board_text());
    let mut b = b0.clone();
    let id = b.tables.by_uuid("tb1").unwrap();
    b.tables.get_mut(id).unwrap().cells[0].text = "Changed".into();
    let out = update_tree(&tree, &b0, &b);
    let nodes = tables_of(&out);
    assert_eq!(nodes.len(), 1);
    assert!(nodes[0].contains("\"Changed\""), "{}", nodes[0]);
    let (_, back) = load(&to_compact(&out));
    assert_eq!(back.tables.iter().next().unwrap().cell(0, 0).unwrap().text, "Changed");
}

#[test]
fn req_brd_230_table_removed_is_dropped_and_added_is_appended() {
    let (tree, b0) = load(&board_text());
    let mut removed = b0.clone();
    removed.tables.retain(|t| t.uuid != "tb1");
    assert!(tables_of(&update_tree(&tree, &b0, &removed)).is_empty());

    let mut added = b0.clone();
    added.tables.push(table("tb2"));
    let out = update_tree(&tree, &b0, &added);
    let (_, back) = load(&to_compact(&out));
    let uuids: Vec<&str> = back.tables.iter().map(|t| t.uuid.as_str()).collect();
    assert_eq!(uuids, ["tb1", "tb2"]);
}

#[test]
fn req_brd_230_table_source_survives_save_and_reload() {
    let (tree, b0) = load(&board_text());
    let mut b = b0.clone();
    let id = b.tables.by_uuid("tb1").unwrap();
    b.tables.get_mut(id).unwrap().source = TableSource::LayerStack;
    let out = update_tree(&tree, &b0, &b);
    let (tree2, back) = load(&to_compact(&out));
    assert_eq!(back.tables.iter().next().unwrap().source, TableSource::LayerStack);
    // A further save with nothing changed keeps the source too.
    let again = update_tree(&tree2, &back, &back);
    let (_, back2) = load(&to_compact(&again));
    assert_eq!(back2.tables.iter().next().unwrap().source, TableSource::LayerStack);
}
