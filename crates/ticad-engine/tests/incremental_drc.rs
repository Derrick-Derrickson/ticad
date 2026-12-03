//! Incremental DRC must report exactly what a full-board check reports, after any edits.
use std::path::Path;
use ticad_core::ops::Op;
use ticad_engine::Engine;
use ticad_model::{LayerId, Point, Track, TrackGeom, Via};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn f(&mut self) -> f64 {
        self.next() as f64 / (1u64 << 31) as f64
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next() as usize) % n.max(1)
    }
}

fn random_edit(e: &mut Engine, rng: &mut Lcg) -> String {
    let b = e.board().unwrap().clone();
    let kind = rng.pick(10);
    let ops = match kind {
        // A track from a random pad in a random direction, on a random net (often a violation).
        0..=3 => {
            let f = &b.footprints[rng.pick(b.footprints.len())];
            let Some(p) = f.pads.get(rng.pick(f.pads.len())) else { return "skip".into() };
            let ang = rng.f() * std::f64::consts::TAU;
            let len = 0.5 + rng.f() * 4.0;
            let end = Point::mm(ticad_model::to_mm(p.pos.x) + len * ang.cos(), ticad_model::to_mm(p.pos.y) + len * ang.sin());
            let net = ticad_model::NetId(rng.pick(b.nets.len()) as u32);
            let layer = if rng.pick(2) == 0 { LayerId::F_CU } else { LayerId::B_CU };
            vec![Op::AddTrack(Track { geom: TrackGeom::Segment { a: p.pos, b: end }, width: 200_000 + rng.pick(4) as i64 * 100_000, layer, net, locked: false, uuid: String::new() })]
        }
        4..=5 if !b.tracks.is_empty() => vec![Op::RemoveTrack { uuid: b.tracks[rng.pick(b.tracks.len())].uuid.clone() }],
        6 => {
            let f = &b.footprints[rng.pick(b.footprints.len())];
            let Some(p) = f.pads.first() else { return "skip".into() };
            let pos = Point::mm(ticad_model::to_mm(p.pos.x) + rng.f() * 3.0 - 1.5, ticad_model::to_mm(p.pos.y) + rng.f() * 3.0 - 1.5);
            let net = ticad_model::NetId(rng.pick(b.nets.len()) as u32);
            vec![Op::AddVia(Via { pos, size: 600_000, drill: 300_000, layers: (LayerId::F_CU, LayerId::B_CU), net, locked: false, unused: Default::default(), padstack: Default::default(), uuid: String::new(), drill_info: Default::default() })]
        }
        7 => {
            let f = &b.footprints[rng.pick(b.footprints.len())];
            let pos = Point::mm(ticad_model::to_mm(f.pos.x) + rng.f() * 2.0 - 1.0, ticad_model::to_mm(f.pos.y) + rng.f() * 2.0 - 1.0);
            vec![Op::PlaceFootprint { reference: f.reference.clone(), pos, angle: f.angle }]
        }
        8 => {
            let _ = e.undo();
            return "undo".into();
        }
        _ => {
            let _ = e.redo();
            return "redo".into();
        }
    };
    let label: String = format!("{:?}", ops[0]).chars().take(40).collect();
    // Some edits are refused (e.g. moving a locked footprint): that is fine here.
    match e.apply(ops) {
        Ok(()) => label,
        Err(err) => format!("refused: {err}"),
    }
}

#[test]
fn incremental_drc_matches_full_drc_after_random_edits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let steps: usize = std::env::var("INC_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let seed: u64 = std::env::var("INC_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(42);
    let extra = std::env::var("INC_BOARDS").unwrap_or_default();
    let mut boards = vec!["pic_programmer/pic_programmer", "multichannel/multichannel_mixer", "interf_u/interf_u", "ecc83/ecc83-pp"];
    boards.extend(extra.split(',').filter(|s| !s.is_empty()));
    for (k, board) in boards.iter().enumerate() {
        let mut e = Engine::new();
        e.open(&root.join(format!("{board}.kicad_pcb"))).unwrap();
        let mut rng = Lcg(seed + k as u64);
        let _ = e.drc_keys(true).unwrap(); // prime the cache with a full check
        for step in 0..steps {
            let mut what = Vec::new();
            for _ in 0..1 + rng.pick(3) {
                what.push(random_edit(&mut e, &mut rng));
            }
            if std::env::var("TRACE_INC").is_ok() { eprintln!("{board} step {step}: {what:?}"); }
            let inc = e.drc_keys(true).unwrap();
            let full = e.drc_keys(false).unwrap();
            if std::env::var("TRACE_INC").is_ok() {
                for k in full.iter().filter(|k| k.contains("100.692846")) { eprintln!("  full: {k}"); }
                for k in inc.iter().filter(|k| k.contains("100.692846")) { eprintln!("  inc:  {k}"); }
            }
            let only_inc: Vec<_> = inc.difference(&full).take(3).collect();
            let only_full: Vec<_> = full.difference(&inc).take(3).collect();
            assert!(only_inc.is_empty() && only_full.is_empty(), "{board} step {step} after {what:?}: incremental-only {only_inc:?}, full-only {only_full:?}");
        }
    }
}

/// Removes the temporary board directory when the test ends.
struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An engine with a copy of corpus board `name` open: nothing can save or write the corpus file.
fn open_copy(name: &str) -> (Engine, TempDir) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(name);
    let stem = name;
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-online-drc-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst))));
    std::fs::create_dir_all(&dir.0).unwrap();
    for f in std::fs::read_dir(&src).unwrap() {
        let f = f.unwrap();
        let fname = f.file_name().to_string_lossy().into_owned();
        if f.file_type().unwrap().is_file() && fname.starts_with(&format!("{stem}.")) {
            std::fs::copy(f.path(), dir.0.join(&fname)).unwrap();
        }
    }
    let mut e = Engine::new();
    e.open(&dir.0.join(format!("{stem}.kicad_pcb"))).unwrap();
    (e, dir)
}

/// The violations the online DRC stage publishes for the current board, once it is current.
fn wait_online(e: &Engine) -> std::collections::BTreeSet<String> {
    let t0 = std::time::Instant::now();
    loop {
        if let Some(keys) = e.online_drc_keys() {
            return keys;
        }
        assert!(t0.elapsed() < std::time::Duration::from_secs(60), "online DRC never became current");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Excludes batch-only-by-default library checks so online DRC can be compared against batch DRC
/// regardless of which footprint libraries are installed on the machine.
fn without_batch_only(keys: std::collections::BTreeSet<String>) -> std::collections::BTreeSet<String> {
    keys.into_iter()
        .filter(|k| !k.starts_with("lib_footprint_mismatch|") && !k.starts_with("lib_footprint_issues|"))
        .collect()
}

#[test]
fn online_drc_equals_full_drc_after_random_edits() {
    let (mut e, _dir) = open_copy("pic_programmer");
    let mut rng = Lcg(7);
    for step in 0..30 {
        // A burst of commits before the wait: the stage's run for the first ones is superseded
        // (its changes join the next run, and the tiles that did not change are kept).
        let mut what = Vec::new();
        for _ in 0..1 + rng.pick(4) {
            what.push(random_edit(&mut e, &mut rng));
        }
        let full = without_batch_only(e.drc_keys(false).unwrap());
        let online = wait_online(&e);
        let only_online: Vec<_> = online.difference(&full).take(3).collect();
        let only_full: Vec<_> = full.difference(&online).take(3).collect();
        assert!(only_online.is_empty() && only_full.is_empty(), "step {step} after {what:?}: online-only {only_online:?}, full-only {only_full:?}");
    }
}

/// A rules re-read changes no board revision, but the online result must still be republished for
/// the new rules (rather than staying "not current" until the next edit).
#[test]
fn online_drc_is_republished_after_rules_reload_without_a_commit() {
    let (mut e, _dir) = open_copy("pic_programmer");
    let _ = random_edit(&mut e, &mut Lcg(11));
    let _ = wait_online(&e);
    let _ = e.reload_rules().unwrap();
    let full = without_batch_only(e.drc_keys(false).unwrap());
    assert_eq!(wait_online(&e), full);
}

#[test]
fn foreground_drc_reports_its_revision_when_board_moved_on() {
    let (mut e, _dir) = open_copy("pic_programmer");
    let before = e.snapshot().unwrap();
    let mut rng = Lcg(3);
    for _ in 0..50 {
        if e.snapshot().unwrap().rev != before.rev {
            break;
        }
        random_edit(&mut e, &mut rng);
    }
    let now = e.snapshot().unwrap();
    assert!(now.rev != before.rev, "no edit was accepted");
    // The check of the older snapshot names the revision it checked, and that the board moved on.
    let old = e.drc_at(&before, None, 0).unwrap();
    assert!(old.contains(&format!("(for revision {}; the board is at revision {} now)", before.rev, now.rev)), "{old}");
    // The check of the current board says nothing about revisions (its reply is unchanged).
    let new = e.drc_at(&now, None, 0).unwrap();
    assert!(!new.contains("for revision"), "{new}");
}
