//! Acceptance tests for T3.066: multi-trace bus routing at a user-set track-to-track spacing
//! (REQ_RTE_052). Boards are built with the testkit's builder: two 4-pin headers, one connection
//! per pin pair, the target header shifted so the members gather, run together and fan out.

use std::path::PathBuf;
use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_geom::index::track_prims;
use ticad_geom::prim::gap;
use ticad_model::units::{mm_f64, Nm, Point};
use ticad_model::{Board, NetId, Track, TrackGeom};
use ticad_route::bus::{route_bus, BusConnection, BusParams, BusRoute, BusWaypoint};
use ticad_route::Outcome;
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::{parity, saved_bytes};

const MM: Nm = 1_000_000;

/// J1 at x=20 and J2 at x=60, four pins each at 2.54 mm pitch; J2 sits 3 mm lower. Net `Bn`
/// joins pin n+1 of both headers (`reverse`: pin 4-n of J2, so the target order is reversed).
fn bus_engine(reverse: bool) -> Engine {
    let mut b = BoardBuilder::new().header("J1", 4, 20.0, 40.0).header("J2", 4, 60.0, 43.0);
    for n in 0..4 {
        let far = if reverse { 4 - n } else { n + 1 };
        b = b.net(&format!("B{n}"), &[("J1", &(n + 1).to_string()), ("J2", &far.to_string())]);
    }
    b.build()
}

fn conns(reverse: bool) -> Vec<BusConnection> {
    (0..4usize)
        .map(|n| BusConnection { from: format!("J1.{}", n + 1), to: format!("J2.{}", if reverse { 4 - n } else { n + 1 }) })
        .collect()
}

fn params(reverse: bool, spacing_mm: f64) -> BusParams {
    let mut p = BusParams::new(conns(reverse));
    p.spacing = Some(mm_f64(spacing_mm));
    p
}

fn snap(e: &Engine) -> Arc<Snapshot> {
    e.snapshot().expect("snapshot")
}

fn net_id(b: &Board, name: &str) -> NetId {
    b.net(name).unwrap_or_else(|| panic!("net {name}"))
}

/// The y of the horizontal track of `net` that spans `x_mm`.
fn y_at(b: &Board, net: &str, x_mm: f64) -> Option<i64> {
    let id = net_id(b, net);
    let x = (x_mm * MM as f64) as i64;
    b.tracks.iter().find_map(|t| match t.geom {
        TrackGeom::Segment { a, b: e } if t.net == id && a.y == e.y && a.x.min(e.x) <= x && x <= a.x.max(e.x) => Some(a.y),
        _ => None,
    })
}

/// Edge-to-edge gaps between the neighbouring members of the bus at `x_mm`, in bus order.
fn gaps_at(b: &Board, x_mm: f64) -> Vec<i64> {
    let mut ys: Vec<(i64, i64)> = (0..4)
        .map(|n| {
            let name = format!("B{n}");
            let w = b.tracks.iter().find(|t| t.net == net_id(b, &name)).expect("track").width;
            (y_at(b, &name, x_mm).unwrap_or_else(|| panic!("{name} has no horizontal run at x={x_mm}")), w)
        })
        .collect();
    ys.sort();
    ys.windows(2).map(|w| w[1].0 - w[0].0 - (w[0].1 + w[1].1) / 2).collect()
}

fn near(a: i64, b: i64) -> bool {
    (a - b).abs() <= 10
}

fn unrouted(e: &Engine) -> usize {
    ticad_engine::unrouted_count(e.board().expect("board"))
}

/// No two tracks of different nets touch or cross.
fn assert_no_crossing(b: &Board) {
    let tracks: Vec<&Track> = b.tracks.iter().collect();
    for (i, a) in tracks.iter().enumerate() {
        for c in &tracks[i + 1..] {
            if a.net == c.net || a.layer != c.layer {
                continue;
            }
            let g = track_prims(a).iter().flat_map(|x| track_prims(c).into_iter().map(move |y| gap(x, &y))).fold(f64::INFINITY, f64::min);
            assert!(g > 0.0, "tracks of {} and {} touch or cross", b.net_name(a.net), b.net_name(c.net));
        }
    }
}

/// Whether some track of `net` ends exactly on the pad `spec`.
fn ends_on_pad(b: &Board, net: &str, spec: &str) -> bool {
    let (fi, pi) = b.find_pad(spec).expect("pad");
    let at: Point = b.footprints[fi].pads[pi].pos;
    let id = net_id(b, net);
    b.tracks.iter().any(|t| t.net == id && (t.endpoints().0 == at || t.endpoints().1 == at))
}

// req: REQ_RTE_052
#[test]
fn req_rte_052_four_connections_at_set_spacing() {
    let mut e = bus_engine(false);
    let res = route_bus(&snap(&e), &params(false, 0.3)).expect("bus routes");
    assert!(res.open.is_empty(), "open members: {:?}", res.open);
    assert_eq!(res.spacing, 300_000);
    e.apply(res.ops).expect("commit");
    let b = e.board().unwrap();
    // The members run side by side in the middle of the bus, edge to edge 0.3 mm apart, in the
    // order of their start pads.
    for g in gaps_at(b, 40.0) {
        assert!(near(g, 300_000), "gap {g} nm, expected 300000");
    }
    let order: Vec<i64> = (0..4).map(|n| y_at(b, &format!("B{n}"), 40.0).unwrap()).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "members out of order across the bus: {order:?}");
    assert_eq!(unrouted(&e), 0, "every connection is routed");
    assert_no_crossing(e.board().unwrap());
    ticad_testkit::boards::assert_drc_clean(&mut e);
    // The default spacing is the clearance, and a smaller one is refused.
    let mut p = params(false, 0.3);
    p.spacing = None;
    let dflt = route_bus(&snap(&bus_engine(false)), &p).expect("default spacing");
    let clearance = e.board().unwrap().rules.clearance;
    assert_eq!(dflt.spacing, clearance);
    p.spacing = Some(clearance - 1);
    let err = route_bus(&snap(&bus_engine(false)), &p).err().expect("below the clearance is refused");
    assert!(err.contains("below the clearance"), "{err}");
}

// req: REQ_RTE_052
#[test]
fn req_rte_052_spacing_change_mid_route() {
    let mut e = bus_engine(false);
    let mut p = params(false, 0.3);
    // 0.3 mm to x=33, then 0.6 mm from there on.
    p.path = vec![BusWaypoint { at: Point::mm(33.0, 41.5), spacing: Some(mm_f64(0.6)) }, BusWaypoint { at: Point::mm(48.0, 41.5), spacing: None }];
    let res = route_bus(&snap(&e), &p).expect("bus routes");
    assert!(res.open.is_empty(), "open members: {:?}", res.open);
    assert_eq!(res.spacing, 600_000);
    e.apply(res.ops).expect("commit");
    let b = e.board().unwrap();
    for g in gaps_at(b, 31.0) {
        assert!(near(g, 300_000), "before the change: gap {g} nm");
    }
    for g in gaps_at(b, 45.0) {
        assert!(near(g, 600_000), "after the change: gap {g} nm");
    }
    assert_eq!(unrouted(&e), 0);
    assert_no_crossing(b);

    // The shared verbs: the change is a step of its own and undo takes it back.
    let e2 = bus_engine(false);
    let mut bus = BusRoute::begin(&snap(&e2), &params(false, 0.3)).expect("begin");
    let head = bus.head();
    assert!(matches!(bus.to(Point::new(head.x + 5 * MM, head.y)), Outcome::Accepted { .. }));
    assert!(matches!(bus.set_spacing(mm_f64(0.6)).unwrap(), Outcome::Accepted { .. }));
    assert_eq!(bus.spacing(), 600_000);
    assert_eq!(bus.pending_len(), 2);
    assert_eq!(bus.undo(1), 1);
    assert_eq!(bus.spacing(), 300_000, "undo restores the spacing");
    assert!(bus.set_spacing(1).is_err(), "a spacing below the clearance is refused while routing");
}

// req: REQ_RTE_052
#[test]
fn req_rte_052_members_end_on_own_pads_without_crossing() {
    let mut e = bus_engine(false);
    let res = route_bus(&snap(&e), &params(false, 0.3)).expect("bus routes");
    assert!(res.open.is_empty());
    e.apply(res.ops).expect("commit");
    let b = e.board().unwrap();
    for n in 0..4 {
        assert!(ends_on_pad(b, &format!("B{n}"), &format!("J1.{}", n + 1)), "B{n} starts on its own pad");
        assert!(ends_on_pad(b, &format!("B{n}"), &format!("J2.{}", n + 1)), "B{n} ends on its own pad");
    }
    assert_no_crossing(b);

    // Target pads in the reverse order cannot be reached without crossing: the members that
    // would cross are left open and named, and nothing that was laid touches another net.
    let mut e = bus_engine(true);
    let res = route_bus(&snap(&e), &params(true, 0.3)).expect("bus routes");
    assert!(!res.open.is_empty(), "reversed targets must leave members open");
    assert_eq!(res.open.len() + res.routed.len(), 4);
    for o in &res.open {
        assert!(o.from.starts_with("J1.") && o.to.starts_with("J2.") && !o.reason.is_empty(), "{o:?}");
    }
    let open_nets: Vec<String> = res.open.iter().map(|o| format!("B{}", o.from.trim_start_matches("J1.").parse::<usize>().unwrap() - 1)).collect();
    e.apply(res.ops).expect("commit");
    let b = e.board().unwrap();
    assert_no_crossing(b);
    assert_eq!(unrouted(&e), res.open.len(), "exactly the open members stay unrouted: {open_nets:?}");
}

fn temp_dir() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("ticad_req_bus_route_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_RTE_052
#[test]
fn req_rte_052_same_board_by_registry_tl_mcp() {
    let dir = Scratch(temp_dir());
    let path = dir.0.join("bus.kicad_pcb");
    let mut e = bus_engine(false);
    e.save(Some(&path)).expect("save board");
    let before = saved_bytes(&mut e);
    let p = Params::new()
        .text("from", "J1.1,J1.2,J1.3,J1.4")
        .text("to", "J2.1,J2.2,J2.3,J2.4")
        .with("spacing", ticad_engine::command::Value::Length(300_000))
        .text("path", "33,41.5/0.45 48,41.5");
    // Registry, tl and MCP give the same board, the same reply and one undo step.
    let after = parity(&path, "route.bus", p);
    assert!(after != before, "route.bus changed nothing");
}
