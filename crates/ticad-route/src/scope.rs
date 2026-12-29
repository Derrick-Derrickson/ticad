//! Autorouting scopes (REQ_RTE_153) and routing selected connections (REQ_RTE_027): which of the
//! missing connections the finishing router attempts, and in which order.
//!
//! The `all`, `net` and `class` scopes follow the ratsnest as it changes. The `connection`,
//! `component`, `area` and `selection` scopes fix their ratsnest lines when routing starts, each
//! as a pair of items to join, so that later routes do not widen what was asked for.

use std::collections::{HashMap, HashSet};
use ticad_conn::{Connectivity, RatsnestEdge};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;
use ticad_rules::stored::StoredRule;

/// What an autorouting run may route.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum RouteScope {
    #[default]
    All,
    /// The connections of one net, by name.
    Net(String),
    /// The connections of the nets of one net class, by name.
    NetClass(String),
    /// One connection, "REF.PAD-REF.PAD".
    Connection(String),
    /// The ratsnest lines that end at the pads of one footprint, by reference.
    Component(String),
    /// The ratsnest lines with both ends inside the rectangle.
    Area(Rect),
    /// Pads ("REF.PAD" or a pad UUID), footprints (UUID) and ratsnest lines ("REF.PAD-REF.PAD"),
    /// routed one item after another in this order.
    Selection(Vec<String>),
}

impl RouteScope {
    /// Read `all`, `net:NAME`, `class:NAME`, `connection:A.1-B.2`, `component:REF`,
    /// `area:X0,Y0,X1,Y1` (mm) or `selection`, which stands for the items of `selection`.
    pub fn parse(s: &str, selection: &[String]) -> Result<RouteScope, String> {
        let s = s.trim();
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let need = |what: &str| if arg.is_empty() { Err(format!("scope {kind} needs {what}: scope={kind}:{what}")) } else { Ok(arg.to_owned()) };
        match kind {
            "all" if arg.is_empty() => Ok(RouteScope::All),
            "net" => Ok(RouteScope::Net(need("NAME")?)),
            "class" | "netclass" => Ok(RouteScope::NetClass(need("NAME")?)),
            "connection" => Ok(RouteScope::Connection(need("A.1-B.2")?)),
            "component" => Ok(RouteScope::Component(need("REF")?)),
            "area" => {
                let v: Vec<f64> = arg.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if v.len() != 4 || arg.split(',').count() != 4 || v.iter().any(|x| !x.is_finite()) {
                    return Err("scope area needs four numbers in mm: scope=area:X0,Y0,X1,Y1".into());
                }
                Ok(RouteScope::Area(Rect::from_points(Point::mm(v[0], v[1]), Point::mm(v[2], v[3]))))
            }
            "selection" if arg.is_empty() => Ok(RouteScope::Selection(selection.to_vec())),
            _ => Err(format!("unknown scope '{s}': use all, net:NAME, class:NAME, connection:A.1-B.2, component:REF, area:X0,Y0,X1,Y1 or selection")),
        }
    }

    /// Say why `b` cannot take this scope (an unknown net, class, component, pad or line).
    pub fn check(&self, b: &Board) -> Result<(), String> {
        resolve(b, self, &[]).map(|_| ())
    }
}

/// A scope bound to a board.
pub(crate) enum Targets {
    All,
    Nets(HashSet<NetId>),
    /// Item pairs to join, in routing order.
    Lines(Vec<Line>),
}

#[derive(Clone, Copy)]
pub(crate) struct Line {
    net: NetId,
    a: (ItemRef, Point),
    b: (ItemRef, Point),
}

/// The connectivity of a board, looked up by item. Pad indices do not change while routing.
pub(crate) struct Clusters {
    conn: Connectivity,
    of: HashMap<ItemRef, u32>,
    pads: HashMap<u32, Vec<ItemRef>>,
}

impl Clusters {
    pub(crate) fn new(b: &Board) -> Clusters {
        let idx = CopperIndex::build(b);
        let conn = ticad_conn::compute(b, &idx);
        let mut of = HashMap::new();
        let mut pads: HashMap<u32, Vec<ItemRef>> = HashMap::new();
        for (i, it) in idx.items.iter().enumerate().filter(|(_, it)| !it.hole_only) {
            let c = conn.cluster[i];
            of.insert(it.item, c);
            if matches!(it.item, ItemRef::Pad { .. }) {
                pads.entry(c).or_default().push(it.item);
            }
        }
        Clusters { conn, of, pads }
    }

    fn of(&self, item: ItemRef) -> Option<u32> {
        self.of.get(&item).copied()
    }

    fn joined(&self, a: ItemRef, b: ItemRef) -> bool {
        self.of(a).is_some() && self.of(a) == self.of(b)
    }

    /// The pads connected to `item` (itself included).
    fn pads(&self, item: ItemRef) -> &[ItemRef] {
        self.of(item).and_then(|c| self.pads.get(&c)).map_or(&[], Vec::as_slice)
    }

    /// Would joining `a` and `b` here restore a connection that `before` had?
    pub(crate) fn restores(&self, before: &Clusters, a: ItemRef, b: ItemRef) -> bool {
        let there: HashSet<u32> = self.pads(a).iter().filter_map(|&p| before.of(p)).collect();
        self.pads(b).iter().filter_map(|&p| before.of(p)).any(|c| there.contains(&c))
    }

    /// Is every pair of pads joined in `before` still joined here?
    pub(crate) fn keeps(&self, before: &Clusters) -> bool {
        before.pads.values().all(|p| p.iter().all(|&x| self.joined(p[0], x)))
    }
}

/// `b` without its tracks and vias that reach no pad. The ratsnest also runs through such stray
/// copper, and a scoped line has to join pads.
fn pad_clusters(b: &Board) -> Clusters {
    let c = Clusters::new(b);
    let tracks: HashSet<&str> = b.tracks.iter().enumerate().filter(|&(i, _)| c.pads(ItemRef::Track(i as u32)).is_empty()).map(|(_, t)| t.uuid.as_str()).collect();
    let vias: HashSet<&str> = b.vias.iter().enumerate().filter(|&(i, _)| c.pads(ItemRef::Via(i as u32)).is_empty()).map(|(_, v)| v.uuid.as_str()).collect();
    if tracks.is_empty() && vias.is_empty() {
        return c;
    }
    let mut pruned = b.clone();
    pruned.tracks.retain(|t| !tracks.contains(t.uuid.as_str()));
    pruned.vias.retain(|v| !vias.contains(v.uuid.as_str()));
    Clusters::new(&pruned)
}

/// Does the ratsnest end `item` belong to the set of pads: one of them, or bare copper whose
/// connected pads are all in the set?
fn ends_at(c: &Clusters, item: ItemRef, set: &HashSet<ItemRef>) -> bool {
    match item {
        ItemRef::Pad { .. } => set.contains(&item),
        _ => !c.pads(item).is_empty() && c.pads(item).iter().all(|p| set.contains(p)),
    }
}

/// The line of a ratsnest edge, with each end that is not a pad replaced by a pad it connects to
/// (rip-up renumbers tracks and vias).
fn line_of(c: &Clusters, e: &RatsnestEdge) -> Option<Line> {
    let end = |item: ItemRef, at: Point| match item {
        ItemRef::Pad { .. } => Some((item, at)),
        _ => c.pads(item).iter().min_by_key(|p| pad_index(**p)).map(|&p| (p, at)),
    };
    Some(Line { net: e.net, a: end(e.a_item, e.a)?, b: end(e.b_item, e.b)? })
}

fn pad_index(p: ItemRef) -> (u32, u32) {
    match p {
        ItemRef::Pad { fp, pad } => (fp, pad),
        _ => (u32::MAX, u32::MAX),
    }
}

fn pad_item(b: &Board, fp: usize, pad: usize) -> (ItemRef, NetId, Point) {
    let p = &b.footprints[fp].pads[pad];
    (ItemRef::Pad { fp: fp as u32, pad: pad as u32 }, p.net, p.pos)
}

/// The pads a selection token names: a pad UUID, "REF.PAD" or a footprint UUID.
fn pads_named(b: &Board, token: &str) -> Vec<(usize, usize)> {
    if token.is_empty() {
        return Vec::new();
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        if f.uuid == token {
            return (0..f.pads.len()).map(|pi| (fi, pi)).collect();
        }
        if let Some(pi) = f.pads.iter().position(|p| p.uuid == token) {
            return vec![(fi, pi)];
        }
    }
    let all = b.find_pads(token);
    if all.is_empty() { b.find_pad(token).into_iter().collect() } else { all }
}

/// The pad with the UUID `uuid`.
pub(crate) fn pad_by_uuid(b: &Board, uuid: &str) -> Option<(usize, usize)> {
    if uuid.is_empty() {
        return None;
    }
    b.footprints.iter().enumerate().find_map(|(fi, f)| Some((fi, f.pads.iter().position(|p| p.uuid == uuid)?)))
}

/// A ratsnest line written "REF.PAD-REF.PAD", or with a pad UUID for either end. References, pad
/// numbers and UUIDs may hold "-", so every split point is tried.
fn line_named(b: &Board, token: &str) -> Option<Result<Line, String>> {
    let pad = |spec: &str| b.find_pad(spec).or_else(|| pad_by_uuid(b, spec));
    let (p, q) = token.match_indices('-').find_map(|(i, _)| Some((pad(&token[..i])?, pad(&token[i + 1..])?)))?;
    let ((a, na, pa), (z, nz, pz)) = (pad_item(b, p.0, p.1), pad_item(b, q.0, q.1));
    Some(if na != nz || na.is_none() {
        Err(format!("'{token}' is not a connection: its pads are not on one net"))
    } else {
        Ok(Line { net: na, a: (a, pa), b: (z, pz) })
    })
}

/// The pad at the far end of the ratsnest line of `from`'s cluster whose other end is nearest
/// `to`.
pub(crate) fn far_pad(b: &Board, from: ItemRef, to: Point) -> Option<ItemRef> {
    let c = pad_clusters(b);
    let own = Some(c.of(from)?);
    c.conn
        .ratsnest
        .iter()
        .filter_map(|e| {
            let from_a = c.of(e.a_item) == own;
            if !from_a && c.of(e.b_item) != own {
                return None;
            }
            let line = line_of(&c, e)?;
            Some(if from_a { (e.b.dist(to), line.b.0) } else { (e.a.dist(to), line.a.0) })
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, pad)| pad)
}

/// Bind `scope` to `b` (zones filled): an error names what the board does not have. `rules` orders
/// the lines of one group by routing priority, then length.
pub(crate) fn resolve(b: &Board, scope: &RouteScope, rules: &[StoredRule]) -> Result<Targets, String> {
    let nets = || (0..b.nets.len() as u32).map(NetId).filter(|n| !n.is_none());
    match scope {
        RouteScope::All => Ok(Targets::All),
        RouteScope::Net(name) => {
            let n: HashSet<NetId> = nets().filter(|&n| b.net_name(n) == name).collect();
            if n.is_empty() { Err(format!("no net '{name}'")) } else { Ok(Targets::Nets(n)) }
        }
        RouteScope::NetClass(name) => {
            let classes = b.rules.netclasses();
            let default = name == "Default";
            if !default && !classes.iter().any(|c| &c.name == name) {
                return Err(format!("no net class '{name}'"));
            }
            // Every net of a board also falls back on Default, so only its best class counts there.
            let member = |n: NetId| match default {
                true => b.netclass_for(n).is_none_or(|c| c.name == "Default"),
                false => ticad_model::netclass::classes_of_net(b, n).iter().any(|&i| &classes[i].name == name),
            };
            Ok(Targets::Nets(nets().filter(|&n| member(n)).collect()))
        }
        RouteScope::Connection(token) => match line_named(b, token) {
            Some(l) => Ok(Targets::Lines(vec![l?])),
            None => Err(format!("no connection '{token}': write it REF.PAD-REF.PAD")),
        },
        RouteScope::Component(reference) => {
            if !b.footprints.iter().any(|f| &f.reference == reference) {
                return Err(format!("no component '{reference}'"));
            }
            let set: HashSet<ItemRef> = b
                .footprints
                .iter()
                .enumerate()
                .filter(|(_, f)| &f.reference == reference)
                .flat_map(|(fi, f)| (0..f.pads.len()).map(move |pi| ItemRef::Pad { fp: fi as u32, pad: pi as u32 }))
                .collect();
            let c = pad_clusters(b);
            Ok(Targets::Lines(lines_where(b, &c, rules, |e| ends_at(&c, e.a_item, &set) || ends_at(&c, e.b_item, &set))))
        }
        RouteScope::Area(r) => {
            let inside = |p: Point| p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y;
            let c = pad_clusters(b);
            Ok(Targets::Lines(lines_where(b, &c, rules, |e| inside(e.a) && inside(e.b))))
        }
        RouteScope::Selection(items) => {
            if items.is_empty() {
                return Err("nothing is selected: select pads, or name pads and ratsnest lines".into());
            }
            let c = pad_clusters(b);
            let mut lines: Vec<Line> = Vec::new();
            for token in items {
                let pads = pads_named(b, token);
                let group = if pads.is_empty() {
                    match line_named(b, token) {
                        Some(l) => vec![l?],
                        None => return Err(format!("no pad or ratsnest line '{token}'")),
                    }
                } else {
                    let set: HashSet<ItemRef> = pads.iter().map(|&(f, p)| pad_item(b, f, p).0).collect();
                    lines_where(b, &c, rules, |e| ends_at(&c, e.a_item, &set) || ends_at(&c, e.b_item, &set))
                };
                for l in group {
                    let same = |o: &Line| (o.a.0, o.b.0) == (l.a.0, l.b.0) || (o.a.0, o.b.0) == (l.b.0, l.a.0);
                    if !lines.iter().any(same) {
                        lines.push(l);
                    }
                }
            }
            Ok(Targets::Lines(lines))
        }
    }
}

/// The ratsnest lines of `b` that pass `keep`, in routing order.
fn lines_where(b: &Board, c: &Clusters, rules: &[StoredRule], keep: impl Fn(&RatsnestEdge) -> bool) -> Vec<Line> {
    let mut edges: Vec<RatsnestEdge> = c.conn.ratsnest.iter().filter(|e| keep(e)).cloned().collect();
    crate::finish::order(&mut edges, b, rules);
    edges.iter().filter_map(|e| line_of(c, e)).collect()
}

/// The edge that joins the two sides of `l` on the board `c` describes: the ratsnest's own if it
/// has one (it may end on a stub), else one straight between the line's items. None when joined.
fn edge_of(c: &Clusters, l: &Line) -> Option<RatsnestEdge> {
    if c.joined(l.a.0, l.b.0) {
        return None;
    }
    let (p, q) = (c.of(l.a.0)?, c.of(l.b.0)?);
    let own = c.conn.ratsnest.iter().find(|e| {
        let ends = (c.of(e.a_item), c.of(e.b_item));
        ends == (Some(p), Some(q)) || ends == (Some(q), Some(p))
    });
    Some(own.cloned().unwrap_or_else(|| RatsnestEdge { net: l.net, a: l.a.1, b: l.b.1, a_item: l.a.0, b_item: l.b.0, length: l.a.1.dist(l.b.1) }))
}

impl Targets {
    pub(crate) fn is_all(&self) -> bool {
        matches!(self, Targets::All)
    }

    /// May a run over these targets rip up the copper of `net` (without `rip_outside`)?
    pub(crate) fn holds_net(&self, net: NetId) -> bool {
        match self {
            Targets::All => true,
            Targets::Nets(n) => n.contains(&net),
            Targets::Lines(l) => l.iter().any(|l| l.net == net),
        }
    }

    /// The missing connections in scope on `b`, in routing order.
    pub(crate) fn missing(&self, b: &Board, rules: &[StoredRule]) -> Vec<RatsnestEdge> {
        match self {
            Targets::All | Targets::Nets(_) => {
                let mut edges = ticad_conn::ratsnest(b);
                edges.retain(|e| self.holds_net(e.net));
                crate::finish::order(&mut edges, b, rules);
                edges
            }
            Targets::Lines(lines) => {
                let c = Clusters::new(b);
                lines.iter().filter_map(|l| edge_of(&c, l)).collect()
            }
        }
    }
}
