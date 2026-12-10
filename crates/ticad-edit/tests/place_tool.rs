//! Integration tests for `place.unplaced`, `place.pick`, `place.find`, and `tools::place`
//! (T2.550, REQ_BRD_086, REQ_BRD_087).

use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::tools::move_tool::MOVE_TOOL_ID;
use ticad_edit::tools::place::consume_place_attach;
use ticad_edit::{EditorState, Input, Modifiers, MouseButton, Registry, ToolStep};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::{parity, parity_reply};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_edit_place_tool_{}_{tag}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const CUSTOM_FP: &str = "(footprint \"FP\"\n\t(layer \"F.Cu\")\n\t(pad \"1\" smd rect (at -0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n\t(pad \"2\" smd rect (at 0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n)\n";

fn write_netlist_with_r2(dir: &std::path::Path) -> (PathBuf, PathBuf) {
    let lib_root = dir.join("lib");
    let pretty = lib_root.join("Custom.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("FP.kicad_mod"), CUSTOM_FP).unwrap();
    let net_path = dir.join("plan.net");
    let netlist = r#"(export (version "E")
  (components
    (comp (ref "R2") (value "10k") (footprint "Custom:FP")))
  (nets))
"#;
    std::fs::write(&net_path, netlist).unwrap();
    (net_path, lib_root)
}

fn apply_step_commands(reg: &Registry, engine: &mut Engine, step: &ToolStep) {
    for cmd in &step.commands {
        let reply = reg.invoke(engine, &cmd.id, cmd.params.clone());
        assert!(
            !reply.is_error,
            "command {} failed: {}",
            cmd.id, reply.text
        );
    }
}

// req: REQ_BRD_086
#[test]
fn req_brd_086_component_from_unplaced_list_or_pending_netlist_change_attached_to_cursor() {
    let dir = TmpDir::new("req_brd_086");
    let (net_path, lib_root) = write_netlist_with_r2(&dir.0);

    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 80.0)
        .smd2("U1", 20.0, 20.0)
        .smd2("R1", 100.0, 20.0)
        .build();
    let reg = registry();
    engine.set_dispatch(Arc::new(registry()));

    let plan_reply = reg.invoke(
        &mut engine,
        "netlist.plan",
        Params::new()
            .text("path", net_path.to_str().unwrap())
            .text("libs", lib_root.to_str().unwrap()),
    );
    assert!(!plan_reply.is_error, "netlist.plan: {}", plan_reply.text);

    // 1. place.unplaced lists off-board R1 and pending netlist addition R2, but not placed U1.
    let unplaced = reg.invoke(&mut engine, "place.unplaced", Params::new());
    assert!(!unplaced.is_error, "place.unplaced: {}", unplaced.text);
    assert!(
        unplaced.text.contains("R1"),
        "expected R1 in unplaced list:\n{}",
        unplaced.text
    );
    assert!(
        unplaced.text.contains("R2"),
        "expected pending R2 in unplaced list:\n{}",
        unplaced.text
    );
    assert!(
        !unplaced.text.contains("U1"),
        "placed U1 must not be in unplaced list:\n{}",
        unplaced.text
    );

    // 2. Pick pending addition R2 -> applies R2 addition, removes R2 from pending unplaced list,
    //    and attaches R2 to cursor in MoveTool; place at (40, 40).
    let mut state = EditorState::new();
    let pick_r2 = reg.invoke(&mut engine, "place.pick", Params::new().text("reference", "R2"));
    assert!(!pick_r2.is_error, "place.pick R2: {}", pick_r2.text);
    assert!(
        engine.board().unwrap().footprint("R2").is_some(),
        "R2 must be added to board by place.pick"
    );
    let unplaced_after_r2 = reg.invoke(&mut engine, "place.unplaced", Params::new());
    assert!(
        unplaced_after_r2.text.contains("R1")
            && !unplaced_after_r2.text.contains("pending netlist add"),
        "R1 should still be unplaced and R2 should no longer be pending:\n{}",
        unplaced_after_r2.text
    );

    let snap2 = engine.snapshot().unwrap();
    let attach_r2 = consume_place_attach(&reg, &mut state, &snap2)
        .expect("place.pick R2 must queue an attach request")
        .expect("attach_footprint for R2 must succeed");
    assert!(attach_r2.commands.is_empty());
    assert!(state.active_tool().unwrap().operation_in_progress());

    let place_r2_step = state.on_input(
        &Input::Point(Point::mm(40.0, 40.0)),
        &snap2,
    );
    assert_eq!(place_r2_step.commands.len(), 1);
    apply_step_commands(&reg, &mut engine, &place_r2_step);
    assert_eq!(
        engine.board().unwrap().footprint("R2").unwrap().pos,
        Point::mm(40.0, 40.0)
    );

    // 3. Pick unplaced R1 -> attached to cursor in MoveTool, then placed at (30, 30).
    let pick_r1 = reg.invoke(&mut engine, "place.pick", Params::new().text("reference", "R1"));
    assert!(!pick_r1.is_error, "place.pick R1: {}", pick_r1.text);

    let snap = engine.snapshot().unwrap();
    let attach_step = consume_place_attach(&reg, &mut state, &snap)
        .expect("place.pick R1 must queue an attach request")
        .expect("attach_footprint must succeed");
    assert!(attach_step.commands.is_empty());
    assert_eq!(state.active_tool_id(), Some(MOVE_TOOL_ID));
    assert!(state.active_tool().unwrap().operation_in_progress());

    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(30.0, 30.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let place_r1_step = state.on_input(
        &Input::PointerDown {
            point: Point::mm(30.0, 30.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(place_r1_step.commands.len(), 1);
    apply_step_commands(&reg, &mut engine, &place_r1_step);
    assert_eq!(
        engine.board().unwrap().footprint("R1").unwrap().pos,
        Point::mm(30.0, 30.0)
    );
    let unplaced_after_r1 = reg.invoke(&mut engine, "place.unplaced", Params::new());
    assert!(
        !unplaced_after_r1.text.contains("R1") && !unplaced_after_r1.text.contains("R2"),
        "neither R1 nor R2 should remain unplaced:\n{}",
        unplaced_after_r1.text
    );

    // 4. Headless no-pointer placement via x/y parameters on an unplaced component.
    let add_r3 = reg.invoke(
        &mut engine,
        "object.add",
        Params::new()
            .text("kind", "footprint")
            .text("props", "Reference=R3 Position=110mm 20mm"),
    );
    assert!(!add_r3.is_error, "add R3: {}", add_r3.text);
    let pick_r3 = reg.invoke(
        &mut engine,
        "place.pick",
        Params::new()
            .text("reference", "R3")
            .text("x", "50")
            .text("y", "50"),
    );
    assert!(!pick_r3.is_error, "place.pick R3 with x/y: {}", pick_r3.text);
    assert_eq!(
        engine.board().unwrap().footprint("R3").unwrap().pos,
        Point::mm(50.0, 50.0)
    );
}

// req: REQ_BRD_087
#[test]
fn req_brd_087_component_found_by_reference_and_moved_to_cursor() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 80.0)
        .smd2("U1", 20.0, 20.0)
        .smd2("R1", 30.0, 30.0)
        .build();
    let reg = registry();
    engine.set_dispatch(Arc::new(registry()));

    // Set board cursor position to (45, 25), then invoke place.find U1.
    reg.view().set_board_cursor(Some(Point::mm(45.0, 25.0)));
    let find_u1 = reg.invoke(&mut engine, "place.find", Params::new().text("reference", "U1"));
    assert!(!find_u1.is_error, "place.find U1: {}", find_u1.text);

    let mut state = EditorState::new();
    let snap = engine.snapshot().unwrap();
    let attach_step = consume_place_attach(&reg, &mut state, &snap)
        .expect("place.find U1 must queue an attach request")
        .expect("attach_footprint must succeed");
    assert!(attach_step.commands.is_empty());
    assert_eq!(state.active_tool_id(), Some(MOVE_TOOL_ID));
    assert!(state.active_tool().unwrap().operation_in_progress());

    // Confirm placement at the cursor position (45, 25).
    let step = state.on_input(&Input::Point(Point::mm(45.0, 25.0)), &snap);
    assert_eq!(step.commands.len(), 1);
    apply_step_commands(&reg, &mut engine, &step);
    assert_eq!(
        engine.board().unwrap().footprint("U1").unwrap().pos,
        Point::mm(45.0, 25.0)
    );

    // No-pointer invocation with explicit position parameter.
    let find_r1 = reg.invoke(
        &mut engine,
        "place.find",
        Params::new()
            .text("reference", "R1")
            .text("x", "60")
            .text("y", "35"),
    );
    assert!(!find_r1.is_error, "place.find R1 with x/y: {}", find_r1.text);
    assert_eq!(
        engine.board().unwrap().footprint("R1").unwrap().pos,
        Point::mm(60.0, 35.0)
    );
}

#[test]
fn unknown_reference_reported() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 80.0)
        .smd2("U1", 20.0, 20.0)
        .build();
    let reg = registry();

    let r_pick = reg.invoke(&mut engine, "place.pick", Params::new().text("reference", "NOPE"));
    assert!(r_pick.is_error, "expected error for unknown ref in place.pick");
    assert!(
        r_pick.text.contains("NOPE"),
        "error should name NOPE: {}",
        r_pick.text
    );
    assert!(
        reg.view().status_message().is_some_and(|m| m.contains("NOPE")),
        "status bar must report unknown reference (UIG-115)"
    );

    let r_find = reg.invoke(&mut engine, "place.find", Params::new().text("reference", "NOPE2"));
    assert!(r_find.is_error, "expected error for unknown ref in place.find");
    assert!(
        r_find.text.contains("NOPE2"),
        "error should name NOPE2: {}",
        r_find.text
    );
    assert!(
        reg.view().status_message().is_some_and(|m| m.contains("NOPE2")),
        "status bar must report unknown reference (UIG-115)"
    );
}

#[test]
fn place_pick_and_find_parity() {
    let dir = TmpDir::new("parity");
    let board_path = dir.0.join("board.kicad_pcb");
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 80.0)
        .smd2("U1", 20.0, 20.0)
        .smd2("R1", 100.0, 20.0)
        .build();
    engine.save(Some(&board_path)).unwrap();

    let reply = parity_reply(&board_path, "place.unplaced", Params::new());
    assert!(reply.contains("R1"), "expected R1 in parity_reply: {reply}");
    parity(
        &board_path,
        "place.pick",
        Params::new()
            .text("reference", "R1")
            .text("x", "35")
            .text("y", "25"),
    );
    parity(
        &board_path,
        "place.find",
        Params::new()
            .text("reference", "U1")
            .text("x", "45")
            .text("y", "35"),
    );
}
