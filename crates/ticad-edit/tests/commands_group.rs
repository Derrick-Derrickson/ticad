//! Group commands through the full registry: create, dissolve, add, remove, move, and the editor
//! state of group.enter and group.leave. The corpus board is only read; nothing here saves it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_core::new_uuid;
use ticad_core::ops::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::item::Item;
use ticad_model::units::Point;

fn corpus_board() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found")
}

fn engine() -> Engine {
    let mut e = Engine::new();
    e.open(&corpus_board()).unwrap();
    e.set_dispatch(Arc::new(registry()));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

fn ok(r: &Reply) {
    assert!(!r.is_error, "{}", r.text);
}

/// The first `n` footprints of the board: UUID and position of each.
fn footprints(e: &Engine, n: usize) -> Vec<(String, Point)> {
    let v: Vec<(String, Point)> = e.board().unwrap().footprints.iter().take(n).map(|f| (f.uuid.clone(), f.pos)).collect();
    assert_eq!(v.len(), n, "the corpus board needs {n} footprints");
    v
}

fn pos_of(e: &Engine, uuid: &str) -> Point {
    e.board().unwrap().footprints.iter().find(|f| f.uuid == uuid).expect("footprint still on the board").pos
}

/// The members of the group called `name`, or None when there is no such group.
fn members_of(e: &Engine, name: &str) -> Option<Vec<String>> {
    e.board().unwrap().groups.iter().find(|g| g.name == name).map(|g| g.members.clone())
}

/// The UUID of the group called `name`.
fn group_uuid(e: &Engine, name: &str) -> String {
    e.board().unwrap().groups.iter().find(|g| g.name == name).expect("group exists").uuid.clone()
}

/// One millimetre, in nanometres: the step the move tests use.
const MM: i64 = 1_000_000;

// req: REQ_UI_171
#[test]
fn req_ui_171_grouped_objects_select_and_move_together() {
    let mut e = engine();
    let fp = footprints(&e, 2);
    let (a, b) = (fp[0].0.clone(), fp[1].0.clone());
    ok(&call(&mut e, "group.create", &[("name", "pair"), ("items", &format!("{a} {b}"))]));

    // Targeting one member from outside moves every member, as one commit.
    ok(&call(&mut e, "group.move", &[("target", &a), ("dx", "1"), ("dy", "2")]));
    let d = Point::new(MM, 2 * MM);
    assert_eq!(pos_of(&e, &a), fp[0].1 + d);
    assert_eq!(pos_of(&e, &b), fp[1].1 + d);

    // One undo step puts both back, and the group stays.
    ok(&call(&mut e, "edit.undo", &[]));
    assert_eq!(pos_of(&e, &a), fp[0].1);
    assert_eq!(pos_of(&e, &b), fp[1].1);
    assert_eq!(members_of(&e, "pair"), Some(vec![a, b]));
}

// req: REQ_UI_173
#[test]
fn req_ui_173_dissolve_group_keeps_members() {
    let mut e = engine();
    let fp = footprints(&e, 2);
    let (a, b) = (fp[0].0.clone(), fp[1].0.clone());
    ok(&call(&mut e, "group.create", &[("name", "pair"), ("items", &format!("{a} {b}"))]));

    ok(&call(&mut e, "group.dissolve", &[("group", "pair")]));
    assert_eq!(members_of(&e, "pair"), None, "the group is gone");
    assert_eq!(pos_of(&e, &a), fp[0].1, "the members stay where they were");
    assert_eq!(pos_of(&e, &b), fp[1].1);

    // Undo brings the group back with its members.
    ok(&call(&mut e, "edit.undo", &[]));
    assert_eq!(members_of(&e, "pair"), Some(vec![a, b]));
}

// req: REQ_UI_173
#[test]
fn req_ui_173_dissolve_nested_group_puts_members_in_outer_group() {
    let mut e = engine();
    let fp = footprints(&e, 3);
    let (a, b, c) = (fp[0].0.clone(), fp[1].0.clone(), fp[2].0.clone());
    ok(&call(&mut e, "group.create", &[("name", "inner"), ("items", &format!("{a} {b}"))]));
    let inner = group_uuid(&e, "inner");
    ok(&call(&mut e, "group.create", &[("name", "outer"), ("items", &format!("{inner} {c}"))]));

    // The inner group's members take its place in the outer group; nothing else moves.
    ok(&call(&mut e, "group.dissolve", &[("group", "inner")]));
    assert_eq!(members_of(&e, "inner"), None);
    assert_eq!(members_of(&e, "outer"), Some(vec![a, b, c]));
}

// req: REQ_BRD_161
#[test]
fn req_brd_161_enter_and_leave_group_to_edit_members() {
    let mut e = engine();
    let fp = footprints(&e, 2);
    let (a, b) = (fp[0].0.clone(), fp[1].0.clone());
    ok(&call(&mut e, "group.create", &[("name", "pair"), ("items", &format!("{a} {b}"))]));

    // Inside the group, a member resolves to itself and moves alone.
    ok(&call(&mut e, "group.enter", &[("group", "pair")]));
    ok(&call(&mut e, "group.move", &[("target", &a), ("dx", "1"), ("dy", "0")]));
    assert_eq!(pos_of(&e, &a), fp[0].1 + Point::new(MM, 0));
    assert_eq!(pos_of(&e, &b), fp[1].1, "the other member does not move");

    // After leaving, the same member moves the whole group again.
    ok(&call(&mut e, "group.leave", &[]));
    assert!(call(&mut e, "group.leave", &[]).is_error, "leaving twice is an error");
    ok(&call(&mut e, "group.move", &[("target", &a), ("dx", "0"), ("dy", "1")]));
    assert_eq!(pos_of(&e, &b), fp[1].1 + Point::new(0, MM));
}

// req: REQ_BRD_161
#[test]
fn req_brd_161_entering_a_group_is_not_a_commit() {
    let mut e = engine();
    let fp = footprints(&e, 2);
    let (a, b) = (fp[0].0.clone(), fp[1].0.clone());
    ok(&call(&mut e, "group.create", &[("name", "pair"), ("items", &format!("{a} {b}"))]));

    ok(&call(&mut e, "group.enter", &[("group", "pair")]));
    ok(&call(&mut e, "group.leave", &[]));

    // The only undo step is the create, so one undo removes the group and nothing else.
    ok(&call(&mut e, "edit.undo", &[]));
    assert_eq!(members_of(&e, "pair"), None);
    assert_eq!(pos_of(&e, &a), fp[0].1);
    assert_eq!(pos_of(&e, &b), fp[1].1);
}

/// Adds a second footprint with the reference of the footprint `of` (in memory; nothing is saved).
/// Returns its UUID.
fn add_twin(e: &mut Engine, of: &str) -> String {
    let mut f = e.board().unwrap().footprints.iter().find(|f| f.uuid == of).expect("footprint").clone();
    f.uuid = new_uuid();
    f.pads.iter_mut().filter(|p| !p.uuid.is_empty()).for_each(|p| p.uuid = new_uuid());
    f.graphics.iter_mut().filter(|g| !g.uuid.is_empty()).for_each(|g| g.uuid = new_uuid());
    let uuid = f.uuid.clone();
    e.apply(vec![Op::Add(Item::Footprint(f))]).expect("add the twin");
    uuid
}

// req: REQ_UI_171
#[test]
fn req_ui_171_group_move_moves_the_named_footprint_when_references_repeat() {
    let mut e = engine();
    let fp = footprints(&e, 1);
    let first = fp[0].0.clone();
    let twin = add_twin(&mut e, &first);
    let d = Point::new(MM, 2 * MM);

    // Only the twin is grouped: it moves, and the first footprint with the same reference stays.
    ok(&call(&mut e, "group.create", &[("name", "solo"), ("items", &twin)]));
    ok(&call(&mut e, "group.move", &[("target", "solo"), ("dx", "1"), ("dy", "2")]));
    assert_eq!(pos_of(&e, &twin), fp[0].1 + d);
    assert_eq!(pos_of(&e, &first), fp[0].1, "the other footprint with the same reference stays");

    // Both grouped: each moves once, by the same step.
    ok(&call(&mut e, "edit.undo", &[]));
    ok(&call(&mut e, "group.dissolve", &[("group", "solo")]));
    ok(&call(&mut e, "group.create", &[("name", "both"), ("items", &format!("{first} {twin}"))]));
    ok(&call(&mut e, "group.move", &[("target", "both"), ("dx", "1"), ("dy", "2")]));
    assert_eq!(pos_of(&e, &first), fp[0].1 + d);
    assert_eq!(pos_of(&e, &twin), fp[0].1 + d);
}

// req: REQ_UI_171
#[test]
fn req_ui_171_group_refuses_objects_it_cannot_hold() {
    let mut e = engine();
    let fp = footprints(&e, 1);
    let pad = e.board().unwrap().footprints.iter().flat_map(|f| f.pads.iter()).map(|p| p.uuid.clone()).find(|u| !u.is_empty()).expect("a pad with a uuid");

    // A pad is a part of a footprint, not a member kind: create and add both refuse it.
    let r = call(&mut e, "group.create", &[("name", "bad"), ("items", &pad)]);
    assert!(r.is_error, "{}", r.text);
    assert!(r.text.contains("pad"), "{}", r.text);
    assert_eq!(members_of(&e, "bad"), None, "no group was written");

    ok(&call(&mut e, "group.create", &[("name", "ok"), ("items", &fp[0].0)]));
    let r = call(&mut e, "group.add", &[("group", "ok"), ("items", &pad)]);
    assert!(r.is_error, "{}", r.text);
    assert_eq!(members_of(&e, "ok"), Some(vec![fp[0].0.clone()]), "the group is unchanged");
}

// req: REQ_BRD_161
#[test]
fn req_brd_161_opening_a_board_clears_the_group_stack() {
    let mut e = engine();
    let fp = footprints(&e, 2);
    let (a, b) = (fp[0].0.clone(), fp[1].0.clone());
    ok(&call(&mut e, "group.create", &[("name", "pair"), ("items", &format!("{a} {b}"))]));
    ok(&call(&mut e, "group.enter", &[("group", "pair")]));

    // Opening a board (here the same one again, read only) ends the editor's group stack: the
    // UUIDs on it belonged to the board that was open before.
    e.open(&corpus_board()).expect("open the board again");
    let r = call(&mut e, "group.leave", &[]);
    assert!(r.is_error, "{}", r.text);
}
