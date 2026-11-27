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

/// A directory for one test's files, removed when the guard drops (also on panic).
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-refboard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn refboard_small_loads_and_has_requested_counts() {
    let dir = Scratch::new("small");
    let p = dir.0.join("ref.kicad_pcb");
    ticad_agent::refboard::write(&small(), &p).unwrap();
    let (b, _) = ticad_model::load(&p).unwrap();
    assert_eq!(b.footprints.len(), 60);
    assert_eq!(b.tracks.len(), 400);
    assert_eq!(b.copper_layers().iter().count(), 8);
    assert!(b.nets.len() > 30);
    assert!(!b.zones.is_empty());
    let spans: std::collections::HashSet<_> = b.vias.iter().map(|v| v.layers).collect();
    assert!(spans.len() >= 3, "{spans:?}");
}

/// Writes `spec` into a scratch directory; the guard keeps the directory until the test ends.
fn load_written(spec: &RefSpec, name: &str) -> (ticad_model::Board, std::path::PathBuf, Scratch) {
    let dir = Scratch::new(name);
    let p = dir.0.join("ref.kicad_pcb");
    ticad_agent::refboard::write(spec, &p).unwrap();
    (ticad_model::load(&p).unwrap().0, p, dir)
}

#[test]
fn refboard_written_files_are_byte_identical() {
    let (_, a, _da) = load_written(&small(), "da");
    let (_, b, _db) = load_written(&small(), "db");
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
}

#[test]
fn refboard_default_layer_count_is_valid_and_drc_clean() {
    let spec = RefSpec { components: 120, tracks: 800, seed: 3, ..RefSpec::default() };
    let (b, p, _dir) = load_written(&spec, "def");
    assert_eq!(spec.layers, ticad_agent::refboard::MAX_LAYERS);
    assert_eq!(b.copper_layers().iter().count(), spec.layers);
    assert_eq!(b.tracks.len(), 800);
    let copper = b.copper_layers();
    assert!(b.tracks.iter().all(|t| t.layer.is_copper() && copper.iter().any(|l| l == t.layer)));
    assert!(b.vias.iter().all(|v| v.layers.0.is_copper() && v.layers.1.is_copper()));
    // Signal-net through vias cross the planes.
    let gnd = b.nets.iter().position(|n| n == "GND");
    let through = |v: &&ticad_model::Via| v.layers == (ticad_model::LayerId::F_CU, ticad_model::LayerId::B_CU);
    assert!(b.vias.iter().filter(through).any(|v| Some(v.net.0 as usize) != gnd));
    let mut e = ticad_engine::Engine::new();
    e.open(&p).unwrap();
    let report = e.drc(None, 1000).unwrap();
    for bad in ["shorting_items", "clearance", "copper_edge_clearance", "track_width"] {
        assert!(!report.contains(bad), "{bad}: {report}");
    }
}

#[test]
fn refboard_layer_count_is_clamped_to_the_model_limit() {
    let spec = RefSpec { components: 10, tracks: 40, layers: 50, seed: 1 };
    let (b, _, _dir) = load_written(&spec, "clamp");
    assert_eq!(b.copper_layers().iter().count(), ticad_agent::refboard::MAX_LAYERS);
    assert!(b.tracks.iter().all(|t| t.layer.is_copper()));
}
