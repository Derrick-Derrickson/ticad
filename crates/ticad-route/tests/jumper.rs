//! T3.021: subnet jumper insertion (REQ_RTE_036, ARCH_ROUTE_003).
//!
//! The board: a 40 x 30 mm single-layer board whose net SIG joins J1.1 (left) and J2.1 (right),
//! and whose net GND crosses the board from top to bottom between them, so SIG cannot be routed
//! on F.Cu without going over GND.

use ticad_core::{new_uuid, Op};
use ticad_engine::{Engine, Outline};
use ticad_model::units::mm_f64;
use ticad_model::{Item, LayerId, NetId, Point, Track, TrackGeom};
use ticad_route::jumper::{clear, fit, jumper_pads, wire_jumper, WIRE_JUMPER};

fn pin(reference: &str, x: f64, y: f64) -> ticad_model::Footprint {
    let src = "(footprint \"test:Pin\" (layer \"F.Cu\")\n  (attr through_hole)\n  (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\"))\n)\n";
    let (mut f, _) = ticad_model::read::read_footprint_file(src).unwrap();
    ticad_core::ops::place_footprint_in_place(&mut f, Point::mm(x, y), 0.0);
    f.reference = reference.into();
    f.uuid = new_uuid();
    for p in f.pads.iter_mut() {
        p.uuid = new_uuid();
    }
    f
}

struct Blocked {
    e: Engine,
    path: std::path::PathBuf,
}

impl Drop for Blocked {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn blocked(tag: &str) -> Blocked {
    let path = std::env::temp_dir().join(format!("ticad-jumper-{tag}-{}.kicad_pcb", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 40.0, y1: 30.0, r: 0.0 })).unwrap();
    // One routing layer: tracks only on F.Cu.
    e.set_auto_layers(Some("F.Cu")).unwrap();
    e.route_image.enabled = false;
    e.route_image.terse = false;
    let uuid = new_uuid();
    e.apply(vec![
        Op::Add(Item::Footprint(pin("J1", 6.0, 15.0))),
        Op::Add(Item::Footprint(pin("J2", 34.0, 15.0))),
        Op::SetPadNet { reference: "J1".into(), pad: "1".into(), net: "SIG".into() },
        Op::SetPadNet { reference: "J2".into(), pad: "1".into(), net: "SIG".into() },
        Op::AddTrack(Track {
            geom: TrackGeom::Segment { a: Point::mm(20.0, 0.1), b: Point::mm(20.0, 29.9) },
            width: mm_f64(0.5),
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: uuid.clone(),
        }),
        Op::SetNet { uuid, net: "GND".into() },
    ])
    .unwrap();
    Blocked { e, path }
}

fn sig_unrouted(e: &Engine) -> usize {
    let b = e.board().unwrap();
    let net = b.net("SIG").unwrap();
    e.connectivity().unwrap().ratsnest.iter().filter(|r| r.net == net).count()
}

fn gnd_shorted(e: &Engine) -> bool {
    let b = e.board().unwrap();
    let gnd = b.net("GND").unwrap();
    b.tracks.iter().filter(|t| t.net != gnd).any(|t| {
        let (a, c) = t.endpoints();
        (a.x - 20_000_000).signum() != (c.x - 20_000_000).signum()
    })
}

// req: REQ_RTE_036
#[test]
fn req_rte_036_jumper_completes_blocked_single_layer_connection() {
    let mut s = blocked("manual");
    let e = &mut s.e;
    assert_eq!(sig_unrouted(e), 1);
    e.route_begin("J1.1", Some("F.Cu"), Some(0.25), None).unwrap();
    // No direct path: GND crosses the board.
    let r = e.route_auto("J2.1").unwrap();
    assert!(r.is_error, "{}", r.text);

    // Route to the obstacle, put a jumper over it, and finish from its other pad.
    let r = e.route_to(17.5, 15.0).unwrap();
    assert!(!r.is_error, "{}", r.text);
    let r = e.route_jumper(None, Some("J2.1"), None).unwrap();
    assert!(r.text.contains("jumper JP1 placed"), "{}", r.text);
    let route = e.route.as_ref().expect("the route goes on from the jumper");
    assert_eq!(route.start_pad.as_deref(), Some("JP1.2"));
    assert_eq!(route.head, Point::mm(22.58, 15.0));
    let r = e.route_auto("J2.1").unwrap();
    assert!(!r.is_error && r.text.contains("reached pad J2.1"), "{}", r.text);
    e.route_commit().unwrap();

    assert_eq!(sig_unrouted(e), 0, "the connection is complete over the jumper");
    assert!(!gnd_shorted(e), "no SIG track crosses GND");
    let b = e.board().unwrap();
    let jp = b.footprint("JP1").unwrap();
    assert_eq!(jp.lib_id, WIRE_JUMPER);
    assert!(jp.is_board_only(), "a board-only part: a netlist update leaves it alone");
    assert_eq!(jp.jumper_groups, vec![vec!["1".to_owned(), "2".to_owned()]]);
    let sig = b.net("SIG").unwrap();
    assert!(jp.pads.iter().all(|p| p.net == sig));
    assert_eq!(jp.pads[0].layers.copper(), b.copper_layers(), "its pads are on the board's copper layers");
    let placed = jp.clone();
    assert!(e.drc_violations(None).unwrap().iter().all(|v| !format!("{v:?}").contains("JP1")), "the jumper is clear of GND");

    // The jumper saves and reloads as itself.
    e.save(None).unwrap();
    let mut again = Engine::new();
    again.open(&s.path).unwrap();
    assert!(again.board().unwrap().footprint("JP1") == Some(&placed), "the reloaded jumper is the placed one");
    let e = &mut s.e;

    // A jumper that would land on other copper is refused.
    e.route_begin("J1.1", Some("F.Cu"), Some(0.25), None).unwrap();
    e.route_to(19.2, 8.0).unwrap();
    let err = e.route_jumper(None, Some("30,8"), Some(1.0)).err().expect("too close to GND");
    assert!(err.0.contains("too close"), "{}", err.0);
    e.route_abort().unwrap();
}

// req: REQ_RTE_036
#[test]
fn req_rte_036_connectivity_treats_jumper_pads_as_joined() {
    let mut s = blocked("conn");
    let e = &mut s.e;
    e.route_settings.allow_jumpers = true;
    e.route_begin("J1.1", Some("F.Cu"), Some(0.25), None).unwrap();
    let r = e.route_auto("J2.1").unwrap();
    assert!(!r.is_error, "{}", r.text);
    e.route_commit().unwrap();
    assert_eq!(sig_unrouted(e), 0);

    // The pad group is what joins the subnets: without it the jumper's pads are two islands.
    let mut jp = e.board().unwrap().footprint("JP1").unwrap().clone();
    jp.jumper_groups.clear();
    e.apply(vec![Op::Replace(Item::Footprint(jp))]).unwrap();
    assert_eq!(sig_unrouted(e), 1, "without the group, the subnets are apart");
    e.undo().unwrap();
    assert_eq!(sig_unrouted(e), 0);
}

// req: REQ_RTE_036
#[test]
fn req_rte_036_not_used_unless_allowed() {
    let mut s = blocked("allowed");
    let e = &mut s.e;
    e.route_begin("J1.1", Some("F.Cu"), Some(0.25), None).unwrap();
    let r = e.route_auto("J2.1").unwrap();
    assert!(r.is_error, "no path, and no jumper without allow_jumpers: {}", r.text);
    assert!(e.board().unwrap().footprint("JP1").is_none());
    assert_eq!(e.route.as_ref().unwrap().pending_len(), 0, "the route is unchanged");

    e.route_settings.allow_jumpers = true;
    let r = e.route_auto("J2.1").unwrap();
    assert!(!r.is_error && r.text.contains("jumper JP1 placed") && r.text.contains("reached pad J2.1"), "{}", r.text);
    e.route_commit().unwrap();
    assert_eq!(sig_unrouted(e), 0);
    assert!(!gnd_shorted(e));

    // A connection with a direct path takes no jumper even when allowed.
    let mut s = blocked("direct");
    let e = &mut s.e;
    let gnd = e.board().unwrap().tracks[0].uuid.clone();
    e.apply(vec![Op::RemoveTrack { uuid: gnd }]).unwrap();
    e.route_settings.allow_jumpers = true;
    e.route_begin("J1.1", Some("F.Cu"), Some(0.25), None).unwrap();
    let r = e.route_auto("J2.1").unwrap();
    assert!(!r.is_error && !r.text.contains("jumper"), "{}", r.text);
    assert!(e.board().unwrap().footprint("JP1").is_none());
}

#[test]
fn wire_jumper_fits_pointing_at_the_target() {
    let f = wire_jumper(&ticad_model::Board::new(), 5_080_000, 1_600_000, 800_000);
    assert_eq!(jumper_pads(&f), Some(("1".to_owned(), "2".to_owned())));
    assert!(f.is_board_only());
    let net = NetId(3);
    for (toward, want) in [
        (Point::mm(20.0, 10.0), Point::mm(15.08, 10.0)),
        (Point::mm(10.0, 30.0), Point::mm(10.0, 15.08)),
        (Point::mm(0.0, 10.0), Point::mm(4.92, 10.0)),
        (Point::mm(10.0, 0.0), Point::mm(10.0, 4.92)),
    ] {
        let (g, pb) = fit(&f, "JP7", net, Point::mm(10.0, 10.0), toward).unwrap();
        assert_eq!(g.reference, "JP7");
        assert!(pb.dist(want) < 2.0, "pad 2 at {pb}, want {want}");
        let pa = g.pads.iter().find(|p| p.number == "1").unwrap().pos;
        assert!(pa.dist(Point::mm(10.0, 10.0)) < 2.0);
        assert!(g.pads.iter().all(|p| p.net == net));
    }
    let mut s = blocked("clear");
    let b = s.e.board().unwrap().clone();
    let ix = s.e.item_index().unwrap();
    // Built for this board, the jumper's pads are on its copper layers.
    let f = wire_jumper(&b, 5_080_000, 1_600_000, 800_000);
    let (on_gnd, _) = fit(&f, "JP1", NetId(9), Point::mm(19.0, 15.0), Point::mm(30.0, 15.0)).unwrap();
    assert!(!clear(&b, ix.copper(), &on_gnd, 200_000), "pad 1 overlaps GND");
    let (over, _) = fit(&f, "JP1", NetId(9), Point::mm(17.5, 15.0), Point::mm(30.0, 15.0)).unwrap();
    assert!(clear(&b, ix.copper(), &over, 200_000));
    let (off, _) = fit(&f, "JP1", NetId(9), Point::mm(38.0, 15.0), Point::mm(45.0, 15.0)).unwrap();
    assert!(!clear(&b, ix.copper(), &off, 200_000), "off the board");
    let _ = &mut s;
}
