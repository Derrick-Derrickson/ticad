use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_core::{Op, Session};
use ticad_engine::journal_writer::{JournalWriter, replay_journal_on_board};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Engine;
use ticad_model::{LayerId, Point, Track, TrackGeom, Via};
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

fn track_op(uuid: &str, x1: i64, y1: i64, x2: i64, y2: i64) -> Op {
    Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::new(x1, y1),
            b: Point::new(x2, y2),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: ticad_model::NetId::NONE,
        locked: false,
        uuid: uuid.to_owned(),
    })
}

fn via_op(uuid: &str, x: i64, y: i64) -> Op {
    Op::AddVia(Via {
        pos: Point::new(x, y),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: ticad_model::NetId::NONE,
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

    for step in 0..40 {
        let r = next_u64() % 10;
        if r < 6 {
            let uuid = format!("item-{step}");
            if step % 3 == 0 {
                session
                    .apply(vec![via_op(&uuid, (step as i64) * 1_000_000, 2_000_000)])
                    .unwrap();
            } else {
                session
                    .apply(vec![track_op(
                        &uuid,
                        (step as i64) * 1_000_000,
                        0,
                        (step as i64) * 1_000_000 + 500_000,
                        1_000_000,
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
    let size_after = engine.journal_size().expect("compacted journal should exist");
    assert!(size_after < size_before);

    engine.close_clean().unwrap();
    assert!(!Journal::path_for_board(&board_path).exists());
}

#[test]
fn journal_never_written_on_ui_or_commit_thread() {
    let dir = tmp("engine_handle_threads");
    let board_path = dir.join("demo.kicad_pcb");
    std::fs::write(&board_path, minimal_board_text()).unwrap();
    let hash = board_hash(minimal_board_text().as_bytes());

    let now = Arc::new(AtomicU64::new(1_000));
    let syncs = Arc::new(Mutex::new(Vec::new()));
    let fs = Arc::new(ClockRecordingFs {
        inner: RealJournalFs,
        clock: now.clone(),
        syncs: syncs.clone(),
        forbidden_threads: vec!["ticad-ui".into(), "ticad-commit".into(), "main".into()],
    });

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();
    let rx = engine.s_mut().unwrap().subscribe();
    let handle = EngineHandle::spawn(engine);

    let writer = JournalWriter::start_with(
        board_path.clone(),
        hash,
        0,
        rx,
        fs,
        Arc::new(move || now.load(Ordering::SeqCst)),
        250,
    )
    .unwrap();

    let _handle = handle;
    writer.send_tool_state("route".into(), vec![1, 2, 3]);
    writer.flush();

    let recorded = syncs.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].thread_name.as_deref(), Some("ticad-journal"));
    writer.clean_close().unwrap();
}
