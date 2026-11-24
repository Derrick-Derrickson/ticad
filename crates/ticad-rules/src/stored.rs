//! Stored-only rules that other engines read (ARCH_RULE_001): routing priority and corner style
//! per net or net class (REQ_RUL_142, REQ_RUL_143), and via protection by scope (REQ_RUL_078).
//!
//! They live in the rules text (`Board::custom_rules`) as constraints KiCad does not know:
//!
//! ```text
//! (rule "clk first"
//!   (condition "A.NetClass == 'clock'")
//!   (constraint routing_priority (value 10))
//!   (constraint routing_corners (value 45))
//!   (constraint via_tenting (value plugged)))
//! ```
//!
//! `routing_priority` is a lower-number-first convention: a lower number is routed first, and a
//! net with no priority rule is routed after every net that has one. (This is KiCad's net class
//! priority order. Altium's Routing Priority, the source cited by REQ_RUL_142, runs the other
//! way, with higher numbers first. ticad keeps the lower-first convention.)
//! `routing_corners` takes `45`, `90`, `rounded` or `any`. `via_tenting` takes `tented`,
//! `plugged` or `open`. As in the rule model, the last matching rule of a kind wins, and a
//! rule without a condition applies to every item. A constraint with an unknown value is
//! ignored, and so is a rule whose condition does not parse.

use crate::scope::{Ctx, Expr, Subject};
use ticad_geom::ItemRef;
use ticad_model::*;

/// The corner style the router is asked for. The finishing router produces octilinear paths
/// (45 and 90 degree corners); the other two are stored for the engines that can draw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerStyle {
    Deg45,
    Deg90,
    Rounded,
    AnyAngle,
}

impl CornerStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            CornerStyle::Deg45 => "45",
            CornerStyle::Deg90 => "90",
            CornerStyle::Rounded => "rounded",
            CornerStyle::AnyAngle => "any",
        }
    }
    fn parse(s: &str) -> Option<CornerStyle> {
        Some(match s {
            "45" => CornerStyle::Deg45,
            "90" => CornerStyle::Deg90,
            "rounded" => CornerStyle::Rounded,
            "any" => CornerStyle::AnyAngle,
            _ => return None,
        })
    }
}

/// How a via is covered on the mask: the value later written to the mask layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViaProtection {
    Tented,
    Plugged,
    Open,
}

impl ViaProtection {
    pub fn as_str(self) -> &'static str {
        match self {
            ViaProtection::Tented => "tented",
            ViaProtection::Plugged => "plugged",
            ViaProtection::Open => "open",
        }
    }
    fn parse(s: &str) -> Option<ViaProtection> {
        Some(match s {
            "tented" => ViaProtection::Tented,
            "plugged" => ViaProtection::Plugged,
            "open" => ViaProtection::Open,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StoredValue {
    RoutingPriority(i64),
    Corners(CornerStyle),
    Tenting(ViaProtection),
}

/// One stored constraint and the scope it applies to.
#[derive(Clone, Debug)]
pub struct StoredRule {
    pub name: String,
    pub condition: Option<Expr>,
    pub value: StoredValue,
}

/// The stored rules of a rules text, in file order.
pub fn parse_stored(src: &str) -> Vec<StoredRule> {
    let Ok(root) = ticad_sexpr::parse(&format!("(rules {src})")) else { return Vec::new() };
    let mut out = Vec::new();
    for r in root.children("rule") {
        let name = r.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned();
        let condition = match r.child_str("condition") {
            None => None,
            Some(c) => match Expr::parse(c) {
                Ok(e) => Some(e),
                Err(_) => continue,
            },
        };
        for c in r.children("constraint") {
            let value = c.child_str("value").unwrap_or("");
            let parsed = match c.arg(0).and_then(|a| a.as_str()) {
                Some("routing_priority") => value.parse().ok().map(StoredValue::RoutingPriority),
                Some("routing_corners") => CornerStyle::parse(value).map(StoredValue::Corners),
                Some("via_tenting") => ViaProtection::parse(value).map(StoredValue::Tenting),
                _ => None,
            };
            if let Some(value) = parsed {
                out.push(StoredRule { name: name.clone(), condition: condition.clone(), value });
            }
        }
    }
    out
}

/// The stored rules of a board.
pub fn stored_rules(b: &Board) -> Vec<StoredRule> {
    parse_stored(&b.custom_rules)
}

/// The value of the last rule whose condition holds for `s` and whose value `pick` accepts.
fn last_match<T>(rules: &[StoredRule], b: &Board, s: Subject, pick: impl Fn(&StoredValue) -> Option<T>) -> Option<T> {
    rules.iter().rev().find_map(|r| {
        let v = pick(&r.value)?;
        let hit = match &r.condition {
            None => true,
            Some(e) => Ctx { b, a: s, bb: None, layer: None, maybe: None, cache: None }.matches(e),
        };
        hit.then_some(v)
    })
}

/// The routing priority of `net` (lower routes first), or `None` when no rule sets one.
/// Net rules are evaluated on the net with no item: `A.NetName` and `A.NetClass` are the
/// conditions that mean something for them.
pub fn routing_priority(rules: &[StoredRule], b: &Board, net: NetId) -> Option<i64> {
    last_match(rules, b, net_subject(net), |v| match v {
        StoredValue::RoutingPriority(p) => Some(*p),
        _ => None,
    })
}

/// The corner style asked for `net`, or `None` when no rule sets one.
pub fn corner_style(rules: &[StoredRule], b: &Board, net: NetId) -> Option<CornerStyle> {
    last_match(rules, b, net_subject(net), |v| match v {
        StoredValue::Corners(c) => Some(*c),
        _ => None,
    })
}

/// The protection of via `via` (its position in `Board::vias`, as in `ItemRef::Via`), or `None`
/// when no rule sets one for its scope.
pub fn via_protection(rules: &[StoredRule], b: &Board, via: u32) -> Option<ViaProtection> {
    let v = b.vias.nth(via as usize)?;
    let s = Subject { item: ItemRef::Via(via), net: v.net, prims: &[] };
    last_match(rules, b, s, |x| match x {
        StoredValue::Tenting(p) => Some(*p),
        _ => None,
    })
}

/// The subject of a net rule: no item. `Track(u32::MAX)` is the board's "a track not on the
/// board" sentinel, so item properties read as null instead of borrowing from a real track.
fn net_subject(net: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net, prims: &[] }
}
