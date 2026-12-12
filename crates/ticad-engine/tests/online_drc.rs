//! Acceptance tests for incremental online DRC (T2.558: REQ_RUL_150).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ticad_agent::quiet::{self, QuietSpec};
use ticad_core::ops::Op;
use ticad_engine::{markers, Engine};
use ticad_model::{LayerId, NetId, Point, Track, TrackGeom, Via};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad-online-drc-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_board(name: &str) -> (PathBuf, TempDir) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(name);
    let dir = TempDir::new(name);
    for f in std::fs::read_dir(&src).unwrap() {
        let f = f.unwrap();
        let fname = f.file_name().to_string_lossy().into_owned();
        if f.file_type().unwrap().is_file() && fname.starts_with(&format!("{name}.")) {
            std::fs::copy(f.path(), dir.path().join(&fname)).unwrap();
        }
    }
    (dir.path().join(format!("{name}.kicad_pcb")), dir)
}

fn open_copy(name: &str) -> (Engine, TempDir) {
    let (pcb, dir) = copy_board(name);
    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    (e, dir)
}

fn open_copy_with_dru(name: &str, dru: &str) -> (Engine, TempDir) {
    let (pcb, dir) = copy_board(name);
    std::fs::write(pcb.with_extension("kicad_dru"), dru).unwrap();
    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    (e, dir)
}

fn wait_online(e: &Engine) -> BTreeSet<String> {
    let t0 = Instant::now();
    loop {
        if let Some(keys) = e.online_drc_keys() {
            return keys;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "online DRC never became current"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn quiet_spec() -> QuietSpec {
    QuietSpec {
        cpu_busy_max: 0.20,
        run_queue_max: 6,
        settle: Duration::from_secs(2),
        timeout: Duration::from_secs(10),
        interval: Duration::from_millis(500),
        ..QuietSpec::default()
    }
}

fn write_scale_50k_board(dir: &Path) -> PathBuf {
    let pcb_path = dir.join("scale50k.kicad_pcb");
    let mut s = String::with_capacity(8 * 1024 * 1024);
    s.push_str("(kicad_pcb (version 20240108) (generator \"ticad-test\")\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n");
    for i in 1..=30usize {
        let _ = writeln!(s, "\t\t({} \"In{i}.Cu\" signal)", 2 * i);
    }
    s.push_str("\t\t(2 \"B.Cu\" signal)\n\t\t(44 \"Edge.Cuts\" user)\n\t)\n\t(net 0 \"\")\n");
    for net in 1..=251usize {
        let _ = writeln!(s, "\t(net {net} \"N{net}\")");
    }
    s.push_str(
        "\t(gr_rect (start -5 -5) (end 1005 1005) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\") (uuid \"00000000-0000-0000-0000-000000000001\"))\n",
    );
    // Plane zones on every 4th inner layer, matching the 32-layer reference-scale layout.
    for (zi, layer_idx) in [2usize, 6, 10, 14, 18, 22, 26].into_iter().enumerate() {
        let _ = writeln!(
            s,
            "\t(zone (net 251) (net_name \"N251\") (layer \"In{layer_idx}.Cu\") (uuid \"40000000-0000-0000-0000-{zi:012x}\")\n\
             \t\t(connect_pads (clearance 0.25))\n\
             \t\t(min_thickness 0.2)\n\
             \t\t(polygon (pts (xy 0 0) (xy 1000 0) (xy 1000 1000) (xy 0 1000)))\n\
             \t)"
        );
    }
    // 50,000 connected tracks arranged in 250 rows x 200 segments on F.Cu / B.Cu,
    // one net per row, terminated at each row's ends by SMD pads so the board is clean.
    for row in 0..250usize {
        let y = (row as f64) * 4.0 + 1.0;
        let layer = if row % 2 == 0 { "F.Cu" } else { "B.Cu" };
        let net = row + 1;
        let net_name = format!("N{net}");
        let x_start = 1.0;
        let x_end = 1.0 + 200.0 * 4.0;
        let _ = writeln!(
            s,
            "\t(footprint \"R\" (layer \"{layer}\") (at {x_start:.3} {y:.3}) (uuid \"20000000-0000-0000-0000-{row:012x}\")\n\
             \t\t(pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"{layer}\") (net {net} \"{net_name}\"))\n\
             \t)"
        );
        let _ = writeln!(
            s,
            "\t(footprint \"R\" (layer \"{layer}\") (at {x_end:.3} {y:.3}) (uuid \"30000000-0000-0000-0000-{row:012x}\")\n\
             \t\t(pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"{layer}\") (net {net} \"{net_name}\"))\n\
             \t)"
        );
        for col in 0..200usize {
            let i = row * 200 + col;
            let x0 = 1.0 + (col as f64) * 4.0;
            let x1 = x0 + 4.0;
            let _ = writeln!(
                s,
                "\t(segment (start {x0:.3} {y:.3}) (end {x1:.3} {y:.3}) (width 0.25) (layer \"{layer}\") (net {net}) (uuid \"10000000-0000-0000-0000-{i:012x}\"))"
            );
        }
    }
    s.push_str(")\n");
    std::fs::write(&pcb_path, s).unwrap();
    pcb_path
}

fn measure_50k_edit(e: &mut Engine) -> Duration {
    let initial_markers = e.markers().unwrap().len();
    let (a, b, layer, alt_net) = {
        let board = e.board().unwrap();
        let t0 = &board.tracks[0];
        let (p0, p1) = t0.endpoints();
        let alt = NetId(if t0.net.0 == 1 { 2 } else { 1 });
        (
            Point::new(p0.x, p0.y + 250_000),
            Point::new(p1.x, p1.y + 250_000),
            t0.layer,
            alt,
        )
    };
    let t_commit = Instant::now();
    e.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment { a, b },
        width: 200_000,
        layer,
        net: alt_net,
        locked: false,
        uuid: String::new(),
    })])
    .unwrap();

    // Wait for the new revision's markers to be published by the online DRC stage.
    let rev = e.snapshot().unwrap().rev;
    let store = loop {
        let snap = e.snapshot().unwrap();
        if snap.rev == rev
            && e.online_drc_keys().is_some()
            && let Some(store) = markers::online_from_snapshot(&snap)
        {
            break store;
        }
        assert!(
            t_commit.elapsed() < Duration::from_secs(60),
            "online DRC markers never published on 50k-track board"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    let elapsed = t_commit.elapsed();

    assert_eq!(e.markers().unwrap().len(), store.len());
    assert!(
        store.len() > initial_markers,
        "expected new clearance violation marker after edit (before {initial_markers}, after {})",
        store.len()
    );
    assert!(
        store.iter().any(|m| m.kind == "clearance"),
        "expected a clearance marker in published MarkerStore"
    );
    elapsed
}

// req: REQ_RUL_150
#[test]
fn req_rul_150_edit_checked_and_violations_shown_within_200_ms_on_50000_tracks() {
    let in_ci = std::env::var_os("CI").is_some() || cfg!(debug_assertions);
    let spec = quiet_spec();

    let dir = TempDir::new("scale50k");
    let pcb_path = write_scale_50k_board(dir.path());

    let mut e = Engine::new();
    e.open(&pcb_path).unwrap();
    assert_eq!(e.board().unwrap().tracks.len(), 50_000);

    // Wait for initial online DRC and markers to settle before timing the incremental edit.
    let _ = wait_online(&e);

    let (elapsed, quiet_summary) = if in_ci {
        (measure_50k_edit(&mut e), "relaxed (CI or debug build)".to_owned())
    } else {
        let mut measured = None;
        for attempt in 1..=3 {
            if !quiet::wait(&spec).is_quiet() {
                eprintln!("not measured: machine busy");
                return;
            }
            let guard = quiet::guard(&spec);
            let dt = measure_50k_edit(&mut e);
            let verdict = guard.finish();
            if !verdict.is_void() {
                measured = Some((dt, verdict.summary()));
                break;
            }
            eprintln!("void run (attempt {attempt}/3): foreign load rose during measurement, retrying");
            let _ = e.undo();
            let _ = wait_online(&e);
        }
        match measured {
            Some(pair) => pair,
            None => {
                eprintln!("not measured: every attempt voided by foreign load");
                return;
            }
        }
    };

    // Strict 200 ms bound on the performance machine (release, non-CI); relaxed bound in CI/debug.
    let limit_ms: u128 = if !in_ci {
        200
    } else if cfg!(debug_assertions) {
        15_000
    } else {
        2_000
    };
    eprintln!(
        "ticad-report 1 online_drc\nreq=REQ_RUL_150 tracks=50000 elapsed_ms={} limit_ms={} cpu_busy_max={:.2} run_queue_max={} settle_ms={} quiet={}",
        elapsed.as_millis(),
        limit_ms,
        spec.cpu_busy_max,
        spec.run_queue_max,
        spec.settle.as_millis(),
        quiet_summary,
    );
    assert!(
        elapsed.as_millis() <= limit_ms,
        "online DRC took {elapsed:?}, exceeding {limit_ms} ms"
    );
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn f(&mut self) -> f64 {
        self.next() as f64 / (1u64 << 31) as f64
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next() as usize) % n.max(1)
    }
}

fn random_edit_with_seq(e: &mut Engine, rng: &mut Lcg, mut seq: Option<&mut usize>) -> String {
    let mut next_uuid = || match seq {
        Some(ref mut s) => {
            **s += 1;
            format!("00000000-0000-0000-0000-{:012x}", **s)
        }
        None => String::new(),
    };
    let b = e.board().unwrap().clone();
    let kind = rng.pick(10);
    let ops = match kind {
        0..=3 => {
            let f = &b.footprints[rng.pick(b.footprints.len())];
            let Some(p) = f.pads.get(rng.pick(f.pads.len())) else {
                return "skip".into();
            };
            let ang = rng.f() * std::f64::consts::TAU;
            let len = 0.5 + rng.f() * 4.0;
            let end = Point::mm(
                ticad_model::to_mm(p.pos.x) + len * ang.cos(),
                ticad_model::to_mm(p.pos.y) + len * ang.sin(),
            );
            let net = NetId(rng.pick(b.nets.len()) as u32);
            let layer = if rng.pick(2) == 0 {
                LayerId::F_CU
            } else {
                LayerId::B_CU
            };
            vec![Op::AddTrack(Track {
                geom: TrackGeom::Segment { a: p.pos, b: end },
                width: 200_000 + rng.pick(4) as i64 * 100_000,
                layer,
                net,
                locked: false,
                uuid: next_uuid(),
            })]
        }
        4..=5 if !b.tracks.is_empty() => vec![Op::RemoveTrack {
            uuid: b.tracks[rng.pick(b.tracks.len())].uuid.clone(),
        }],
        6 => {
            let f = &b.footprints[rng.pick(b.footprints.len())];
            let Some(p) = f.pads.first() else {
                return "skip".into();
            };
            let pos = Point::mm(
                ticad_model::to_mm(p.pos.x) + rng.f() * 3.0 - 1.5,
                ticad_model::to_mm(p.pos.y) + rng.f() * 3.0 - 1.5,
            );
            let net = NetId(rng.pick(b.nets.len()) as u32);
            vec![Op::AddVia(Via {
                pos,
                size: 600_000,
                drill: 300_000,
                layers: (LayerId::F_CU, LayerId::B_CU),
                net,
                locked: false,
                unused: Default::default(),
                padstack: Default::default(),
                uuid: next_uuid(),
                drill_info: Default::default(),
            })]
        }
        7 => {
            let f = &b.footprints[rng.pick(b.footprints.len())];
            let pos = Point::mm(
                ticad_model::to_mm(f.pos.x) + rng.f() * 2.0 - 1.0,
                ticad_model::to_mm(f.pos.y) + rng.f() * 2.0 - 1.0,
            );
            vec![Op::PlaceFootprint {
                reference: f.reference.clone(),
                pos,
                angle: f.angle,
            }]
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
    match e.apply(ops) {
        Ok(()) => label,
        Err(err) => format!("refused: {err}"),
    }
}

fn random_edit(e: &mut Engine, rng: &mut Lcg) -> String {
    random_edit_with_seq(e, rng, None)
}

fn check_random_edits_equal_batch(e: &mut Engine, seed: u64, steps: usize, label: &str) {
    let mut rng = Lcg(seed);
    for step in 0..steps {
        let what = random_edit(e, &mut rng);
        let online = wait_online(e);
        let batch = e.drc_keys(false).unwrap();
        let only_online: Vec<_> = online.difference(&batch).take(3).collect();
        let only_batch: Vec<_> = batch.difference(&online).take(3).collect();
        assert!(
            only_online.is_empty() && only_batch.is_empty(),
            "{label} step {step} after {what}: online-only {only_online:?}, batch-only {only_batch:?}"
        );

        let snap = e.snapshot().unwrap();
        let store = markers::online_from_snapshot(&snap).expect("MarkerStore published by online DRC");
        let marker_kinds_and_items: BTreeSet<String> = store
            .iter()
            .map(|m| {
                let mut items = m.items.clone();
                items.sort();
                format!("{}|{}", m.kind, items.join("|"))
            })
            .collect();
        assert_eq!(
            marker_kinds_and_items, online,
            "{label} step {step}: MarkerStore does not match online DRC result"
        );
    }
}

#[test]
fn online_result_equals_batch_result_after_every_edit() {
    let (mut e, _dir) = open_copy("pic_programmer");
    check_random_edits_equal_batch(&mut e, 123, 25, "pic_programmer");

    let custom_dru = "\
(version 1)
(rule \"tile_interlayer\"
  (constraint inter_layer_clearance (min 0.25mm)))
(rule \"tile_creepage\"
  (constraint creepage (min 2.0mm)))
(rule \"tile_same_net\"
  (constraint same_net_clearance (min 0.2mm)))
(rule \"tile_physical\"
  (constraint physical_clearance (min 0.2mm)))
";
    let (mut e_custom, _dir_custom) = open_copy_with_dru("pic_programmer", custom_dru);
    check_random_edits_equal_batch(&mut e_custom, 456, 15, "pic_programmer_custom_tile_rules");
}

#[test]
fn superseded_run_never_publishes_stale_markers() {
    let (mut e, _dir) = open_copy("pic_programmer");
    let _ = wait_online(&e);

    // Rapidly commit a track that creates a clearance violation (net 1 vs net 2) and immediately
    // remove it in a second commit so the first online DRC run is superseded.
    let viol_uuid = "eeeeeeee-0000-0000-0000-000000000001".to_owned();
    let track = {
        let b = e.board().unwrap();
        let ref_t = &b.tracks[0];
        let alt_net = NetId(if ref_t.net.0 == 1 { 2 } else { 1 });
        Track {
            geom: ref_t.geom.clone(),
            width: ref_t.width,
            layer: ref_t.layer,
            net: alt_net,
            locked: false,
            uuid: viol_uuid.clone(),
        }
    };

    e.apply(vec![Op::AddTrack(track)]).unwrap();
    e.apply(vec![Op::RemoveTrack { uuid: viol_uuid.clone() }]).unwrap();

    let final_online = wait_online(&e);
    let final_batch = e.drc_keys(false).unwrap();
    assert_eq!(final_online, final_batch);

    let snap = e.snapshot().unwrap();
    let store = markers::online_from_snapshot(&snap).expect("MarkerStore attached to latest snapshot");
    assert!(
        store
            .iter()
            .all(|m| m.key.item_uuids.iter().all(|u| u != &viol_uuid)),
        "superseded run leaked stale marker for removed track"
    );
}

#[test]
fn online_and_batch_deterministic_across_thread_counts() {
    let custom_dru = "\
(version 1)
(rule \"tile_interlayer\"
  (constraint inter_layer_clearance (min 0.25mm)))
(rule \"tile_creepage\"
  (constraint creepage (min 2.0mm)))
(rule \"tile_same_net\"
  (constraint same_net_clearance (min 0.2mm)))
(rule \"tile_physical\"
  (constraint physical_clearance (min 0.2mm)))
";
    let (pcb1, _d1) = copy_board("pic_programmer");
    let (pcb4, _d4) = copy_board("pic_programmer");
    std::fs::write(pcb1.with_extension("kicad_dru"), custom_dru).unwrap();
    std::fs::write(pcb4.with_extension("kicad_dru"), custom_dru).unwrap();

    let mut e1 = Engine::new();
    e1.set_workers(1);
    e1.open(&pcb1).unwrap();

    let mut e4 = Engine::new();
    e4.set_workers(4);
    e4.open(&pcb4).unwrap();

    let o1_init = wait_online(&e1);
    let o4_init = wait_online(&e4);
    assert_eq!(o1_init, o4_init, "initial online keys differ between 1 and 4 workers");
    assert_eq!(e1.drc_keys(false).unwrap(), e4.drc_keys(false).unwrap(), "initial batch keys differ between 1 and 4 workers");
    assert_eq!(
        markers::online_from_snapshot(&e1.snapshot().unwrap()),
        markers::online_from_snapshot(&e4.snapshot().unwrap()),
        "initial MarkerStore differs between 1 and 4 workers"
    );

    let mut rng1 = Lcg(99);
    let mut rng4 = Lcg(99);
    let mut seq1 = 0usize;
    let mut seq4 = 0usize;
    for step in 0..8 {
        let _ = random_edit_with_seq(&mut e1, &mut rng1, Some(&mut seq1));
        let _ = random_edit_with_seq(&mut e4, &mut rng4, Some(&mut seq4));
        let o1 = wait_online(&e1);
        let o4 = wait_online(&e4);
        let b1 = e1.drc_keys(false).unwrap();
        let b4 = e4.drc_keys(false).unwrap();
        assert_eq!(o1, o4, "step {step}: online keys differ between 1 and 4 workers");
        assert_eq!(b1, b4, "step {step}: batch keys differ between 1 and 4 workers");
        assert_eq!(o1, b1, "step {step}: online keys differ from batch keys");
        assert_eq!(
            markers::online_from_snapshot(&e1.snapshot().unwrap()),
            markers::online_from_snapshot(&e4.snapshot().unwrap()),
            "step {step}: MarkerStore differs between 1 and 4 workers"
        );
    }
}

#[test]
fn online_markers_visible_through_consumer_path() {
    let (pcb, _dir) = copy_board("pic_programmer");
    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    let _ = wait_online(&e);

    // Run batch DRC first so `markers::KEY` is attached on the initial revision.
    let _ = e.drc(None, 0).unwrap();
    let before_count = e.markers().unwrap().len();

    // Make an edit on a new revision that introduces a clearance violation; batch `markers::KEY`
    // is not attached to the new revision, so consumers must read the online DRC stage's store.
    let (a, b, layer, alt_net) = {
        let board = e.board().unwrap();
        let t0 = &board.tracks[0];
        let (p0, p1) = t0.endpoints();
        let alt = NetId(if t0.net.0 == 1 { 2 } else { 1 });
        (
            Point::new(p0.x, p0.y + 300_000),
            Point::new(p1.x, p1.y + 300_000),
            t0.layer,
            alt,
        )
    };
    let viol_uuid = "cccccccc-0000-0000-0000-000000000001".to_owned();
    e.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment { a, b },
        width: 200_000,
        layer,
        net: alt_net,
        locked: false,
        uuid: viol_uuid.clone(),
    })])
    .unwrap();

    let _ = wait_online(&e);
    let snap = e.snapshot().unwrap();
    let from_snap = markers::any_from_snapshot(&snap).expect("consumer any_from_snapshot must see online markers");
    let from_engine = e.markers().unwrap();
    assert_eq!(from_snap, from_engine);
    assert!(
        from_snap.len() > before_count,
        "expected new violation marker after edit (before {before_count}, after {})",
        from_snap.len()
    );
    assert!(
        from_snap
            .iter()
            .any(|m| m.key.item_uuids.iter().any(|u| u == &viol_uuid)),
        "expected violation marker for {viol_uuid} via markers::from_snapshot and Engine::markers"
    );
}
