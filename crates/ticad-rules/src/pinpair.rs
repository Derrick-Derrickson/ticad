//! Pin pairs, the rules side (REQ_RUL_039, REQ_RTE_075).
//!
//! A pin pair is a rule target: a length or delay rule whose condition names the pair with
//! `A.inPinPair('name')` applies between its two pads and not to the whole net. The data and its
//! file storage live in `ticad_model::pinpair`. This module defines a pair (checking that both
//! pads exist, have a UUID and sit on the net), resolves its pads by UUID, and gathers the rules
//! that target it, as `Resolver::group_limits` does for net groups.

use ticad_model::board::NetId;
use ticad_model::pinpair::{self, PadKey, PinPair};
use ticad_model::Board;

use crate::groups::RuleLimit;
use crate::model::RuleKind;
use crate::resolver::Resolver;
use crate::scope::targets_pin_pair;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinPairError {
    /// The net name is empty or no net of the board has it.
    UnknownNet(String),
    /// No footprint with this reference has a pad with this number.
    NoPad { reference: String, number: String },
    /// The pad has no UUID, so it cannot be followed across reannotation.
    NoUuid { reference: String, number: String },
    /// The pad exists but is not on the net the pair is defined on.
    PadNotOnNet { reference: String, number: String, net: String },
    /// Both ends name the same pad.
    SamePad,
    /// Another pin pair has this name.
    NameTaken(String),
}

impl std::fmt::Display for PinPairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PinPairError::UnknownNet(n) => write!(f, "no net named `{n}`"),
            PinPairError::NoPad { reference, number } => write!(f, "no pad {number} on {reference}"),
            PinPairError::NoUuid { reference, number } => write!(f, "pad {number} of {reference} has no UUID"),
            PinPairError::PadNotOnNet { reference, number, net } => {
                write!(f, "pad {number} of {reference} is not on net `{net}`")
            }
            PinPairError::SamePad => write!(f, "a pin pair needs two different pads"),
            PinPairError::NameTaken(n) => write!(f, "a pin pair named `{n}` exists"),
        }
    }
}

impl std::error::Error for PinPairError {}

/// The pad `(footprint index, pad index)` named by `reference` and `number`, with its net and UUID.
fn find_pad(b: &Board, reference: &str, number: &str) -> Option<(usize, usize, NetId, String)> {
    b.footprints.iter().enumerate().filter(|(_, f)| f.reference == reference).find_map(|(fi, f)| {
        f.pads.iter().position(|p| p.number == number).map(|pi| (fi, pi, f.pads[pi].net, f.pads[pi].uuid.clone()))
    })
}

/// Define a pin pair on `net` between pad `from` and pad `to` (each `(reference, number)`). Both
/// pads must exist, have a UUID and be on `net`; the name must be new. Limits are not given here:
/// they are rules whose condition is `A.inPinPair('name')`.
pub fn define(b: &mut Board, name: &str, net: &str, from: (&str, &str), to: (&str, &str)) -> Result<(), PinPairError> {
    let net_id = match b.net(net) {
        Some(id) if !net.is_empty() => id,
        _ => return Err(PinPairError::UnknownNet(net.to_owned())),
    };
    let mut keys = Vec::with_capacity(2);
    for (reference, number) in [from, to] {
        let (_, _, pad_net, uuid) = find_pad(b, reference, number)
            .ok_or_else(|| PinPairError::NoPad { reference: reference.to_owned(), number: number.to_owned() })?;
        if uuid.is_empty() {
            return Err(PinPairError::NoUuid { reference: reference.to_owned(), number: number.to_owned() });
        }
        if pad_net != net_id {
            return Err(PinPairError::PadNotOnNet { reference: reference.to_owned(), number: number.to_owned(), net: net.to_owned() });
        }
        keys.push(PadKey { reference: reference.to_owned(), number: number.to_owned(), uuid });
    }
    if keys[0].uuid == keys[1].uuid {
        return Err(PinPairError::SamePad);
    }
    if b.pin_pairs.iter().any(|p| p.name == name) {
        return Err(PinPairError::NameTaken(name.to_owned()));
    }
    let [from_key, to_key]: [PadKey; 2] = keys.try_into().expect("two keys were pushed");
    b.pin_pairs.push(PinPair { name: name.to_owned(), net: net.to_owned(), from: from_key, to: to_key });
    Ok(())
}

/// The pair named `name`, if any.
pub fn find<'a>(b: &'a Board, name: &str) -> Option<&'a PinPair> {
    b.pin_pairs.iter().find(|p| p.name == name)
}

/// The pin pairs defined on `net`, in definition order.
pub fn pairs_on_net<'a>(b: &'a Board, net: &str) -> Vec<&'a PinPair> {
    b.pin_pairs.iter().filter(|p| p.net == net).collect()
}

/// The two pads of `pair`, as `(footprint index, pad index)` pairs. `None` when a pad is gone or
/// is no longer on the pair's net. The pads are found by UUID, so a renamed footprint still
/// resolves.
pub fn pads(b: &Board, pair: &PinPair) -> Option<((usize, usize), (usize, usize))> {
    let net = b.net(&pair.net).filter(|_| !pair.net.is_empty())?;
    let ends = [pinpair::locate(b, &pair.from.uuid)?, pinpair::locate(b, &pair.to.uuid)?];
    if ends.iter().any(|&(fi, pi)| b.footprints[fi].pads[pi].net != net) {
        return None;
    }
    Some((ends[0], ends[1]))
}

/// The pair with both pad names refreshed from their UUIDs, so the names match the board after a
/// reannotation.
pub fn current(b: &Board, pair: &PinPair) -> PinPair {
    PinPair {
        name: pair.name.clone(),
        net: pair.net.clone(),
        from: pinpair::refresh(b, &pair.from),
        to: pinpair::refresh(b, &pair.to),
    }
}

/// Everything the rules say about one pin pair: the pair with its pad names as they are now, and
/// the last enabled length and delay rule that targets it.
#[derive(Clone, Debug, PartialEq)]
pub struct PinPairLimits {
    pub pair: PinPair,
    /// The last enabled length rule that targets the pair (nanometres).
    pub length: Option<RuleLimit>,
    /// The last enabled delay rule that targets the pair (picoseconds).
    pub delay: Option<RuleLimit>,
}

impl Resolver {
    /// The limits the rules give pin pair `name`, or `None` when the board has no such pair. Rules
    /// are read in priority order and the last enabled one that targets the pair wins for its
    /// kind, as for every other rule kind.
    pub fn pin_pair_limits(&self, b: &Board, name: &str) -> Option<PinPairLimits> {
        let pair = find(b, name)?;
        let targets = |c: &crate::scope::Expr| targets_pin_pair(c, name);
        Some(PinPairLimits {
            pair: current(b, pair),
            length: self.last_targeting(RuleKind::Length, targets),
            delay: self.last_targeting(RuleKind::Delay, targets),
        })
    }
}
