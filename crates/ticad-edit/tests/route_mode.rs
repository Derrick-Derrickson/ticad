use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::keymap::KeySequence;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{ConflictMode, Engine};

struct TempBoard(PathBuf);

impl Drop for TempBoard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_board() -> TempBoard {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ticad_route_mode_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join("board.kicad_pcb");
    let src = r#"(kicad_pcb (version 20240108) (generator "ticad")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (footprint "Test:R" (layer "F.Cu") (at 0 0) (uuid "fp1")
    (property "Reference" "U1" (at 0 0 0) (layer "F.SilkS") (uuid "ref1"))
    (pad "1" thru_hole circle (at 0 0) (size 1.2 1.2) (drill 0.6) (layers "*.Cu") (net 1 "A") (uuid "p1"))
    (pad "2" thru_hole circle (at 20 0) (size 1.2 1.2) (drill 0.6) (layers "*.Cu") (net 1 "A") (uuid "p2"))
  )
  (footprint "Test:R" (layer "F.Cu") (at 6 0) (uuid "fp2")
    (property "Reference" "U2" (at 0 0 0) (layer "F.SilkS") (uuid "ref2"))
    (pad "1" thru_hole circle (at 0 0) (size 1.2 1.2) (drill 0.6) (layers "*.Cu") (net 2 "B") (uuid "p3"))
  )
)
"#;
    fs::write(&p, src).unwrap();
    TempBoard(dir)
}

#[test]
fn route_mode_and_next_mode_cycle_and_keep_pending_segments() {
    let dir = make_board();
    let board_path = dir.0.join("board.kicad_pcb");
    let reg: Registry = registry();
    let mut eng = Engine::new();
    eng.open(&board_path).unwrap();

    // Verify shortcut binding on route.next_mode.
    let next_spec = reg.get("route.next_mode").expect("route.next_mode registered");
    assert!(!next_spec.bindings.is_empty(), "route.next_mode must have a shortcut binding");
    let _ = KeySequence::parse(&next_spec.bindings[0]).expect("valid shortcut sequence");

    eng.set_dispatch(Arc::new(reg));

    // Begin a route and place a legal segment.
    let r = eng.invoke("route.begin", Params::new().text("from", "U1.1"));
    assert!(!r.is_error, "{}", r.text);
    let r = eng.invoke(
        "route.to",
        Params::new()
            .with("x", Value::Length(0))
            .with("y", Value::Length(3_000_000)),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(eng.route.as_ref().unwrap().tracks.len(), 1);

    // Default is reject; cycling goes reject -> stop -> ignore -> walkaround -> shove -> reject.
    for expected in [
        ConflictMode::Stop,
        ConflictMode::Ignore,
        ConflictMode::Walkaround,
        ConflictMode::Shove,
        ConflictMode::Reject,
    ] {
        let rep = eng.invoke("route.next_mode", Params::new());
        assert!(!rep.is_error, "{}", rep.text);
        assert_eq!(eng.route_settings.conflict_mode, expected);
        assert_eq!(eng.route.as_ref().unwrap().settings.conflict_mode, expected);
        assert_eq!(eng.route.as_ref().unwrap().tracks.len(), 1);
    }

    // Set explicit mode via route.mode.
    let rep = eng.invoke("route.mode", Params::new().text("mode", "ignore"));
    assert!(!rep.is_error, "{}", rep.text);
    assert_eq!(eng.route_settings.conflict_mode, ConflictMode::Ignore);
    assert_eq!(eng.route.as_ref().unwrap().settings.conflict_mode, ConflictMode::Ignore);

    // Report mode when omitted.
    let rep = eng.invoke("route.mode", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert!(rep.text.contains("ignore"), "unexpected reply: {}", rep.text);

    // Invalid mode returns error without changing mode.
    let rep = eng.invoke("route.mode", Params::new().text("mode", "bogus"));
    assert!(rep.is_error);
    assert_eq!(eng.route_settings.conflict_mode, ConflictMode::Ignore);

    // Parity across registry, tl, and MCP.
    let p_mode = ticad_testkit::parity_reply(&board_path, "route.mode", Params::new().text("mode", "stop"));
    assert!(p_mode.contains("stop"), "{p_mode}");
    let p_next = ticad_testkit::parity_reply(&board_path, "route.next_mode", Params::new());
    assert!(p_next.contains("stop"), "{p_next}");
}

#[test]
fn route_toggle_posture_switches_active_route_and_parity() {
    let dir = make_board();
    let board_path = dir.0.join("board.kicad_pcb");
    let reg: Registry = registry();
    let mut eng = Engine::new();
    eng.open(&board_path).unwrap();

    let spec = reg.get("route.toggle_posture").expect("route.toggle_posture registered");
    assert!(!spec.bindings.is_empty(), "route.toggle_posture must have a shortcut binding");
    let _ = KeySequence::parse(&spec.bindings[0]).expect("valid shortcut sequence");

    eng.set_dispatch(Arc::new(reg));

    // Without an active route, toggling is a no-op that preserves Auto inference.
    let rep_idle = eng.invoke("route.toggle_posture", Params::new());
    assert!(!rep_idle.is_error, "{}", rep_idle.text);
    assert!(rep_idle.text.contains("auto"), "{}", rep_idle.text);
    assert_eq!(eng.route_settings.posture, ticad_engine::Posture::Auto);

    let r = eng.invoke("route.begin", Params::new().text("from", "U1.1"));
    assert!(!r.is_error, "{}", r.text);

    // Default effective posture is diagonal-first; toggling switches to straight-first.
    let rep1 = eng.invoke("route.toggle_posture", Params::new());
    assert!(!rep1.is_error, "{}", rep1.text);
    assert!(rep1.text.contains("straight_first"), "{}", rep1.text);
    assert_eq!(
        eng.route.as_ref().unwrap().effective_posture(),
        ticad_engine::Posture::StraightFirst
    );

    // Toggling again switches back to diagonal-first.
    let rep2 = eng.invoke("route.toggle_posture", Params::new());
    assert!(!rep2.is_error, "{}", rep2.text);
    assert!(rep2.text.contains("diagonal_first"), "{}", rep2.text);
    assert_eq!(
        eng.route.as_ref().unwrap().effective_posture(),
        ticad_engine::Posture::DiagonalFirst
    );

    // Parity across registry, tl, and MCP (no active route: reports current posture without mutating).
    let p = ticad_testkit::parity_reply(&board_path, "route.toggle_posture", Params::new());
    assert!(p.contains("auto"), "{p}");
}

#[test]
fn route_toggle_posture_clears_after_route_to() {
    let dir = make_board();
    let board_path = dir.0.join("board.kicad_pcb");
    let reg: Registry = registry();
    let mut eng = Engine::new();
    eng.open(&board_path).unwrap();
    eng.set_dispatch(Arc::new(reg));

    let r = eng.invoke("route.begin", Params::new().text("from", "U1.1"));
    assert!(!r.is_error, "{}", r.text);

    let rep = eng.invoke("route.toggle_posture", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert!(eng.route.as_ref().unwrap().has_manual_posture());
    assert_eq!(
        eng.route.as_ref().unwrap().effective_posture(),
        ticad_engine::Posture::StraightFirst
    );

    let r_to = eng.invoke(
        "route.to",
        Params::new()
            .with("x", Value::Length(0))
            .with("y", Value::Length(3_000_000)),
    );
    assert!(!r_to.is_error, "{}", r_to.text);

    let route = eng.route.as_mut().unwrap();
    assert!(!route.has_manual_posture(), "manual posture toggle must clear after route.to fixed point");
    assert_eq!(route.effective_posture(), ticad_engine::Posture::DiagonalFirst);

    // Confirm Auto inference is active from the new fixed point.
    route.record_cursor(ticad_model::Point::new(2_000_000, 3_000_000));
    route.record_cursor(ticad_model::Point::new(5_000_000, 3_000_000));
    assert_eq!(route.effective_posture(), ticad_engine::Posture::StraightFirst);
}
