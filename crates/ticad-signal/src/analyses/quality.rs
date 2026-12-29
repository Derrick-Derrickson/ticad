//! Route quality grading (REQ_RUL_199, REQ_RUL_200, ARCH_SIG_003): each routed net graded A to E
//! on its detour, vias, segment count and, in a differential pair, phase mismatch. The net gets
//! the worst of the four. The table is exported by `analysis.export`.
//!
//! **Connections.** Pads joined by the net's tracks and vias. Zones are not routing: pads that
//! only a pour joins are no connection, and copper that joins fewer than two pads is not measured.
//! A net with no connection made of tracks is not graded. A net with several connected groups is
//! measured over all of them.
//!
//! **Detour.** Track length over the length of the shortest tree through the pads of each group,
//! each branch measured octilinear (or Manhattan, parameter `manhattan`) between pad centres.
//! Rounded to 0.001.
//!
//! **Vias.** Those in excess of the vias needed: the layer changes the pads ask for (one fewer
//! than the layers their single-layer pads are on) and the vias into a filled pour of the net.
//!
//! **Segments.** Straight track pieces over the pieces needed: one for a branch of the tree that
//! can run straight, two (one corner) for one that cannot, and one more for each via, which
//! splits a run. An arc is a corner, not a segment. Rounded to 0.001.
//!
//! **Phase mismatch.** The largest running length difference between the legs along the pair
//! profile ([`pair_profile_with`]), for both nets of a pair with both legs routed.
//!
//! Each measure has four thresholds, the largest value graded A, B, C and D; anything above is E.

use std::collections::{BTreeMap, BTreeSet};

use ticad_core::jobs::JobCtx;
use ticad_core::Snapshot;
use ticad_geom::index::via_layers;
use ticad_geom::prim::{pt_in_poly, P};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::diffpair::all_pairs;
use ticad_model::{Board, LayerId, NetId, Nm, Point, TrackGeom};
use ticad_rules::Resolver;

use crate::analysis::{per_net, Analysis, AnalysisResult, Cell, Column, Overlay, Param, ParamValue, Params, Row, Schema};
use crate::metrics::track_length;
use crate::pair::pair_profile_with;

/// Default largest detour ratio graded A, B, C and D.
pub const DETOUR_LIMITS: [f64; 4] = [1.1, 1.25, 1.5, 2.0];
/// Default largest number of excess vias graded A, B, C and D.
pub const VIA_LIMITS: [i64; 4] = [0, 2, 4, 6];
/// Default largest ratio of segments to segments needed graded A, B, C and D.
pub const SEGMENT_LIMITS: [f64; 4] = [1.0, 1.5, 2.0, 3.0];
/// Default largest phase mismatch graded A, B, C and D, nanometres.
pub const PHASE_LIMITS: [Nm; 4] = [250_000, 500_000, 1_000_000, 2_000_000];

/// Name and doc of the four thresholds of each measure.
const DETOUR_PARAMS: [(&str, &str); 4] = [
    ("detour_a", "Largest routed length over shortest length graded A."),
    ("detour_b", "Largest routed length over shortest length graded B."),
    ("detour_c", "Largest routed length over shortest length graded C."),
    ("detour_d", "Largest routed length over shortest length graded D; above is E."),
];
const VIA_PARAMS: [(&str, &str); 4] = [
    ("via_a", "Most vias beyond those needed graded A."),
    ("via_b", "Most vias beyond those needed graded B."),
    ("via_c", "Most vias beyond those needed graded C."),
    ("via_d", "Most vias beyond those needed graded D; above is E."),
];
const SEGMENT_PARAMS: [(&str, &str); 4] = [
    ("segment_a", "Largest segment count over segments needed graded A."),
    ("segment_b", "Largest segment count over segments needed graded B."),
    ("segment_c", "Largest segment count over segments needed graded C."),
    ("segment_d", "Largest segment count over segments needed graded D; above is E."),
];
const PHASE_PARAMS: [(&str, &str); 4] = [
    ("phase_a", "Largest differential pair length mismatch along the route graded A."),
    ("phase_b", "Largest differential pair length mismatch along the route graded B."),
    ("phase_c", "Largest differential pair length mismatch along the route graded C."),
    ("phase_d", "Largest differential pair length mismatch along the route graded D; above is E."),
];

/// The grade letters, best first; the overlay value of a grade is its position, from 1.
const LETTERS: [&str; 5] = ["A", "B", "C", "D", "E"];

/// The route quality grading analysis.
pub struct QualityAnalysis;

/// The parameter values of one run.
struct Settings {
    manhattan: bool,
    detour: [f64; 4],
    vias: [i64; 4],
    segments: [f64; 4],
    phase: [Nm; 4],
}

impl Settings {
    fn of(params: &Params) -> Settings {
        let num = |names: [(&str, &str); 4], defaults: [f64; 4]| {
            std::array::from_fn(|i| params.num(names[i].0).unwrap_or(defaults[i]))
        };
        Settings {
            manhattan: params.bool("manhattan").unwrap_or(false),
            detour: num(DETOUR_PARAMS, DETOUR_LIMITS),
            vias: std::array::from_fn(|i| params.int(VIA_PARAMS[i].0).unwrap_or(VIA_LIMITS[i])),
            segments: num(SEGMENT_PARAMS, SEGMENT_LIMITS),
            phase: std::array::from_fn(|i| params.length(PHASE_PARAMS[i].0).unwrap_or(PHASE_LIMITS[i])),
        }
    }
}

/// The index of the grade of `value`: the first threshold it is within, else E.
fn grade<T: PartialOrd>(value: T, limits: &[T; 4]) -> usize {
    limits.iter().position(|l| value <= *l).unwrap_or(4)
}

/// Copper that touches: the pads (footprint, pad), tracks and vias of one group, by board index.
#[derive(Default)]
struct Cluster {
    pads: BTreeSet<(u32, u32)>,
    tracks: BTreeSet<u32>,
    vias: BTreeSet<u32>,
}

impl Cluster {
    /// Whether tracks join two pads or more here.
    fn is_connection(&self) -> bool {
        self.pads.len() > 1 && !self.tracks.is_empty()
    }
}

/// The measured figures of one net, over its connections.
#[derive(Default)]
struct Figures {
    routed: Nm,
    shortest: Nm,
    vias: i64,
    vias_needed: i64,
    segments: i64,
    segments_needed: i64,
}

/// `a / b` to three decimals; `None` when there is nothing to compare with.
fn ratio(a: i64, b: i64) -> Option<f64> {
    (b > 0).then(|| (a as f64 / b as f64 * 1000.0).round() / 1000.0)
}

/// Length of the shortest route from `a` to `b` and the segments it needs.
fn branch(a: Point, b: Point, manhattan: bool) -> (Nm, i64) {
    let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    let (long, short) = (dx.max(dy), dx.min(dy));
    let straight = short == 0 || (!manhattan && dx == dy);
    let length = if manhattan {
        long + short
    } else {
        long - short + (2 * (short as u128).pow(2)).isqrt() as Nm
    };
    let segments = match length {
        0 => 0,
        _ if straight => 1,
        _ => 2,
    };
    (length, segments)
}

/// Length and segments of the shortest tree through `points` (Prim's algorithm).
fn tree(points: &[Point], manhattan: bool) -> (Nm, i64) {
    let Some((&first, rest)) = points.split_first() else { return (0, 0) };
    // Each point not yet in the tree, with its shortest branch to it.
    let mut open: Vec<(Point, (Nm, i64))> = rest.iter().map(|&p| (p, branch(first, p, manhattan))).collect();
    let (mut length, mut segments) = (0, 0);
    while let Some(k) = (0..open.len()).min_by_key(|&k| (open[k].1, k)) {
        let (at, (l, s)) = open.swap_remove(k);
        length += l;
        segments += s;
        for (p, best) in &mut open {
            *best = (*best).min(branch(at, *p, manhattan));
        }
    }
    (length, segments)
}

/// The board of one run.
struct Ctx<'a> {
    board: &'a Board,
    stack: Vec<LayerId>,
    /// The filled pour polygons of each net.
    pours: BTreeMap<NetId, Vec<(LayerId, Vec<P>)>>,
}

impl Ctx<'_> {
    fn new(board: &Board) -> Ctx<'_> {
        let mut pours: BTreeMap<NetId, Vec<(LayerId, Vec<P>)>> = BTreeMap::new();
        for zone in board.zones.iter().filter(|z| !z.net.is_none() && z.keepout.is_none()) {
            let fills = zone.fills.iter().map(|(l, pts)| (*l, pts.iter().map(|&p| P::from(p)).collect()));
            pours.entry(zone.net).or_default().extend(fills);
        }
        Ctx { board, stack: board.copper_stack(), pours }
    }

    /// The layer changes the pads of a group ask for.
    fn layer_changes(&self, pads: &BTreeSet<(u32, u32)>) -> i64 {
        let copper = self.board.copper_layers();
        let layers: Vec<Vec<LayerId>> = pads
            .iter()
            .map(|&(fp, pad)| self.board.footprints[fp as usize].pads[pad as usize].layers.intersect(copper).iter().collect())
            .collect();
        let mut used: BTreeSet<LayerId> = layers.iter().filter(|l| l.len() == 1).map(|l| l[0]).collect();
        for l in &layers {
            if l.len() > 1 && !l.iter().any(|x| used.contains(x)) {
                used.insert(l[0]);
            }
        }
        used.len().saturating_sub(1) as i64
    }

    /// Whether via `i` lands in a pour of its net.
    fn lands_in_pour(&self, net: NetId, i: u32) -> bool {
        let Some(via) = self.board.vias.nth(i as usize) else { return false };
        let span = via_layers(&self.stack, via);
        let at = P::from(via.pos);
        self.pours.get(&net).into_iter().flatten().any(|(l, poly)| span.contains(*l) && pt_in_poly(at, poly))
    }

    fn figures(&self, net: NetId, clusters: &[Cluster], manhattan: bool) -> Figures {
        let mut f = Figures::default();
        for c in clusters.iter().filter(|c| c.is_connection()) {
            for t in c.tracks.iter().filter_map(|&i| self.board.tracks.nth(i as usize)) {
                f.routed += track_length(t);
                f.segments += i64::from(matches!(t.geom, TrackGeom::Segment { .. }));
            }
            let points: Vec<Point> =
                c.pads.iter().map(|&(fp, pad)| self.board.footprints[fp as usize].pads[pad as usize].pos).collect();
            let (length, segments) = tree(&points, manhattan);
            let vias = c.vias.len() as i64;
            let planes = c.vias.iter().filter(|&&i| self.lands_in_pour(net, i)).count() as i64;
            f.shortest += length;
            f.vias += vias;
            f.vias_needed += vias.min(self.layer_changes(&c.pads) + planes);
            f.segments_needed += segments + vias;
        }
        f
    }
}

/// The groups of touching tracks, vias and pads of each net, zones left out.
fn clusters(board: &Board, ctx: &JobCtx) -> Option<BTreeMap<NetId, Vec<Cluster>>> {
    let mut bare = board.clone();
    bare.zones = Default::default();
    let index = CopperIndex::build_in(&bare, &ctx.tasks()).ok()?;
    let connectivity = ticad_conn::compute_in(&bare, &index, &ctx.tasks()).ok()?;
    let mut groups: BTreeMap<(NetId, u32), Cluster> = BTreeMap::new();
    for (item, &label) in index.items.iter().zip(&connectivity.cluster) {
        if item.net.is_none() || item.hole_only {
            continue;
        }
        let group = groups.entry((item.net, label)).or_default();
        match item.item {
            ItemRef::Pad { fp, pad } => group.pads.insert((fp, pad)),
            ItemRef::Track(i) => group.tracks.insert(i),
            ItemRef::Via(i) => group.vias.insert(i),
            _ => false,
        };
    }
    let mut nets: BTreeMap<NetId, Vec<Cluster>> = BTreeMap::new();
    for ((net, _), group) in groups {
        nets.entry(net).or_default().push(group);
    }
    Some(nets)
}

impl Analysis for QualityAnalysis {
    fn id(&self) -> &'static str {
        "quality"
    }

    fn params(&self) -> Schema {
        let mut schema = vec![Param {
            name: "manhattan",
            unit: "",
            default: ParamValue::Bool(false),
            doc: "Measure the shortest length with right angles only, not with 45 degree runs.",
        }];
        let mut add = |names: [(&'static str, &'static str); 4], unit, defaults: [ParamValue; 4]| {
            let params = names.into_iter().zip(defaults);
            schema.extend(params.map(|((name, doc), default)| Param { name, unit, default, doc }));
        };
        add(DETOUR_PARAMS, "", DETOUR_LIMITS.map(ParamValue::Num));
        add(VIA_PARAMS, "", VIA_LIMITS.map(ParamValue::Int));
        add(SEGMENT_PARAMS, "", SEGMENT_LIMITS.map(ParamValue::Num));
        add(PHASE_PARAMS, "mm", PHASE_LIMITS.map(ParamValue::Length));
        schema
    }

    fn run(&self, snapshot: &Snapshot, params: &Params, ctx: &JobCtx) -> AnalysisResult {
        let board = &*snapshot.board;
        let settings = Settings::of(params);
        let Some(nets) = clusters(board, ctx) else { return AnalysisResult::default() };
        let routed: Vec<NetId> =
            nets.iter().filter(|(_, c)| c.iter().any(Cluster::is_connection)).map(|(&n, _)| n).collect();
        let shared = Ctx::new(board);
        let Ok(figures) = per_net(ctx, &routed, |net| shared.figures(net, &nets[&net], settings.manhattan)) else {
            return AnalysisResult::default();
        };

        // The pairs with both legs routed, by the positive net.
        let pairs: BTreeMap<NetId, _> = all_pairs(board)
            .into_iter()
            .filter_map(|pair| {
                let legs = [board.net(&pair.positive)?, board.net(&pair.negative)?];
                legs.iter().all(|n| routed.binary_search(n).is_ok()).then_some((legs[0], (legs[1], pair)))
            })
            .collect();
        let resolver = Resolver::new(board);
        let positive: Vec<NetId> = pairs.keys().copied().collect();
        let Ok(mismatches) = per_net(ctx, &positive, |net| {
            let profile = pair_profile_with(snapshot, &resolver, &pairs[&net].1);
            let along = profile.runs.iter().flat_map(|r| [r.skew_start, r.skew_end]);
            (!profile.runs.is_empty()).then(|| along.chain([profile.skew]).map(Nm::abs).max().unwrap_or(0))
        }) else {
            return AnalysisResult::default();
        };
        let mut phase: BTreeMap<NetId, Nm> = BTreeMap::new();
        for (net, mismatch) in positive.iter().zip(mismatches) {
            if let Some(mismatch) = mismatch {
                phase.insert(*net, mismatch);
                phase.insert(pairs[net].0, mismatch);
            }
        }

        let mut values = Vec::new();
        let rows = routed
            .iter()
            .zip(figures)
            .map(|(&net, f)| {
                let detour = ratio(f.routed, f.shortest);
                let segments = ratio(f.segments, f.segments_needed);
                let mismatch = phase.get(&net).copied();
                let grades = [
                    detour.map(|v| grade(v, &settings.detour)),
                    Some(grade(f.vias - f.vias_needed, &settings.vias)),
                    segments.map(|v| grade(v, &settings.segments)),
                    mismatch.map(|v| grade(v, &settings.phase)),
                ];
                let worst = grades.iter().flatten().copied().max().unwrap_or(0);
                let [detour_grade, via_grade, segment_grade, phase_grade] =
                    grades.map(|g| g.map_or(Cell::Empty, |g| Cell::Text(LETTERS[g].into())));
                let cells = vec![
                    Cell::Text(board.net_name(net).to_owned()),
                    Cell::Text(LETTERS[worst].into()),
                    detour.map_or(Cell::Empty, Cell::Num),
                    detour_grade,
                    Cell::Int(f.vias),
                    Cell::Int(f.vias_needed),
                    via_grade,
                    Cell::Int(f.segments),
                    Cell::Int(f.segments_needed),
                    segment_grade,
                    mismatch.map_or(Cell::Empty, |v| Cell::Num(v as f64 / 1e6)),
                    phase_grade,
                ];
                // The grade is shown on all the net's copper, stubs included.
                let tracks = nets[&net].iter().flat_map(|c| &c.tracks).copied().collect::<BTreeSet<u32>>();
                let vias = nets[&net].iter().flat_map(|c| &c.vias).copied().collect::<BTreeSet<u32>>();
                let items: Vec<ItemRef> =
                    tracks.into_iter().map(ItemRef::Track).chain(vias.into_iter().map(ItemRef::Via)).collect();
                values.extend(items.iter().map(|&i| (i, (worst + 1) as f64)));
                Row { cells, items }
            })
            .collect();

        let columns = vec![
            Column::new("net"),
            Column::new("grade"),
            Column::new("detour"),
            Column::new("detour grade"),
            Column::new("vias"),
            Column::new("vias needed"),
            Column::new("via grade"),
            Column::new("segments"),
            Column::new("segments needed"),
            Column::new("segment grade"),
            Column::with_unit("phase mismatch", "mm"),
            Column::new("phase grade"),
        ];
        // The unit names the column whose letter the overlay writes on the board.
        let overlay = Some(Overlay::new("grade", values));
        AnalysisResult { columns, rows, overlay, ..AnalysisResult::default() }
    }
}
