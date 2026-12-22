//! Acceptance tests for wire bond commands, parity, and connectivity (T3.193, REQ_RUL_220).

use std::path::{Path, PathBuf};

use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::units::Nm;
use ticad_model::Reflect;
use ticad_testkit::{parity_outcome, parity_run, saved_bytes, standard_registry};

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "B.Silkscreen") (37 "F.SilkS" user "F.Silkscreen") (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG1")
  (net 2 "SIG2")
  (footprint "Lib:Die" (layer "F.Cu") (uuid "fp-die") (at 50 50)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "DIE" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 0.2 0.2) (layers "F.Cu") (net 1 "SIG1") (uuid "die-pad-1"))
    (pad "2" smd rect (at 1 0) (size 0.2 0.2) (layers "F.Cu") (net 2 "SIG2") (uuid "die-pad-2")))
  (footprint "Lib:Finger" (layer "F.Cu") (uuid "fp-finger") (at 60 50)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "FINGER" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "SIG1") (uuid "finger-pad-1"))
    (pad "2" smd rect (at 1 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "SIG2") (uuid "finger-pad-2")))
)
"#;

struct Scratch {
    dir: PathBuf,
    board: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_t3193_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let board = dir.join("board.kicad_pcb");
        std::fs::write(&board, PCB).unwrap();
        Self { dir, board }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open(p: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(p).unwrap();
    e
}

fn run_ok(e: &mut Engine, id: &str, params: Params) -> String {
    let reg = registry();
    let r = reg.invoke(e, id, params);
    assert!(!r.is_error, "{id} failed: {}", r.text);
    r.text
}

// req: REQ_RUL_220
#[test]
fn req_rul_220_wire_bond_joins_die_pad_to_bond_finger_with_diameter_material_loop_profile_and_net() {
    let sc = Scratch::new("joins");
    let mut e = open(&sc.board);

    run_ok(
        &mut e,
        "place.wire_bond",
        Params::new()
            .text("die_pad", "die-pad-1")
            .text("finger_pad", "finger-pad-1")
            .text("diameter", "0.025mm")
            .text("material", "gold")
            .text("loop", "standard:0.15mm"),
    );

    let b = e.board().unwrap();
    assert_eq!(b.wire_bonds.len(), 1);
    let wb = b.wire_bonds.iter().next().unwrap().clone();
    let uuid = wb.uuid.clone();

    assert_eq!(wb.get("Die_Pad").unwrap(), ticad_model::Value::Str("die-pad-1".into()));
    assert_eq!(wb.get("Finger_Pad").unwrap(), ticad_model::Value::Str("finger-pad-1".into()));
    assert_eq!(wb.get("Diameter").unwrap(), ticad_model::Value::Length(25_000 as Nm));
    assert_eq!(wb.get("Material").unwrap(), ticad_model::Value::Str("gold".into()));
    assert_eq!(wb.get("Loop_Kind").unwrap(), ticad_model::Value::Str("standard".into()));
    assert_eq!(wb.get("Loop_Height").unwrap(), ticad_model::Value::Length(150_000 as Nm));
    assert_eq!(wb.get("Net").unwrap(), ticad_model::Value::Net(b.net("SIG1").unwrap()));

    // Save and reload: must round-trip identically and re-saving must be byte-identical.
    let saved1 = sc.dir.join("saved1.kicad_pcb");
    e.save(Some(&saved1)).unwrap();
    let bytes1 = std::fs::read(&saved1).unwrap();

    let mut e2 = open(&saved1);
    let b2 = e2.board().unwrap();
    assert_eq!(b2.wire_bonds.len(), 1);
    let wb2 = b2.wire_bonds.by_uuid(&uuid).and_then(|id| b2.wire_bonds.get(id)).unwrap();
    assert_eq!(&wb, wb2);

    let saved2 = sc.dir.join("saved2.kicad_pcb");
    e2.save(Some(&saved2)).unwrap();
    let bytes2 = std::fs::read(&saved2).unwrap();
    assert_eq!(bytes1, bytes2, "save-reload-save should be byte-identical");
}

// req: REQ_RUL_220
#[test]
fn req_rul_220_place_edit_and_delete_by_command_each_one_undo_step() {
    let sc = Scratch::new("parity");

    // 1. place.wire_bond parity across registry, tl, MCP (1 undo step).
    let out_place = parity_outcome(
        &sc.board,
        "place.wire_bond",
        Params::new()
            .text("die_pad", "die-pad-1")
            .text("finger_pad", "finger-pad-1")
            .text("diameter", "0.025mm")
            .text("material", "gold")
            .text("loop", "standard:0.15mm"),
    );
    assert_eq!(out_place.steps, 1);

    // Save placed board to test edit.wire_bond and object.remove parity.
    let placed_path = sc.dir.join("placed.kicad_pcb");
    std::fs::write(&placed_path, &out_place.bytes).unwrap();
    let wb_uuid = open(&placed_path).board().unwrap().wire_bonds.iter().next().unwrap().uuid.clone();

    // 2. edit.wire_bond parity across registry, tl, MCP (1 undo step).
    let out_edit = parity_outcome(
        &placed_path,
        "edit.wire_bond",
        Params::new()
            .text("uuid", &wb_uuid)
            .text("diameter", "0.035mm")
            .text("material", "copper")
            .text("loop", "low:0.1mm"),
    );
    assert_eq!(out_edit.steps, 1);

    // 3. object.remove parity across registry, tl, MCP (1 undo step).
    let out_del = parity_outcome(
        &placed_path,
        "object.remove",
        Params::new().text("target", &wb_uuid),
    );
    assert_eq!(out_del.steps, 1);

    let after_del = sc.dir.join("after_del.kicad_pcb");
    std::fs::write(&after_del, &out_del.bytes).unwrap();
    assert!(open(&after_del).board().unwrap().wire_bonds.is_empty());

    // 4. place.wire_bonds_auto parity across registry, tl, MCP (1 undo step).
    let out_auto = parity_run(
        &standard_registry,
        &sc.board,
        &[],
        "place.wire_bonds_auto",
        Params::new().text("die_ref", "U1"),
        |_, _| "place.wire_bonds_auto U1".into(),
    );
    assert_eq!(out_auto.steps, 1);
    let auto_path = sc.dir.join("auto.kicad_pcb");
    std::fs::write(&auto_path, &out_auto.bytes).unwrap();
    let mut auto_e = open(&auto_path);
    assert_eq!(auto_e.board().unwrap().wire_bonds.len(), 2, "auto should bond both die pads of U1");
    let _ = saved_bytes(&mut auto_e);
}

#[test]
fn wire_bond_connects_its_pads_in_connectivity() {
    let sc = Scratch::new("conn");
    let mut e = open(&sc.board);

    let conn0 = e.connectivity().unwrap();
    assert_eq!(conn0.ratsnest.len(), 2, "SIG1 and SIG2 should each have 1 unrouted ratsnest edge");

    run_ok(
        &mut e,
        "place.wire_bond",
        Params::new().text("die_pad", "die-pad-1").text("finger_pad", "finger-pad-1"),
    );

    let conn1 = e.connectivity().unwrap();
    assert_eq!(conn1.ratsnest.len(), 1, "bonding SIG1 should drop unrouted count from 2 to 1");
    assert_eq!(e.board().unwrap().net_name(conn1.ratsnest[0].net), "SIG2");
}
