//! Net groups and matched groups (REQ_RUL_038, REQ_RTE_069).
//!
//! A net group names members: nets, differential pairs (by pair name) or pin pairs (a net and
//! two pads, held as `pinpair::PadKey` and so identified by pad UUID). A matched group holds its members within a tolerance of the
//! longest member or of a set target; the tolerance is in nanometres for length and in
//! picoseconds for delay, so all the arithmetic stays in integers.
//!
//! Length, delay and skew rules that target a group are ordinary rules in the rules file, with a
//! condition such as `A.inNetGroup('BUS')`; they are not kept here. The definitions of groups and
//! matched groups are stored with the design as one extension property and are read and written
//! with the board file.
//!
//! This module holds the data and the checks on it; resolution (`Resolver::group_limits`) and
//! the tolerance test live in `ticad-rules`.

use std::collections::BTreeMap;

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::diffpair::all_pairs;
use crate::ext::{self, Value};
use crate::pinpair::{self, PadKey};

/// Extension property key on the board node.
const KEY: &str = "net_groups";

/// One member of a net group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Member {
    Net(String),
    /// A differential pair, by its name (explicit or inferred, see `diffpair::all_pairs`).
    DiffPair(String),
    /// Two pads of one net, by UUID (see `pinpair::PadKey`).
    PinPair { net: String, from: PadKey, to: PadKey },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetGroup {
    pub name: String,
    pub members: Vec<Member>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// Tolerance in nanometres.
    Length,
    /// Tolerance in picoseconds.
    Delay,
}

/// What a matched group's members are held to: the longest member, or a set target (in the
/// unit of the group's measure).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference {
    Longest,
    Target(i64),
}

/// A matched group: each member within `tolerance` of the reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchedGroup {
    pub group: String,
    pub measure: Measure,
    pub reference: Reference,
    pub tolerance: i64,
}

/// Every group definition of a board. Matched groups refer to groups by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetGroups {
    pub groups: Vec<NetGroup>,
    pub matched: Vec<MatchedGroup>,
}

impl NetGroups {
    pub fn group(&self, name: &str) -> Option<&NetGroup> {
        self.groups.iter().find(|g| g.name == name)
    }
}

impl Measure {
    fn as_str(self) -> &'static str {
        match self {
            Measure::Length => "length",
            Measure::Delay => "delay",
        }
    }
}

fn map(pairs: &[(&str, Value)]) -> Value {
    Value::Map(pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect::<BTreeMap<_, _>>())
}

fn s(v: &str) -> Value {
    Value::Str(v.to_owned())
}

/// Do the net groups differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.net_groups != b.net_groups
}

/// Write the group definitions into `root` (the `kicad_pcb` node) as one extension property;
/// the property is removed when there are none.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ext::ExtError> {
    let g = &b.net_groups;
    if *g == NetGroups::default() {
        ext::remove(root, KEY);
        return Ok(());
    }
    let groups = g
        .groups
        .iter()
        .map(|grp| {
            let members = grp
                .members
                .iter()
                .map(|m| match m {
                    Member::Net(n) => map(&[("kind", s("net")), ("name", s(n))]),
                    Member::DiffPair(n) => map(&[("kind", s("diff_pair")), ("name", s(n))]),
                    Member::PinPair { net, from, to } => map(&[
                        ("kind", s("pin_pair")),
                        ("net", s(net)),
                        ("from", pinpair::pad_value(&pinpair::refresh(b, from))),
                        ("to", pinpair::pad_value(&pinpair::refresh(b, to))),
                    ]),
                })
                .collect();
            map(&[("name", s(&grp.name)), ("members", Value::List(members))])
        })
        .collect();
    let matched = g
        .matched
        .iter()
        .map(|m| {
            let reference = match m.reference {
                Reference::Longest => s("longest"),
                Reference::Target(t) => Value::Int(t),
            };
            map(&[
                ("group", s(&m.group)),
                ("measure", s(m.measure.as_str())),
                ("reference", reference),
                ("tolerance", Value::Int(m.tolerance)),
            ])
        })
        .collect();
    let v = map(&[("groups", Value::List(groups)), ("matched", Value::List(matched))]);
    ext::set_value(root, KEY, &v)
}

fn text<'a>(m: &'a BTreeMap<String, Value>, k: &str) -> Option<&'a str> {
    match m.get(k) {
        Some(Value::Str(x)) => Some(x),
        _ => None,
    }
}

fn int(m: &BTreeMap<String, Value>, k: &str) -> Option<i64> {
    match m.get(k) {
        Some(Value::Int(x)) => Some(*x),
        _ => None,
    }
}

fn items(m: &BTreeMap<String, Value>, k: &str) -> Vec<BTreeMap<String, Value>> {
    match m.get(k) {
        Some(Value::List(l)) => l
            .iter()
            .filter_map(|v| match v {
                Value::Map(x) => Some(x.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn read_member(m: &BTreeMap<String, Value>) -> Option<Member> {
    Some(match text(m, "kind")? {
        "net" => Member::Net(text(m, "name")?.to_owned()),
        "diff_pair" => Member::DiffPair(text(m, "name")?.to_owned()),
        "pin_pair" => Member::PinPair {
            net: text(m, "net")?.to_owned(),
            from: pinpair::read_pad(m.get("from"))?,
            to: pinpair::read_pad(m.get("to"))?,
        },
        _ => return None,
    })
}

/// Read the group definitions of `root`. An entry that is malformed is skipped; members are kept
/// as written, even when they no longer exist (see [`missing_members`]).
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(top)) = ext::get_value(root, KEY) else { return };
    let mut g = NetGroups::default();
    for grp in items(&top, "groups") {
        let Some(name) = text(&grp, "name") else { continue };
        let members = items(&grp, "members").iter().filter_map(read_member).collect();
        g.groups.push(NetGroup { name: name.to_owned(), members });
    }
    for m in items(&top, "matched") {
        let (Some(group), Some(measure)) = (text(&m, "group"), text(&m, "measure")) else { continue };
        let measure = match measure {
            "length" => Measure::Length,
            "delay" => Measure::Delay,
            _ => continue,
        };
        let reference = match m.get("reference") {
            Some(Value::Str(x)) if x == "longest" => Reference::Longest,
            Some(Value::Int(t)) => Reference::Target(*t),
            _ => continue,
        };
        let Some(tolerance) = int(&m, "tolerance") else { continue };
        g.matched.push(MatchedGroup { group: group.to_owned(), measure, reference, tolerance });
    }
    b.net_groups = g;
}

/// Every member of every group that does not exist on the board: a net not in the net table, a
/// differential pair no pair of the board has, or a pin pair whose net is missing or whose pads
/// are not pads of that net. Returns `(group, message)` pairs in group order.
pub fn missing_members(b: &Board) -> Vec<(String, String)> {
    missing_group_members(b).into_iter().map(|(group, _, msg)| (group, msg)).collect()
}

/// As `missing_members`, with the index of the member in its group: `(group, index, message)`.
pub fn missing_group_members(b: &Board) -> Vec<(String, usize, String)> {
    if b.net_groups.groups.is_empty() {
        return Vec::new();
    }
    let pairs = all_pairs(b);
    let mut out = Vec::new();
    for grp in &b.net_groups.groups {
        for (i, m) in grp.members.iter().enumerate() {
            let problem = match m {
                Member::Net(n) if b.net(n).is_none() => Some(format!("net `{n}` is not on the board")),
                Member::DiffPair(n) if !pairs.iter().any(|p| &p.name == n) => Some(format!("differential pair `{n}` is not on the board")),
                Member::PinPair { net, from, to } => match b.net(net) {
                    None => Some(format!("pin pair net `{net}` is not on the board")),
                    Some(id) => [from, to]
                        .into_iter()
                        .find(|p| !pinpair::pad_on_net(b, p, id))
                        .map(|p| {
                            let p = pinpair::refresh(b, p);
                            format!("pin pair pad `{}.{}` is not a pad of net `{net}`", p.reference, p.number)
                        }),
                },
                _ => None,
            };
            if let Some(msg) = problem {
                out.push((grp.name.clone(), i, msg));
            }
        }
    }
    out
}

/// Definitions that cannot be used as written, as `(group, message)` pairs: a group name defined
/// twice, a matched group naming no defined group, two matched groups for one group, and a
/// negative tolerance (every value would fail it). Reported by the integrity check.
pub fn definition_problems(b: &Board) -> Vec<(String, String)> {
    let g = &b.net_groups;
    let mut out = Vec::new();
    for (i, grp) in g.groups.iter().enumerate() {
        if g.groups[..i].iter().any(|o| o.name == grp.name) {
            out.push((grp.name.clone(), format!("group `{}` is defined more than once", grp.name)));
        }
    }
    for (i, m) in g.matched.iter().enumerate() {
        if g.group(&m.group).is_none() {
            out.push((m.group.clone(), format!("matched group names group `{}`, which is not defined", m.group)));
        }
        if g.matched[..i].iter().any(|o| o.group == m.group) {
            out.push((m.group.clone(), format!("group `{}` has more than one matched group", m.group)));
        }
        if m.tolerance < 0 {
            out.push((m.group.clone(), format!("matched group `{}` has a negative tolerance ({})", m.group, m.tolerance)));
        }
    }
    out
}
