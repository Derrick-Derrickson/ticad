//! Forced-kill (`SIGKILL`) crash-recovery integration tests (T2.582, REQ_UI_180, REQ_UI_181).
//!
//! Every child process is spawned and killed strictly by `Child` handle via [`ticad_testkit::kill`].
//! No process is ever killed by name or pattern, and all temp directories are cleaned up on drop.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ticad_edit::tool_state::{decode_tool_state, ToolState};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_project::{board_hash, Journal, RecordPayload};
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::kill::{pick_free_port, ActionKind, KillChild, SeededRng};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad_kill_recovery_{prefix}_{}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ticad_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ticad"))
}

fn build_routable_board(dir: &Path) -> (PathBuf, Vec<u8>) {
    let board_path = dir.join("board.kicad_pcb");
    let mut e = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 60.0)
        .smd2("R1", 10.0, 20.0)
        .smd2("R2", 50.0, 20.0)
        .smd2("R3", 10.0, 40.0)
        .smd2("R4", 50.0, 40.0)
        .net("SIG1", &[("R1", "2"), ("R2", "1")])
        .net("SIG2", &[("R3", "2"), ("R4", "1")])
        .net("GND", &[("R1", "1"), ("R3", "1")])
        .zone("GND", &["B.Cu"], Some((2.0, 2.0, 78.0, 58.0)))
        .build();
    e.save(Some(&board_path)).expect("save initial board");
    e.close_clean().expect("close_clean");
    let saved_bytes = fs::read(&board_path).expect("read saved board");
    (board_path, saved_bytes)
}

fn copy_corpus_saturation_board(dir: &Path) -> (PathBuf, Vec<u8>, String, i64, f64, String) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/cm5_minima/CM5_MINIMA_3.kicad_pcb");
    let board_path = dir.join("board.kicad_pcb");
    fs::copy(&src, &board_path).expect("copy corpus board to temp dir");
    let saved_bytes = fs::read(&board_path).expect("read copied corpus board");

    let mut e = Engine::new();
    e.open(&board_path).expect("open copied corpus board");
    let b = e.board().expect("board");
    let move_fp = b
        .footprints
        .iter()
        .find(|f| !f.reference.is_empty())
        .expect("footprint to move");
    let move_ref = move_fp.reference.clone();
    let move_target_x_nm = move_fp.pos.x + 1_000_000;
    let move_target_y_mm = move_fp.pos.y as f64 / 1_000_000.0;

    let mut route_pad = None;
    for fp in &b.footprints {
        if fp.reference == move_ref {
            continue;
        }
        for pad in &fp.pads {
            if pad.net.0 != 0 && !pad.number.is_empty() {
                route_pad = Some(format!("{}.{}", fp.reference, pad.number));
                break;
            }
        }
        if route_pad.is_some() {
            break;
        }
    }
    let pad_spec = route_pad.expect("routable pad on corpus board");
    e.close_clean().expect("close_clean");
    (
        board_path,
        saved_bytes,
        move_ref,
        move_target_x_nm,
        move_target_y_mm,
        pad_spec,
    )
}

fn run_one_seeded_kill(seed: u64, saturate_pool: bool) {
    let dir = TempDir::new(&format!("seed_{seed}"));
    let log_path = dir.path().join("actions.log");
    let bin = ticad_bin();
    let mut rng = SeededRng::new(seed ^ 0x517c_c1b7_2722_0a95);

    if saturate_pool {
        // Use a large corpus board temp copy so zone.fill_all + check.drc genuinely
        // saturate the worker pool while commit + routing + SIGKILL happen.
        let (
            board_path,
            saved_bytes,
            move_ref,
            move_target_x_nm,
            move_target_y_mm,
            pad_spec,
        ) = copy_corpus_saturation_board(dir.path());
        let (mut child, port) =
            KillChild::spawn_serve_ephemeral(&bin, &board_path, &[], log_path)
                .expect("spawn ticad serve on corpus copy");

        let fill_done = Arc::new(AtomicBool::new(false));
        let drc_done = Arc::new(AtomicBool::new(false));
        let stop_sat = Arc::new(AtomicBool::new(false));
        let port_s = port.to_string();
        let spawn_sat = |cmd: &'static str, done: Arc<AtomicBool>| {
            let port_s = port_s.clone();
            let stop_sat = stop_sat.clone();
            std::thread::spawn(move || {
                let mut replies = Vec::new();
                while !stop_sat.load(Ordering::Acquire) {
                    match ticad_dsl::serve::request(&port_s, cmd) {
                        Ok(reply) if !reply.is_empty() => replies.push(reply),
                        _ => break,
                    }
                }
                done.store(true, Ordering::Release);
                replies
            })
        };
        let fill_thread = spawn_sat("zone.fill_all", fill_done.clone());
        let drc_thread = spawn_sat("check.drc", drc_done.clone());
        // Give the background requests a moment to enter the pool.
        std::thread::sleep(Duration::from_millis(25));

        let move_x_mm = move_target_x_nm as f64 / 1_000_000.0;
        let commit_reply = child
            .send_tl_action(
                port,
                ActionKind::Commit,
                "move_fp",
                &format!("place.move {move_ref} x={move_x_mm} y={move_target_y_mm}"),
            )
            .expect("place.move");
        assert!(
            !commit_reply.starts_with("ERR") && !commit_reply.contains("error"),
            "seed {seed}: move failed: {commit_reply}"
        );
        let begin_reply = child
            .send_tl_action(
                port,
                ActionKind::RouteStep,
                "route_begin",
                &format!("route.begin {pad_spec} layer=F.Cu"),
            )
            .expect("route.begin");
        assert!(
            !begin_reply.contains("error"),
            "seed {seed}: route.begin failed: {begin_reply}"
        );
        let mut segs_ok = 0usize;
        for (dx, dy) in [(0.5, 0.0), (0.0, 0.5), (-0.5, 0.0), (0.0, -0.5), (1.0, 0.0), (0.0, 1.0)] {
            let r_reply = child
                .send_tl_action(
                    port,
                    ActionKind::RouteStep,
                    format!("route_to_{segs_ok}"),
                    &format!("route.to dx={dx} dy={dy}"),
                )
                .expect("route.to");
            if !r_reply.contains("error") && !r_reply.contains("REJECT") {
                segs_ok += 1;
                break;
            }
        }

        std::thread::sleep(Duration::from_millis(1_050 + rng.next_range(80)));
        let in_flight_at_kill =
            !fill_done.load(Ordering::Acquire) || !drc_done.load(Ordering::Acquire);
        assert!(
            in_flight_at_kill,
            "seed {seed}: expected zone.fill_all or check.drc to still be in flight at SIGKILL"
        );

        let report = child.kill_now().expect("SIGKILL child");
        stop_sat.store(true, Ordering::Release);
        for fill_reply in fill_thread.join().expect("join fill_thread") {
            assert!(
                !fill_reply.starts_with("ERR")
                    && !fill_reply.contains("error")
                    && !fill_reply.contains("REJECT"),
                "seed {seed}: zone.fill_all failed: {fill_reply}"
            );
        }
        for drc_reply in drc_thread.join().expect("join drc_thread") {
            assert!(
                !drc_reply.starts_with("ERR")
                    && !drc_reply.contains("error")
                    && !drc_reply.contains("REJECT"),
                "seed {seed}: check.drc failed: {drc_reply}"
            );
        }
        assert!(!report.status.success());
        assert_eq!(fs::read(&board_path).expect("read board"), saved_bytes);

        let mut recovered = Engine::new();
        recovered
            .open_with_recovery(&board_path, true)
            .expect("restart with recovery under pool saturation");
        let b = recovered.board().expect("board");
        let fp = b
            .footprints
            .iter()
            .find(|f| f.reference == move_ref)
            .expect("moved footprint present");
        assert_eq!(
            fp.pos.x, move_target_x_nm,
            "seed {seed}: committed move must survive pool saturation + kill"
        );
        if segs_ok > 0 {
            assert!(
                recovered.has_active_route(),
                "seed {seed}: route session was not resumed after pool-saturated kill"
            );
            assert!(
                recovered.active_route_segment_count().unwrap_or(0) >= segs_ok,
                "seed {seed}: resumed route missing fixed segment(s)"
            );
        }
        recovered.close_clean().expect("close_clean");
        return;
    }

    let (board_path, saved_bytes) = build_routable_board(dir.path());
    let (mut child, port) = KillChild::spawn_serve_ephemeral(&bin, &board_path, &[], log_path)
        .expect("spawn ticad serve");

    let commit_reply = child
        .send_tl_action(
            port,
            ActionKind::Commit,
            "move_r3",
            "place.move R3 x=11 y=40",
        )
        .expect("place.move");
    assert!(
        !commit_reply.starts_with("ERR") && !commit_reply.contains("error"),
        "seed {seed}: move failed: {commit_reply}"
    );

    let begin_reply = child
        .send_tl_action(
            port,
            ActionKind::RouteStep,
            "route_begin",
            "route.begin R1.2 layer=F.Cu",
        )
        .expect("route.begin");
    assert!(
        !begin_reply.contains("error"),
        "seed {seed}: route.begin failed: {begin_reply}"
    );

    let waypoints = [(16.0, 20.0), (22.0, 20.0), (28.0, 20.0), (34.0, 20.0)];
    let steps_before_kill = 1 + (rng.next_range(waypoints.len() as u64) as usize);
    let mut expected_segments_on_kill = 0usize;

    // Three kill-timing modes across the 200 seeds:
    // - mode 0: wait > 1.05 s after all steps (verifies the 1 s durability guarantee)
    // - mode 1: kill *during* an in-flight route.to step on a background thread
    // - mode 2: kill between steps within 0..150 ms
    let mode = seed % 3;
    let in_flight_count = if mode == 1 {
        steps_before_kill.saturating_sub(1)
    } else {
        steps_before_kill
    };

    for (idx, (x, y)) in waypoints.iter().take(in_flight_count).enumerate() {
        let reply = child
            .send_tl_action(
                port,
                ActionKind::RouteStep,
                format!("route_to_{idx}"),
                &format!("route.to x={x} y={y}"),
            )
            .expect("route.to");
        if !reply.contains("error") {
            expected_segments_on_kill += 1;
        }
        let gap = rng.next_range(40);
        if gap > 0 {
            std::thread::sleep(Duration::from_millis(gap));
        }
    }

    let in_flight_thread = if mode == 1 {
        let (x, y) = waypoints[steps_before_kill - 1];
        let port_s = port.to_string();
        let h = std::thread::spawn(move || {
            let _ = ticad_dsl::serve::request(&port_s, &format!("route.to x={x} y={y}"));
        });
        std::thread::sleep(Duration::from_millis(rng.next_range(12)));
        Some(h)
    } else if mode == 0 {
        std::thread::sleep(Duration::from_millis(1_050 + rng.next_range(80)));
        None
    } else {
        std::thread::sleep(Duration::from_millis(rng.next_range(150)));
        None
    };

    let report = child.kill_now().expect("SIGKILL child");
    if let Some(h) = in_flight_thread {
        let _ = h.join();
    }
    assert!(
        !report.status.success(),
        "seed {seed}: killed child must not exit with success"
    );

    // 1. Board file on disk must be byte-identical to the last save.
    let disk_bytes = fs::read(&board_path).expect("read board after kill");
    assert_eq!(
        disk_bytes, saved_bytes,
        "seed {seed}: board file on disk was modified without a save!"
    );

    // 2. Every commit and fixed route step logged > 1 s before SIGKILL must be in the journal.
    let older = report.actions_older_than_1s();
    // A kill within the first second can come before the journal exists. That loses nothing
    // older than 1 s; if older actions were logged, the checks below fail on the empty list.
    let records = Journal::read_records(&board_path, board_hash(&saved_bytes))
        .expect("read journal")
        .map(|(_, r)| r)
        .unwrap_or_default();

    let mut journal_commits = 0usize;
    let mut last_route = None;
    for rec in &records {
        match rec {
            RecordPayload::Commit { .. } => journal_commits += 1,
            RecordPayload::WholeBoard { .. } => journal_commits += 1,
            RecordPayload::ToolState { tool, steps, .. } => {
                if tool.is_empty() && steps.is_empty() {
                    last_route = None;
                } else if let Ok(Some(ToolState::Route(rs))) = decode_tool_state(tool, steps) {
                    last_route = Some(*rs);
                }
            }
        }
    }

    let older_commits = older
        .iter()
        .filter(|a| a.kind == ActionKind::Commit && a.label == "move_r3")
        .count();
    if older_commits > 0 {
        assert!(
            journal_commits >= 1,
            "seed {seed}: commit logged >1s before kill missing from journal"
        );
    }

    let older_route_steps = older
        .iter()
        .filter(|a| a.kind == ActionKind::RouteStep && a.label.starts_with("route_to_"))
        .count();
    if older_route_steps > 0 {
        let rs = last_route.as_ref().unwrap_or_else(|| {
            panic!("seed {seed}: route state logged >1s before kill missing from journal")
        });
        assert!(
            rs.segments.len() >= older_route_steps.min(expected_segments_on_kill),
            "seed {seed}: expected at least {} route segments older than 1s, got {}",
            older_route_steps.min(expected_segments_on_kill),
            rs.segments.len()
        );
    }

    // 3. Restart on a fresh Engine with recovery: assert restored board state and resumed route
    //    segment count match every commit and route step logged > 1 s before SIGKILL.
    let mut recovered = Engine::new();
    recovered
        .open_with_recovery(&board_path, true)
        .expect("restart with recovery");
    if older_commits > 0 {
        let b = recovered.board().expect("restored board");
        let r3 = b
            .footprints
            .iter()
            .find(|f| f.reference == "R3")
            .expect("R3 present on restored board");
        assert_eq!(
            r3.pos.x, 11_000_000,
            "seed {seed}: R3 move logged >1s before kill was not restored (got x={})",
            r3.pos.x
        );
    }
    if older_route_steps > 0 {
        assert!(
            recovered.has_active_route(),
            "seed {seed}: route session was not resumed after restart"
        );
        let min_segs = older_route_steps.min(expected_segments_on_kill);
        let actual_segs = recovered.active_route_segment_count().unwrap_or(0);
        assert!(
            actual_segs >= min_segs,
            "seed {seed}: expected at least {min_segs} resumed route segments, got {actual_segs}"
        );
    }
    recovered.close_clean().expect("close_clean");
}

// req: REQ_UI_180, REQ_UI_181
#[test]
fn req_ui_180_req_ui_181_kill_9_mid_route_loses_nothing_older_than_1_second() {
    // 200 seeded instants run across 4 worker threads: every seed spawns a real `ticad serve`
    // child, drives commits + routing (with pool saturation on every 20th seed using a corpus
    // board copy, plus in-flight step kills, between-step kills, and >1 s kills), sends SIGKILL
    // by handle, and verifies both the 1 s bound and restored board/route state.
    let total_seeds: u64 = 200;
    let workers: u64 = 4;
    std::thread::scope(|s| {
        for w in 0..workers {
            s.spawn(move || {
                let mut seed = w;
                while seed < total_seeds {
                    let saturate = seed.is_multiple_of(20);
                    run_one_seeded_kill(seed, saturate);
                    seed += workers;
                }
            });
        }
    });
}

#[test]
fn gui_child_lavapipe_route_resumed_after_kill() {
    let dir = TempDir::new("gui_child_route");
    let (board_path, _saved_bytes) = build_routable_board(dir.path());
    let log_path1 = dir.path().join("actions1.log");
    let port1 = pick_free_port();
    let bin = ticad_bin();

    // Session 1: real `ticad gui` child on lavapipe; start routing, wait >1s, then SIGKILL.
    {
        let mut child1 = KillChild::spawn_gui(&bin, port1, &board_path, &[], log_path1)
            .expect("spawn gui session 1");
        child1
            .send_tl_action(
                port1,
                ActionKind::RouteStep,
                "route_begin",
                "route.begin R1.2 layer=F.Cu",
            )
            .expect("route.begin");
        let r1 = child1
            .send_tl_action(
                port1,
                ActionKind::RouteStep,
                "route_to_1",
                "route.to x=18 y=20",
            )
            .expect("route.to 1");
        assert!(!r1.contains("error"), "route.to 1 failed: {r1}");
        std::thread::sleep(Duration::from_millis(1_050));
        child1.kill_now().expect("kill gui session 1");
    }

    // Session 2: restart `ticad gui` on lavapipe -> ShellState must resume `"route"` tool!
    let log_path2 = dir.path().join("actions2.log");
    let port2 = pick_free_port();
    let mut child2 = KillChild::spawn_gui(&bin, port2, &board_path, &[], log_path2)
        .expect("spawn gui session 2");
    let state_line = child2
        .wait_for_stdout_line("TICAD_GUI_STATE active_tool=", Duration::from_secs(10))
        .expect("read GUI active_tool state");
    assert!(
        state_line.contains("active_tool=route"),
        "expected GUI to resume active_tool=route, got: {state_line}"
    );

    let r2 = child2
        .send_tl_action(
            port2,
            ActionKind::RouteStep,
            "route_to_2",
            "route.to x=25 y=20",
        )
        .expect("route.to 2 after GUI resume");
    assert!(!r2.contains("error"), "route.to 2 failed: {r2}");
    let rc = child2
        .send_tl_action(port2, ActionKind::Commit, "route_commit", "route.commit")
        .expect("route.commit");
    assert!(!rc.contains("error"), "route.commit failed: {rc}");
    let save_r = child2
        .send_tl_action(port2, ActionKind::Save, "save", "board.save")
        .expect("board.save");
    assert!(!save_r.contains("error"), "board.save failed: {save_r}");
    drop(child2);

    let mut verify = Engine::new();
    verify.open(&board_path).expect("open saved board");
    let b = verify.board().expect("board");
    assert!(
        b.tracks.len() >= 2,
        "expected both pre-kill and post-resume routed segments, got {}",
        b.tracks.len()
    );
}

#[test]
fn kill_during_save_leaves_old_or_new_board_never_a_partial_file() {
    let dir = TempDir::new("kill_save");
    let (board_path, old_bytes) = build_routable_board(dir.path());

    // Compute the exact expected new board bytes on a sibling copy of the same initial board.
    let expected_dir = TempDir::new("kill_save_expected");
    let expected_path = expected_dir.path().join("board.kicad_pcb");
    fs::copy(&board_path, &expected_path).expect("copy board for expected bytes");
    {
        let mut exp = ticad_dsl::front_end_engine();
        exp.open(&expected_path).expect("open expected");
        let r = exp.invoke(
            "place.move",
            Params::new()
                .text("reference", "R1")
                .text("x", "12")
                .text("y", "20"),
        );
        assert!(!r.is_error, "expected place.move failed: {}", r.text);
        exp.save(None).expect("save expected");
        exp.close_clean().expect("close expected");
    }
    let expected_new_bytes = fs::read(&expected_path).expect("read expected new bytes");

    let log_path = dir.path().join("actions.log");
    let bin = ticad_bin();

    let (mut child, port) = KillChild::spawn_serve_ephemeral(&bin, &board_path, &[], log_path)
        .expect("spawn ticad serve");

    child
        .send_tl_action(
            port,
            ActionKind::Commit,
            "move_r1",
            "place.move R1 x=12 y=20",
        )
        .expect("move");

    let port_s = port.to_string();
    let save_thread = std::thread::spawn(move || {
        let _ = ticad_dsl::serve::request(&port_s, "board.save");
    });
    std::thread::sleep(Duration::from_millis(5));
    let _report = child.kill_now().expect("kill during save");
    let _ = save_thread.join();

    let on_disk = fs::read(&board_path).expect("board file must still exist");
    assert!(
        on_disk == old_bytes || on_disk == expected_new_bytes,
        "board file on disk must be byte-identical to old or expected new board, never a partial file"
    );

    // Reopening with recovery must succeed cleanly.
    let mut e = Engine::new();
    e.open_with_recovery(&board_path, true)
        .expect("reopen after save kill");
}

#[test]
fn kill_during_journal_compaction_loses_nothing() {
    let dir = TempDir::new("kill_compaction");
    let (board_path, _old_bytes) = build_routable_board(dir.path());
    let log_path = dir.path().join("actions.log");
    let bin = ticad_bin();

    let (mut child, port) = KillChild::spawn_serve_ephemeral(&bin, &board_path, &[], log_path)
        .expect("spawn ticad serve");

    child
        .send_tl_action(
            port,
            ActionKind::Commit,
            "move_r1",
            "place.move R1 x=13 y=20",
        )
        .expect("move R1");
    std::thread::sleep(Duration::from_millis(1_050));

    // Save triggers journal compaction (write temp -> fsync -> rename -> sync_dir -> new journal).
    let port_s = port.to_string();
    let save_thread = std::thread::spawn(move || {
        let _ = ticad_dsl::serve::request(&port_s, "board.save");
    });
    std::thread::sleep(Duration::from_millis(2));
    let _ = child.kill_now().expect("kill during compaction");
    let _ = save_thread.join();

    // Restart with recovery: R1 must still be at its moved position (x = 13.0 mm), never lost.
    let mut e = Engine::new();
    e.open_with_recovery(&board_path, true)
        .expect("recover after compaction kill");
    let b = e.board().expect("board");
    let r1 = b
        .footprints
        .iter()
        .find(|f| f.reference == "R1")
        .expect("R1 present");
    assert_eq!(
        r1.pos.x, 13_000_000,
        "R1 move must survive kill during compaction"
    );
}

#[test]
fn kill_during_replay_then_restart_restores_again() {
    let dir = TempDir::new("kill_replay");
    let (board_path, saved_bytes) = build_routable_board(dir.path());
    let log_path1 = dir.path().join("actions1.log");
    let bin = ticad_bin();

    // Session 1: make several commits and a partly routed track, wait >1s, then SIGKILL.
    {
        let (mut child1, port1) =
            KillChild::spawn_serve_ephemeral(&bin, &board_path, &[], log_path1)
                .expect("spawn session 1");
        for step in 0..10 {
            let x = 51 + (step % 4);
            child1
                .send_tl_action(
                    port1,
                    ActionKind::Commit,
                    format!("move_r2_{step}"),
                    &format!("place.move R2 x={x} y=20"),
                )
                .expect("move R2");
        }
        child1
            .send_tl_action(
                port1,
                ActionKind::Commit,
                "move_r2_final",
                "place.move R2 x=54 y=20",
            )
            .expect("move R2 final");
        child1
            .send_tl_action(
                port1,
                ActionKind::RouteStep,
                "route_begin",
                "route.begin R1.2 layer=F.Cu",
            )
            .expect("route.begin");
        child1
            .send_tl_action(
                port1,
                ActionKind::RouteStep,
                "route_to",
                "route.to x=18 y=20",
            )
            .expect("route.to");
        std::thread::sleep(Duration::from_millis(1_050));
        child1.kill_now().expect("kill session 1");
    }

    // Session 2: wait for the TICAD_REPLAY_START stderr marker so SIGKILL is guaranteed to land
    // after journal replay has started, then kill at two offsets.
    for offset_ms in [0, 2] {
        let log_path2 = dir.path().join(format!("actions2_{offset_ms}.log"));
        let mut child2 = KillChild::spawn_serve_nowait_env(
            &bin,
            0,
            &board_path,
            &[],
            &[("TICAD_LOG_REPLAY", "1")],
            log_path2,
        )
        .expect("spawn session 2");
        child2
            .wait_for_stderr_line("TICAD_REPLAY_START", Duration::from_secs(10))
            .expect("wait for replay start marker");
        if offset_ms > 0 {
            std::thread::sleep(Duration::from_millis(offset_ms));
        }
        child2.kill_now().expect("kill session 2 during replay");
    }

    // Board on disk is still untouched; journal is intact.
    assert_eq!(fs::read(&board_path).expect("read board"), saved_bytes);

    // Session 3: restart again -> must restore both the commit and the active route.
    let mut e = Engine::new();
    e.open_with_recovery(&board_path, true)
        .expect("session 3 recovery");
    let b = e.board().expect("board");
    let r2 = b
        .footprints
        .iter()
        .find(|f| f.reference == "R2")
        .expect("R2");
    assert_eq!(
        r2.pos.x, 54_000_000,
        "R2 move must still be restored on 3rd start"
    );
    assert!(
        e.has_active_route(),
        "active route must still be resumed on 3rd start"
    );
    assert_eq!(
        e.active_route_segment_count(),
        Some(1),
        "resumed route must still have 1 fixed segment"
    );
}

#[test]
fn headless_tl_route_session_resumed_after_kill() {
    let dir = TempDir::new("headless_tl_route");
    let (board_path, _saved_bytes) = build_routable_board(dir.path());
    let log_path1 = dir.path().join("actions1.log");
    let bin = ticad_bin();

    // Session 1: start routing R1.2 -> (18, 20), wait >1s for journal sync, then SIGKILL.
    let (mut child1, port1) = KillChild::spawn_serve_ephemeral(&bin, &board_path, &[], log_path1)
        .expect("spawn session 1");
    child1
        .send_tl_action(
            port1,
            ActionKind::RouteStep,
            "route_begin",
            "route.begin R1.2 layer=F.Cu",
        )
        .expect("route.begin");
    let r1 = child1
        .send_tl_action(
            port1,
            ActionKind::RouteStep,
            "route_to_1",
            "route.to x=18 y=20",
        )
        .expect("route.to 1");
    assert!(!r1.contains("error"), "route.to 1 failed: {r1}");
    std::thread::sleep(Duration::from_millis(1_050));
    child1.kill_now().expect("kill session 1");

    // Session 2: start a fresh `ticad serve` on the same board; continue routing with route.to
    // and route.commit without calling route.begin again!
    let log_path2 = dir.path().join("actions2.log");
    let (mut child2, port2) = KillChild::spawn_serve_ephemeral(&bin, &board_path, &[], log_path2)
        .expect("spawn session 2");

    let r2 = child2
        .send_tl_action(
            port2,
            ActionKind::RouteStep,
            "route_to_2",
            "route.to x=25 y=20",
        )
        .expect("route.to 2 after resume");
    assert!(
        !r2.contains("error"),
        "route.to after kill recovery should continue the resumed route, got: {r2}"
    );
    let rc = child2
        .send_tl_action(port2, ActionKind::Commit, "route_commit", "route.commit")
        .expect("route.commit after resume");
    assert!(!rc.contains("error"), "route.commit failed: {rc}");
    let save_r = child2
        .send_tl_action(port2, ActionKind::Save, "save", "board.save")
        .expect("board.save");
    assert!(!save_r.contains("error"), "board.save failed: {save_r}");
    drop(child2);

    let mut verify = Engine::new();
    verify.open(&board_path).expect("open saved board");
    let b = verify.board().expect("board");
    assert!(
        b.tracks.len() >= 2,
        "expected both pre-kill and post-resume routed segments to be committed, got {}",
        b.tracks.len()
    );
}

#[test]
#[ignore = "gate soak test: run via scripts/kill_recovery_soak.sh"]
fn soak_script_runs_1000_kills_without_loss() {
    let total_seeds: u64 = 1_000;
    let workers: u64 = 4;
    std::thread::scope(|s| {
        for w in 0..workers {
            s.spawn(move || {
                let mut seed = w;
                while seed < total_seeds {
                    let saturate = seed.is_multiple_of(20);
                    run_one_seeded_kill(seed, saturate);
                    seed += workers;
                }
            });
        }
    });
}
