//! The `stack.impedance_*` commands (T3.109, REQ_BRD_038, REQ_BRD_039), run through the registry.

use std::path::PathBuf;

use ticad_edit::commands::stack_impedance::{register_with_cache, SharedCache};
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;

/// A board file in its own temp directory, removed on drop.
struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("ticad-edit-impedance-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Four copper layers with planes on In1 and In2.
        let pcb = "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" power) (6 \"In2.Cu\" power) (2 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n  (net 0 \"\")\n)\n";
        std::fs::write(dir.join("board.kicad_pcb"), pcb).unwrap();
        Project(dir)
    }

    fn open(&self) -> Engine {
        let mut e = Engine::new();
        e.open(&self.0.join("board.kicad_pcb")).unwrap();
        e
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn params(pairs: &[(&str, &str)]) -> Params {
    pairs.iter().fold(Params::new(), |p, (k, v)| p.text(k, v))
}

fn ok(r: &Registry, e: &mut Engine, id: &str, pairs: &[(&str, &str)]) -> String {
    let reply = r.invoke(e, id, params(pairs));
    assert!(!reply.is_error, "{id}: {}", reply.text);
    reply.text
}

/// The refusal text; a refused command leaves the profiles alone.
fn refused(r: &Registry, e: &mut Engine, id: &str, pairs: &[(&str, &str)]) -> String {
    let before = e.board().unwrap().stack.impedance_profiles.clone();
    let reply = r.invoke(e, id, params(pairs));
    assert!(reply.is_error, "{id} {pairs:?}: {}", reply.text);
    assert_eq!(e.board().unwrap().stack.impedance_profiles, before, "{id} {pairs:?}");
    reply.text
}

fn add_se50(r: &Registry, e: &mut Engine) {
    ok(r, e, "stack.impedance_add", &[("name", "SE50"), ("target", "50"), ("layers", "F.Cu,B.Cu"), ("structure", "microstrip")]);
}

fn names(e: &Engine) -> Vec<String> {
    e.board().unwrap().stack.impedance_profiles.iter().map(|p| p.name.clone()).collect()
}

// req: REQ_BRD_038
#[test]
fn req_brd_038_impedance_commands_define_edit_list_and_remove_profiles() {
    let project = Project::new("define");
    let mut e = project.open();
    let r = ticad_edit::commands::registry();
    assert_eq!(ok(&r, &mut e, "stack.impedance_list", &[]), "no impedance profiles");

    add_se50(&r, &mut e);
    ok(&r, &mut e, "stack.impedance_add", &[("name", "D90"), ("target", "90"), ("kind", "differential"), ("tolerance", "5"), ("layers", "L1"), ("structure", "microstrip"), ("gap", "0.15")]);
    assert_eq!(
        ok(&r, &mut e, "stack.impedance_list", &[]),
        "SE50: single_ended, 50 ohm +/- 10%\n  F.Cu: microstrip, above auto, below auto\n  B.Cu: microstrip, above auto, below auto\n\
         D90: differential, 90 ohm +/- 5%\n  F.Cu: microstrip, above auto, below auto, gap 0.15 mm"
    );

    // Per-layer settings: a new layer with its own reference layers, then back to the default.
    ok(&r, &mut e, "stack.impedance_edit", &[("name", "SE50"), ("layers", "In1.Cu"), ("structure", "stripline"), ("above", "F.Cu"), ("below", "B.Cu")]);
    assert!(ok(&r, &mut e, "stack.impedance_list", &[]).contains("  In1.Cu: stripline, above F.Cu, below B.Cu"));
    ok(&r, &mut e, "stack.impedance_edit", &[("name", "SE50"), ("layers", "In1.Cu"), ("above", "auto"), ("below", "none")]);
    assert!(ok(&r, &mut e, "stack.impedance_list", &[]).contains("  In1.Cu: stripline, above auto, below none"));
    ok(&r, &mut e, "stack.impedance_edit", &[("name", "SE50"), ("layers", "In1.Cu,B.Cu"), ("remove_layers", "true")]);
    assert_eq!(e.board().unwrap().stack.impedance_profiles[0].layers.len(), 1);

    assert!(refused(&r, &mut e, "stack.impedance_add", &[("name", "SE50"), ("target", "50")]).contains("exists"));
    assert!(refused(&r, &mut e, "stack.impedance_add", &[("name", "X"), ("target", "50"), ("structure", "microstrip")]).contains("layers"));
    assert!(refused(&r, &mut e, "stack.impedance_add", &[("name", "X"), ("target", "50"), ("layers", "F.Mask"), ("structure", "microstrip")]).contains("copper layer"));
    assert!(refused(&r, &mut e, "stack.impedance_add", &[("name", "X"), ("target", "50"), ("layers", "F.Cu"), ("structure", "waveguide")]).contains("structure"));
    assert!(refused(&r, &mut e, "stack.impedance_edit", &[("name", "SE50"), ("layers", "F.Cu")]).contains("remove_layers"));
    assert!(refused(&r, &mut e, "stack.impedance_edit", &[("name", "SE50"), ("target", "60"), ("structure", "stripline")]).contains("layers"));
    assert!(refused(&r, &mut e, "stack.impedance_edit", &[("name", "SE50"), ("layers", "F.Cu"), ("remove_layers", "true"), ("structure", "stripline")]).contains("no layer settings"));
    assert!(refused(&r, &mut e, "stack.impedance_edit", &[("name", "NOPE"), ("target", "60")]).contains("NOPE"));
    assert!(refused(&r, &mut e, "stack.impedance_remove", &[("name", "NOPE")]).contains("NOPE"));

    // The profiles are in the saved board.
    ok(&r, &mut e, "board.save", &[]);
    let saved = e.board().unwrap().stack.impedance_profiles.clone();
    assert_eq!(project.open().board().unwrap().stack.impedance_profiles, saved);

    ok(&r, &mut e, "stack.impedance_remove", &[("name", "D90")]);
    assert_eq!(names(&e), ["SE50"]);
}

// req: REQ_BRD_038
#[test]
fn req_brd_038_each_impedance_edit_is_one_undo_step() {
    let project = Project::new("undo");
    let mut e = project.open();
    let r = ticad_edit::commands::registry();
    let profiles = |e: &Engine| e.board().unwrap().stack.impedance_profiles.clone();
    let steps: [(&str, &[(&str, &str)]); 3] = [
        ("stack.impedance_add", &[("name", "SE50"), ("target", "50"), ("layers", "F.Cu"), ("structure", "microstrip")]),
        ("stack.impedance_edit", &[("name", "SE50"), ("rename", "CLK"), ("target", "55")]),
        ("stack.impedance_remove", &[("name", "CLK")]),
    ];
    let mut states = vec![profiles(&e)];
    for (id, pairs) in steps {
        ok(&r, &mut e, id, pairs);
        states.push(profiles(&e));
        assert_ne!(states[states.len() - 1], states[states.len() - 2], "{id}");
    }
    for want in states.iter().rev().skip(1) {
        assert_eq!(e.undo().unwrap(), "undone");
        assert_eq!(&profiles(&e), want);
    }
    for want in states.iter().skip(1) {
        assert_eq!(e.redo().unwrap(), "redone");
        assert_eq!(&profiles(&e), want);
    }
}

// req: REQ_BRD_039
#[test]
fn req_brd_039_solve_command_tables_every_layer_from_the_cache() {
    let project = Project::new("solve");
    let mut e = project.open();
    let cache = SharedCache::default();
    let mut solver = Registry::new();
    register_with_cache(&mut solver, cache.clone()).unwrap();
    add_se50(&solver, &mut e);
    let solved = || cache.lock().unwrap().solved();

    let table = ok(&solver, &mut e, "stack.impedance_solve", &[("name", "SE50")]);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), 5, "{table}");
    assert_eq!(lines[0], "SE50: single_ended, 50 ohm +/- 10%");
    for (line, layer, plane) in [(lines[1], "F.Cu", "below In1.Cu"), (lines[4], "B.Cu", "above In2.Cu")] {
        assert!(line.starts_with(&format!("  {layer}: microstrip, width ")) && line.contains(" mm, 50.00 ohm, ") && line.contains(plane), "{line}");
    }
    for (line, layer) in [(lines[2], "In1.Cu"), (lines[3], "In2.Cu")] {
        assert_eq!(line, format!("  {layer}: no solution: no structure set for this layer"));
    }
    assert_eq!(solved(), 4);
    assert_eq!(ok(&solver, &mut e, "stack.impedance_solve", &[("name", "SE50")]), table);
    assert_eq!(solved(), 4, "an unchanged stack is not solved again");

    // A stack edit recomputes, and undoing it gives the first table again.
    let r = ticad_edit::commands::registry();
    let reply = r.invoke(&mut e, "stack.fit_thickness", Params::new().with("target", Value::Length(2_400_000)));
    assert!(!reply.is_error, "{}", reply.text);
    let thicker = ok(&solver, &mut e, "stack.impedance_solve", &[("name", "SE50")]);
    assert_ne!(thicker, table);
    assert_eq!(solved(), 8);
    e.undo().unwrap();
    assert_eq!(ok(&solver, &mut e, "stack.impedance_solve", &[("name", "SE50")]), table);

    // A layer whose structure does not apply is reported with the reason.
    ok(&solver, &mut e, "stack.impedance_edit", &[("name", "SE50"), ("layers", "F.Cu"), ("structure", "stripline")]);
    let table = ok(&solver, &mut e, "stack.impedance_solve", &[("name", "SE50")]);
    assert!(table.contains("  F.Cu: no solution: no structure applies: the layer lacks a reference plane it needs"), "{table}");

    assert!(refused(&solver, &mut e, "stack.impedance_solve", &[("name", "NOPE")]).contains("NOPE"));
}
