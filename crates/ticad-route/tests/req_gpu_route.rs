//! Routing clearance map and cost grid on the GPU (T3.076, ARCH_REND_006, ARCH_ROUTE_003,
//! REQ_UI_296, REQ_UI_297). Needs a Vulkan adapter; lavapipe serves in CI. Without one the tests
//! fail unless `TICAD_ALLOW_NO_ADAPTER` is set, so a missing adapter cannot pass silently.
use std::path::PathBuf;
use std::sync::Arc;

use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_gpu::clearance_raster::{self as cr, RasterCap, RasterGrid};
use ticad_gpu::device;
use ticad_gpu::{ComputeMode, Dispatch, GpuPool, Path, SizeClass, Stage};
use ticad_model::*;
use ticad_route::auto::{autoroute, autoroute_dispatch, AutoOptions};
use ticad_route::gpu_stage::{heuristic_field, raster_on_gpu, CapObstacle, ClearanceMap, ClearanceRaster, HeuristicField, RasterJob, FIELD_STAGE, RASTER_STAGE};
use ticad_route::{Route, Start};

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

/// The first pad that has a net, as the `REF.NUM` a route starts at.
fn first_netted_pad(b: &Board) -> String {
    for f in &b.footprints {
        for p in &f.pads {
            if !p.net.is_none() {
                return format!("{}.{}", f.reference, p.number);
            }
        }
    }
    panic!("the board has no netted pad");
}

fn route_at_first_pad(b: &Board, idx: &CopperIndex) -> Route {
    Route::begin(b, idx, Start::Pad(&first_netted_pad(b)), None, None).unwrap()
}

const BOARDS: &[&str] = &["multichannel/multichannel_mixer-unrouted.kicad_pcb", "pic_programmer/pic_programmer.kicad_pcb", "stickhub/StickHub.kicad_pcb"];

/// Track maps and via maps of a window of `half` nm around the route head, built by the CPU and
/// through `d`.
fn maps(b: &Board, idx: &CopperIndex, r: &Route, half: Nm, d: Option<&Dispatch>) -> (ClearanceMap, ClearanceMap) {
    let pitch = 50_000;
    let rect = Rect::from_points(r.head, r.head).inflate(half);
    let layers = b.routing_layers();
    let track = ClearanceMap::build(b, idx, r, rect, pitch, &layers, r.width / 2, true, false, d);
    let via = ClearanceMap::build(b, idx, r, rect, pitch, &b.copper_stack(), r.via_size / 2, true, true, d);
    (track, via)
}

// req: REQ_UI_297
#[test]
fn req_ui_297_clearance_map_identical_gpu_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let mut gpu_runs = 0;
    for rel in BOARDS {
        let b = board(rel);
        let idx = CopperIndex::build(&b);
        let r = route_at_first_pad(&b, &idx);
        let (cpu_track, cpu_via) = maps(&b, &idx, &r, 10_000_000, None);
        assert!(cpu_track.blocked.iter().any(|l| l.iter().any(|&c| c)), "{rel}: nothing is blocked: not a test");
        let off = dispatch(&pool, ComputeMode::Off);
        let (t, v) = maps(&b, &idx, &r, 10_000_000, Some(&off));
        assert_eq!((t.blocked == cpu_track.blocked, v.blocked == cpu_via.blocked), (true, true), "{rel}: a map with compute off differs");
        assert_eq!(off.stats().gpu_runs, 0, "{rel}: compute off must not use the GPU");
        let on = dispatch(&pool, ComputeMode::On);
        let (t, v) = maps(&b, &idx, &r, 10_000_000, Some(&on));
        let st = on.stats();
        assert_eq!(st.gpu_fallbacks, 0, "{rel}: the raster stage must not fail");
        gpu_runs += st.gpu_runs;
        // Cell for cell, on every layer.
        assert_eq!(t.blocked.len(), cpu_track.blocked.len());
        for (l, (g, c)) in t.blocked.iter().zip(&cpu_track.blocked).enumerate() {
            let bad: Vec<usize> = g.iter().zip(c).enumerate().filter(|(_, (a, b))| a != b).map(|(k, _)| k).take(5).collect();
            assert!(bad.is_empty(), "{rel}: track map layer {l} differs at cells {bad:?}");
        }
        for (l, (g, c)) in v.blocked.iter().zip(&cpu_via.blocked).enumerate() {
            let bad: Vec<usize> = g.iter().zip(c).enumerate().filter(|(_, (a, b))| a != b).map(|(k, _)| k).take(5).collect();
            assert!(bad.is_empty(), "{rel}: via map layer {l} differs at cells {bad:?}");
        }
    }
    assert!(gpu_runs > 0, "the raster stage never ran on the GPU");
}

/// The tracks and vias of a route without their random uuids.
fn geometry(r: &Route) -> String {
    let t: Vec<_> = r.tracks.iter().map(|t| (t.geom.clone(), t.width, t.layer, t.net)).collect();
    let v: Vec<_> = r.vias.iter().map(|v| (v.pos, v.size, v.drill, v.layers, v.net)).collect();
    format!("{t:?}\n{v:?}")
}

// req: REQ_UI_297
#[test]
fn req_ui_297_autoroute_result_identical_gpu_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let b = board("multichannel/multichannel_mixer-unrouted.kicad_pcb");
    let idx = CopperIndex::build(&b);
    let mut edges = ticad_conn::compute(&b, &idx).ratsnest;
    edges.retain(|e| e.length > 2e6 && e.length < 20e6);
    assert!(edges.len() >= 4, "too few short connections: {}", edges.len());
    edges.truncate(6);
    let on = dispatch(&pool, ComputeMode::On);
    let opts = AutoOptions::default();
    let all = LayerSet::all_copper();
    let (mut routed, mut tracks) = (0, 0);
    for e in &edges {
        let ItemRef::Pad { fp, pad } = e.a_item else { continue };
        let spec = format!("{}.{}", b.footprints[fp as usize].reference, b.footprints[fp as usize].pads[pad as usize].number);
        let mut cpu = Route::begin(&b, &idx, Start::Pad(&spec), None, None).unwrap();
        let mut gpu = Route::begin(&b, &idx, Start::Pad(&spec), None, None).unwrap();
        let want = autoroute(&b, &idx, &mut cpu, e.b, all, &opts);
        let got = autoroute_dispatch(&b, &idx, &mut gpu, e.b, all, &opts, Some(&on));
        assert_eq!(got, want, "{spec}: the planned path differs");
        assert_eq!(geometry(&gpu), geometry(&cpu), "{spec}: tracks or vias differ");
        if want.is_ok() {
            routed += 1;
            tracks += cpu.tracks.len();
        }
    }
    assert!(routed >= 2 && tracks > 0, "only {routed} connections routed: not a test");
    let st = on.stats();
    assert_eq!(st.gpu_fallbacks, 0);
    assert!(st.gpu_runs > 0, "the stages never ran on the GPU");
    // A dispatch with compute off gives the same tracks without the GPU.
    let off = dispatch(&pool, ComputeMode::Off);
    let ItemRef::Pad { fp, pad } = edges[0].a_item else { panic!("a pad connection") };
    let spec = format!("{}.{}", b.footprints[fp as usize].reference, b.footprints[fp as usize].pads[pad as usize].number);
    let (mut a, mut c) = (Route::begin(&b, &idx, Start::Pad(&spec), None, None).unwrap(), Route::begin(&b, &idx, Start::Pad(&spec), None, None).unwrap());
    assert_eq!(autoroute_dispatch(&b, &idx, &mut a, edges[0].b, all, &opts, Some(&off)), autoroute(&b, &idx, &mut c, edges[0].b, all, &opts));
    assert_eq!((geometry(&a), off.stats().gpu_runs), (geometry(&c), 0));
}

// req: REQ_UI_296
#[test]
fn req_ui_296_map_raster_runs_on_gpu_for_large_window() {
    let Some(pool) = pool_or_skip() else { return };
    let b = board("multichannel/multichannel_mixer-unrouted.kicad_pcb");
    let idx = CopperIndex::build(&b);
    let r = route_at_first_pad(&b, &idx);
    let layers = b.routing_layers();
    // 40 mm square at 50 um: 640k cells, a large window.
    let (big, small) = (20_000_000, 2_500_000);
    let pitch = 50_000;
    let cells = |half: Nm| ((2 * half / pitch + 1) * (2 * half / pitch + 1)) as usize;
    assert!(SizeClass::from_item_count(cells(big) / 32) != SizeClass::Small);
    let auto = dispatch(&pool, ComputeMode::Auto);
    let n = (2 * big / pitch + 1) as usize;
    assert!(raster_on_gpu(&auto, n, n, pitch), "a large window must go to the GPU in auto mode");
    let rect = Rect::from_points(r.head, r.head).inflate(big);
    let gpu = ClearanceMap::build(&b, &idx, &r, rect, pitch, &layers, r.width / 2, true, false, Some(&auto));
    let st = auto.stats();
    assert_eq!((st.gpu_runs, st.gpu_fallbacks), (layers.len() as u64, 0), "one raster pass per layer on the GPU: {st:?}");
    let cpu = ClearanceMap::build(&b, &idx, &r, rect, pitch, &layers, r.width / 2, true, false, None);
    assert!(gpu.blocked == cpu.blocked, "the large map differs");
    // A small window stays on the CPU by dispatch.
    let n_small = (2 * small / pitch + 1) as usize;
    assert!(!raster_on_gpu(&auto, n_small, n_small, pitch));
    let before = auto.stats();
    let rect_small = Rect::from_points(r.head, r.head).inflate(small);
    let m = ClearanceMap::build(&b, &idx, &r, rect_small, pitch, &layers, r.width / 2, true, false, Some(&auto));
    assert_eq!(auto.stats(), before, "a small window must not touch the GPU");
    assert!(m.blocked == ClearanceMap::build(&b, &idx, &r, rect_small, pitch, &layers, r.width / 2, true, false, None).blocked);
    // Calibrated to the CPU for this size, or with compute off, nothing runs on the GPU.
    let mut cal = dispatch(&pool, ComputeMode::Auto);
    cal.set(RASTER_STAGE, SizeClass::from_item_count(cells(big) / 32), Path::Cpu);
    assert!(!raster_on_gpu(&cal, n, n, pitch));
    assert!(!raster_on_gpu(&dispatch(&pool, ComputeMode::Off), n, n, pitch));
    assert!(!raster_on_gpu(&Dispatch::new(None), n, n, pitch), "no device: nothing to send to");
}

/// A deterministic pseudo-random sequence.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

/// The cell set the CPU blocks for `job`, by brute force over every capsule.
fn exact_blocked(job: &RasterJob) -> Vec<u32> {
    let all: Vec<u32> = (0..job.caps.len() as u32).collect();
    (0..job.w * job.h).filter(|&k| job.blocked_exact_for_test(&all, k % job.w, k / job.w)).map(|k| k as u32).collect()
}

/// Random capsules and capsules placed exactly at the blocking threshold of a cell.
fn synthetic_job(seed: u64) -> RasterJob {
    let (w, h, pitch) = (300usize, 200usize, 50_000i64);
    let mut rng = Rng(seed);
    let mut caps = Vec::new();
    for _ in 0..40 {
        let (ax, ay) = (rng.range(0, w as i64 * pitch), rng.range(0, h as i64 * pitch));
        let (bx, by) = if rng.next().is_multiple_of(3) { (ax, ay) } else { (ax + rng.range(-3_000_000, 3_000_000), ay + rng.range(-3_000_000, 3_000_000)) };
        let r = rng.range(50_000, 400_000) as f64;
        let thr = rng.range(100_000, 1_200_000) as f64;
        caps.push(CapObstacle { a: P::new(ax as f64, ay as f64), b: P::new(bx as f64, by as f64), r, thr, win: [0, 0, w - 1, h - 1] });
    }
    // Knife edges: the nearest point of the capsule is exactly the threshold from a cell centre.
    for _ in 0..40 {
        let (cx, cy) = (rng.range(20, w as i64 - 20), rng.range(20, h as i64 - 20));
        let thr = rng.range(200_000, 900_000) as f64;
        let r = 100_000.0;
        let p = P::new((cx * pitch) as f64 + thr + r + 100_000.0, (cy * pitch) as f64);
        let q = P::new(p.x - 100_000.0, p.y);
        caps.push(CapObstacle { a: p, b: q, r, thr, win: [cx as usize - 19, cy as usize - 19, cx as usize + 19, cy as usize + 19] });
    }
    RasterJob { origin: Point::new(0, 0), pitch, w, h, disc_r: 100_000, caps }
}

#[test]
fn clearance_cells_conservative() {
    let Some(pool) = pool_or_skip() else { return };
    let queue = pool.primary_compute().expect("a compute device");
    let mut undecided_total = 0;
    for seed in [1u64, 2, 3] {
        let job = synthetic_job(seed);
        let truth = exact_blocked(&job);
        let blocked_truth: std::collections::BTreeSet<u32> = truth.iter().copied().collect();
        assert!(!truth.is_empty() && truth.len() < job.w * job.h, "seed {seed}: degenerate job");
        let grid = RasterGrid { w: job.w as u32, h: job.h as u32, pitch: job.pitch as u32 };
        let rcaps: Vec<RasterCap> = job.raster_caps_for_test();
        let gpu = cr::classify_cells(queue, grid, &rcaps).unwrap();
        let cpu = cr::classify_cells_cpu(grid, &rcaps);
        for (name, classes) in [("gpu", &gpu), ("cpu", &cpu)] {
            let mut undecided = 0;
            for (k, &c) in classes.iter().enumerate() {
                let t = blocked_truth.contains(&(k as u32));
                match c {
                    cr::FREE => assert!(!t, "seed {seed} {name}: cell {k} is called free but the exact test blocks it"),
                    cr::BLOCKED => assert!(t, "seed {seed} {name}: cell {k} is called blocked but the exact test frees it"),
                    _ => undecided += 1,
                }
            }
            if name == "gpu" {
                undecided_total += undecided;
            }
            // Resolving the candidates gives exactly the exact set, whichever path found them.
            let cands = RasterJob::candidates_for_test(classes.clone());
            assert_eq!(job.resolve(cands), truth, "seed {seed} {name}: resolved map differs");
        }
        // The CPU stage and the GPU stage give the same blocked cells after resolving.
        let a = job.resolve(ClearanceRaster.run_cpu(&job).confirm(|c| c));
        let b = job.resolve(ClearanceRaster.run_gpu(queue, &job).unwrap().confirm(|c| c));
        assert_eq!(a, b);
    }
    assert!(undecided_total > 0, "no cell was left undecided: the CPU resolution is untested");
}

#[test]
fn heuristic_field_identical_gpu_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let on = dispatch(&pool, ComputeMode::On);
    let mut n = 0;
    for (w, h, tx, ty) in [(1usize, 1usize, 0usize, 0usize), (17, 33, 0, 0), (17, 33, 16, 32), (100, 77, 40, 3), (640, 480, 639, 0), (16, 16, 8, 8)] {
        let f = heuristic_field(&on, w, h, tx, ty).expect("the GPU field");
        assert_eq!(f.len(), w * h);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x.abs_diff(tx) as u32, y.abs_diff(ty) as u32);
                assert_eq!(f[y * w + x], (dx.max(dy), dx.min(dy)), "{w}x{h} target ({tx},{ty}) cell ({x},{y})");
            }
        }
        // The stage on the CPU and a field with a wrong cell both confirm to the same field.
        let stage = HeuristicField { w: w as u32, h: h as u32, tx: tx as u32, ty: ty as u32 };
        assert_eq!(stage.confirm(stage.run_cpu(&()).confirm(|c| c)), f);
        let mut bad = f.clone();
        bad[w * h / 2].0 += 1;
        assert_eq!(stage.confirm(bad), f, "a wrong cell must be replaced by the CPU's");
        n += 1;
    }
    assert_eq!(n, 6);
    assert!(on.stats().gpu_runs >= 6);
    let off = dispatch(&pool, ComputeMode::Off);
    assert!(heuristic_field(&off, 100, 100, 1, 1).is_none());
    let mut cpu = dispatch(&pool, ComputeMode::Auto);
    cpu.set(FIELD_STAGE, SizeClass::from_item_count(640 * 640 / 32), Path::Cpu);
    assert!(heuristic_field(&cpu, 640, 640, 1, 1).is_none());
}

#[test]
fn clearance_patch_under_dirty_rect_matches_rebuild() {
    let Some(pool) = pool_or_skip() else { return };
    let b = board("pic_programmer/pic_programmer.kicad_pcb");
    let idx = CopperIndex::build(&b);
    let r = route_at_first_pad(&b, &idx);
    let layers = b.routing_layers();
    let pitch = 50_000;
    let rect = Rect::from_points(r.head, r.head).inflate(12_000_000);
    // The board after an edit: a foreign track near the head, and a via.
    let mut b2 = b.clone();
    let net = b2.intern_net("T3076_PATCH");
    let (x, y) = (r.head.x + 3_000_000, r.head.y - 1_000_000);
    b2.tracks.push(Track { geom: TrackGeom::Segment { a: Point::new(x, y), b: Point::new(x + 4_000_000, y + 2_500_000) }, width: 250_000, layer: layers[0], net, locked: false, uuid: "t3076-patch-track".into() });
    let idx2 = CopperIndex::build(&b2);
    let dirty = Rect::from_points(Point::new(x, y), Point::new(x + 4_000_000, y + 2_500_000)).inflate(3_000_000);
    for d in [None, Some(dispatch(&pool, ComputeMode::On))] {
        let build = |bd: &Board, ix: &CopperIndex| ClearanceMap::build(bd, ix, &r, rect, pitch, &layers, r.width / 2, true, false, d.as_ref());
        let before = build(&b, &idx);
        let fresh = build(&b2, &idx2);
        assert!(before.blocked != fresh.blocked, "the edit changed nothing: not a test");
        let mut patched = build(&b, &idx);
        patched.patch(&b2, &idx2, &r, r.width / 2, true, false, dirty, d.as_ref());
        assert!(patched.blocked == fresh.blocked, "patching the dirty rectangle must give the rebuilt map (dispatch {})", d.is_some());
        // A dirty rectangle off the map changes nothing.
        let mut same = build(&b, &idx);
        same.patch(&b2, &idx2, &r, r.width / 2, true, false, Rect::from_points(Point::new(-90_000_000, -90_000_000), Point::new(-80_000_000, -80_000_000)), d.as_ref());
        assert!(same.blocked == before.blocked);
    }
}
