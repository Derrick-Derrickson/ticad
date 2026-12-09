//! Automatic refill of affected zones (T2.461, REQ_RTE_143).

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use ticad_core::ops::Op;
use ticad_engine::pipeline::zones;
use ticad_engine::Engine;
use ticad_model::{Board, LayerId, NetId, Point, Track, TrackGeom};

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn board_src(overlapping: bool) -> String {
    let (x0, x1) = if overlapping { (8, 18) } else { (15, 25) };
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 40 20) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1"))
  (via (at 5 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
  (via (at {vx} 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2) (uuid "via-2"))
  (via (at 33 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-3"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "z-1") (name "Z1") (priority 2)
    (connect_pads (clearance 0.25))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 2 2) (xy 12 2) (xy 12 18) (xy 2 18))))
  (zone (net 2) (net_name "VCC") (layer "F.Cu") (uuid "z-2") (name "Z2") (priority 1)
    (connect_pads (clearance 0.25))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy {x0} 2) (xy {x1} 2) (xy {x1} 18) (xy {x0} 18))))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "z-3") (name "Z3") (priority 0)
    (connect_pads (clearance 0.25))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 28 2) (xy 38 2) (xy 38 18) (xy 28 18))))
)
"#,
        vx = (x0 + x1) / 2
    )
}

fn open_board(tag: &str, overlapping: bool) -> (Engine, TempDir) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ticad-auto-refill-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )));
    fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("board.kicad_pcb");
    fs::write(&path, board_src(overlapping)).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (e, dir)
}

fn add_track(e: &mut Engine, a: Point, b: Point) {
    let t = Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: String::new(),
    };
    e.s_mut().unwrap().apply(vec![Op::AddTrack(t)]).unwrap();
}

type ZoneFills = Vec<(String, Vec<(LayerId, Vec<Point>)>)>;

fn snapshot_fills(b: &Board) -> ZoneFills {
    b.zones.iter().map(|z| (z.uuid.clone(), z.fills.to_vec())).collect()
}

// req: REQ_RTE_143
#[test]
fn req_rte_143_only_zones_affected_by_edit_are_refilled() {
    let (mut e, _dir) = open_board("affected", true);
    e.fill_zones().unwrap();
    let before_fills = snapshot_fills(e.board().unwrap());
    assert_eq!(e.setup_get("zones.auto_refill").unwrap(), "false");
    e.setup_set("zones.auto_refill", "true").unwrap();
    assert_eq!(e.setup_get("zones.auto_refill").unwrap(), "true");

    // Add a track inside z-1 only (x = 4..6 mm, y = 10 mm). z-2 overlaps z-1 at lower priority,
    // so z-2 depends on z-1 and must also be refilled; z-3 is unaffected.
    add_track(&mut e, Point::new(4_000_000, 10_000_000), Point::new(6_000_000, 10_000_000));

    assert!(e.stale_zones().unwrap().is_empty(), "auto-refill must clear stale marks");
    let snap = e.s().unwrap().snapshot();
    let refilled = zones::last_refilled_in(&snap).expect("stage result present");
    let expected: BTreeSet<String> = ["z-1", "z-2"].into_iter().map(str::to_owned).collect();
    assert_eq!(refilled, expected, "only z-1 and dependent z-2 must be refilled, not z-3");

    // Auto-refill is derived data, not a separate undo step: two edits produce two distinct
    // fills, and each single undo restores the earlier fill without mutating `Session::board`.
    let snap_1 = e.s().unwrap().snapshot();
    let fills_1 = snapshot_fills(&snap_1.board);
    assert_ne!(fills_1, before_fills, "edit 1 must change z-1/z-2 fills");
    assert_eq!(snapshot_fills(e.board().unwrap()), before_fills, "auto-refill must not mutate committed Session::board");

    add_track(&mut e, Point::new(4_000_000, 14_000_000), Point::new(8_000_000, 14_000_000));
    assert!(e.stale_zones().unwrap().is_empty());
    let snap_2 = e.s().unwrap().snapshot();
    let fills_2 = snapshot_fills(&snap_2.board);
    assert_ne!(fills_2, fills_1, "edit 2 must change z-1/z-2 fills");

    e.undo().unwrap();
    assert!(e.stale_zones().unwrap().is_empty());
    assert_eq!(e.drc_warning().unwrap(), None);
    let snap_after_undo1 = e.s().unwrap().snapshot();
    assert_eq!(snapshot_fills(&snap_after_undo1.board), fills_1, "one undo must restore edit 1 fill");

    e.undo().unwrap();
    assert!(e.stale_zones().unwrap().is_empty());
    let snap_after_undo2 = e.s().unwrap().snapshot();
    assert_eq!(snapshot_fills(&snap_after_undo2.board), before_fills, "second undo must restore initial fill");
}

#[test]
fn auto_refill_equals_full_refill() {
    let (mut auto_e, _d1) = open_board("eq-auto", true);
    let (mut full_e, _d2) = open_board("eq-full", true);
    auto_e.fill_zones().unwrap();
    full_e.fill_zones().unwrap();

    auto_e.setup_set("zones.auto_refill", "true").unwrap();

    // Edit inside z-1, which also affects overlapping lower-priority z-2.
    let (a, b) = (Point::new(4_000_000, 10_000_000), Point::new(10_000_000, 10_000_000));
    add_track(&mut auto_e, a, b);
    add_track(&mut full_e, a, b);

    assert!(auto_e.stale_zones().unwrap().is_empty());
    full_e.fill_zones().unwrap();

    let auto_snap = auto_e.s().unwrap().snapshot();
    let full_board = full_e.board().unwrap();
    assert_eq!(snapshot_fills(&auto_snap.board), snapshot_fills(full_board));
}

#[test]
fn auto_refill_reaches_drc_save_fab_and_persists_setting() {
    let (mut auto_e, d_auto) = open_board("consumers-auto", true);
    let (mut full_e, d_full) = open_board("consumers-full", true);
    auto_e.fill_zones().unwrap();
    full_e.fill_zones().unwrap();

    auto_e.setup_set("zones.auto_refill", "true").unwrap();

    let (a, b) = (Point::new(4_000_000, 10_000_000), Point::new(10_000_000, 10_000_000));
    add_track(&mut auto_e, a, b);
    add_track(&mut full_e, a, b);
    full_e.fill_zones().unwrap();

    // DRC / stale_zones / fill_stale_zones are consistent with the snapshot copper.
    assert!(auto_e.stale_zones().unwrap().is_empty());
    assert_eq!(auto_e.drc_warning().unwrap(), None);
    assert_eq!(auto_e.fill_stale_zones().unwrap(), "no zone fill is out of date");

    // Fab export without `refill` writes the auto-refilled copper and emits no stale warning.
    let fab_auto = d_auto.0.join("fab-auto");
    let fab_full = d_full.0.join("fab-full");
    let fab_reply = auto_e.fab_export_with(&fab_auto, false).unwrap();
    assert!(!fab_reply.contains("out of date"), "unexpected stale warning: {fab_reply}");
    full_e.fab_export_with(&fab_full, false).unwrap();
    let read_fcu = |dir: &std::path::Path| -> String {
        let entry = fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().ends_with("-F_Cu.gbr"))
            .expect("F.Cu gerber written");
        fs::read_to_string(entry.path()).unwrap()
    };
    assert_eq!(read_fcu(&fab_auto), read_fcu(&fab_full), "Gerber output must match full refill");

    // Save writes the auto-refilled fills to .kicad_pcb and persists zones.auto_refill.
    auto_e.save(None).unwrap();
    let mut reloaded = Engine::new();
    reloaded.open(&d_auto.0.join("board.kicad_pcb")).unwrap();
    assert_eq!(reloaded.setup_get("zones.auto_refill").unwrap(), "true");
    assert_eq!(
        snapshot_fills(reloaded.board().unwrap()),
        snapshot_fills(full_e.board().unwrap()),
        "saved board must contain auto-refilled polygons"
    );

    // Turning auto_refill off after an un-committed auto-refill re-marks affected zones stale.
    let (mut off_e, _d_off) = open_board("toggle-off", true);
    off_e.fill_zones().unwrap();
    off_e.setup_set("zones.auto_refill", "true").unwrap();
    add_track(&mut off_e, a, b);
    assert!(off_e.stale_zones().unwrap().is_empty());
    off_e.setup_set("zones.auto_refill", "false").unwrap();
    let expected_stale: BTreeSet<String> = ["z-1", "z-2"].into_iter().map(str::to_owned).collect();
    assert_eq!(off_e.stale_zones().unwrap(), expected_stale);
    assert!(off_e.drc_warning().unwrap().is_some());
}

#[test]
fn superseded_refill_keeps_finished_zones() {
    let (mut e, _dir) = open_board("superseded", false);
    e.fill_zones().unwrap();
    e.setup_set("zones.auto_refill", "true").unwrap();

    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let gate_hook = gate.clone();
    let armed = Arc::new(AtomicBool::new(false));
    let armed_hook = armed.clone();

    e.set_zone_stage_hook(move |uuid| {
        if uuid == "z-1" && armed_hook.swap(false, Ordering::SeqCst) {
            let (lock, cvar) = &*gate_hook;
            let mut st = lock.lock().unwrap();
            st.0 = true;
            cvar.notify_all();
            while !st.1 {
                st = cvar.wait(st).unwrap();
            }
        }
    });

    armed.store(true, Ordering::SeqCst);
    // Edit 1 touches both z-1 (priority 2) and z-2 (priority 1).
    add_track(&mut e, Point::new(5_000_000, 10_000_000), Point::new(20_000_000, 10_000_000));

    // Wait until z-1 has finished in the first job and is paused before z-2.
    {
        let (lock, cvar) = &*gate;
        let mut st = lock.lock().unwrap();
        let res = cvar
            .wait_timeout_while(st, Duration::from_secs(5), |s| !s.0)
            .unwrap();
        st = res.0;
        assert!(st.0, "timed out waiting for z-1 to finish");
    }

    // Edit 2 touches only z-2, superseding the first refill job while z-1 is already finished.
    add_track(&mut e, Point::new(17_000_000, 4_000_000), Point::new(17_000_000, 16_000_000));

    // Release the paused first job so it observes cancellation and exits.
    {
        let (lock, cvar) = &*gate;
        let mut st = lock.lock().unwrap();
        st.1 = true;
        cvar.notify_all();
    }

    assert!(e.stale_zones().unwrap().is_empty());
    let snap = e.s().unwrap().snapshot();
    let reused = zones::last_reused_in(&snap).expect("stage result present");
    let computed = zones::last_computed_in(&snap).expect("stage result present");
    assert!(
        reused.contains("z-1"),
        "z-1 finished before supersede and must be kept, not recomputed; reused={reused:?} computed={computed:?}"
    );
    assert!(
        !computed.contains("z-1"),
        "z-1 must not be recomputed; computed={computed:?}"
    );
    assert!(
        computed.contains("z-2"),
        "z-2 was touched by Edit 2 and must be computed; computed={computed:?}"
    );

    // Verify the final fills match a full refill.
    let auto_fills = snapshot_fills(&zones::effective_board(&snap));
    e.fill_zones().unwrap();
    let full_fills = snapshot_fills(e.board().unwrap());
    assert_eq!(auto_fills, full_fills);
}
