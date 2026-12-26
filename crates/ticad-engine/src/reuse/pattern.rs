//! Placement pattern copy (REQ_BRD_177, ARCH_PLACE_003): a selected set of components takes the
//! relative positions, rotations and sides of another set with the same footprints, about an
//! anchor pair. The two sets are paired by footprint and connectivity only, never by the
//! schematic hierarchy, so it serves boards and selections that have none.

use std::collections::BTreeMap;

use ticad_core::lock::is_locked;
use ticad_core::mech_owner::is_owned;
use ticad_core::ops::{flip_footprint_in_place, norm_angle, place_footprint_in_place, FlipAxis};
use ticad_core::{Op, Snapshot};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::Item;

use super::matching::natural;
use super::replicate::Frame;
use super::{apply_sets, empty_mapping, Conflict, Mapping, PartialMapping};
use crate::EngineError;

/// The parameters of `reuse.copy_pattern`. Components are named by reference or UUID.
#[derive(Clone, Copy, Debug)]
pub struct PatternRequest<'a> {
    pub source: &'a [String],
    pub target: &'a [String],
    /// A component of the source. Its partner in the target stays where it is.
    pub anchor: &'a str,
    /// Pairs chosen by hand, `R1:R101,...`; empty for none.
    pub map: &'a str,
}

/// What a pattern copy does. With a partial mapping there are no operations.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub ops: Vec<Op>,
    /// The reply; with a partial mapping it holds its `reuse-mapping` line.
    pub text: String,
    /// The pairs made so far, when not every source component has one.
    pub partial: Option<PartialMapping>,
    /// Locked target components that differ from the pattern and were left.
    pub locked: Vec<String>,
    /// Mechanically owned target components that differ from the pattern and were left.
    pub owned: Vec<String>,
}

fn error(text: impl Into<String>) -> EngineError {
    EngineError(text.into())
}

/// Refuses sets that do not hold the same number of every footprint (library ID and pad
/// numbers). `source` and `target` are UUIDs.
fn same_footprints(b: &Board, source: &[&str], target: &[&str]) -> Result<(), EngineError> {
    let by_uuid: BTreeMap<&str, &Footprint> = b.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let mut counts: BTreeMap<(&str, Vec<&str>), (usize, usize)> = BTreeMap::new();
    for (set, uuids) in [source, target].into_iter().enumerate() {
        for f in uuids.iter().filter_map(|u| by_uuid.get(u)) {
            let mut pads: Vec<&str> = f.pads.iter().map(|p| p.number.as_str()).collect();
            pads.sort_unstable();
            let count = counts.entry((f.lib_id.as_str(), pads)).or_default();
            if set == 0 {
                count.0 += 1;
            } else {
                count.1 += 1;
            }
        }
    }
    let mut differing: Vec<String> = counts
        .into_iter()
        .filter(|(_, (s, t))| s != t)
        .map(|((lib, pads), (s, t))| format!("{lib} with {} pad(s): {s} in the source, {t} in the target", pads.len()))
        .collect();
    if differing.is_empty() {
        return Ok(());
    }
    differing.sort_by_cached_key(|d| natural(d));
    Err(error(format!("the two sets have different footprints ({})", differing.join("; "))))
}

/// The two sets of `request` with their pairs: by footprint and connectivity, then by hand.
fn pair(b: &Board, request: &PatternRequest) -> Result<Mapping, EngineError> {
    if request.source.is_empty() || request.target.is_empty() {
        return Err(error("name the components of both sets: source=... target=..."));
    }
    let mut mapping = empty_mapping(b, request.source, request.target).map_err(|e| error(e.to_string()))?;
    if let Some(both) = request.target.iter().find(|t| mapping.source_uuid(t).is_ok()) {
        return Err(error(format!("{both} is in both the source and the target")));
    }
    let source: Vec<&str> = mapping.source_names().into_iter().filter_map(|n| mapping.source_uuid(n).ok()).collect();
    let target: Vec<&str> =
        mapping.candidate_names().into_iter().filter_map(|n| mapping.candidate_uuid(n).ok()).collect();
    same_footprints(b, &source, &target)?;
    mapping.match_connectivity();
    apply_sets(std::slice::from_mut(&mut mapping), request.map).map_err(|e| error(e.to_string()))?;
    Ok(mapping)
}

/// `target` moved, turned and flipped to stand as `wanted` does, or `None` when it does already.
fn posed(target: &Footprint, wanted: &Footprint, b: &Board) -> Option<Footprint> {
    let flip = target.layer != wanted.layer;
    if !flip && target.pos == wanted.pos && norm_angle(target.angle - wanted.angle) == 0.0 {
        return None;
    }
    let mut out = target.clone();
    if flip {
        flip_footprint_in_place(&mut out, FlipAxis::TopBottom, &b.layer_pairs);
    }
    place_footprint_in_place(&mut out, wanted.pos, wanted.angle);
    Some(out)
}

/// Gives the target set the source set's placement about the anchor pair (REQ_BRD_177). A pure
/// function of the snapshot; the operations form one commit.
pub fn copy_pattern(snapshot: &Snapshot, request: &PatternRequest) -> Result<Pattern, EngineError> {
    let b = &snapshot.board;
    let mapping = pair(b, request)?;
    let anchor = mapping
        .source_uuid(request.anchor.trim())
        .map_err(|_| error(format!("the anchor '{}' is not one component of the source", request.anchor)))?
        .to_owned();

    if !mapping.is_complete() {
        let partial = PartialMapping::of(&mapping);
        let text = format!(
            "mapping incomplete; nothing changed. Complete it with map=\nunmatched {}\n{}",
            mapping.unmatched().join(", "),
            partial.to_line()
        );
        return Ok(Pattern { ops: Vec::new(), text, partial: Some(partial), locked: Vec::new(), owned: Vec::new() });
    }
    // Differing nets do not matter: the sets may be wired differently to the rest of the board.
    for conflict in mapping.conflicts() {
        match conflict {
            Conflict::SharedTarget { target, sources } => {
                return Err(error(format!("{} all map to {target}", sources.join(", "))));
            }
            Conflict::Footprint { source, target } => {
                return Err(error(format!("{source} and {target} have different footprints")));
            }
            Conflict::SplitNet { .. } | Conflict::MergedNet { .. } => {}
        }
    }

    let by_uuid: BTreeMap<&str, &Footprint> = b.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let pairs: Vec<(&Footprint, &Footprint)> =
        mapping.uuid_pairs().into_iter().map(|(s, t)| (by_uuid[s], by_uuid[t])).collect();
    // A complete mapping has a target for every source component, so for the anchor.
    let Some(&(from, to)) = pairs.iter().find(|(s, _)| s.uuid == anchor) else {
        return Err(error("the anchor has no target"));
    };
    let frame = Frame { from, to };
    let mut ops = Vec::new();
    let mut locked = Vec::new();
    let mut owned = Vec::new();
    for (s, t) in pairs {
        let Some(next) = posed(t, &frame.copy_of(s, &b.layer_pairs), b) else { continue };
        if t.locked || is_locked(b, &t.uuid) {
            locked.push(t.reference.clone());
            continue;
        }
        if is_owned(b, &t.uuid) {
            owned.push(t.reference.clone());
            continue;
        }
        ops.push(Op::Replace(Item::Footprint(next)));
    }

    let mut text = format!(
        "copied the placement pattern about {} to {}: {} component(s) changed",
        from.reference,
        to.reference,
        ops.len()
    );
    if !locked.is_empty() {
        text.push_str(&format!("; locked and left: {}", locked.join(", ")));
    }
    if !owned.is_empty() {
        text.push_str(&format!("; mechanically owned and left: {}", owned.join(", ")));
    }
    Ok(Pattern { ops, text, partial: None, locked, owned })
}
