//! Batch placement scoring on the GPU (T3.077, ARCH_REND_006, ARCH_PLACE_002, REQ_UI_296,
//! REQ_UI_297). Needs a Vulkan adapter; lavapipe serves in CI. Without one the tests fail unless
//! `TICAD_ALLOW_NO_ADAPTER` is set, so a missing adapter cannot pass silently.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_drc::courtyard::{courtyard_shape, Trial};
use ticad_engine::place_auto::score_stage::{apply_placement, best_placements, exact_score, rank, Placement, ScoreBatch, SCORE_STAGE};
use ticad_engine::{courtyard_overlaps, Engine};
use ticad_gpu::{device, ComputeMode, Dispatch, GpuPool, Path as DPath, SizeClass, Stage};
use ticad_model::{Board, Point};

/// A temporary directory removed on drop, also when an assertion fails.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad-gpu-place-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        TmpDir(d)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus(rel: &str) -> PathBuf {
    let root = std::env::var_os("TICAD_CORPUS").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
    root.join("boards").join(rel)
}

/// A copy of the corpus board in `dir`, so nothing can write the corpus.
fn copy_of(dir: &TmpDir, rel: &str) -> PathBuf {
    let to = dir.0.join(Path::new(rel).file_name().unwrap());
    std::fs::copy(corpus(rel), &to).unwrap();
    to
}

fn board(dir: &TmpDir, rel: &str) -> Board {
    ticad_model::load(copy_of(dir, rel)).unwrap().0
}

/// The software adapter, or what `TICAD_STAGE_GPU` names (empty: the best hardware one), which
/// the release run of scripts/perf_release.sh sets to measure on the machine's GPUs.
fn pool_or_skip() -> Option<Arc<GpuPool>> {
    let named = std::env::var("TICAD_STAGE_GPU").ok();
    let compute: Vec<String> = named.iter().cloned().collect();
    match GpuPool::open_with_prefs(Some(named.as_deref().unwrap_or(device::SOFTWARE)), &compute) {
        Ok(pool) => {
            eprintln!("stage adapter: {}", pool.render_info.name);
            Some(Arc::new(pool))
        }
        Err(e) => {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no Vulkan adapter `{}` available (set TICAD_ALLOW_NO_ADAPTER=1 to skip): {e}", named.as_deref().unwrap_or(device::SOFTWARE));
            None
        }
    }
}

fn dispatch(pool: &Arc<GpuPool>, mode: ComputeMode) -> Dispatch {
    let mut d = Dispatch::new(Some(pool.clone()));
    d.set_mode(mode);
    d
}

/// A small deterministic generator, so a failing batch can be reproduced.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// `n` candidates that each move one to four footprints onto or next to other footprints (so that
/// courtyards overlap), at quarter turns and odd angles. Candidate `n - 1` repeats candidate 0.
fn batch(b: &Board, n: usize, seed: u64) -> Vec<Placement> {
    let fps: Vec<_> = b.footprints.iter().collect();
    let mut rng = Lcg(seed);
    let mut out: Vec<Placement> = Vec::new();
    for _ in 0..n - 1 {
        let mut used = Vec::new();
        let moves: Vec<(usize, Point, f64)> = (0..1 + rng.below(4))
            .filter_map(|_| {
                let (i, near) = (rng.below(fps.len()), rng.below(fps.len()));
                if used.contains(&i) {
                    return None;
                }
                used.push(i);
                let (dx, dy) = (rng.below(6_000_001) as i64 - 3_000_000, rng.below(6_000_001) as i64 - 3_000_000);
                let angle = [0.0, 90.0, 180.0, 270.0, 37.5][rng.below(5)];
                Some((i, Point::new(fps[near].pos.x + dx, fps[near].pos.y + dy), angle))
            })
            .collect();
        out.push(Placement::from_indices(&moves).unwrap());
    }
    out.push(out[0].clone());
    out
}

const BOARDS: &[&str] = &["pic_programmer/pic_programmer.kicad_pcb", "ecc83/ecc83-pp.kicad_pcb", "interf_u/interf_u.kicad_pcb"];

// req: REQ_UI_297
#[test]
fn req_ui_297_placement_score_identical_gpu_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let dir = TmpDir::new("identical");
    let mut gpu_runs = 0;
    let mut with_overlap = 0;
    for rel in BOARDS {
        let b = board(&dir, rel);
        let base = courtyard_overlaps(&b).len();
        let placements = batch(&b, 40, 7);
        let sb = ScoreBatch::new(&b, &placements).unwrap();
        // The two paths return the same rows: the same integer lengths, the same pairs.
        let cpu = sb.run_cpu(&());
        let queue = pool.primary_compute().expect("compute queue").clone();
        let gpu = sb.run_gpu(&queue, &()).expect("gpu rows");
        assert_eq!(cpu.as_slice(), gpu.as_slice(), "{rel}: the GPU rows differ from the CPU rows");
        assert!(cpu.as_slice().iter().any(|r| !r.pairs.is_empty()), "{rel}: no candidate has a box overlap to compare");
        // Through the dispatch table, either way.
        let off = dispatch(&pool, ComputeMode::Off);
        let on = dispatch(&pool, ComputeMode::On);
        let (c, g) = (off.run(&sb, &()), on.run(&sb, &()));
        assert_eq!((c.path, g.path), (DPath::Cpu, DPath::Gpu), "{rel}");
        assert_eq!(c.candidates.as_slice(), g.candidates.as_slice(), "{rel}");
        gpu_runs += on.stats().gpu_runs;
        assert_eq!((on.stats().gpu_fallbacks, off.stats().gpu_runs), (0, 0), "{rel}");
        // Confirmed on the CPU, the scores are the same, and every one is the exact score of the
        // board with the placement applied (computed from the board, not from the tables).
        let (sc, sg) = (sb.confirm(cpu.as_slice().to_vec()), sb.confirm(gpu.as_slice().to_vec()));
        assert_eq!(sc, sg, "{rel}");
        for (p, s) in placements.iter().zip(&sc) {
            let exact = exact_score(&b, p);
            assert_eq!(exact.wire_nm, s.wire_nm, "{rel}: candidate {} bounding length", s.candidate);
            assert_eq!(exact.overlaps.len(), s.overlaps, "{rel}: candidate {} overlaps", s.candidate);
            assert_eq!(exact.overlaps, courtyard_overlaps(&apply_placement(&b, p)), "{rel}");
            with_overlap += (s.overlaps > base) as usize;
        }
        // The ranking, and the exact re-score of the chosen candidates, are the same too, and
        // equal candidates (the last repeats the first) keep the order of their index.
        let (rc, rg) = (best_placements(&b, &placements, 8, &off).unwrap(), best_placements(&b, &placements, 8, &on).unwrap());
        assert_eq!(rc, rg, "{rel}");
        assert_eq!(rc.len(), 8);
        let order = rank(&sc, placements.len());
        let (first, last) = (order.iter().position(|&c| c == 0).unwrap(), order.iter().position(|&c| c == placements.len() - 1).unwrap());
        assert!(first < last, "{rel}: tied candidates must rank by index");
        assert_eq!(rank(&sc, 3), order[..3].to_vec());
    }
    assert!(gpu_runs > 0, "the stage never ran on the GPU");
    assert!(with_overlap > 0, "no candidate overlapped a courtyard: the batch does not test the overlap pairs");
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_batch_scores_do_not_count_alternates_as_overlapping() {
    let dir = TmpDir::new("alternates");
    let mut b = board(&dir, BOARDS[0]);
    let fps: Vec<_> = b.footprints.iter().collect();
    // Two same-side footprints with a courtyard, and a third to move.
    let with: Vec<usize> = (0..fps.len()).filter(|&i| !courtyard_shape(fps[i], Trial::NONE).rect.is_empty()).collect();
    let a = with[0];
    let c = *with[1..].iter().find(|&&i| fps[i].layer == fps[a].layer).unwrap();
    let other = *with.iter().find(|&&i| i != a && i != c).unwrap();
    let (a_id, c_id, at, angle) = (fps[a].uuid.clone(), fps[c].uuid.clone(), fps[a].pos, fps[a].angle);
    let stack = Placement::from_indices(&[(c, at, angle)]).unwrap();
    let conflicting = exact_score(&b, &stack).overlaps.len();

    let v = b.add_variant("alt");
    b.variant_mut(&v).unwrap().set_fitted(&a_id, Some(false));
    b.variant_mut(&v).unwrap().set_fitted(&c_id, Some(true));
    let id = b.footprints.id_at(c).unwrap();
    let mut f = b.footprints[c].clone();
    f.attrs.dnp = true;
    b.footprints.replace(id, f);

    // Stacking them is a candidate move, then the board as it is with another part moving.
    let stacked = apply_placement(&b, &stack);
    let elsewhere = Placement::from_indices(&[(other, stacked.footprints[other].pos, 0.0)]).unwrap();
    for (start, p) in [(&b, &stack), (&stacked, &elsewhere)] {
        let sb = ScoreBatch::new(start, std::slice::from_ref(p)).unwrap();
        let scored = sb.confirm(sb.run_cpu(&()).as_slice().to_vec());
        assert_eq!(scored[0].overlaps, exact_score(start, p).overlaps.len());
    }
    assert!(exact_score(&b, &stack).overlaps.len() < conflicting);
}

// req: REQ_UI_296
#[test]
fn req_ui_296_batch_scoring_runs_on_gpu() {
    let Some(pool) = pool_or_skip() else { return };
    let dir = TmpDir::new("runs");
    let b = board(&dir, "interf_u/interf_u.kicad_pcb");
    let placements = batch(&b, 200, 11);
    let sb = ScoreBatch::new(&b, &placements).unwrap();
    assert!(sb.size_class(&()) != SizeClass::Small, "the batch is too small to be sent to the GPU");
    // Auto mode with the default table: a batch of this size goes to the GPU, in one pass.
    let auto = dispatch(&pool, ComputeMode::Auto);
    let best = best_placements(&b, &placements, 5, &auto).unwrap();
    let st = auto.stats();
    assert_eq!((st.gpu_runs, st.gpu_fallbacks), (1, 0), "the batch was not scored on the GPU: {st:?}");
    assert_eq!(best.len(), 5);
    // The same answer from the CPU alone.
    let off = dispatch(&pool, ComputeMode::Off);
    assert_eq!(best_placements(&b, &placements, 5, &off).unwrap(), best);
    assert_eq!(off.stats().gpu_runs, 0);
    // Calibrated to the CPU for this size, nothing runs on the GPU.
    let mut cpu = dispatch(&pool, ComputeMode::Auto);
    cpu.set(SCORE_STAGE, sb.size_class(&()), DPath::Cpu);
    best_placements(&b, &placements, 5, &cpu).unwrap();
    assert_eq!(cpu.stats().gpu_runs, 0);
    // One candidate on a small board is not worth the upload: it stays on the CPU.
    let small = board(&dir, "pic_programmer/pic_programmer.kicad_pcb");
    let one = batch(&small, 2, 3);
    let one = &one[..1];
    assert_eq!(ScoreBatch::new(&small, one).unwrap().size_class(&()), SizeClass::Small);
    let auto = dispatch(&pool, ComputeMode::Auto);
    best_placements(&small, one, 1, &auto).unwrap();
    assert_eq!((auto.stats().gpu_runs, auto.stats().cpu_runs), (0, 1));
}

/// The first number after `key`.
fn number_after(s: &str, key: &str) -> f64 {
    s.split(key).nth(1).unwrap().split([' ', '\n']).next().unwrap().parse().unwrap()
}

#[test]
fn placement_score_reply_unchanged() {
    let dir = TmpDir::new("reply");
    let path = copy_of(&dir, "pic_programmer/pic_programmer.kicad_pcb");
    let mut e = Engine::new();
    e.open(&path).unwrap();
    let before = e.placement_score(5).unwrap();
    // The reply keeps its shape.
    assert!(before.starts_with("placement: airwire "), "{before}");
    assert!(before.contains(" mm over ") && before.contains(" plane nets excluded) | unrouted ratsnest ") && before.contains(" mm | courtyard overlaps "), "{before}");
    assert!(before.contains("\nmost airwire (mm): "), "{before}");
    // Scoring a batch reads the board and changes nothing.
    let b = e.board().unwrap().clone();
    let placements = batch(&b, 20, 5);
    best_placements(&b, &placements, 4, &Dispatch::new(None)).unwrap();
    assert_eq!(e.placement_score(5).unwrap(), before);
    // The exact re-score is what the reply says after the same move is made through the engine.
    let f = &b.footprints[b.footprints.iter().position(|f| f.reference == "U3").unwrap()];
    let to = Point::new(f.pos.x + 40_000_000, f.pos.y + 20_000_000);
    let p = Placement::new(&b, &[("U3", to, f.angle)]).unwrap();
    let exact = exact_score(&b, &p);
    e.place("U3", Some(to.x as f64 / 1e6), Some(to.y as f64 / 1e6), None).unwrap();
    let after = e.placement_score(5).unwrap();
    assert_eq!(format!("{:.1}", exact.airwire_mm), format!("{:.1}", number_after(&after, "airwire ")), "{after}");
    assert_eq!(exact.overlaps.len() as f64, number_after(&after, "courtyard overlaps "), "{after}");
}

#[test]
fn batch_beyond_gpu_range_falls_back_to_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let dir = TmpDir::new("range");
    let b = board(&dir, "pic_programmer/pic_programmer.kicad_pcb");
    // One candidate puts a footprint 3 km away: the offsets do not fit the shader's integers.
    let far = Placement::from_indices(&[(0, Point::new(3_000_000_000_000, 0), 0.0)]).unwrap();
    let mut placements = batch(&b, 30, 9);
    placements.push(far);
    let on = dispatch(&pool, ComputeMode::On);
    let sb = ScoreBatch::new(&b, &placements).unwrap();
    let out = on.run(&sb, &());
    assert_eq!(out.path, DPath::Cpu);
    assert!(out.fallback.is_some(), "the GPU stage should have reported why it fell back");
    assert_eq!(on.stats().gpu_fallbacks, 1);
    assert_eq!(out.candidates.as_slice(), sb.run_cpu(&()).as_slice());
    // The far candidate has the longest bounding length of the batch.
    let scored = sb.confirm(out.candidates.as_slice().to_vec());
    let far_wire = scored.last().unwrap().wire_nm;
    assert!(scored.iter().all(|s| s.wire_nm <= far_wire));
}
