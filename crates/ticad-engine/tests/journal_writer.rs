use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_core::{Op, Session};
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::journal_writer::{JournalWriter, replay_journal_on_board};
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, Reply};
use ticad_model::{LayerId, NetId, Point, Track, TrackGeom, Via};
use ticad_project::{Journal, JournalFile, JournalFs, RealJournalFs, board_hash};

struct Tmp(PathBuf);
impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("ticad-jwriter-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn minimal_board_text() -> &'static str {
    "(kicad_pcb (version 20240108) (generator \"ticad\")\n  (general (thickness 1.6))\n  (layers\n    (0 \"F.Cu\" signal)\n    (31 \"B.Cu\" signal)\n  )\n)\n"
}

fn track_op_net(uuid: &str, x1: i64, y1: i64, x2: i64, y2: i64, net: NetId) -> Op {
    Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::new(x1, y1),
            b: Point::new(x2, y2),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: uuid.to_owned(),
    })
}

fn track_op(uuid: &str, x1: i64, y1: i64, x2: i64, y2: i64) -> Op {
    track_op_net(uuid, x1, y1, x2, y2, NetId::NONE)
}

fn via_op_net(uuid: &str, x: i64, y: i64, net: NetId) -> Op {
    Op::AddVia(Via {
        pos: Point::new(x, y),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.to_owned(),
        drill_info: Default::default(),
    })
}

#[derive(Clone, Debug)]
struct SyncRecord {
    at_ms: u64,
    thread_name: Option<String>,
}

struct ClockRecordingFs {
    inner: RealJournalFs,
    clock: Arc<AtomicU64>,
    syncs: Arc<Mutex<Vec<SyncRecord>>>,
    forbidden_threads: Vec<String>,
}

struct ClockRecordingFile {
    inner: Box<dyn JournalFile>,
    clock: Arc<AtomicU64>,
    syncs: Arc<Mutex<Vec<SyncRecord>>>,
    forbidden_threads: Vec<String>,
}

impl JournalFile for ClockRecordingFile {
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        if let Some(n) = std::thread::current().name() {
            assert!(
                !self.forbidden_threads.iter().any(|f| f == n),
                "journal written on forbidden thread '{n}'"
            );
        }
        self.inner.write_all(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }

    fn sync(&mut self) -> io::Result<()> {
        if let Some(n) = std::thread::current().name() {
            assert!(
                !self.forbidden_threads.iter().any(|f| f == n),
                "journal synced on forbidden thread '{n}'"
            );
        }
        self.inner.sync()?;
        self.syncs.lock().unwrap().push(SyncRecord {
            at_ms: self.clock.load(Ordering::SeqCst),
            thread_name: std::thread::current().name().map(str::to_owned),
        });
        Ok(())
    }
}

impl JournalFs for ClockRecordingFs {
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
        Ok(Box::new(ClockRecordingFile {
            inner: self.inner.create_new(path)?,
            clock: self.clock.clone(),
            syncs: self.syncs.clone(),
            forbidden_threads: self.forbidden_threads.clone(),
        }))
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
        Ok(Box::new(ClockRecordingFile {
            inner: self.inner.open_append(path)?,
            clock: self.clock.clone(),
            syncs: self.syncs.clone(),
            forbidden_threads: self.forbidden_threads.clone(),
        }))
    }

    fn read_all(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read_all(path)
    }

    fn exists(&self, path: &Path) -> bool {
        self.inner.exists(path)
    }

    fn rename_and_sync(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner.rename_and_sync(from, to)
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        self.inner.sync_dir(dir)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_file(path)
    }

    fn metadata_len(&self, path: &Path) -> io::Result<u64> {
        self.inner.metadata_len(path)
    }
}

// req: REQ_UI_180
#[test]
fn req_ui_180_every_commit_in_journal_on_disk_within_1_second_and_board_file_untouched() {
    let dir = tmp("req_ui_180");
    let board_path = dir.join("demo.kicad_pcb");
    let initial = minimal_board_text();
    std::fs::write(&board_path, initial).unwrap();
    let initial_meta = std::fs::metadata(&board_path).unwrap();
    let initial_mtime = initial_meta.modified().unwrap();
    let initial_bytes = std::fs::read(&board_path).unwrap();
    let hash = board_hash(&initial_bytes);

    let now = Arc::new(AtomicU64::new(10_000));
    let syncs = Arc::new(Mutex::new(Vec::new()));
    let fs = Arc::new(ClockRecordingFs {
        inner: RealJournalFs,
        clock: now.clone(),
        syncs: syncs.clone(),
        forbidden_threads: vec!["ticad-ui".into(), "ticad-commit".into()],
    });

    let mut session = Session::open(&board_path).unwrap();
    let rx = session.subscribe();
    let clock_fn = {
        let now = now.clone();
        Arc::new(move || now.load(Ordering::SeqCst))
    };
    let writer = JournalWriter::start_with(board_path.clone(), hash, 0, rx, fs, clock_fn, 250).unwrap();

    // Commit stream at several rates (fast 20 ms bursts, medium 120 ms, slow 800 ms),
    // advancing the injected clock without sleeping.
    let commit_times = [
        10_000u64, 10_020, 10_040, 10_060, 10_080, 10_260, 10_380, 10_500, 11_300, 12_100,
    ];
    let mut expected_revs = Vec::new();
    for (idx, &t) in commit_times.iter().enumerate() {
        now.store(t, Ordering::SeqCst);
        let uuid = format!("t-{idx}");
        session.apply(vec![track_op(&uuid, idx as i64 * 1_000_000, 0, idx as i64 * 1_000_000 + 500_000, 0)]).unwrap();
        expected_revs.push((session.rev(), t));
        writer.tick();
        let next_t = commit_times.get(idx + 1).copied().unwrap_or(u64::MAX);
        if next_t.saturating_sub(t) >= 250 {
            now.store(t + 250, Ordering::SeqCst);
            writer.tick();
        }
    }
    writer.flush();

    // Verify every commit was synced within 1,000 ms of its commit time.
    let sync_log = syncs.lock().unwrap();
    assert!(!sync_log.is_empty());
    for (rev, commit_t) in &expected_revs {
        let synced_within_1s = sync_log
            .iter()
            .any(|s| s.at_ms >= *commit_t && s.at_ms - *commit_t <= 1_000);
        assert!(
            synced_within_1s,
            "commit rev {rev} at {commit_t} ms was not synced within 1000 ms"
        );
    }

    // Verify all records are on disk and board file is completely untouched.
    let (_, records) = Journal::read_records(&board_path, hash).unwrap().unwrap();
    assert_eq!(records.len(), commit_times.len());

    let after_bytes = std::fs::read(&board_path).unwrap();
    let after_mtime = std::fs::metadata(&board_path).unwrap().modified().unwrap();
    assert_eq!(after_bytes, initial_bytes);
    assert_eq!(after_mtime, initial_mtime);

    writer.clean_close().unwrap();
}

#[test]
fn journal_replay_equals_live_board() {
    let dir = tmp("replay_equals_live");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();
    let saved_bytes = std::fs::read(&board_path).unwrap();
    let hash = board_hash(&saved_bytes);

    let mut session = Session::open(&board_path).unwrap();
    let saved_board = session.board.clone();
    let rx = session.subscribe();
    let writer = JournalWriter::start(board_path.clone(), hash, 0, rx).unwrap();

    // Deterministic pseudo-random sequence of edits, undos, and redos.
    let mut seed: u64 = 0x1234_5678_9ABC_DEF0;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    for step in 0..50 {
        let r = next_u64() % 10;
        if r < 6 {
            let uuid = format!("item-{step}");
            // Periodically intern new nets before committing, exercising net-table
            // additions together with undo/redo.
            let net = if step % 4 == 0 {
                session.board.intern_net(&format!("NET_{step}"))
            } else if session.board.nets.len() > 1 {
                NetId((next_u64() as usize % session.board.nets.len()) as u32)
            } else {
                NetId::NONE
            };
            if step % 3 == 0 {
                session
                    .apply(vec![via_op_net(&uuid, (step as i64) * 1_000_000, 2_000_000, net)])
                    .unwrap();
            } else {
                session
                    .apply(vec![track_op_net(
                        &uuid,
                        (step as i64) * 1_000_000,
                        0,
                        (step as i64) * 1_000_000 + 500_000,
                        1_000_000,
                        net,
                    )])
                    .unwrap();
            }
        } else if r < 8 {
            let _ = session.undo();
        } else {
            let _ = session.redo();
        }
    }

    writer.flush();
    let live_kicad = session.to_kicad_string();

    let replayed = replay_journal_on_board(&board_path, &saved_bytes, saved_board)
        .unwrap()
        .expect("journal should exist");
    assert_eq!(replayed.board.nets, session.board.nets);
    let mut replay_session = Session::open(&board_path).unwrap();
    replay_session.replace_board(replayed.board);
    let replayed_kicad = replay_session.to_kicad_string();

    assert_eq!(replayed_kicad, live_kicad);
    writer.clean_close().unwrap();
}

#[test]
fn journal_compacted_on_save_and_removed_on_clean_close() {
    let dir = tmp("engine_compact");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();
    for i in 0..10 {
        engine
            .apply(vec![track_op(&format!("t-{i}"), i * 1_000_000, 0, i * 1_000_000 + 500_000, 0)])
            .unwrap();
    }
    engine.flush_journal();
    let size_before = engine.journal_size().expect("journal should exist");
    assert!(size_before > 100);

    engine.save(None).unwrap();
    let size_after = engine.journal_size().expect("journal writer should remain active");
    assert_eq!(size_after, 0);
    assert!(!Journal::path_for_board(&board_path).exists());

    // A subsequent edit lazily creates a fresh journal starting from the saved state.
    engine
        .apply(vec![track_op("t-after-save", 0, 1_000_000, 500_000, 1_000_000)])
        .unwrap();
    engine.flush_journal();
    assert!(Journal::path_for_board(&board_path).exists());
    let size_restarted = engine.journal_size().unwrap();
    assert!(size_restarted > 0 && size_restarted < size_before);

    engine.save(None).unwrap();
    assert!(!Journal::path_for_board(&board_path).exists());

    engine.close_clean().unwrap();
    assert!(!Journal::path_for_board(&board_path).exists());
}

struct TestDispatch;

impl Dispatch for TestDispatch {
    fn dispatch(&self, e: &mut Engine, id: &str, params: Params) -> Reply {
        match id {
            "test.add_track" => {
                let uuid = params.str("uuid").unwrap_or("t-0");
                match e.apply(vec![track_op(uuid, 0, 0, 1_000_000, 0)]) {
                    Ok(()) => Reply::text("ok"),
                    Err(err) => Reply::error(err.0),
                }
            }
            _ => Reply::error(format!("unknown command {id}")),
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[test]
fn journal_never_written_on_ui_or_commit_thread() {
    let dir = tmp("engine_handle_threads");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();

    let now = Arc::new(AtomicU64::new(1_000));
    let syncs = Arc::new(Mutex::new(Vec::new()));
    let fs = Arc::new(ClockRecordingFs {
        inner: RealJournalFs,
        clock: now,
        syncs: syncs.clone(),
        forbidden_threads: vec!["ticad-ui".into(), "ticad-commit".into(), "main".into()],
    });

    let mut engine = Engine::new();
    engine.set_journal_fs(fs);
    engine.set_dispatch(Arc::new(TestDispatch));
    engine.open(&board_path).unwrap();
    let handle = EngineHandle::spawn(engine);

    for i in 0..3 {
        let reply = handle.invoke_wait(
            "test.add_track",
            Params::new().text("uuid", &format!("commit-{i}")),
        );
        assert!(!reply.is_error, "{}", reply.text);
    }
    handle.flush_journal();

    let recorded = syncs.lock().unwrap();
    assert!(!recorded.is_empty(), "expected journal syncs from Engine's writer");
    assert!(
        recorded
            .iter()
            .all(|s| s.thread_name.as_deref() == Some("ticad-journal")),
        "unexpected sync thread names: {recorded:?}"
    );
}

#[test]
fn engine_open_keeps_and_reports_mismatched_and_stale_journals() {
    let dir = tmp("open_stale_mismatch");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();
    let j_path = Journal::path_for_board(&board_path);

    // 1. Mismatched journal (belongs to a different board version).
    let other_hash = board_hash(b"(kicad_pcb (version 99999999))\n");
    {
        let mut j = Journal::create(&board_path, other_hash, 0).unwrap();
        j.append_record(&ticad_project::RecordPayload::Commit {
            rev: 1,
            timestamp_ms: 100,
            author: 0,
            title: "old".into(),
            ops: vec![1, 2, 3],
        })
        .unwrap();
        j.flush_and_sync().unwrap();
    }
    let mismatch_bytes = std::fs::read(&j_path).unwrap();

    let mut engine = Engine::new();
    let msg = engine.open(&board_path).unwrap();
    assert!(msg.contains("WARNING:"), "expected warning in open output: {msg}");
    assert!(engine.journal_size().is_none(), "must not append to mismatched journal");
    engine.apply(vec![track_op("new-1", 0, 0, 500_000, 0)]).unwrap();
    engine.flush_journal();
    assert_eq!(std::fs::read(&j_path).unwrap(), mismatch_bytes);
    drop(engine);

    // 2. Matching hash, but with leftover records and a torn tail.
    let _ = std::fs::remove_file(&j_path);
    let current_hash = board_hash(minimal_board_text().as_bytes());
    {
        let mut j = Journal::create(&board_path, current_hash, 0).unwrap();
        j.append_record(&ticad_project::RecordPayload::Commit {
            rev: 1,
            timestamp_ms: 200,
            author: 0,
            title: "unrecovered".into(),
            ops: vec![4, 5, 6],
        })
        .unwrap();
        j.flush_and_sync().unwrap();
    }
    let mut stale_bytes = std::fs::read(&j_path).unwrap();
    stale_bytes.extend_from_slice(&[0xAA, 0xBB, 0xCC]); // Torn tail
    std::fs::write(&j_path, &stale_bytes).unwrap();

    let mut engine = Engine::new();
    let msg = engine.open(&board_path).unwrap();
    assert!(msg.contains("WARNING:"), "expected warning for stale/torn journal: {msg}");
    assert!(engine.journal_size().is_none(), "must not append after torn tail");
    engine.apply(vec![track_op("new-2", 0, 0, 500_000, 0)]).unwrap();
    engine.flush_journal();
    assert_eq!(std::fs::read(&j_path).unwrap(), stale_bytes);
}

#[test]
fn journal_captures_whole_board_operations() {
    let dir = tmp("whole_board");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();
    let saved_bytes = std::fs::read(&board_path).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();
    let saved_board = engine.s().unwrap().board.clone();

    engine.apply(vec![track_op("t-before", 0, 0, 1_000_000, 0)]).unwrap();
    engine.s_mut().unwrap().checkpoint("cp1");
    engine.apply(vec![track_op("t-after", 0, 0, 2_000_000, 0)]).unwrap();
    // 1. Restore checkpoint (calls touch_whole_board with empty cs.ops).
    engine.s_mut().unwrap().restore("cp1").unwrap();
    // 2. Replace board (calls touch_whole_board with empty cs.ops).
    let mut replacement = saved_board.clone();
    replacement.intern_net("REPLACED_NET");
    engine.s_mut().unwrap().replace_board(replacement);
    engine.apply(vec![track_op("t-final", 100_000, 100_000, 500_000, 100_000)]).unwrap();
    engine.flush_journal();

    let live_kicad = engine.s().unwrap().to_kicad_string();
    let replayed = replay_journal_on_board(&board_path, &saved_bytes, saved_board)
        .unwrap()
        .expect("journal should exist");
    let mut replay_session = Session::open(&board_path).unwrap();
    replay_session.replace_board(replayed.board);
    assert_eq!(replay_session.to_kicad_string(), live_kicad);
    engine.close_clean().unwrap();
}

#[test]
fn engine_save_as_moves_journal_to_new_path() {
    let dir = tmp("save_as");
    let path_a = dir.join("a.kicad_pcb");
    let path_b = dir.join("b.kicad_pcb");
    std::fs::write(&path_a, minimal_board_text()).unwrap();

    let mut engine = Engine::new();
    engine.open(&path_a).unwrap();
    engine.apply(vec![track_op("t-a", 0, 0, 1_000_000, 0)]).unwrap();
    engine.save(Some(&path_b)).unwrap();

    assert!(!Journal::path_for_board(&path_a).exists());
    assert!(!Journal::path_for_board(&path_b).exists());

    engine.apply(vec![track_op("t-b", 0, 1_000_000, 1_000_000, 1_000_000)]).unwrap();
    engine.flush_journal();
    assert!(Journal::path_for_board(&path_b).exists());

    let saved_b_bytes = std::fs::read(&path_b).unwrap();
    let saved_b_session = Session::open(&path_b).unwrap();
    let replayed = replay_journal_on_board(&path_b, &saved_b_bytes, saved_b_session.board)
        .unwrap()
        .expect("new path journal should exist");
    assert_eq!(replayed.commits_replayed, 1);
    assert_eq!(replayed.board.tracks.len(), 2);
}

#[test]
fn autosave_history_skips_history_open_when_disabled_or_clean_or_before_interval() {
    let dir = tmp("autosave_no_dir");
    let path = dir.join("demo.kicad_pcb");
    std::fs::write(&path, minimal_board_text()).unwrap();
    let hist_dir = ticad_project::History::dir_for_board(&path);

    let mut engine = Engine::new();
    engine.open(&path).unwrap();
    engine.set_autosave_history(true, 60_000);

    // Clean board: must not create history directory.
    assert!(engine.maybe_record_autosave_history(100_000).unwrap().is_none());
    assert!(!hist_dir.exists());

    // Unsaved edit, but disabled: must not create history directory.
    engine.apply(vec![track_op("t1", 0, 0, 1_000_000, 0)]).unwrap();
    engine.set_autosave_history(false, 60_000);
    assert!(engine.maybe_record_autosave_history(150_000).unwrap().is_none());
    assert!(!hist_dir.exists());

    // Enabled, first unsaved tick arms the interval: must not create history directory yet.
    engine.set_autosave_history(true, 60_000);
    assert!(engine.maybe_record_autosave_history(200_000).unwrap().is_none());
    assert!(!hist_dir.exists());

    // Once the interval elapses, history directory is opened and entry is recorded.
    assert!(engine.maybe_record_autosave_history(260_000).unwrap().is_some());
    assert!(hist_dir.exists());
    engine.close_clean().unwrap();
}

#[test]
fn engine_reopen_same_path_clean_closes_old_journal_and_stays_journaled() {
    let dir = tmp("reopen_same");
    let path = dir.join("demo.kicad_pcb");
    std::fs::write(&path, minimal_board_text()).unwrap();

    let mut engine = Engine::new();
    engine.open(&path).unwrap();
    engine.apply(vec![track_op("discarded", 0, 0, 1_000_000, 0)]).unwrap();
    engine.flush_journal();

    // Reloading the same path discards edits and starts a fresh journal rather than running
    // unjournaled against the old writer's file.
    let msg = engine.open(&path).unwrap();
    assert!(!msg.contains("WARNING:"), "unexpected warning: {msg}");
    assert!(engine.journal_size().is_some(), "reloaded session should stay journaled");

    engine.apply(vec![track_op("kept", 0, 1_000_000, 1_000_000, 1_000_000)]).unwrap();
    engine.flush_journal();

    let saved_bytes = std::fs::read(&path).unwrap();
    let saved_session = Session::open(&path).unwrap();
    let replayed = replay_journal_on_board(&path, &saved_bytes, saved_session.board)
        .unwrap()
        .expect("fresh journal should exist");
    assert_eq!(replayed.commits_replayed, 1);
    assert_eq!(replayed.board.tracks.len(), 1);
    engine.close_clean().unwrap();
}

// Infrastructure test, no requirement (T2.454: switching away from a clean board removes its empty journal).
#[test]
fn opening_different_path_clean_closes_unmodified_previous_journal() {
    let dir = tmp("open-switch-clean");
    let board_a = dir.join("a.kicad_pcb");
    let board_b = dir.join("b.kicad_pcb");
    std::fs::write(&board_a, minimal_board_text()).unwrap();
    std::fs::write(&board_b, minimal_board_text()).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_a).unwrap();
    let j_a = Journal::path_for_board(&board_a);
    assert!(!j_a.exists(), "journal for clean board A should not be created eagerly");

    engine.open(&board_b).unwrap();
    assert!(
        !j_a.exists(),
        "clean journal for board A should not exist when switching to board B"
    );
    let j_b = Journal::path_for_board(&board_b);
    assert!(!j_b.exists(), "journal for clean board B should not be created eagerly");
    engine.close_clean().unwrap();
}

#[test]
fn journal_exists_only_for_unsaved_commits_and_replays_after_drop() {
    let dir = tmp("lazy_lifecycle");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route/ecc83-pp.kicad_pcb");
    let board_path = dir.join("ecc83-pp.kicad_pcb");
    std::fs::copy(&src, &board_path).unwrap();
    let j_path = Journal::path_for_board(&board_path);

    // 1. Open a board copy, make no edits, drop the engine -> no journal.
    {
        let mut engine = Engine::new();
        engine.open(&board_path).unwrap();
        assert!(!j_path.exists(), "no journal should be created on open");
    }
    assert!(!j_path.exists(), "dropping clean engine must not leave a journal");

    // 2. Edit then save then drop -> no journal.
    {
        let mut engine = Engine::new();
        engine.open(&board_path).unwrap();
        engine.apply(vec![track_op("saved-t", 0, 0, 1_000_000, 0)]).unwrap();
        engine.flush_journal();
        assert!(j_path.exists(), "unsaved commit should create journal");
        engine.save(None).unwrap();
        assert!(!j_path.exists(), "save must remove journal");
    }
    assert!(!j_path.exists(), "dropping engine after save must not leave a journal");

    // 3. Edit, no save, drop (simulating a crash) -> journal remains and replays.
    let expected_kicad = {
        let mut engine = Engine::new();
        engine.open(&board_path).unwrap();
        engine.apply(vec![track_op("unsaved-t", 0, 1_000_000, 2_000_000, 1_000_000)]).unwrap();
        engine.s().unwrap().to_kicad_string()
    };
    assert!(j_path.exists(), "dropping engine with unsaved commits must keep journal");

    let saved_bytes = std::fs::read(&board_path).unwrap();
    let saved_session = Session::open(&board_path).unwrap();
    let replayed = replay_journal_on_board(&board_path, &saved_bytes, saved_session.board)
        .unwrap()
        .expect("journal should replay after crash/drop");
    assert_eq!(replayed.commits_replayed, 1);
    let mut replay_session = Session::open(&board_path).unwrap();
    replay_session.replace_board(replayed.board);
    assert_eq!(replay_session.to_kicad_string(), expected_kicad);
}

#[test]
fn lazy_create_failure_stops_journalling_and_surfaces_warning() {
    use std::sync::atomic::AtomicUsize;

    struct FailOnceFs {
        calls: AtomicUsize,
    }
    impl JournalFs for FailOnceFs {
        fn create_new(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "injected create failure",
                ));
            }
            RealJournalFs.create_new(path)
        }
        fn open_append(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
            RealJournalFs.open_append(path)
        }
        fn read_all(&self, path: &Path) -> io::Result<Vec<u8>> {
            RealJournalFs.read_all(path)
        }
        fn exists(&self, path: &Path) -> bool {
            RealJournalFs.exists(path)
        }
        fn rename_and_sync(&self, from: &Path, to: &Path) -> io::Result<()> {
            RealJournalFs.rename_and_sync(from, to)
        }
        fn sync_dir(&self, dir: &Path) -> io::Result<()> {
            RealJournalFs.sync_dir(dir)
        }
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            RealJournalFs.remove_file(path)
        }
        fn metadata_len(&self, path: &Path) -> io::Result<u64> {
            RealJournalFs.metadata_len(path)
        }
    }

    struct PingDispatch;
    impl Dispatch for PingDispatch {
        fn dispatch(&self, _engine: &mut Engine, _id: &str, _params: Params) -> Reply {
            Reply::text("ok")
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    let dir = tmp("fail_once");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();
    let j_path = Journal::path_for_board(&board_path);

    let fs = Arc::new(FailOnceFs {
        calls: AtomicUsize::new(0),
    });
    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(PingDispatch));
    engine.set_journal_fs(fs.clone());
    let open_msg = engine.open(&board_path).unwrap();
    assert!(!open_msg.contains("WARNING:"), "unexpected warning on open: {open_msg}");

    // Commit 1: lazy create fails -> journalling must stop.
    engine.apply(vec![track_op("t1", 0, 0, 1_000_000, 0)]).unwrap();
    engine.flush_journal();
    assert!(!j_path.exists());
    assert!(engine.journal_size().is_none());

    // Commit 2: must NOT retry create_new or produce a journal with a gap.
    engine.apply(vec![track_op("t2", 0, 1_000_000, 1_000_000, 1_000_000)]).unwrap();
    engine.flush_journal();
    assert!(!j_path.exists());
    assert_eq!(fs.calls.load(Ordering::SeqCst), 1, "must not retry create after failure");

    // Warning is surfaced through Engine::invoke (Reply.warning).
    let rep = engine.invoke("ping", Params::default());
    let w = rep.warning.expect("expected journal failure warning");
    assert!(w.starts_with("WARNING:"), "unexpected warning format: {w}");
    // Subsequent invoke does not repeat the already-surfaced warning.
    assert!(engine.invoke("ping", Params::default()).warning.is_none());
}

#[test]
fn replay_journal_rejects_non_consecutive_revs() {
    let dir = tmp("replay_gap");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();
    let saved_bytes = std::fs::read(&board_path).unwrap();
    let hash = board_hash(&saved_bytes);

    let encoded_ops = ticad_core::ops_codec::encode_commit(
        &[track_op("t-gap", 0, 0, 1_000_000, 0)],
        &[],
        0,
    )
    .unwrap();
    let mut j = Journal::create(&board_path, hash, 0).unwrap();
    // Skip rev 1 and write rev 2 directly.
    j.append_record(&ticad_project::RecordPayload::Commit {
        rev: 2,
        timestamp_ms: 100,
        author: 0,
        title: "gap".into(),
        ops: encoded_ops,
    })
    .unwrap();
    j.flush_and_sync().unwrap();
    drop(j);

    let saved_session = Session::open(&board_path).unwrap();
    let err = replay_journal_on_board(&board_path, &saved_bytes, saved_session.board)
        .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("non-consecutive"),
        "expected non-consecutive rev error, got: {msg}"
    );
}

#[test]
fn lazy_create_does_not_overwrite_concurrent_journal_with_records() {
    let dir = tmp("concurrent_journal");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();
    let saved_bytes = std::fs::read(&board_path).unwrap();
    let hash = board_hash(&saved_bytes);
    let j_path = Journal::path_for_board(&board_path);

    let mut engine = Engine::new();
    let open_msg = engine.open(&board_path).unwrap();
    assert!(!open_msg.contains("WARNING:"));
    assert!(!j_path.exists());

    // Another instance creates a journal with records before this engine's first edit.
    {
        let mut other = Journal::create(&board_path, hash, 0).unwrap();
        other
            .append_record(&ticad_project::RecordPayload::Commit {
                rev: 1,
                timestamp_ms: 100,
                author: 0,
                title: "other-instance".into(),
                ops: vec![1, 2, 3],
            })
            .unwrap();
        other.flush_and_sync().unwrap();
    }
    let concurrent_bytes = std::fs::read(&j_path).unwrap();

    // First edit here must not overwrite the concurrent journal; it stops with a warning.
    engine.apply(vec![track_op("t1", 0, 0, 1_000_000, 0)]).unwrap();
    engine.flush_journal();

    assert_eq!(
        std::fs::read(&j_path).unwrap(),
        concurrent_bytes,
        "concurrent journal with records must not be overwritten"
    );
    assert!(engine.journal_size().is_none());
    let w = engine
        .take_journal_warning()
        .expect("expected warning when concurrent journal exists");
    assert!(w.starts_with("WARNING:"), "unexpected warning: {w}");
}
