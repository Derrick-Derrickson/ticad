//! Integration and command-parity tests for `edit.set` (T2.432, REQ_UI_157, REQ_UI_158).

use std::path::PathBuf;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::units::mm_f64;
use ticad_testkit::{corpus, parity};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_edit_bulk_{}_{tag}", std::process::id()));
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
fn edit_set_uses_selection_and_display_units() {
    let (_dir, mut e) = open_pic("sel_units");
    let reg = registry();

    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let t0_uuid = e.board().unwrap().tracks[0].uuid.clone();
    let w0 = e.board().unwrap().tracks[0].width;

    // Select both U1 (footprint) and t0 (track), then edit Width by +0.1mm.
    // U1 does not have Width so it is skipped and reported.
    reg.selection().replace(vec![u1_uuid, t0_uuid.clone()]);
    let r = reg.invoke(
        &mut e,
        "edit.set",
        Params::new().text("name", "Width").text("value", "+0.1mm"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("1 item(s)"), "{}", r.text);
    assert!(r.text.contains("skipped 1"), "{}", r.text);
    let b = e.board().unwrap();
    let t = b.tracks.get(b.tracks.by_uuid(&t0_uuid).unwrap()).unwrap();
    assert_eq!(t.width, w0 + mm_f64(0.1));
}

#[test]
fn edit_set_parity_relative_and_pattern() {
    let pic = corpus("pic_programmer");
    parity(
        &pic,
        "edit.set",
        Params::new()
            .text("name", "Reference")
            .text("value", "s/^U([0-9]+)$/UX$1/")
            .text("items", "U1 U2"),
    );

    let mut p = Params::new();
    p.0.insert("name".into(), Value::Text("Value".into()));
    p.0.insert("value".into(), Value::Text("s/^(.*)$/MOD_$1/".into()));
    p.0.insert("items".into(), Value::Text("U3".into()));
    parity(&pic, "edit.set", p);
}
