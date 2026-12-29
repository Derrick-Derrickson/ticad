//! Multi-channel placement replication (REQ_BRD_167, ARCH_PLACE_003): the components of every
//! matching channel take the reference channel's positions, rotations, sides and reference and
//! value text layout about an anchor component, which stays where it is in each channel.

use std::collections::{BTreeMap, BTreeSet};

use ticad_core::lock::is_locked;
use ticad_core::mech_owner::is_owned;
use ticad_core::ops::{flip_footprint_in_place, norm_angle, place_footprint_in_place, BoardPart, FlipAxis};
use ticad_core::{Op, Snapshot};
use ticad_model::board::Board;
use ticad_model::footprint::{Field, Footprint, LibTextDefaults};
use ticad_model::layerdefs::LayerPairs;
use ticad_model::units::Point;
use ticad_model::Item;

use super::matching::natural;
use super::{apply_sets, match_circuits, update, Conflict, Mapping, PartialMapping};
use crate::component_text::{record_lib_defaults_in_map, sync_field_graphic, TextFieldKind};
use crate::EngineError;

/// What the reference channel is.
#[derive(Clone, Copy, Debug)]
pub enum ReplicationSource<'a> {
    /// A schematic sheet, with its child sheets: `/CH1/` or `CH1`.
    Sheet(&'a str),
    /// The selected items; only the footprints among them count.
    Items(&'a [String]),
}

/// The parameters of `reuse.replicate_placement`.
#[derive(Clone, Copy, Debug)]
pub struct ReplicationRequest<'a> {
    pub source: ReplicationSource<'a>,
    /// A component of the source, by reference or UUID.
    pub anchor: &'a str,
    /// Target sets with `;` between them, each a sheet or a list of components. Without it the
    /// targets are the other instances of the source's sheet.
    pub targets: Option<&'a str>,
    /// Pairs chosen by hand, in the form [`apply_sets`] reads; empty for none.
    pub map: &'a str,
}

/// What a replication does. With a partial mapping there are no operations.
#[derive(Clone, Debug, PartialEq)]
pub struct Replication {
    pub ops: Vec<Op>,
    /// The reply; with a partial mapping it holds one `reuse-mapping` line per target set.
    pub text: String,
    /// One entry per target set when the mapping is incomplete, else empty.
    pub partial: Vec<PartialMapping>,
    /// The number of target channels.
    pub channels: usize,
    /// Locked target components that differ from the reference and were left.
    pub locked: Vec<String>,
    /// Mechanically owned target components that differ from the reference and were left.
    pub owned: Vec<String>,
}

fn error(text: impl Into<String>) -> EngineError {
    EngineError(text.into())
}

/// `CH1`, `/CH1` and `/CH1/` as `/CH1/`.
pub(super) fn sheet_key(sheet: &str) -> String {
    match sheet.trim().trim_matches('/') {
        "" => "/".to_owned(),
        inner => format!("/{inner}/"),
    }
}

pub(super) fn sheet_members<'a>(b: &'a Board, sheet: &str) -> Vec<&'a Footprint> {
    let key = sheet_key(sheet);
    b.footprints.iter().filter(|f| f.sheet_path().is_some_and(|p| sheet_key(&p).starts_with(&key))).collect()
}

/// The component of `list` named `name`: a UUID, or a reference that one of them has.
fn component<'a>(list: &[&'a Footprint], name: &str) -> Option<&'a Footprint> {
    if let Some(f) = list.iter().find(|f| f.uuid == name) {
        return Some(f);
    }
    let mut hits = list.iter().filter(|f| f.reference == name);
    hits.next().filter(|_| hits.next().is_none()).copied()
}

fn source_set<'a>(b: &'a Board, source: ReplicationSource) -> Result<Vec<&'a Footprint>, EngineError> {
    let set = match source {
        ReplicationSource::Sheet(sheet) => sheet_members(b, sheet),
        ReplicationSource::Items(items) => {
            let items: BTreeSet<&str> = items.iter().map(String::as_str).collect();
            b.footprints.iter().filter(|f| items.contains(f.uuid.as_str())).collect()
        }
    };
    match (set.is_empty(), source) {
        (false, _) => Ok(set),
        (true, ReplicationSource::Sheet(sheet)) => Err(error(format!("no components on sheet '{sheet}'"))),
        (true, ReplicationSource::Items(_)) => {
            Err(error("no components selected; select the reference channel or name its sheet"))
        }
    }
}

/// The segments of a symbol path: sheet instances, then the symbol.
fn segments(f: &Footprint) -> Vec<&str> {
    f.symbol_path.split('/').filter(|s| !s.is_empty()).collect()
}

/// The other instances of the source's sheet, as the UUIDs of their components, in the natural
/// order of their sheet names. An instance holds a symbol of the source under other sheets.
fn instances(b: &Board, source: &[&Footprint]) -> Vec<Vec<String>> {
    let paths: Vec<Vec<&str>> = source.iter().map(|f| segments(f)).filter(|p| !p.is_empty()).collect();
    // The sheet instances that every source component is under.
    let mut prefix: Vec<&str> = paths.first().map(|p| p[..p.len() - 1].to_vec()).unwrap_or_default();
    for p in &paths {
        let shared = prefix.iter().zip(&p[..p.len() - 1]).take_while(|(a, b)| a == b).count();
        prefix.truncate(shared);
    }
    let relative: BTreeSet<&[&str]> = paths.iter().map(|p| &p[prefix.len()..]).collect();
    let in_source: BTreeSet<&str> = source.iter().map(|f| f.uuid.as_str()).collect();
    let others: Vec<(&Footprint, Vec<&str>)> =
        b.footprints.iter().filter(|f| !in_source.contains(f.uuid.as_str())).map(|f| (f, segments(f))).collect();

    let mut heads: BTreeSet<Vec<&str>> = BTreeSet::new();
    for (_, path) in &others {
        for r in &relative {
            if let Some(head) = path.strip_suffix(*r)
                && !head.is_empty()
                && head != prefix.as_slice()
            {
                heads.insert(head.to_vec());
            }
        }
    }
    let mut out: Vec<_> = heads
        .into_iter()
        .map(|head| {
            let members: Vec<&Footprint> =
                others.iter().filter(|(_, p)| p.starts_with(&head)).map(|(f, _)| *f).collect();
            let order = members.iter().filter_map(|f| f.sheet_path()).map(|p| natural(&p)).min();
            (order, head, members.iter().map(|f| f.uuid.clone()).collect::<Vec<_>>())
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, _, members)| members).collect()
}

/// The `targets=` parameter: each `;` group is a list of components, or one sheet.
fn named_targets(b: &Board, text: &str) -> Result<Vec<Vec<String>>, EngineError> {
    let all: Vec<&Footprint> = b.footprints.iter().collect();
    let mut sets = Vec::new();
    for group in text.split(';').map(str::trim).filter(|g| !g.is_empty()) {
        let names: Vec<&str> = group.split([',', ' ']).filter(|n| !n.is_empty()).collect();
        let listed: Vec<Option<&Footprint>> = names.iter().map(|n| component(&all, n)).collect();
        let set = match listed.iter().position(Option::is_none) {
            None => listed.into_iter().flatten().map(|f| f.uuid.clone()).collect(),
            Some(unknown) => {
                let sheet = if names.len() == 1 { sheet_members(b, group) } else { Vec::new() };
                if sheet.is_empty() {
                    return Err(error(format!("no single component or sheet '{}'", names[unknown])));
                }
                sheet.into_iter().map(|f| f.uuid.clone()).collect()
            }
        };
        sets.push(set);
    }
    Ok(sets)
}

/// Where the anchor is in the reference channel and in one target channel.
pub(super) struct Frame<'a> {
    pub(super) from: &'a Footprint,
    pub(super) to: &'a Footprint,
}

impl Frame<'_> {
    const AXIS: FlipAxis = FlipAxis::TopBottom;

    /// Whether the two anchors are on different sides, so that the copy is mirrored.
    pub(super) fn mirrored(&self) -> bool {
        self.from.layer != self.to.layer
    }

    /// How far the copy is turned about the anchor, after any mirroring.
    fn turn(&self) -> f64 {
        let from = if self.mirrored() { Self::AXIS.angle(self.from.angle) } else { self.from.angle };
        self.to.angle - from
    }

    /// Where the point `p` of the reference channel is in the target channel.
    pub(super) fn point(&self, p: Point) -> Point {
        let mut offset = p - self.from.pos;
        if self.mirrored() {
            offset = Point::new(offset.x, -offset.y);
        }
        self.to.pos + offset.rotated(norm_angle(self.turn()))
    }

    /// `source` as its copy stands in the target channel: moved, turned and, when the two anchors
    /// are on different sides, mirrored with them.
    pub(super) fn copy_of(&self, source: &Footprint, pairs: &LayerPairs) -> Footprint {
        let mut copy = source.clone();
        if self.mirrored() {
            flip_footprint_in_place(&mut copy, Self::AXIS, pairs);
        }
        let angle = norm_angle(copy.angle + self.turn());
        place_footprint_in_place(&mut copy, self.point(source.pos), angle);
        copy
    }
}

/// Whether two fields are drawn alike about their footprints.
fn same_layout(a: &Field, b: &Field) -> bool {
    let mut style = b.style.clone();
    if norm_angle(a.style.angle - b.style.angle) == 0.0 {
        style.angle = a.style.angle;
    }
    a.layer == b.layer && a.position == b.position && a.size == b.size && a.visible == b.visible && a.style == style
}

/// A target component that differs from its copy, brought into line with it.
struct Posed {
    footprint: Footprint,
    /// The component in its new pose with its own texts, when the texts are then changed.
    own_texts: Option<Footprint>,
}

/// `target` with the pose of `copy` and the layout of its reference and value texts, or `None`
/// when it has them already.
fn posed(target: &Footprint, copy: &Footprint, pairs: &LayerPairs) -> Option<Posed> {
    let mut out = target.clone();
    let mut changed = false;
    if out.layer != copy.layer {
        flip_footprint_in_place(&mut out, FlipAxis::TopBottom, pairs);
        changed = true;
    }
    if out.pos != copy.pos || norm_angle(out.angle - copy.angle) != 0.0 {
        place_footprint_in_place(&mut out, copy.pos, copy.angle);
        changed = true;
    }
    let mut own_texts = None;
    for kind in [TextFieldKind::Reference, TextFieldKind::Value] {
        let Some(wanted) = copy.field(kind.field_name()) else { continue };
        let Some(at) = out.fields.iter().position(|f| f.name == kind.field_name()) else { continue };
        if same_layout(&out.fields[at], wanted) {
            continue;
        }
        own_texts.get_or_insert_with(|| out.clone());
        let field = &mut out.fields[at];
        let old_layer = field.layer;
        field.layer = wanted.layer;
        field.position = wanted.position;
        field.size = wanted.size;
        field.style = wanted.style.clone();
        field.visible = wanted.visible;
        sync_field_graphic(&mut out, kind, old_layer);
        changed = true;
    }
    (changed || own_texts.is_some()).then_some(Posed { footprint: out, own_texts })
}

/// The contradictions that make a placement copy meaningless. Differing nets do not: channels
/// may be wired differently to the rest of the board.
pub(super) fn refuse_conflicts(sets: &[Mapping]) -> Result<(), EngineError> {
    for conflict in sets.iter().flat_map(Mapping::conflicts) {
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
    let mut taken = BTreeSet::new();
    for (_, target) in sets.iter().flat_map(Mapping::pairs) {
        if !taken.insert(target) {
            return Err(error(format!("{target} is a target of two channels")));
        }
    }
    Ok(())
}

/// The reference channel of a request and its matching with every target channel.
pub(super) struct Channels<'a> {
    pub(super) source: Vec<&'a Footprint>,
    pub(super) anchor: &'a Footprint,
    /// One mapping per target channel, with the pairs of `map=` applied.
    pub(super) sets: Vec<Mapping>,
}

/// Finds the source, the anchor and the target channels of `request` and matches them.
pub(super) fn channels<'a>(b: &'a Board, request: &ReplicationRequest) -> Result<Channels<'a>, EngineError> {
    let source = source_set(b, request.source)?;
    let anchor = component(&source, request.anchor.trim())
        .ok_or_else(|| error(format!("the anchor '{}' is not one component of the source", request.anchor)))?;
    let targets = match request.targets.map(str::trim).filter(|t| !t.is_empty()) {
        Some(text) => named_targets(b, text)?,
        None => instances(b, &source),
    };
    if targets.is_empty() {
        return Err(error("no other instance of the source's sheet was found; name the targets=..."));
    }

    let names: Vec<&str> = source.iter().map(|f| f.uuid.as_str()).collect();
    let mut sets = targets
        .iter()
        .map(|set| match_circuits(b, &names, set))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| error(e.to_string()))?;
    apply_sets(&mut sets, request.map).map_err(|e| error(e.to_string()))?;
    Ok(Channels { source, anchor, sets })
}

/// The reply and the partial mappings when a set of `sets` is incomplete, else `None`.
pub(super) fn incomplete(sets: &[Mapping]) -> Option<(String, Vec<PartialMapping>)> {
    if sets.iter().all(Mapping::is_complete) {
        return None;
    }
    let partial: Vec<PartialMapping> = sets.iter().map(PartialMapping::of).collect();
    let mut text = String::from("mapping incomplete; nothing changed. Complete it with map=");
    for (number, set) in sets.iter().enumerate().filter(|(_, s)| !s.is_complete()) {
        text.push_str(&format!("\nchannel {}: unmatched {}", number + 1, set.unmatched().join(", ")));
    }
    for p in &partial {
        text.push('\n');
        text.push_str(&p.to_line());
    }
    Some((text, partial))
}

/// Gives each target component of `pairs` the pose and texts of its source component in `frame`.
/// A locked or mechanically owned one that differs is listed in `locked` or `owned` and left, and
/// the target anchor of its frame goes into `skipped`. Returns whether `lib_texts` changed.
#[allow(clippy::too_many_arguments)]
pub(super) fn place(
    b: &Board,
    pairs: &[(&Footprint, &Footprint)],
    frame: &Frame,
    lib_texts: &mut BTreeMap<String, LibTextDefaults>,
    ops: &mut Vec<Op>,
    locked: &mut Vec<String>,
    owned: &mut Vec<String>,
    skipped: &mut BTreeSet<String>,
) -> bool {
    let mut lib_changed = false;
    for &(s, t) in pairs {
        let Some(next) = posed(t, &frame.copy_of(s, &b.layer_pairs), &b.layer_pairs) else { continue };
        if t.locked || is_locked(b, &t.uuid) {
            locked.push(t.reference.clone());
            skipped.insert(frame.to.uuid.clone());
            continue;
        }
        if is_owned(b, &t.uuid) {
            owned.push(t.reference.clone());
            skipped.insert(frame.to.uuid.clone());
            continue;
        }
        // As `text.move` does, keep the library's text places for `text.reset`.
        if let Some(own) = &next.own_texts {
            lib_changed |= record_lib_defaults_in_map(lib_texts, own);
        }
        ops.push(Op::Replace(Item::Footprint(next.footprint)));
    }
    lib_changed
}

/// Copies the placement of the reference channel to every target channel (REQ_BRD_167). A pure
/// function of the snapshot; the operations form one commit.
pub fn replicate_placement(snapshot: &Snapshot, request: &ReplicationRequest) -> Result<Replication, EngineError> {
    let b = &snapshot.board;
    let Channels { source, anchor, sets } = channels(b, request)?;
    let channels = sets.len();
    if let Some((text, partial)) = incomplete(&sets) {
        return Ok(Replication { ops: Vec::new(), text, partial, channels, locked: Vec::new(), owned: Vec::new() });
    }
    refuse_conflicts(&sets)?;

    let by_uuid: BTreeMap<&str, &Footprint> = b.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let mut lib_texts = b.lib_texts.clone();
    let mut lib_changed = false;
    let mut ops = Vec::new();
    let mut locked = Vec::new();
    let mut owned = Vec::new();
    let mut skipped = BTreeSet::new();
    for set in &sets {
        let pairs: Vec<(&Footprint, &Footprint)> =
            set.uuid_pairs().into_iter().map(|(s, t)| (by_uuid[s], by_uuid[t])).collect();
        // A complete mapping has a target for every source component, so for the anchor.
        let Some(&(from, to)) = pairs.iter().find(|(s, _)| s.uuid == anchor.uuid) else { continue };
        let frame = Frame { from, to };
        lib_changed |= place(b, &pairs, &frame, &mut lib_texts, &mut ops, &mut locked, &mut owned, &mut skipped);
    }
    let placed = ops.len();
    if lib_changed {
        ops.push(Op::SetBoardPart(BoardPart::LibTexts(lib_texts)));
    }
    let unrecorded = update::record(b, &source, anchor, &sets, false, &skipped, &mut ops)?;

    let mut text = format!("replicated placement about {} to {channels} channel(s): {placed} component(s) changed", anchor.reference);
    if !locked.is_empty() {
        text.push_str(&format!("; locked and left: {}", locked.join(", ")));
    }
    if !owned.is_empty() {
        text.push_str(&format!("; mechanically owned and left: {}", owned.join(", ")));
    }
    text.push_str(&unrecorded);
    Ok(Replication { ops, text, partial: Vec::new(), channels, locked, owned })
}
