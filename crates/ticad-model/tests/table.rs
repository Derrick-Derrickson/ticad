//! T1.094: tables of text cells on mechanical and documentation layers.

use ticad_model::annot::{Cell, Table, TableSource};
use ticad_model::board::Board;
use ticad_model::layer::LayerId;
use ticad_model::reflect::{Reflect, Value, ValueError};
use ticad_model::units::{mm_f64, Point};
use ticad_sexpr::{parse, to_compact};

fn mm(x: f64) -> i64 {
    mm_f64(x)
}

/// A 3 column by 4 row table at (10, 20) mm. Row 0 is a header with its first two cells merged.
fn sample() -> Table {
    let mut t = Table {
        uuid: "tb1".into(),
        at: Point::mm(10.0, 20.0),
        layer: LayerId::CMTS_USER,
        column_widths: vec![mm(20.0), mm(30.0), mm(25.0)],
        row_heights: vec![mm(8.0), mm(6.0), mm(6.0), mm(6.0)],
        cells: vec![Cell::new(""); 12],
        header_line: true,
        ..Default::default()
    };
    t.cells[0] = Cell::new("Stack");
    for (i, s) in ["A", "B", "C", "D", "E", "F", "G", "H", "I"].iter().enumerate() {
        t.cells[3 + i] = Cell::new(*s);
    }
    t.merge(0, 0, 1, 2).unwrap();
    t
}

fn reparse(t: &Table) -> Table {
    let src = to_compact(&t.to_node());
    Table::from_node(&parse(&src).unwrap()).unwrap()
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_tables_on_documentation_layers() {
    let t = sample();
    assert_eq!(t.columns(), 3);
    assert_eq!(t.rows(), 4);
    assert_eq!(t.layer, LayerId::CMTS_USER);

    // A table may sit on a mechanical or documentation layer, and the layer is kept.
    let mut mech = t.clone();
    mech.layer = LayerId::DWGS_USER;
    assert_eq!(reparse(&mech).layer, LayerId::DWGS_USER);

    let lay = t.layout(&Board::new());
    let x0 = t.at.x;
    let y0 = t.at.y;
    let x_merge = x0 + mm(20.0);
    // The merged cell has no separator inside it: no vertical line at the boundary between its
    // two columns reaches into row 0.
    for (a, b) in &lay.lines {
        if a.x == b.x && a.x == x_merge {
            assert!(a.y.min(b.y) >= y0 + mm(8.0), "separator drawn through a merged cell: {a:?} {b:?}");
        }
    }
    // The header rule runs the full width under row 0.
    let rule = lay.lines.iter().any(|(a, b)| a.y == b.y && a.y == y0 + mm(8.0) && a.x.min(b.x) == x0 && a.x.max(b.x) == x0 + mm(75.0));
    assert!(rule, "header rule missing");
    // Every line lies inside the table's outline.
    for (a, b) in &lay.lines {
        for p in [a, b] {
            assert!(p.x >= x0 && p.x <= x0 + mm(75.0) && p.y >= y0 && p.y <= y0 + mm(26.0), "{p:?} outside the table");
        }
    }
    // One text per non-empty cell; the merged cell's text sits inside its merged rectangle.
    assert_eq!(lay.texts.len(), 10);
    for p in &lay.texts[0].bbox {
        assert!(p.x >= x0 && p.x <= x0 + mm(50.0) && p.y >= y0 && p.y <= y0 + mm(8.0), "merged text outside its cell: {p:?}");
    }

    // The board file node is a KiCad table on the layer, and it reads back to the same table.
    let src = to_compact(&t.to_node());
    assert!(src.starts_with("(table "), "{src}");
    assert!(src.contains("(layer \"Cmts.User\")"), "{src}");
    assert_eq!(reparse(&t), t);
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_merged_cells_must_not_overlap() {
    let mut t = sample();
    assert!(t.merge(0, 1, 1, 2).is_err(), "a merge over an existing merge is refused");
    assert!(t.merge(3, 2, 2, 1).is_err(), "a merge past the last row is refused");
    assert!(t.merge(3, 0, 1, 3).is_ok());
    // A covered cell is marked as covered and carries no text.
    assert_eq!(t.cell(3, 1).unwrap().span, (0, 0));
    assert_eq!(t.cell(3, 1).unwrap().text, "");
    assert_eq!(reparse(&t), t);
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_outer_border_off_leaves_no_outer_edge() {
    let mut t = sample();
    t.outer_border = false;
    let lay = t.layout(&Board::new());
    let x0 = t.at.x;
    let right = x0 + mm(75.0);
    assert!(!lay.lines.iter().any(|(a, b)| a.x == b.x && (a.x == x0 || a.x == right)), "outer edge drawn");
    // The inner separators and the header rule are still drawn.
    assert!(lay.lines.iter().any(|(a, b)| a.x == b.x && a.x == x0 + mm(50.0)));
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_table_reflect_position_layer_and_size() {
    let mut t = sample();
    assert_eq!(t.get("Position").unwrap(), Value::Point(Point::mm(10.0, 20.0)));
    t.set("Position", Value::Point(Point::mm(1.0, 2.0))).unwrap();
    assert_eq!(t.at, Point::mm(1.0, 2.0));
    t.set("Layer", Value::Layer(LayerId::DWGS_USER)).unwrap();
    assert_eq!(t.layer, LayerId::DWGS_USER);
    assert!(matches!(t.set("UUID", Value::Str("x".into())), Err(ValueError::ReadOnly(_))));
    assert_eq!(TableSource::default(), TableSource::None);
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_table_layer_must_be_mechanical_or_documentation() {
    let mut t = sample();
    // Copper and the technical layers are refused, and the table keeps its layer.
    for bad in [LayerId::F_CU, LayerId::B_CU, LayerId::F_SILKS, LayerId::B_MASK, LayerId::F_PASTE] {
        assert!(t.set("Layer", Value::Layer(bad)).is_err(), "{bad:?} accepted");
    }
    assert_eq!(t.layer, LayerId::CMTS_USER);
    // Mechanical and documentation layers are accepted.
    for ok in [LayerId::EDGE_CUTS, LayerId::F_CRTYD, LayerId::F_FAB, LayerId::DWGS_USER, LayerId::user(0)] {
        t.set("Layer", Value::Layer(ok)).unwrap();
        assert_eq!(t.layer, ok);
    }
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_cell_text_resolves_board_variables_in_layout_only() {
    let mut t = sample();
    t.cells[0] = Cell { text: "${TITLE} r${REVISION}".into(), span: (2, 1) };
    let mut b = Board::new();
    b.vars.title = "Rev A".into();
    b.vars.revision = "2".into();
    let mut literal = t.clone();
    literal.cells[0].text = "Rev A r2".into();
    // The laid-out cell matches the same table with the substituted text.
    assert_eq!(t.layout(&b).texts, literal.layout(&Board::new()).texts);
    // The unresolved text is still what the file keeps.
    assert!(to_compact(&t.to_node()).contains("${TITLE} r${REVISION}"));
    assert_eq!(reparse(&t), t);
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_covered_cell_marked_plain_does_not_split_a_merge() {
    let plain = sample();
    let mut t = sample();
    // A file that marks a covered cell as a plain (1, 1) cell with text.
    t.cells[1] = Cell::new("stray");
    let b = Board::new();
    let lay = t.layout(&b);
    assert_eq!(lay.lines, plain.layout(&b).lines, "a rule was drawn inside the merge");
    assert_eq!(lay.texts.len(), 10, "the covered cell's text was laid out");
}

