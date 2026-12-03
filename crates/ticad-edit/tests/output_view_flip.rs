//! Acceptance tests for T2.531 Output origin and top-view coordinates (REQ_UI_012).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_out_flip_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus_board_copy(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board pic_programmer not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn read_dir_bytes(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut map = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            map.insert(name, std::fs::read(&path).unwrap());
        }
    }
    map
}

// req: REQ_UI_012
#[test]
fn req_ui_012_outputs_byte_identical_with_view_flipped_and_unflipped() {
    let (dir, board_path) = corpus_board_copy("req_ui_012");

    // Configure user-origin drill, position, and template placement outputs in ticad.toml.
    let toml_cfg = r#"
[[output]]
generator = "excellon"
origin = "user"

[[output]]
generator = "position"
origin = "user"

[[output]]
generator = "placement"
file = "{board}-custom-place.csv"
origin = "user"
columns = [["Ref", "{ref}"], ["X", "{x:.4}"], ["Y", "{y:.4}"], ["YUp", "{y_up:.4}"], ["Side", "{side}"]]
"#;
    std::fs::write(dir.0.join("ticad.toml"), toml_cfg).unwrap();

    let reg = registry();
    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();

    let out_unflipped = dir.0.join("out_unflipped");
    let out_flipped = dir.0.join("out_flipped");

    assert!(!reg.view().is_flipped(), "view must start unflipped");
    let r1 = reg.invoke(
        &mut engine,
        "fab.export",
        Params::new().text("path", out_unflipped.to_string_lossy().as_ref()),
    );
    assert!(!r1.is_error, "unflipped fab.export failed: {}", r1.text);

    // Flip the view in editor state.
    let flip_reply = reg.invoke(&mut engine, "view.flip", Params::new());
    assert!(!flip_reply.is_error, "view.flip failed: {}", flip_reply.text);
    assert!(reg.view().is_flipped(), "view must be flipped after view.flip");

    let r2 = reg.invoke(
        &mut engine,
        "fab.export",
        Params::new().text("path", out_flipped.to_string_lossy().as_ref()),
    );
    assert!(!r2.is_error, "flipped fab.export failed: {}", r2.text);

    let files_unflipped = read_dir_bytes(&out_unflipped);
    let files_flipped = read_dir_bytes(&out_flipped);

    assert!(!files_unflipped.is_empty(), "expected fabrication output files");
    assert!(
        files_unflipped.contains_key("pic_programmer-PTH.drl")
            && files_unflipped.contains_key("pic_programmer-pos.csv")
            && files_unflipped.contains_key("pic_programmer-custom-place.csv")
            && files_unflipped.contains_key("pic_programmer-F_Cu.gbr"),
        "missing expected output files: {:?}",
        files_unflipped.keys().collect::<Vec<_>>()
    );

    assert_eq!(
        files_unflipped.keys().collect::<Vec<_>>(),
        files_flipped.keys().collect::<Vec<_>>(),
        "output file list must be identical when view is flipped"
    );
    for (name, unflipped_bytes) in &files_unflipped {
        let flipped_bytes = &files_flipped[name];
        assert_eq!(
            unflipped_bytes, flipped_bytes,
            "output file {name} differed when view was flipped"
        );
    }
}
