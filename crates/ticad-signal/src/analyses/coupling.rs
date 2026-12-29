//! Coupling screening (REQ_RUL_190, ARCH_SIG_003): the parallel runs between nets and an estimate
//! of how strongly each couples. A geometric screening estimate, not a crosstalk simulation: it
//! knows nothing of edges, terminations or drivers, and ignores pads, vias, zones and any copper
//! between two tracks.
//!
//! **Runs.** Two tracks of different nets run beside each other where they are parallel (either
//! way round; concentric for arcs) on the same copper layer or on adjacent ones, no further apart
//! in plan than the search distance. The two nets of a differential pair are not each other's
//! aggressors. Neighbours are found through the spatial index.
//!
//! **Coefficient.** `k = (Z0² - Zodd²) / (Z0² + Zodd²)` from the coupled-line models of
//! [`crate::impedance`], microstrip or stripline by the victim layer's reference planes. `Zodd` is
//! the odd-mode impedance at the run's gap and `Z0` the same model with the partner ten plane
//! heights away, standing for the line alone, with `Zeven` taken as `Z0² / Zodd`. Both lines have
//! the mean of the two widths. On adjacent layers, where there is no broadside model, the gap is
//! the straight distance across the plan gap and the dielectric between the layers. A layer with
//! no reference plane (no layer typed `power` or `mixed`, and no override) is estimated as if the
//! farther of its two neighbouring copper layers were the return, and says so in its result.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ticad_core::jobs::JobCtx;
use ticad_core::Snapshot;
use ticad_geom::index::track_prims;
use ticad_geom::prim::ArcC;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::diffpair::all_pairs;
use ticad_model::stack::{LayerStack, StackKind};
use ticad_model::{Board, LayerDef, LayerId, NetId, Nm, Point, Track, TrackGeom};

use crate::analysis::{per_net, Analysis, AnalysisResult, Cell, Column, Overlay, Param, ParamValue, Params, Row, Schema};
use crate::impedance::{impedance, Kind, Structure};
use crate::metrics::track_length;
use crate::pair::{beside_arcs, beside_segments};
use crate::refplane::{reference_planes, ReferencePlane, ReferencePlanes};

/// Default of `max_gap`: tracks further apart in plan are not looked at.
pub const DEFAULT_MAX_GAP: Nm = 2_000_000;
/// The search distance is held to this, so that a mistyped one cannot stall the neighbour search.
const MAX_SEARCH_GAP: Nm = 10_000_000;
/// Default of `min_length`: an aggressor beside its victim for less than this in all, on one pair
/// of layers, is left out.
pub const DEFAULT_MIN_LENGTH: Nm = 1_000_000;
/// Default of `worst`: the aggressors summed per victim.
pub const DEFAULT_WORST: usize = 3;

/// The partner distance, in plane heights, that stands for a line alone.
const FAR_HEIGHTS: Nm = 10;
/// Overlaps shorter than this are rounding, not runs.
const MIN_OVERLAP: Nm = 1_000;

/// Where one victim track runs beside one aggressor track.
#[derive(Clone, Debug, PartialEq)]
pub struct CoupledRun {
    pub victim: NetId,
    pub aggressor: NetId,
    /// The victim's layer and the aggressor's.
    pub layer: LayerId,
    pub aggressor_layer: LayerId,
    /// Track indices on the board.
    pub track: u32,
    pub aggressor_track: u32,
    /// Length along the victim.
    pub length: Nm,
    /// Edge-to-edge gap in plan; zero where the tracks overlap on adjacent layers.
    pub gap: Nm,
    /// The screening estimate, 0 to 1; `None` where the layer stack allows none.
    pub coefficient: Option<f64>,
    /// The victim's layer has no reference plane; the estimate assumed one.
    pub assumed_reference: bool,
    /// The ends of the run on the victim's centre line.
    pub from: Point,
    pub to: Point,
}

/// All the runs of one aggressor beside a victim on one pair of layers.
#[derive(Clone, Debug, PartialEq)]
pub struct Aggressor {
    pub net: NetId,
    pub layer: LayerId,
    pub aggressor_layer: LayerId,
    /// Total coupled length and the smallest gap.
    pub length: Nm,
    pub gap: Nm,
    /// The highest estimate of any run.
    pub coefficient: Option<f64>,
    /// Some run assumed a reference plane.
    pub assumed_reference: bool,
    pub tracks: BTreeSet<u32>,
    pub aggressor_tracks: BTreeSet<u32>,
}

/// The aggressors in one victim's `runs`, without those coupled for less than `min_length`.
pub fn aggressors(runs: &[CoupledRun], min_length: Nm) -> Vec<Aggressor> {
    let mut by: BTreeMap<(NetId, LayerId, LayerId), Aggressor> = BTreeMap::new();
    for r in runs {
        let a = by.entry((r.aggressor, r.layer, r.aggressor_layer)).or_insert_with(|| Aggressor {
            net: r.aggressor,
            layer: r.layer,
            aggressor_layer: r.aggressor_layer,
            length: 0,
            gap: r.gap,
            coefficient: None,
            assumed_reference: false,
            tracks: BTreeSet::new(),
            aggressor_tracks: BTreeSet::new(),
        });
        a.length += r.length;
        a.gap = a.gap.min(r.gap);
        a.coefficient = higher(a.coefficient, r.coefficient);
        a.assumed_reference |= r.assumed_reference;
        a.tracks.insert(r.track);
        a.aggressor_tracks.insert(r.aggressor_track);
    }
    by.into_values().filter(|a| a.length >= min_length).collect()
}

fn higher(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    a.into_iter().chain(b).reduce(f64::max)
}

/// The sum of the `worst` highest estimates, each aggressor net counted once at its highest.
pub fn worst_sum(coefficients: impl IntoIterator<Item = (NetId, f64)>, worst: usize) -> f64 {
    let mut by: BTreeMap<NetId, f64> = BTreeMap::new();
    for (net, k) in coefficients {
        let best = by.entry(net).or_insert(k);
        *best = best.max(k);
    }
    let mut all: Vec<f64> = by.into_values().collect();
    all.sort_by(|a, b| b.total_cmp(a));
    all.into_iter().take(worst).sum()
}

/// The routed nets of one board, ready to be asked for their coupled runs.
pub struct Coupling<'a> {
    board: &'a Board,
    index: &'a CopperIndex,
    max_gap: Nm,
    copper: Vec<LayerId>,
    tracks: BTreeMap<NetId, Vec<u32>>,
    partners: BTreeMap<NetId, NetId>,
}

impl<'a> Coupling<'a> {
    /// `index` is the copper index of `board`.
    pub fn new(board: &'a Board, index: &'a CopperIndex, max_gap: Nm) -> Coupling<'a> {
        let mut tracks: BTreeMap<NetId, Vec<u32>> = BTreeMap::new();
        for (i, t) in board.tracks.iter().enumerate() {
            if !t.net.is_none() {
                tracks.entry(t.net).or_default().push(i as u32);
            }
        }
        let mut partners = BTreeMap::new();
        for pair in all_pairs(board) {
            if let (Some(p), Some(n)) = (board.net(&pair.positive), board.net(&pair.negative)) {
                partners.insert(p, n);
                partners.insert(n, p);
            }
        }
        Coupling { board, index, max_gap: max_gap.clamp(0, MAX_SEARCH_GAP), copper: board.copper_stack(), tracks, partners }
    }

    /// The nets that have tracks, in net order.
    pub fn nets(&self) -> Vec<NetId> {
        self.tracks.keys().copied().collect()
    }

    /// Every run of another net beside the tracks of `net`, ordered by aggressor, then track.
    pub fn coupled_runs(&self, net: NetId) -> Vec<CoupledRun> {
        let mut out = Vec::new();
        let mut entries = Vec::new();
        for &k in self.tracks.get(&net).into_iter().flatten() {
            let Some(victim) = self.board.tracks.nth(k as usize) else { continue };
            let Some(at) = self.copper.iter().position(|&l| l == victim.layer) else { continue };
            let Some(reach) = track_prims(victim).first().map(|p| p.bbox().inflate(self.max_gap + 1)) else { continue };
            entries.clear();
            for &layer in &self.copper[at.saturating_sub(1)..(at + 2).min(self.copper.len())] {
                self.index.query_nonfill(layer, &reach, &mut entries);
            }
            let mut ids: Vec<u32> = entries.iter().map(|e| e.0).collect();
            ids.sort_unstable();
            ids.dedup();
            for id in ids {
                let item = &self.index.items[id as usize];
                let ItemRef::Track(j) = item.item else { continue };
                if item.net == net || item.net.is_none() || self.partners.get(&net) == Some(&item.net) {
                    continue;
                }
                let Some(other) = self.board.tracks.nth(j as usize) else { continue };
                out.extend(self.run((k, victim), (j, other)));
            }
        }
        out.sort_by_key(|r| (r.aggressor, r.track, r.aggressor_track));
        out
    }

    fn run(&self, (k, victim): (u32, &Track), (j, other): (u32, &Track)) -> Option<CoupledRun> {
        let length = track_length(victim);
        let (from, to, centre) = beside(victim, length, other, track_length(other))?;
        let widths = victim.width + other.width;
        let gap = centre - widths / 2;
        if to - from < MIN_OVERLAP || gap > self.max_gap {
            return None;
        }
        let gap = gap.max(0);
        let (from_at, to_at) = (point(victim, length, from), point(victim, length, to));
        let stack = self.board.stack_at(from_at);
        let across = if victim.layer == other.layer {
            gap
        } else {
            let dz = between(stack, victim.layer, other.layer)? as f64;
            (gap as f64).hypot(dz).round() as Nm
        };
        let (coefficient, assumed_reference) = coefficient(stack, &self.board.layers, victim.layer, widths / 2, across);
        Some(CoupledRun {
            victim: victim.net,
            aggressor: other.net,
            layer: victim.layer,
            aggressor_layer: other.layer,
            track: k,
            aggressor_track: j,
            length: to - from,
            gap,
            coefficient,
            assumed_reference,
            from: from_at,
            to: to_at,
        })
    }
}

/// The range along `a` where `b` runs beside it, and the distance between their centre lines.
fn beside(a: &Track, la: Nm, b: &Track, lb: Nm) -> Option<(Nm, Nm, Nm)> {
    let (from, to, centre) = match (a.geom.clone(), b.geom.clone()) {
        (TrackGeom::Segment { a, b }, TrackGeom::Segment { a: mut c, b: mut d }) => {
            let dot = (b.x - a.x) as i128 * (d.x - c.x) as i128 + (b.y - a.y) as i128 * (d.y - c.y) as i128;
            if dot < 0 {
                std::mem::swap(&mut c, &mut d);
            }
            beside_segments((a, b, la), (c, d, lb))?
        }
        (TrackGeom::Arc { start, mid, end }, TrackGeom::Arc { start: s2, mid: m2, end: e2 }) => {
            let p = ArcC::from_3pts(start.into(), mid.into(), end.into())?;
            let mut n = ArcC::from_3pts(s2.into(), m2.into(), e2.into())?;
            if p.sweep.signum() != n.sweep.signum() {
                n = ArcC { a0: n.a0 + n.sweep, sweep: -n.sweep, ..n };
            }
            beside_arcs((p, la), (n, lb))?
        }
        _ => return None,
    };
    Some((from[0], to[0], centre))
}

/// The point `s` along a track of length `length`.
fn point(t: &Track, length: Nm, s: Nm) -> Point {
    let f = s as f64 / length.max(1) as f64;
    match t.geom {
        TrackGeom::Segment { a, b } => {
            let along = |a: Nm, b: Nm| a + ((b - a) as f64 * f).round() as Nm;
            Point { x: along(a.x, b.x), y: along(a.y, b.y) }
        }
        TrackGeom::Arc { start, mid, end } => match ArcC::from_3pts(start.into(), mid.into(), end.into()) {
            Some(arc) => {
                let q = arc.point(f);
                Point { x: q.x.round() as Nm, y: q.y.round() as Nm }
            }
            None => start,
        },
    }
}

fn copper_at(stack: &LayerStack, layer: LayerId) -> Option<usize> {
    stack.layers.iter().position(|l| l.kind == StackKind::Copper && LayerId::from_name(&l.name) == Some(layer))
}

/// Total dielectric thickness between two copper layers.
fn between(stack: &LayerStack, a: LayerId, b: LayerId) -> Option<Nm> {
    let (a, b) = (copper_at(stack, a)?, copper_at(stack, b)?);
    let between = &stack.layers[a.min(b) + 1..a.max(b)];
    Some(between.iter().filter(|l| l.kind == StackKind::Dielectric).map(|l| l.thickness()).sum())
}

/// The return assumed for a layer with no reference plane: the farther of its two neighbouring
/// copper layers.
fn assumed_return(stack: &LayerStack, layer: LayerId) -> ReferencePlanes {
    let copper: Vec<LayerId> =
        stack.layers.iter().filter(|l| l.kind == StackKind::Copper).filter_map(|l| LayerId::from_name(&l.name)).collect();
    let Some(at) = copper.iter().position(|&l| l == layer) else { return ReferencePlanes::default() };
    let plane = |i: usize| {
        let &to = copper.get(i)?;
        Some(ReferencePlane { layer: to, height: between(stack, layer, to)? })
    };
    let (above, below) = (at.checked_sub(1).and_then(plane), plane(at + 1));
    if above.map_or(0, |p| p.height) > below.map_or(0, |p| p.height) {
        ReferencePlanes { above, below: None }
    } else {
        ReferencePlanes { above: None, below }
    }
}

/// The estimate for two lines `width` wide and `gap` apart on `layer` (see the module notes), and
/// whether the reference plane had to be assumed.
fn coefficient(stack: &LayerStack, types: &[LayerDef], layer: LayerId, width: Nm, gap: Nm) -> (Option<f64>, bool) {
    let planes = reference_planes(stack, types, layer);
    let assumed = planes.is_unreferenced();
    let planes = if assumed { assumed_return(stack, layer) } else { planes };
    (coupled_k(stack, layer, planes, width, gap), assumed)
}

fn coupled_k(stack: &LayerStack, layer: LayerId, planes: ReferencePlanes, width: Nm, gap: Nm) -> Option<f64> {
    let kind = match (planes.above, planes.below) {
        (Some(_), Some(_)) => Kind::DifferentialStripline,
        _ => Kind::DifferentialMicrostrip,
    };
    let height = planes.above.into_iter().chain(planes.below).map(|p| p.height).max()?;
    let far = height.saturating_mul(FAR_HEIGHTS);
    // The models hold from a gap of twice the copper thickness.
    let thickness = stack.layers[copper_at(stack, layer)?].thickness();
    let gap = gap.max(2 * thickness).max(1_000);
    if gap >= far {
        return Some(0.0);
    }
    let structure = Structure { kind, layer, planes };
    let odd = |gap: Nm| impedance(&structure, width, gap, stack).ok().map(|i| i.z0 / 2.0);
    let (near, alone) = (odd(gap)?.powi(2), odd(far)?.powi(2));
    Some(((alone - near) / (alone + near)).max(0.0))
}

/// What the analysis finds for one victim net.
struct Victim {
    net: NetId,
    total: f64,
    /// Worst first.
    aggressors: Vec<Aggressor>,
    overlay: Vec<(ItemRef, f64)>,
}

fn victim(coupling: &Coupling, net: NetId, min_length: Nm, worst: usize) -> Victim {
    let runs = coupling.coupled_runs(net);
    let mut list = aggressors(&runs, min_length);
    let total = worst_sum(list.iter().filter_map(|a| Some((a.net, a.coefficient?))), worst);
    let name = |n: NetId| coupling.board.net_name(n);
    list.sort_by(|a, b| {
        let k = |a: &Aggressor| a.coefficient.unwrap_or(-1.0);
        k(b).total_cmp(&k(a)).then_with(|| (name(a.net), a.layer, a.aggressor_layer).cmp(&(name(b.net), b.layer, b.aggressor_layer)))
    });
    let kept: BTreeSet<_> = list.iter().map(|a| (a.net, a.layer, a.aggressor_layer)).collect();
    let mut by_track: BTreeMap<u32, Vec<(NetId, f64)>> = BTreeMap::new();
    for r in runs.iter().filter(|r| kept.contains(&(r.aggressor, r.layer, r.aggressor_layer))) {
        if let Some(k) = r.coefficient {
            by_track.entry(r.track).or_default().push((r.aggressor, k));
        }
    }
    let overlay = by_track.into_iter().map(|(t, k)| (ItemRef::Track(t), worst_sum(k, worst))).collect();
    Victim { net, total, aggressors: list, overlay }
}

/// The `coupling` analysis.
pub struct CouplingAnalysis;

impl Analysis for CouplingAnalysis {
    fn id(&self) -> &'static str {
        "coupling"
    }

    fn params(&self) -> Schema {
        vec![
            Param {
                name: "max_gap",
                unit: "mm",
                default: ParamValue::Length(DEFAULT_MAX_GAP),
                doc: "Largest edge-to-edge gap in plan at which tracks are compared, at most 10 mm.",
            },
            Param {
                name: "min_length",
                unit: "mm",
                default: ParamValue::Length(DEFAULT_MIN_LENGTH),
                doc: "Aggressors coupled for less than this in all are left out.",
            },
            Param {
                name: "worst",
                unit: "",
                default: ParamValue::Int(DEFAULT_WORST as i64),
                doc: "Number of the worst aggressors summed into a victim's total estimate.",
            },
        ]
    }

    fn run(&self, snapshot: &Snapshot, params: &Params, ctx: &JobCtx) -> AnalysisResult {
        let board = &*snapshot.board;
        let index = match snapshot.index() {
            Some(index) => index.clone(),
            None => {
                let Ok(index) = CopperIndex::build_in(board, &ctx.tasks()) else { return AnalysisResult::default() };
                Arc::new(index)
            }
        };
        let max_gap = params.length("max_gap").unwrap_or(DEFAULT_MAX_GAP);
        let min_length = params.length("min_length").unwrap_or(DEFAULT_MIN_LENGTH);
        let worst = params.int("worst").map_or(DEFAULT_WORST, |n| n.max(1) as usize);
        let coupling = Coupling::new(board, &index, max_gap);
        let Ok(mut victims) = per_net(ctx, &coupling.nets(), |net| victim(&coupling, net, min_length, worst)) else {
            return AnalysisResult::default();
        };
        victims.sort_by(|a, b| b.total.total_cmp(&a.total).then_with(|| board.net_name(a.net).cmp(board.net_name(b.net))));

        let mm = |v: Nm| Cell::Num(v as f64 / 1e6);
        let text = |v: &str| Cell::Text(v.to_owned());
        let mut rows = Vec::new();
        let mut overlay = Vec::new();
        for v in victims {
            for a in v.aggressors {
                let cells = vec![
                    text(board.net_name(v.net)),
                    text(board.net_name(a.net)),
                    text(&a.layer.name()),
                    text(&a.aggressor_layer.name()),
                    mm(a.length),
                    mm(a.gap),
                    a.coefficient.map_or(Cell::Empty, Cell::Num),
                    Cell::Num(v.total),
                    text(if a.assumed_reference { "assumed" } else { "plane" }),
                ];
                let items = a.tracks.iter().chain(&a.aggressor_tracks).map(|&t| ItemRef::Track(t)).collect();
                rows.push(Row { cells, items });
            }
            overlay.extend(v.overlay);
        }
        overlay.sort_by_key(|v| v.0);
        AnalysisResult {
            columns: vec![
                Column::new("victim"),
                Column::new("aggressor"),
                Column::new("layer"),
                Column::new("aggressor layer"),
                Column::with_unit("length", "mm"),
                Column::with_unit("gap", "mm"),
                Column::new("coefficient estimate"),
                Column::new("victim total estimate"),
                Column::new("reference"),
            ],
            rows,
            overlay: Some(Overlay::new("k (estimate)", overlay)),
            ..AnalysisResult::default()
        }
    }
}
