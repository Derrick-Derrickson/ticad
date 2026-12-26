//! The `padstack.*` commands (T3.094).

use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_fab::drill::{DrillTable, HoleShape};
use ticad_model::layer::LayerId;
use ticad_model::padstack::SlotShape;
use ticad_testkit::{corpus, parity_run};

const BOARD: &str = "pic_programmer";

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus_board() -> PathBuf {
    let p = corpus(BOARD);
    assert!(p.is_file(), "corpus board {BOARD} not found");
    p
}

/// A board copy in a temp dir, open.
fn project(tag: &str) -> (TempDir, Engine) {
    let dir = std::env::temp_dir().join(format!("ticad_padstack_cmd_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let guard = TempDir(dir.clone());
    let file = dir.join("board.kicad_pcb");
    std::fs::copy(corpus_board(), &file).unwrap();
    let mut e = Engine::new();
    e.open(&file).unwrap();
    (guard, e)
}

fn params(pairs: &[(&str, &str)]) -> Params {
    pairs.iter().fold(Params::new(), |p, (k, v)| p.text(k, v))
}

fn run(e: &mut Engine, id: &str, pairs: &[(&str, &str)]) -> Reply {
    registry().invoke(e, id, params(pairs))
}

fn ok(e: &mut Engine, id: &str, pairs: &[(&str, &str)]) -> String {
    let r = run(e, id, pairs);
    assert!(!r.is_error, "{id}: {}", r.text);
    r.text
}

fn refused(e: &mut Engine, id: &str, pairs: &[(&str, &str)]) -> String {
    let r = run(e, id, pairs);
    assert!(r.is_error, "{id} should be refused: {}", r.text);
    r.text
}

fn pad(e: &Engine, footprint: &str, number: &str) -> ticad_model::Pad {
    e.board().unwrap().footprint(footprint).unwrap().pads.iter().find(|p| p.number == number).unwrap().clone()
}

fn first_via(path: &Path) -> String {
    let mut e = Engine::new();
    e.open(path).unwrap();
    e.board().unwrap().vias.iter().next().expect("a via").uuid.clone()
}

// req: REQ_LIB_032
#[test]
fn req_lib_032_padstack_commands_define_list_apply_and_delete() {
    let (dir, mut e) = project("flow");
    let file = |n: &str| dir.0.join("padstacks").join(format!("{n}.tpadstack"));
    ok(&mut e, "padstack.new", &[("name", "Big"), ("size", "2.2"), ("height", "1.8"), ("shape", "oval"), ("drill", "1.0"), ("mask_margin", "0.05")]);
    assert!(file("Big").is_file(), "the project library is beside the board");
    assert!(refused(&mut e, "padstack.new", &[("name", "Big"), ("size", "1")]).contains("exists"));
    assert!(refused(&mut e, "padstack.new", &[("name", "no/slash"), ("size", "1")]).contains("not a valid padstack name"));
    assert!(!ok(&mut e, "padstack.list", &[("scope", "project")]).contains("used"));

    // One apply is one undo step, for a pad reference and for the selection.
    let before = pad(&e, "U1", "1");
    ok(&mut e, "padstack.apply", &[("name", "Big"), ("items", "U1.1 U1.2")]);
    let after = pad(&e, "U1", "1");
    assert_eq!((after.padstack.library.as_str(), after.size), ("Big", (2_200_000, 1_800_000)));
    assert_eq!(after.drill.as_ref().unwrap().size, (1_000_000, 1_000_000));
    assert_eq!((after.pos, after.net), (before.pos, before.net));
    assert_eq!(pad(&e, "U1", "2").padstack.library, "Big");
    let list = ok(&mut e, "padstack.list", &[("scope", "project")]);
    assert_eq!(list, "Big\tproject\tpad thru_hole, size 2.2x1.8, drill 1\tused 2");
    e.undo().unwrap();
    assert_eq!((pad(&e, "U1", "1"), pad(&e, "U1", "2").padstack.library), (before, String::new()));

    // A definition taken from a pad, changed, saved and applied elsewhere.
    ok(&mut e, "padstack.save", &[("name", "FromU1"), ("from", "U1.1")]);
    ok(&mut e, "padstack.save", &[("name", "FromU1"), ("thermal_gap", "0.4")]);
    ok(&mut e, "padstack.apply", &[("name", "FromU1"), ("items", "U1.3")]);
    let third = pad(&e, "U1", "3");
    assert_eq!((third.size, third.thermal_gap), (pad(&e, "U1", "1").size, Some(400_000)));

    // Wrong items, and settings of the other kind, are refused and change nothing.
    let via = e.board().unwrap().vias.iter().next().unwrap().uuid.clone();
    assert!(refused(&mut e, "padstack.apply", &[("name", "Big"), ("items", &via)]).contains("applies to pads"));
    assert!(refused(&mut e, "padstack.save", &[("name", "Big"), ("start", "F.Cu")]).contains("does not apply to a pad"));
    assert!(refused(&mut e, "padstack.apply", &[("name", "Missing"), ("items", "U1.1")]).contains("no padstack"));

    ok(&mut e, "padstack.delete", &[("name", "Big"), ("permanent", "true")]);
    assert!(!file("Big").exists() && file("FromU1").is_file());
    assert!(refused(&mut e, "padstack.delete", &[("name", "Big"), ("permanent", "true")]).contains("no padstack"));
}

// req: REQ_LIB_032
#[test]
fn req_lib_032_padstack_apply_is_the_same_by_registry_tl_and_mcp() {
    let out = parity_run(
        &registry,
        &corpus_board(),
        &["padstack.new Big size=2.2 drill=1.0"],
        "padstack.apply",
        params(&[("name", "Big"), ("items", "U1.1")]),
        |_, _| "padstack.apply Big U1.1".to_owned(),
    );
    assert!(String::from_utf8_lossy(&out.bytes).contains("Big"), "the saved board records the name");
}

// req: REQ_LIB_037
#[test]
fn req_lib_037_via_padstack_commands_place_spans_the_stack_allows() {
    let (_dir, mut e) = project("spans");
    ok(&mut e, "stack.set_copper_count", &[("count", "4")]);
    let via = e.board().unwrap().vias.iter().next().unwrap().uuid.clone();
    ok(&mut e, "padstack.new", &[("name", "Blind"), ("via_type", "blind"), ("end", "In2.Cu"), ("size", "0.5"), ("drill", "0.2")]);
    let text = refused(&mut e, "padstack.apply", &[("name", "Blind"), ("items", &via)]);
    assert!(text.contains("not allowed by the layer stack") && text.contains("allowed spans: through (F.Cu..B.Cu, through)"), "{text}");

    ok(&mut e, "stack.add_span", &[("name", "blind13"), ("kind", "blind"), ("from", "F.Cu"), ("to", "In2.Cu")]);
    ok(&mut e, "padstack.apply", &[("name", "Blind"), ("items", &via)]);
    let v = e.board().unwrap().vias.iter().find(|v| v.uuid == via).unwrap().clone();
    assert_eq!((v.layers, v.size, v.drill, v.padstack.library.as_str()), ((LayerId::F_CU, LayerId::inner(2)), 500_000, 200_000, "Blind"));
    e.undo().unwrap();
    let v = e.board().unwrap().vias.iter().find(|v| v.uuid == via).unwrap();
    assert_eq!((v.layers, v.padstack.library.as_str()), ((LayerId::F_CU, LayerId::B_CU), ""));
}

// req: REQ_LIB_038
#[test]
fn req_lib_038_slotted_micro_via_by_command_reaches_the_drill_table() {
    let (_dir, mut e) = project("slot");
    ok(&mut e, "stack.set_copper_count", &[("count", "4")]);
    ok(&mut e, "stack.add_span", &[("name", "laser"), ("kind", "micro"), ("from", "F.Cu"), ("to", "In1.Cu")]);
    let via = e.board().unwrap().vias.iter().next().unwrap().uuid.clone();
    let slot = [("name", "Slot"), ("via_type", "micro"), ("end", "In1.Cu"), ("size", "0.5"), ("slot", "rect"), ("slot_length", "0.3"), ("slot_width", "0.1"), ("slot_rotation", "45")];
    ok(&mut e, "padstack.new", &slot);
    assert!(ok(&mut e, "padstack.list", &[("kind", "via"), ("scope", "project")]).contains("rect slot 0.3x0.1 at 45 deg"));
    ok(&mut e, "padstack.apply", &[("name", "Slot"), ("items", &via)]);
    let b = e.board().unwrap();
    let v = b.vias.iter().find(|v| v.uuid == via).unwrap();
    assert_eq!(v.padstack.slot.map(|s| (s.shape, s.length, s.width, s.rotation)), Some((SlotShape::Rect, 300_000, 100_000, 45.0)));
    let table = DrillTable::from_board(b, 0);
    assert_eq!(table.tools.iter().filter(|t| t.shape == HoleShape::RectSlot).map(|t| t.hits.len()).sum::<usize>(), 1);

    // Back to a round hole.
    ok(&mut e, "padstack.save", &[("name", "Slot"), ("slot", "none"), ("drill", "0.15")]);
    ok(&mut e, "padstack.apply", &[("name", "Slot"), ("items", &via)]);
    let v = e.board().unwrap().vias.iter().find(|v| v.uuid == via).unwrap();
    assert_eq!((v.padstack.slot, v.drill), (None, 150_000));
}

#[test]
fn padstack_apply_takes_the_selection_and_leaves_what_cannot_use_it() {
    let (dir, mut e) = project("selection");
    let via = first_via(&dir.0.join("board.kicad_pcb"));
    let reg = registry();
    let r = reg.invoke(&mut e, "padstack.new", params(&[("name", "V"), ("kind", "via"), ("size", "0.7"), ("drill", "0.3")]));
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut e, "padstack.apply", Params::new().text("name", "V").with("items", Value::Text(String::new())));
    assert!(r.is_error && r.text.contains("nothing selected"), "{}", r.text);
    let pad = pad(&e, "U1", "1");
    reg.selection().replace([via.clone(), pad.uuid.clone()]);
    let r = reg.invoke(&mut e, "padstack.apply", params(&[("name", "V")]));
    assert!(!r.is_error, "{}", r.text);
    let b = e.board().unwrap();
    assert_eq!(b.vias.iter().find(|v| v.uuid == via).unwrap().size, 700_000);
    assert_eq!(b.footprint("U1").unwrap().pads.iter().find(|p| p.uuid == pad.uuid).unwrap(), &pad);
}
