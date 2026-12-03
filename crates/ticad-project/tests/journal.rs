use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_project::{
    History, HistoryKind, Journal, JournalError, JournalFile, JournalFs, RealJournalFs,
    RecordPayload, board_hash,
};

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
    let d = std::env::temp_dir().join(format!("ticad-journal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

#[derive(Clone, Debug)]
struct SyncEvent {
    thread_name: Option<String>,
}

struct RecordingFs {
    inner: RealJournalFs,
    syncs: Arc<Mutex<Vec<SyncEvent>>>,
    forbidden_threads: Vec<String>,
}

struct RecordingFile {
    inner: Box<dyn JournalFile>,
    written: usize,
    syncs: Arc<Mutex<Vec<SyncEvent>>>,
    forbidden_threads: Vec<String>,
}

impl JournalFile for RecordingFile {
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        let name = std::thread::current().name().map(str::to_owned);
        if let Some(ref n) = name {
            assert!(
                !self.forbidden_threads.iter().any(|f| f == n),
                "journal written on forbidden thread '{n}'"
            );
        }
        self.written += buf.len();
        self.inner.write_all(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }

    fn sync(&mut self) -> io::Result<()> {
        let name = std::thread::current().name().map(str::to_owned);
        if let Some(ref n) = name {
            assert!(
                !self.forbidden_threads.iter().any(|f| f == n),
                "journal synced on forbidden thread '{n}'"
            );
        }
        self.inner.sync()?;
        self.syncs.lock().unwrap().push(SyncEvent {
            thread_name: name,
        });
        Ok(())
    }
}

impl JournalFs for RecordingFs {
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
        let inner = self.inner.create_new(path)?;
        Ok(Box::new(RecordingFile {
            inner,
            written: 0,
            syncs: self.syncs.clone(),
            forbidden_threads: self.forbidden_threads.clone(),
        }))
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
        let inner = self.inner.open_append(path)?;
        Ok(Box::new(RecordingFile {
            inner,
            written: 0,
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

#[test]
fn journal_torn_last_record_is_dropped_and_the_rest_replayed() {
    let dir = tmp("torn_last");
    let board = dir.join("demo.kicad_pcb");
    let board_bytes = b"(kicad_pcb (version 20240108))\n";
    std::fs::write(&board, board_bytes).unwrap();
    let hash = board_hash(board_bytes);

    let mut j = Journal::create(&board, hash, 0).unwrap();
    let r1 = RecordPayload::Commit {
        rev: 1,
        timestamp_ms: 1000,
        author: 1,
        title: "first".into(),
        ops: vec![1, 2, 3, 4],
    };
    let r2 = RecordPayload::Commit {
        rev: 2,
        timestamp_ms: 2000,
        author: 1,
        title: "second".into(),
        ops: vec![5, 6, 7, 8],
    };
    let r3 = RecordPayload::Commit {
        rev: 3,
        timestamp_ms: 3000,
        author: 1,
        title: "third".into(),
        ops: vec![9, 10, 11, 12, 13],
    };
    j.append_record(&r1).unwrap();
    j.flush_and_sync().unwrap();
    j.append_record(&r2).unwrap();
    j.flush_and_sync().unwrap();
    let len_before_last = std::fs::metadata(j.path()).unwrap().len() as usize;
    j.append_record(&r3).unwrap();
    j.flush_and_sync().unwrap();
    let full = std::fs::read(j.path()).unwrap();
    drop(j);

    assert!(full.len() > len_before_last);

    // Cut the file at every single byte of the last record; r1 and r2 must replay cleanly,
    // and r3 must be dropped without error.
    for cut in len_before_last..full.len() {
        std::fs::write(Journal::path_for_board(&board), &full[..cut]).unwrap();
        let (_, records) = Journal::read_records(&board, hash).unwrap().unwrap();
        assert_eq!(
            records,
            vec![r1.clone(), r2.clone()],
            "cut at byte {cut} of {}",
            full.len()
        );
    }

    // Also test a bit-flip corruption in the last record.
    let mut corrupt = full.clone();
    let last_idx = corrupt.len() - 1;
    corrupt[last_idx] ^= 0xFF;
    std::fs::write(Journal::path_for_board(&board), &corrupt).unwrap();
    let (_, records) = Journal::read_records(&board, hash).unwrap().unwrap();
    assert_eq!(records, vec![r1, r2]);
}

#[test]
fn journal_compacted_on_save_and_removed_on_clean_close() {
    let dir = tmp("compact_close");
    let board = dir.join("demo.kicad_pcb");
    let v1 = b"(kicad_pcb (version 20240108) (v 1))\n";
    std::fs::write(&board, v1).unwrap();
    let h1 = board_hash(v1);

    let mut j = Journal::create(&board, h1, 0).unwrap();
    for i in 1..=20u64 {
        j.append_record(&RecordPayload::Commit {
            rev: i,
            timestamp_ms: i * 100,
            author: 1,
            title: format!("edit {i}"),
            ops: vec![0xAA; 128],
        })
        .unwrap();
    }
    j.flush_and_sync().unwrap();
    let size_before = std::fs::metadata(j.path()).unwrap().len();
    assert!(size_before > 2000);

    // Save writes new board state and compacts the journal to a fresh header.
    let v2 = b"(kicad_pcb (version 20240108) (v 2))\n";
    std::fs::write(&board, v2).unwrap();
    let h2 = board_hash(v2);
    j.compact(h2, 20).unwrap();

    let size_after = std::fs::metadata(j.path()).unwrap().len();
    assert!(size_after < size_before);

    let (hdr, records) = Journal::read_records(&board, h2).unwrap().unwrap();
    assert_eq!(hdr.board_hash, h2);
    assert_eq!(hdr.start_rev, 20);
    assert!(records.is_empty());

    drop(j);
    // Clean close removes the journal file.
    Journal::remove(&board).unwrap();
    assert!(!Journal::path_for_board(&board).exists());
}

#[test]
fn journal_of_other_board_version_is_refused_and_kept() {
    let dir = tmp("mismatch");
    let board = dir.join("demo.kicad_pcb");
    let v1 = b"(kicad_pcb (version 20240108) (v 1))\n";
    std::fs::write(&board, v1).unwrap();
    let h1 = board_hash(v1);

    let mut j = Journal::create(&board, h1, 0).unwrap();
    j.append_record(&RecordPayload::Commit {
        rev: 1,
        timestamp_ms: 1000,
        author: 1,
        title: "edit".into(),
        ops: vec![1, 2, 3],
    })
    .unwrap();
    j.flush_and_sync().unwrap();
    drop(j);

    // Board file changed externally (different version/hash).
    let v2 = b"(kicad_pcb (version 20240108) (v 2))\n";
    std::fs::write(&board, v2).unwrap();
    let h2 = board_hash(v2);

    let err = Journal::read_records(&board, h2).unwrap_err();
    assert!(matches!(err, JournalError::BoardMismatch { .. }));
    // Journal is kept on disk, never deleted or applied.
    assert!(Journal::path_for_board(&board).exists());
    // Original hash still reads it cleanly.
    let (_, recs) = Journal::read_records(&board, h1).unwrap().unwrap();
    assert_eq!(recs.len(), 1);
}

// req: REQ_UI_183
#[test]
fn req_ui_183_autosaved_versions_added_to_history_only_when_enabled() {
    let dir = tmp("autosave_hist");
    let board = dir.join("demo.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)\n").unwrap();

    let now = Arc::new(AtomicU64::new(1_000_000));
    let c = now.clone();
    let hist = History::open_with_clock(&board, move || c.load(Ordering::Relaxed)).unwrap();

    // When disabled, interval ticks with unsaved changes do not add Autosave entries.
    let mut disabled = ticad_project::AutosaveHistoryPolicy::new(false, 60_000);
    assert!(
        disabled
            .maybe_record(now.load(Ordering::Relaxed), true, || "(kicad_pcb v1)".into(), &hist)
            .unwrap()
            .is_none()
    );
    now.store(1_120_000, Ordering::Relaxed);
    assert!(
        disabled
            .maybe_record(now.load(Ordering::Relaxed), true, || "(kicad_pcb v1)".into(), &hist)
            .unwrap()
            .is_none()
    );
    assert!(hist.list().unwrap().is_empty());

    // When enabled, nothing is added if there are no unsaved changes.
    let mut enabled = ticad_project::AutosaveHistoryPolicy::new(true, 60_000);
    assert!(
        enabled
            .maybe_record(now.load(Ordering::Relaxed), false, || "(kicad_pcb v1)".into(), &hist)
            .unwrap()
            .is_none()
    );
    assert!(hist.list().unwrap().is_empty());

    // First unsaved check arms the interval timer without recording immediately.
    assert!(
        enabled
            .maybe_record(now.load(Ordering::Relaxed), true, || "(kicad_pcb v1)".into(), &hist)
            .unwrap()
            .is_none()
    );
    assert!(hist.list().unwrap().is_empty());

    // Once the interval elapses, an Autosave entry is added.
    now.store(1_180_000, Ordering::Relaxed);
    let entry = enabled
        .maybe_record(now.load(Ordering::Relaxed), true, || "(kicad_pcb v1)".into(), &hist)
        .unwrap()
        .expect("autosave entry should be recorded");
    assert_eq!(entry.kind, HistoryKind::Autosave);
    assert_eq!(hist.list().unwrap().len(), 1);

    // Before the next interval elapses, no duplicate entry is added.
    now.store(1_210_000, Ordering::Relaxed);
    assert!(
        enabled
            .maybe_record(now.load(Ordering::Relaxed), true, || "(kicad_pcb v2)".into(), &hist)
            .unwrap()
            .is_none()
    );

    // Once the interval elapses again, another entry is added.
    now.store(1_240_000, Ordering::Relaxed);
    let entry2 = enabled
        .maybe_record(now.load(Ordering::Relaxed), true, || "(kicad_pcb v2)".into(), &hist)
        .unwrap()
        .expect("second autosave entry");
    assert_eq!(entry2.kind, HistoryKind::Autosave);
    assert_eq!(hist.list().unwrap().len(), 2);
}

#[test]
fn journal_never_written_on_ui_or_commit_thread() {
    let dir = tmp("thread_check");
    let board = dir.join("demo.kicad_pcb");
    let data = b"(kicad_pcb)\n";
    std::fs::write(&board, data).unwrap();
    let hash = board_hash(data);

    let syncs = Arc::new(Mutex::new(Vec::new()));
    let fs = Arc::new(RecordingFs {
        inner: RealJournalFs,
        syncs: syncs.clone(),
        forbidden_threads: vec!["ticad-ui".into(), "ticad-commit".into()],
    });

    let fs_clone = fs.clone();
    let board_clone = board.clone();
    let handle = std::thread::Builder::new()
        .name("ticad-journal".into())
        .spawn(move || {
            let mut j = Journal::create_with_fs(&board_clone, hash, 0, fs_clone).unwrap();
            j.append_record(&RecordPayload::Commit {
                rev: 1,
                timestamp_ms: 100,
                author: 0,
                title: "test".into(),
                ops: vec![1, 2, 3],
            })
            .unwrap();
            j.flush_and_sync().unwrap();
        })
        .unwrap();
    handle.join().unwrap();

    let recorded = syncs.lock().unwrap();
    assert_eq!(recorded.len(), 2);
    assert!(recorded.iter().all(|e| e.thread_name.as_deref() == Some("ticad-journal")));
}

#[test]
fn check_existing_removes_header_only_and_short_headers_regardless_of_hash() {
    let dir = tmp("check_existing_header_only");
    let board = dir.join("demo.kicad_pcb");
    let board_bytes = b"(kicad_pcb (version 20240108))\n";
    std::fs::write(&board, board_bytes).unwrap();
    let hash = board_hash(board_bytes);
    let other_hash = board_hash(b"(kicad_pcb (version 99999999))\n");
    let j_path = Journal::path_for_board(&board);

    // 1. Header-only, hash matches -> removed.
    {
        let mut j = Journal::create(&board, hash, 0).unwrap();
        j.flush_and_sync().unwrap();
    }
    assert!(j_path.exists());
    Journal::check_existing_with_fs(&board, hash, &RealJournalFs).unwrap();
    assert!(!j_path.exists(), "header-only matching journal should be removed");

    // 2. Header-only, hash mismatch -> removed.
    {
        let mut j = Journal::create(&board, other_hash, 0).unwrap();
        j.flush_and_sync().unwrap();
    }
    assert!(j_path.exists());
    Journal::check_existing_with_fs(&board, hash, &RealJournalFs).unwrap();
    assert!(!j_path.exists(), "header-only mismatched journal should be removed");

    // 3. Torn/short header with no records -> removed.
    std::fs::write(&j_path, b"TCJRNL01\x00\x01").unwrap();
    Journal::check_existing_with_fs(&board, hash, &RealJournalFs).unwrap();
    assert!(!j_path.exists(), "torn/short header should be removed");

    // 4. Journal with a record -> kept and reported.
    {
        let mut j = Journal::create(&board, hash, 0).unwrap();
        j.append_record(&RecordPayload::Commit {
            rev: 1,
            timestamp_ms: 100,
            author: 0,
            title: "edit".into(),
            ops: vec![1, 2, 3],
        })
        .unwrap();
        j.flush_and_sync().unwrap();
    }
    let err = Journal::check_existing_with_fs(&board, hash, &RealJournalFs).unwrap_err();
    assert!(matches!(err, JournalError::UnrecoveredRecords { .. }));
    assert!(j_path.exists(), "journal with records must be kept");
}

#[test]
fn compact_succeeds_when_stale_tmp_file_exists() {
    let dir = tmp("compact_stale_tmp");
    let board = dir.join("demo.kicad_pcb");
    let v1 = b"(kicad_pcb (version 20240108) (v 1))\n";
    std::fs::write(&board, v1).unwrap();
    let h1 = board_hash(v1);

    let mut j = Journal::create(&board, h1, 0).unwrap();
    j.append_record(&RecordPayload::Commit {
        rev: 1,
        timestamp_ms: 100,
        author: 0,
        title: "edit".into(),
        ops: vec![1, 2, 3],
    })
    .unwrap();
    j.flush_and_sync().unwrap();

    let tmp_name = format!(
        ".{}.tmp",
        j.path().file_name().unwrap().to_str().unwrap()
    );
    let tmp_path = j.path().parent().unwrap().join(tmp_name);
    std::fs::write(&tmp_path, b"stale tmp").unwrap();

    let v2 = b"(kicad_pcb (version 20240108) (v 2))\n";
    std::fs::write(&board, v2).unwrap();
    j.compact(board_hash(v2), 1).unwrap();
    assert!(!tmp_path.exists());
}
