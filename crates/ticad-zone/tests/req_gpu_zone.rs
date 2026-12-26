//! Zone fill candidate stages on the GPU (T3.074, ARCH_REND_006, ARCH_ZONE_001, REQ_UI_296,
//! REQ_UI_297). Needs a Vulkan adapter; lavapipe serves in CI. Without one the tests fail unless
//! `TICAD_ALLOW_NO_ADAPTER` is set, so a missing adapter cannot pass silently.
use std::path::PathBuf;
use std::sync::Arc;

use ticad_geom::CopperIndex;
use ticad_gpu::device;
use ticad_gpu::{ComputeMode, Dispatch, GpuPool, Path, SizeClass, Stage};
use ticad_model::{Board, LayerId, Rect};
use ticad_zone::gpu_stage::{CullQuery, IslandProbe, ObstacleCull, RingBox, SpokeCrop, SpokeInput, CULL_STAGE, ISLAND_STAGE, SPOKE_STAGE};
use ticad_zone::{fill_all, fill_all_dispatch};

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

/// Zone fills of a board with the three stages on the CPU, the GPU forced on, and the reference
/// `fill_all`, which does not use a dispatch at all.
const BOARDS: &[&str] = &["ecc83/ecc83-pp.kicad_pcb", "interf_u/interf_u.kicad_pcb", "stickhub/StickHub.kicad_pcb"];

// req: REQ_UI_297
#[test]
fn req_ui_297_zone_fill_identical_gpu_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let mut gpu_stage_runs = 0;
    for rel in BOARDS {
        let b = board(rel);
        let (reference, ref_stats) = fill_all(&b);
        let off = dispatch(&pool, ComputeMode::Off);
        let (cpu, cpu_stats) = fill_all_dispatch(&b, &off);
        assert_eq!(off.stats().gpu_runs, 0, "{rel}: compute off must not use the GPU");
        let on = dispatch(&pool, ComputeMode::On);
        let (gpu, gpu_stats) = fill_all_dispatch(&b, &on);
        let st = on.stats();
        assert_eq!(st.gpu_fallbacks, 0, "{rel}: the GPU stages must not fail");
        gpu_stage_runs += st.gpu_runs;
        // Vertex for vertex, ring for ring, and the same spoke counts and warnings.
        assert_eq!(reference, cpu, "{rel}: dispatch on the CPU differs from fill_all");
        assert_eq!(reference, gpu, "{rel}: GPU stages change the fill");
        assert_eq!(ref_stats.spoke_counts, gpu_stats.spoke_counts, "{rel}");
        assert_eq!(cpu_stats.spoke_counts, gpu_stats.spoke_counts, "{rel}");
        assert_eq!(ref_stats.warnings, gpu_stats.warnings, "{rel}");
        assert_eq!((ref_stats.zones, ref_stats.polygons), (gpu_stats.zones, gpu_stats.polygons), "{rel}");
    }
    assert!(gpu_stage_runs > 0, "no stage ran on the GPU");
}

// req: REQ_UI_296
#[test]
fn req_ui_296_zone_cull_runs_on_gpu_for_large_board() {
    let Some(pool) = pool_or_skip() else { return };
    let b = board("interf_u/interf_u.kicad_pcb");
    let items = CopperIndex::build(&b).items.len();
    assert!(SizeClass::from_item_count(items) != SizeClass::Small, "the board has {items} items: not a large board");
    // Auto mode, the cull calibrated to the GPU, the other two stages pinned to the CPU, so every
    // GPU run counted is a cull.
    let mut d = dispatch(&pool, ComputeMode::Auto);
    for size in [SizeClass::Small, SizeClass::Medium, SizeClass::Large] {
        d.set(CULL_STAGE, size, if size == SizeClass::Small { Path::Cpu } else { Path::Gpu });
        d.set(SPOKE_STAGE, size, Path::Cpu);
        d.set(ISLAND_STAGE, size, Path::Cpu);
    }
    let (reference, _) = fill_all(&b);
    let (fills, _) = fill_all_dispatch(&b, &d);
    let st = d.stats();
    assert!(st.gpu_runs >= 1, "the obstacle cull did not run on the GPU: {st:?}");
    assert_eq!(st.gpu_fallbacks, 0);
    assert_eq!(reference, fills);
    // The same board with compute off runs nothing on the GPU.
    let off = dispatch(&pool, ComputeMode::Off);
    let _ = fill_all_dispatch(&b, &off);
    assert_eq!(off.stats().gpu_runs, 0);
    assert!(off.stats().cpu_runs > 0);
}

/// A deterministic pseudo-random sequence.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }
}

fn is_superset<C: Ord + Clone>(gpu: &[C], cpu: &[C]) -> bool {
    let mut g = gpu.to_vec();
    g.sort();
    cpu.iter().all(|c| g.binary_search(c).is_ok())
}

// req: REQ_UI_297
#[test]
fn zone_candidates_superset_of_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let queue = pool.primary_compute().expect("compute queue").clone();
    let b = board("interf_u/interf_u.kicad_pcb");
    let idx = CopperIndex::build(&b);

    // The obstacle cull: one query per zone and copper layer, grown by the largest clearance.
    let mut queries = Vec::new();
    for z in &b.zones {
        let mut zb = Rect::EMPTY;
        for r in &z.outline {
            for p in r {
                zb.add_point(*p);
            }
        }
        if z.outline.is_empty() {
            continue;
        }
        for l in z.layers.copper().iter() {
            queries.push(CullQuery { layer: l, rect: zb.inflate(5_000_000) });
            // Shrunk to a thin strip, and to nothing but the edge: boxes that merely touch.
            queries.push(CullQuery { layer: l, rect: Rect { min: zb.min, max: ticad_model::Point::new(zb.min.x, zb.max.y) } });
        }
    }
    assert!(!queries.is_empty());
    let cull = ObstacleCull { idx: &idx };
    let cpu = cull.run_cpu(&queries);
    let gpu = cull.run_gpu(&queue, &queries).expect("gpu cull");
    assert!(!cpu.is_empty());
    assert!(is_superset(gpu.as_slice(), cpu.as_slice()), "the GPU cull missed an obstacle the CPU finds");
    // Confirmed on the CPU, the candidates are the CPU's list.
    let confirmed = cull.obstacles(Some(&dispatch(&pool, ComputeMode::On)), &queries);
    let exact = cull.obstacles(None, &queries);
    assert_eq!(confirmed, exact);
    for ids in &exact {
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "obstacle ids must be sorted and distinct");
    }

    // The spoke stage: random boxes, including boxes that touch exactly, far from the origin
    // where f32 loses nanometres.
    let mut rng = Lcg(7);
    for base in [0i64, 1_000_000_000, -800_000_000] {
        let mut input = SpokeInput::default();
        for _ in 0..300 {
            let (x, y) = (base + rng.range(0, 40_000_000), base + rng.range(0, 40_000_000));
            let (w, h) = (rng.range(0, 3_000_000), rng.range(0, 3_000_000));
            input.rings.push([x as f64, (x + w) as f64, y as f64, (y + h) as f64]);
        }
        for k in 0..40 {
            let r: RingBox = input.rings[k * 7];
            // Pad boxes that start exactly where a ring ends, and ones a hair past it.
            input.pads.push([r[1], r[1] + 1_000_000.0, r[2], r[3]]);
            input.pads.push([r[1] + 1.0, r[1] + 1_000_000.0, r[2], r[3]]);
            let (x, y) = (base + rng.range(0, 40_000_000), base + rng.range(0, 40_000_000));
            input.pads.push([x as f64, (x + 2_000_000) as f64, y as f64, (y + 2_000_000) as f64]);
        }
        let cpu = SpokeCrop.run_cpu(&input);
        let gpu = SpokeCrop.run_gpu(&queue, &input).expect("gpu spoke");
        assert!(!cpu.is_empty());
        assert!(is_superset(gpu.as_slice(), cpu.as_slice()), "the GPU spoke stage missed a ring (base {base})");
        let on = dispatch(&pool, ComputeMode::On);
        assert_eq!(SpokeCrop::rings(Some(&on), &input), SpokeCrop::rings(None, &input), "base {base}");
        assert_eq!(on.stats().gpu_runs, 1);
    }

    // The island stage: boxes of various sizes on the board's copper layers, for each net of a zone.
    let (net, probe_layer) = b.zones.iter().find(|z| !z.net.is_none()).map(|z| (z.net, z.layers.copper().iter().next().expect("a copper layer"))).expect("a zone with a net");
    let probe = IslandProbe { idx: &idx, net, layer: probe_layer };
    let mut boxes = Vec::new();
    for k in 0..200 {
        let it = &idx.items[(k * 13) % idx.items.len()];
        boxes.push(if k % 3 == 0 { it.bbox } else { it.bbox.inflate(rng.range(0, 2_000_000)) });
    }
    boxes.retain(|r| r.min.x <= r.max.x && r.min.y <= r.max.y);
    let cpu = probe.run_cpu(&boxes);
    let gpu = probe.run_gpu(&queue, &boxes).expect("gpu island");
    assert!(is_superset(gpu.as_slice(), cpu.as_slice()), "the GPU island stage missed an item");
    assert_eq!(probe.items(Some(&dispatch(&pool, ComputeMode::On)), &boxes), probe.items(None, &boxes));
}

#[test]
fn item_in_query_matches_query_items() {
    let b = board("ecc83/ecc83-pp.kicad_pcb");
    let idx = CopperIndex::build(&b);
    let mut rng = Lcg(3);
    let mut bb = Rect::EMPTY;
    for it in &idx.items {
        if it.bbox.min.x <= it.bbox.max.x {
            bb.add_point(it.bbox.min);
            bb.add_point(it.bbox.max);
        }
    }
    for l in [LayerId(0), LayerId(2), LayerId(4)] {
        for _ in 0..200 {
            let (x, y) = (rng.range(bb.min.x, bb.max.x), rng.range(bb.min.y, bb.max.y));
            let r = Rect { min: ticad_model::Point::new(x, y), max: ticad_model::Point::new(x + rng.range(0, 30_000_000), y + rng.range(0, 30_000_000)) };
            let from_query = idx.query_items(l, &r);
            let from_test: Vec<u32> = (0..idx.items.len() as u32).filter(|&i| idx.item_in_query(i, l, &r)).collect();
            let from_query: Vec<u32> = from_query.into_iter().filter(|&i| idx.items[i as usize].fill.is_none()).collect();
            assert_eq!(from_query, from_test, "layer {l:?} box {r:?}");
        }
    }
}
