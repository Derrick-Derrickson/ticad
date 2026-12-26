//! DRC broad phase as an offloadable stage (T3.073, ARCH_REND_006, ARCH_DRC_001, REQ_UI_296,
//! REQ_UI_297). Needs a Vulkan adapter; lavapipe serves in CI. Without one the tests fail unless
//! `TICAD_ALLOW_NO_ADAPTER` is set, so a missing adapter cannot pass silently.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use ticad_drc::broadphase_stage::{CopperPairs, BROADPHASE_STAGE};
use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::par::NoCtx;
use ticad_geom::CopperIndex;
use ticad_gpu::{device, ComputeMode, Dispatch, DispatchStats, GpuPool, Path, SizeClass, Stage};
use ticad_model::board::{Graphic, GraphicGeom, Track, TrackGeom, Via, Zone, ZoneConnection};
use ticad_model::*;

const MM: Nm = 1_000_000;

/// Corpus boards, read only. Changes are made to the loaded copy in memory.
const BOARDS: &[&str] = &[
    "ecc83/ecc83-pp",
    "interf_u/interf_u",
    "pic_programmer/pic_programmer",
    "stickhub/StickHub",
    "multichannel/multichannel_mixer",
    "cm5_minima/CM5_MINIMA_3",
];

fn corpus(name: &str) -> Board {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(format!("{name}.kicad_pcb"));
    ticad_model::load(&p).unwrap().0
}

/// The board with a wider minimum clearance, so that the run has many violations to agree on.
fn tightened(mut b: Board) -> Board {
    Arc::make_mut(&mut b.rules).min_clearance = 250_000;
    b
}

/// The board with a custom clearance rule, so that the per-pair rule masks take part.
fn with_rule(mut b: Board) -> Board {
    b.custom_rules = "(rule \"wide_tracks\" (constraint clearance (min 0.4mm)) (condition \"A.Type == 'track'\"))".to_owned();
    b
}

fn variants(name: &str) -> [(String, Board); 3] {
    [
        (name.to_owned(), corpus(name)),
        (format!("{name} tightened"), tightened(corpus(name))),
        (format!("{name} with a custom rule"), with_rule(corpus(name))),
    ]
}

fn track(a: Point, b: Point, net: NetId, tag: &str) -> Track {
    Track { geom: TrackGeom::Segment { a, b }, width: 200_000, layer: LayerId::F_CU, net, locked: false, uuid: tag.to_owned() }
}

fn square(x: Nm, y: Nm, half: Nm) -> Vec<Point> {
    vec![Point::new(x - half, y - half), Point::new(x + half, y - half), Point::new(x + half, y + half), Point::new(x - half, y + half)]
}

fn fill_zone(net: NetId, pts: Vec<Point>, tag: &str) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: tag.to_owned(),
        priority: 0,
        outline: vec![pts.clone()],
        fills: Arc::new(vec![(LayerId::F_CU, pts)]),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: tag.to_owned(),
    }
}

/// Cases at the edge of what f32 can tell apart, far from the board origin: diagonal track pairs
/// whose gap is within a nanometre or so of the clearance, and copper lying wholly inside another
/// net's fill or filled polygon, where no edge is near.
fn hard_cases() -> Board {
    let mut b = Board::new();
    b.layers.push(LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None });
    b.layers.push(LayerDef { id: LayerId::B_CU, kind: "signal".into(), user_name: None, function: None });
    let na = b.intern_net("A");
    let nb = b.intern_net("B");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.min_clearance = 100_000;
    }
    // An item at the origin puts the others a metre and a half from the local origin.
    b.tracks.push(track(Point::new(0, 0), Point::new(MM, 0), na, "origin"));
    let far = 1_500 * MM;
    // Centreline spacing for a gap of exactly the clearance, then nudged by a few nanometres and
    // around the reporting epsilon (500 nm).
    for (k, d) in [-600i64, -501, -499, -1, 0, 1, 499].into_iter().enumerate() {
        let y = far + k as Nm * 3 * MM;
        let pitch = 400_000 + d;
        b.tracks.push(track(Point::new(far, y), Point::new(far + 7 * MM, y), na, &format!("h{k}a")));
        b.tracks.push(track(Point::new(far, y + pitch), Point::new(far + 7 * MM, y + pitch), nb, &format!("h{k}b")));
        // The same along a diagonal: offset (-t, t) from a 45 degree line is a gap of t * sqrt 2.
        let t = (pitch as f64 / std::f64::consts::SQRT_2).round() as Nm;
        let x = far + 20 * MM + k as Nm * 3 * MM;
        b.tracks.push(track(Point::new(x, far), Point::new(x + 5 * MM, far + 5 * MM), na, &format!("d{k}a")));
        b.tracks.push(track(Point::new(x - t, far + t), Point::new(x - t + 5 * MM, far + t + 5 * MM), nb, &format!("d{k}b")));
    }
    // A via and a small fill deep inside a large fill of another net. The small fill comes first,
    // so the pair is reachable only from the inner item.
    let (cx, cy) = (far + 100 * MM, far);
    b.zones.push(fill_zone(nb, square(cx + 6 * MM, cy, MM), "inner"));
    b.zones.push(fill_zone(na, square(cx, cy, 20 * MM), "outer"));
    b.vias.push(Via {
        pos: Point::new(cx - 6 * MM, cy),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: nb,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "via-in-fill".into(),
        drill_info: Default::default(),
    });
    // A track deep inside a filled copper polygon of another net.
    let (px, py) = (far + 200 * MM, far);
    b.graphics.push(Graphic {
        geom: GraphicGeom::Poly(square(px, py, 20 * MM)),
        layer: LayerId::F_CU,
        width: 0,
        filled: true,
        net: na,
        uuid: "poly".into(),
    });
    b.tracks.push(track(Point::new(px - MM, py), Point::new(px + MM, py), nb, "track-in-poly"));
    b
}

fn pool_or_skip() -> Option<Arc<GpuPool>> {
    match GpuPool::open_with_prefs(Some(device::SOFTWARE), &[]) {
        Ok(pool) => Some(Arc::new(pool)),
        Err(e) => {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no software Vulkan adapter available (set TICAD_ALLOW_NO_ADAPTER=1 to skip): {e}");
            None
        }
    }
}

fn dispatch(pool: &Arc<GpuPool>, mode: ComputeMode) -> Dispatch {
    let mut d = Dispatch::new(Some(pool.clone()));
    d.set_mode(mode);
    d
}

/// The copper check of the registry, through `dispatch` when one is given. Without one it is the
/// tiled CPU check, the reference.
fn copper(b: &Board, idx: &CopperIndex, region: Option<Rect>, dispatch: Option<&Dispatch>) -> Vec<Violation> {
    let opts = DrcOptions { region, ..Default::default() };
    let ctx = Ctx::new(b, idx, &opts).with_dispatch(dispatch);
    Registry::default_checks().run_selected_in(&["copper_clearance"], &ctx, region).unwrap()
}

/// The violation list as text, in the order it is returned.
fn dump(v: &[Violation]) -> String {
    v.iter().map(|x| format!("{x:?}\n")).collect()
}

fn middle_region(b: &Board) -> Rect {
    let bb = b.bbox();
    let (w, h) = (bb.width(), bb.height());
    Rect::from_points(Point::new(bb.min.x + w / 4, bb.min.y + h / 4), Point::new(bb.min.x + 3 * w / 4, bb.min.y + 3 * h / 4))
}

// req: REQ_UI_297
#[test]
fn req_ui_297_drc_violations_identical_gpu_cpu() {
    let Some(pool) = pool_or_skip() else { return };
    let on = dispatch(&pool, ComputeMode::On);
    let off = dispatch(&pool, ComputeMode::Off);
    let mut boards: Vec<(String, Board)> = BOARDS.iter().flat_map(|n| variants(n)).collect();
    boards.push(("hard cases".to_owned(), hard_cases()));
    let mut violations = 0;
    for (name, b) in &boards {
        let idx = CopperIndex::build(b);
        for region in [None, Some(middle_region(b))] {
            let want = copper(b, &idx, region, None);
            violations += want.len();
            let want = dump(&want);
            assert_eq!(dump(&copper(b, &idx, region, Some(&off))), want, "{name} {region:?}: the stage on the CPU differs from the tiled check");
            assert_eq!(dump(&copper(b, &idx, region, Some(&on))), want, "{name} {region:?}: the stage on the GPU differs");
        }
    }
    assert!(violations > 100, "the boards must give the comparison something to disagree about: {violations}");
    let stats = on.stats();
    assert_eq!((stats.gpu_runs, stats.gpu_fallbacks), (2 * boards.len() as u64, 0), "every GPU run must have run on the GPU");
    assert_eq!(off.stats().gpu_runs, 0);

    // The hard cases find what they were built for: the pairs inside a fill or a polygon.
    let b = hard_cases();
    let idx = CopperIndex::build(&b);
    let found = copper(&b, &idx, None, Some(&on));
    for tag in ["via-in-fill", "inner", "track-in-poly"] {
        let has = found.iter().any(|v| v.items.iter().any(|&i| ticad_drc::item_uuid(&b, i).is_some_and(|u| u == tag) || matches!(i, ticad_geom::ItemRef::ZoneFill { zone, .. } if b.zones[zone as usize].uuid == tag)));
        assert!(has, "{tag}: the copper inside another net's copper is not reported");
    }
}

// req: REQ_UI_296
#[test]
fn req_ui_296_drc_broad_phase_runs_on_gpu_when_dispatch_says() {
    let Some(pool) = pool_or_skip() else { return };
    let b = corpus("stickhub/StickHub");
    let idx = CopperIndex::build(&b);
    let size = SizeClass::from_item_count(idx.items.len());
    assert_ne!(size, SizeClass::Small, "the board must be large enough for the default table to offload it");
    let counts = |d: &Dispatch| {
        copper(&b, &idx, None, Some(d));
        let DispatchStats { cpu_runs, gpu_runs, gpu_fallbacks, gpu_reruns: _ } = d.stats();
        (cpu_runs, gpu_runs, gpu_fallbacks)
    };
    assert_eq!(counts(&dispatch(&pool, ComputeMode::On)), (0, 1, 0), "gpu.compute on");
    assert_eq!(counts(&dispatch(&pool, ComputeMode::Off)), (1, 0, 0), "gpu.compute off");
    // Auto follows the table.
    for (path, want) in [(Path::Gpu, (0, 1, 0)), (Path::Cpu, (1, 0, 0))] {
        let mut d = dispatch(&pool, ComputeMode::Auto);
        d.set(BROADPHASE_STAGE, size, path);
        assert_eq!(counts(&d), want, "the table says {path:?}");
    }
    assert_eq!(counts(&Dispatch::new(None)), (1, 0, 0), "no device");

    // A region check (what an incremental run does) is sized by what it covers: a small one
    // stays on the CPU under the default table.
    let small = Rect::from_points(b.bbox().min, Point::new(b.bbox().min.x + 2 * MM, b.bbox().min.y + 2 * MM));
    let d = dispatch(&pool, ComputeMode::Auto);
    copper(&b, &idx, Some(small), Some(&d));
    assert_eq!((d.stats().cpu_runs, d.stats().gpu_runs), (1, 0), "a small region");
}

// req: REQ_UI_297
#[test]
fn gpu_candidates_are_superset_of_cpu_candidates() {
    let Some(pool) = pool_or_skip() else { return };
    let queue = pool.primary_compute().expect("compute queue");
    let mut boards: Vec<(String, Board)> = BOARDS.iter().flat_map(|n| variants(n)).collect();
    boards.push(("hard cases".to_owned(), hard_cases()));
    let mut total = 0;
    for (name, b) in &boards {
        let idx = CopperIndex::build(b);
        for region in [None, Some(middle_region(b))] {
            let opts = DrcOptions { region, ..Default::default() };
            let stage = CopperPairs::new(b, &idx, &opts, &NoCtx).unwrap();
            let cpu: BTreeSet<(u32, u32)> = stage.run_cpu(&()).as_slice().iter().copied().collect();
            let gpu: BTreeSet<(u32, u32)> = stage.run_gpu(queue, &()).unwrap().as_slice().iter().copied().collect();
            total += cpu.len();
            let missed: Vec<_> = cpu.difference(&gpu).take(5).collect();
            assert!(missed.is_empty(), "{name} {region:?}: the GPU missed {} CPU candidates, such as {missed:?}", cpu.difference(&gpu).count());
        }
    }
    assert!(total > 100, "the boards must give the GPU candidates to miss: {total}");
}
