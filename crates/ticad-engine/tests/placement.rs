use std::path::{Path, PathBuf};
use ticad_engine::Engine;

/// Remove the temporary directory on drop, also when an assertion fails.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn airwire(s: &str) -> f64 {
    s.split("airwire ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap()
}
fn overlaps(s: &str) -> usize {
    s.split("courtyard overlaps ").nth(1).unwrap().split([' ', '\n']).next().unwrap().parse().unwrap()
}

#[test]
fn placement_score_tracks_airwire_and_courtyard_overlaps() {
    // The corpus root is `TICAD_CORPUS` when set (a worktree may not have the corpus checked out).
    let root = std::env::var_os("TICAD_CORPUS").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
    // Work on a copy, so nothing can write the corpus board.
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-placement-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(root.join("boards/pic_programmer/pic_programmer.kicad_pcb"), &path).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    let before = e.placement_score(5).unwrap();
    // Pull U3 far away: more airwire, and it lands on other parts.
    e.place("U3", Some(140.0), Some(60.0), None).unwrap();
    let after = e.placement_score(5).unwrap();
    assert!(airwire(&after) > airwire(&before), "{before}\n{after}");
    assert!(overlaps(&after) > overlaps(&before), "{before}\n{after}");
    assert!(after.contains("U3/") || after.contains("/U3"));
    // Undo restores the original score exactly.
    e.undo().unwrap();
    assert_eq!(e.placement_score(5).unwrap(), before);
}
