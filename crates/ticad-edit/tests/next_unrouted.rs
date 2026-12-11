//! Acceptance tests for `inspect.next_unrouted` and `inspect.prev_unrouted` (T2.153, REQ_UI_105).

use std::path::{Path, PathBuf};
use ticad_conn::ratsnest;
use ticad_edit::next_unrouted::{sorted_unrouted_connections, UnroutedConnection};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::Point;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_test_{prefix}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn copy_corpus_board(&self, rel: &str) -> PathBuf {
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards")
            .join(rel);
        let dst = self.0.join(src.file_name().unwrap());
        std::fs::copy(&src, &dst).unwrap();
        dst
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_board_copy(tmp: &TempDir, rel: &str) -> (Engine, Registry) {
    let path = tmp.copy_corpus_board(rel);
    let mut engine = Engine::new();
    engine.open(&path).unwrap();
    let reg = ticad_edit::commands::registry();
    (engine, reg)
}

fn midpoint(a: Point, b: Point) -> Point {
    Point::new(
        ((a.x as i128 + b.x as i128) / 2) as i64,
        ((a.y as i128 + b.y as i128) / 2) as i64,
    )
}

fn expected_connections(engine: &mut Engine) -> Vec<UnroutedConnection> {
    let snap = engine.snapshot().unwrap();
    let edges = ratsnest(&snap.board);
    sorted_unrouted_connections(&snap.board, &edges)
}

fn open_board_with_unrouted(tmp: &TempDir) -> (Engine, Registry) {
    let (mut engine, reg) = open_board_copy(tmp, "pic_programmer/pic_programmer.kicad_pcb");
    if expected_connections(&mut engine).len() < 2 {
        let r = reg.invoke(
            &mut engine,
            "place.move",
            Params::new()
                .text("reference", "U1")
                .text("x", "500")
                .text("y", "500"),
        );
        assert!(!r.is_error, "place.move U1 failed: {}", r.text);
    }
    (engine, reg)
}

// req: REQ_UI_105
#[test]
fn req_ui_105_next_unrouted_moves_view() {
    let tmp = TempDir::new("next_unrouted");
    let (mut engine, reg) = open_board_with_unrouted(&tmp);
    let expected = expected_connections(&mut engine);
    assert!(
        expected.len() >= 2,
        "expected corpus board to have at least 2 unrouted connections, got {}",
        expected.len()
    );

    let initial_rev = engine.s_mut().unwrap().rev();
    let mut visited = Vec::with_capacity(expected.len());

    for (idx, exp) in expected.iter().enumerate() {
        let reply = reg.invoke(&mut engine, "inspect.next_unrouted", Params::new());
        assert!(
            !reply.is_error,
            "inspect.next_unrouted failed at step {idx}: {}",
            reply.text
        );
        assert_eq!(
            engine.s_mut().unwrap().rev(),
            initial_rev,
            "inspect.next_unrouted must be read-only"
        );

        let view = reg.view().state();
        let (viewport, _) = reg.view().context();
        let exp_mid = midpoint(exp.start, exp.end);
        assert_eq!(
            view.center, exp_mid,
            "step {idx}: view center should be at connection midpoint"
        );

        let visible = view.visible_board_bounds(viewport);
        assert!(
            visible.contains(exp.start) && visible.contains(exp.end),
            "step {idx}: both connection ends {:?} and {:?} must be inside visible bounds {:?}",
            exp.start,
            exp.end,
            visible
        );

        let hl = reg
            .next_unrouted()
            .highlighted_ends()
            .expect("two ends must be highlighted");
        assert_eq!(hl.net_name, exp.net_name);
        assert_eq!(hl.start, exp.start);
        assert_eq!(hl.end, exp.end);
        assert!(
            hl.start_uuid.is_some() && hl.end_uuid.is_some(),
            "both ends should resolve to item UUIDs"
        );

        visited.push((hl.net_name, hl.start, hl.end));
    }

    // Every unrouted connection visited once, in order.
    let expected_keys: Vec<_> = expected
        .iter()
        .map(|c| (c.net_name.clone(), c.start, c.end))
        .collect();
    assert_eq!(visited, expected_keys);

    // Calling next_unrouted once more wraps back to the first connection.
    let wrap_reply = reg.invoke(&mut engine, "inspect.next_unrouted", Params::new());
    assert!(!wrap_reply.is_error, "{}", wrap_reply.text);
    let hl_wrap = reg.next_unrouted().highlighted_ends().unwrap();
    assert_eq!(
        (hl_wrap.net_name, hl_wrap.start, hl_wrap.end),
        expected_keys[0],
        "next_unrouted must wrap to index 0"
    );

    // Calling prev_unrouted from index 0 wraps back to the last connection.
    let prev_reply = reg.invoke(&mut engine, "inspect.prev_unrouted", Params::new());
    assert!(!prev_reply.is_error, "{}", prev_reply.text);
    let hl_prev = reg.next_unrouted().highlighted_ends().unwrap();
    assert_eq!(
        (hl_prev.net_name, hl_prev.start, hl_prev.end),
        expected_keys[expected_keys.len() - 1],
        "prev_unrouted must wrap to last index"
    );
}

#[test]
fn order_stable_across_unrelated_commits() {
    let tmp = TempDir::new("next_unrouted_stable");
    let (mut engine, reg) = open_board_with_unrouted(&tmp);
    let before = expected_connections(&mut engine);
    assert!(before.len() >= 2);

    // Visit first connection.
    let r0 = reg.invoke(&mut engine, "inspect.next_unrouted", Params::new());
    assert!(!r0.is_error, "{}", r0.text);

    // Make an unrelated commit (add a silkscreen graphic line that touches no copper/net).
    let r_add = reg.invoke(
        &mut engine,
        "object.add",
        Params::new()
            .text("kind", "graphic")
            .text("props", "Layer=F.SilkS Width=0.2mm"),
    );
    assert!(!r_add.is_error, "unrelated commit failed: {}", r_add.text);

    let after = expected_connections(&mut engine);
    let keys = |list: &[UnroutedConnection]| -> Vec<(String, Point, Point)> {
        list.iter()
            .map(|c| (c.net_name.clone(), c.start, c.end))
            .collect()
    };
    assert_eq!(
        keys(&before),
        keys(&after),
        "order must be stable across commits that do not touch unrouted connections"
    );

    // Next step advances to index 1.
    let r1 = reg.invoke(&mut engine, "inspect.next_unrouted", Params::new());
    assert!(!r1.is_error, "{}", r1.text);
    let hl = reg.next_unrouted().highlighted_ends().unwrap();
    assert_eq!(
        (hl.net_name, hl.start, hl.end),
        (after[1].net_name.clone(), after[1].start, after[1].end)
    );
}

#[test]
fn handles_board_with_no_unrouted_connections() {
    let tmp = TempDir::new("next_unrouted_empty");
    let (mut engine, reg) = open_board_copy(&tmp, "pic_programmer/pic_programmer.kicad_pcb");
    if !expected_connections(&mut engine).is_empty() {
        // pic_programmer might have unrouted connections; skip empty check on it if so,
        // and instead create a fresh empty board.
        let mut empty_engine = Engine::new();
        let empty_path = tmp.0.join("empty.kicad_pcb");
        empty_engine.new_board(&empty_path, 2, &[], None).unwrap();
        let r = reg.invoke(&mut empty_engine, "inspect.next_unrouted", Params::new());
        assert!(!r.is_error, "{}", r.text);
        assert!(reg.next_unrouted().highlighted_ends().is_none());
        let rp = reg.invoke(&mut empty_engine, "inspect.prev_unrouted", Params::new());
        assert!(!rp.is_error, "{}", rp.text);
        assert!(reg.next_unrouted().highlighted_ends().is_none());
        return;
    }

    let r = reg.invoke(&mut engine, "inspect.next_unrouted", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert!(reg.next_unrouted().highlighted_ends().is_none());
}
