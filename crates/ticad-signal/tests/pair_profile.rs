//! Differential pair coupling profile (ARCH_SIG_001).

use std::path::Path;
use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_model::diffpair::{all_pairs, pair_of};
use ticad_model::{Board, LayerDef, LayerId, NetId, Nm, Point, Track, TrackGeom, Via};
use ticad_signal::pair::DEFAULT_GAP;
use ticad_signal::{pair_profile, NetMetrics, PairProfile};

/// Trace width of the synthetic pairs.
const W: Nm = 200_000;
/// Centre-to-centre distance of the synthetic pairs: an edge gap of 0.2 mm.
const D: Nm = 400_000;
/// Excess of the outer leg on one side of a 45 degree corner, `D * tan(22.5 deg)`.
const E45: Nm = 165_685;

fn mm(x: f64, y: f64) -> Point {
    Point { x: (x * 1e6).round() as Nm, y: (y * 1e6).round() as Nm }
}

fn pt(x: Nm, y: Nm) -> Point {
    Point { x, y }
}

fn track(net: NetId, layer: LayerId, geom: TrackGeom) -> Track {
    Track { geom, width: W, layer, net, locked: false, uuid: String::new() }
}

/// The segments of a polyline.
fn line(pts: &[Point]) -> Vec<TrackGeom> {
    pts.windows(2).map(|w| TrackGeom::Segment { a: w[0], b: w[1] }).collect()
}

/// A two-layer board with the nets `D_P` and `D_N` and the given copper on each.
fn board(pos: &[(LayerId, TrackGeom)], neg: &[(LayerId, TrackGeom)]) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let nets = [b.intern_net("D_P"), b.intern_net("D_N")];
    for (net, leg) in nets.into_iter().zip([pos, neg]) {
        for (layer, geom) in leg {
            b.tracks.push(track(net, *layer, geom.clone()));
        }
    }
    b
}

fn front(g: Vec<TrackGeom>) -> Vec<(LayerId, TrackGeom)> {
    g.into_iter().map(|g| (LayerId::F_CU, g)).collect()
}

fn profile(b: Board) -> PairProfile {
    let pair = pair_of(&b, "D_P").expect("D_P / D_N is a pair");
    pair_profile(&Snapshot::new(1, Arc::new(b)), &pair)
}

/// The same board with the tracks in the opposite order and every segment turned round.
fn scrambled(mut b: Board) -> Board {
    let tracks: Vec<Track> = b.tracks.iter().cloned().collect();
    b.tracks = Default::default();
    for mut t in tracks.into_iter().rev() {
        t.geom = match t.geom {
            TrackGeom::Segment { a, b } => TrackGeom::Segment { a: b, b: a },
            TrackGeom::Arc { start, mid, end } => TrackGeom::Arc { start: end, mid, end: start },
        };
        b.tracks.push(t);
    }
    b
}

#[track_caller]
fn close(a: Nm, b: Nm) {
    assert!((a - b).abs() <= 3, "{a} != {b}");
}

/// Runs are contiguous along both legs and add up to the totals.
#[track_caller]
fn consistent(p: &PairProfile) {
    assert_eq!(p.skew, p.length[0] - p.length[1]);
    for i in 0..2 {
        assert_eq!(p.coupled[i] + p.uncoupled[i], p.length[i]);
    }
    if p.runs.is_empty() {
        return;
    }
    let mut at = [0, 0];
    let mut coupled = [0, 0];
    for (k, r) in p.runs.iter().enumerate() {
        assert_eq!(r.skew_start, at[0] - at[1], "run {k}");
        for i in 0..2 {
            assert!(r.length[i] >= 0);
            at[i] += r.length[i];
            if r.coupled {
                coupled[i] += r.length[i];
            }
        }
        assert_eq!(r.skew_end, at[0] - at[1], "run {k}");
        assert!(!r.coupled || r.gap.is_some(), "a coupled run has a gap");
    }
    assert_eq!(at, p.length);
    assert_eq!(coupled, p.coupled);
}

/// A pair that turns 45 degrees down and back again; `D_N` is on the +y side.
fn dog_leg() -> (Vec<TrackGeom>, Vec<TrackGeom>) {
    let pos = line(&[pt(0, 0), pt(10_000_000 + E45, 0), pt(15_000_000 + E45, 5_000_000), pt(25_000_000, 5_000_000)]);
    let neg = line(&[pt(0, D), pt(10_000_000, D), pt(15_000_000, 5_000_000 + D), pt(25_000_000, 5_000_000 + D)]);
    (pos, neg)
}

#[test]
fn pair_profile_fully_coupled_pair_has_zero_uncoupled() {
    let (pos, neg) = dog_leg();
    let b = board(&front(pos), &front(neg));
    let p = profile(b.clone());
    consistent(&p);
    assert_eq!(p.uncoupled, [0, 0]);
    assert_eq!(p.coupled, p.length);
    assert_eq!(p.off_path, [0, 0]);
    assert_eq!(p.runs.len(), 3);
    for r in &p.runs {
        assert!(r.coupled);
        assert_eq!(r.layer, Some(LayerId::F_CU));
        close(r.gap.unwrap(), D - W);
    }
    close(p.skew, 0);
    assert_eq!(p, profile(scrambled(b)), "the run order does not depend on the track order");
}

#[test]
fn pair_profile_breakout_counted_as_uncoupled() {
    // Pads 2.4 mm apart at both ends; 45 degree breakouts to a 10 mm coupled section.
    let pos = line(&[mm(0.0, -1.2), mm(1.0, -0.2), mm(11.0, -0.2), mm(12.0, -1.2)]);
    let neg = line(&[mm(0.0, 1.2), mm(1.0, 0.2), mm(11.0, 0.2), mm(12.0, 1.2)]);
    let p = profile(board(&front(pos), &front(neg)));
    consistent(&p);
    assert_eq!(p.runs.iter().map(|r| r.coupled).collect::<Vec<_>>(), [false, true, false]);
    let breakout = 1_414_214;
    for i in 0..2 {
        close(p.runs[0].length[i], breakout);
        close(p.runs[1].length[i], 10_000_000);
        close(p.runs[2].length[i], breakout);
        close(p.uncoupled[i], 2 * breakout);
        close(p.coupled[i], 10_000_000);
    }
    assert_eq!(p.runs[0].gap, None);
    assert_eq!(p.runs[1].gap, Some(D - W));
    assert_eq!(p.runs[1].from, [mm(1.0, -0.2), mm(1.0, 0.2)]);
    assert_eq!(p.runs[1].to, [mm(11.0, -0.2), mm(11.0, 0.2)]);
}

#[test]
fn pair_profile_running_skew_at_each_corner() {
    // A U turn with sharp corners, D_N inside: the outer leg gains 2 * D at each corner.
    let pos = line(&[mm(0.0, 0.0), mm(10.4, 0.0), mm(10.4, 5.4), mm(0.0, 5.4)]);
    let neg = line(&[mm(0.0, 0.4), mm(10.0, 0.4), mm(10.0, 5.0), mm(0.0, 5.0)]);
    let p = profile(board(&front(pos), &front(neg)));
    consistent(&p);
    assert_eq!(p.uncoupled, [0, 0]);
    assert_eq!(p.runs.iter().map(|r| r.skew_end).collect::<Vec<_>>(), [400_000, 1_200_000, 1_600_000]);
    assert_eq!(p.runs.iter().map(|r| r.length).collect::<Vec<_>>(), [
        [10_400_000, 10_000_000],
        [5_400_000, 4_600_000],
        [10_400_000, 10_000_000],
    ]);
    // The boundary is at each leg's own corner.
    assert_eq!(p.runs[0].to, [mm(10.4, 0.0), mm(10.0, 0.4)]);
    assert_eq!(p.runs[1].to, [mm(10.4, 5.4), mm(10.0, 5.0)]);
    assert_eq!(p.skew, 1_600_000);

    // The same with 45 degree corners turning opposite ways.
    let (pos, neg) = dog_leg();
    let p = profile(board(&front(pos), &front(neg)));
    let skews: Vec<Nm> = p.runs.iter().map(|r| r.skew_end).collect();
    assert_eq!(skews.len(), 3);
    close(skews[0], E45);
    close(skews[1], E45);
    close(skews[2], 0);
}

#[test]
fn pair_profile_concentric_arcs_coupled() {
    // A rounded 90 degree corner: both arcs about (10, 5), radii 5.4 (D_P) and 5.0 (D_N).
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let corner = |r: f64| {
        vec![
            TrackGeom::Segment { a: mm(0.0, 5.0 - r), b: mm(10.0, 5.0 - r) },
            TrackGeom::Arc { start: mm(10.0, 5.0 - r), mid: mm(10.0 + r * c, 5.0 - r * c), end: mm(10.0 + r, 5.0) },
            TrackGeom::Segment { a: mm(10.0 + r, 5.0), b: mm(10.0 + r, 12.0) },
        ]
    };
    let b = board(&front(corner(5.4)), &front(corner(5.0)));
    let p = profile(b.clone());
    consistent(&p);
    assert_eq!(p.uncoupled, [0, 0]);
    assert_eq!(p.runs.len(), 3);
    assert!((p.runs[1].gap.unwrap() - (D - W)).abs() <= 10);
    let extra = (D as f64 * std::f64::consts::FRAC_PI_2).round() as Nm;
    assert!((p.skew - extra).abs() <= 10, "{} != {extra}", p.skew);
    assert_eq!(p, profile(scrambled(b)));

    // Hand-rounded corners are not exactly concentric: centres 50 um apart in x and y.
    let fillet = |y: f64, x: f64, r: f64| {
        let start = mm(x - r, y);
        vec![
            TrackGeom::Segment { a: mm(0.0, y), b: start },
            TrackGeom::Arc { start, mid: mm(x - r + r * c, y + r - r * c), end: mm(x, y + r) },
            TrackGeom::Segment { a: mm(x, y + r), b: mm(x, 8.0) },
        ]
    };
    let p = profile(board(&front(fillet(0.0, 12.0, 1.8)), &front(fillet(0.35, 11.65, 1.5))));
    consistent(&p);
    assert_eq!(p.uncoupled, [0, 0]);
    assert_eq!(p.runs.len(), 3);
}

#[test]
fn pair_profile_layer_change_splits_runs() {
    let leg = |y: f64| {
        [
            (LayerId::F_CU, TrackGeom::Segment { a: mm(0.0, y), b: mm(5.0, y) }),
            (LayerId::B_CU, TrackGeom::Segment { a: mm(5.0, y), b: mm(12.0, y) }),
        ]
    };
    let mut b = board(&leg(0.0), &leg(0.4));
    for (net, y) in [("D_P", 0.0), ("D_N", 0.4)] {
        let net = b.net(net).unwrap();
        b.vias.push(Via {
            pos: mm(5.0, y),
            size: 300_000,
            drill: 150_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: String::new(),
            drill_info: Default::default(),
        });
    }
    let p = profile(b);
    consistent(&p);
    assert_eq!(p.uncoupled, [0, 0]);
    assert_eq!(p.runs.iter().map(|r| r.layer).collect::<Vec<_>>(), [Some(LayerId::F_CU), Some(LayerId::B_CU)]);
    assert_eq!(p.runs[1].length, [7_000_000, 7_000_000]);
}

#[test]
fn pair_profile_gap_outside_the_rule_range_is_uncoupled() {
    let pos = line(&[mm(0.0, 0.0), mm(10.0, 0.0)]);
    let neg = line(&[mm(0.0, 0.4), mm(10.0, 0.4)]);
    let mut b = board(&front(pos), &front(neg));
    b.custom_rules = "(rule tight (constraint diff_pair_gap (min 0.1mm) (opt 0.1mm) (max 0.15mm)))\n".into();
    let p = profile(b.clone());
    consistent(&p);
    assert_eq!(p.coupled, [0, 0]);
    assert_eq!(p.uncoupled, [10_000_000, 10_000_000]);
    assert_eq!(p.runs.len(), 1);
    assert_eq!(p.runs[0].gap, Some(200_000), "the parallel run still states its gap");

    b.custom_rules = "(rule wide (constraint diff_pair_gap (min 0.2mm) (max 0.2mm)))\n".into();
    assert_eq!(profile(b).coupled, [10_000_000, 10_000_000], "the range limits are inside the range");
}

#[test]
fn pair_profile_on_corpus_pair() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/stickhub/StickHub.kicad_pcb");
    let (board, _) = ticad_model::load(path).unwrap();
    let snap = Snapshot::new(1, Arc::new(board.clone()));
    let mut other = board.clone();
    other.tracks = Default::default();
    for t in board.tracks.iter().cloned().collect::<Vec<_>>().into_iter().rev() {
        other.tracks.push(t);
    }
    let other = Snapshot::new(1, Arc::new(other));

    let mut mostly_coupled = Vec::new();
    let pairs = all_pairs(&snap.board);
    assert_eq!(pairs.len(), 8, "StickHub has eight USB pairs");
    for pair in &pairs {
        let p = pair_profile(&snap, pair);
        consistent(&p);
        assert!(p.runs.iter().any(|r| r.coupled), "{}", pair.name);
        for (i, net) in [&pair.positive, &pair.negative].into_iter().enumerate() {
            let total = NetMetrics::of(&snap, snap.board.net(net).unwrap()).total_length;
            assert!(p.length[i] > 5_000_000 && p.length[i] <= total + 10, "{net}: path {} of {total}", p.length[i]);
            assert!((p.length[i] + p.off_path[i] - total).abs() <= 10, "{net}: {p:?}");
        }
        for r in p.runs.iter().filter(|r| r.coupled) {
            // The board alone sets no pair gap, so the range is 0 to twice the default.
            assert!((0..=2 * DEFAULT_GAP).contains(&r.gap.unwrap()), "{}: {r:?}", pair.name);
        }
        assert_eq!(p, pair_profile(&other, pair), "{}", pair.name);
        if (0..2).all(|i| 2 * p.coupled[i] > p.length[i]) {
            mostly_coupled.push(pair.name.clone());
        }
    }
    // The long hub ports run as pairs for most of their length; the rest are mostly breakout.
    assert!(mostly_coupled.len() >= 4, "{mostly_coupled:?}");
    assert!(mostly_coupled.iter().any(|n| n == "/U4D+"), "{mostly_coupled:?}");
}
