//! Extended nets (T1.075): a signal path made of nets joined by two-pin series passives, such as
//! a driver net, a series resistor and a receiver net. Derived from the netlist by a reference
//! pattern the user chooses, or defined explicitly by net names (an explicit definition
//! overrides derivation for the nets it names).
//!
//! Derivation rules:
//! * only footprints with exactly two pads, both on different nets, whose reference matches the
//!   pattern are series elements; a component with more pins, or with both pads on one net, is
//!   never one;
//! * a net is a path node (interior) when its only pads are the two pins of series elements;
//!   a path runs through interior nets only, so a net with other connections ends the path;
//! * nets are visited in ascending id order and each net joins at most one extended net, so the
//!   result does not depend on hash order or thread count.

use std::collections::{BTreeSet, HashMap};

use ticad_model::netclass::pattern_matches;
use ticad_model::{Board, NetId};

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

impl XNets {
    /// Derives the extended nets. `series` selects the series elements (`None` derives nothing:
    /// only explicit definitions apply). Errors when an explicit definition names an unknown
    /// net, or a net that another explicit definition already names.
    pub fn derive(b: &Board, series: Option<&SeriesRule>, explicit: &[ExplicitXNet]) -> Result<XNets, String> {
        let n = b.nets.len();
        let selector = series.cloned().unwrap_or_else(|| SeriesRule::new("*"));
        let edges = series_edges(b, &selector);

        // Adjacency and pin counts over the series elements only.
        let mut adj: Vec<Vec<(NetId, usize)>> = vec![Vec::new(); n];
        for &(a, c, fp) in &edges {
            adj[a.0 as usize].push((c, fp));
            adj[c.0 as usize].push((a, fp));
        }
        for list in &mut adj {
            list.sort();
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

        if series.is_some() {
            for start in 0..n {
                if owner[start].is_some() || adj[start].is_empty() {
                    continue;
                }
                // Breadth-first walk: the start net always expands; other nets only when interior.
                let mut members = BTreeSet::from([start as u32]);
                let mut queue = vec![start];
                while let Some(cur) = queue.pop() {
                    if cur != start && !interior(cur) {
                        continue;
                    }
                    for &(m, _) in &adj[cur] {
                        let mi = m.0 as usize;
                        if owner[mi].is_none() && members.insert(m.0) {
                            queue.push(mi);
                        }
                    }
                }
                if members.len() < 2 {
                    continue;
                }
                let g = out.nets.len();
                let ids: Vec<NetId> = members.iter().map(|&m| NetId(m)).collect();
                for id in &ids {
                    owner[id.0 as usize] = Some(g);
                }
                let series_here = edges
                    .iter()
                    .filter(|(a, c, _)| owner[a.0 as usize] == Some(g) && owner[c.0 as usize] == Some(g))
                    .map(|e| e.2)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let name = b.net_name(ids[0]).to_owned();
                out.nets.push(ExtendedNet { name, nets: ids, series: series_here, explicit: false });
            }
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

/// Two-pin footprints selected by `selector` whose pads sit on two different nets, as
/// `(net, net, footprint index)`, in footprint order.
fn series_edges(b: &Board, selector: &SeriesRule) -> Vec<(NetId, NetId, usize)> {
    let mut out = Vec::new();
    for (i, f) in b.footprints.iter().enumerate() {
        if f.pads.len() != 2 || !pattern_matches(&selector.pattern, &f.reference) {
            continue;
        }
        let (a, c) = (f.pads[0].net, f.pads[1].net);
        if a == NetId::NONE || c == NetId::NONE || a == c {
            continue;
        }
        out.push((a, c, i));
    }
    out
}
