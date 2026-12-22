//! Extended nets (T1.075): a signal path made of nets joined by two-pin series passives, such as
//! a driver net, a series resistor and a receiver net. Derived from the netlist by a reference
//! pattern the user chooses, or defined explicitly by net names (an explicit definition
//! overrides derivation for the nets it names).
//!
//! Derivation rules:
//! * only footprints with exactly two pads, both on different nets, whose reference matches the
//!   pattern are series elements; a component with more pins, or with both pads on one net, is
//!   never one;
//! * a net is interior when its only pads are the two pins of series elements. A path is a chain
//!   of series elements joined through interior nets; its ends are the non-interior nets it
//!   touches;
//! * a non-interior net that several paths touch is shared (a fan-out or a pull-up to a power
//!   net). Every path through a shared net is dropped, so separate paths are never merged through
//!   it, and a path that touches a net named by an explicit definition is dropped as well;
//! * paths are found from edge order (footprint order), and a derived extended net is named after
//!   its member with the smallest name. The result therefore does not depend on how the nets were
//!   numbered.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ticad_model::netclass::pattern_matches;
use ticad_model::{Board, Footprint, NetId};

/// Which two-pin components are series elements, by reference designator (a glob or regular
/// expression over `Footprint::reference`, such as `R*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesRule {
    pub pattern: String,
}

impl SeriesRule {
    pub fn new(pattern: &str) -> SeriesRule {
        SeriesRule { pattern: pattern.to_owned() }
    }
}

/// An extended net the user defines by naming its member nets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplicitXNet {
    pub name: String,
    pub nets: Vec<String>,
}

/// One extended net: its member nets and the series components that join them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtendedNet {
    pub name: String,
    /// Member nets, ascending by id.
    pub nets: Vec<NetId>,
    /// Footprint indices of the series components joining members, ascending.
    pub series: Vec<usize>,
    /// True when the user defined this extended net instead of deriving it.
    pub explicit: bool,
}

/// All extended nets of a board, with the net-to-extended-net index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XNets {
    pub nets: Vec<ExtendedNet>,
    by_net: HashMap<NetId, usize>,
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

impl XNets {
    /// Derives the extended nets. `series` selects the series elements (`None` derives nothing:
    /// only explicit definitions apply). Errors when an explicit definition names an unknown
    /// net, or a net that another explicit definition already names.
    pub fn derive(b: &Board, series: Option<&SeriesRule>, explicit: &[ExplicitXNet]) -> Result<XNets, String> {
        match series {
            Some(rule) => XNets::derive_by(b, &|_, f| pattern_matches(&rule.pattern, &f.reference), explicit),
            None => XNets::derive_by(b, &|_, _| false, explicit),
        }
    }

    /// As [`XNets::derive`], with the series elements chosen by `is_series` instead of a
    /// reference pattern (T3.044: by component class, never across a power net). `is_series` is
    /// asked only about two-pad footprints whose pads sit on two different nets; everything else
    /// is refused before it is called.
    pub fn derive_by(
        b: &Board,
        is_series: &dyn Fn(&Board, &Footprint) -> bool,
        explicit: &[ExplicitXNet],
    ) -> Result<XNets, String> {
        let n = b.nets.len();
        // Series elements as (net, net, footprint index).
        let edges = series_edges(b, is_series);

        // Edge indices at each net, and pad counts over every footprint.
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (k, &(a, c, _)) in edges.iter().enumerate() {
            adj[a.0 as usize].push(k);
            adj[c.0 as usize].push(k);
        }
        let mut pins = vec![0usize; n];
        for f in &b.footprints {
            for p in &f.pads {
                if p.net != NetId::NONE {
                    pins[p.net.0 as usize] += 1;
                }
            }
        }
        let interior = |net: usize| pins[net] == 2 && adj[net].len() == 2;

        let mut out = XNets::default();
        // Explicit definitions first; their nets are then excluded from derivation.
        let mut owner: Vec<Option<usize>> = vec![None; n];
        for x in explicit {
            let mut ids = Vec::with_capacity(x.nets.len());
            for name in &x.nets {
                let id = b.net(name).ok_or_else(|| format!("extended net {}: unknown net {name}", x.name))?;
                ids.push(id);
            }
            ids.sort();
            ids.dedup();
            let g = out.nets.len();
            for id in &ids {
                if owner[id.0 as usize].is_some() {
                    return Err(format!("extended net {}: net {} is in another extended net", x.name, b.net_name(*id)));
                }
                owner[id.0 as usize] = Some(g);
            }
            let series_here = edges
                .iter()
                .filter(|(a, c, _)| owner[a.0 as usize] == Some(g) && owner[c.0 as usize] == Some(g))
                .map(|e| e.2)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            out.nets.push(ExtendedNet { name: x.name.clone(), nets: ids, series: series_here, explicit: true });
        }

        // Paths: series elements joined at interior nets, grouped by union-find over edge indices.
        let mut parent: Vec<usize> = (0..edges.len()).collect();
        for (net, edges_at) in adj.iter().enumerate().take(n) {
            if interior(net) {
                let r1 = find(&mut parent, edges_at[0]);
                let r2 = find(&mut parent, edges_at[1]);
                parent[r1.max(r2)] = r1.min(r2);
            }
        }
        // Each path: its edge indices and its nets, keyed by the smallest edge index.
        let mut paths: BTreeMap<usize, (Vec<usize>, BTreeSet<u32>)> = BTreeMap::new();
        for (k, &(a, c, _)) in edges.iter().enumerate() {
            let root = find(&mut parent, k);
            let entry = paths.entry(root).or_default();
            entry.0.push(k);
            entry.1.insert(a.0);
            entry.1.insert(c.0);
        }

        // Number of paths touching each non-interior net.
        let mut touched: HashMap<u32, usize> = HashMap::new();
        for (_, nets) in paths.values() {
            for &m in nets {
                if !interior(m as usize) {
                    *touched.entry(m).or_default() += 1;
                }
            }
        }
        for (edge_ks, nets) in paths.values() {
            let kept = nets.iter().all(|&m| {
                let mi = m as usize;
                owner[mi].is_none() && (interior(mi) || touched[&m] == 1)
            });
            if !kept {
                continue;
            }
            let g = out.nets.len();
            let ids: Vec<NetId> = nets.iter().map(|&m| NetId(m)).collect();
            for id in &ids {
                owner[id.0 as usize] = Some(g);
            }
            let mut series_here: Vec<usize> = edge_ks.iter().map(|&k| edges[k].2).collect();
            series_here.sort();
            let name = ids.iter().map(|&id| b.net_name(id)).min().unwrap_or_default().to_owned();
            out.nets.push(ExtendedNet { name, nets: ids, series: series_here, explicit: false });
        }

        for (g, x) in out.nets.iter().enumerate() {
            for id in &x.nets {
                out.by_net.insert(*id, g);
            }
        }
        Ok(out)
    }

    /// The extended net a net belongs to, if any.
    pub fn of_net(&self, net: NetId) -> Option<&ExtendedNet> {
        self.by_net.get(&net).map(|&g| &self.nets[g])
    }
}

/// Two-pin footprints chosen by `is_series` whose pads sit on two different nets, as
/// `(net, net, footprint index)`, in footprint order.
pub fn series_edges(b: &Board, is_series: &dyn Fn(&Board, &Footprint) -> bool) -> Vec<(NetId, NetId, usize)> {
    let mut out = Vec::new();
    for (i, f) in b.footprints.iter().enumerate() {
        if f.pads.len() != 2 {
            continue;
        }
        let (a, c) = (f.pads[0].net, f.pads[1].net);
        if a == NetId::NONE || c == NetId::NONE || a == c || !is_series(b, f) {
            continue;
        }
        out.push((a, c, i));
    }
    out
}
