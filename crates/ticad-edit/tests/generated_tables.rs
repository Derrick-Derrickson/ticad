//! Generated tables (REQ_BRD_052, REQ_BRD_053): a table placed with `object.add` and given a
//! source is refreshed inside the commit that changed what it shows, so its cells follow the
//! board and an undo restores both together. Generated cells cannot be edited by hand.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_edit::commands::object;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value as EValue};
use ticad_engine::{Engine, Reply};
use ticad_model::annot::{Cell, Table, TableSource};
use ticad_model::stack::StackKind;
use ticad_model::{fmt_mm, Item, ItemKind, LayerId, Point, Value};

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_generated_tables_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of the corpus board in a temp dir: the corpus is read-only and a save could write it.
fn engine_on_copy(tag: &str) -> (TempDir, Engine) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let mut r = Registry::new();
    object::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(&dir.0.join("pic_programmer.kicad_pcb")).unwrap();
    e.set_dispatch(Arc::new(r));
    (dir, e)
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, EValue::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

/// Places a table with `object.add` (`props` are its name=value words) and returns its uuid.
fn add_table(e: &mut Engine, props: &str) -> String {
    let r = call(e, "object.add", &[("kind", "table"), ("props", props)]);
    assert!(!r.is_error, "{}", r.text);
    r.text.rsplit(' ').next().unwrap().to_owned()
}

/// The table with `uuid` as the engine's board holds it now.
fn table(e: &Engine, uuid: &str) -> Table {
    let b = e.board().unwrap();
    let id = b.tables.by_uuid(uuid).expect("table is on the board");
    b.tables.get(id).unwrap().clone()
}

/// The text of the cell at (row, col).
fn cell(t: &Table, row: usize, col: usize) -> String {
    t.cell(row, col).expect("cell exists").text.clone()
}

/// The row whose first cell reads `name`.
fn row_named(t: &Table, name: &str) -> usize {
    (0..t.rows()).find(|&r| cell(t, r, 0) == name).unwrap_or_else(|| panic!("no row named {name}"))
}

/// The number of undo steps in the history (entries applied, not undone).
fn history_len(e: &Engine) -> usize {
    e.s().unwrap().history().len()
}

// req: REQ_BRD_052
#[test]
fn req_brd_052_stack_table_updates_when_stack_changes() {
    let (_dir, mut e) = engine_on_copy("stack");
    let uuid = add_table(&mut e, "Source=layer_stack Position=150mm 20mm");
    let before = table(&e, &uuid);
    assert_eq!(before.source, TableSource::LayerStack);
    let dielectric = e.board().unwrap().stack.layers.iter().find(|l| l.kind == StackKind::Dielectric).unwrap().name.clone();
    let dielectric_row = row_named(&before, &dielectric);
    let total_row = before.rows() - 1;
    let total_before = e.board().unwrap().stack.total_thickness();
    let slab_before = e.board().unwrap().stack.layer(&dielectric).unwrap().slab.thickness;
    assert_eq!(cell(&before, total_row, 3), fmt_mm(total_before));
    let history_before = history_len(&e);

    // One dielectric layer thicker by 0.2 mm.
    let slab_after = slab_before + 200_000;
    e.apply(vec![Op::SetSetting { path: format!("stack.{dielectric}.thickness"), value: Value::Length(slab_after) }]).unwrap();
    assert_eq!(history_len(&e), history_before + 1, "the refresh adds no undo step of its own");

    let after = table(&e, &uuid);
    let layer_now = e.board().unwrap().stack.layer(&dielectric).unwrap().thickness();
    assert_eq!(cell(&after, dielectric_row, 3), fmt_mm(layer_now), "the dielectric cell follows the stack");
    assert_ne!(cell(&after, dielectric_row, 3), cell(&before, dielectric_row, 3));
    let total_after = e.board().unwrap().stack.total_thickness();
    assert_eq!(total_after, total_before + 200_000);
    assert_eq!(cell(&after, total_row, 3), fmt_mm(total_after), "the total follows the stack");

    e.undo().unwrap();
    assert_eq!(history_len(&e), history_before, "one undo removes the change and the table's refresh together");
    let undone = table(&e, &uuid);
    assert_eq!(undone.cells, before.cells, "undo restores every cell together");
    assert_eq!(e.board().unwrap().stack.layer(&dielectric).unwrap().slab.thickness, slab_before);
    assert_eq!(e.s().unwrap().redo_len(), 1, "the change is the only step undone");
}

// req: REQ_BRD_053
#[test]
fn req_brd_053_characteristics_table_updates_when_board_changes() {
    let (_dir, mut e) = engine_on_copy("characteristics");
    let uuid = add_table(&mut e, "Source=board_characteristics Position=150mm 60mm");
    let before = table(&e, &uuid);
    let width_row = row_named(&before, "Minimum track width (mm)");
    let width_before = cell(&before, width_row, 1);
    let history_before = history_len(&e);

    let r = call(&mut e, "object.add", &[("kind", "track"), ("props", "Width=0.1mm Layer=F.Cu")]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(history_len(&e), history_before + 1, "the track and the table's refresh are one step");
    let after = table(&e, &uuid);
    assert_eq!(cell(&after, width_row, 1), fmt_mm(100_000), "a narrower track sets the minimum width");
    assert_ne!(width_before, cell(&after, width_row, 1));
}

// req: REQ_BRD_052
#[test]
fn generated_table_refresh_is_published_as_a_change() {
    let (_dir, mut e) = engine_on_copy("publish");
    let uuid = add_table(&mut e, "Source=board_characteristics Position=150mm 60mm");
    let rx = e.s_mut().unwrap().subscribe();
    let r = call(&mut e, "object.add", &[("kind", "track"), ("props", "Width=0.1mm Layer=F.Cu")]);
    assert!(!r.is_error, "{}", r.text);

    let change = rx.try_recv().expect("the commit is published");
    let table_ref = ItemRef::new(ItemKind::Table, uuid.as_str());
    assert!(change.modified.contains(&table_ref), "the regenerated table is listed as modified");
    let area = change.layer_areas.as_ref().expect("per-layer areas")[&LayerId::CMTS_USER];
    assert!(area.contains(Point::mm(150.0, 60.0)), "the table's area is dirty");
}

// req: REQ_BRD_052
#[test]
fn generated_cells_cannot_be_edited_by_hand() {
    let (_dir, mut e) = engine_on_copy("refuse");
    for (source, name) in [("layer_stack", "layer stack"), ("board_characteristics", "board characteristics")] {
        let uuid = add_table(&mut e, &format!("Source={source} Position=150mm 20mm"));
        let before = table(&e, &uuid);
        let history = history_len(&e);

        let mut edited = before.clone();
        edited.cells[0] = Cell::new("hand edit");
        let err = e.apply(vec![Op::Replace(Item::Table(edited))]).unwrap_err();
        assert!(err.0.contains(&format!("cells of a generated {name} table cannot be edited")), "{}", err.0);
        assert_eq!(table(&e, &uuid), before, "a refused edit changes nothing");
        assert_eq!(history_len(&e), history, "a refused edit records no undo step");

        // Moving the table is not a cell edit.
        let mut moved = before.clone();
        moved.at = Point::mm(160.0, 25.0);
        e.apply(vec![Op::Replace(Item::Table(moved))]).unwrap();
        assert_eq!(table(&e, &uuid).at, Point::mm(160.0, 25.0));
    }
}

#[test]
fn source_is_a_writable_property_of_tables() {
    let (_dir, mut e) = engine_on_copy("source");
    let uuid = add_table(&mut e, "Source=layer_stack");
    let r = call(&mut e, "object.get", &[("target", uuid.as_str()), ("prop", "Source")]);
    assert_eq!(r.text, "layer_stack");
    let r = call(&mut e, "object.set", &[("target", uuid.as_str()), ("props", "Source=none")]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(table(&e, &uuid).source, TableSource::None);
    let r = call(&mut e, "object.set", &[("target", uuid.as_str()), ("props", "Source=bogus")]);
    assert!(r.is_error, "an unknown source is refused");
}

// req: REQ_BRD_052
#[test]
fn setting_source_on_hand_cells_undoes_and_redoes() {
    let (_dir, mut e) = engine_on_copy("source_undo");
    let uuid = add_table(&mut e, "Position=150mm 20mm");
    let mut hand = table(&e, &uuid);
    assert_eq!(hand.source, TableSource::None);
    hand.column_widths = vec![20_000_000];
    hand.row_heights = vec![5_000_000];
    hand.cells = vec![Cell::new("hand written")];
    e.apply(vec![Op::Replace(Item::Table(hand.clone()))]).unwrap();
    let hand = table(&e, &uuid);

    let r = call(&mut e, "object.set", &[("target", uuid.as_str()), ("props", "Source=layer_stack")]);
    assert!(!r.is_error, "{}", r.text);
    let generated = table(&e, &uuid);
    assert_eq!(generated.source, TableSource::LayerStack);
    assert_ne!(generated.cells, hand.cells);

    e.undo().unwrap();
    assert_eq!(table(&e, &uuid), hand, "undo restores the hand cells and no source");
    e.redo().unwrap();
    assert_eq!(table(&e, &uuid), generated, "redo regenerates the table");
    e.undo().unwrap();
    assert_eq!(table(&e, &uuid), hand);
}

// req: REQ_BRD_053
#[test]
fn characteristics_table_follows_the_board_outline() {
    use ticad_model::{Graphic, GraphicGeom, Shape};
    let (_dir, mut e) = engine_on_copy("outline");
    let uuid = add_table(&mut e, "Source=board_characteristics Position=150mm 60mm");
    let before = table(&e, &uuid);
    let row = row_named(&before, "Board size (mm)");
    let seg = Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::mm(500.0, 500.0), b: Point::mm(510.0, 500.0) }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: Default::default(),
        uuid: "00000000-0000-4000-8000-0000000000e1".to_owned(),
    };
    e.apply(vec![Op::Add(Item::Graphic(seg))]).unwrap();
    let after = table(&e, &uuid);
    assert_ne!(cell(&after, row, 1), cell(&before, row, 1), "the board size follows the outline");
}
