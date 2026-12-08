//! Fill and unfill command tests: `zone.fill_all`, `zone.fill`, `zone.unfill_all`, `zone.unfill`,
//! foreground job progress/cancellation, and automatic refill skipping unfilled zones
//! (T2.460, REQ_RTE_144, REQ_RTE_145).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ticad_core::jobs::{JobClass, Jobs};
use ticad_core::ops::Op;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::EngineHandle;
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline, Reply};
use ticad_geom::par::TaskCtx;
use ticad_model::{LayerId, NetId, Point, Track, TrackGeom};

const TWO_ZONES_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1"))
  (via (at 10 15) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
  (via (at 30 15) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2) (uuid "via-2"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "z-1") (name "Z_GND")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 2 2) (xy 18 2) (xy 18 28) (xy 2 28))))
  (zone (net 2) (net_name "VCC") (layer "B.Cu") (uuid "z-2") (name "Z_VCC")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 22 2) (xy 38 2) (xy 38 28) (xy 22 28))))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad-zone-fill-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_two_zones(name: &str) -> (Engine, TempDir) {
    let dir = TempDir::new(name);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, TWO_ZONES_PCB).unwrap();
    let mut e = Engine::new();
    e.open(Path::new(&path)).unwrap();
    (e, dir)
}

struct Commands;

impl Dispatch for Commands {
    fn dispatch(&self, e: &mut Engine, id: &str, _p: Params) -> Reply {
        match id {
            "zone.fill_all" => e.fill_all_reply(),
            "state" => {
                let s = e.s().unwrap();
                let empty = s.board.zones.iter().all(|z| z.fills.is_empty());
                Reply::text(format!("{}:{empty}", s.rev()))
            }
            other => Reply::error(format!("unexpected command {other}")),
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct PausingTaskCtx<T> {
    inner: T,
    armed: Arc<AtomicBool>,
    paused_once: AtomicBool,
    in_pause: Arc<(Mutex<bool>, Condvar)>,
    release: Arc<(Mutex<bool>, Condvar)>,
}

impl<T: TaskCtx> TaskCtx for PausingTaskCtx<T> {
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
        self.inner.run_tasks(n, f);
        if n > 0
            && self.armed.load(Ordering::SeqCst)
            && !self.paused_once.swap(true, Ordering::SeqCst)
        {
            {
                let (m, cv) = &*self.in_pause;
                *m.lock().unwrap() = true;
                cv.notify_all();
            }
            let (m, cv) = &*self.release;
            let mut go = m.lock().unwrap();
            while !*go && !self.inner.cancelled() {
                go = cv.wait_timeout(go, Duration::from_millis(5)).unwrap().0;
            }
        }
    }
}

// req: REQ_RTE_144
#[test]
fn req_rte_144_fill_all_and_fill_selected_zones_only() {
    let (mut e, _dir) = open_two_zones("fill-sel");
    // Start with both zones unfilled.
    e.unfill_all().unwrap();
    {
        let b = e.board().unwrap();
        assert!(b.zones.iter().all(|z| z.fills.is_empty() && !z.filled));
    }

    // Fill only z-1.
    let r = e.fill_selected_reply(&["Z_GND".into()]);
    assert!(!r.is_error, "{}", r.text);
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        assert!(!z1.fills.is_empty() && z1.filled, "selected zone must be filled");
        assert!(z2.fills.is_empty() && !z2.filled, "unselected zone must remain unfilled");
    }

    // Undo restores z-1 to unfilled in one step.
    e.undo().unwrap();
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        assert!(z1.fills.is_empty() && !z1.filled, "undo must restore unfilled state");
    }

    // Fill all fills both zones.
    let r = e.fill_all_reply();
    assert!(!r.is_error, "{}", r.text);
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        assert!(!z1.fills.is_empty() && z1.filled, "z-1 must be filled by fill_all");
        assert!(!z2.fills.is_empty() && z2.filled, "z-2 must be filled by fill_all");
    }
}

// req: REQ_RTE_145
#[test]
fn req_rte_145_unfill_removes_copper_and_keeps_outlines() {
    let (mut e, _dir) = open_two_zones("unfill");
    let r = e.fill_all_reply();
    assert!(!r.is_error, "{}", r.text);

    let (outline_1, outline_2) = {
        let b = e.board().unwrap();
        (
            b.zones.iter().find(|z| z.uuid == "z-1").unwrap().outline.clone(),
            b.zones.iter().find(|z| z.uuid == "z-2").unwrap().outline.clone(),
        )
    };

    // Unfill only z-1.
    e.unfill_zones(&["Z_GND".into()]).unwrap();
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        assert!(z1.fills.is_empty() && !z1.filled, "z-1 fills must be removed");
        assert_eq!(z1.outline, outline_1, "z-1 outline must be preserved");
        assert!(!z2.fills.is_empty() && z2.filled, "z-2 must remain filled");
    }

    // Unfill all removes z-2's fills as well while keeping outlines.
    e.unfill_all().unwrap();
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        assert!(z1.fills.is_empty() && !z1.filled);
        assert!(z2.fills.is_empty() && !z2.filled);
        assert_eq!(z1.outline, outline_1);
        assert_eq!(z2.outline, outline_2);
    }

    // Undo restores z-2's fills in one step.
    e.undo().unwrap();
    {
        let b = e.board().unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        assert!(!z2.fills.is_empty() && z2.filled);
    }
}

#[test]
fn unfilled_zone_not_refilled_automatically() {
    let (mut e, _dir) = open_two_zones("unfill-auto");
    let r = e.fill_all_reply();
    assert!(!r.is_error, "{}", r.text);

    // Unfill z-1 (shelved); z-2 stays filled.
    e.unfill_zones(&["Z_GND".into()]).unwrap();

    // Add tracks inside both z-1 (F.Cu) and z-2 (B.Cu).
    e.apply(vec![
        Op::AddTrack(Track {
            geom: TrackGeom::Segment { a: Point::mm(4.0, 4.0), b: Point::mm(16.0, 4.0) },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(0),
            locked: false,
            uuid: String::new(),
        }),
        Op::AddTrack(Track {
            geom: TrackGeom::Segment { a: Point::mm(24.0, 4.0), b: Point::mm(36.0, 4.0) },
            width: 250_000,
            layer: LayerId::B_CU,
            net: NetId(0),
            locked: false,
            uuid: String::new(),
        }),
    ])
    .unwrap();

    let stale = e.stale_zones().unwrap();
    assert!(!stale.contains("z-1"), "unfilled zone must not be marked stale: {stale:?}");
    assert!(stale.contains("z-2"), "filled zone must be marked stale: {stale:?}");

    // Automatic/stale refill leaves z-1 unfilled and refills z-2.
    e.fill_stale_zones().unwrap();
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        assert!(z1.fills.is_empty() && !z1.filled, "unfilled zone must stay unfilled after refill");
        assert!(!z2.fills.is_empty() && z2.filled);
    }

    // Explicitly filling z-1 re-enables automatic staleness tracking for it.
    let r = e.fill_selected_reply(&["Z_GND".into()]);
    assert!(!r.is_error, "{}", r.text);
    e.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment { a: Point::mm(4.0, 8.0), b: Point::mm(16.0, 8.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: String::new(),
    })])
    .unwrap();
    let stale_after = e.stale_zones().unwrap();
    assert!(stale_after.contains("z-1"), "re-filled zone must be tracked for auto-refill again");
}

#[test]
fn cancelled_fill_leaves_board_unchanged() {
    let dir = TempDir::new("cancel");
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, TWO_ZONES_PCB).unwrap();

    let armed = Arc::new(AtomicBool::new(false));
    let in_pause = Arc::new((Mutex::new(false), Condvar::new()));
    let release = Arc::new((Mutex::new(false), Condvar::new()));

    let mut e = Engine::new();
    e.set_jobs(Arc::new(Jobs::new(2)));
    e.set_dispatch(Arc::new(Commands));
    e.open(Path::new(&path)).unwrap();
    {
        let armed = armed.clone();
        let in_pause = in_pause.clone();
        let release = release.clone();
        e.set_zone_task_wrap(move |inner| {
            Box::new(PausingTaskCtx {
                inner,
                armed: armed.clone(),
                paused_once: AtomicBool::new(false),
                in_pause: in_pause.clone(),
                release: release.clone(),
            })
        });
    }
    let h = EngineHandle::spawn(e);

    // Capture initial board state (unfilled).
    let before = h.invoke_wait("state", Params::new());
    assert!(before.text.ends_with(":true"), "expected unfilled board: {}", before.text);

    armed.store(true, Ordering::SeqCst);
    let fill = h.invoke("zone.fill_all", Params::new());

    // Wait until the foreground job pauses after the first task batch.
    let deadline = Instant::now() + Duration::from_secs(10);
    {
        let (m, cv) = &*in_pause;
        let mut paused = m.lock().unwrap();
        while !*paused {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for zone.fill_all to pause");
            paused = cv.wait_timeout(paused, rem).unwrap().0;
        }
    }

    let live = h.jobs().list();
    let job = live
        .iter()
        .find(|j| j.key == "zone.fill_all")
        .expect("foreground zone.fill_all job listed");
    assert_eq!(job.class, JobClass::Foreground);
    let (done, total) = job.progress.expect("progress reported by tasks done");
    assert!(done > 0 && total >= done, "unexpected progress ({done}, {total})");

    // Cancel via the jobs API and release the pause.
    assert!(h.jobs().cancel("zone.fill_all"));
    {
        let (m, cv) = &*release;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }

    let reply = fill.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(reply.is_error, "cancelled fill must return error reply: {}", reply.text);
    assert!(
        reply.text.contains("cancelled"),
        "cancelled fill reply must mention cancellation: {}",
        reply.text
    );

    let after = h.invoke_wait("state", Params::new());
    assert_eq!(after.text, before.text, "cancelled fill must leave board revision and fills unchanged");
}

#[test]
fn edit_triggered_refill_leaves_shelved_zone_empty() {
    let (mut e, _dir) = open_two_zones("edit-refill-shelved");
    let r = e.fill_all_reply();
    assert!(!r.is_error, "{}", r.text);

    // Shelve all zones, then add a new copper zone (which runs with_zone_fills).
    e.unfill_all().unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(Outline::Rect { x0: 6.0, y0: 10.0, x1: 14.0, y1: 20.0, r: 0.0 }),
        &ZoneSettings::default(),
    )
    .unwrap();
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        let added = b.zones.iter().find(|z| z.uuid != "z-1" && z.uuid != "z-2").unwrap();
        assert!(z1.fills.is_empty() && !z1.filled, "shelved z-1 must stay empty after zone.add");
        assert!(z2.fills.is_empty() && !z2.filled, "shelved z-2 must stay empty after zone.add");
        assert!(!added.fills.is_empty() && added.filled, "newly added zone must be filled");
    }

    // Re-fill z-2 only and edit it via set_zone (which also runs with_zone_fills):
    // shelved z-1 must still remain empty.
    let r = e.fill_selected_reply(&["Z_VCC".into()]);
    assert!(!r.is_error, "{}", r.text);
    let zs = ZoneSettings::parse(&["clearance=0.4"]).unwrap();
    e.set_zone("Z_VCC", &zs).unwrap();
    {
        let b = e.board().unwrap();
        let z1 = b.zones.iter().find(|z| z.uuid == "z-1").unwrap();
        let z2 = b.zones.iter().find(|z| z.uuid == "z-2").unwrap();
        assert!(z1.fills.is_empty() && !z1.filled, "shelved z-1 must stay empty after zone.set on Z_VCC");
        assert!(!z2.fills.is_empty() && z2.filled, "active z-2 must remain filled after zone.set");
    }
}

#[test]
fn fill_zones_refills_shelved_zones_and_marks_filled() {
    let (mut e, _dir) = open_two_zones("fill-zones-shelved");
    e.fill_zones().unwrap();
    let b = e.board().unwrap();
    assert!(b.zones.iter().all(|z| z.filled && !z.fills.is_empty()), "fill_zones() must fill every copper zone and set filled=true");

    e.unfill_all().unwrap();
    e.fill_zones().unwrap();
    let b = e.board().unwrap();
    assert!(b.zones.iter().all(|z| z.filled && !z.fills.is_empty()), "fill_zones() must un-shelve and fill all zones");
}

// req: REQ_UI_174
#[test]
fn req_ui_174_unfill_all_undo_redo_matches_fresh_ratsnest() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1"))
  (segment (start 6 10) (end 6 12) (width 0.25) (layer "F.Cu") (net 1) (uuid "seg-a1"))
  (segment (start 10 10) (end 10 12) (width 0.25) (layer "F.Cu") (net 1) (uuid "seg-b1"))
  (segment (start 6 15) (end 10 15) (width 0.25) (layer "F.Cu") (net 1) (uuid "seg-a2"))
  (segment (start 6 18) (end 6 20) (width 0.25) (layer "F.Cu") (net 1) (uuid "seg-a3"))
  (segment (start 10 18) (end 10 20) (width 0.25) (layer "F.Cu") (net 1) (uuid "seg-b3"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "z-1") (name "Z_GND")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 2 2) (xy 20 2) (xy 20 28) (xy 2 28))))
)
"#;
    let dir = TempDir::new("unfill-redo-ratsnest");
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, pcb).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    e.fill_zones().unwrap();
    assert_eq!(e.connectivity().unwrap().ratsnest.len(), 0);

    // Reorder `b.tracks` in memory relative to the saved S-expression by removing and undoing `seg-a1`.
    e.apply(vec![Op::RemoveTrack { uuid: "seg-a1".into() }]).unwrap();
    assert_eq!(e.undo().unwrap(), "undone");
    assert_eq!(e.connectivity().unwrap().ratsnest.len(), 0);

    e.unfill_all().unwrap();
    assert_eq!(e.connectivity().unwrap().ratsnest.len(), 4);

    assert_eq!(e.undo().unwrap(), "undone");
    assert_eq!(e.connectivity().unwrap().ratsnest.len(), 0);

    assert_eq!(e.redo().unwrap(), "redone");

    let saved = e.s().unwrap().to_kicad_string();
    let fresh_path = dir.0.join("fresh.kicad_pcb");
    std::fs::write(&fresh_path, &saved).unwrap();
    let mut fresh = Engine::new();
    fresh.open(&fresh_path).unwrap();

    let live_rn = e.unrouted(usize::MAX).unwrap();
    let fresh_rn = fresh.unrouted(usize::MAX).unwrap();
    assert_eq!(live_rn, fresh_rn, "ratsnest mismatch after unfill_all -> undo -> redo");
}
