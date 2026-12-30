//! Sketch routing (T3.072, REQ_RTE_031).

use std::path::PathBuf;
use ticad_drc::DrcOptions;
use ticad_engine::Engine;
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::auto::Corridor;
use ticad_route::sketch::{connection_from, route, SketchParams};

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

fn open(tag: &str, items: &str) -> (Scratch, Engine) {
    let dir = std::env::temp_dir().join(format!("ticad_t3072_{tag}_{}", std::process::id()));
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
    (Scratch(dir), e)
}

/// The pads of net `n`, "A{n}" at x = 10 mm and "B{n}" at x = 30 mm.
fn pair(n: usize, y: f64) -> String {
    format!("{}{}", pad(n, &format!("A{n}"), 10.0, y), pad(n, &format!("B{n}"), 30.0, y))
}

fn points(v: &[(f64, f64)]) -> Vec<Point> {
    v.iter().map(|&(x, y)| Point::mm(x, y)).collect()
}

fn params(path: &[(f64, f64)], connections: &[&str], tolerance: f64) -> SketchParams {
    SketchParams {
        path: points(path),
        connections: connections.iter().map(|c| c.to_string()).collect(),
        tolerance: mm_f64(tolerance),
        layers: None,
    }
}

/// Points along every track of net `net`.
fn track_points(b: &Board, net: &str) -> Vec<(Point, Nm)> {
    let id = b.net(net).unwrap();
    b.tracks
        .iter()
        .filter(|t| t.net == id)
        .flat_map(|t| {
            let (p, q) = t.endpoints();
            (0..=200).map(move |k| {
                let s = f64::from(k) / 200.0;
                (Point::new(p.x + ((q.x - p.x) as f64 * s) as Nm, p.y + ((q.y - p.y) as f64 * s) as Nm), t.width)
            })
        })
        .collect()
}

/// The height at which the tracks of `net` cross x = `x` mm.
fn crossing(b: &Board, net: &str, x: f64) -> f64 {
    track_points(b, net)
        .into_iter()
        .min_by_key(|(p, _)| (p.x - mm_f64(x)).abs())
        .map(|(p, _)| p.y as f64 / 1e6)
        .unwrap()
}

fn connected(b: &Board, net: &str) -> bool {
    let id = b.net(net).unwrap();
    ticad_conn::ratsnest(b).iter().all(|e| e.net != id)
}

/// Every track and via of the board lies inside the channel of the sketch.
fn assert_follows(b: &Board, p: &SketchParams) {
    let corridor = Corridor { points: p.path.clone(), width: 2 * p.tolerance };
    for net in ["N1", "N2", "N3"] {
        for (at, width) in track_points(b, net) {
            assert!(corridor.holds(at, width), "{net} copper at {at} strays from the sketch");
        }
    }
    for v in b.vias.iter() {
        assert!(corridor.holds(v.pos, v.size), "via at {} strays from the sketch", v.pos);
    }
}

/// What DRC finds, unconnected items aside.
fn violations(e: &Engine) -> usize {
    let b = e.board().unwrap();
    let options = DrcOptions { region: None, skip_unconnected: true, ..Default::default() };
    ticad_drc::run(b, &CopperIndex::build(b), &options).len()
}

const DETOUR: &[(f64, f64)] = &[(10.0, 20.0), (14.0, 20.0), (17.0, 27.0), (23.0, 27.0), (26.0, 20.0), (30.0, 20.0)];

// req: REQ_RTE_031
#[test]
fn req_rte_031_track_follows_sketched_detour() {
    let (_scratch, mut e) = open("detour", &pair(1, 20.0));
    let p = params(DETOUR, &["N1"], 1.0);
    let before = violations(&e);

    let done = route(e.board().unwrap(), &p).unwrap();
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    assert_eq!(done.routed.len(), 1);
    e.apply(done.ops).unwrap();

    let b = e.board().unwrap();
    assert!(connected(b, "N1"));
    assert_follows(b, &p);
    // Nothing is in the way of a straight track, so only the sketch takes it down here.
    assert!(track_points(b, "N1").iter().any(|(at, _)| at.y >= mm_f64(26.0)), "the track did not take the detour");
    assert_eq!(violations(&e), before);
}

// req: REQ_RTE_031
#[test]
fn req_rte_031_three_connections_follow_one_sketch() {
    let items: String = [(1, 19.2), (2, 20.0), (3, 20.8)].iter().map(|&(n, y)| pair(n, y)).collect();
    let (_scratch, mut e) = open("three", &items);
    // The connections are given out of order: their order across the path comes from the pads.
    let p = params(DETOUR, &["A2.1-B2.1", "A3.1", "N1"], 2.0);
    let before = violations(&e);

    let done = route(e.board().unwrap(), &p).unwrap();
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    assert_eq!(done.routed.len(), 3);
    e.apply(done.ops).unwrap();

    let b = e.board().unwrap();
    assert_follows(b, &p);
    for net in ["N1", "N2", "N3"] {
        assert!(connected(b, net), "{net} is not connected");
        assert!(track_points(b, net).iter().any(|(at, _)| at.y >= mm_f64(24.0)), "{net} did not take the detour");
    }
    let (y1, y2, y3) = (crossing(b, "N1", 20.0), crossing(b, "N2", 20.0), crossing(b, "N3", 20.0));
    assert!(y1 < y2 && y2 < y3, "the tracks are not in the order of their pads: {y1} {y2} {y3}");
    assert_eq!(violations(&e), before);
}

// req: REQ_RTE_031
#[test]
fn req_rte_031_infeasible_sketch_reports_where_it_failed() {
    // Another net's tracks wall the channel off at x = 20 mm, on both layers.
    let wall = |layer: &str| format!("(segment (start 20 12) (end 20 28) (width 0.5) (layer \"{layer}\") (net 4) (uuid \"wall-{layer}\"))\n");
    let (_scratch, mut e) = open("blocked", &format!("{}{}{}", pair(1, 20.0), wall("F.Cu"), wall("B.Cu")));
    let path = [(10.0, 20.0), (30.0, 20.0)];

    let done = route(e.board().unwrap(), &params(&path, &["N1"], 2.0)).unwrap();
    assert!(done.ops.is_empty() && done.routed.is_empty());
    let [failure] = done.failed.as_slice() else { panic!("one failure, got {:?}", done.failed) };
    assert_eq!((failure.net.as_str(), failure.connection.as_str()), ("N1", "A1.1 -> B1.1"));
    let at = failure.at.expect("the failure says where");
    // Just short of the wall (its copper starts at x = 19.75 mm), inside the channel.
    assert!(at.x > mm_f64(19.0) && at.x < mm_f64(19.75), "blocked at {at}");
    assert!((at.y - mm_f64(20.0)).abs() <= mm_f64(2.0), "blocked at {at}");

    let tracks = e.board().unwrap().tracks.len();
    let reply = e.route_sketch_reply(params(&path, &["N1"], 2.0));
    assert!(reply.is_error, "{}", reply.text);
    assert!(reply.text.contains("A1.1 -> B1.1") && reply.text.contains(&at.to_string()), "{}", reply.text);
    assert_eq!(e.board().unwrap().tracks.len(), tracks, "nothing is committed");
}

#[test]
fn a_sketch_from_a_pad_asks_for_the_one_connection_it_leads_to() {
    // C1 is A1's nearest neighbour on the net; the sketch goes from A1 to B1.
    let items = format!("{}{}", pair(1, 20.0), pad(1, "C1", 4.0, 8.0));
    let (_scratch, mut e) = open("leads", &items);
    let b = e.board().unwrap();
    let end = Point::mm(30.0, 20.0);

    // On the pad under its end, else (stopping short of one) on the nearest ratsnest line.
    assert_eq!(connection_from(b, "pad-A1", end, Some("pad-B1")).as_deref(), Some("pad-A1-pad-B1"));
    assert_eq!(connection_from(b, "pad-A1", Point::mm(27.0, 21.0), None).as_deref(), Some("pad-A1-pad-B1"));
    assert_eq!(connection_from(b, "pad-A1", Point::mm(5.0, 9.0), None).as_deref(), Some("pad-A1-pad-C1"));
    assert_eq!(connection_from(b, "pad-A1", end, Some("pad-A1")).as_deref(), Some("pad-A1-pad-B1"));

    let done = route(b, &params(DETOUR, &["pad-A1-pad-B1"], 2.0)).unwrap();
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    assert_eq!(done.routed, ["N1 A1.1 -> B1.1"]);
    e.apply(done.ops).unwrap();
    let left = ticad_conn::ratsnest(e.board().unwrap());
    assert_eq!(left.len(), 1, "only the sketched connection is routed: {left:?}");
}
