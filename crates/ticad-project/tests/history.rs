use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use ticad_project::{History, HistoryKind, HistoryLimits};

/// A temporary directory removed when dropped.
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
    let d = std::env::temp_dir().join(format!("ticad-history-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn fake_clock(initial_ms: u64) -> (Arc<AtomicU64>, impl Fn() -> u64 + Send + Sync + 'static) {
    let now = Arc::new(AtomicU64::new(initial_ms));
    let c = now.clone();
    (now, move || c.load(Ordering::Relaxed))
}

// req: REQ_UI_182
#[test]
fn req_ui_182_each_save_adds_timestamped_version() {
    let dir = tmp("each_save");
    let board = dir.join("demo.kicad_pcb");
    let initial_board = "(kicad_pcb (version 20240108) (title \"initial\"))\n";
    std::fs::write(&board, initial_board).unwrap();

    let (now, clock) = fake_clock(1_700_000_000_000);
    let hist = History::open_with_clock(&board, clock).unwrap();

    let v1 = "(kicad_pcb (version 20240108) (title \"v1\"))\n";
    let e1 = hist.record(v1, HistoryKind::Save).unwrap();

    now.store(1_700_000_060_000, Ordering::Relaxed);
    let v2 = "(kicad_pcb (version 20240108) (title \"v2\"))\n";
    let e2 = hist.record(v2, HistoryKind::Save).unwrap();

    now.store(1_700_000_120_000, Ordering::Relaxed);
    let v3 = "(kicad_pcb (version 20240108) (title \"v3\"))\n";
    let e3 = hist.record(v3, HistoryKind::Autosave).unwrap();

    let list = hist.list().unwrap();
    assert_eq!(list.len(), 3);
    // Newest first.
    assert_eq!(list[0].id, e3.id);
    assert_eq!(list[0].timestamp_ms, 1_700_000_120_000);
    assert_eq!(list[0].kind, HistoryKind::Autosave);

    assert_eq!(list[1].id, e2.id);
    assert_eq!(list[1].timestamp_ms, 1_700_000_060_000);
    assert_eq!(list[1].kind, HistoryKind::Save);

    assert_eq!(list[2].id, e1.id);
    assert_eq!(list[2].timestamp_ms, 1_700_000_000_000);
    assert_eq!(list[2].kind, HistoryKind::Save);

    assert_eq!(hist.read(&e1.id).unwrap(), v1);
    assert_eq!(hist.read(&e2.id).unwrap(), v2);
    assert_eq!(hist.read(&e3.id).unwrap(), v3);

    // No VCS directory created, and board file is never overwritten by the store.
    assert!(!dir.join(".git").exists());
    assert!(!hist.dir().join(".git").exists());
    assert_eq!(std::fs::read_to_string(&board).unwrap(), initial_board);
}

#[test]
fn history_stores_identical_versions_once() {
    let dir = tmp("dedup");
    let board = dir.join("dedup.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)\n").unwrap();

    let (now, clock) = fake_clock(10_000);
    let hist = History::open_with_clock(&board, clock).unwrap();

    let text = "(kicad_pcb (version 20240108) (general (thickness 1.6)))\n";
    let e1 = hist.record(text, HistoryKind::Save).unwrap();
    now.store(20_000, Ordering::Relaxed);
    let e2 = hist.record(text, HistoryKind::Autosave).unwrap();
    now.store(30_000, Ordering::Relaxed);
    let e3 = hist.record(text, HistoryKind::Save).unwrap();

    assert_ne!(e1.id, e2.id);
    assert_ne!(e2.id, e3.id);
    assert_eq!(e1.blob, e2.blob);
    assert_eq!(e2.blob, e3.blob);

    // All three timeline entries exist, but only one compressed blob file is on disk.
    assert_eq!(hist.list().unwrap().len(), 3);
    let blobs_dir = hist.dir().join("blobs");
    let blob_files: Vec<_> = std::fs::read_dir(&blobs_dir)
        .unwrap()
        .map(|r| r.unwrap().file_name())
        .collect();
    assert_eq!(blob_files.len(), 1);
    assert_eq!(hist.read(&e1.id).unwrap(), text);
    assert_eq!(hist.read(&e2.id).unwrap(), text);
    assert_eq!(hist.read(&e3.id).unwrap(), text);
}

#[test]
fn history_survives_damaged_index() {
    let dir = tmp("damaged_index");
    let board = dir.join("repair.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)\n").unwrap();

    let (now, clock) = fake_clock(1_000);
    let hist = History::open_with_clock(&board, clock).unwrap();

    let a = "(kicad_pcb (title \"A\"))\n";
    let b = "(kicad_pcb (title \"B\"))\n";
    let e1 = hist.record(a, HistoryKind::Save).unwrap();
    now.store(2_000, Ordering::Relaxed);
    let e2 = hist.record(b, HistoryKind::Autosave).unwrap();

    // Corrupt the index file with invalid JSON.
    let index_path = hist.dir().join("index.json");
    std::fs::write(&index_path, "{corrupt json!!!").unwrap();

    let list = hist.list().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, e2.id);
    assert_eq!(list[1].id, e1.id);
    assert_eq!(hist.read(&e1.id).unwrap(), a);
    assert_eq!(hist.read(&e2.id).unwrap(), b);

    // Also survives a deleted index file.
    std::fs::remove_file(&index_path).unwrap();
    let list2 = hist.list().unwrap();
    assert_eq!(list2.len(), 2);
    assert!(index_path.exists(), "index.json should be rebuilt");
}

#[test]
fn history_limits_bound_age_and_size_and_gc_blobs() {
    let dir = tmp("limits");
    let board = dir.join("bounded.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)\n").unwrap();

    let (now, clock) = fake_clock(1_000_000);
    let mut hist = History::open_with_clock(&board, clock).unwrap();
    hist.set_limits(HistoryLimits {
        max_bytes: None,
        max_age_secs: Some(60),
        max_entries: None,
    });

    // Record at t=1_000s, t=1_030s, t=1_100s (so t=1_000s and t=1_030s are >60s old at t=1_100s).
    let old_text = "(kicad_pcb (title \"old-unique-content-1\"))\n";
    let mid_text = "(kicad_pcb (title \"mid-unique-content-2\"))\n";
    let new_text = "(kicad_pcb (title \"new-unique-content-3\"))\n";
    hist.record(old_text, HistoryKind::Save).unwrap();
    now.store(1_030_000, Ordering::Relaxed);
    hist.record(mid_text, HistoryKind::Save).unwrap();
    now.store(1_100_000, Ordering::Relaxed);
    let newest = hist.record(new_text, HistoryKind::Save).unwrap();

    let list = hist.list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, newest.id);

    // Unreferenced blobs from pruned entries were garbage-collected.
    let blob_count = std::fs::read_dir(hist.dir().join("blobs")).unwrap().count();
    assert_eq!(blob_count, 1);

    // Now test max_bytes: each distinct compressed blob is ~50-70 bytes.
    // Set the limit to hold two blobs but not three.
    let blob_size = newest.compressed_bytes;
    let max_bytes = blob_size * 2 + 20;
    hist.set_limits(HistoryLimits {
        max_bytes: Some(max_bytes),
        max_age_secs: None,
        max_entries: None,
    });

    now.store(1_101_000, Ordering::Relaxed);
    let e2 = hist.record("(kicad_pcb (title \"second-unique-blob\"))\n", HistoryKind::Save).unwrap();
    now.store(1_102_000, Ordering::Relaxed);
    let e3 = hist.record("(kicad_pcb (title \"third-unique-blob\"))\n", HistoryKind::Save).unwrap();

    assert!(e2.compressed_bytes + e3.compressed_bytes <= max_bytes);
    assert!(newest.compressed_bytes + e2.compressed_bytes + e3.compressed_bytes > max_bytes);

    let list = hist.list().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, e3.id);
    assert_eq!(list[1].id, e2.id);
    let total_blob_bytes: u64 = std::fs::read_dir(hist.dir().join("blobs"))
        .unwrap()
        .map(|r| r.unwrap().metadata().unwrap().len())
        .sum();
    assert!(total_blob_bytes <= max_bytes);
}

#[test]
fn history_leaves_no_temp_files_and_errors_on_missing_id() {
    let dir = tmp("atomic");
    let board = dir.join("app.v1.2.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)\n").unwrap();

    let (_now, clock) = fake_clock(5_000);
    let hist = History::open_with_clock(&board, clock).unwrap();
    hist.record("(kicad_pcb (title \"one\"))\n", HistoryKind::Save).unwrap();

    assert!(hist.read("nonexistent-id").is_err());

    for sub in [hist.dir().to_path_buf(), hist.dir().join("blobs"), hist.dir().join("entries")] {
        for entry in std::fs::read_dir(sub).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.contains(".tmp"), "leftover temp file: {name}");
        }
    }
}
