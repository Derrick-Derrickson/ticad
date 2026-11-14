use ticad_agent::refboard::{generate, RefSpec};

fn small() -> RefSpec {
    RefSpec { components: 60, tracks: 400, layers: 8, seed: 7 }
}

#[test]
fn refboard_is_deterministic() {
    assert_eq!(generate(&small()), generate(&small()));
    let other = RefSpec { seed: 8, ..small() };
    assert_ne!(generate(&small()), generate(&other));
}

#[test]
fn refboard_small_loads_and_has_requested_counts() {
    let dir = std::env::temp_dir().join(format!("ticad-refboard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("ref.kicad_pcb");
    ticad_agent::refboard::write(&small(), &p).unwrap();
    let (b, _) = ticad_model::load(&p).unwrap();
    assert_eq!(b.footprints.len(), 60);
    assert_eq!(b.tracks.len(), 400);
    assert_eq!(b.copper_layers().iter().count(), 8);
    assert!(b.nets.len() > 30);
    assert!(!b.zones.is_empty() && b.zones.iter().all(|z| !z.fills.is_empty()));
    let spans: std::collections::HashSet<_> = b.vias.iter().map(|v| v.layers).collect();
    assert!(spans.len() >= 3, "{spans:?}");
    std::fs::remove_dir_all(&dir).ok();
}
