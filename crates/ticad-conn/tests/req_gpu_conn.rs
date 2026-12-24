//! Connectivity broad phase on the GPU (T3.075, ARCH_REND_006, ARCH_CONN_001, REQ_UI_296,
//! REQ_UI_297). Needs a Vulkan adapter; lavapipe serves in CI. Without one the tests fail unless
//! `TICAD_ALLOW_NO_ADAPTER` is set, so a missing adapter cannot pass silently.
use std::path::PathBuf;
use std::sync::Arc;

use ticad_conn::gpu_stage::{touch_table, TouchPairs, TOUCH_STAGE};
use ticad_conn::{compute, compute_dispatch, compute_in_dispatch, Connectivity};
use ticad_geom::par::NoCtx;
use ticad_geom::CopperIndex;
use ticad_gpu::device;
use ticad_gpu::{ComputeMode, Dispatch, GpuPool, Path, SizeClass, Stage};
use ticad_model::Board;

fn corpus(rel: &str) -> PathBuf {
    let mut d = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        let c = d.join("corpus/boards").join(rel);
        if c.exists() {
            return c;
        }
        assert!(d.pop(), "corpus board {rel} not found");
    }
}

fn board(rel: &str) -> Board {
    ticad_model::load(corpus(rel)).unwrap().0
}

/// The board with its tracks and zone fills removed in memory: most nets are unrouted, so the
/// ratsnest is long and its edge order matters.
fn stripped(rel: &str) -> Board {
    let mut b = board(rel);
    b.tracks = Default::default();
    for z in b.zones.iter_mut() {
        Arc::make_mut(&mut z.fills).clear();
    }
    b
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

/// Everything `compute` returns, rendered exactly: the cluster labels, the ratsnest edges in
/// order, the dangling items.
fn fingerprint(c: &Connectivity) -> String {
    format!("{:?}\n{:?}\n{:?}", c.cluster, c.ratsnest, c.dangling)
}

const BOARDS: &[&str] = &["ecc83/ecc83-pp.kicad_pcb", "interf_u/interf_u.kicad_pcb", "stickhub/StickHub.kicad_pcb", "pic_programmer/pic_programmer.kicad_pcb", "multichannel/multichannel_mixer.kicad_pcb", "video/video.kicad_pcb"];

// req: REQ_UI_297
#[test]
fn req_ui_297_connectivity_and_ratsnest_identical_gpu_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let mut gpu_runs = 0;
    for rel in BOARDS {
        for b in [board(rel), stripped(rel)] {
            let idx = CopperIndex::build(&b);
            let reference = compute(&b, &idx);
            assert!(!reference.cluster.is_empty());
            let want = fingerprint(&reference);
            let off = dispatch(&pool, ComputeMode::Off);
            assert_eq!(fingerprint(&compute_dispatch(&b, &idx, &off)), want, "{rel}: dispatch on the CPU differs from compute");
            assert_eq!(off.stats().gpu_runs, 0, "{rel}: compute off must not use the GPU");
            let on = dispatch(&pool, ComputeMode::On);
            let gpu = compute_dispatch(&b, &idx, &on);
            let st = on.stats();
            assert_eq!(st.gpu_fallbacks, 0, "{rel}: the GPU stage must not fail");
            gpu_runs += st.gpu_runs;
            // Label for label, edge for edge, in the same order: identical, not merely equivalent.
            assert_eq!(gpu.cluster, reference.cluster, "{rel}: cluster labels differ");
            assert_eq!(gpu.ratsnest, reference.ratsnest, "{rel}: ratsnest edges differ");
            assert_eq!(gpu.dangling, reference.dangling, "{rel}: dangling items differ");
            assert_eq!(fingerprint(&gpu), want, "{rel}");
            // The same through a task context.
            let in_ctx = compute_in_dispatch(&b, &idx, &NoCtx, &on).expect("no job to cancel");
            assert_eq!(fingerprint(&in_ctx), want, "{rel}: the context path differs");
        }
    }
    assert!(gpu_runs > 0, "the stage never ran on the GPU");
}

// req: REQ_UI_296
#[test]
fn req_ui_296_rebuild_uses_gpu_on_large_board() {
    let Some(pool) = pool_or_skip() else { return };
    let b = board("interf_u/interf_u.kicad_pcb");
    let idx = CopperIndex::build(&b);
    assert!(SizeClass::from_item_count(idx.items.len()) != SizeClass::Small, "the board has {} items: not a large board", idx.items.len());
    // Auto mode with the default table: a board of this size goes to the GPU.
    let auto = dispatch(&pool, ComputeMode::Auto);
    let conn = compute_dispatch(&b, &idx, &auto);
    let st = auto.stats();
    assert_eq!((st.gpu_runs, st.gpu_fallbacks), (1, 0), "the rebuild did not run its broad phase on the GPU: {st:?}");
    assert_eq!(fingerprint(&conn), fingerprint(&compute(&b, &idx)));
    // Calibrated to the CPU for this size, or with compute off, nothing runs on the GPU.
    let mut cpu = dispatch(&pool, ComputeMode::Auto);
    cpu.set(TOUCH_STAGE, SizeClass::from_item_count(idx.items.len()), Path::Cpu);
    assert!(touch_table(&idx, &cpu).is_none());
    let off = dispatch(&pool, ComputeMode::Off);
    assert!(touch_table(&idx, &off).is_none());
    assert_eq!((cpu.stats().gpu_runs, off.stats().gpu_runs), (0, 0));
}

#[test]
fn small_boards_stay_on_the_cpu_by_dispatch() {
    let Some(pool) = pool_or_skip() else { return };
    // The smallest corpus board in the list is under the dispatch threshold.
    let (rel, b) = BOARDS.iter().map(|r| (*r, board(r))).min_by_key(|(_, b)| CopperIndex::build(b).items.len()).unwrap();
    let idx = CopperIndex::build(&b);
    assert_eq!(SizeClass::from_item_count(idx.items.len()), SizeClass::Small, "{rel} has {} items", idx.items.len());
    let auto = dispatch(&pool, ComputeMode::Auto);
    assert_eq!(auto.get(&TOUCH_STAGE, SizeClass::Small), Path::Cpu);
    assert!(touch_table(&idx, &auto).is_none(), "a small board must not build a pair table");
    let conn = compute_dispatch(&b, &idx, &auto);
    assert_eq!((auto.stats().gpu_runs, auto.stats().gpu_fallbacks), (0, 0));
    assert_eq!(fingerprint(&conn), fingerprint(&compute(&b, &idx)));
    // With no device at all the dispatch has nothing to send to.
    let none = Dispatch::new(None);
    assert!(touch_table(&idx, &none).is_none());
}

/// Every pair `(i, j)`, `i < j`, `i` netted, of flashed items on a shared layer whose boxes meet
/// when the earlier one is grown by 1 nm, by brute force.
fn brute_force_pairs(idx: &CopperIndex) -> Vec<(u32, u32)> {
    let live = |i: usize| {
        let it = &idx.items[i];
        !it.hole_only && it.bbox.min.x <= it.bbox.max.x && it.bbox.min.y <= it.bbox.max.y
    };
    let mut out = Vec::new();
    for i in 0..idx.items.len() {
        if idx.items[i].net.is_none() || !live(i) {
            continue;
        }
        for j in i + 1..idx.items.len() {
            if live(j) && idx.items[i].layers.0 & idx.items[j].layers.0 != 0 && idx.items[j].bbox.intersects(&idx.items[i].bbox.inflate(1)) {
                out.push((i as u32, j as u32));
            }
        }
    }
    out
}

// req: REQ_UI_297
#[test]
fn conn_candidates_superset_of_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let queue = pool.primary_compute().expect("compute queue").clone();
    for rel in ["ecc83/ecc83-pp.kicad_pcb", "interf_u/interf_u.kicad_pcb"] {
        let b = board(rel);
        let idx = CopperIndex::build(&b);
        let stage = TouchPairs { idx: &idx };
        let exact = brute_force_pairs(&idx);
        assert!(exact.len() > idx.items.len() / 4, "{rel}: too few touching pairs to mean anything");
        // The CPU sweep finds exactly the brute-force pairs.
        let cpu = stage.run_cpu(&());
        assert_eq!(cpu.as_slice(), exact.as_slice(), "{rel}: the CPU sweep differs from brute force");
        // The GPU finds all of them, perhaps with extras, in no promised order.
        let gpu = stage.run_gpu(&queue, &()).expect("gpu pairs");
        let mut found = gpu.as_slice().to_vec();
        found.sort_unstable();
        found.dedup();
        assert!(exact.iter().all(|p| found.binary_search(p).is_ok()), "{rel}: the GPU missed a touching pair");
        // Confirmed on the CPU, both are the same table, and lists are ascending.
        let (from_cpu, from_gpu) = (stage.confirm(cpu.as_slice().to_vec()), stage.confirm(gpu.as_slice().to_vec()));
        assert_eq!(from_cpu, from_gpu, "{rel}");
        assert_eq!(from_cpu.len(), exact.len());
        for i in 0..idx.items.len() as u32 {
            assert!(from_cpu.later(i).windows(2).all(|w| w[0] < w[1]) && from_cpu.later(i).iter().all(|&j| j > i));
        }
    }
}
