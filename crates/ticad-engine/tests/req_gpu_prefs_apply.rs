//! A change of `gpu.compute_adapters` reaches the next DRC without a restart (T3.079, REQ_UI_298).
//! This file holds one test: it changes the process-wide adapter preferences.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticad_core::jobs::Jobs;
use ticad_core::ops::Op;
use ticad_engine::Engine;
use ticad_gpu::pool::{prefs_generation, set_adapter_prefs, AdapterPrefs};
use ticad_model::{LayerId, NetId, Point, Track, TrackGeom};

/// Removes the temporary board directory when the test ends.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A board with more than 20,000 copper items, which `auto` searches on the GPU.
fn large_board() -> (PathBuf, TempDir) {
    let dir = std::env::temp_dir().join(format!("ticad-gpu-prefs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut text = String::from(
        "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n  (net 0 \"\")\n",
    );
    for i in 0..20_100 {
        let (x, y) = (10 + i % 150, 10 + i / 150);
        writeln!(text, "  (segment (start {x} {y}) (end {x}.5 {y}) (width 0.2) (layer \"F.Cu\") (net 0) (uuid \"00000000-0000-4000-8000-{i:012}\"))").unwrap();
    }
    text.push_str(")\n");
    let pcb = dir.join("large.kicad_pcb");
    std::fs::write(&pcb, text).unwrap();
    (pcb, TempDir(dir))
}

fn add_track(e: &mut Engine, y: f64) {
    let track = Track {
        geom: TrackGeom::Segment { a: Point::mm(300.0, y), b: Point::mm(302.0, y) },
        width: 200_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: String::new(),
    };
    e.apply(vec![Op::AddTrack(track)]).unwrap();
}

/// Wait until the online stage has searched over a pool of `generation`.
fn wait_online_generation(e: &Engine, generation: u64) {
    let t0 = Instant::now();
    while e.drc_pool_generations().1 != Some(generation) {
        assert!(t0.elapsed() < Duration::from_secs(120), "online DRC used {:?}, not generation {generation}", e.drc_pool_generations().1);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The incremental check, as `check.drc` runs it, then the report that says how it was computed.
fn incremental_check(e: &mut Engine, dir: &TempDir) {
    let report = dir.0.join("report.txt");
    e.write_drc_report(&report, ticad_drc::ReportFormat::Text).unwrap();
    let text = std::fs::read_to_string(&report).unwrap();
    assert!(text.contains("incremental:"), "not an incremental check: {}", text.lines().take(5).collect::<Vec<_>>().join(" / "));
}

// req: REQ_UI_298
#[test]
fn req_ui_298_compute_adapter_change_applies_to_the_next_checks() {
    if std::env::var("TICAD_DRC").is_ok() {
        return; // a forced mode has no incremental check
    }
    if ticad_gpu::device::select(None).is_err() {
        assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
        return;
    }
    set_adapter_prefs(AdapterPrefs::default());
    let before = prefs_generation();
    let (pcb, dir) = large_board();
    let mut e = Engine::new();
    // Jobs of its own, so that the end of the test can wait for them.
    e.set_jobs(Arc::new(Jobs::new(2)));
    e.open(&pcb).unwrap();

    // The full check builds the pool; the online stage searches over it from the next revision.
    e.drc_keys(false).unwrap();
    assert_eq!(e.drc_pool_generations().0, Some(before));
    add_track(&mut e, 10.0);
    incremental_check(&mut e, &dir);
    assert_eq!(e.drc_pool_generations().0, Some(before));
    wait_online_generation(&e, before);

    assert!(set_adapter_prefs(AdapterPrefs { render: String::new(), compute: vec!["no such adapter".into()] }));
    let after = prefs_generation();
    assert!(after > before);

    // No full check in between: both take a pool built for the new preferences.
    add_track(&mut e, 12.0);
    incremental_check(&mut e, &dir);
    assert_eq!(e.drc_pool_generations().0, Some(after), "the incremental check kept the old pool");
    wait_online_generation(&e, after);

    // Let every run finish, superseded online runs too: the process must not exit while one of
    // them is inside the GPU driver.
    let t0 = Instant::now();
    while !e.jobs().list().is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(120), "DRC never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
}
