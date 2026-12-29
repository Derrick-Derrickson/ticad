//! Decoupling placement (REQ_RUL_194, ARCH_SIG_003): for each power pin, the nearest capacitor
//! between its net and a ground net, how far away it is, how it reaches its vias or planes, and a
//! loop inductance. A geometric screening estimate, not a power integrity simulation: it knows
//! nothing of the capacitor's value or body, of the planes' own inductance or of frequency.
//!
//! **Power pins.** Pads of type `power_in` or `power_out` that are not on a ground net. A part
//! whose pads carry no pin types (no netlist), or only `unspecified` ones, is taken by net
//! instead: its pads on supply nets, if it has three or more pads. Capacitors, and parts outside
//! `components`, have none. Pads sharing a number are one pin.
//!
//! **Distance.** Along the tracks and vias from the pin to the capacitor's pad, as
//! [`NetMetrics::path`] measures it (connection `track`). Where no track joins them it is the
//! straight line between the pads: `plane` when both reach copper pour of the net, directly or by
//! a via, and `unrouted` otherwise. The nearest capacitor is the one at the smallest distance.
//!
//! **Supply via, ground via.** The track length from each capacitor pad to its plane connection:
//! the nearest via that reaches pour of the net, or zero where the pour touches the pad itself.
//! Where that is more than 2 mm farther than the nearest via of any kind (or there is no pour),
//! the nearest via is taken instead: a pour far down a track says little about the capacitor's
//! own connection. Empty where there is neither.
//!
//! **Loop inductance.** The supply side plus the return. A track piece counts as a microstrip of
//! its width at its height above the nearest reference plane, `L = Z0(air) / c` per length
//! (Hammerstad and Jensen); a via barrel by [`crate::calc::via::INDUCTANCE_SOURCE`]. The supply
//! side is the path along the tracks. Over a `plane` connection it is the way of the pin and of
//! the capacitor into the pour, however far that is, and the spread through the pour between
//! them: the same microstrip formula over the straight line, 2 mm wide, at the height of the pour
//! above its reference (the greater of the two where the pads reach different layers). Unrouted,
//! it is the straight line at the net's track width. The return is the capacitor ground pad's way
//! into its plane (its supply or ground via as above; over a `plane` connection, its way into the
//! pour); without one, its track to a ground pin of the same part; and without that either, it is
//! taken to be as long as the supply side.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ticad_core::jobs::JobCtx;
use ticad_core::Snapshot;
use ticad_geom::index::{pad_prims, via_layers};
use ticad_geom::{gap, CopperIndex, ItemRef, Prim};
use ticad_model::netclass::{effective, pattern_matches};
use ticad_model::stack::{StackKind, StackLayer};
use ticad_model::{Board, Footprint, LayerId, NetId, Nm, Pad};

use crate::analysis::{per_net, Analysis, AnalysisResult, Cell, Column, Overlay, Param, ParamValue, Params, Row, Schema};
use crate::calc::via::barrel_inductance;
use crate::delay::barrel_length;
use crate::extnet::is_power_net;
use crate::impedance::air_microstrip;
use crate::metrics::{integer_seg_len, NetMetrics, Node, PinId, Step, Walk};
use crate::refplane::reference_planes;

/// Default of `capacitor_prefix`.
pub const DEFAULT_PREFIX: &str = "C";
/// Default of `max_distance`.
pub const DEFAULT_MAX_DISTANCE: Nm = 5_000_000;

/// Status of a pin with a capacitor within `max_distance`.
const OK: &str = "ok";
/// Status of a pin whose nearest capacitor is farther than `max_distance`.
const TOO_FAR: &str = "no capacitor within max_distance";
/// Status of a pin whose net has no capacitor to ground.
const NONE: &str = "no capacitor";

/// Height above the return assumed for a track when the stack gives none, nanometres.
const DEFAULT_HEIGHT: Nm = 1_500_000;
/// Track width assumed for an unrouted net without one, nanometres.
const DEFAULT_WIDTH: Nm = 200_000;
/// Effective width of the current spreading through a pour from a pin to a capacitor, nanometres.
const PLANE_WIDTH: Nm = 2_000_000;
/// How much farther than the nearest via a pour may be and still be the one reported, nanometres.
const POUR_DETOUR: Nm = 2_000_000;
/// Copper this close touches, nanometres.
const TOUCH: f64 = 0.5;
/// Speed of light, mm/ns: `Z0 / C_MM_NS` is nH/mm.
const C_MM_NS: f64 = 299.792_458;

/// The decoupling placement analysis.
pub struct DecouplingAnalysis;

/// The parameter values of one run.
struct Settings {
    components: Vec<String>,
    prefixes: Vec<String>,
    classes: Vec<String>,
    grounds: Vec<String>,
    max_distance: Nm,
}

/// The items of a comma-separated list.
fn list(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

impl Settings {
    fn of(params: &Params) -> Settings {
        let text = |name: &str, default: &str| list(params.text(name).unwrap_or(default));
        Settings {
            components: text("components", ""),
            prefixes: text("capacitor_prefix", DEFAULT_PREFIX),
            classes: text("capacitor_class", ""),
            grounds: text("ground_nets", ""),
            max_distance: params.length("max_distance").unwrap_or(DEFAULT_MAX_DISTANCE).max(0),
        }
    }

    /// A component class of the list, or a reference that is one of the prefixes and a number.
    fn is_capacitor(&self, f: &Footprint) -> bool {
        let class = f.component_class.iter().any(|c| self.classes.iter().any(|s| s.eq_ignore_ascii_case(c)));
        class
            || self.prefixes.iter().any(|p| {
                f.reference.strip_prefix(p.as_str()).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            })
    }

    fn is_ground(&self, name: &str) -> bool {
        if self.grounds.is_empty() {
            let last = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
            last.contains("GND") || last.starts_with("VSS") || last == "0V"
        } else {
            self.grounds.iter().any(|p| pattern_matches(p, name))
        }
    }

    fn in_scope(&self, f: &Footprint) -> bool {
        self.components.is_empty() || self.components.iter().any(|p| pattern_matches(p, &f.reference))
    }
}

/// One way from a capacitor pad or a pin to a via or a pour.
#[derive(Clone, Copy)]
struct Way {
    /// Track length to the via or the pour.
    length: Nm,
    /// nH, of those tracks and the barrel.
    inductance: f64,
    /// The layer of the copper pour it reaches, not just a via.
    pour: Option<LayerId>,
}

/// How a capacitor pad or a pin reaches its plane.
#[derive(Clone, Copy)]
struct Escape {
    /// The way reported: to the pour, unless a via is much nearer.
    reported: Way,
    /// The way into pour, however far, and the layer of that pour; `None` where the pad reaches
    /// none.
    pour: Option<(Way, LayerId)>,
}

/// The copper of one net.
struct NetCopper {
    metrics: NetMetrics,
    vias: Vec<u32>,
    /// Zone fill items of the net in the copper index.
    fills: BTreeMap<LayerId, Vec<u32>>,
    /// The layers on which each via meets pour of the net.
    poured: BTreeMap<u32, Vec<LayerId>>,
}

/// The board of one run.
struct Ctx<'a> {
    board: &'a Board,
    index: &'a CopperIndex,
    stack: Vec<LayerId>,
}

impl Ctx<'_> {
    fn pad(&self, pin: PinId) -> &Pad {
        &self.board.footprints[pin.fp as usize].pads[pin.pad as usize]
    }

    fn net_copper(&self, net: NetId) -> NetCopper {
        let mut fills: BTreeMap<LayerId, Vec<u32>> = BTreeMap::new();
        for &layer in &self.stack {
            let of_net = self.index.fills_on(layer).filter(|&i| self.index.items[i as usize].net == net);
            fills.insert(layer, of_net.collect());
        }
        let mut copper = NetCopper { metrics: NetMetrics::copper(self.board, net), vias: Vec::new(), fills, poured: BTreeMap::new() };
        for (i, via) in self.board.vias.iter().enumerate() {
            if via.net != net {
                continue;
            }
            let i = i as u32;
            copper.vias.push(i);
            let layers: Vec<LayerId> = self
                .span(i)
                .into_iter()
                .filter(|&l| self.poured(&copper.fills, l, &[Prim::cap(via.pos, via.pos, via.size_on(l) / 2)]))
                .collect();
            if !layers.is_empty() {
                copper.poured.insert(i, layers);
            }
        }
        copper
    }

    /// The copper layers of via `i`, top to bottom.
    fn span(&self, i: u32) -> Vec<LayerId> {
        let Some(via) = self.board.vias.nth(i as usize) else { return Vec::new() };
        let span = via_layers(&self.stack, via);
        self.stack.iter().copied().filter(|&l| span.contains(l)).collect()
    }

    /// Whether pour on `layer` touches the copper `prims`.
    fn poured(&self, fills: &BTreeMap<LayerId, Vec<u32>>, layer: LayerId, prims: &[Prim]) -> bool {
        fills.get(&layer).into_iter().flatten().any(|&i| {
            let bbox = self.index.items[i as usize].bbox;
            prims.iter().any(|p| p.bbox().intersects(&bbox)) && self.index.gap_prims_item(prims, layer, i, 1.0) <= TOUCH
        })
    }

    /// Height of a track on `layer` above its return.
    fn height(&self, layer: LayerId) -> Nm {
        let planes = reference_planes(&self.board.stack, &self.board.layers, layer);
        let plane = [planes.above, planes.below].into_iter().flatten().map(|p| p.height).filter(|&h| h > 0).min();
        plane.unwrap_or_else(|| {
            // No layer is typed as a plane: the nearest copper layer stands for one.
            let layers = &self.board.stack.layers;
            let name = layer.name();
            let Some(at) = layers.iter().position(|l| l.kind == StackKind::Copper && l.name == name) else {
                return DEFAULT_HEIGHT;
            };
            let to_copper = |side: &mut dyn Iterator<Item = &StackLayer>| {
                let mut height = 0;
                for l in side {
                    match l.kind {
                        StackKind::Copper => return Some(height),
                        StackKind::Dielectric => height += l.thickness(),
                        _ => {}
                    }
                }
                None
            };
            let sides = [to_copper(&mut layers[..at].iter().rev()), to_copper(&mut layers[at + 1..].iter())];
            sides.into_iter().flatten().filter(|&h| h > 0).min().unwrap_or(DEFAULT_HEIGHT)
        })
    }

    /// nH of a track piece.
    fn track(&self, layer: LayerId, width: Nm, length: Nm) -> f64 {
        let u = width.max(1) as f64 / self.height(layer) as f64;
        air_microstrip(u) / C_MM_NS * (length as f64 / 1e6)
    }

    /// nH of a barrel between two layers.
    fn barrel(&self, from: LayerId, to: LayerId, drill: Nm) -> f64 {
        let length = barrel_length(&self.board.stack, from, to);
        if length <= 0 || drill <= 0 {
            return 0.0;
        }
        (barrel_inductance(length as f64, drill as f64).0 * 1e9).max(0.0)
    }

    /// nH of the tracks and vias of a path.
    fn inductance(&self, walk: &Walk) -> f64 {
        let steps = walk.steps.iter().map(|step| match *step {
            Step::Track { layer, width, length } => self.track(layer, width, length),
            Step::Via { via, from, to } => {
                self.barrel(from, to, self.board.vias.nth(via as usize).map_or(0, |v| v.drill))
            }
        });
        steps.fold(0.0, |a, b| a + b)
    }

    /// nH of the spread through pour between two pads `length` apart, reaching it on the layers
    /// `from` and `to`.
    fn spread(&self, from: LayerId, to: LayerId, length: Nm) -> f64 {
        self.track(from, PLANE_WIDTH, length).max(self.track(to, PLANE_WIDTH, length))
    }

    /// nH of the barrel of via `i` from `layer` to the pour it meets (the far end without one),
    /// and the layer of that pour.
    fn down(&self, net: &NetCopper, i: u32, layer: LayerId) -> (f64, Option<LayerId>) {
        let at = |l: LayerId| self.stack.iter().position(|&x| x == l).unwrap_or(0);
        let pour = net.poured.get(&i).and_then(|layers| layers.iter().copied().min_by_key(|&l| at(l).abs_diff(at(layer))));
        let to = pour.or_else(|| self.span(i).into_iter().max_by_key(|&l| at(l).abs_diff(at(layer))));
        let drill = self.board.vias.nth(i as usize).map_or(0, |v| v.drill);
        (to.map_or(0.0, |to| self.barrel(layer, to, drill)), pour)
    }

    /// How `pin` reaches its plane: the pour or a via at the pad, or a via along its tracks.
    fn escape(&self, net: &NetCopper, pin: PinId) -> Option<Escape> {
        let pad = self.pad(pin);
        let mount = self.board.footprints[pin.fp as usize].layer;
        let prims = pad_prims(pad);
        let layers: Vec<LayerId> = self.stack.iter().copied().filter(|&l| pad.layers.contains(l)).collect();
        let mut found = Vec::new();
        let drill = pad.drill.as_ref().map_or(0, |d| d.size.0.min(d.size.1));
        for &l in &layers {
            if self.poured(&net.fills, l, &prims) {
                let inductance = if l == mount { 0.0 } else { self.barrel(mount, l, drill) };
                found.push(Way { length: 0, inductance, pour: Some(l) });
            }
        }
        for &i in &net.vias {
            let Some(via) = self.board.vias.nth(i as usize) else { continue };
            let span = self.span(i);
            let touches = layers.iter().filter(|l| span.contains(l)).any(|&l| {
                let disc = Prim::cap(via.pos, via.pos, via.size_on(l) / 2);
                prims.iter().any(|p| gap(p, &disc) <= TOUCH)
            });
            if touches {
                let (inductance, pour) = self.down(net, i, mount);
                found.push(Way { length: 0, inductance, pour });
            }
        }
        for poured in [true, false] {
            let walk = net.metrics.walk_to_via(pin, |i| !poured || net.poured.contains_key(&i));
            if let Some((walk, Node::Via(i), layer)) = walk.and_then(|w| w.end.zip(w.end_layer).map(|(n, l)| (w, n, l))) {
                let (barrel, pour) = self.down(net, i, layer);
                found.push(Way { length: walk.length, inductance: self.inductance(&walk) + barrel, pour });
            }
        }
        let order = |a: &&Way, b: &&Way| a.length.cmp(&b.length).then(a.inductance.total_cmp(&b.inductance));
        let poured = found.iter().filter(|w| w.pour.is_some()).min_by(order);
        let pour = poured.and_then(|&w| w.pour.map(|layer| (w, layer)));
        let nearest = found.iter().min_by(order).copied()?;
        let near = |w: &Way| w.length <= nearest.length.saturating_add(POUR_DETOUR);
        let reported = pour.map(|(w, _)| w).filter(near).unwrap_or(nearest);
        Some(Escape { reported, pour })
    }
}

/// A capacitor pad on a supply net, with its partner on ground.
struct Cap {
    supply: PinId,
    ground: PinId,
    supply_escape: Option<Escape>,
    ground_escape: Option<Escape>,
}

/// How good a capacitor is for a pin, least first: the distance, whether nothing joins them, the
/// capacitor and the pad of the pin.
type Rank = (Nm, bool, usize, PinId);

/// What was found for one power pin.
struct Found {
    pin: PinId,
    row: Row,
    estimate: Option<f64>,
}

/// The power pins of the board by net, each with its pads (pads sharing a number are one pin).
fn power_pins(board: &Board, s: &Settings, ground: &BTreeSet<NetId>) -> BTreeMap<NetId, Vec<Vec<PinId>>> {
    let mut supply: BTreeMap<NetId, bool> = BTreeMap::new();
    let mut pins: BTreeMap<(NetId, usize, &str), Vec<PinId>> = BTreeMap::new();
    for (fi, f) in board.footprints.iter().enumerate() {
        if s.is_capacitor(f) || !s.in_scope(f) {
            continue;
        }
        // `unspecified` types, and a bare no-connect, say nothing about power.
        let typed = f
            .pads
            .iter()
            .filter_map(|p| p.pin_type.as_deref())
            .any(|t| !t.starts_with("unspecified") && t != "no_connect");
        let numbers: BTreeSet<&str> = f.pads.iter().filter(|p| !p.kind.is_aperture_only()).map(|p| p.number.as_str()).collect();
        for (pi, pad) in f.pads.iter().enumerate() {
            if pad.kind.is_aperture_only() || pad.net.is_none() || ground.contains(&pad.net) {
                continue;
            }
            let power = if typed {
                pad.pin_type.as_deref().is_some_and(|t| t.starts_with("power_") && !t.contains("no_connect"))
            } else {
                !pad.pin_type.as_deref().is_some_and(|t| t.contains("no_connect"))
                    && numbers.len() >= 3
                    && *supply.entry(pad.net).or_insert_with(|| is_power_net(board, pad.net))
            };
            if power {
                pins.entry((pad.net, fi, pad.number.as_str())).or_default().push(PinId::new(fi, pi));
            }
        }
    }
    let mut by_net: BTreeMap<NetId, Vec<Vec<PinId>>> = BTreeMap::new();
    for ((net, ..), pads) in pins {
        by_net.entry(net).or_default().push(pads);
    }
    by_net
}

/// Capacitor pads by supply net: (supply pad, ground pad) of each fitted capacitor with a pad on
/// ground.
fn capacitors(board: &Board, s: &Settings, ground: &BTreeSet<NetId>) -> BTreeMap<NetId, Vec<(PinId, PinId)>> {
    let mut out: BTreeMap<NetId, Vec<(PinId, PinId)>> = BTreeMap::new();
    for (fi, f) in board.footprints.iter().enumerate() {
        if !s.is_capacitor(f) || f.attrs.dnp {
            continue;
        }
        let pads = || f.pads.iter().enumerate().filter(|(_, p)| !p.kind.is_aperture_only() && !p.net.is_none());
        for (gi, _) in pads().filter(|(_, p)| ground.contains(&p.net)) {
            for (pi, p) in pads().filter(|(_, p)| !ground.contains(&p.net)) {
                out.entry(p.net).or_default().push((PinId::new(fi, pi), PinId::new(fi, gi)));
            }
        }
    }
    out
}

fn mm(length: Nm) -> Cell {
    Cell::Num(length as f64 / 1e6)
}

fn pad_item(pin: PinId) -> ItemRef {
    ItemRef::Pad { fp: pin.fp, pad: pin.pad }
}

/// The power pins of one supply net.
fn analyse_net(
    cx: &Ctx,
    s: &Settings,
    grounds: &BTreeMap<NetId, NetCopper>,
    net: NetId,
    pins: &[Vec<PinId>],
    pads: &[(PinId, PinId)],
) -> Vec<Found> {
    let copper = cx.net_copper(net);
    let caps: Vec<Cap> = pads
        .iter()
        .map(|&(supply, ground)| Cap {
            supply,
            ground,
            supply_escape: cx.escape(&copper, supply),
            ground_escape: cx.escape(&grounds[&cx.pad(ground).net], ground),
        })
        .collect();
    pins.iter().map(|pin| analyse_pin(cx, s, grounds, &copper, net, pin, &caps)).collect()
}

/// The nearest capacitor of one pin and the figures of its connection.
fn analyse_pin(
    cx: &Ctx,
    s: &Settings,
    grounds: &BTreeMap<NetId, NetCopper>,
    copper: &NetCopper,
    net: NetId,
    pads: &[PinId],
    caps: &[Cap],
) -> Found {
    let footprint = &cx.board.footprints[pads[0].fp as usize];
    let label = format!("{}.{}", footprint.reference, cx.pad(pads[0]).number);
    let mut cells = vec![Cell::Text(label), Cell::Text(cx.board.net_name(net).to_owned())];

    // Each pad of the pin against each capacitor, with the pad's way into its plane.
    let mut nearest: Option<(Rank, Option<Escape>)> = None;
    for &pin in pads {
        if caps.is_empty() {
            break;
        }
        let paths = copper.metrics.paths_from(pin);
        let escape = cx.escape(copper, pin);
        for (k, cap) in caps.iter().enumerate() {
            let path = paths.get(&cap.supply).copied();
            let distance = path.unwrap_or_else(|| integer_seg_len(cx.pad(pin).pos, cx.pad(cap.supply).pos));
            let planes = escape.and_then(|e| e.pour).is_some() && cap.supply_escape.and_then(|e| e.pour).is_some();
            let key = (distance, path.is_none() && !planes, k, pin);
            if nearest.as_ref().is_none_or(|(best, _)| key < *best) {
                nearest = Some((key, escape));
            }
        }
    }
    let Some(((distance, _, k, pin), pin_escape)) = nearest else {
        cells.push(Cell::Text(NONE.into()));
        cells.resize(COLUMNS.len(), Cell::Empty);
        let row = Row { cells, items: vec![pad_item(pads[0])] };
        return Found { pin: pads[0], row, estimate: None };
    };
    let cap = &caps[k];

    let walk = copper.metrics.walk_to_pin(pin, cap.supply);
    let pours = pin_escape.and_then(|e| e.pour).zip(cap.supply_escape.and_then(|e| e.pour));
    let (connection, supply) = match (&walk, pours) {
        (Some(walk), _) => ("track", cx.inductance(walk)),
        (None, Some(((from, a), (to, b)))) => ("plane", from.inductance + cx.spread(a, b, distance) + to.inductance),
        (None, None) => {
            let width = effective(cx.board, net).map_or(cx.board.rules.track_width, |e| e.track_width);
            let width = if width > 0 { width } else { DEFAULT_WIDTH };
            ("unrouted", cx.track(footprint.layer, width, distance))
        }
    };
    // Over planes the return is in the pour too, however far the pad is from it.
    let ground_way = cap.ground_escape.map(|e| match e.pour {
        Some((way, _)) if connection == "plane" => way,
        _ => e.reported,
    });
    let back = match ground_way {
        Some(way) => way.inductance,
        None => {
            // A track from the capacitor to a ground pin of the same part.
            let ground = cx.pad(cap.ground).net;
            let metrics = &grounds[&ground].metrics;
            let paths = metrics.paths_from(cap.ground);
            let to = paths
                .iter()
                .filter(|(p, _)| p.fp == pin.fp)
                .min_by_key(|(p, d)| (**d, **p))
                .and_then(|(&p, _)| metrics.walk_to_pin(cap.ground, p));
            to.map_or(supply, |walk| cx.inductance(&walk))
        }
    };
    let estimate = ((supply + back) * 1000.0).round() / 1000.0;

    let status = if distance <= s.max_distance { OK } else { TOO_FAR };
    cells.extend([
        Cell::Text(status.into()),
        Cell::Text(cx.board.footprints[cap.supply.fp as usize].reference.clone()),
        mm(distance),
        Cell::Text(connection.into()),
        cap.supply_escape.map_or(Cell::Empty, |e| mm(e.reported.length)),
        cap.ground_escape.map_or(Cell::Empty, |e| mm(e.reported.length)),
        Cell::Num(estimate),
    ]);
    let row = Row { cells, items: vec![pad_item(pin), pad_item(cap.supply), pad_item(cap.ground)] };
    Found { pin, row, estimate: Some(estimate) }
}

/// The columns and their units.
const COLUMNS: [(&str, &str); 9] = [
    ("pin", ""),
    ("net", ""),
    ("status", ""),
    ("capacitor", ""),
    ("distance", "mm"),
    ("connection", ""),
    ("supply via", "mm"),
    ("ground via", "mm"),
    ("loop inductance estimate", "nH"),
];

impl Analysis for DecouplingAnalysis {
    fn id(&self) -> &'static str {
        "decoupling"
    }

    fn params(&self) -> Schema {
        let text = |name, default: &str, doc| Param { name, unit: "", default: ParamValue::Text(default.into()), doc };
        vec![
            text(
                "components",
                "",
                "Reference patterns, comma-separated, of the parts whose power pins are analysed; empty for all.",
            ),
            text(
                "capacitor_prefix",
                DEFAULT_PREFIX,
                "Reference prefixes, comma-separated, of capacitors: a prefix followed by a number.",
            ),
            text("capacitor_class", "", "Component classes, comma-separated, whose parts are capacitors too."),
            text(
                "ground_nets",
                "",
                "Patterns, comma-separated, of the ground nets; empty for names holding GND, starting VSS or equal to 0V.",
            ),
            Param {
                name: "max_distance",
                unit: "mm",
                default: ParamValue::Length(DEFAULT_MAX_DISTANCE),
                doc: "A power pin with no capacitor within this distance is listed as lacking one.",
            },
        ]
    }

    fn run(&self, snapshot: &Snapshot, params: &Params, ctx: &JobCtx) -> AnalysisResult {
        let board = &*snapshot.board;
        let settings = Settings::of(params);
        let index = snapshot.index().cloned().unwrap_or_else(|| Arc::new(CopperIndex::build(board)));
        let cx = Ctx { board, index: &index, stack: board.copper_stack() };

        let ground: BTreeSet<NetId> = (1..board.nets.len() as u32)
            .map(NetId)
            .filter(|&n| settings.is_ground(board.net_name(n)))
            .collect();
        let pins = power_pins(board, &settings, &ground);
        let caps = capacitors(board, &settings, &ground);
        let nets: Vec<NetId> = pins.keys().copied().collect();
        // Only the grounds the analysed nets have capacitors to.
        let used: BTreeSet<NetId> =
            nets.iter().filter_map(|n| caps.get(n)).flatten().map(|&(_, g)| cx.pad(g).net).collect();
        let grounds: BTreeMap<NetId, NetCopper> = used.into_iter().map(|n| (n, cx.net_copper(n))).collect();

        let none = Vec::new();
        let found = per_net(ctx, &nets, |net| {
            analyse_net(&cx, &settings, &grounds, net, &pins[&net], caps.get(&net).unwrap_or(&none))
        });
        let Ok(found) = found else { return AnalysisResult::default() };
        let mut found: Vec<Found> = found.into_iter().flatten().collect();
        found.sort_by_key(|f| f.pin);

        let values = found.iter().filter_map(|f| Some((pad_item(f.pin), f.estimate?))).collect();
        AnalysisResult {
            columns: COLUMNS
                .iter()
                .map(|&(name, unit)| if unit.is_empty() { Column::new(name) } else { Column::with_unit(name, unit) })
                .collect(),
            rows: found.into_iter().map(|f| f.row).collect(),
            overlay: Some(Overlay::new("nH", values)),
            ..AnalysisResult::default()
        }
    }
}
