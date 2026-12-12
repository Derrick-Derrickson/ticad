//! Terse route replies: an accepted step is a 28x28 image and nothing else; a rejection keeps
//! its full text.
use std::path::{Path, PathBuf};
use ticad_engine::Engine;

/// A temporary copy of the pic_programmer corpus board: the tests edit it, and an edited board
/// gets a recovery journal beside it, which must not land in the corpus.
struct BoardCopy {
    dir: PathBuf,
    board: PathBuf,
}

impl BoardCopy {
    fn new(tag: &str) -> BoardCopy {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
        let dir = std::env::temp_dir().join(format!("ticad-terse-route-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["kicad_pcb", "kicad_pro", "kicad_prl"] {
            let f = src.join(format!("pic_programmer.{ext}"));
            if f.exists() {
                std::fs::copy(&f, dir.join(format!("pic_programmer.{ext}"))).unwrap();
            }
        }
        let board = dir.join("pic_programmer.kicad_pcb");
        BoardCopy { dir, board }
    }
}

impl Drop for BoardCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn png_size(png: &[u8]) -> (u32, u32) {
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    (be(16), be(20))
}

#[test]
fn accepted_steps_are_a_tiny_image_only() {
    let tmp = BoardCopy::new("terse");
    let mut e = Engine::new();
    e.open(&tmp.board).unwrap();
    e.route_image.terse = true;
    e.rip_net("/DATA-RB7").unwrap();
    e.route_begin("U1.5", Some("F.Cu"), None, None).unwrap();
    // Down the free channel beside U6.8.
    let r = e.route_to(188.73, 118.0).unwrap();
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.is_empty(), "accepted step has text: {}", r.text);
    assert_eq!(png_size(r.png.as_ref().expect("image")), (28, 28));
    if let Some(p) = std::env::var_os("TERSE_DUMP") {
        std::fs::write(p, r.png.as_ref().unwrap()).unwrap();
    }
    // Straight through another net's pad: rejected, with the reason in text.
    let r = e.route_to(186.69, 120.65).unwrap();
    assert!(r.is_error);
    assert!(r.text.contains("REJECT") && r.text.contains("furthest legal point"), "{}", r.text);
    // Full replies come back when terse is off.
    e.route_image.terse = false;
    let r = e.route_to(188.73, 121.9).unwrap();
    assert!(r.text.starts_with("ACCEPT"), "{}", r.text);
}

#[test]
fn route_begin_reuses_pipeline_copper_index() {
    let tmp = BoardCopy::new("reuse");
    let mut e = Engine::new();
    e.open(&tmp.board).unwrap();
    let ix = e.item_index().unwrap();
    e.route_begin("U1.5", Some("F.Cu"), None, None).unwrap();
    let route = e.route.as_ref().expect("active route");
    let snap = route.snapshot().expect("route has attached snapshot");
    let snap_idx = snap.index().expect("snapshot has Part::Index attached");
    assert!(
        std::sync::Arc::ptr_eq(snap_idx, &ix.copper_arc()),
        "route_begin must reuse pipeline's CopperIndex without rebuilding"
    );
    assert!(snap.connectivity().is_some(), "snapshot has Part::Connectivity attached");
}
