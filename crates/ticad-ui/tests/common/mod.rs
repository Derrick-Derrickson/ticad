#![allow(dead_code, unused_imports)]

use std::path::{Path, PathBuf};
pub use ticad_ui::testkit::{
    compare_screenshots, AccessibleNode, CompareResult, CompareTolerance, DeviceKind, Screenshot,
    UiTestKit,
};

/// Locate the repository root by searching upwards for `corpus/boards`.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards not found")
        .to_path_buf()
}

/// Return the path to a read-only corpus board file under `corpus/boards/`.
pub fn corpus_board(rel_path: &str) -> PathBuf {
    workspace_root().join("corpus/boards").join(rel_path)
}

/// Return the path to a golden image under `corpus/golden/`.
pub fn golden_path(rel_path: &str) -> PathBuf {
    workspace_root().join("corpus/golden").join(rel_path)
}

/// Start a headless `UiTestKit` without a board at the given size.
pub fn start_shell(size: [u32; 2]) -> UiTestKit {
    UiTestKit::new(None, size).expect("headless UiTestKit starts on lavapipe")
}

/// Start a headless `UiTestKit` with a temporary copy of a corpus `.kicad_pcb` board.
pub fn start_with_corpus(rel_pcb_path: &str, size: [u32; 2]) -> UiTestKit {
    UiTestKit::with_corpus_board(&corpus_board(rel_pcb_path), size)
        .expect("headless UiTestKit opens corpus board copy on lavapipe")
}

/// Assert that a region of the current screenshot matches a golden PNG within `tol`.
pub fn assert_region_matches_golden(
    kit: &UiTestKit,
    rect: egui::Rect,
    golden_rel: &str,
    tol: &CompareTolerance,
) {
    let path = golden_path(golden_rel);
    let res = kit
        .compare_region_with_golden(rect, &path, tol)
        .expect("compare region with golden");
    assert!(
        res.matches,
        "region {rect:?} did not match golden {}: differing_pixels={}/{} ({:.4}), max_channel_delta={}, size_mismatch={:?}",
        path.display(),
        res.differing_pixels,
        res.total_pixels,
        res.diff_fraction,
        res.max_channel_delta,
        res.size_mismatch,
    );
}

/// A new empty board in a temp directory, opened in a `HeadlessShell` so the canvas (not the
/// "No board open" start page) is shown. The directory is removed on drop.
pub struct TempBoard {
    dir: PathBuf,
}

impl TempBoard {
    pub fn open_in(shell: &mut ticad_ui::app::HeadlessShell, tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pcb = dir.join("board.kicad_pcb");
        let cmd = format!("board.new path=\"{}\"", pcb.display());
        let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, &cmd).expect("exec board.new");
        assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
        shell.shell.state.poll_changes();
        Self { dir }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
