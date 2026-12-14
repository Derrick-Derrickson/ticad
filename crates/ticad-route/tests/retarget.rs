//! T3.020: pin swap during routing (REQ_RTE_035, ARCH_ROUTE_003, ARCH_IO_005).

use std::path::{Path, PathBuf};

use ticad_core::Op;
use ticad_engine::Engine;
use ticad_model::swap_log::SwapKind;
use ticad_model::{Board, Item, LayerSet};
use ticad_route::auto::AutoOptions;
use ticad_route::retarget::{cheapest, Candidate, SwapTargets};

struct BoardCopy {
    dir: PathBuf,
    board: PathBuf,
}

impl BoardCopy {
    fn new(tag: &str) -> Option<BoardCopy> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
        if !src.join("pic_programmer.kicad_pcb").exists() {
            eprintln!("corpus board not available, skipping");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("ticad-retarget-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["kicad_pcb", "kicad_pro", "kicad_prl"] {
            let f = src.join(format!("pic_programmer.{ext}"));
            if f.exists() {
                std::fs::copy(&f, dir.join(format!("pic_programmer.{ext}"))).unwrap();
            }
        }
        let board = dir.join("pic_programmer.kicad_pcb");
        Some(BoardCopy { dir, board })
    }
}

impl Drop for BoardCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A connection to route and an equivalent pin: the pad `start` and the pad `target` are the only
/// two pads of net `net`; `other` is another pad of the target's footprint, on net `other_net`.
struct Setup {
    start: String,
    target: String,
    other: String,
    net: String,
    other_net: String,
}

/// Pads on the board: (footprint index, pad index, `REF.PAD`, net name).
fn pads(b: &Board) -> Vec<(usize, usize, String, String)> {
    let mut v = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            v.push((fi, pi, format!("{}.{}", f.reference, p.number), b.net_name(p.net).to_owned()));
        }
    }
    v
}

/// Find a two-pad net whose target pad has a neighbour on another two-pad net on the same
/// footprint, both pads on the front copper; give that footprint the swap group of the two pins
/// (unless `group` is false) and rip the first net up.
fn setup(e: &mut Engine, group: bool) -> Setup {
    let b = e.board().unwrap().clone();
    let all = pads(&b);
    let two_pad = |net: &str| !net.is_empty() && all.iter().filter(|p| p.3 == net).count() == 2;
    let front = |fi: usize, pi: usize| b.footprints[fi].pads[pi].layers.copper().contains(ticad_model::LayerId::F_CU);
    let mut found = None;
    'outer: for (fi, pi, name, net) in &all {
        if !two_pad(net) || !front(*fi, *pi) {
            continue;
        }
        for (fj, pj, other, onet) in &all {
            if fj == fi && pj != pi && onet != net && two_pad(onet) && front(*fj, *pj) && b.footprints[*fi].pads[*pj].number != b.footprints[*fi].pads[*pi].number {
                let start = all.iter().find(|p| &p.3 == net && &p.2 != name).unwrap().2.clone();
                found = Some(Setup { start, target: name.clone(), other: other.clone(), net: net.clone(), other_net: onet.clone() });
                break 'outer;
            }
        }
    }
    let s = found.expect("a footprint with two pads on two-pad nets");
    if group {
        let (reference, a) = s.target.split_once('.').unwrap();
        let (_, c) = s.other.split_once('.').unwrap();
        let mut f = b.footprints.iter().find(|f| f.reference == reference).unwrap().clone();
        f.set_prop("pin_swap_groups", &format!("{a},{c}"));
        e.apply(vec![Op::Replace(Item::Footprint(f))]).unwrap();
    }
    e.rip_net(&s.net).unwrap();
    s
}

fn net_of(e: &Engine, pad: &str) -> String {
    let b = e.board().unwrap();
    let (fi, pi) = b.find_pad(pad).unwrap();
    b.net_name(b.footprints[fi].pads[pi].net).to_owned()
}

fn open(tag: &str) -> Option<(BoardCopy, Engine)> {
    let tmp = BoardCopy::new(tag)?;
    let mut e = Engine::new();
    e.open(&tmp.board).unwrap();
    e.route_image.enabled = false;
    e.route_image.terse = false;
    Some((tmp, e))
}

/// Route from `s.start` to the pin the route now heads for, and commit.
fn route_and_commit(e: &mut Engine, s: &Setup, to: &str) -> String {
    let r = e.route_auto(to).unwrap();
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains(&format!("reached pad {to}")), "{}", r.text);
    let _ = s;
    e.route_commit().unwrap()
}

// req: REQ_RTE_035
#[test]
fn req_rte_035_route_to_equivalent_pin_swaps_nets() {
    let Some((_tmp, mut e)) = open("swap") else { return };
    let s = setup(&mut e, true);
    let history = e.s().unwrap().history().len();
    e.route_begin(&s.start, Some("F.Cu"), None, None).unwrap();

    // The target's equivalent pin: the nets are exchanged while the route heads for it.
    let r = e.route_swap_target().unwrap();
    assert!(r.text.starts_with(&format!("target {}", s.other)), "{}", r.text);
    assert_eq!(net_of(&e, &s.other), s.net);
    assert_eq!(net_of(&e, &s.target), s.other_net);
    // Cycling past the last pin goes back to the original, nets restored.
    let r = e.route_swap_target().unwrap();
    assert!(r.text.starts_with(&format!("target {} (no swap)", s.target)), "{}", r.text);
    assert_eq!(net_of(&e, &s.target), s.net);
    assert_eq!(net_of(&e, &s.other), s.other_net);
    e.route_swap_target().unwrap();

    let msg = route_and_commit(&mut e, &s, &s.other);
    assert!(msg.contains("swapped pins"), "{msg}");
    assert_eq!(net_of(&e, &s.other), s.net, "the route's net is on the pin it reached");
    assert_eq!(net_of(&e, &s.target), s.other_net);
    let b = e.board().unwrap();
    let (fi, pi) = b.find_pad(&s.other).unwrap();
    let at = b.footprints[fi].pads[pi].pos;
    let net = b.net(&s.net).unwrap();
    assert!(b.tracks.iter().any(|t| t.net == net && (t.endpoints().0 == at || t.endpoints().1 == at)), "a track of the route ends on the swapped pin");

    // One undo step restores both the route and the nets.
    assert_eq!(e.s().unwrap().history().len(), history + 1, "route and swap are one history entry");
    e.undo().unwrap();
    assert_eq!(net_of(&e, &s.target), s.net);
    assert_eq!(net_of(&e, &s.other), s.other_net);
    let b = e.board().unwrap();
    assert!(!b.tracks.iter().any(|t| t.net == net && (t.endpoints().0 == at || t.endpoints().1 == at)));

    // Aborting a route rolls its swap back.
    e.route_begin(&s.start, Some("F.Cu"), None, None).unwrap();
    e.route_swap_target().unwrap();
    assert_eq!(net_of(&e, &s.other), s.net);
    e.route_abort().unwrap();
    assert_eq!(net_of(&e, &s.other), s.other_net);
    assert_eq!(e.s().unwrap().history().len(), history, "nothing left in the history");
}

// req: REQ_RTE_035
#[test]
fn req_rte_035_swap_recorded_for_back_annotation() {
    let Some((_tmp, mut e)) = open("record") else { return };
    let s = setup(&mut e, true);
    let before = e.board().unwrap().swap_log.len();
    e.route_begin(&s.start, Some("F.Cu"), None, None).unwrap();
    // The route option: auto-routing to the target may take the cheapest equivalent pin.
    e.route_settings.allow_pin_swap = true;
    let r = e.route_auto(&s.target).unwrap();
    assert!(!r.is_error, "{}", r.text);
    e.route_commit().unwrap();
    let b = e.board().unwrap();
    let reached_other = net_of(&e, &s.other) == s.net;
    if reached_other {
        assert_eq!(b.swap_log.len(), before + 1, "the swap is logged");
        let entry = b.swap_log.last().unwrap();
        let (reference, a) = s.target.split_once('.').unwrap();
        let (_, c) = s.other.split_once('.').unwrap();
        assert_eq!(entry.reference, reference);
        let SwapKind::Pin { pin_a, pin_b, net_a, net_b } = &entry.kind else { panic!("a pin swap: {:?}", entry.kind) };
        assert_eq!((pin_a.as_str(), pin_b.as_str(), net_a.as_str(), net_b.as_str()), (a, c, s.net.as_str(), s.other_net.as_str()));
    } else {
        assert_eq!(b.swap_log.len(), before, "the original pin was cheaper: no swap");
    }

    // swap_target then commit always records it.
    let Some((_tmp2, mut e)) = open("record2") else { return };
    let s = setup(&mut e, true);
    e.route_begin(&s.start, Some("F.Cu"), None, None).unwrap();
    e.route_swap_target().unwrap();
    route_and_commit(&mut e, &s, &s.other);
    let b = e.board().unwrap();
    assert_eq!(b.swap_log.len(), before + 1);
    assert!(matches!(&b.swap_log.last().unwrap().kind, SwapKind::Pin { .. }));
}

// req: REQ_RTE_035
#[test]
fn req_rte_035_no_swap_without_swap_group() {
    let Some((_tmp, mut e)) = open("nogroup") else { return };
    let s = setup(&mut e, false);
    e.route_begin(&s.start, Some("F.Cu"), None, None).unwrap();
    let Err(err) = e.route_swap_target() else { panic!("no swap group: no equivalent target") };
    assert!(err.0.contains("in no pin swap group"), "{}", err.0);
    e.route_settings.allow_pin_swap = true;
    route_and_commit(&mut e, &s, &s.target);
    assert_eq!(net_of(&e, &s.target), s.net);
    assert_eq!(net_of(&e, &s.other), s.other_net);
    assert!(e.board().unwrap().swap_log.is_empty());
}

#[test]
fn swap_targets_cycle_and_cheapest_picks_nearest() {
    let group: Vec<String> = ["1", "2", "3", "2"].map(String::from).to_vec();
    let mut t = SwapTargets::new("U1.2", &group).unwrap();
    assert_eq!(t.pads(), ["U1.2", "U1.1", "U1.3"]);
    assert!(!t.is_swapped());
    assert_eq!(t.cycle(), "U1.1");
    assert!(t.is_swapped());
    assert_eq!(t.cycle(), "U1.3");
    assert_eq!(t.cycle(), "U1.2");
    assert!(t.select("U1.3") && !t.select("U9.9"));
    assert_eq!(t.original(), "U1.2");
    assert!(SwapTargets::new("U1.2", &["2".to_owned()]).is_none(), "a group of one pin is no group");

    // cheapest: the nearer of two reachable targets on one board.
    let Some((_tmp, mut e)) = open("cheapest") else { return };
    let s = setup(&mut e, false);
    e.route_begin(&s.start, Some("F.Cu"), None, None).unwrap();
    let b = e.board().unwrap().clone();
    let idx = ticad_geom::CopperIndex::build(&b);
    let r = e.route.as_ref().unwrap();
    let near = ticad_model::Point::new(r.head.x + 1_000_000, r.head.y);
    let far = ticad_model::Point::new(r.head.x + 3_000_000, r.head.y);
    let layers = LayerSet::single(r.layer);
    let cands = [Candidate { board: &b, idx: &idx, target: far, layers }, Candidate { board: &b, idx: &idx, target: near, layers }];
    if let Some((i, _)) = cheapest(r, &cands, &AutoOptions::default()) {
        assert_eq!(i, 1, "the nearer target");
    }
}
