//! Automatic return vias at layer transitions (REQ_RTE_174, T3.191).

use std::sync::Arc;

use ticad_core::{snapshot::Part, Op, Snapshot};
use ticad_edit::commands::registry;
use ticad_edit::tl::parse_line;
use ticad_engine::{Engine, Reply};
use ticad_geom::CopperIndex;
use ticad_model::stack::{ViaKind, ViaSpan, NO_REFERENCE};
use ticad_model::{Board, Item, LayerId, LayerSet, Point, Track, TrackGeom, Via};
use ticad_route::auto::{autoroute, AutoOptions};
use ticad_route::{ConflictMode, MultiRoute, Outcome, PairRoute, Route, RouteSettings, Start};

fn pt(x: f64, y: f64) -> Point {
    Point::mm(x, y)
}

/// A four-layer 30 x 30 mm board with planes of `in1` and `in2` on the inner layers (an empty
/// name leaves that layer a signal layer without copper), and capacitor C1 in a far corner.
fn pcb(in1: &str, in2: &str) -> String {
    let nets = ["SIG", "GND", "+3V3", "SIG2", "D_P", "D_N"];
    let code = |n: &str| nets.iter().position(|&x| x == n).unwrap() + 1;
    let kind = |n: &str| if n.is_empty() { "signal" } else { "power" };
    let zone = |n: &str, layer: &str, id: u32| {
        if n.is_empty() {
            return String::new();
        }
        format!(
            "  (zone (net {}) (net_name \"{n}\") (layer \"{layer}\") (uuid \"00000000-0000-4000-8000-00000000000{id}\") (hatch edge 0.5)\n    (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill)\n    (polygon (pts (xy 0 0) (xy 30 0) (xy 30 30) (xy 0 30))))\n",
            code(n)
        )
    };
    let pad = |n: u32, x: f64| {
        format!("    (pad \"{n}\" smd rect (at {x} 0) (size 0.5 0.6) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") (uuid \"00000000-0000-4000-8000-0000000000a{n}\"))\n")
    };
    // J1 starts the differential pair D_P / D_N.
    let pair_pad = |n: u32, y: f64, net: &str| {
        format!("    (pad \"{n}\" smd rect (at 0 {y}) (size 0.5 0.3) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") (net {} \"{net}\") (uuid \"00000000-0000-4000-8000-0000000000b{n}\"))\n", code(net))
    };
    let connector = format!(
        "  (footprint \"Test:J\" (layer \"F.Cu\") (uuid \"00000000-0000-4000-8000-0000000000d1\") (at 5 10)\n    (property \"Reference\" \"J1\" (at 0 -1.5) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-0000000000d2\"))\n{}{}  )\n",
        pair_pad(1, -0.4, "D_P"),
        pair_pad(2, 0.4, "D_N"),
    );
    format!(
        "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" {}) (6 \"In2.Cu\" {}) (2 \"B.Cu\" signal) (19 \"Cmts.User\" user) (25 \"Edge.Cuts\" user) (31 \"F.CrtYd\" user))\n  (net 0 \"\")\n  (net 1 \"SIG\")\n  (net 2 \"GND\")\n  (net 3 \"+3V3\")\n  (net 4 \"SIG2\")\n  (net 5 \"D_P\")\n  (net 6 \"D_N\")\n{connector}  (footprint \"Capacitor_SMD:C_0402\" (layer \"F.Cu\") (uuid \"00000000-0000-4000-8000-0000000000c1\") (at 25 25)\n    (property \"Reference\" \"C1\" (at 0 -1) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-0000000000c2\"))\n    (property \"Value\" \"100n\" (at 0 1) (layer \"F.Fab\") (uuid \"00000000-0000-4000-8000-0000000000c3\"))\n    (fp_rect (start -0.9 -0.5) (end 0.9 0.5) (stroke (width 0.05) (type default)) (fill none) (layer \"F.CrtYd\") (uuid \"00000000-0000-4000-8000-0000000000c4\"))\n{}{}  )\n  (gr_rect (start 0 0) (end 30 30) (stroke (width 0.1) (type default)) (fill none) (layer \"Edge.Cuts\") (uuid \"00000000-0000-4000-8000-0000000000e1\"))\n{}{})\n",
        kind(in1),
        kind(in2),
        pad(1, -0.48),
        pad(2, 0.48),
        zone(in1, "In1.Cu", 1),
        zone(in2, "In2.Cu", 2),
    )
}

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn write_board(in1: &str, in2: &str, tag: &str) -> (TempDir, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ticad-return-via-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("return.kicad_pcb");
    std::fs::write(&path, pcb(in1, in2)).unwrap();
    (TempDir(dir), path)
}

fn board(in1: &str, in2: &str, tag: &str) -> Board {
    let (_tmp, path) = write_board(in1, in2, tag);
    ticad_model::load(&path).unwrap().0
}

fn snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)))
}

fn settings(capacitor: Option<&str>) -> RouteSettings {
    RouteSettings { return_via: true, return_via_capacitor: capacitor.map(str::to_owned), ..Default::default() }
}

/// Route SIG on F.Cu from (5, 5) to (10, 5).
fn route(snap: &Arc<Snapshot>, settings: RouteSettings) -> Route {
    let start = Start::Point { at: pt(5.0, 5.0), layer: LayerId::F_CU, net: Some("SIG") };
    let mut r = Route::begin_on(snap.clone(), start, None, None, settings).unwrap();
    let idx = snap.index().unwrap();
    assert!(matches!(r.to(&snap.board, idx, pt(10.0, 5.0)), Outcome::Accepted { .. }));
    r
}

fn change_layer(r: &mut Route, snap: &Arc<Snapshot>, to: LayerId) {
    let out = r.via(&snap.board, snap.index().unwrap(), to);
    assert!(matches!(out, Outcome::Accepted { .. }), "{out:?}");
}

fn of_net<'a>(b: &Board, vias: &'a [Via], net: &str) -> Vec<&'a Via> {
    let id = b.net(net).unwrap();
    vias.iter().filter(|v| v.net == id).collect()
}

// req: REQ_RTE_174
#[test]
fn req_rte_174_return_via_added_near_signal_via_when_reference_plane_changes() {
    let snap = snapshot(board("GND", "GND", "near"));
    let b = &snap.board;
    let mut r = route(&snap, settings(None));
    change_layer(&mut r, &snap, LayerId::B_CU);

    let signal = of_net(b, &r.vias, "SIG")[0].clone();
    let returns = of_net(b, &r.vias, "GND");
    assert_eq!(returns.len(), 1);
    let ret = returns[0].clone();
    assert_eq!(ret.layers, (LayerId::F_CU, LayerId::B_CU));
    // As near as clearance allows: the pads of the two nets are one clearance apart.
    let touching = (signal.size + ret.size) / 2 + r.clearance;
    let d = ret.pos.dist(signal.pos);
    assert!(d >= touching as f64 - 1.0 && d <= (touching + 100_000) as f64, "distance {d}, touching {touching}");
    assert!(r.take_step_notes().is_empty());
    assert!(r.pending_marks().next().is_none() && r.pending_footprints().next().is_none());
    // Part of the route's commit.
    let uuid = ret.uuid.clone();
    assert!(r.commit_ops().iter().any(|op| matches!(op, Op::AddVia(v) if v.uuid == uuid)));
    // The route carries straight on past it, or turns.
    let idx = snap.index().unwrap();
    for to in [pt(15.0, 5.0), pt(10.0, 12.0)] {
        let out = r.clone().to(b, idx, to);
        assert!(matches!(out, Outcome::Accepted { .. }), "{to}: {out:?}");
    }

    // Off unless asked.
    let mut r = route(&snap, RouteSettings::default());
    change_layer(&mut r, &snap, LayerId::B_CU);
    assert_eq!(r.vias.len(), 1);

    // A layer change made by auto-routing gets one too.
    let mut r = route(&snap, settings(None));
    let target = LayerSet::single(LayerId::B_CU);
    autoroute(b, snap.index().unwrap(), &mut r, pt(15.0, 5.0), target, &AutoOptions::default()).unwrap();
    let signals = of_net(b, &r.vias, "SIG").len();
    assert!(signals >= 1);
    assert_eq!(of_net(b, &r.vias, "GND").len(), signals);
    assert!(r.settings.return_via);

    // No legal position within the set distance: the signal via stands and the step says why.
    let mut r = route(&snap, RouteSettings { return_via_distance: 300_000, ..settings(None) });
    change_layer(&mut r, &snap, LayerId::B_CU);
    assert_eq!(r.vias.len(), 1);
    let notes = r.take_step_notes();
    assert!(notes.len() == 1 && notes[0].contains("no return via") && notes[0].contains("GND"), "{notes:?}");
}

// req: REQ_RTE_174
#[test]
fn req_rte_174_stitching_capacitor_placed_or_proposed_when_plane_nets_differ() {
    let snap = snapshot(board("GND", "+3V3", "cap"));
    let b = &snap.board;

    // No footprint nominated: the spot is marked.
    let mut r = route(&snap, settings(None));
    change_layer(&mut r, &snap, LayerId::B_CU);
    assert_eq!(r.vias.len(), 1, "one via cannot join two nets");
    let marks: Vec<_> = r.pending_marks().cloned().collect();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].at, r.vias[0].pos);
    assert_eq!(marks[0].layer, LayerId::CMTS_USER);
    assert!(marks[0].text.contains("GND") && marks[0].text.contains("+3V3"), "{}", marks[0].text);
    assert!(r.pending_footprints().next().is_none());
    assert_eq!(r.take_step_notes().len(), 1);
    assert!(r.commit_ops().iter().any(|op| matches!(op, Op::Add(Item::Text(t)) if t.uuid == marks[0].uuid)));

    // Nominated by reference or by library id: a copy is placed by the signal via.
    for name in ["C1", "Capacitor_SMD:C_0402"] {
        let mut r = route(&snap, settings(Some(name)));
        change_layer(&mut r, &snap, LayerId::B_CU);
        let placed: Vec<_> = r.pending_footprints().cloned().collect();
        assert_eq!(placed.len(), 1, "{name}: {:?}", r.take_step_notes());
        let cap = &placed[0];
        assert_eq!(cap.reference, "C2");
        assert!(cap.pos.dist(r.vias[0].pos) <= r.settings.return_via_distance as f64);
        assert_eq!(cap.pads.iter().map(|p| b.net_name(p.net)).collect::<Vec<_>>(), ["GND", "+3V3"]);
        assert!(cap.uuid != b.footprints[0].uuid && cap.pads[0].uuid != b.footprints[0].pads[0].uuid);
        assert_eq!(r.pending_marks().count(), 1);
        assert!(r.commit_ops().iter().any(|op| matches!(op, Op::Add(Item::Footprint(f)) if f.uuid == cap.uuid)));

        // The placed capacitor is copper for the rest of the route: a track of another net may
        // not cross its pads.
        let idx = snap.index().unwrap();
        assert!(matches!(r.to(b, idx, pt(10.0, 12.0)), Outcome::Accepted { .. }));
        r.settings.return_via = false;
        change_layer(&mut r, &snap, LayerId::F_CU);
        match r.to(b, idx, cap.pads[0].pos) {
            Outcome::Rejected { blocker, .. } => assert!(blocker.what.contains("C2"), "{name}: {}", blocker.what),
            out => panic!("{name}: {out:?}"),
        }
    }

    // A nomination that cannot be used still marks the spot and says why.
    let mut r = route(&snap, settings(Some("C9")));
    change_layer(&mut r, &snap, LayerId::B_CU);
    assert_eq!(r.pending_marks().count(), 1);
    assert!(r.pending_footprints().next().is_none());
    assert!(r.take_step_notes().iter().any(|n| n.contains("C9")));
}

// req: REQ_RTE_174
#[test]
fn req_rte_174_nothing_added_when_reference_plane_is_unchanged() {
    // One plane only: F.Cu and B.Cu both reference it.
    let shared = snapshot(board("GND", "", "shared"));
    // No plane at all.
    let none = snapshot(board("", "", "none"));
    for snap in [&shared, &none] {
        let mut r = route(snap, settings(Some("C1")));
        change_layer(&mut r, snap, LayerId::B_CU);
        assert_eq!(r.vias.len(), 1);
        assert!(r.pending_marks().next().is_none() && r.pending_footprints().next().is_none());
        assert!(r.take_step_notes().is_empty());
    }
}

// req: REQ_RTE_174
#[test]
fn return_via_is_undone_with_its_route_step() {
    let snap = snapshot(board("GND", "GND", "undo"));
    let mut r = route(&snap, settings(None));
    change_layer(&mut r, &snap, LayerId::B_CU);
    assert_eq!(r.vias.len(), 2);
    assert_eq!(r.pending_len(), 2, "the return via is no step of its own");

    // A suspended and resumed route keeps the net of the return via and still undoes it.
    let mut resumed = Route::resume(r.persist(&snap.board), snap.clone()).unwrap();
    assert_eq!(resumed.vias, r.vias);
    assert!(resumed.settings.return_via);
    for route in [&mut r, &mut resumed] {
        assert_eq!(route.undo(1), 1);
        assert!(route.vias.is_empty());
        assert_eq!(route.layer, LayerId::F_CU);
        assert_eq!(route.tracks.len(), 1);
    }

    // The same with a capacitor and its mark.
    let snap = snapshot(board("GND", "+3V3", "undo-cap"));
    let mut r = route(&snap, settings(Some("C1")));
    change_layer(&mut r, &snap, LayerId::B_CU);
    let mut resumed = Route::resume(r.persist(&snap.board), snap.clone()).unwrap();
    assert_eq!(resumed.pending_marks().collect::<Vec<_>>(), r.pending_marks().collect::<Vec<_>>());
    let spot = |route: &Route| route.pending_footprints().map(|f| (f.reference.clone(), f.pos, f.angle)).collect::<Vec<_>>();
    assert_eq!(spot(&resumed), spot(&r));
    for route in [&mut r, &mut resumed] {
        assert_eq!(route.undo(1), 1);
        assert!(route.pending_marks().next().is_none() && route.pending_footprints().next().is_none());
    }
}

/// Undo `r`, which made `changes` layer changes of `per_change` signal vias each with a return
/// via, one step at a time: each change undone takes its own vias and leaves the earlier ones.
fn assert_undone_change_by_change(b: &Board, r: &mut Route, changes: usize, per_change: usize) {
    let cloned = |vias: &[Via], net: &str| of_net(b, vias, net).into_iter().cloned().collect::<Vec<Via>>();
    let (signals, returns) = (cloned(&r.vias, "SIG"), cloned(&r.vias, "GND"));
    assert_eq!((signals.len(), returns.len()), (changes * per_change, changes), "{:?}", r.take_step_notes());
    // Each return via is the one of its own change, in the order the changes were made.
    for (i, ret) in returns.iter().enumerate() {
        let d = ret.pos.dist(signals[i * per_change].pos);
        assert!(d <= r.settings.return_via_distance as f64, "change {i}: {d}");
    }
    let mut left = changes;
    while r.pending_len() > 0 {
        let layer = r.layer;
        assert_eq!(r.undo(1), 1);
        if r.layer != layer {
            left -= 1;
        }
        assert_eq!(cloned(&r.vias, "SIG"), signals[..left * per_change], "signal vias after {left} changes");
        assert_eq!(cloned(&r.vias, "GND"), returns[..left], "return vias after {left} changes");
    }
    assert_eq!(left, 0);
    assert!(r.vias.is_empty() && r.tracks.is_empty());
}

/// Add a SIG2 track across the whole board at `x` on `layer`.
fn wall(b: &mut Board, x: f64, layer: LayerId) {
    let net = b.net("SIG2").unwrap();
    let geom = TrackGeom::Segment { a: pt(x, 0.0), b: pt(x, 30.0) };
    b.tracks.push(Track { uuid: format!("wall-{x}"), net, layer, width: 250_000, geom, locked: false });
}

// req: REQ_RTE_174
#[test]
fn return_vias_of_an_auto_route_are_undone_with_their_own_layer_changes() {
    // Through F.Cu over one wall and B.Cu over another: down, up and down again.
    let mut b = board("GND", "GND", "undo-auto");
    wall(&mut b, 12.0, LayerId::F_CU);
    wall(&mut b, 18.0, LayerId::B_CU);
    let snap = snapshot(b);
    let (b, idx) = (&snap.board, snap.index().unwrap());
    let mut r = route(&snap, settings(None));
    let target = LayerSet::single(LayerId::B_CU);
    autoroute(b, idx, &mut r, pt(24.0, 5.0), target, &AutoOptions::default()).unwrap();
    let mut resumed = Route::resume(r.persist(b), snap.clone()).unwrap();
    for route in [&mut r, &mut resumed] {
        assert_undone_change_by_change(b, route, 3, 1);
    }
}

// req: REQ_RTE_174
#[test]
fn return_vias_of_auto_routed_microvia_chains_are_undone_with_their_own_chain() {
    // F.Cu to In2.Cu is a stacked microvia pair; F.Cu refers to the plane on In1.Cu, In2.Cu
    // (told to ignore that one) to a second GND plane on B.Cu.
    let mut b = board("GND", "", "undo-micro");
    let mut plane = b.zones.iter().next().unwrap().clone();
    plane.uuid = "00000000-0000-4000-8000-000000000009".into();
    plane.layers = LayerSet::single(LayerId::B_CU);
    b.zones.push(plane);
    b.layers.iter_mut().find(|l| l.id == LayerId::B_CU).unwrap().kind = "power".into();
    let uid = |name: &str| b.stack.layer(name).unwrap().uid;
    let micro = ViaSpan { name: "micro".into(), kind: ViaKind::StackedMicro, from: uid("F.Cu"), to: uid("In2.Cu") };
    // The return vias between the two planes are through vias.
    let through = ViaSpan { name: "through".into(), kind: ViaKind::Through, from: uid("F.Cu"), to: uid("B.Cu") };
    b.stack.add_span(micro).unwrap();
    b.stack.add_span(through).unwrap();
    b.stack.reference_override.entry("In2.Cu".into()).or_default().above = Some(NO_REFERENCE.into());
    wall(&mut b, 14.0, LayerId::F_CU);
    let snap = snapshot(b);
    let (b, idx) = (&snap.board, snap.index().unwrap());
    let mut r = route(&snap, settings(None));
    let target = LayerSet::single(LayerId::F_CU);
    autoroute(b, idx, &mut r, pt(20.0, 5.0), target, &AutoOptions::default()).unwrap();
    assert_undone_change_by_change(b, &mut r, 2, 2);
}

// req: REQ_RTE_174
#[test]
fn req_rte_174_tracks_routed_together_get_return_vias_clear_of_each_other() {
    let snap = snapshot(board("GND", "GND", "multi"));
    let (b, idx) = (&snap.board, snap.index().unwrap());
    let members = [("SIG", 5.0), ("SIG2", 6.0)].map(|(net, y)| {
        let start = Start::Point { at: pt(5.0, y), layer: LayerId::F_CU, net: Some(net) };
        let mut r = Route::begin_on(snap.clone(), start, None, None, settings(None)).unwrap();
        assert!(matches!(r.to(b, idx, pt(10.0, y)), Outcome::Accepted { .. }));
        r
    });
    let mut multi = MultiRoute::new(members.to_vec(), vec![-500_000, 500_000], pt(10.0, 5.5)).unwrap();
    let out = multi.via(b, idx, LayerId::B_CU);
    assert!(matches!(out, Outcome::Accepted { .. }), "{out:?}");

    let vias: Vec<Via> = multi.routes().iter().flat_map(|r| r.vias.clone()).collect();
    assert_eq!(of_net(b, &vias, "GND").len(), 2);
    assert_eq!(vias.len(), 4);
    let clearance = multi.routes()[0].clearance;
    for (i, v) in vias.iter().enumerate() {
        for w in &vias[i + 1..] {
            let d = v.pos.dist(w.pos);
            if v.net == w.net {
                assert!(d >= (v.drill + w.drill) as f64 / 2.0, "drills overlap at {}", v.pos);
            } else {
                assert!(d >= ((v.size + w.size) / 2 + clearance) as f64 - 1.0, "{} too near {}", v.pos, w.pos);
            }
        }
    }
    assert!(multi.routes().iter().all(|r| r.settings.return_via));
    // The members carry straight on past the return vias.
    let out = multi.to(b, idx, pt(15.0, 5.5));
    assert!(matches!(out, Outcome::Accepted { .. }), "{out:?}");
    assert_eq!(multi.undo(1), 1);

    // One member's return via is an obstacle for the other: round the loop and north, member 0
    // would run through the return via of member 1.
    let theirs = multi.routes()[1].vias.iter().find(|v| v.net == b.net("GND").unwrap()).unwrap().pos;
    let x = theirs.x as f64 / 1e6 + 0.5;
    for at in [pt(14.0, 5.5), pt(14.0, 12.0), pt(x, 12.0)] {
        let out = multi.to(b, idx, at);
        assert!(matches!(out, Outcome::Accepted { .. }), "{at}: {out:?}");
    }
    match multi.to(b, idx, pt(x, theirs.y as f64 / 1e6 - 0.3)) {
        Outcome::Rejected { blocker, .. } => assert!(blocker.what.contains("pending via (GND) of member 1"), "{}", blocker.what),
        out => panic!("{out:?}"),
    }
    assert_eq!(multi.undo(3), 3);
    assert_eq!(multi.undo(1), 1);
    assert!(multi.routes().iter().all(|r| r.vias.is_empty()));
}

/// The pair D_P / D_N routed from J1 on F.Cu to (10, 10).
fn pair(snap: &Arc<Snapshot>, settings: RouteSettings) -> PairRoute {
    let mut pair = PairRoute::begin(snap, "J1.1", Some(LayerId::F_CU), settings).unwrap();
    let out = pair.to(pt(10.0, 10.0));
    assert!(matches!(out, Outcome::Accepted { .. }), "{out:?}");
    pair
}

// req: REQ_RTE_174
#[test]
fn req_rte_174_pair_carries_on_past_its_return_vias() {
    let snap = snapshot(board("GND", "GND", "pair"));
    let b = &snap.board;
    for conflict_mode in [ConflictMode::Reject, ConflictMode::Walkaround] {
        let mut p = pair(&snap, RouteSettings { conflict_mode, ..settings(None) });
        let out = p.via(LayerId::B_CU);
        assert!(matches!(out, Outcome::Accepted { .. }), "{out:?}");
        let vias: Vec<Via> = p.routes().iter().flat_map(|r| r.vias.clone()).collect();
        assert_eq!(of_net(b, &vias, "GND").len(), 2, "{:?}", p.take_step_notes());
        for to in [pt(16.0, 10.0), pt(12.0, 16.0), pt(12.0, 4.0)] {
            let out = p.clone().to(to);
            assert!(matches!(out, Outcome::Accepted { .. }), "{conflict_mode:?} {to}: {out:?}");
        }
    }
}

// req: REQ_RTE_174
#[test]
fn req_rte_174_capacitors_of_tracks_routed_together_are_obstacles() {
    let snap = snapshot(board("GND", "+3V3", "together"));
    let (b, idx) = (&snap.board, snap.index().unwrap());
    // Run at the first placed capacitor from above, on its own layer.
    let approach = |cap: Point| [pt(14.0, 10.0), pt(14.0, 2.0), pt(cap.x as f64 / 1e6, 2.0)];

    // A pair: down to B.Cu, round, and back up.
    let mut p = pair(&snap, settings(Some("C1")));
    assert!(matches!(p.via(LayerId::B_CU), Outcome::Accepted { .. }));
    let caps: Vec<_> = p.routes().iter().flat_map(|r| r.pending_footprints().cloned()).collect();
    assert_eq!(caps.len(), 2, "{:?}", p.take_step_notes());
    let cap = caps.iter().min_by_key(|f| f.pos.y).unwrap();
    let out = p.to(pt(16.0, 10.0));
    assert!(matches!(out, Outcome::Accepted { .. }), "onward: {out:?}");
    assert_eq!(p.undo(1), 1);
    for at in [pt(14.0, 10.0), pt(17.0, 13.0), pt(17.0, 15.0), pt(15.0, 17.0), pt(14.0, 17.0)] {
        let out = p.to(at);
        assert!(matches!(out, Outcome::Accepted { .. }), "{at}: {out:?}");
    }
    p.set_settings(RouteSettings::default());
    let out = p.via(LayerId::F_CU);
    assert!(matches!(out, Outcome::Accepted { .. }), "{out:?}");
    match p.to(cap.pos) {
        Outcome::Rejected { blocker, .. } => assert!(blocker.what.contains(&cap.reference), "{}", blocker.what),
        out => panic!("pair over {}: {out:?}", cap.reference),
    }

    // Two tracks of a bus: up from B.Cu to F.Cu, where the capacitors are placed.
    let members = [("SIG", 9.5), ("SIG2", 10.5)].map(|(net, y)| {
        let start = Start::Point { at: pt(5.0, y), layer: LayerId::B_CU, net: Some(net) };
        let mut r = Route::begin_on(snap.clone(), start, None, None, settings(Some("C1"))).unwrap();
        assert!(matches!(r.to(b, idx, pt(10.0, y)), Outcome::Accepted { .. }));
        r
    });
    let mut multi = MultiRoute::new(members.to_vec(), vec![-500_000, 500_000], pt(10.0, 10.0)).unwrap();
    assert!(matches!(multi.via(b, idx, LayerId::F_CU), Outcome::Accepted { .. }));
    let caps: Vec<_> = multi.routes().iter().flat_map(|r| r.pending_footprints().cloned()).collect();
    assert_eq!(caps.len(), 2);
    let cap = caps.iter().min_by_key(|f| f.pos.y).unwrap();
    let [first, second, third] = approach(cap.pos);
    for at in [first, second, third] {
        let out = multi.to(b, idx, at);
        assert!(matches!(out, Outcome::Accepted { .. }), "{at}: {out:?}");
    }
    match multi.to(b, idx, cap.pos) {
        Outcome::Rejected { blocker, .. } => assert!(blocker.what.contains(&cap.reference), "{}", blocker.what),
        out => panic!("bus over {}: {out:?}", cap.reference),
    }
}

fn run(reg: &ticad_edit::Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = parse_line(reg, line).unwrap().unwrap();
    let r = reg.invoke(e, &id, params);
    assert!(!r.is_error, "{line}: {}", r.text);
    r
}

// req: REQ_RTE_174
#[test]
fn req_rte_174_route_options_turns_return_vias_on_for_scripted_routes() {
    let reg = registry();
    let (_tmp, path) = write_board("GND", "+3V3", "cmd");
    let mut e = Engine::new();
    e.open(&path).unwrap();
    let r = run(&reg, &mut e, "route.options return_via=on return_via_distance=2.5 return_via_capacitor=C1 terse=on");
    assert!(r.text.contains("return_via=true return_via_distance=2.5mm return_via_capacitor=C1"), "{}", r.text);

    let before = e.board().unwrap().clone();
    run(&reg, &mut e, "route.begin 5,5 layer=F.Cu net=SIG");
    run(&reg, &mut e, "route.to 10 5");
    let r = run(&reg, &mut e, "route.via B.Cu");
    // Even a terse reply reports what was added.
    assert!(r.warning.as_deref().is_some_and(|w| w.contains("stitching capacitor C2")), "{:?}", r.warning);
    run(&reg, &mut e, "route.commit");
    let b = e.board().unwrap();
    assert_eq!((b.footprints.len(), b.texts.len(), b.vias.len()), (before.footprints.len() + 1, 1, 1));
    // One undo step for the whole route.
    run(&reg, &mut e, "undo");
    let b = e.board().unwrap();
    assert_eq!((b.footprints.len(), b.texts.len(), b.vias.len(), b.tracks.len()), (before.footprints.len(), 0, 0, 0));

    let r = run(&reg, &mut e, "route.options return_via=off return_via_capacitor=none");
    assert!(r.text.contains("return_via=false") && r.text.contains("return_via_capacitor=none"), "{}", r.text);
}
