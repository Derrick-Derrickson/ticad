//! Extended nets and pin-pair paths through series parts (REQ_RTE_073, REQ_RUL_037,
//! ARCH_SIG_001, ARCH_RULE_001).
//!
//! An extended net is a signal path made of nets joined by two-pin series parts: a driver net, a
//! series resistor or coupling capacitor, and a receiver net. The nets come from the stage 1
//! definitions in `ticad_rules::xnet` (explicit definitions, which win) and, automatically, from
//! every two-pin component whose component class the board marks as series (or whose reference
//! matches the series pattern).
//!
//! A part is never a series part when either pad sits on a power net: a pull-up, a pull-down, a
//! decoupling capacitor and a bleed resistor all end on one, and treating them as series would
//! join a signal to its supply. A net is a power net when a pad on it is a power pin
//! (`power_in`, `power_out`), when a copper zone is poured on it, when its net class is `Power`,
//! or when its name is a ground or supply name (`GND`, `VCC`, `VDD`, `+3V3`, ...).
//!
//! Derivation never guesses. A series part that shares a net with another path (a fan-out, two
//! parts in parallel) is left out of the automatic extended nets and listed in
//! [`ExtNetMetrics::ambiguities`]; an explicit extended net with two routes between a pin pair
//! answers [`ExtPathError::Ambiguous`]. A derived extended net is named after its member with the
//! smallest name, so names do not depend on net numbering.
//!
//! [`ExtNetMetrics::path`] walks the copper of the source net with [`NetMetrics::path`], crosses
//! each series part (adding the part's own length and delay when the configuration gives them)
//! and continues on the next net. Everything is integer nanometres and femtoseconds, summed per
//! leg, so the order of the legs cannot change a total.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ticad_core::Snapshot;
use ticad_model::netclass::{effective, pattern_matches};
use ticad_model::{Board, Footprint, NetId, Nm};
use ticad_rules::xnet::{series_edges, ExplicitXNet, SeriesRule, XNets};
use ticad_rules::Resolver;

use crate::delay::Fs;
use crate::metrics::{MetricsCache, NetMetrics, PinId};
use crate::package::{package_velocity, Package};

/// Length and delay of a series part itself (its body, the path through the component). Where
/// only a length is given the delay follows from the board's package velocity, as for a pad's
/// package term; where only a delay is given the length is zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeriesPart {
    pub length: Option<Nm>,
    pub delay_fs: Option<Fs>,
}

/// What makes an extended net: the series marking and the explicit definitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtNetConfig {
    /// Component classes marked as series (`Footprint::component_class`).
    pub series_classes: Vec<String>,
    /// A reference pattern that also marks series parts (as in the stage 1 derivation).
    pub series_rule: Option<SeriesRule>,
    /// Explicit extended nets; they override derivation for the nets they name.
    pub explicit: Vec<ExplicitXNet>,
    /// Own length and delay of series parts, by reference designator.
    pub parts: BTreeMap<String, SeriesPart>,
}

/// A series part that no extended net uses because its path is not unique.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ambiguity {
    /// Footprint index of the part.
    pub component: usize,
    pub reference: String,
    /// The two nets the part joins, in pad order.
    pub nets: (NetId, NetId),
}

/// The measured path between two pins through series parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtPath {
    /// Copper length of every leg, in nanometres.
    pub copper: Nm,
    /// Package (pad-to-die) terms of the pads at the ends of the legs.
    pub package: Package,
    /// The series parts' own length and delay.
    pub parts: Package,
    /// Footprint indices of the series parts crossed, in order from the source.
    pub crossed: Vec<usize>,
    /// The nets walked, in order from the source (one more than the parts crossed).
    pub nets: Vec<NetId>,
}

impl ExtPath {
    /// Length from source to destination: copper, pad packages and series parts.
    pub fn length(&self) -> Nm {
        self.copper + self.package.length + self.parts.length
    }

    /// Delay that is known per path: the series parts' and the pad packages'. The routed copper
    /// delay is not tracked per path (see [`NetMetrics::path_package_delay_fs`]).
    pub fn fixed_delay_fs(&self) -> Fs {
        self.package.delay_fs + self.parts.delay_fs
    }
}

/// Why no path was measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtPathError {
    /// A pin is not on a net of any extended net, or does not exist.
    NotOnExtendedNet(PinId),
    /// The two pins are on different extended nets.
    DifferentExtendedNets,
    /// No chain of series parts joins the two pins' nets.
    NoSeriesRoute,
    /// More than one chain of series parts joins them; the references of two of the chains.
    Ambiguous(Vec<Vec<String>>),
    /// A leg has no copper path between its two pins (it is unrouted).
    Unrouted { net: NetId, from: PinId, to: PinId },
}

impl fmt::Display for ExtPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExtPathError::NotOnExtendedNet(p) => write!(f, "pin {}.{} is not on an extended net", p.fp, p.pad),
            ExtPathError::DifferentExtendedNets => write!(f, "the pins are on different extended nets"),
            ExtPathError::NoSeriesRoute => write!(f, "no series parts join the pins"),
            ExtPathError::Ambiguous(routes) => write!(f, "ambiguous: {} routes join the pins ({routes:?})", routes.len()),
            ExtPathError::Unrouted { net, .. } => write!(f, "net {} is not routed between the pins", net.0),
        }
    }
}

impl std::error::Error for ExtPathError {}

/// The extended nets of a board with the metrics of their member nets.
#[derive(Clone, Debug, Default)]
pub struct ExtNetMetrics {
    xnets: XNets,
    ambiguities: Vec<Ambiguity>,
    nets: BTreeMap<NetId, NetMetrics>,
    /// Pin to net, for the pads on member nets.
    pin_net: BTreeMap<PinId, NetId>,
    /// Series parts of the extended nets: footprint index to (pin pair, own term).
    parts: BTreeMap<usize, ([PinId; 2], Package)>,
    refs: BTreeMap<usize, String>,
}

/// True when `net` carries a supply or ground: a series part never joins one.
pub fn is_power_net(b: &Board, net: NetId) -> bool {
    if net == NetId::NONE {
        return false;
    }
    let pin_power = b.footprints.iter().flat_map(|f| f.pads.iter()).any(|p| {
        p.net == net && matches!(p.pin_type.as_deref(), Some("power_in" | "power_out"))
    });
    if pin_power || b.zones.iter().any(|z| z.net == net && z.keepout.is_none()) {
        return true;
    }
    if effective(b, net).is_some_and(|e| e.name.eq_ignore_ascii_case("power")) {
        return true;
    }
    power_name(b.net_name(net))
}

/// Ground and supply names, ignoring a sheet path prefix and case.
fn power_name(name: &str) -> bool {
    let last = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    let n = last.trim_start_matches(['+', '-']);
    const PREFIXES: [&str; 12] =
        ["GND", "AGND", "DGND", "PGND", "VSS", "VDD", "VCC", "VEE", "VBUS", "VBAT", "VREF", "VIN"];
    if PREFIXES.iter().any(|p| n.starts_with(p)) {
        return true;
    }
    // Voltage names: 5V, 3V3, 3.3V, 12V, 1V8.
    let mut chars = n.chars().peekable();
    let mut digits = 0;
    while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
        chars.next();
        digits += 1;
    }
    if digits > 0 && chars.peek() == Some(&'.') {
        chars.next();
        while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
            chars.next();
        }
    }
    digits > 0 && chars.next() == Some('V') && chars.all(|c| c.is_ascii_digit())
}

impl ExtNetConfig {
    /// Whether footprint `f` is a series part by marking: its class is in the series classes or
    /// its reference matches the pattern, and neither pad is on a power net.
    fn is_series(&self, b: &Board, f: &Footprint) -> bool {
        let marked = f.component_class.iter().any(|c| self.series_classes.iter().any(|s| s == c))
            || self.series_rule.as_ref().is_some_and(|r| pattern_matches(&r.pattern, &f.reference));
        marked && !f.pads.iter().any(|p| is_power_net(b, p.net))
    }
}

impl ExtNetMetrics {
    /// Builds the extended nets of `snapshot` and measures their member nets. Errors where an
    /// explicit definition names an unknown net or a net another definition already names.
    pub fn of(snapshot: &Snapshot, cfg: &ExtNetConfig) -> Result<ExtNetMetrics, String> {
        Self::build(&snapshot.board, cfg, |net| NetMetrics::of(snapshot, net))
    }

    /// As [`ExtNetMetrics::of`], taking member net metrics from `cache` where it has them.
    pub fn from_cache(snapshot: &Snapshot, cache: &MetricsCache, cfg: &ExtNetConfig) -> Result<ExtNetMetrics, String> {
        Self::build(&snapshot.board, cfg, |net| match cache.get(net) {
            Some(m) => m.clone(),
            None => NetMetrics::of(snapshot, net),
        })
    }

    fn build(board: &Board, cfg: &ExtNetConfig, mut measure: impl FnMut(NetId) -> NetMetrics) -> Result<ExtNetMetrics, String> {
        let select = |b: &Board, f: &Footprint| cfg.is_series(b, f);
        let xnets = XNets::derive_by(board, &select, &cfg.explicit)?;

        let used: BTreeSet<usize> = xnets.nets.iter().flat_map(|x| x.series.iter().copied()).collect();
        let ambiguities = series_edges(board, &select)
            .into_iter()
            .filter(|(_, _, fp)| !used.contains(fp))
            .map(|(a, c, fp)| Ambiguity { component: fp, reference: board.footprints[fp].reference.clone(), nets: (a, c) })
            .collect();

        let mut out = ExtNetMetrics { xnets, ambiguities, ..Default::default() };
        for x in &out.xnets.nets {
            for &net in &x.nets {
                out.nets.insert(net, measure(net));
            }
        }
        for (fi, f) in board.footprints.iter().enumerate() {
            for (pi, p) in f.pads.iter().enumerate() {
                if out.nets.contains_key(&p.net) {
                    out.pin_net.insert(PinId::new(fi, pi), p.net);
                }
            }
        }
        let velocity = package_velocity(&board.stack);
        for x in &out.xnets.nets {
            for &fi in &x.series {
                let f = &board.footprints[fi];
                let own = cfg.parts.get(&f.reference).copied().unwrap_or_default();
                let length = own.length.unwrap_or(0);
                let delay_fs = match (own.delay_fs, own.length) {
                    (Some(d), _) => d,
                    (None, Some(len)) => velocity.delay_fs(len),
                    (None, None) => 0,
                };
                out.parts.insert(fi, ([PinId::new(fi, 0), PinId::new(fi, 1)], Package { length, delay_fs }));
                out.refs.insert(fi, f.reference.clone());
            }
        }
        Ok(out)
    }

    /// The extended nets, for the resolver or a listing.
    pub fn xnets(&self) -> &XNets {
        &self.xnets
    }

    /// Series parts left out because their path is not unique, ascending by footprint index.
    pub fn ambiguities(&self) -> &[Ambiguity] {
        &self.ambiguities
    }

    /// Metrics of a member net.
    pub fn net(&self, net: NetId) -> Option<&NetMetrics> {
        self.nets.get(&net)
    }

    /// Makes the extended nets a scope of `resolver`: a length, delay or topology rule written on
    /// one member net then applies from source to destination (`Resolver::value_extended`).
    pub fn install(&self, resolver: &mut Resolver) {
        resolver.set_extended_nets(self.xnets.clone());
    }

    /// The path from `source` to `dest` through series parts: net A's copper from the source to
    /// the part, the part (its own length and delay if set), net B's copper onward, and so on to
    /// the destination. Two pins on one net give that net's copper path.
    pub fn path(&self, source: PinId, dest: PinId) -> Result<ExtPath, ExtPathError> {
        let &sn = self.pin_net.get(&source).ok_or(ExtPathError::NotOnExtendedNet(source))?;
        let &dn = self.pin_net.get(&dest).ok_or(ExtPathError::NotOnExtendedNet(dest))?;
        let x = self.xnets.of_net(sn).ok_or(ExtPathError::NotOnExtendedNet(source))?;
        if self.xnets.of_net(dn) != Some(x) {
            return Err(ExtPathError::DifferentExtendedNets);
        }
        let route = if sn == dn { Vec::new() } else { self.route(&x.series, sn, dn)? };

        let mut out = ExtPath {
            copper: 0,
            package: Package::default(),
            parts: Package::default(),
            crossed: Vec::new(),
            nets: vec![sn],
        };
        let (mut pin, mut net) = (source, sn);
        for fi in route {
            let (pins, own) = self.parts[&fi];
            let (enter, exit) = if self.pin_net[&pins[0]] == net { (pins[0], pins[1]) } else { (pins[1], pins[0]) };
            self.leg(&mut out, net, pin, enter)?;
            out.parts = out.parts + own;
            out.crossed.push(fi);
            pin = exit;
            net = self.pin_net[&exit];
            out.nets.push(net);
        }
        self.leg(&mut out, net, pin, dest)?;
        Ok(out)
    }

    /// Adds the copper and package terms of one leg on `net`.
    fn leg(&self, out: &mut ExtPath, net: NetId, from: PinId, to: PinId) -> Result<(), ExtPathError> {
        let m = &self.nets[&net];
        let unrouted = ExtPathError::Unrouted { net, from, to };
        out.copper += m.path(from, to).ok_or(unrouted.clone())?;
        out.package = out.package + m.path_package(from, to).ok_or(unrouted)?;
        Ok(())
    }

    /// The one chain of `series` parts that joins net `from` to net `to`, as footprint indices.
    fn route(&self, series: &[usize], from: NetId, to: NetId) -> Result<Vec<usize>, ExtPathError> {
        let mut found: Vec<Vec<usize>> = Vec::new();
        let mut chain = Vec::new();
        let mut seen = BTreeSet::from([from]);
        self.walk(series, from, to, &mut chain, &mut seen, &mut found);
        match found.len() {
            0 => Err(ExtPathError::NoSeriesRoute),
            1 => Ok(found.remove(0)),
            _ => Err(ExtPathError::Ambiguous(
                found.iter().map(|r| r.iter().map(|fi| self.refs[fi].clone()).collect()).collect(),
            )),
        }
    }

    /// Depth-first over simple chains, stopping at two found: two are enough to be ambiguous.
    fn walk(
        &self,
        series: &[usize],
        at: NetId,
        to: NetId,
        chain: &mut Vec<usize>,
        seen: &mut BTreeSet<NetId>,
        found: &mut Vec<Vec<usize>>,
    ) {
        if at == to {
            found.push(chain.clone());
            return;
        }
        for &fi in series {
            if found.len() > 1 {
                return;
            }
            let (pins, _) = &self.parts[&fi];
            let (a, c) = (self.pin_net[&pins[0]], self.pin_net[&pins[1]]);
            let next = if a == at {
                c
            } else if c == at {
                a
            } else {
                continue;
            };
            if !seen.insert(next) {
                continue;
            }
            chain.push(fi);
            self.walk(series, next, to, chain, seen, found);
            chain.pop();
            seen.remove(&next);
        }
    }
}
