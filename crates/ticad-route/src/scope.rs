//! Autorouting scopes for the finishing router (T3.018, REQ_RTE_027, REQ_RTE_153).

use std::collections::{HashMap, HashSet};
use ticad_conn::{Connectivity, RatsnestEdge};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::netclass::classes_of_net;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::{Board, NetId, Point, Rect};

/// A selected object for [`RouteScope::Selection`], in selection order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectedTarget {
    /// A pad identified by its UUID.
    PadUuid(String),
    /// A pad identified by `"REF.NUMBER"`.
    PadSpec(String),
    /// A footprint identified by its UUID (matches connections with a pad on that footprint).
    FootprintUuid(String),
    /// A ratsnest line (connection) on `net` between `a` and `b`.
    Ratsnest { net: NetId, a: Point, b: Point },
}

/// Which unrouted connections the finishing router attempts.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum RouteScope {
    /// Every unrouted connection on the board.
    #[default]
    All,
    /// Unrouted connections of a single net (by net name).
    Net(String),
    /// Unrouted connections of nets belonging to a net class (by net class name).
    NetClass(String),
    /// A single connection between two endpoints (pad specs like `"U1.1"` or `"x,y"` mm).
    Connection { from: String, to: String },
    /// Unrouted connections with at least one endpoint on the named component (`reference`).
    Component(String),
    /// Unrouted connections whose endpoints both lie inside `Rect`.
    Area(Rect),
    /// Selected pads, footprints, or ratsnest lines, routed in selection order.
    Selection(Vec<SelectedTarget>),
}

impl RouteScope {
    /// Whether this scope is [`RouteScope::All`].
    pub fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }

    /// Parse a scope specification string such as `"all"`, `"net:GND"`, `"netclass:Power"`,
    /// `"connection:U1.1,R1.1"`, `"component:U1"`, `"area:10,10,50,50"`, or `"selection"`.
    pub fn parse(board: &Board, spec: &str, selection: &[String]) -> Result<Self, String> {
        let s = spec.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("all") {
            return Ok(Self::All);
        }
        if s.eq_ignore_ascii_case("selection") || s.eq_ignore_ascii_case("selected") {
            return Ok(Self::Selection(selection_targets(board, selection)?));
        }
        let (kind, val) = s
            .split_once(':')
            .or_else(|| s.split_once('='))
            .ok_or_else(|| {
                format!(
                    "invalid scope '{s}' (expected all, net:<name>, netclass:<name>, connection:<from>,<to>, component:<ref>, area:<x0,y0,x1,y1>, or selection)"
                )
            })?;
        let kind = kind.trim().to_ascii_lowercase();
        let val = val.trim();
        if val.is_empty() {
            return Err(format!("scope '{kind}' requires a value"));
        }
        match kind.as_str() {
            "net" => {
                if board.net(val).is_none() {
                    return Err(format!("unknown net '{val}'"));
                }
                Ok(Self::Net(val.to_owned()))
            }
            "netclass" | "class" => {
                if val != "Default" && !board.rules.netclasses().iter().any(|c| c.name == val) {
                    return Err(format!("unknown net class '{val}'"));
                }
                Ok(Self::NetClass(val.to_owned()))
            }
            "component" | "comp" => {
                if !board.footprints.iter().any(|f| f.reference == val) {
                    return Err(format!("unknown component '{val}'"));
                }
                Ok(Self::Component(val.to_owned()))
            }
            "connection" | "conn" => {
                let (from, to) = val
                    .split_once("->")
                    .or_else(|| val.split_once(','))
                    .ok_or_else(|| format!("connection scope '{val}' must be '<from>,<to>' or '<from>-><to>'"))?;
                Ok(Self::Connection {
                    from: from.trim().to_owned(),
                    to: to.trim().to_owned(),
                })
            }
            "area" => Ok(Self::Area(parse_area(val)?)),
            _ => Err(format!("unknown scope '{kind}'")),
        }
    }
}

/// Result of resolving selection strings into routable targets, plus any known non-routable
/// board items (tracks, vias, zones, graphics, etc.) that were skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedSelection {
    pub targets: Vec<SelectedTarget>,
    pub ignored: Vec<(String, &'static str)>,
}

/// Resolve raw selection strings (UUIDs, pad specs, or `"from->to"` ratsnest specs) into
/// [`SelectedTarget`] values, preserving selection order. Known non-routable board items
/// (such as tracks, vias, zones, or graphics) are ignored and recorded in
/// [`ResolvedSelection::ignored`]; unresolvable strings return an error.
pub fn resolve_selection_targets(board: &Board, items: &[String]) -> Result<ResolvedSelection, String> {
    if items.is_empty() {
        return Err("nothing selected: select pads or ratsnest lines first".into());
    }
    let mut targets = Vec::with_capacity(items.len());
    let mut ignored = Vec::new();
    for raw in items {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        if let Some((from, to)) = item.split_once("->") {
            let (net, a, b) = resolve_ratsnest_pair(board, from.trim(), to.trim())?;
            targets.push(SelectedTarget::Ratsnest { net, a, b });
            continue;
        }
        if board.footprints.iter().any(|f| f.pads.iter().any(|p| p.uuid == item)) {
            targets.push(SelectedTarget::PadUuid(item.to_owned()));
            continue;
        }
        if board.footprints.iter().any(|f| f.uuid == item) {
            targets.push(SelectedTarget::FootprintUuid(item.to_owned()));
            continue;
        }
        if board.find_pad(item).is_some() {
            targets.push(SelectedTarget::PadSpec(item.to_owned()));
            continue;
        }
        if let Some(kind) = non_routable_item_kind(board, item) {
            ignored.push((item.to_owned(), kind));
            continue;
        }
        return Err(format!(
            "unknown selection item '{item}': expected a pad, footprint, or 'FROM->TO' ratsnest line"
        ));
    }
    if targets.is_empty() {
        if !ignored.is_empty() {
            let kinds: Vec<&str> = ignored.iter().map(|(_, k)| *k).collect();
            return Err(format!(
                "selection contains no routable pads, footprints, or ratsnest lines (ignored: {})",
                kinds.join(", ")
            ));
        }
        return Err("selection contains no pads or ratsnest lines".into());
    }
    Ok(ResolvedSelection { targets, ignored })
}

/// Convert raw selection strings (UUIDs, pad specs, or `"from->to"` ratsnest specs) into
/// [`SelectedTarget`] values, preserving selection order.
pub fn selection_targets(board: &Board, items: &[String]) -> Result<Vec<SelectedTarget>, String> {
    resolve_selection_targets(board, items).map(|r| r.targets)
}

fn non_routable_item_kind(board: &Board, uuid: &str) -> Option<&'static str> {
    if board.tracks.by_uuid(uuid).is_some() {
        Some("track")
    } else if board.vias.by_uuid(uuid).is_some() {
        Some("via")
    } else if board.zones.by_uuid(uuid).is_some() {
        Some("zone")
    } else if board.graphics.by_uuid(uuid).is_some() {
        Some("graphic")
    } else if board.texts.by_uuid(uuid).is_some() {
        Some("text")
    } else if board.dimensions.by_uuid(uuid).is_some() {
        Some("dimension")
    } else if board.leaders.by_uuid(uuid).is_some() {
        Some("leader")
    } else if board.tables.by_uuid(uuid).is_some() {
        Some("table")
    } else if board.barcodes.by_uuid(uuid).is_some() {
        Some("barcode")
    } else if board.areas.by_uuid(uuid).is_some() {
        Some("area")
    } else if board.regions.by_uuid(uuid).is_some() {
        Some("region")
    } else if board.wire_bonds.by_uuid(uuid).is_some() {
        Some("wire_bond")
    } else if board.groups.by_uuid(uuid).is_some() {
        Some("group")
    } else if board.fab_notes.by_uuid(uuid).is_some() {
        Some("fab_note")
    } else {
        None
    }
}

fn resolve_ratsnest_pair(board: &Board, from: &str, to: &str) -> Result<(NetId, Point, Point), String> {
    let (fi1, pi1) = board
        .find_pad(from)
        .ok_or_else(|| format!("no pad '{from}'"))?;
    let (fi2, pi2) = board
        .find_pad(to)
        .ok_or_else(|| format!("no pad '{to}'"))?;
    let p1 = &board.footprints[fi1].pads[pi1];
    let p2 = &board.footprints[fi2].pads[pi2];
    if p1.net != p2.net || p1.net.is_none() {
        return Err(format!("pads '{from}' and '{to}' are not on the same named net"));
    }
    Ok((p1.net, p1.pos, p2.pos))
}

fn parse_area(val: &str) -> Result<Rect, String> {
    let parts: Vec<&str> = val.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        return Err(format!("area scope '{val}' must be 'x0,y0,x1,y1'"));
    }
    let mut coords = [0_i64; 4];
    for (i, part) in parts.iter().enumerate() {
        coords[i] = parse_length(part, LengthUnit::Mm)
            .map_err(|e| format!("invalid area coordinate '{part}': {e}"))?;
    }
    Ok(Rect::from_points(
        Point::new(coords[0], coords[1]),
        Point::new(coords[2], coords[3]),
    ))
}

struct ClusterLookup {
    clusters: HashMap<ItemRef, u32>,
}

impl ClusterLookup {
    fn for_scope(board: &Board, scope: &RouteScope) -> Option<Self> {
        let RouteScope::Selection(targets) = scope else { return None };
        if !targets.iter().any(|t| matches!(t, SelectedTarget::Ratsnest { .. })) {
            return None;
        }
        let idx = CopperIndex::build(board);
        let conn: Connectivity = ticad_conn::compute(board, &idx);
        let mut clusters = HashMap::with_capacity(idx.items.len());
        for (i, it) in idx.items.iter().enumerate() {
            clusters.insert(it.item, conn.cluster[i]);
        }
        Some(Self { clusters })
    }

    fn cluster_of_pad_at(&self, board: &Board, net: NetId, pt: Point) -> Option<u32> {
        for (fi, fp) in board.footprints.iter().enumerate() {
            for (pi, p) in fp.pads.iter().enumerate() {
                if p.net == net && p.pos == pt {
                    let r = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                    if let Some(&c) = self.clusters.get(&r) {
                        return Some(c);
                    }
                }
            }
        }
        None
    }
}

/// Filter and order `edges` according to `scope`.
///
/// For [`RouteScope::Selection`], matching edges are returned in selection order (preserving the
/// caller's sequence). For all other scopes, matching edges keep their incoming order.
pub(crate) fn filter_edges(board: &Board, edges: Vec<RatsnestEdge>, scope: &RouteScope) -> Vec<RatsnestEdge> {
    let lookup = ClusterLookup::for_scope(board, scope);
    match scope {
        RouteScope::All => edges,
        RouteScope::Selection(targets) => {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for target in targets {
                for edge in &edges {
                    if target_matches(board, edge, target, lookup.as_ref()) {
                        let k = (edge.net, edge.a, edge.b);
                        if seen.insert(k) {
                            out.push(edge.clone());
                        }
                    }
                }
            }
            out
        }
        _ => edges
            .into_iter()
            .filter(|e| edge_in_scope(board, e, scope, lookup.as_ref()))
            .collect(),
    }
}

/// Nets whose copper may be ripped up when `rip_outside` is `false` (`None` means all nets).
pub(crate) fn scope_nets(board: &Board, edges: &[RatsnestEdge], scope: &RouteScope) -> Option<HashSet<NetId>> {
    match scope {
        RouteScope::All => None,
        RouteScope::Net(name) => Some(
            board
                .nets
                .iter()
                .enumerate()
                .filter(|(_, n)| n.as_str() == name)
                .map(|(i, _)| NetId(i as u32))
                .collect(),
        ),
        RouteScope::NetClass(class_name) => Some(
            (0..board.nets.len())
                .map(|i| NetId(i as u32))
                .filter(|&net| !net.is_none() && net_in_class(board, net, class_name))
                .collect(),
        ),
        _ => {
            let lookup = ClusterLookup::for_scope(board, scope);
            Some(
                edges
                    .iter()
                    .filter(|e| edge_in_scope(board, e, scope, lookup.as_ref()))
                    .map(|e| e.net)
                    .collect(),
            )
        }
    }
}

fn net_in_class(board: &Board, net: NetId, class_name: &str) -> bool {
    let classes = classes_of_net(board, net);
    if classes.is_empty() {
        return class_name == "Default";
    }
    let table = board.rules.netclasses();
    classes.into_iter().any(|i| table[i].name == class_name)
}

fn edge_in_scope(board: &Board, edge: &RatsnestEdge, scope: &RouteScope, lookup: Option<&ClusterLookup>) -> bool {
    match scope {
        RouteScope::All => true,
        RouteScope::Net(name) => board.net_name(edge.net) == name,
        RouteScope::NetClass(class_name) => net_in_class(board, edge.net, class_name),
        RouteScope::Component(reference) => {
            item_on_component(board, edge.a_item, reference)
                || item_on_component(board, edge.b_item, reference)
        }
        RouteScope::Area(rect) => rect.contains(edge.a) && rect.contains(edge.b),
        RouteScope::Connection { from, to } => {
            (endpoint_matches(board, edge.a_item, edge.a, from)
                && endpoint_matches(board, edge.b_item, edge.b, to))
                || (endpoint_matches(board, edge.a_item, edge.a, to)
                    && endpoint_matches(board, edge.b_item, edge.b, from))
        }
        RouteScope::Selection(targets) => targets.iter().any(|t| target_matches(board, edge, t, lookup)),
    }
}

fn item_on_component(board: &Board, item: ItemRef, reference: &str) -> bool {
    match item {
        ItemRef::Pad { fp, .. } => board
            .footprints
            .nth(fp as usize)
            .is_some_and(|f| f.reference == reference),
        _ => false,
    }
}

fn endpoint_matches(board: &Board, item: ItemRef, pt: Point, spec: &str) -> bool {
    if let Some((fi, pi)) = board.find_pad(spec) {
        if item == (ItemRef::Pad { fp: fi as u32, pad: pi as u32 }) {
            return true;
        }
        if let Some(p) = board.footprints.nth(fi).and_then(|f| f.pads.get(pi)) {
            return pt == p.pos;
        }
    }
    if let Some((x_s, y_s)) = spec.split_once(',')
        && let (Ok(x), Ok(y)) = (
            parse_length(x_s.trim(), LengthUnit::Mm),
            parse_length(y_s.trim(), LengthUnit::Mm),
        )
    {
        return pt == Point::new(x, y);
    }
    false
}

fn target_matches(board: &Board, edge: &RatsnestEdge, target: &SelectedTarget, lookup: Option<&ClusterLookup>) -> bool {
    match target {
        SelectedTarget::PadUuid(uuid) => {
            pad_uuid_of(board, edge.a_item) == Some(uuid.as_str())
                || pad_uuid_of(board, edge.b_item) == Some(uuid.as_str())
        }
        SelectedTarget::PadSpec(spec) => {
            endpoint_matches(board, edge.a_item, edge.a, spec)
                || endpoint_matches(board, edge.b_item, edge.b, spec)
        }
        SelectedTarget::FootprintUuid(uuid) => {
            footprint_uuid_of(board, edge.a_item) == Some(uuid.as_str())
                || footprint_uuid_of(board, edge.b_item) == Some(uuid.as_str())
        }
        SelectedTarget::Ratsnest { net, a, b } => {
            if edge.net != *net {
                return false;
            }
            if (edge.a == *a && edge.b == *b) || (edge.a == *b && edge.b == *a) {
                return true;
            }
            if let Some(lu) = lookup
                && let (Some(ca), Some(cb), Some(&ea), Some(&eb)) = (
                    lu.cluster_of_pad_at(board, *net, *a),
                    lu.cluster_of_pad_at(board, *net, *b),
                    lu.clusters.get(&edge.a_item),
                    lu.clusters.get(&edge.b_item),
                )
            {
                return ca != cb && ((ea == ca && eb == cb) || (ea == cb && eb == ca));
            }
            false
        }
    }
}

fn pad_uuid_of(board: &Board, item: ItemRef) -> Option<&str> {
    match item {
        ItemRef::Pad { fp, pad } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .map(|p| p.uuid.as_str()),
        _ => None,
    }
}

fn footprint_uuid_of(board: &Board, item: ItemRef) -> Option<&str> {
    match item {
        ItemRef::Pad { fp, .. } => board
            .footprints
            .nth(fp as usize)
            .map(|f| f.uuid.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use ticad_model::{Footprint, LayerId, LayerSet, Pad, PadKind, PadShape};

    fn sample_board() -> Board {
        let mut board = Board::new();
        board.intern_net("GND");
        board.intern_net("SIG");
        let pad = Pad {
            number: "1".into(),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: Point::mm(10.0, 10.0),
            angle: 0.0,
            size: (600_000, 600_000),
            drill: None,
            layers: LayerSet::single(LayerId::F_CU),
            net: NetId(1),
            clearance: None,
            mask_margin: None,
            mask_paste: Default::default(),
            unused: Default::default(),
            padstack: Default::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: Default::default(),
            uuid: "pad-u1-1".into(),
        };
        let fp = Footprint {
            lib_id: "Test:P".into(),
            reference: "U1".into(),
            value: "P".into(),
            pos: Point::mm(10.0, 10.0),
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![pad],
            graphics: vec![],
            barcodes: vec![],
            mask_paste: Default::default(),
            zones: vec![],
            private_layers: vec![],
            net_tie_groups: vec![],
            jumper_groups: vec![],
            attrs: Default::default(),
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: vec![],
            component_class: vec![],
            heights: Default::default(),
            embed_orientation: None,
            overrides: Default::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: "fp-u1".into(),
        };
        board.footprints.push(fp);
        Arc::make_mut(&mut board.rules).netclasses_mut().push(ticad_model::NetClass {
            name: "Power".into(),
            clearance: None,
            track_width: None,
            via_diameter: None,
            via_drill: None,
            diff_pair_gap: None,
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: None,
            diff_pair_via_gap: None,
            priority: None,
            patterns: vec!["GND".into()],
        });
        board
    }

    #[test]
    fn parse_valid_scopes() {
        let b = sample_board();
        assert_eq!(RouteScope::parse(&b, "", &[]).unwrap(), RouteScope::All);
        assert_eq!(RouteScope::parse(&b, "all", &[]).unwrap(), RouteScope::All);
        assert_eq!(RouteScope::parse(&b, "net:GND", &[]).unwrap(), RouteScope::Net("GND".into()));
        assert_eq!(RouteScope::parse(&b, "net=SIG", &[]).unwrap(), RouteScope::Net("SIG".into()));
        assert_eq!(RouteScope::parse(&b, "netclass:Power", &[]).unwrap(), RouteScope::NetClass("Power".into()));
        assert_eq!(RouteScope::parse(&b, "class:Default", &[]).unwrap(), RouteScope::NetClass("Default".into()));
        assert_eq!(RouteScope::parse(&b, "component:U1", &[]).unwrap(), RouteScope::Component("U1".into()));
        assert_eq!(
            RouteScope::parse(&b, "connection:U1.1->R1.1", &[]).unwrap(),
            RouteScope::Connection { from: "U1.1".into(), to: "R1.1".into() }
        );
        assert_eq!(
            RouteScope::parse(&b, "area:5,5,25,15", &[]).unwrap(),
            RouteScope::Area(Rect::from_points(Point::mm(5.0, 5.0), Point::mm(25.0, 15.0)))
        );
        assert_eq!(
            RouteScope::parse(&b, "selection", &["U1.1".into()]).unwrap(),
            RouteScope::Selection(vec![SelectedTarget::PadSpec("U1.1".into())])
        );
    }

    #[test]
    fn parse_rejects_unknown_names_and_bad_syntax() {
        let b = sample_board();
        assert!(RouteScope::parse(&b, "net:NOPE", &[]).unwrap_err().contains("unknown net"));
        assert!(RouteScope::parse(&b, "netclass:NOPE", &[]).unwrap_err().contains("unknown net class"));
        assert!(RouteScope::parse(&b, "component:NOPE", &[]).unwrap_err().contains("unknown component"));
        assert!(RouteScope::parse(&b, "net:", &[]).is_err());
        assert!(RouteScope::parse(&b, "bogus", &[]).is_err());
        assert!(RouteScope::parse(&b, "bogus:x", &[]).is_err());
    }
}
