//! Finishing: route what is left on a board, ripping up other nets where needed, without adding
//! violations; the whole thing is one undoable change.
use std::path::Path;
use ticad_engine::Engine;

fn counts(e: &mut Engine) -> (usize, String) {
    let d = e.drc(None, 20).unwrap();
    let first = d.lines().next().unwrap().to_owned();
    let new: usize = first.split(" new since the board was opened").next().unwrap().rsplit(' ').next().unwrap().parse().unwrap();
    (new, d)
}

/// The board the model left at 14 unrouted connections in the Phase 3 run: dense, and some
/// connections only fit after other nets move.
#[test]
fn finish_rips_up_and_reroutes_on_a_dense_board() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route-interf_u/interf_u.kicad_pcb");
    let dir = std::env::temp_dir().join(format!("ticad-finish-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for ext in ["kicad_pcb", "kicad_pro"] {
        std::fs::copy(src.with_extension(ext), dir.join(format!("interf_u.{ext}"))).unwrap();
    }
    let mut e = Engine::new();
    let pcb = dir.join("interf_u.kicad_pcb");
    e.open(&pcb).unwrap();
    // Refresh pre-existing zone fills with the current zone filler so pre-existing starved
    // thermals (revealed by T2.457 dropping stub spokes) are part of the DRC baseline.
    e.fill_zones().unwrap();
    e.save(None).unwrap();
    e.open(&pcb).unwrap();
    let tracks0 = e.board().unwrap().tracks.len();
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    let r = e.finish(60.0, true).unwrap();
    eprintln!("{r}");
    let by_rip: usize = r.split(" by ripping up").next().unwrap().rsplit(' ').next().unwrap().parse().unwrap();
    assert!(by_rip >= 1, "nothing was routed by ripping up");
    let after = ticad_engine::unrouted_count(e.board().unwrap());
    assert!(after < before, "unrouted {before} -> {after}");
    // Nothing new is wrong once zones are refilled (finish leaves them refilled already).
    e.fill_zones().unwrap();
    let (new, d) = counts(&mut e);
    let only_unconnected = d.lines().filter(|l| l.starts_with('#') && !l.contains("[pre-existing]")).all(|l| l.contains("unconnected"));
    assert!(new == 0 || only_unconnected, "new violations after finish:\n{d}");
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), after, "refill changed connectivity");
    // One undo step (plus the refill) takes it all back.
    e.undo().unwrap();
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().tracks.len(), tracks0);
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), before);
    let _ = std::fs::remove_dir_all(&dir);
}
