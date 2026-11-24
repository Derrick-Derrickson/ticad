//! Differential pairs (REQ_RTE_045, REQ_RUL_034, REQ_RUL_035).
//!
//! A pair is two nets. Pairs are inferred from net names that differ only by a positive and a
//! negative suffix (the suffix table [`SUFFIXES`] is data), or defined by the user from any two
//! nets and stored with the design as an extension property. An explicit pair overrides
//! inference: a net in an explicit pair is never inferred into another pair. Every net has at
//! most one partner, because the complement of a name is unique.

use std::collections::{BTreeMap, HashSet};

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, Value};

/// (suffix, complementary suffix), both directions. Longer suffixes come first so that `_P`
/// wins over `P`.
pub const SUFFIXES: &[(&str, &str)] = &[("_P", "_N"), ("_N", "_P"), ("+", "-"), ("-", "+"), ("P", "N"), ("N", "P")];

/// The suffixes that mark the positive net of a pair.
pub const POSITIVE_SUFFIXES: &[&str] = &["_P", "+", "P"];

/// Extension property key on the board node.
const KEY: &str = "diff_pairs";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairSource {
    Inferred,
    Explicit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffPair {
    pub name: String,
    pub positive: String,
    pub negative: String,
    pub source: PairSource,
}

impl DiffPair {
    pub fn contains(&self, net: &str) -> bool {
        self.positive == net || self.negative == net
    }

    /// The other net of the pair, when `net` is one of its two nets.
    pub fn other(&self, net: &str) -> Option<&str> {
        if self.positive == net {
            Some(&self.negative)
        } else if self.negative == net {
            Some(&self.positive)
        } else {
            None
        }
    }
}

/// Trailing digits and underscores are kept as they are when the suffix is swapped
/// (`PCIE_TX_P_1` <-> `PCIE_TX_N_1`).
fn split_tail(name: &str) -> (&str, &str) {
    let core_len = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_').len();
    name.split_at(core_len)
}

/// The complementary net name by suffix (KiCad's BOARD::MatchDpSuffix), `None` when the name
/// has no positive or negative suffix.
pub fn complement(name: &str) -> Option<String> {
    let (core, tail) = split_tail(name);
    SUFFIXES.iter().find_map(|(s, c)| core.strip_suffix(s).map(|stem| format!("{stem}{c}{tail}")))
}

/// Does the name carry a positive suffix?
pub fn is_positive(name: &str) -> bool {
    let (core, _) = split_tail(name);
    POSITIVE_SUFFIXES.iter().any(|s| core.ends_with(s))
}

/// The explicit pair `net` belongs to, if the user defined one.
pub fn explicit_pair<'a>(b: &'a Board, net: &str) -> Option<&'a DiffPair> {
    b.diff_pairs.iter().find(|p| p.contains(net))
}

/// The pair inferred from the name of `net`: its complement must be a net of the board and
/// must not be in an explicit pair.
fn inferred(b: &Board, net: &str) -> Option<DiffPair> {
    let c = complement(net)?;
    b.net(&c)?;
    if explicit_pair(b, net).is_some() || explicit_pair(b, &c).is_some() {
        return None;
    }
    let (positive, negative) = if is_positive(net) { (net.to_owned(), c) } else { (c, net.to_owned()) };
    Some(DiffPair { name: positive.clone(), positive, negative, source: PairSource::Inferred })
}

/// The pair `net` belongs to: an explicit pair first, else one inferred from the name.
pub fn pair_of(b: &Board, net: &str) -> Option<DiffPair> {
    explicit_pair(b, net).cloned().or_else(|| inferred(b, net))
}

/// Every pair of the board: the explicit pairs in definition order, then the inferred ones in
/// net order. A net appears in at most one of them.
pub fn all_pairs(b: &Board) -> Vec<DiffPair> {
    let mut out: Vec<DiffPair> = b.diff_pairs.clone();
    let mut seen: HashSet<String> = out.iter().flat_map(|p| [p.positive.clone(), p.negative.clone()]).collect();
    for net in b.nets.iter().filter(|n| !n.is_empty()) {
        if seen.contains(net) {
            continue;
        }
        if let Some(p) = inferred(b, net) {
            seen.insert(p.positive.clone());
            seen.insert(p.negative.clone());
            out.push(p);
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairError {
    /// The name is empty or no net of the board has it.
    UnknownNet(String),
    /// Both sides name the same net.
    SameNet,
    /// The net is already in an explicit pair.
    AlreadyPaired(String),
    /// Another explicit pair has this name.
    NameTaken(String),
}

impl std::fmt::Display for PairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PairError::UnknownNet(n) => write!(f, "no net named `{n}`"),
            PairError::SameNet => write!(f, "a differential pair needs two different nets"),
            PairError::AlreadyPaired(n) => write!(f, "net `{n}` is already in a differential pair"),
            PairError::NameTaken(n) => write!(f, "a differential pair named `{n}` exists"),
        }
    }
}

impl std::error::Error for PairError {}

/// Define an explicit pair from any two nets (REQ_RUL_035). The explicit pair overrides
/// inference for both nets.
pub fn define_pair(b: &mut Board, name: &str, positive: &str, negative: &str) -> Result<(), PairError> {
    for n in [positive, negative] {
        if n.is_empty() || b.net(n).is_none() {
            return Err(PairError::UnknownNet(n.to_owned()));
        }
    }
    if positive == negative {
        return Err(PairError::SameNet);
    }
    for n in [positive, negative] {
        if explicit_pair(b, n).is_some() {
            return Err(PairError::AlreadyPaired(n.to_owned()));
        }
    }
    if b.diff_pairs.iter().any(|p| p.name == name) {
        return Err(PairError::NameTaken(name.to_owned()));
    }
    b.diff_pairs.push(DiffPair {
        name: name.to_owned(),
        positive: positive.to_owned(),
        negative: negative.to_owned(),
        source: PairSource::Explicit,
    });
    Ok(())
}

/// Do the explicit pairs differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.diff_pairs != b.diff_pairs
}

/// Write the explicit pairs into `root` (the `kicad_pcb` node) as one extension property; the
/// property is removed when there are none.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ext::ExtError> {
    if b.diff_pairs.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    let pairs = b
        .diff_pairs
        .iter()
        .map(|p| {
            Value::Map(BTreeMap::from([
                ("name".to_owned(), Value::Str(p.name.clone())),
                ("positive".to_owned(), Value::Str(p.positive.clone())),
                ("negative".to_owned(), Value::Str(p.negative.clone())),
            ]))
        })
        .collect();
    ext::set_value(root, KEY, &Value::List(pairs))
}

/// Read the explicit pairs of `root`. A pair that would put a net into a second explicit pair
/// is skipped, so a hand-edited file keeps the one-pair-per-net rule.
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::List(items)) = ext::get_value(root, KEY) else { return };
    for item in items {
        let Value::Map(m) = item else { continue };
        let (Some(Value::Str(name)), Some(Value::Str(p)), Some(Value::Str(n))) = (m.get("name"), m.get("positive"), m.get("negative")) else {
            continue;
        };
        if p == n || explicit_pair(b, p).is_some() || explicit_pair(b, n).is_some() {
            continue;
        }
        b.diff_pairs.push(DiffPair { name: name.clone(), positive: p.clone(), negative: n.clone(), source: PairSource::Explicit });
    }
}
