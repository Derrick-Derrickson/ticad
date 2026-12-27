//! Push-and-shove on real boards: a parallel segment of another net drawn too close to a
//! straight track must push that track aside, with no new violations and no lost connections.
use std::collections::BTreeSet;
use std::path::Path;
use ticad_engine::Engine;
use ticad_model::{to_mm, LayerId};

/// Violations that appeared since the board was opened, without their listing numbers.
fn new_violations(e: &mut Engine) -> BTreeSet<String> {
    let d = e.drc(None, usize::MAX).unwrap();
    d.lines()
        .filter(|l| l.starts_with('#') && !l.contains("[pre-existing]"))
        .filter_map(|l| l.split_once(' ').map(|(_, v)| v.to_owned()))
        .collect()
}

/// What refilling the untouched board's zones reports by itself; the board is left as opened.
fn refill_baseline(e: &mut Engine) -> BTreeSet<String> {
    e.fill_zones().unwrap();
    let base = new_violations(e);
    while !e.session.as_ref().unwrap().history().is_empty() {
        e.undo().unwrap();
    }
    base
}

#[test]
fn parallel_segment_pushes_tracks_aside() {
    let mut total = 0;
    for name in ["interf_u/interf_u", "pic_programmer/pic_programmer", "multichannel/multichannel_mixer"] {
        total += run_board(name);
    }
    assert!(total >= 8, "only {total} attempts pushed across the boards");
}

fn run_board(name: &str) -> usize {
    let board = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../corpus/boards/{name}.kicad_pcb"));
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let b = e.board().unwrap().clone();
    let base_new = refill_baseline(&mut e);
    // Long horizontal tracks on B.Cu, not on a power net.
    let mut cands: Vec<usize> = (0..b.tracks.len())
        .filter(|&i| {
            let t = &b.tracks[i];
            let (a, c) = t.endpoints();
            (t.layer == LayerId::B_CU || t.layer == LayerId::F_CU) && a.y == c.y && (a.x - c.x).abs() > 8_000_000 && !b.net_name(t.net).contains("GND") && !b.net_name(t.net).contains("VCC")
        })
        .collect();
    cands.truncate(16);
    let other = b.nets.iter().position(|n| n.contains("GND")).unwrap_or(1);
    let other_name = b.nets[other].clone();
    let (mut pushed, mut tried, mut checked) = (0, 0, 0);
    for i in cands {
        let t = &b.tracks[i];
        let (a, c) = t.endpoints();
        let (x0, x1) = (to_mm(a.x.min(c.x)) + 2.0, to_mm(a.x.max(c.x)) - 2.0);
        let y = to_mm(a.y);
        for dir in [-1.0, 1.0] {
            // Start 3 mm off the track, then run parallel to it at half the legal spacing.
            let clr = to_mm(b.rules.clearance.max(b.net_clearance(t.net)));
            let w_new = to_mm(b.rules.min_track_width.max(150_000));
            let off = 0.5 * (clr + to_mm(t.width) / 2.0 + w_new / 2.0);
            let start = format!("{x0:.4},{:.4}", y + dir * 3.0);
            let lname = t.layer.name();
            let r = e.route_begin(&start, Some(&lname), Some(w_new), Some(&other_name));
            if r.is_err() || e.route_to(x0, y + dir * off).map(|r| r.text.starts_with("ok")).unwrap_or(false) {
                let _ = e.route_abort();
                continue;
            }
            tried += 1;
            let total_before = ticad_engine::unrouted_count(e.board().unwrap());
            let r1 = e.route_to_shove(x0, y + dir * off).unwrap().text;
            let ok1 = r1.contains("PUSHED") || r1.contains("SHOVED") || r1.starts_with("ok");
            let r2 = if ok1 { e.route_to_shove(x1, y + dir * off).unwrap().text } else { String::new() };
            eprintln!("track {} [{}] dir {dir}: {} | {}", i, b.net_name(t.net), r1.lines().next().unwrap_or(""), r2.lines().next().unwrap_or(""));
            let _ = e.route_abort();
            if r1.contains("PUSHED") || r2.contains("PUSHED") {
                pushed += 1;
            }
            if !e.session.as_ref().unwrap().history().is_empty() {
                // Whatever moved (pushes or rip-and-reroute), every connection on the board is kept
                // and, once zones are refilled, nothing new is wrong.
                assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), total_before, "connections lost after: {r1} | {r2}");
                e.fill_zones().unwrap();
                let nv = new_violations(&mut e);
                let added: Vec<&String> = nv.difference(&base_new).collect();
                assert!(added.is_empty(), "new violations after: {r1} | {r2}\n{added:#?}");
                checked += 1;
                while !e.session.as_ref().unwrap().history().is_empty() {
                    e.undo().unwrap();
                }
                // Same tracks (undo re-adds removed ones at the end, so compare as sets).
                let key = |ts: &ticad_model::store::Store<ticad_model::Track>| {
                    let mut v: Vec<String> = ts.iter().map(|t| format!("{t:?}")).collect();
                    v.sort();
                    v
                };
                assert!(key(&e.board().unwrap().tracks) == key(&b.tracks), "undo did not restore the board");
            }
        }
    }
    eprintln!("{name}: {tried} attempts, {pushed} with a push, {checked} changed the board and were checked");
    pushed
}

/// A segment drawn past another net's via at half the legal spacing moves the via (and the ends
/// of its tracks) out of the way, with no lost connections and no new violations.
#[test]
fn segment_pushes_vias_aside() {
    let mut total = 0;
    for name in ["interf_u/interf_u", "pic_programmer/pic_programmer", "multichannel/multichannel_mixer", "video/video"] {
        total += run_vias(name);
    }
    assert!(total >= 4, "only {total} attempts moved a via across the boards");
}

fn run_vias(name: &str) -> usize {
    let board = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../corpus/boards/{name}.kicad_pcb"));
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let b = e.board().unwrap().clone();
    let base_new = refill_baseline(&mut e);
    let other = b.nets.iter().position(|n| n.contains("GND")).unwrap_or(1);
    let other_name = b.nets[other].clone();
    let vias: Vec<usize> = (0..b.vias.len())
        .filter(|&i| {
            let v = &b.vias[i];
            let n = b.net_name(v.net);
            !v.locked && !n.is_empty() && !n.contains("GND") && !n.contains("VCC") && !n.contains("+")
        })
        .take(12)
        .collect();
    let (mut moved, mut tried) = (0, 0);
    for i in vias {
        let v = &b.vias[i];
        let clr = to_mm(b.rules.clearance.max(b.net_clearance(v.net)));
        let w_new = to_mm(b.rules.min_track_width.max(150_000));
        let (vx, vy) = (to_mm(v.pos.x), to_mm(v.pos.y));
        for (layer, dir) in [(LayerId::F_CU, 1.0), (LayerId::B_CU, -1.0)] {
            let off = dir * 0.5 * (clr + to_mm(v.size) / 2.0 + w_new / 2.0);
            if e.route_begin(&format!("{:.4},{:.4}", vx - 2.5, vy + off), Some(&layer.name()), Some(w_new), Some(&other_name)).is_err() {
                continue;
            }
            tried += 1;
            let before = ticad_engine::unrouted_count(e.board().unwrap());
            let r = e.route_to_shove(vx + 2.5, vy + off).unwrap().text;
            eprintln!("via {i} [{}] on {}: {}", b.net_name(v.net), layer.name(), r.lines().next().unwrap_or(""));
            let _ = e.route_abort();
            if r.contains("via(s)") {
                moved += 1;
            }
            if !e.session.as_ref().unwrap().history().is_empty() {
                assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), before, "connections lost after: {r}");
                e.fill_zones().unwrap();
                let nv = new_violations(&mut e);
                let added: Vec<&String> = nv.difference(&base_new).collect();
                assert!(added.is_empty(), "new violations after: {r}\n{added:#?}");
                while !e.session.as_ref().unwrap().history().is_empty() {
                    e.undo().unwrap();
                }
                let key = |b: &ticad_model::Board| {
                    let mut v: Vec<String> = b.tracks.iter().map(|t| format!("{t:?}")).chain(b.vias.iter().map(|v| format!("{v:?}"))).collect();
                    v.sort();
                    v
                };
                assert!(key(e.board().unwrap()) == key(&b), "undo did not restore the board");
            }
        }
    }
    eprintln!("{name}: {tried} attempts, {moved} moved a via");
    moved
}
