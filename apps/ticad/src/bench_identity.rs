//! `ticad bench identity` (T3.135, ARCH_CORE_010, ARCH_CORE_009, ARCH_REND_006, REQ_UI_297).
//!
//! Each board is run with `gpu.compute` off (the reference) and then on, on each adapter asked
//! for. "On" is [`ComputeMode::On`]: every stage goes to the GPU whatever calibration would say.
//! What each stage produced is written out as bytes and compared byte for byte; there is no
//! tolerance anywhere. The dispatch counters of every GPU run are checked too: a stage that had
//! work and did not run on the GPU, or fell back to the CPU, fails like a difference.
//!
//! Stages: the connectivity rebuild, full DRC (given that rebuild), zone fill, an autoroute of a
//! fixed scope, the fabrication output files (with the fills of that run) and the bitmaps of the
//! copper layers. The file writers have no GPU path; their files differ only if a fill does.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use ticad_fab::raster_stage::{rasterise_layer, Drawn, RasterJob, Shape};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_gpu::{device, ComputeMode, ComputeQueue, DeviceKind, Dispatch, DispatchStats, GpuPool};
use ticad_model::{Board, LayerId, NetId, Point, Rect};
use ticad_route::auto::{autoroute_dispatch, AutoOptions};
use ticad_route::{Route, Start};
use ticad_zone::ZoneFills;

const USAGE: &str = "usage: ticad bench identity BOARD... [--corpus DIR] [--gpu ADAPTER]... [--together]\n       ticad bench identity --list-adapters";

const STAGES: [&str; 6] = ["connectivity", "drc", "zone-fill", "autoroute", "files", "raster"];

/// The fixed autoroute scope: the connections of the first nets (by number) with few pads and no
/// zone, unrouted first.
const SCOPE_NETS: usize = 6;
const SCOPE_PADS: std::ops::RangeInclusive<usize> = 2..=8;
const SCOPE_CONNECTIONS: usize = 8;
const SCOPE_LENGTH: f64 = 20e6;

/// Pixels along the longer side of a layer bitmap.
const RASTER_SIDE: i64 = 1024;

/// A fill ring with more vertices than this is drawn as its outline: the kernel tests every edge
/// of a polygon at every pixel under it, and a large pour has tens of thousands.
const RASTER_FILLED: usize = 256;

/// What one stage of one run produced.
struct StageOut {
    stage: &'static str,
    /// Named byte strings, compared one for one.
    parts: Vec<(String, Vec<u8>)>,
    stats: DispatchStats,
    /// The stage had something a GPU pass would be made for.
    gpu_work: bool,
}

struct Input {
    name: String,
    board: Board,
    idx: CopperIndex,
}

/// The adapter a run computes on.
struct Adapter {
    label: String,
    pool: Arc<GpuPool>,
}

pub fn run(args: &[String]) -> i32 {
    match try_run(args) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("ticad bench identity: {e}");
            2
        }
    }
}

fn try_run(args: &[String]) -> Result<bool, String> {
    let (mut boards, mut names): (Vec<PathBuf>, Vec<String>) = (Vec::new(), Vec::new());
    let (mut together, mut fault) = (false, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{a} needs a value\n{USAGE}"));
        match a.as_str() {
            "--list-adapters" => {
                list_adapters();
                return Ok(true);
            }
            "--corpus" => {
                let dir = value()?;
                let mut found = Vec::new();
                crate::collect_pcb_files(std::path::Path::new(&dir), &mut found);
                if found.is_empty() {
                    return Err(format!("no board under {dir}"));
                }
                found.sort();
                boards.extend(found);
            }
            "--gpu" => names.push(value()?),
            "--together" => together = true,
            // Test hook, not in USAGE: change one stage's GPU result by the smallest step.
            "--fault" => {
                let v = value()?;
                fault = Some(*STAGES.iter().find(|s| **s == v).ok_or_else(|| format!("--fault: no stage `{v}`; stages: {}", STAGES.join(", ")))?);
            }
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`\n{USAGE}")),
            s => boards.push(PathBuf::from(s)),
        }
    }
    if boards.is_empty() {
        return Err(USAGE.to_owned());
    }
    if together && names.len() < 2 {
        return Err("--together needs at least two --gpu adapters".to_owned());
    }
    let (adapters, cpu) = open_adapters(&names, together)?;

    let mut failures = 0usize;
    for path in &boards {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (board, _) = ticad_model::load(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let idx = CopperIndex::build(&board);
        let input = Input { name, board, idx };
        // gpu.compute off: the reference every GPU run must equal.
        let reference = run_stages(&input, &cpu, ComputeMode::Off, None)?;
        if let Some(r) = reference.iter().find(|r| r.stats.gpu_runs != 0) {
            return Err(format!("{}: {} used the GPU with compute off", input.name, r.stage));
        }
        let gpu_run = |a: &Adapter| run_stages(&input, &a.pool, ComputeMode::On, fault);
        let runs: Vec<Result<Vec<StageOut>, String>> = if together {
            std::thread::scope(|s| {
                let handles: Vec<_> = adapters.iter().map(|a| s.spawn(move || gpu_run(a))).collect();
                handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("a GPU run panicked".to_owned()))).collect()
            })
        } else {
            adapters.iter().map(gpu_run).collect()
        };
        for (a, run) in adapters.iter().zip(runs) {
            for (want, got) in reference.iter().zip(run?) {
                let mode = if together { " (together)" } else { "" };
                let line = format!("{}: {}", input.name, got.stage);
                let DispatchStats { gpu_runs, gpu_fallbacks, .. } = got.stats;
                let counts = format!("gpu passes {gpu_runs}, fallbacks {gpu_fallbacks}");
                if let Some(diff) = difference(&want.parts, &got.parts) {
                    failures += 1;
                    sayln!("{line}: DIFFERS on {}{mode}: {diff}", a.label);
                } else if gpu_fallbacks != 0 || (got.gpu_work && gpu_runs == 0) {
                    failures += 1;
                    sayln!("{line}: NOT RUN ON THE GPU on {}{mode}: {counts}", a.label);
                } else {
                    let bytes: usize = got.parts.iter().map(|p| p.1.len()).sum();
                    sayln!("{line}: identical on {}{mode}: {bytes} bytes; {counts}", a.label);
                }
            }
        }
    }
    if failures == 0 {
        sayln!("identity: identical on {} board(s)", boards.len());
    } else {
        sayln!("identity: FAILED, {failures} stage run(s)");
    }
    Ok(failures == 0)
}

/// `kind`, device type, key and the driver's name of every adapter, tab separated.
fn list_adapters() {
    let types: Vec<(String, String)> = device::enumerate_unique()
        .iter()
        .map(|a| {
            let i = a.get_info();
            (device::physical_key(&i), format!("{:?}", i.device_type))
        })
        .collect();
    for a in GpuPool::enumerate_adapters() {
        let ty = types.iter().find(|t| t.0 == a.physical_key).map_or("Other", |t| &t.1);
        sayln!("{}\t{ty}\t{}\t{}", kind(a.info.kind), a.physical_key, a.info.name);
    }
}

fn kind(k: DeviceKind) -> &'static str {
    match k {
        DeviceKind::Hardware => "hardware",
        DeviceKind::Software => "software",
    }
}

/// The adapters to compute on (`names`, or the default selection), and the pool of the CPU
/// reference. With `together` every pool holds every adapter's queue, its own first.
fn open_adapters(names: &[String], together: bool) -> Result<(Vec<Adapter>, Arc<GpuPool>), String> {
    let default = std::env::var("TICAD_GPU").ok();
    let prefs: Vec<Option<&str>> = match names {
        [] => vec![default.as_deref()],
        _ => names.iter().map(|n| Some(n.as_str())).collect(),
    };
    let (mut opened, mut labels) = (Vec::new(), Vec::new());
    for p in prefs {
        let chosen = device::select(p).map_err(|e| e.to_string())?;
        let key = device::physical_key(&chosen.adapter.get_info());
        let o = device::open_selection(chosen, p.is_none()).map_err(|e| e.to_string())?;
        // Two cards may share a name, so a hardware adapter is also named by where it sits.
        labels.push(match o.2.kind {
            DeviceKind::Hardware => format!("{} [hardware {key}]", o.2.name),
            DeviceKind::Software => format!("{} [software]", o.2.name),
        });
        opened.push(o);
    }
    let queues: Vec<Arc<ComputeQueue>> = opened.iter().map(|(d, q, _)| ComputeQueue::for_device(d, q)).collect();
    let adapters = opened
        .iter()
        .enumerate()
        .zip(labels)
        .map(|((k, o), label)| {
            let mut pool = GpuPool::from_devices(o.clone(), Vec::new());
            if together {
                pool.compute = queues.iter().cycle().skip(k).take(queues.len()).cloned().collect();
            }
            Adapter { label, pool: Arc::new(pool) }
        })
        .collect();
    let cpu = Arc::new(GpuPool::from_devices(opened[0].clone(), Vec::new()));
    Ok((adapters, cpu))
}

/// Where the first difference between two runs of a stage is, if they differ.
fn difference(want: &[(String, Vec<u8>)], got: &[(String, Vec<u8>)]) -> Option<String> {
    if want.len() != got.len() {
        return Some(format!("{} results with compute off, {} with it on", want.len(), got.len()));
    }
    want.iter().zip(got).find(|(w, g)| w != g).map(|(w, g)| {
        if w.0 != g.0 {
            return format!("`{}` with compute off, `{}` with it on", w.0, g.0);
        }
        let at = w.1.iter().zip(&g.1).position(|(a, b)| a != b).unwrap_or(w.1.len().min(g.1.len()));
        format!("{} at byte {at} ({} bytes off, {} on)", w.0, w.1.len(), g.1.len())
    })
}

/// Every stage of one board on `pool`. `fault` names a stage whose result is changed before it is
/// written out (only there: the stages after it get the true result).
fn run_stages(input: &Input, pool: &Arc<GpuPool>, mode: ComputeMode, fault: Option<&str>) -> Result<Vec<StageOut>, String> {
    let (b, idx) = (&input.board, &input.idx);
    let dispatch = || {
        let mut d = Dispatch::new(Some(pool.clone()));
        d.set_mode(mode);
        d
    };
    let no_fault = |stage: &str| Err(format!("{}: nothing in {stage} to change", input.name));
    let mut out = Vec::new();

    let d = dispatch();
    let conn = ticad_conn::compute_dispatch(b, idx, &d);
    {
        let mut ratsnest = conn.ratsnest.clone();
        let mut cluster = conn.cluster.clone();
        if fault == Some("connectivity") {
            match (ratsnest.first_mut(), cluster.first_mut()) {
                (Some(e), _) => e.a.x += 1,
                (None, Some(c)) => *c += 1,
                (None, None) => return no_fault("connectivity"),
            }
        }
        let layers = b.copper_stack();
        let mut on_layers = String::new();
        for it in &idx.items {
            for &l in &layers {
                on_layers.push(if conn.is_connected_on(it.item, l) { '1' } else { '0' });
            }
        }
        let mut edges = String::new();
        for e in &ratsnest {
            let _ = writeln!(edges, "{e:?}");
        }
        out.push(StageOut {
            stage: "connectivity",
            parts: vec![
                ("clusters".into(), format!("{cluster:?}").into_bytes()),
                ("ratsnest".into(), edges.into_bytes()),
                ("dangling".into(), format!("{:?}", conn.dangling).into_bytes()),
                ("layers connected".into(), on_layers.into_bytes()),
            ],
            stats: d.stats(),
            gpu_work: !idx.items.is_empty(),
        });
    }

    let d = dispatch();
    {
        let opt = ticad_drc::DrcOptions::default();
        let ctx = ticad_drc::check::Ctx::new(b, idx, &opt).with_dispatch(Some(&d)).with_conn(Some(&conn));
        let mut found = ticad_drc::check::Registry::default_checks().run(&ctx, None);
        ticad_drc::waiver::apply_waivers(b, &mut found);
        if fault == Some("drc") {
            let Some(v) = found.first_mut() else { return no_fault("drc") };
            v.pos.x += 1;
        }
        let mut list = String::new();
        for v in &found {
            let _ = writeln!(list, "{v:?}");
        }
        let clearance = ticad_drc::DrcConfig::from_board(b).is_enabled("copper_clearance", opt.mode);
        out.push(StageOut { stage: "drc", parts: vec![("violations".into(), list.into_bytes())], stats: d.stats(), gpu_work: clearance && !idx.items.is_empty() });
    }

    let d = dispatch();
    let (fills, fill_stats) = ticad_zone::fill_all_dispatch(b, &d);
    {
        let mut shown = fills.clone();
        if fault == Some("zone-fill") {
            let Some(p) = shown.iter_mut().flatten().find_map(|f| f.1.first_mut()) else { return no_fault("zone-fill") };
            p.x += 1;
        }
        let mut vertices = String::new();
        for (z, zone) in shown.iter().enumerate() {
            for (l, ring) in zone {
                let _ = writeln!(vertices, "zone {z} {l:?} {ring:?}");
            }
        }
        let report = format!("{:?}\n{:?}", fill_stats.spoke_counts, fill_stats.warnings);
        let zones = b.zones.iter().any(|z| z.keepout.is_none() && !z.outline.is_empty() && !z.layers.copper().is_empty());
        out.push(StageOut {
            stage: "zone-fill",
            parts: vec![("vertices".into(), vertices.into_bytes()), ("spokes and warnings".into(), report.into_bytes())],
            stats: d.stats(),
            gpu_work: zones,
        });
    }

    let d = dispatch();
    {
        let (text, planned) = autoroute(b, &d, fault == Some("autoroute"));
        if fault == Some("autoroute") && planned == 0 {
            return no_fault("autoroute");
        }
        out.push(StageOut { stage: "autoroute", parts: vec![("tracks".into(), text.into_bytes())], stats: d.stats(), gpu_work: planned > 0 });
    }

    let mut filled = b.clone();
    let ids: Vec<_> = filled.zones.iter_ids().map(|(id, _)| id).collect();
    let mut zone = 0;
    filled.zones.for_each_mut(&ids, |_, z| {
        if z.keepout.is_none() {
            z.fills = Arc::new(fills[zone].clone());
        }
        zone += 1;
    });
    {
        let mut parts: Vec<(String, Vec<u8>)> = ticad_fab::fab_files(&filled, "identity").into_iter().map(|f| (f.name, f.text.into_bytes())).collect();
        if fault == Some("files") {
            let Some(c) = parts.first_mut().and_then(|p| p.1.last_mut()) else { return no_fault("files") };
            *c ^= 1;
        }
        out.push(StageOut { stage: "files", parts, stats: DispatchStats::default(), gpu_work: false });
    }

    let d = dispatch();
    {
        let jobs = raster_jobs(&filled, idx, &fills)?;
        let gpu_work = !jobs.is_empty();
        let mut parts: Vec<(String, Vec<u8>)> = jobs.iter().map(|(l, j)| (format!("bitmap of {}", l.name()), rasterise_layer(Some(&d), j).px)).collect();
        if fault == Some("raster") {
            let Some(c) = parts.first_mut().and_then(|p| p.1.first_mut()) else { return no_fault("raster") };
            *c ^= 1;
        }
        out.push(StageOut { stage: "raster", parts, stats: d.stats(), gpu_work });
    }
    Ok(out)
}

/// Autoroute the fixed scope on a copy of `b`: the scope's nets are unrouted, then each
/// connection is routed in turn and kept. Returns every result and its tracks and vias (without
/// their random identifiers), and the number of connections routed.
fn autoroute(b: &Board, d: &Dispatch, fault: bool) -> (String, usize) {
    let zoned: BTreeSet<NetId> = b.zones.iter().map(|z| z.net).collect();
    let mut pads: std::collections::BTreeMap<NetId, usize> = Default::default();
    for p in b.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| !p.net.is_none()) {
        *pads.entry(p.net).or_default() += 1;
    }
    let nets: BTreeSet<NetId> = pads.into_iter().filter(|(n, c)| SCOPE_PADS.contains(c) && !zoned.contains(n)).map(|p| p.0).take(SCOPE_NETS).collect();
    let mut work = b.clone();
    work.tracks.retain(|t| !nets.contains(&t.net));
    work.vias.retain(|v| !nets.contains(&v.net));
    let mut idx = CopperIndex::build(&work);
    // The scope is found on the CPU, so it is the same whatever `d` does.
    let mut edges = ticad_conn::compute(&work, &idx).ratsnest;
    edges.retain(|e| nets.contains(&e.net) && e.length <= SCOPE_LENGTH && matches!(e.a_item, ItemRef::Pad { .. }));
    edges.truncate(SCOPE_CONNECTIONS);
    let opts = AutoOptions::default();
    let (mut text, mut routed) = (String::new(), 0);
    for e in &edges {
        let ItemRef::Pad { fp, pad } = e.a_item else { continue };
        let f = &work.footprints[fp as usize];
        let spec = format!("{}.{}", f.reference, f.pads[pad as usize].number);
        let mut route = match Route::begin(&work, &idx, Start::Pad(&spec), None, None) {
            Ok(r) => r,
            Err(err) => {
                let _ = writeln!(text, "{spec}: {err}");
                continue;
            }
        };
        let result = autoroute_dispatch(&work, &idx, &mut route, e.b, ticad_model::LayerSet::all_copper(), &opts, Some(d));
        let _ = writeln!(text, "{spec} to {:?}: {result:?}", e.b);
        if result.is_err() {
            continue;
        }
        routed += 1;
        for (k, t) in route.tracks.iter().enumerate() {
            let mut geom = t.geom.clone();
            if fault && routed == 1 && k == 0 {
                match &mut geom {
                    ticad_model::board::TrackGeom::Segment { b: end, .. } | ticad_model::board::TrackGeom::Arc { end, .. } => end.x += 1,
                }
            }
            let _ = writeln!(text, "track {geom:?} {} {:?} {:?}", t.width, t.layer, t.net);
        }
        for v in &route.vias {
            let _ = writeln!(text, "via {:?} {} {} {:?} {:?}", v.pos, v.size, v.drill, v.layers, v.net);
        }
        route.tracks.into_iter().for_each(|t| {
            work.tracks.push(t);
        });
        route.vias.into_iter().for_each(|v| {
            work.vias.push(v);
        });
        idx = CopperIndex::build(&work);
    }
    (text, routed)
}

fn round(p: P) -> Point {
    Point::new(p.x.round() as i64, p.y.round() as i64)
}

/// One bitmap job per copper layer with copper on it: the items of `idx` other than its (old)
/// fills, then the fills of this run, all on one grid.
fn raster_jobs(b: &Board, idx: &CopperIndex, fills: &ZoneFills) -> Result<Vec<(LayerId, RasterJob)>, String> {
    let mut layers: Vec<(LayerId, Vec<Drawn>)> = Vec::new();
    let mut bounds = Rect::EMPTY;
    for l in b.copper_stack() {
        let mut drawn = Vec::new();
        let mut draw = |shape: Shape| drawn.push(Drawn { shape, dark: true });
        for it in idx.items.iter().filter(|it| it.fill.is_none() && !it.hole_only && it.layers.contains(l)) {
            bounds = bounds.union(&it.bbox);
            for q in &it.prims {
                match q {
                    Prim::Cap { a, b, r } => draw(Shape::Capsule { a: round(*a), b: round(*b), r: r.round() as i64 }),
                    Prim::Poly { pts } if pts.len() >= 3 => draw(Shape::Polygon(pts.iter().map(|p| round(*p)).collect())),
                    Prim::Poly { .. } => {}
                    Prim::Arc { c, rad, a0, sweep, w } => {
                        let at = |k: i32| {
                            let a = a0 + sweep * f64::from(k) / 16.0;
                            round(P::new(c.x + rad * a.cos(), c.y + rad * a.sin()))
                        };
                        (0..16).for_each(|k| draw(Shape::Capsule { a: at(k), b: at(k + 1), r: w.round() as i64 }));
                    }
                }
            }
        }
        for (_, ring) in fills.iter().flatten().filter(|f| f.0 == l && f.1.len() >= 3) {
            ring.iter().for_each(|&p| bounds.add_point(p));
            if ring.len() <= RASTER_FILLED {
                draw(Shape::Polygon(ring.clone()));
            } else {
                // One pixel or so wide at any board size, through every vertex.
                for (k, &a) in ring.iter().enumerate() {
                    draw(Shape::Capsule { a, b: ring[(k + 1) % ring.len()], r: 50_000 });
                }
            }
        }
        if !drawn.is_empty() {
            layers.push((l, drawn));
        }
    }
    if layers.is_empty() {
        return Ok(Vec::new());
    }
    // An even pitch (pixel centres are integers) that gives the longer side RASTER_SIDE pixels.
    let side = bounds.width().max(bounds.height());
    let pitch = (side / RASTER_SIDE / 2 + 1) * 2;
    let origin = Point::new(bounds.min.x - pitch, bounds.min.y - pitch);
    let (w, h) = ((bounds.width() / pitch + 3) as u32, (bounds.height() / pitch + 3) as u32);
    layers.into_iter().map(|(l, drawn)| RasterJob::new(origin, pitch, w, h, &drawn).map(|j| (l, j)).map_err(|e| format!("{}: {e}", l.name()))).collect()
}
