//! Output rasterisation on the GPU (T3.078, ARCH_REND_006, ARCH_OUT_010, REQ_UI_296, REQ_UI_297).
//! Needs a Vulkan adapter; lavapipe serves in CI. Without one the tests fail unless
//! `TICAD_ALLOW_NO_ADAPTER` is set, so a missing adapter cannot pass silently.
use std::sync::Arc;

use ticad_fab::raster_stage::{compare_layers, raster_on_gpu, rasterise_layer, Bitmap, Difference, Drawn, LayerRasteriser, RasterJob, Shape};
use ticad_gpu::layer_raster::UNDECIDED;
use ticad_gpu::{device, ComputeMode, Dispatch, GpuPool, Path};
use ticad_model::{Point, Rect};

const PITCH: i64 = 20_000;

/// The software adapter, or the best one. The release run of scripts/perf_release.sh names the
/// latter in `TICAD_STAGE_GPU` (empty: the best hardware one).
fn pool(software: bool) -> Option<Arc<GpuPool>> {
    let named = std::env::var("TICAD_STAGE_GPU").ok();
    let compute: Vec<String> = named.iter().cloned().collect();
    let opened = if software {
        GpuPool::open_with_prefs(Some(device::SOFTWARE), &[])
    } else {
        GpuPool::open_with_prefs(named.as_deref(), &compute)
    };
    match opened {
        Ok(pool) => {
            eprintln!("stage adapter: {}", pool.render_info.name);
            Some(Arc::new(pool))
        }
        Err(e) => {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no Vulkan adapter available (set TICAD_ALLOW_NO_ADAPTER=1 to skip): {e}");
            None
        }
    }
}

fn dispatch(pool: &Arc<GpuPool>, mode: ComputeMode) -> Dispatch {
    let mut d = Dispatch::new(Some(pool.clone()));
    d.set_mode(mode);
    d
}

/// A small deterministic generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: i64) -> i64 {
        (self.next() % n as u64) as i64
    }
}

/// A coordinate in `0..extent`: on a pixel centre one time in three, so that outlines pass
/// exactly through sample points, otherwise anywhere.
fn coord(r: &mut Rng, extent: i64) -> i64 {
    if r.below(3) == 0 {
        r.below(extent / PITCH) * PITCH + PITCH / 2
    } else {
        r.below(extent)
    }
}

/// A mixed layer of `n` shapes over a `w` x `h` pixel grid at the origin: tracks, round flashes,
/// rectangles, concave and star polygons, some of them clear.
fn layer(seed: u64, n: usize, w: i64, h: i64) -> Vec<Drawn> {
    let mut r = Rng(seed);
    let (ex, ey) = (w * PITCH, h * PITCH);
    let mut out = Vec::new();
    for k in 0..n {
        let dark = k % 7 != 6;
        let shape = match r.below(5) {
            0 | 1 => Shape::Capsule {
                a: Point::new(coord(&mut r, ex), coord(&mut r, ey)),
                b: Point::new(coord(&mut r, ex), coord(&mut r, ey)),
                r: 20_000 + r.below(150_000),
            },
            2 => {
                let p = Point::new(coord(&mut r, ex), coord(&mut r, ey));
                Shape::Capsule { a: p, b: p, r: r.below(900_000) }
            }
            3 => {
                let (x, y) = (coord(&mut r, ex), coord(&mut r, ey));
                Shape::Rect(Rect { min: Point::new(x, y), max: Point::new(x + coord(&mut r, 600_000), y + coord(&mut r, 600_000)) })
            }
            _ => {
                let (cx, cy, rad) = (coord(&mut r, ex), coord(&mut r, ey), 50_000 + r.below(700_000));
                let n = 3 + r.below(8);
                let pts = (0..n)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / n as f64;
                        let rr = if i % 2 == 0 { rad } else { rad / 3 };
                        Point::new(cx + (rr as f64 * a.cos()) as i64, cy + (rr as f64 * a.sin()) as i64)
                    })
                    .collect();
                Shape::Polygon(pts)
            }
        };
        out.push(Drawn { shape, dark });
    }
    // Shapes with outlines exactly on pixel centres, a lone point and a concave L.
    let c = |x: i64, y: i64| Point::new(x * PITCH + PITCH / 2, y * PITCH + PITCH / 2);
    out.push(Drawn { shape: Shape::Rect(Rect { min: c(3, 3), max: c(9, 7) }), dark: true });
    out.push(Drawn { shape: Shape::Capsule { a: c(12, 4), b: c(12, 4), r: 0 }, dark: true });
    out.push(Drawn { shape: Shape::Polygon(vec![c(15, 3), c(25, 3), c(25, 6), c(18, 6), c(18, 12), c(15, 12)]), dark: true });
    out.push(Drawn { shape: Shape::Rect(Rect { min: c(5, 5), max: c(6, 6) }), dark: false });
    out
}

fn job(seed: u64, n: usize, w: u32, h: u32) -> RasterJob {
    RasterJob::new(Point::new(0, 0), PITCH, w, h, &layer(seed, n, w as i64, h as i64)).unwrap()
}

fn diff_report(a: &Bitmap, b: &Bitmap) -> String {
    let bad: Vec<(u32, u32)> = (0..a.h).flat_map(|y| (0..a.w).map(move |x| (x, y))).filter(|&(x, y)| a.get(x, y) != b.get(x, y)).take(5).collect();
    format!("{bad:?}")
}

fn assert_same(what: &str, got: &Bitmap, want: &Bitmap) {
    assert!(got == want, "{what}: bitmaps differ at {}", diff_report(got, want));
}

// req: REQ_UI_297
#[test]
fn req_ui_297_layer_raster_identical_gpu_cpu() {
    let j = job(7, 260, 240, 180);
    let reference = j.reference();
    let dark = reference.count();
    assert!(dark > 1000 && dark < 240 * 180 - 1000, "the layer is nearly empty or full ({dark} dark): not a test");
    assert_same("scan converter", &rasterise_layer(None, &j), &reference);
    let mut adapters = 0;
    for software in [true, false] {
        let Some(p) = pool(software) else { continue };
        adapters += 1;
        let off = dispatch(&p, ComputeMode::Off);
        assert_same("compute off", &rasterise_layer(Some(&off), &j), &reference);
        assert_eq!(off.stats().gpu_runs, 0, "compute off must not use the GPU");
        let on = dispatch(&p, ComputeMode::On);
        let out = on.run(&LayerRasteriser, &j);
        assert_eq!((out.path, out.fallback.is_none()), (Path::Gpu, true), "the stage must run on the GPU");
        let undecided = out.candidates.as_slice().iter().filter(|c| c.1 == UNDECIDED).count();
        assert!(undecided > 0, "no edge pixel was left to the CPU: not a test");
        assert!(undecided < dark, "the GPU left too much undecided ({undecided} of {dark} dark)");
        let gpu = out.confirm(|c| j.resolve(c));
        assert_same(if software { "lavapipe" } else { "best adapter" }, &gpu, &reference);
    }
    assert!(adapters > 0 || std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok());
}

// req: REQ_UI_297
#[test]
fn req_ui_297_edge_pixels_decided_by_integer_geometry() {
    // The right edge of the rectangle passes exactly through the centres of column 9 (boundary
    // included, so dark) in A, and one nanometre short of them in B (so clear): f32 cannot tell
    // these apart, the integer test must.
    let c = |x: i64, y: i64| Point::new(x * PITCH + PITCH / 2, y * PITCH + PITCH / 2);
    let rect = |x1: i64| vec![Drawn { shape: Shape::Rect(Rect { min: c(2, 2), max: Point::new(x1, c(6, 6).y) }), dark: true }];
    let on_centre = c(9, 0).x;
    let a = RasterJob::new(Point::new(0, 0), PITCH, 16, 10, &rect(on_centre)).unwrap();
    let b = RasterJob::new(Point::new(0, 0), PITCH, 16, 10, &rect(on_centre - 1)).unwrap();
    for software in [true, false] {
        let Some(p) = pool(software) else { continue };
        let on = dispatch(&p, ComputeMode::On);
        let out = on.run(&LayerRasteriser, &a);
        assert!(out.fallback.is_none(), "{:?}", out.fallback);
        let (ra, rb) = (rasterise_layer(Some(&on), &a), rasterise_layer(Some(&on), &b));
        assert!(ra.get(9, 4) && !rb.get(9, 4), "the boundary pixel is not decided exactly");
        assert_same("A", &ra, &a.reference());
        assert_same("B", &rb, &b.reference());
        assert_eq!(on.stats().gpu_fallbacks, 0);
    }
    assert_same("A on the CPU", &rasterise_layer(None, &a), &a.reference());
    assert_same("B on the CPU", &rasterise_layer(None, &b), &b.reference());
}

fn compare(d: Option<&Dispatch>, a: &[Drawn], b: &[Drawn], w: u32, h: u32) -> Vec<Difference> {
    let (ja, jb) = (RasterJob::new(Point::new(0, 0), PITCH, w, h, a).unwrap(), RasterJob::new(Point::new(0, 0), PITCH, w, h, b).unwrap());
    compare_layers(d, &ja, &jb).unwrap()
}

// req: REQ_UI_297
#[test]
fn req_ui_297_output_compare_result_identical_gpu_cpu() {
    let (w, h) = (240u32, 180u32);
    let a = layer(11, 60, w as i64, h as i64);
    let mut b = a.clone();
    // An empty place of the layer for the added rectangle.
    let ra = RasterJob::new(Point::new(0, 0), PITCH, w, h, &a).unwrap().reference();
    let free = |x: u32, y: u32| (0..20).all(|dx| (0..15).all(|dy| !ra.get(x + dx, y + dy)));
    let (fx, fy) = (0..h - 15).flat_map(|y| (0..w - 20).map(move |x| (x, y))).find(|&(x, y)| free(x, y)).expect("no empty place");
    let (x0, y0) = (fx as i64 * PITCH + 3_000, fy as i64 * PITCH + 3_000);
    // A removed shape, a moved shape and an added one.
    b.remove(5);
    if let Shape::Capsule { a: p, b: q, .. } = &mut b[40].shape {
        p.x += 3 * PITCH;
        q.x += 3 * PITCH;
    }
    b.push(Drawn { shape: Shape::Rect(Rect { min: Point::new(x0, y0), max: Point::new(x0 + 400_000, y0 + 300_000) }), dark: true });
    let want = compare(None, &a, &b, w, h);
    assert!(want.len() >= 2, "the edit made too few differences: {want:?}");
    assert!(want.iter().any(|d| d.region.min.x <= x0 + 20_000 && d.region.max.x >= x0 + 380_000 && d.region.min.y <= y0 + 20_000 && d.region.max.y >= y0 + 280_000), "the added rectangle is not reported: {want:?}");
    assert!(want.iter().all(|d| d.samples > 0 && d.pixels > 0));
    let mut adapters = 0;
    for software in [true, false] {
        let Some(p) = pool(software) else { continue };
        adapters += 1;
        for mode in [ComputeMode::Off, ComputeMode::On] {
            let d = dispatch(&p, mode);
            let got = compare(Some(&d), &a, &b, w, h);
            assert_eq!(got, want, "the differences with compute {mode:?} (software {software}) are not the CPU's");
            assert_eq!(d.stats().gpu_fallbacks, 0);
            assert_eq!(d.stats().gpu_runs > 0, mode == ComputeMode::On);
        }
    }
    assert!(adapters > 0 || std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok());
    // Identical layers have no differences, and a nanometre that flips one pixel centre is a
    // candidate that exact geometry does not confirm.
    assert!(compare(None, &a, &a, w, h).is_empty());
    let c = |x: i64, y: i64| Point::new(x * PITCH + PITCH / 2, y * PITCH + PITCH / 2);
    let rect = |x1: i64| vec![Drawn { shape: Shape::Rect(Rect { min: c(2, 2), max: Point::new(x1, c(6, 6).y) }), dark: true }];
    assert!(compare(None, &rect(c(9, 0).x), &rect(c(9, 0).x - 1), 16, 10).is_empty(), "a one nanometre change was reported");
    let moved = compare(None, &rect(c(9, 0).x), &rect(c(9, 0).x + PITCH), 16, 10);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!((moved[0].region.min, moved[0].region.max), (Point::new(10 * PITCH, 2 * PITCH), Point::new(11 * PITCH, 7 * PITCH)));
}

// req: REQ_UI_296
#[test]
fn req_ui_296_raster_runs_on_gpu_for_large_layer() {
    let Some(p) = pool(true) else { return };
    let auto = dispatch(&p, ComputeMode::Auto);
    let large = job(3, 400, 1200, 900);
    assert!(raster_on_gpu(&auto, &large), "a large layer is not assigned to the GPU");
    let out = auto.run(&LayerRasteriser, &large);
    assert_eq!((out.path, out.fallback.is_none()), (Path::Gpu, true));
    let gpu = out.confirm(|c| large.resolve(c));
    let st = auto.stats();
    assert_eq!((st.gpu_runs, st.gpu_fallbacks), (1, 0));
    assert_same("large layer", &gpu, &rasterise_layer(None, &large));
    assert!(gpu.count() > 10_000);
    // A small layer is not worth the upload, and compute off keeps everything on the CPU.
    let small = job(3, 20, 40, 40);
    assert!(!raster_on_gpu(&auto, &small));
    assert_eq!(auto.run(&LayerRasteriser, &small).path, Path::Cpu);
    let off = dispatch(&p, ComputeMode::Off);
    assert!(!raster_on_gpu(&off, &large));
    assert_eq!(off.run(&LayerRasteriser, &large).path, Path::Cpu);
    // A layer that does not fit one pass falls back to the CPU instead of failing.
    let huge = RasterJob::new(Point::new(0, 0), 2, 5000, 5000, &[Drawn { shape: Shape::Rect(Rect { min: Point::new(0, 0), max: Point::new(1000, 1000) }), dark: true }]).unwrap();
    let on = dispatch(&p, ComputeMode::On);
    assert!(!raster_on_gpu(&on, &huge));
    let out = on.run(&LayerRasteriser, &huge);
    assert_eq!((out.path, out.fallback.is_some()), (Path::Cpu, true));
    assert_eq!(out.confirm(|c| huge.resolve(c)).count(), 500 * 500);
}
