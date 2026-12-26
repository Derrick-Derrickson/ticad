//! Zone fill as a cancellable job with fill revision stamps (T2.407).

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use ticad_core::jobs::{JobClass, Jobs};
use ticad_core::ops::Op;
use ticad_core::pipeline::Pipeline;
use ticad_core::session::Session;
use ticad_core::snapshot::Snapshot;
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_model::padstack::Padstack;
use ticad_model::{
    Board, Drill, Footprint, Graphic, GraphicGeom, Keepout, LayerId, LayerSet, NetId, Pad,
    PadKind, PadShape, Point, Shape, Track, TrackGeom, Zone, ZoneConnection,
};

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn corpus(rel: &str) -> Option<PathBuf> {
    let mut d = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        let c = d.join("corpus/boards").join(rel);
        if c.exists() {
            return Some(c);
        }
        if !d.pop() {
            return None;
        }
    }
}

fn open_corpus_session(rel: &str) -> Option<(Session, TempDir)> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let src_pcb = corpus(rel)?;
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ticad-fill-job-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )));
    fs::create_dir_all(&dir.0).unwrap();
    let name = src_pcb.file_name().unwrap();
    fs::copy(&src_pcb, dir.0.join(name)).unwrap();
    let pro = src_pcb.with_extension("kicad_pro");
    if pro.exists() {
        fs::copy(&pro, dir.0.join(pro.file_name().unwrap())).unwrap();
    }
    let dru = src_pcb.with_extension("kicad_dru");
    if dru.exists() {
        fs::copy(&dru, dir.0.join(dru.file_name().unwrap())).unwrap();
    }
    let mut s = Session::open(dir.0.join(name)).unwrap();
    let jobs = Arc::new(Jobs::new(4));
    let pipe = Arc::new(
        Pipeline::new(jobs, s.latest(), vec![Arc::new(ticad_zone::job::ZoneStage)]).unwrap(),
    );
    s.set_pipeline(pipe);
    Some((s, dir))
}

fn line_graphic(layer: LayerId, a: Point, b: Point, width: i64, uuid: &str) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a, b }),
        layer,
        width,
        filled: false,
        net: NetId(0),
        uuid: uuid.into(),
    }
}

fn make_synthetic_session() -> Session {
    let mut b = Board::new();
    let gnd = b.intern_net("GND");
    let sig = b.intern_net("SIG");
    let mut ls = LayerSet::EMPTY;
    ls.insert(LayerId::F_CU);
    // 20x20 mm board outline on Edge.Cuts.
    let pts = [
        Point::new(0, 0),
        Point::new(20_000_000, 0),
        Point::new(20_000_000, 20_000_000),
        Point::new(0, 20_000_000),
    ];
    for i in 0..4 {
        b.graphics.push(line_graphic(
            LayerId::EDGE_CUTS,
            pts[i],
            pts[(i + 1) % 4],
            100_000,
            &format!("edge-{i}"),
        ));
    }
    // Zone 1: F.Cu, 2..10 mm x 2..18 mm.
    b.zones.push(Zone {
        net: gnd,
        layers: ls,
        name: "Z1".into(),
        priority: 0,
        outline: vec![vec![
            Point::new(2_000_000, 2_000_000),
            Point::new(10_000_000, 2_000_000),
            Point::new(10_000_000, 18_000_000),
            Point::new(2_000_000, 18_000_000),
        ]],
        fills: Default::default(),
        clearance: 250_000,
        min_thickness: 200_000,
        thermal_gap: 300_000,
        thermal_bridge_width: 400_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "z-1".into(),
    });
    // Zone 2: F.Cu, 12..18 mm x 2..18 mm.
    b.zones.push(Zone {
        net: sig,
        layers: ls,
        name: "Z2".into(),
        priority: 0,
        outline: vec![vec![
            Point::new(12_000_000, 2_000_000),
            Point::new(18_000_000, 2_000_000),
            Point::new(18_000_000, 18_000_000),
            Point::new(12_000_000, 18_000_000),
        ]],
        fills: Default::default(),
        clearance: 250_000,
        min_thickness: 200_000,
        thermal_gap: 300_000,
        thermal_bridge_width: 400_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "z-2".into(),
    });

    let snap = Arc::new(Snapshot::new(0, Arc::new(b)));
    let mut s = Session::from_snapshot(&snap, None);
    let jobs = Arc::new(Jobs::new(2));
    let pipe = Arc::new(
        Pipeline::new(jobs, s.latest(), vec![Arc::new(ticad_zone::job::ZoneStage)]).unwrap(),
    );
    s.set_pipeline(pipe);
    s
}

fn wait_pipeline(s: &Session) -> Arc<Snapshot> {
    let pipe = s.pipeline().unwrap();
    assert!(pipe.wait_current(Duration::from_secs(10)), "pipeline timed out");
    s.snapshot()
}

fn fill_zones_via_job(s: &mut Session, zones: &[String]) {
    let snap = s.snapshot();
    let jobs = Jobs::new(2);
    let zones_owned = zones.to_vec();
    let ops = jobs
        .spawn(JobClass::Foreground, "fill-test", move |ctx| {
            ticad_zone::job::fill(&snap, &zones_owned, ctx)
        })
        .recv()
        .unwrap()
        .unwrap()
        .unwrap();
    s.apply(ops).unwrap();
}

fn fnv(h: &mut u64, v: i64) {
    for b in v.to_le_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

fn ops_hash(ops: &[Op]) -> (u64, usize) {
    let mut h = 0xcbf29ce484222325u64;
    let mut n = 0;
    for op in ops {
        if let Op::SetZoneFills { uuid, fills } = op {
            for b in uuid.as_bytes() {
                fnv(&mut h, *b as i64);
            }
            for (l, pts) in fills.iter() {
                fnv(&mut h, l.0 as i64);
                fnv(&mut h, pts.len() as i64);
                n += pts.len();
                for p in pts {
                    fnv(&mut h, p.x);
                    fnv(&mut h, p.y);
                }
            }
        }
    }
    (h, n)
}

const CORPUS: &[&str] = &[
    "ecc83/ecc83-pp.kicad_pcb",
    "interf_u/interf_u.kicad_pcb",
    "pic_programmer/pic_programmer.kicad_pcb",
    "stickhub/StickHub.kicad_pcb",
];

struct ThreadCountingCtx<'a> {
    inner: &'a dyn TaskCtx,
    threads: Mutex<HashSet<ThreadId>>,
}

impl<'a> ThreadCountingCtx<'a> {
    fn new(inner: &'a dyn TaskCtx) -> Self {
        Self { inner, threads: Mutex::new(HashSet::new()) }
    }
}

impl TaskCtx for ThreadCountingCtx<'_> {
    fn cancelled(&self) -> bool {
        self.inner.cancelled()
    }

    fn yield_point(&self) {
        self.inner.yield_point();
    }

    fn scheduled(&self) -> bool {
        self.inner.scheduled()
    }

    fn run_tasks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        self.inner.run_tasks(n, &|i| {
            self.threads.lock().unwrap().insert(std::thread::current().id());
            f(i);
        });
    }
}

// req: REQ_RTE_146
#[test]
fn req_rte_146_fill_uses_several_threads_and_is_identical_at_1_2_4_8() {
    let mut saw_corpus = false;
    let mut max_threads_at_4 = 0usize;
    for rel in CORPUS {
        let Some(path) = corpus(rel) else {
            eprintln!("corpus board {rel} not found, skipping");
            continue;
        };
        saw_corpus = true;
        let (b, _) = ticad_model::load(&path).unwrap();
        let zone_ids: Vec<String> = b
            .zones
            .iter()
            .filter(|z| z.keepout.is_none())
            .map(|z| z.uuid.clone())
            .collect();
        let snap = Arc::new(Snapshot::new(0, Arc::new(b)));

        let run_with = |threads: usize| -> ((u64, usize), usize) {
            let jobs = Jobs::new(threads);
            let snap = snap.clone();
            let ids = zone_ids.clone();
            let (ops, used_threads) = jobs
                .spawn(JobClass::Foreground, "fill-par", move |ctx| {
                    let tasks = ctx.tasks();
                    let counting = ThreadCountingCtx::new(&tasks);
                    let ops = ticad_zone::job::fill_in(&snap, &ids, &counting)?;
                    Ok::<_, Cancelled>((ops, counting.threads.lock().unwrap().len()))
                })
                .recv()
                .unwrap()
                .unwrap()
                .unwrap();
            (ops_hash(&ops), used_threads)
        };

        let (one, _) = run_with(1);
        for threads in [2, 4, 8] {
            let (hash, used) = run_with(threads);
            assert_eq!(hash, one, "{rel} at {threads} threads");
            if threads == 4 {
                max_threads_at_4 = max_threads_at_4.max(used);
            }
        }
    }
    if saw_corpus {
        assert!(
            max_threads_at_4 > 1,
            "expected fill with Jobs::new(4) to run on > 1 thread, saw {max_threads_at_4}"
        );
    }
}

// req: REQ_RUL_101
#[test]
fn req_rul_101_fill_out_of_date_after_track_added_inside() {
    let mut s = make_synthetic_session();
    fill_zones_via_job(&mut s, &["z-1".into(), "z-2".into()]);
    let snap = wait_pipeline(&s);
    let fill_rev = snap.rev;
    assert!(
        ticad_zone::job::out_of_date(&snap).is_empty(),
        "freshly filled zones must be current"
    );
    assert_eq!(
        ticad_zone::job::filled_at_in(&snap).and_then(|m| m.get("z-1").copied()),
        Some(fill_rev),
        "filled_at stamp must record the commit revision"
    );

    // Add a track inside z-1 (x=4..8 mm, y=10 mm) on F.Cu.
    s.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::new(4_000_000, 10_000_000),
            b: Point::new(8_000_000, 10_000_000),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: "t-inside".into(),
    })])
    .unwrap();
    let snap = wait_pipeline(&s);
    let stale = ticad_zone::job::out_of_date(&snap);
    assert_eq!(stale, vec!["z-1".to_string()]);
}

// req: REQ_RUL_101
#[test]
fn req_rul_101_unrelated_edit_leaves_fill_current() {
    let mut s = make_synthetic_session();
    fill_zones_via_job(&mut s, &["z-1".into(), "z-2".into()]);
    let snap = wait_pipeline(&s);
    assert!(ticad_zone::job::out_of_date(&snap).is_empty());

    // 1. Track on B.Cu inside z-1's XY box (z-1 is only on F.Cu).
    // 2. Track on F.Cu outside both zones (x=0.5..1.0 mm).
    // 3. Silkscreen graphic over z-1.
    s.apply(vec![
        Op::AddTrack(Track {
            geom: TrackGeom::Segment {
                a: Point::new(4_000_000, 10_000_000),
                b: Point::new(8_000_000, 10_000_000),
            },
            width: 250_000,
            layer: LayerId::B_CU,
            net: NetId(0),
            locked: false,
            uuid: "t-bcu".into(),
        }),
        Op::AddTrack(Track {
            geom: TrackGeom::Segment {
                a: Point::new(500_000, 500_000),
                b: Point::new(1_000_000, 500_000),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(0),
            locked: false,
            uuid: "t-outside".into(),
        }),
        Op::Add(ticad_model::Item::Graphic(line_graphic(
            LayerId::F_SILKS,
            Point::new(4_000_000, 4_000_000),
            Point::new(8_000_000, 4_000_000),
            150_000,
            "g-silk",
        ))),
    ])
    .unwrap();
    let snap = wait_pipeline(&s);
    assert!(
        ticad_zone::job::out_of_date(&snap).is_empty(),
        "unrelated edits must leave fills current"
    );
}

#[test]
fn fill_job_cancels_within_one_task() {
    let Some((s, _dir)) = open_corpus_session("stickhub/StickHub.kicad_pcb") else {
        eprintln!("corpus board stickhub not found, skipping");
        return;
    };
    let snap = s.snapshot();
    let zone_ids: Vec<String> = snap
        .board
        .zones
        .iter()
        .filter(|z| z.keepout.is_none())
        .map(|z| z.uuid.clone())
        .collect();
    let jobs = Jobs::new(2);
    let h = jobs.spawn(JobClass::Foreground, "fill-cancel", move |ctx| {
        ticad_zone::job::fill(&snap, &zone_ids, ctx)
    });
    // Wait briefly for the job to start, then cancel it.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        if jobs.list().iter().any(|j| j.key == "fill-cancel" && j.progress.is_some_and(|(d, _)| d > 0)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let cancel_at = Instant::now();
    jobs.cancel("fill-cancel");
    let res = h.recv().unwrap().unwrap();
    assert!(matches!(res, Err(Cancelled)), "cancelled fill job must return Err(Cancelled)");
    assert!(
        cancel_at.elapsed() < Duration::from_secs(2),
        "cancellation took too long: {:?}",
        cancel_at.elapsed()
    );
}

// req: REQ_RUL_101
#[test]
fn req_rul_101_widened_dependencies_mark_zone_out_of_date() {
    // Verify outline, rule area (keepout), NPTH hole, and zone itself.
    let mut s = make_synthetic_session();
    fill_zones_via_job(&mut s, &["z-1".into(), "z-2".into()]);
    assert!(ticad_zone::job::out_of_date(&wait_pipeline(&s)).is_empty());

    // 1. Board outline (Edge.Cuts) edit inside z-1's area marks z-1 stale, leaves z-2 current.
    s.apply(vec![Op::Add(ticad_model::Item::Graphic(line_graphic(
        LayerId::EDGE_CUTS,
        Point::new(5_000_000, 5_000_000),
        Point::new(6_000_000, 5_000_000),
        100_000,
        "edge-cutout",
    )))])
    .unwrap();
    assert_eq!(ticad_zone::job::out_of_date(&wait_pipeline(&s)), vec!["z-1".to_string()]);

    // Refill z-1.
    fill_zones_via_job(&mut s, &["z-1".into()]);
    assert!(ticad_zone::job::out_of_date(&wait_pipeline(&s)).is_empty());

    // 2. Keepout (rule area) added inside z-2 marks z-2 stale.
    let mut ls = LayerSet::EMPTY;
    ls.insert(LayerId::F_CU);
    s.apply(vec![Op::Add(ticad_model::Item::Zone(Zone {
        net: NetId(0),
        layers: ls,
        name: "KO".into(),
        priority: 0,
        outline: vec![vec![
            Point::new(13_000_000, 5_000_000),
            Point::new(15_000_000, 5_000_000),
            Point::new(15_000_000, 7_000_000),
            Point::new(13_000_000, 7_000_000),
        ]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout {
            tracks: false,
            vias: false,
            pads: false,
            copperpour: true,
            footprints: false,
            keep_in: None,
            height: None,
            stencil: None,
        }),
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "ko-1".into(),
    }))])
    .unwrap();
    assert_eq!(ticad_zone::job::out_of_date(&wait_pipeline(&s)), vec!["z-2".to_string()]);

    // Refill z-2.
    fill_zones_via_job(&mut s, &["z-2".into()]);
    assert!(ticad_zone::job::out_of_date(&wait_pipeline(&s)).is_empty());

    // 3. Zone itself modified (z-1 clearance changed) marks z-1 stale.
    let mut z1 = s.board.zones.iter().find(|z| z.uuid == "z-1").unwrap().clone();
    z1.clearance += 100_000;
    s.apply(vec![Op::Replace(ticad_model::Item::Zone(z1))]).unwrap();
    assert_eq!(ticad_zone::job::out_of_date(&wait_pipeline(&s)), vec!["z-1".to_string()]);

    // Refill z-1.
    fill_zones_via_job(&mut s, &["z-1".into()]);
    assert!(ticad_zone::job::out_of_date(&wait_pipeline(&s)).is_empty());

    // 4. NPTH hole inside z-1 marks z-1 stale.
    let npth = Pad {
        number: "".into(),
        kind: PadKind::NpThruHole,
        shape: PadShape::Circle,
        pos: Point::new(5_000_000, 12_000_000),
        angle: 0.0,
        size: (1_000_000, 1_000_000),
        drill: Some(Drill {
            size: (800_000, 800_000),
            offset: Point::ZERO,
            info: Default::default(),
        }),
        layers: LayerSet::EMPTY,
        net: NetId(0),
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: "npth-1".into(),
    };
    let fp = Footprint {
        lib_id: "MountingHole".into(),
        reference: "H1".into(),
        value: "MountingHole".into(),
        pos: Point::new(5_000_000, 12_000_000),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![npth],
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-hole".into(),
    };
    s.apply(vec![Op::Add(ticad_model::Item::Footprint(fp))]).unwrap();
    assert_eq!(ticad_zone::job::out_of_date(&wait_pipeline(&s)), vec!["z-1".to_string()]);

    // Refill z-1, then add an Edge.Cuts segment 0.35 mm outside z-1's outline: outside
    // z-1.clearance (0.25 mm), but inside rules.min_copper_edge_clearance (0.50 mm).
    fill_zones_via_job(&mut s, &["z-1".into()]);
    assert!(ticad_zone::job::out_of_date(&wait_pipeline(&s)).is_empty());
    s.apply(vec![Op::Add(ticad_model::Item::Graphic(line_graphic(
        LayerId::EDGE_CUTS,
        Point::new(1_650_000, 5_000_000),
        Point::new(1_650_000, 10_000_000),
        100_000,
        "edge-near-z1",
    )))])
    .unwrap();
    assert_eq!(ticad_zone::job::out_of_date(&wait_pipeline(&s)), vec!["z-1".to_string()]);
}

// req: REQ_RUL_101
#[test]
fn filled_at_stamp_equals_refill_rev_when_batched_with_later_edit() {
    let mut s = make_synthetic_session();
    fill_zones_via_job(&mut s, &["z-1".into(), "z-2".into()]);
    let refill_rev = s.snapshot().rev;

    // Apply a later edit before waiting on the pipeline so both commits are processed in one
    // pipeline batch.
    s.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::new(13_000_000, 10_000_000),
            b: Point::new(16_000_000, 10_000_000),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: "t-in-z2".into(),
    })])
    .unwrap();
    let batch_rev = s.snapshot().rev;
    assert!(batch_rev > refill_rev);

    let snap = wait_pipeline(&s);
    assert_eq!(
        ticad_zone::job::filled_at_in(&snap).and_then(|m| m.get("z-1").copied()),
        Some(refill_rev),
        "filled_at must record the refill commit's revision, not the batch's newest revision"
    );
    assert_eq!(
        ticad_zone::job::filled_at_in(&snap).and_then(|m| m.get("z-2").copied()),
        Some(refill_rev),
    );
    assert_eq!(ticad_zone::job::out_of_date(&snap), vec!["z-2".to_string()]);
}
