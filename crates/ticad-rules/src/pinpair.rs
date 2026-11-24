//! Pin pairs, the rules side (REQ_RUL_039, REQ_RTE_075).
//!
//! A pin pair is a rule target: a length or delay limit that applies between two named pads of
//! one net. The data and its file storage live in `ticad_model::pinpair`; this module defines a
//! pair (checking that both pads exist and sit on the net), resolves its pads by UUID, and
//! answers the limit a rule sets between them.

use ticad_model::board::NetId;
use ticad_model::pinpair::{PadKey, PinLimit, PinPair};
use ticad_model::Board;

use crate::model::MinOptMax;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinPairError {
    /// The net name is empty or no net of the board has it.
    UnknownNet(String),
    /// No footprint with this reference has a pad with this number.
    NoPad { reference: String, number: String },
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
            PinPairError::PadNotOnNet { reference, number, net } => {
                write!(f, "pad {number} of {reference} is not on net `{net}`")
            }
            PinPairError::SamePad => write!(f, "a pin pair needs two different pads"),
            PinPairError::NameTaken(n) => write!(f, "a pin pair named `{n}` exists"),
        }
    }
}

impl std::error::Error for PinPairError {}

/// The pad `(footprint index, pad index)` named by `reference` and `number`, with its net.
fn find_pad(b: &Board, reference: &str, number: &str) -> Option<(usize, usize, NetId, String)> {
    b.footprints.iter().enumerate().filter(|(_, f)| f.reference == reference).find_map(|(fi, f)| {
        f.pads.iter().position(|p| p.number == number).map(|pi| (fi, pi, f.pads[pi].net, f.pads[pi].uuid.clone()))
    })
}

/// Define a pin pair on `net` between pad `from` and pad `to` (each `(reference, number)`), with
/// its limits. Both pads must exist and be on `net`; the name must be new.
pub fn define(
    b: &mut Board,
    name: &str,
    net: &str,
    from: (&str, &str),
    to: (&str, &str),
    limits: Vec<PinLimit>,
) -> Result<(), PinPairError> {
    let net_id = match b.net(net) {
        Some(id) if !net.is_empty() => id,
        _ => return Err(PinPairError::UnknownNet(net.to_owned())),
    };
    let mut keys = Vec::with_capacity(2);
    for (reference, number) in [from, to] {
        let (_, _, pad_net, uuid) = find_pad(b, reference, number)
            .ok_or_else(|| PinPairError::NoPad { reference: reference.to_owned(), number: number.to_owned() })?;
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
    b.pin_pairs.push(PinPair { name: name.to_owned(), net: net.to_owned(), from: from_key, to: to_key, limits });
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

/// Locate a pad by its UUID: `(footprint index, pad index)`. The reference is not used, so a
/// renamed footprint still resolves.
fn locate(b: &Board, uuid: &str) -> Option<(usize, usize)> {
    if uuid.is_empty() {
        return None;
    }
    b.footprints.iter().enumerate().find_map(|(fi, f)| f.pads.iter().position(|p| p.uuid == uuid).map(|pi| (fi, pi)))
}

/// The two pads of `pair`, as `(footprint index, pad index)` pairs. `None` when a pad is gone or
/// is no longer on the pair's net.
pub fn pads(b: &Board, pair: &PinPair) -> Option<((usize, usize), (usize, usize))> {
    let net = b.net(&pair.net).filter(|_| !pair.net.is_empty())?;
    let ends = [locate(b, &pair.from.uuid)?, locate(b, &pair.to.uuid)?];
    if ends.iter().any(|&(fi, pi)| b.footprints[fi].pads[pi].net != net) {
        return None;
    }
    Some((ends[0], ends[1]))
}

/// The limit of kind `kind` (`length` or `delay`) that pair `name` sets, as min, preferred and
/// max. `None` when there is no such pair or it sets no limit of that kind.
pub fn limit(b: &Board, name: &str, kind: &str) -> Option<MinOptMax> {
    let l: &PinLimit = find(b, name)?.limits.iter().find(|l| l.kind == kind)?;
    Some(MinOptMax { min: l.min, opt: l.opt, max: l.max })
}
