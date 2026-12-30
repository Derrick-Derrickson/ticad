//! These are tests of the engine `diff`. The general board comparison supplies the counts.

use std::path::PathBuf;

use ticad_engine::Engine;
use ticad_model::compare::{compare, Section};

struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// This function copies a corpus board and opens the copy in an engine.
fn open(test: &str) -> (TmpDir, PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!("ticad-diff-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
    for file in ["pic_programmer.kicad_pcb", "pic_programmer.kicad_pro"] {
        std::fs::write(dir.join(file), std::fs::read(source.join(file)).unwrap()).unwrap();
    }
    let board = dir.join("pic_programmer.kicad_pcb");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    (TmpDir(dir), board, e)
}

fn edit(e: &mut Engine) {
    let at = e.board().unwrap().footprint("R1").unwrap().pos;
    e.place("R1", Some(at.x as f64 / 1e6 + 1.0), None, None).unwrap();
    let angle = e.board().unwrap().footprint("R2").unwrap().angle;
    e.place("R2", None, None, Some(angle + 45.0)).unwrap();
    e.rip_net("/DATA-RB7").unwrap();
}

#[test]
fn existing_checkpoint_diff_reply_unchanged() {
    let (_dir, _, mut e) = open("reply");
    e.checkpoint("before").unwrap();
    assert_eq!(e.diff("before").unwrap(), "vs 'before': tracks +0 -0, vias 6 -> 6, footprints moved 0, unrouted 0 -> 0");
    edit(&mut e);
    assert_eq!(e.diff("before").unwrap(), "vs 'before': tracks +0 -34, vias 6 -> 3, footprints moved 2, unrouted 0 -> 6");
    assert_eq!(e.diff("missing").unwrap_err().0, "no checkpoint 'missing'");
}

#[test]
fn diff_accepts_a_board_file_as_the_other_side() {
    let (_dir, board, mut e) = open("file");
    e.checkpoint("before").unwrap();
    edit(&mut e);
    let name = board.to_str().unwrap();
    // The file on disk still matches the checkpoint.
    assert_eq!(e.diff(name).unwrap(), e.diff("before").unwrap().replace("'before'", &format!("'{name}'")));
    let missing = board.with_file_name("none.kicad_pcb");
    let missing = missing.to_str().unwrap();
    assert_eq!(e.diff(missing).unwrap_err().0, format!("no checkpoint '{missing}'"));
}

#[test]
fn compare_lists_a_turned_footprint_once() {
    let (_dir, _, mut e) = open("turn");
    let a = e.board().unwrap().clone();
    let angle = a.footprint("R2").unwrap().angle;
    e.place("R2", None, None, Some(angle + 45.0)).unwrap();
    let d = compare(&a, e.board().unwrap());
    let got: Vec<_> = d.entries.iter().map(|x| (x.section, x.name.as_str(), x.props.iter().map(|p| p.name.as_str()).collect::<Vec<_>>())).collect();
    assert_eq!(got, [(Section::Object, "R2", vec!["Orientation"])]);
}
