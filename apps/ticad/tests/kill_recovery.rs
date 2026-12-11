//! Forced-kill (`SIGKILL`) crash-recovery integration tests (T2.582, REQ_UI_180, REQ_UI_181).
//!
//! Every child process is spawned and killed strictly by `Child` handle via [`ticad_testkit::kill`].
//! No process is ever killed by name or pattern, and all temp directories are cleaned up on drop.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ticad_edit::tool_state::{decode_tool_state, ToolState};
use ticad_engine::Engine;
use ticad_project::{board_hash, Journal, RecordPayload};
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::kill::{now_epoch_ms, pick_free_port, ActionKind, KillChild, SeededRng};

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

fn run_one_seeded_kill(seed: u64, saturate_pool: bool) {
    let dir = TempDir::new(&format!("seed_{seed}"));
    let (board_path, saved_bytes) = build_routable_board(dir.path());
    let log_path = dir.path().join("actions.log");
    let port = pick_free_port();
    let bin = ticad_bin();

    let mut child = KillChild::spawn_serve(&bin, port, &board_path, &[], log_path)
        .expect("spawn ticad serve");

    let mut rng = SeededRng::new(seed ^ 0x517c_c1b7_2722_0a95);
    // Perform a committed edit first, then start a partly routed track with multiple steps.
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

    if saturate_pool {
        // Fire DRC & zone fill to saturate the worker pool while routing.
        let _ = child.send_tl_action(port, ActionKind::Commit, "zone_fill", "zone.fill");
        let _ = child.send_tl_action(port, ActionKind::Commit, "drc_check", "check.drc");
    }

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

    for (idx, (x, y)) in waypoints.iter().take(steps_before_kill).enumerate() {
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
        // Small seeded jitter between steps (0..40 ms).
        let gap = rng.next_range(40);
        if gap > 0 {
            std::thread::sleep(Duration::from_millis(gap));
        }
    }

    // Half the seeds kill after >1.05s (testing the 1-second durability guarantee),
    // half kill immediately/within 0..150ms (testing mid-flight / torn-record safety).
    let ensure_1s = seed.is_multiple_of(2);
    if ensure_1s {
        std::thread::sleep(Duration::from_millis(1_050 + rng.next_range(80)));
    } else {
        std::thread::sleep(Duration::from_millis(rng.next_range(150)));
    }

    let report = child.kill_now().expect("SIGKILL child");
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
    let (_, records) = Journal::read_records(&board_path, board_hash(&saved_bytes))
        .expect("read journal")
        .expect("journal present");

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

    // 3. Restart on a fresh Engine with recovery: must succeed and, if route was durable,
    //    resume the active route so route.to can continue.
    let mut recovered = Engine::new();
    recovered
        .open_with_recovery(&board_path, true)
        .expect("restart with recovery");
    if older_route_steps > 0 {
        assert!(
            recovered.has_active_route(),
            "seed {seed}: route session was not resumed after restart"
        );
    }
    recovered.close_clean().expect("close_clean");
}

// req: REQ_UI_180, REQ_UI_181
#[test]
fn req_ui_180_req_ui_181_kill_9_mid_route_loses_nothing_older_than_1_second() {
    // 200 seeded instants run across 16 worker threads (~10s total) so every seed spawns a real
    // `ticad serve` child, drives commits + routing (with pool saturation on every 10th seed),
    // sends SIGKILL by handle, and verifies both the 1 s bound and restart recovery.
    let total_seeds: u64 = 200;
    let workers: u64 = 16;
    std::thread::scope(|s| {
        for w in 0..workers {
            s.spawn(move || {
                let mut seed = w;
                while seed < total_seeds {
                    let saturate = seed.is_multiple_of(10);
                    run_one_seeded_kill(seed, saturate);
                    seed += workers;
                }
            });
        }
    });
}

#[test]
fn kill_during_save_leaves_old_or_new_board_never_a_partial_file() {
    let dir = TempDir::new("kill_save");
    let (board_path, old_bytes) = build_routable_board(dir.path());
    let log_path = dir.path().join("actions.log");
    let port = pick_free_port();
    let bin = ticad_bin();

    let mut child = KillChild::spawn_serve(&bin, port, &board_path, &[], log_path)
        .expect("spawn ticad serve");

    // Make a visible edit, then issue board.save and kill right as/after it runs.
    child
        .send_tl_action(
            port,
            ActionKind::Commit,
            "add_track",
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
    let valid_on_disk = on_disk == old_bytes || Engine::new().open(&board_path).is_ok();
    assert!(
        valid_on_disk,
        "board file on disk must be either old or valid new board, never a partial file"
    );

    // Reopening with recovery must succeed cleanly.
    let mut e = Engine::new();
    e.open_with_recovery(&board_path, true).expect("reopen after save kill");
}

#[test]
fn kill_during_journal_compaction_loses_nothing() {
    let dir = TempDir::new("kill_compaction");
    let (board_path, _old_bytes) = build_routable_board(dir.path());
    let log_path = dir.path().join("actions.log");
    let port = pick_free_port();
    let bin = ticad_bin();

    let mut child = KillChild::spawn_serve(&bin, port, &board_path, &[], log_path)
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

    // Save triggers journal compaction (write temp -> fsync -> rename -> new journal).
    let port_s = port.to_string();
    let save_thread = std::thread::spawn(move || {
        let _ = ticad_dsl::serve::request(&port_s, "board.save");
    });
    std::thread::sleep(Duration::from_millis(2));
    let _ = child.kill_now().expect("kill during compaction");
    let _ = save_thread.join();

    // Restart with recovery: R1 must still be at its moved position (x = 13.0 mm), never lost.
    let mut e = Engine::new();
    e.open_with_recovery(&board_path, true).expect("recover after compaction kill");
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
    let port1 = pick_free_port();
    let bin = ticad_bin();

    // Session 1: make a commit and a partly routed track, wait >1s, then SIGKILL.
    {
        let mut child1 = KillChild::spawn_serve(&bin, port1, &board_path, &[], log_path1)
            .expect("spawn session 1");
        child1
            .send_tl_action(
                port1,
                ActionKind::Commit,
                "move_r2",
                "place.move R2 x=54 y=20",
            )
            .expect("move R2");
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

    // Session 2: restart (replaying the journal) and kill immediately without saving.
    {
        let log_path2 = dir.path().join("actions2.log");
        let port2 = pick_free_port();
        let child2 = KillChild::spawn_serve(&bin, port2, &board_path, &[], log_path2)
            .expect("spawn session 2");
        child2.kill_now().expect("kill session 2 during/after replay");
    }

    // Board on disk is still untouched; journal is intact.
    assert_eq!(fs::read(&board_path).expect("read board"), saved_bytes);

    // Session 3: restart again -> must restore both the commit and the active route.
    let mut e = Engine::new();
    e.open_with_recovery(&board_path, true).expect("session 3 recovery");
    let b = e.board().expect("board");
    let r2 = b
        .footprints
        .iter()
        .find(|f| f.reference == "R2")
        .expect("R2");
    assert_eq!(r2.pos.x, 54_000_000, "R2 move must still be restored on 3rd start");
    assert!(
        e.has_active_route(),
        "active route must still be resumed on 3rd start"
    );
}

#[test]
fn headless_tl_route_session_resumed_after_kill() {
    let dir = TempDir::new("headless_tl_route");
    let (board_path, _saved_bytes) = build_routable_board(dir.path());
    let log_path1 = dir.path().join("actions1.log");
    let port1 = pick_free_port();
    let bin = ticad_bin();

    // Session 1: start routing R1.2 -> (18, 20), wait >1s for journal sync, then SIGKILL.
    let mut child1 = KillChild::spawn_serve(&bin, port1, &board_path, &[], log_path1)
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
    let port2 = pick_free_port();
    let mut child2 = KillChild::spawn_serve(&bin, port2, &board_path, &[], log_path2)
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
    let _ = now_epoch_ms();
}

#[test]
#[ignore = "gate soak test: run via scripts/kill_recovery_soak.sh"]
fn soak_script_runs_1000_kills_without_loss() {
    let total_seeds: u64 = 1_000;
    let workers: u64 = 16;
    std::thread::scope(|s| {
        for w in 0..workers {
            s.spawn(move || {
                let mut seed = w;
                while seed < total_seeds {
                    let saturate = seed.is_multiple_of(10);
                    run_one_seeded_kill(seed, saturate);
                    seed += workers;
                }
            });
        }
    });
}
