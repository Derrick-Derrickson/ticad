use std::path::Path;
use ticad_engine::Engine;

fn airwire(s: &str) -> f64 {
    s.split("airwire ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap()
}
fn overlaps(s: &str) -> usize {
    s.split("courtyard overlaps ").nth(1).unwrap().split([' ', '\n']).next().unwrap().parse().unwrap()
}

#[test]
fn placement_score_tracks_airwire_and_courtyard_overlaps() {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb")).unwrap();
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
