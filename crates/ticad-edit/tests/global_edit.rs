//! Integration and command-parity tests for `edit.global` (T2.433,
//! REQ_UI_159, REQ_UI_160, REQ_RTE_088).

use std::path::PathBuf;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::layer::LayerId;
use ticad_model::units::mm_f64;
use ticad_testkit::{corpus, parity};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_edit_global_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_pic(tag: &str) -> (TmpDir, Engine) {
    let dir = TmpDir::new(tag);
    let dst = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(corpus("pic_programmer"), &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    (dir, e)
}

#[test]
fn edit_global_uses_selection_and_is_one_undo_step() {
    let (_dir, mut e) = open_pic("sel_undo");
    let reg = registry();

    let t0_uuid = e.board().unwrap().tracks[0].uuid.clone();
    let w0 = e.board().unwrap().tracks[0].width;
    let w1 = e.board().unwrap().tracks[1].width;

    reg.selection().replace(vec![t0_uuid.clone()]);
    let r = reg.invoke(
        &mut e,
        "edit.global",
        Params::new()
            .text("kind", "tracks")
            .text("scope", "selection")
            .text("name", "Width")
            .text("value", "0.45mm"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("matched 1"), "{}", r.text);
    assert!(r.text.contains("changed 1"), "{}", r.text);

    let b = e.board().unwrap();
    assert_eq!(
        b.tracks.get(b.tracks.by_uuid(&t0_uuid).unwrap()).unwrap().width,
        mm_f64(0.45)
    );
    assert_eq!(b.tracks[1].width, w1);

    e.undo().unwrap();
    let b = e.board().unwrap();
    assert_eq!(
        b.tracks.get(b.tracks.by_uuid(&t0_uuid).unwrap()).unwrap().width,
        w0
    );
}

#[test]
fn edit_global_parity_tracks_vias_and_graphics() {
    let pic = corpus("pic_programmer");
    parity(
        &pic,
        "edit.global",
        Params::new()
            .text("kind", "tracks")
            .text("scope", "layer=F.Cu")
            .text("name", "Width")
            .text("value", "0.35mm"),
    );
    parity(
        &pic,
        "edit.global",
        Params::new()
            .text("kind", "vias")
            .text("scope", "all")
            .text("name", "Diameter")
            .text("value", "0.85mm"),
    );
    parity(
        &pic,
        "edit.global",
        Params::new()
            .text("kind", "graphics")
            .text("scope", "layer=Edge.Cuts")
            .text("name", "Width")
            .text("value", "0.25mm"),
    );

    // Verify Layer property on tracks also works through the registry.
    let (_dir, mut e) = open_pic("track_layer");
    let reg = registry();
    let r = reg.invoke(
        &mut e,
        "edit.global",
        Params::new()
            .text("kind", "tracks")
            .text("scope", "layer=F.Cu")
            .text("name", "Layer")
            .text("value", "B.Cu"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(e.board().unwrap().tracks.iter().all(|t| t.layer == LayerId::B_CU));
}
