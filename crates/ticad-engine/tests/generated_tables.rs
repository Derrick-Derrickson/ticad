//! Generated tables (REQ_BRD_052, REQ_BRD_053): a table with a source is refreshed inside the
//! commit that changed its source, so its cells follow the board and an undo restores both.

use std::path::{Path, PathBuf};
use ticad_core::{new_uuid, Op};
use ticad_engine::Engine;
use ticad_model::annot::{Table, TableSource};
use ticad_model::{Item, Nm, NetId, Point, Track, TrackGeom, LayerId, Value, fmt_mm};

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
    let mut e = Engine::new();
    e.open(&dir.0.join("pic_programmer.kicad_pcb")).unwrap();
    (dir, e)
}

/// Adds a generated table of `source` at `at` through the engine, and returns its uuid.
fn add_generated(e: &mut Engine, source: TableSource, at: Point) -> String {
    let uuid = new_uuid();
    let table = Table { uuid: uuid.clone(), at, source, ..Default::default() };
    e.apply(vec![Op::Add(Item::Table(table))]).unwrap();
    uuid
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

#[test]
// req: REQ_BRD_052
fn req_brd_052_stack_table_updates_when_stack_changes() {
    let (_dir, mut e) = engine_on_copy("stack");
    let uuid = add_generated(&mut e, TableSource::LayerStack, Point::mm(150.0, 20.0));
    let before = table(&e, &uuid);
    let total_before = e.board().unwrap().stack.total_thickness();
    let dielectric = e.board().unwrap().stack.layers.iter().find(|l| l.kind == ticad_model::stack::StackKind::Dielectric).unwrap().name.clone();
    let dielectric_row = row_named(&before, &dielectric);
    let dielectric_before = cell(&before, dielectric_row, 3);
    let total_row = before.rows() - 1;
    assert_eq!(cell(&before, total_row, 3), fmt_mm(total_before));

    let new_total: Nm = total_before + 200_000;
    e.apply(vec![Op::SetSetting { path: "board.thickness".into(), value: Value::Length(new_total) }]).unwrap();
    let after = table(&e, &uuid);
    assert_eq!(cell(&after, total_row, 3), fmt_mm(new_total), "the total follows the stack");
    assert_ne!(cell(&after, row_named(&after, &dielectric), 3), dielectric_before, "the dielectric cell follows the stack");

    e.undo().unwrap();
    let undone = table(&e, &uuid);
    assert_eq!(undone.cells, before.cells, "undo restores every cell together");
}

#[test]
// req: REQ_BRD_053
fn req_brd_053_characteristics_table_updates_when_board_changes() {
    let (_dir, mut e) = engine_on_copy("characteristics");
    let uuid = add_generated(&mut e, TableSource::BoardCharacteristics, Point::mm(150.0, 60.0));
    let before = table(&e, &uuid);
    let width_row = row_named(&before, "Minimum track width (mm)");
    let width_before = cell(&before, width_row, 1);

    let narrow = Track {
        geom: TrackGeom::Segment { a: Point::mm(120.0, 120.0), b: Point::mm(121.0, 120.0) },
        width: 100_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: new_uuid(),
    };
    e.apply(vec![Op::AddTrack(narrow)]).unwrap();
    let after = table(&e, &uuid);
    assert_eq!(cell(&after, width_row, 1), fmt_mm(100_000), "a narrower track sets the minimum width");
    assert_ne!(width_before, cell(&after, width_row, 1));
}
