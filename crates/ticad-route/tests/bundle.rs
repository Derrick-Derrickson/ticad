//! Routing bundles (T3.019, REQ_RTE_055).

use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_model::bundle::Bundle;
use ticad_model::*;
use ticad_route::auto::Corridor;
use ticad_route::bundle::{add, route};

/// A temp dir holding one board, removed on drop.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pad(net: usize, name: &str, x: f64, y: f64) -> String {
    format!(
        "(footprint \"T:P\" (layer \"F.Cu\") (uuid \"fp-{name}\") (at {x} {y})\n\
         (property \"Reference\" \"{name}\" (at 0 0) (layer \"F.SilkS\") (hide yes))\n\
         (pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\") (net {net} \"N{net}\") (uuid \"pad-{name}\")))\n"
    )
}

fn open(tag: &str, items: &str) -> (Scratch, Engine, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ticad_t3019_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.kicad_pcb");
    let text = format!(
        "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n(general (thickness 1.6))\n(paper \"A4\")\n\
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n\
         (net 0 \"\") (net 1 \"N1\") (net 2 \"N2\") (net 3 \"N3\") (net 4 \"N4\")\n\
         (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\") (uuid \"edge\"))\n{items})\n"
    );
    std::fs::write(&path, text).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (Scratch(dir), e, path)
}

/// Three nets whose pads are level with each other, 20 mm apart.
fn three_nets() -> String {
    [(1, 19.2), (2, 20.0), (3, 20.8)]
        .iter()
        .map(|&(n, y)| format!("{}{}", pad(n, &format!("A{n}"), 10.0, y), pad(n, &format!("B{n}"), 30.0, y)))
        .collect()
}

fn bundle(points: &[(f64, f64)], width: f64, layers: &[LayerId], nets: &[&str]) -> Bundle {
    Bundle {
        name: "bus".into(),
        points: points.iter().map(|&(x, y)| Point::mm(x, y)).collect(),
        width: mm_f64(width),
        layers: layers.to_vec(),
        nets: nets.iter().map(|n| n.to_string()).collect(),
    }
}

fn add_bundle(e: &mut Engine, b: Bundle) {
    let ops = add(e.board().unwrap(), b).unwrap();
    e.apply(ops).unwrap();
}

/// Every track and via of the board lies inside `corridor`.
fn assert_inside(b: &Board, corridor: &Corridor) {
    for t in b.tracks.iter() {
        let (p, q) = t.endpoints();
        for k in 0..=200 {
            let s = f64::from(k) / 200.0;
            let at = Point::new(p.x + ((q.x - p.x) as f64 * s) as Nm, p.y + ((q.y - p.y) as f64 * s) as Nm);
            assert!(corridor.holds(at, t.width), "track copper at {at} is outside the corridor");
        }
    }
    for v in b.vias.iter() {
        assert!(corridor.holds(v.pos, v.size), "via at {} is outside the corridor", v.pos);
    }
}

/// The violation counts of a DRC report, without the run time and the incremental-run note.
fn counts(report: &str) -> String {
    let line = report.lines().next().unwrap_or_default();
    let counts = line.split_once('{').map_or(line, |(_, rest)| rest);
    counts.split(" | ").filter(|part| !part.starts_with("incremental:")).collect::<Vec<_>>().join(" | ")
}

/// The fabrication outputs by file name, without the lines that carry the time of the run.
fn fabricate(e: &mut Engine, dir: &Path) -> std::collections::BTreeMap<String, Vec<String>> {
    e.fab_export(dir).unwrap();
    let mut out = std::collections::BTreeMap::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            let lines = text.lines().filter(|l| !l.to_ascii_lowercase().contains("date")).map(String::from).collect();
            out.insert(path.strip_prefix(dir).unwrap().to_string_lossy().into_owned(), lines);
        }
    }
    assert!(!out.is_empty(), "no fabrication output");
    out
}

fn connected(b: &Board, net: &str) -> bool {
    let id = b.net(net).unwrap();
    ticad_conn::ratsnest(b).iter().all(|e| e.net != id)
}

// req: REQ_RTE_055
#[test]
fn req_rte_055_members_routed_inside_corridor() {
    // A dogleg well away from the straight line between the pads.
    let (_s, mut e, _) = open("inside", &three_nets());
    let shape = [(10.0, 20.0), (10.0, 30.0), (30.0, 30.0), (30.0, 20.0)];
    add_bundle(&mut e, bundle(&shape, 5.0, &[], &["N3", "N2", "N1"]));
    let done = route(e.board().unwrap(), "bus").unwrap();
    assert_eq!(done.routed, ["N3", "N2", "N1"], "unrouted: {:?}", done.unrouted);
    assert!(done.unrouted.is_empty());
    e.apply(done.ops).unwrap();
    let b = e.board().unwrap();
    for n in ["N1", "N2", "N3"] {
        assert!(connected(b, n), "{n} is not connected");
    }
    let corridor = Corridor { points: b.bundles[0].points.clone(), width: b.bundles[0].width };
    assert_inside(b, &corridor);
    assert!(b.tracks.iter().any(|t| t.endpoints().0.y > mm_f64(27.0)), "the route did not follow the dogleg");
    // One commit: one undo removes all the copper and keeps the bundle.
    e.undo().unwrap();
    assert!(e.board().unwrap().tracks.is_empty());
    assert_eq!(e.board().unwrap().bundles.len(), 1);
}

// req: REQ_RTE_055
#[test]
fn req_rte_055_bundle_saved_and_reloaded() {
    let (s, mut e, path) = open("saved", &three_nets());
    let drc_before = e.drc(None, 20).unwrap();
    let fab_before = fabricate(&mut e, &s.0.join("before"));
    let first = bundle(&[(10.0, 20.0), (20.0, 25.5), (30.0, 20.0)], 3.0, &[LayerId::F_CU, LayerId::B_CU], &["N2", "N1"]);
    add_bundle(&mut e, first.clone());
    // A planning object: no copper, no graphics, nothing for DRC.
    let b = e.board().unwrap();
    assert!(b.tracks.is_empty() && b.vias.is_empty() && b.zones.is_empty());
    assert_eq!(b.graphics.len(), 1);
    assert_eq!(counts(&e.drc(None, 20).unwrap()), counts(&drc_before));
    assert_eq!(fabricate(&mut e, &s.0.join("after")), fab_before);

    let saved = s.0.join("saved.kicad_pcb");
    e.save(Some(&saved)).unwrap();
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(text.contains("ticad:bundles"), "stored as an extension property");
    let mut again = Engine::new();
    again.open(&saved).unwrap();
    assert_eq!(again.board().unwrap().bundles, [first]);

    // Removing the last bundle removes the property.
    let ops = ticad_route::bundle::remove(again.board().unwrap(), "bus").unwrap();
    again.apply(ops).unwrap();
    let removed = s.0.join("removed.kicad_pcb");
    again.save(Some(&removed)).unwrap();
    assert!(!std::fs::read_to_string(&removed).unwrap().contains("ticad:bundles"));
    assert!(Path::new(&path).exists());
}

// req: REQ_RTE_055
#[test]
fn req_rte_055_overfull_bundle_reports_unrouted_members() {
    // A foreign track closes the channel except for a strip below all the pads, where two tracks
    // fit and a third does not. The members go round each other when routed from the inside out.
    let wall = "(segment (start 20 12) (end 20 21.5) (width 0.25) (layer \"F.Cu\") (net 4) (uuid \"wall\"))\n";
    let (_s, mut e, _) = open("overfull", &format!("{}{wall}", three_nets()));
    let shape = [(10.0, 20.0), (30.0, 20.0)];
    let members = ["N3", "N2", "N1"];
    add_bundle(&mut e, bundle(&shape, 5.5, &[LayerId::F_CU], &members));
    let done = route(e.board().unwrap(), "bus").unwrap();
    assert_eq!(done.routed, ["N3", "N2"], "unrouted: {:?}", done.unrouted);
    let names: Vec<&str> = done.unrouted.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["N1"]);
    assert!(!done.unrouted[0].1.is_empty(), "no reason given");
    e.apply(done.ops).unwrap();
    let b = e.board().unwrap();
    assert!(connected(b, "N3") && connected(b, "N2") && !connected(b, "N1"));
    let n1 = b.net("N1").unwrap();
    assert!(b.tracks.iter().all(|t| t.net != n1), "an unrouted member keeps no copper");
    // The same members all fit a wider channel: its width is what stopped the third.
    e.undo().unwrap();
    let ops = ticad_route::bundle::edit(e.board().unwrap(), "bus", bundle(&shape, 12.0, &[LayerId::F_CU], &members)).unwrap();
    e.apply(ops).unwrap();
    let done = route(e.board().unwrap(), "bus").unwrap();
    assert_eq!(done.routed, members, "unrouted: {:?}", done.unrouted);
}

// req: REQ_RTE_055
#[test]
fn req_rte_055_bundle_route_reply_is_one_undo_step() {
    let (_s, mut e, _) = open("reply", &three_nets());
    add_bundle(&mut e, bundle(&[(10.0, 20.0), (30.0, 20.0)], 5.0, &[], &["N1", "N2"]));
    let steps = e.s().unwrap().history().len();
    let reply = e.route_bundle_reply("bus");
    assert!(!reply.is_error, "{}", reply.text);
    assert!(reply.text.starts_with("BUNDLE bus: 2 routed, 0 already connected, 0 did not fit"), "{}", reply.text);
    assert_eq!(e.s().unwrap().history().len(), steps + 1);
    // Nothing is left to route, so a second run makes no step.
    let again = e.route_bundle_reply("bus");
    assert!(again.text.starts_with("BUNDLE bus: 0 routed, 2 already connected"), "{}", again.text);
    assert_eq!(e.s().unwrap().history().len(), steps + 1);
    e.undo().unwrap();
    assert!(e.board().unwrap().tracks.is_empty());
    assert!(e.route_bundle_reply("none").is_error);
}

// req: REQ_RTE_055
#[test]
fn req_rte_055_bundle_change_survives_the_operation_codec() {
    let (_s, mut e, _) = open("codec", &three_nets());
    let shape = [(10.0, 20.0), (30.0, 20.0)];
    let ops = add(e.board().unwrap(), bundle(&shape, 3.0, &[LayerId::B_CU], &["N1"])).unwrap();
    let back = ticad_core::ops_codec::decode_ops(&ticad_core::ops_codec::encode_ops(&ops).unwrap()).unwrap();
    e.apply(back).unwrap();
    assert_eq!(e.board().unwrap().bundles, [bundle(&shape, 3.0, &[LayerId::B_CU], &["N1"])]);
}

// req: REQ_RTE_055
#[test]
fn req_rte_055_bundle_outside_the_coordinate_range_is_refused() {
    let (_s, e, _) = open("range", &three_nets());
    let far = bundle(&[(10.0, 20.0), (1.0e10, 1.0e10)], 3.0, &[], &["N1"]);
    assert!(add(e.board().unwrap(), far.clone()).is_err(), "a point beyond the range was accepted");
    let wide = bundle(&[(10.0, 20.0), (30.0, 20.0)], 1.0e10, &[], &["N1"]);
    assert!(add(e.board().unwrap(), wide).is_err(), "a width beyond the range was accepted");
    // A board file can hold such a bundle all the same: routing it refuses, and does not panic.
    let mut b = e.board().unwrap().clone();
    b.bundles = vec![far];
    assert!(route(&b, "bus").is_err());
}
