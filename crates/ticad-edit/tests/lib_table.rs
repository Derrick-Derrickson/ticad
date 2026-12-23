//! Tests for `lib.table_add`, `lib.table_edit`, `lib.table_remove` and `lib.table_list` (T3.086).

use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn board_copy(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board pic_programmer not found");
    let dir = std::env::temp_dir().join(format!("ticad_lib_table_cmd_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let guard = TempDir(dir.clone());
    std::fs::copy(src_dir.join("pic_programmer.kicad_pcb"), dir.join("pic_programmer.kicad_pcb")).unwrap();
    (guard, dir.join("pic_programmer.kicad_pcb"))
}

fn run(e: &mut Engine, id: &str, p: Params) -> ticad_engine::Reply {
    registry().invoke(e, id, p)
}

#[test]
fn lib_table_commands_edit_the_project_table_beside_the_board() {
    let (dir, board) = board_copy("cmds");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let table = dir.0.join("fp-lib-table");
    assert!(!table.exists());

    let add = run(&mut e, "lib.table_add", Params::new().text("nickname", "Mine").text("path", "${KIPRJMOD}/mine.pretty").text("description", "my parts"));
    assert!(!add.is_error, "{}", add.text);
    let text = std::fs::read_to_string(&table).unwrap();
    assert!(text.contains("(lib (name \"Mine\") (type \"KiCad\") (uri \"${KIPRJMOD}/mine.pretty\") (options \"\") (descr \"my parts\"))"), "{text}");

    let dup = run(&mut e, "lib.table_add", Params::new().text("nickname", "Mine").text("path", "/x"));
    assert!(dup.is_error && dup.text.contains("Mine"), "{}", dup.text);

    let list = run(&mut e, "lib.table_list", Params::new().text("scope", "project"));
    assert!(!list.is_error, "{}", list.text);
    let expect = dir.0.canonicalize().unwrap().join("mine.pretty");
    assert!(list.text.contains("Mine\tproject\tKiCad\t${KIPRJMOD}/mine.pretty") && list.text.contains(&expect.display().to_string()), "{}", list.text);

    let off = run(&mut e, "lib.table_edit", Params::new().text("nickname", "Mine").with("enabled", ticad_engine::command::Value::Bool(false)));
    assert!(!off.is_error, "{}", off.text);
    let list = run(&mut e, "lib.table_list", Params::new().text("scope", "project"));
    assert!(list.text.contains("disabled"), "{}", list.text);
    let text = std::fs::read_to_string(&table).unwrap();
    assert!(text.contains("(descr \"my parts\") (disabled))"), "{text}");

    let bad = run(&mut e, "lib.table_edit", Params::new().text("nickname", "Nope").text("path", "/x"));
    assert!(bad.is_error);

    let rm = run(&mut e, "lib.table_remove", Params::new().text("nickname", "Mine"));
    assert!(!rm.is_error, "{}", rm.text);
    assert!(!std::fs::read_to_string(&table).unwrap().contains("Mine"));
    let none = run(&mut e, "lib.table_list", Params::new().text("scope", "project"));
    assert!(!none.text.contains("Mine"), "{}", none.text);
}

#[test]
fn lib_table_list_names_the_entry_with_an_undefined_variable() {
    let (dir, board) = board_copy("vars");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let r = run(&mut e, "lib.table_add", Params::new().text("nickname", "Broken").text("path", "${LIB_TABLE_TEST_UNDEFINED}/b.pretty"));
    assert!(!r.is_error, "{}", r.text);
    let list = run(&mut e, "lib.table_list", Params::new().text("scope", "project"));
    assert!(list.text.contains("Broken") && list.text.contains("LIB_TABLE_TEST_UNDEFINED"), "{}", list.text);
    drop(dir);
}

#[test]
fn lib_table_commands_leave_the_board_and_history_alone() {
    let (_dir, board) = board_copy("history");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let before = e.s().unwrap().to_kicad_string();
    let r = run(&mut e, "lib.table_add", Params::new().text("nickname", "L").text("path", "/l.pretty"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.s().unwrap().to_kicad_string(), before);
    let undo = run(&mut e, "edit.undo", Params::new());
    assert!(undo.is_error || undo.text.to_lowercase().contains("nothing"), "{}", undo.text);
}
