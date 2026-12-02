use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_project::{History, HistoryKind};

/// Remove the temporary directory on drop, also when an assertion fails.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_UI_182
#[test]
fn req_ui_182_engine_save_records_timestamped_version() {
    let root = std::env::var_os("TICAD_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-engine-history-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();

    let board = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(root.join("boards/pic_programmer/pic_programmer.kicad_pcb"), &board).unwrap();

    let mut engine = Engine::new();
    engine.open(&board).unwrap();

    let out1 = engine.save(None).unwrap();
    assert!(out1.starts_with("saved "), "{out1}");
    assert!(!out1.contains("WARNING:"), "{out1}");
    let saved1 = std::fs::read_to_string(&board).unwrap();

    engine.place("U3", Some(140.0), Some(60.0), None).unwrap();

    let out2 = engine.save(None).unwrap();
    assert!(out2.starts_with("saved "), "{out2}");
    assert!(!out2.contains("WARNING:"), "{out2}");
    let saved2 = std::fs::read_to_string(&board).unwrap();
    assert_ne!(saved1, saved2);

    let hist = History::open(&board).unwrap();
    let list = hist.list().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].kind, HistoryKind::Save);
    assert_eq!(list[1].kind, HistoryKind::Save);
    assert!(list[0].timestamp_ms > 0);
    assert!(list[1].timestamp_ms > 0);
    assert!(list[0].timestamp_ms >= list[1].timestamp_ms);
    assert_eq!(hist.read(&list[0].id).unwrap(), saved2);
    assert_eq!(hist.read(&list[1].id).unwrap(), saved1);
}
