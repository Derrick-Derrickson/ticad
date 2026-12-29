//! Updating replicated instances after their source changes (REQ_BRD_170, ARCH_PLACE_003).
//!
//! Each replication leaves a record per target channel, keyed by the group that is the instance:
//! the source, the component mapping, a hash of the source's layout (its *revision*) and a hash
//! of every item as the instance was given it. An instance is out of date when the source's
//! revision has moved on, and has local edits when an item no longer has its hash. All layouts
//! are hashed about their anchor component, so moving a whole channel changes neither.

use std::collections::{BTreeMap, BTreeSet};

use ticad_core::lock::is_locked;
use ticad_core::mech_owner::is_owned;
use ticad_core::ops::{apply, BoardPart};
use ticad_core::{Op, Snapshot};
use ticad_model::board::{Board, NetId, TrackGeom};
use ticad_model::ext::Value;
use ticad_model::footprint::Footprint;
use ticad_model::group::Group;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};
use ticad_model::Item;

use super::replicate::{place, sheet_key, sheet_members, Frame, ReplicationSource};
use super::replicate_routing::{copper_of, emit, reference_copper, source_region, Copper, PadNets, Target};
use super::{empty_mapping, Mapping};
use crate::EngineError;

/// The parameters of `reuse.update`.
#[derive(Clone, Copy, Debug)]
pub struct UpdateRequest<'a> {
    /// The source whose instances are updated: its sheet or its anchor component. Empty for all.
    pub source: &'a str,
    /// Replace local edits too.
    pub force: bool,
}

/// What an update does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Update {
    /// The operations of the one commit.
    pub ops: Vec<Op>,
    pub text: String,
    /// The names of the instances that are changed.
    pub updated: Vec<String>,
    /// The local edits that replacing the instances loses, one `instance: edit` each.
    pub local_edits: Vec<String>,
}

/// The reply of `reuse.status`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The number of recorded instances.
    pub instances: usize,
    /// The names of those that are out of date.
    pub out_of_date: Vec<String>,
    pub text: String,
}

/// What an instance was made from.
#[derive(Clone, Debug, PartialEq)]
struct Record {
    /// The uuid of the group that is the instance.
    group: String,
    /// The uuid of the source's anchor component.
    anchor: String,
    /// The source's sheet, or empty when the source is the mapped components only.
    sheet: String,
    /// Component uuids, `(source, instance)`.
    pairs: Vec<(String, String)>,
    /// The routing is replicated as well as the placement.
    routing: bool,
    /// The source's revision when the instance was last brought up to date; empty if never.
    revision: String,
    /// Each item of the instance as it was given: uuid to `kind:hash`.
    applied: BTreeMap<String, String>,
}

const COMPONENT: &str = "component";

fn error(text: impl Into<String>) -> EngineError {
    EngineError(text.into())
}

fn text_value(s: &str) -> Value {
    Value::Str(s.to_owned())
}

impl Record {
    fn to_value(&self) -> Value {
        let pairs = self.pairs.iter().map(|(s, t)| Value::List(vec![text_value(s), text_value(t)])).collect();
        let applied = self.applied.iter().map(|(u, h)| (u.clone(), text_value(h))).collect();
        let fields = [
            ("group", text_value(&self.group)),
            ("anchor", text_value(&self.anchor)),
            ("sheet", text_value(&self.sheet)),
            ("pairs", Value::List(pairs)),
            ("routing", Value::Bool(self.routing)),
            ("revision", text_value(&self.revision)),
            ("applied", Value::Map(applied)),
        ];
        Value::Map(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    fn from_value(v: &Value) -> Option<Record> {
        let Value::Map(m) = v else { return None };
        let text = |v: &Value| match v {
            Value::Str(s) => Some(s.clone()),
            _ => None,
        };
        let field = |k: &str| m.get(k).and_then(text);
        let Value::List(pairs) = m.get("pairs")? else { return None };
        let pairs = pairs
            .iter()
            .map(|p| match p {
                Value::List(p) if p.len() == 2 => Some((text(&p[0])?, text(&p[1])?)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let Value::Map(applied) = m.get("applied")? else { return None };
        Some(Record {
            group: field("group")?,
            anchor: field("anchor")?,
            sheet: field("sheet")?,
            pairs,
            routing: m.get("routing") == Some(&Value::Bool(true)),
            revision: field("revision")?,
            applied: applied.iter().map(|(u, h)| Some((u.clone(), text(h)?))).collect::<Option<_>>()?,
        })
    }

    /// The instance's component that stands for the source's anchor.
    fn instance_anchor(&self) -> Option<&str> {
        self.pairs.iter().find(|(s, _)| *s == self.anchor).map(|(_, t)| t.as_str())
    }
}

/// Every record of the board, those of dissolved groups included.
fn decode(b: &Board) -> Vec<Record> {
    let Some(Value::List(list)) = Value::decode(&b.replications) else { return Vec::new() };
    list.iter().filter_map(Record::from_value).collect()
}

/// The records whose group is on the board.
fn live(b: &Board) -> Vec<Record> {
    decode(b).into_iter().filter(|r| b.group_index_of_uuid(&r.group).is_some()).collect()
}

/// The operation that makes `records` the board's, or `None` when they are.
fn store(b: &Board, mut records: Vec<Record>) -> Option<Op> {
    records.sort_by(|x, y| x.group.cmp(&y.group));
    let text = if records.is_empty() {
        String::new()
    } else {
        Value::List(records.iter().map(Record::to_value).collect()).encode()
    };
    (text != b.replications).then_some(Op::SetBoardPart(BoardPart::Replications(text)))
}

/// Applies `ops` to the working copy `b`.
fn apply_all(b: &mut Board, ops: &[Op]) -> Result<(), EngineError> {
    for op in ops {
        apply(b, op.clone()).map_err(|e| error(e.to_string()))?;
    }
    Ok(())
}

/// FNV-1a, 128 bit.
pub(super) fn fnv(text: &str) -> u128 {
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in text.bytes() {
        h ^= u128::from(byte);
        h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    h
}

fn hash(text: &str) -> String {
    format!("{:032x}", fnv(text))
}

/// The pose that brings the circuit about `anchor` to the origin: unturned and on the front.
fn origin_of(anchor: &Footprint) -> Footprint {
    let mut origin = anchor.clone();
    origin.pos = Point::ZERO;
    origin.angle = 0.0;
    origin.layer = LayerId::F_CU;
    origin
}

/// Micrometres, so that the rounding of a turned channel does not show.
fn um(v: Nm) -> i64 {
    (v + 500).div_euclid(1000)
}

fn at(p: Point) -> String {
    format!("{},{}", um(p.x), um(p.y))
}

fn millidegrees(angle: f64) -> i64 {
    (angle.rem_euclid(360.0) * 1000.0).round() as i64 % 360_000
}

/// The layout of a component in `frame`: what a replication gives it.
fn component_layout(b: &Board, frame: &Frame, f: &Footprint) -> String {
    let c = frame.copy_of(f, &b.layer_pairs);
    let mut out = format!("{} {} {} {}", c.lib_id, at(c.pos), millidegrees(c.angle), c.layer.name());
    for name in ["Reference", "Value"] {
        let Some(t) = c.field(name) else { continue };
        let s = &t.style;
        out.push_str(&format!(
            " {} {} {},{} {} {} {} {} {} {} {} {}",
            t.layer.name(),
            at(t.position),
            t.size.0,
            t.size.1,
            t.visible,
            s.thickness,
            s.bold,
            s.italic,
            s.mirror,
            s.justify,
            millidegrees(s.angle),
            s.face.as_deref().unwrap_or(""),
        ));
    }
    out
}

/// For each net, the pads of `members` on it: what a net is, whatever it is called.
fn pad_names(members: &[&Footprint]) -> BTreeMap<NetId, BTreeSet<String>> {
    let mut out: BTreeMap<NetId, BTreeSet<String>> = BTreeMap::new();
    for f in members {
        for p in f.pads.iter().filter(|p| !p.net.is_none()) {
            out.entry(p.net).or_default().insert(format!("{}.{}", f.uuid, p.number));
        }
    }
    out
}

/// The layout of a track, via or zone in `frame`.
fn copper_layout(b: &Board, frame: &Frame, c: &Copper, pads: &BTreeMap<NetId, BTreeSet<String>>) -> String {
    let net = match pads.get(&c.net()) {
        Some(on) => on.iter().cloned().collect::<Vec<_>>().join(" "),
        None => b.net_name(c.net()).to_owned(),
    };
    match c.copy(b, frame, NetId::NONE) {
        Copper::Track(t) => {
            let (p, q, mid) = match t.geom {
                TrackGeom::Segment { a, b } => (a, b, None),
                TrackGeom::Arc { start, mid, end } => (start, end, Some(mid)),
            };
            let (p, q) = if (um(p.x), um(p.y)) <= (um(q.x), um(q.y)) { (p, q) } else { (q, p) };
            let mid = mid.map(at).unwrap_or_default();
            format!("{net} {} {} {} {} {mid}", t.layer.name(), t.width, at(p), at(q))
        }
        Copper::Via(v) => {
            format!("{net} {} {} {} {} {}", at(v.pos), v.size, v.drill, v.layers.0.name(), v.layers.1.name())
        }
        Copper::Zone(z) => {
            let layers: Vec<String> = z.layers.iter().map(LayerId::name).collect();
            let rings: Vec<String> =
                z.outline.iter().map(|r| r.iter().map(|&p| at(p)).collect::<Vec<_>>().join(" ")).collect();
            let cutouts: Vec<String> = b
                .zone_cutouts
                .get(c.uuid())
                .into_iter()
                .flatten()
                .map(|(l, ring)| {
                    let l = if frame.mirrored() { b.layer_pairs.partner(*l) } else { *l };
                    let ring: Vec<String> = ring.iter().map(|&p| at(frame.point(p))).collect();
                    format!("{} {}", l.name(), ring.join(" "))
                })
                .collect();
            format!(
                "{net} {layers:?} {rings:?} {cutouts:?} {} {} {} {} {} {:?} {} {} {} {:?} {:?} {:?}",
                z.priority,
                z.clearance,
                z.min_thickness,
                z.thermal_gap,
                z.thermal_bridge_width,
                z.pad_connection,
                z.island_removal,
                z.min_island_area,
                z.filled,
                z.smoothing,
                b.zone_fill_styles.get(c.uuid()),
                b.zone_degassing.get(c.uuid()),
            )
        }
    }
}

fn kind_name(c: &Copper) -> &'static str {
    c.kind().name()
}

/// Teardrops are made again from the routing they sit on, so they are never a local edit.
fn teardrop(c: &Copper) -> bool {
    matches!(c, Copper::Zone(z) if z.teardrop)
}

/// The `applied` entries of the items of an instance about `anchor`.
fn applied_of(
    b: &Board,
    anchor: &Footprint,
    members: &[&Footprint],
    copper: &[&Copper],
) -> BTreeMap<String, String> {
    let origin = origin_of(anchor);
    let frame = Frame { from: anchor, to: &origin };
    let pads = pad_names(members);
    let components =
        members.iter().map(|f| (f.uuid.clone(), format!("{COMPONENT}:{}", hash(&component_layout(b, &frame, f)))));
    let copper = copper.iter().filter(|c| !teardrop(c)).map(|c| {
        (c.uuid().to_owned(), format!("{}:{}", kind_name(c), hash(&copper_layout(b, &frame, c, &pads))))
    });
    components.chain(copper).collect()
}

/// The components of a source now: those of its sheet, or those that were mapped.
fn source_members<'a>(b: &'a Board, record: &Record) -> Vec<&'a Footprint> {
    let instance: BTreeSet<&str> = record.pairs.iter().map(|(_, t)| t.as_str()).collect();
    let mut out = if record.sheet.is_empty() {
        let mapped: BTreeSet<&str> = record.pairs.iter().map(|(s, _)| s.as_str()).collect();
        b.footprints.iter().filter(|f| mapped.contains(f.uuid.as_str())).collect::<Vec<_>>()
    } else {
        sheet_members(b, &record.sheet)
    };
    out.retain(|f| !instance.contains(f.uuid.as_str()));
    out.sort_by(|x, y| x.uuid.cmp(&y.uuid));
    out
}

fn region_of(b: &Board, sheet: &str, members: &[&Footprint]) -> Vec<Vec<Point>> {
    let from = if sheet.is_empty() { ReplicationSource::Items(&[]) } else { ReplicationSource::Sheet(sheet) };
    source_region(b, members, from)
}

fn uuids<'a>(list: &[&'a Footprint]) -> BTreeSet<&'a str> {
    list.iter().map(|f| f.uuid.as_str()).collect()
}

/// The hash of the source's layout about its anchor.
fn revision(b: &Board, anchor: &Footprint, sheet: &str, members: &[&Footprint], routing: bool) -> String {
    let origin = origin_of(anchor);
    let frame = Frame { from: anchor, to: &origin };
    let mut lines: Vec<String> =
        members.iter().map(|f| format!("{} {}", f.uuid, component_layout(b, &frame, f))).collect();
    if routing {
        let pads = pad_names(members);
        let all = copper_of(b);
        let region = region_of(b, sheet, members);
        let (reference, _) = reference_copper(&all, &PadNets::of(b), &uuids(members), &region);
        lines.extend(reference.iter().map(|c| format!("{} {}", kind_name(c), copper_layout(b, &frame, c, &pads))));
    }
    lines.sort();
    hash(&lines.join("\n"))
}

/// The sheet that holds exactly `source`, or empty.
fn sheet_of(b: &Board, source: &[&Footprint]) -> String {
    let wanted = uuids(source);
    let Some(path) = source.first().and_then(|f| f.sheet_path()) else { return String::new() };
    let mut key = String::from("/");
    for part in path.split('/').filter(|p| !p.is_empty()) {
        key.push_str(part);
        key.push('/');
        if uuids(&sheet_members(b, &key)) == wanted {
            return key;
        }
    }
    String::new()
}

fn footprint<'a>(b: &'a Board, uuid: &str) -> Option<&'a Footprint> {
    b.footprints.iter().find(|f| f.uuid == uuid)
}

/// The mapping of a record over the components that are still there.
fn mapping_of(b: &Board, record: &Record, members: &[&Footprint]) -> Result<Mapping, EngineError> {
    let source: Vec<&str> = members.iter().map(|f| f.uuid.as_str()).collect();
    let targets: Vec<&str> =
        record.pairs.iter().filter_map(|(_, t)| footprint(b, t)).map(|f| f.uuid.as_str()).collect();
    let mut mapping = empty_mapping(b, &source, &targets).map_err(|e| error(e.to_string()))?;
    for (s, t) in &record.pairs {
        if source.contains(&s.as_str()) && targets.contains(&t.as_str()) {
            mapping.set(s, t).map_err(|e| error(e.to_string()))?;
        }
    }
    Ok(mapping)
}

/// Puts the `items` of an instance that are in no group into the group `uuid`, making it if it
/// is not there; groups made of nothing but such items go into a new one whole. `None` when
/// every item is held by a group that has other things too.
fn group_items(
    b: &mut Board,
    ops: &mut Vec<Op>,
    uuid: &str,
    name: &str,
    items: &[String],
) -> Result<Option<String>, EngineError> {
    let free: Vec<String> = items.iter().filter(|u| b.group_of_uuid(u).is_none()).cloned().collect();
    let op = match b.group_index_of_uuid(uuid).and_then(|i| b.groups.iter().nth(i)) {
        Some(_) if free.is_empty() => None,
        Some(group) => {
            let mut next = group.clone();
            next.members.extend(free);
            Some(Op::Replace(Item::Group(next)))
        }
        None => {
            let wanted: BTreeSet<&str> = items.iter().map(String::as_str).collect();
            let mut members: Vec<String> = b
                .groups
                .iter()
                .enumerate()
                .filter(|(i, g)| {
                    let held = b.members_deep(*i);
                    b.group_of_uuid(&g.uuid).is_none()
                        && !held.is_empty()
                        && held.iter().all(|u| wanted.contains(u.as_str()))
                })
                .map(|(_, g)| g.uuid.clone())
                .collect();
            members.extend(free);
            if members.is_empty() {
                return Ok(None);
            }
            Some(Op::Add(Item::Group(Group { name: name.to_owned(), uuid: uuid.to_owned(), members })))
        }
    };
    if let Some(op) = op {
        apply_all(b, std::slice::from_ref(&op))?;
        ops.push(op);
    }
    Ok(Some(uuid.to_owned()))
}

/// The uuid of the group of the instance that `anchor` has at `to`.
fn group_uuid(anchor: &str, to: &str) -> String {
    let s = hash(&format!("reuse.instance\0{anchor}\0{to}"));
    format!("{}-{}-{}-{}-{}", &s[0..8], &s[8..12], &s[12..16], &s[16..20], &s[20..32])
}

/// Adds to `ops`, the operations of a replication, those that record its instances: one for each
/// complete mapping of `sets`. `skipped` holds the anchors of the channels in which something
/// was left as it was, which are recorded as out of date. Returns what the reply has to say.
pub(super) fn record(
    b: &Board,
    source: &[&Footprint],
    anchor: &Footprint,
    sets: &[Mapping],
    routing: bool,
    skipped: &BTreeSet<String>,
    ops: &mut Vec<Op>,
) -> Result<String, EngineError> {
    let mut after = b.clone();
    apply_all(&mut after, ops)?;
    let mut records = live(b);
    let mut note = String::new();
    let sheet = sheet_of(b, source);
    for set in sets {
        let pairs: Vec<(String, String)> =
            set.uuid_pairs().into_iter().map(|(s, t)| (s.to_owned(), t.to_owned())).collect();
        let Some(to) = pairs.iter().find(|(s, _)| *s == anchor.uuid).map(|(_, t)| t.clone()) else { continue };
        // An instance follows one source: what these components followed before is dropped.
        let targets: BTreeSet<&str> = pairs.iter().map(|(_, t)| t.as_str()).collect();
        let (dropped, kept): (Vec<Record>, Vec<Record>) =
            records.into_iter().partition(|r| r.pairs.iter().any(|(_, t)| targets.contains(t.as_str())));
        records = kept;
        let previous = dropped.iter().find(|r| r.anchor == anchor.uuid && r.instance_anchor() == Some(to.as_str()));
        let group = previous.or(dropped.first()).map_or_else(|| group_uuid(&anchor.uuid, &to), |r| r.group.clone());

        let (text, instance) = {
            let routing = routing || previous.is_some_and(|r| r.routing);
            let (Some(from), Some(anchor_to)) = (footprint(&after, &anchor.uuid), footprint(&after, &to)) else {
                continue;
            };
            let members: Vec<&Footprint> = source.iter().filter_map(|f| footprint(&after, &f.uuid)).collect();
            let instance: Vec<&Footprint> = pairs.iter().filter_map(|(_, t)| footprint(&after, t)).collect();
            let mut complete = pairs.len() >= members.len();
            let mut applied = BTreeMap::new();
            let all = copper_of(&after);
            let mut copied: Vec<&Copper> = Vec::new();
            if routing {
                // What an earlier replication left and this one did not touch keeps its hash.
                let there: BTreeSet<&str> = all.iter().map(Copper::uuid).collect();
                if let Some(r) = previous {
                    applied.extend(
                        r.applied
                            .iter()
                            .filter(|(u, h)| !h.starts_with(COMPONENT) && there.contains(u.as_str()))
                            .map(|(u, h)| (u.clone(), h.clone())),
                    );
                }
                let existing: BTreeMap<Vec<i64>, &Copper> = all.iter().map(|c| (c.key(), c)).collect();
                let region = region_of(&after, &sheet, &members);
                let (reference, _) = reference_copper(&all, &PadNets::of(&after), &uuids(&members), &region);
                let target = Target::new(Frame { from, to: anchor_to }, uuids(&instance), set);
                let (wanted, split) = target.copies(&after, &reference);
                complete &= split.is_empty();
                for (_, copy) in wanted {
                    match existing.get(&copy.key()) {
                        Some(&c) => copied.push(c),
                        None => complete = false,
                    }
                }
            }
            applied.extend(applied_of(&after, anchor_to, &instance, &copied));
            let revision = if skipped.contains(&to) {
                String::new()
            } else if complete {
                revision(&after, from, &sheet, &members, routing)
            } else {
                previous.map(|r| r.revision.clone()).unwrap_or_default()
            };
            let label = if sheet.is_empty() { &anchor.reference } else { &sheet };
            let name = format!("{label} at {}", anchor_to.reference);
            let record = Record {
                group: group.clone(),
                anchor: anchor.uuid.clone(),
                sheet: sheet.clone(),
                pairs: pairs.clone(),
                routing,
                revision,
                applied,
            };
            (name, record)
        };
        let items: Vec<String> = instance
            .pairs
            .iter()
            .map(|(_, t)| t.clone())
            .chain(instance.applied.iter().filter(|(_, h)| !h.starts_with(COMPONENT)).map(|(u, _)| u.clone()))
            .collect();
        if group_items(&mut after, ops, &group, &text, &items)?.is_some() {
            records.push(instance);
        } else {
            note.push_str(&format!("\n{text}: not recorded for reuse.update, its items are in other groups"));
        }
    }
    ops.extend(store(b, records));
    Ok(note)
}

/// A record with the things about it that every command asks for.
struct Instance<'a> {
    name: String,
    label: String,
    from: &'a Footprint,
    to: &'a Footprint,
    members: Vec<&'a Footprint>,
    out_of_date: bool,
}

fn name_of(b: &Board, record: &Record) -> String {
    b.group_index_of_uuid(&record.group)
        .and_then(|i| b.groups.iter().nth(i))
        .map(|g| g.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| record.group.clone())
}

/// `None` when either anchor is gone.
fn instance<'a>(b: &'a Board, record: &Record) -> Option<Instance<'a>> {
    let from = footprint(b, &record.anchor)?;
    let to = footprint(b, record.instance_anchor()?)?;
    let members = source_members(b, record);
    let now = revision(b, from, &record.sheet, &members, record.routing);
    let label = if record.sheet.is_empty() { from.reference.clone() } else { record.sheet.clone() };
    Some(Instance { name: name_of(b, record), label, from, to, members, out_of_date: now != record.revision })
}

/// The uuids of the copper that is not the own routing of `record`'s instance: the source's and
/// that of the other instances.
fn foreign(b: &Board, record: &Record, members: &[&Footprint], records: &[Record]) -> BTreeSet<String> {
    let all = copper_of(b);
    let region = region_of(b, &record.sheet, members);
    let (reference, _) = reference_copper(&all, &PadNets::of(b), &uuids(members), &region);
    let others = records.iter().filter(|r| r.group != record.group).flat_map(|r| r.applied.keys().cloned());
    reference.iter().map(|c| c.uuid().to_owned()).chain(others).collect()
}

fn kept(b: &Board, uuid: &str) -> bool {
    is_locked(b, uuid) || is_owned(b, uuid)
}

/// The point that says where `c` is, in millimetres.
fn place_of(c: &Copper) -> String {
    let p = c.points().first().copied().unwrap_or(Point::ZERO);
    format!("{:.3},{:.3}", p.x as f64 / 1e6, p.y as f64 / 1e6)
}

/// What the instance of `record` holds that differs from what it was given. Locked and
/// mechanically owned items are not listed: an update never replaces them.
fn local_edits(b: &Board, record: &Record, i: &Instance, records: &[Record]) -> Result<Vec<String>, EngineError> {
    let instance: Vec<&Footprint> = record.pairs.iter().filter_map(|(_, t)| footprint(b, t)).collect();
    let all = copper_of(b);
    let given: Vec<&Copper> = all.iter().filter(|c| record.applied.contains_key(c.uuid())).collect();
    let now = applied_of(b, i.to, &instance, &given);
    let mut out = Vec::new();
    for (s, t) in &record.pairs {
        match footprint(b, t) {
            None => {
                let of = footprint(b, s).map_or(s.as_str(), |f| f.reference.as_str());
                out.push(format!("the copy of {of} removed"));
            }
            Some(f) if record.applied.get(t) != now.get(t) && !f.locked && !kept(b, t) => {
                out.push(format!("{} moved or changed", f.reference));
            }
            Some(_) => {}
        }
    }
    if !record.routing {
        return Ok(out);
    }
    for (uuid, was) in record.applied.iter().filter(|(_, h)| !h.starts_with(COMPONENT)) {
        let kind = was.split(':').next().unwrap_or_default();
        match given.iter().find(|c| c.uuid() == uuid) {
            None => out.push(format!("{kind} {uuid} removed")),
            Some(c) if now.get(uuid) != Some(was) && !kept(b, uuid) => {
                out.push(format!("{kind} at {} changed", place_of(c)));
            }
            Some(_) => {}
        }
    }
    let foreign = foreign(b, record, &i.members, records);
    let mapping = mapping_of(b, record, &i.members)?;
    let target = Target::new(Frame { from: i.from, to: i.to }, uuids(&instance), &mapping);
    let region = region_of(b, &record.sheet, &i.members);
    for c in target.own(&all, &PadNets::of(b), &region) {
        let known = record.applied.contains_key(c.uuid()) || foreign.contains(c.uuid());
        if !known && !teardrop(c) && !kept(b, c.uuid()) {
            out.push(format!("{} at {} added", kind_name(c), place_of(c)));
        }
    }
    Ok(out)
}

/// `reuse.status`: the recorded instances and which of them are out of date. An instance whose
/// source anchor or own anchor is gone counts as out of date.
pub fn status(snapshot: &Snapshot) -> Status {
    let b = &snapshot.board;
    let records = live(b);
    let mut lines = Vec::new();
    let mut out_of_date = Vec::new();
    for r in &records {
        match instance(b, r) {
            Some(i) if !i.out_of_date => {}
            Some(i) => {
                let edits = local_edits(b, r, &i, &records).map_or(0, |e| e.len());
                let edits = if edits > 0 { format!(", {edits} local edit(s)") } else { String::new() };
                lines.push(format!(
                    "  out of date: {} (source {}, instance anchor {}{edits})",
                    i.name, i.label, i.to.reference
                ));
                out_of_date.push(i.name);
            }
            None => {
                let name = name_of(b, r);
                lines.push(format!("  out of date: {name} (an anchor component is gone; replicate again)"));
                out_of_date.push(name);
            }
        }
    }
    let count = records.len();
    let mut text = match (count, out_of_date.len()) {
        (0, _) => "no replicated instances are recorded".to_owned(),
        (_, 0) => format!("all {count} replicated instance(s) are up to date"),
        (_, stale) => format!("{stale} of {count} replicated instance(s) out of date"),
    };
    for line in lines {
        text.push('\n');
        text.push_str(&line);
    }
    Status { instances: count, out_of_date, text }
}

/// Whether `record` follows the source that `name` names.
fn follows(b: &Board, record: &Record, name: &str) -> bool {
    (!record.sheet.is_empty() && sheet_key(name) == record.sheet)
        || record.anchor == name
        || footprint(b, &record.anchor).is_some_and(|f| f.reference == name)
}

/// `reuse.update`: brings every out-of-date instance of the source up to date through its stored
/// mapping (REQ_BRD_170). A pure function of the snapshot; the operations form one commit. When
/// an instance to be replaced has local edits and the request does not force, they are listed and
/// nothing is changed.
pub fn update(snapshot: &Snapshot, request: &UpdateRequest) -> Result<Update, EngineError> {
    let b: &Board = &snapshot.board;
    let records = live(b);
    let name = request.source.trim();
    let wanted: Vec<&Record> = records.iter().filter(|r| name.is_empty() || follows(b, r, name)).collect();
    if wanted.is_empty() {
        if name.is_empty() {
            return Ok(Update { text: "no replicated instances are recorded".into(), ..Update::default() });
        }
        return Err(error(format!("no replicated instance follows '{name}'; reuse.status lists them")));
    }

    let mut out = Update::default();
    let mut notes = Vec::new();
    let mut stale = Vec::new();
    let mut current = 0;
    for &r in &wanted {
        match instance(b, r) {
            None => notes.push(format!("{}: an anchor component is gone; replicate again", name_of(b, r))),
            Some(i) if !i.out_of_date => current += 1,
            Some(i) => {
                out.local_edits
                    .extend(local_edits(b, r, &i, &records)?.into_iter().map(|e| format!("{}: {e}", i.name)));
                stale.push(r);
            }
        }
    }
    if !request.force && !out.local_edits.is_empty() {
        out.text = format!(
            "local edits would be replaced; nothing changed. Run again with force=true to replace them:\n  {}",
            out.local_edits.join("\n  ")
        );
        return Ok(out);
    }

    let mut working = b.clone();
    let mut next = records.clone();
    let any = !stale.is_empty();
    for r in stale {
        let Some(record) = next.iter().position(|x| x.group == r.group) else { continue };
        let (changed, name, note) = refresh(&mut working, record, &mut next, &mut out.ops)?;
        if changed {
            out.updated.push(name);
        }
        notes.extend(note);
    }
    // Nothing stale is nothing to commit, records of dissolved groups or not.
    if any {
        out.ops.extend(store(b, next));
    }
    out.text = format!("updated {} instance(s)", out.updated.len());
    if !out.updated.is_empty() {
        out.text.push_str(&format!(": {}", out.updated.join(", ")));
    }
    if current > 0 {
        out.text.push_str(&format!("; {current} already up to date"));
    }
    for note in notes {
        out.text.push('\n');
        out.text.push_str(&note);
    }
    Ok(out)
}

/// Brings the instance of `records[index]` up to date on the working board `b`, adding the
/// operations to `ops`. Returns whether it changed, its name, and what the reply has to say.
fn refresh(
    b: &mut Board,
    index: usize,
    records: &mut [Record],
    ops: &mut Vec<Op>,
) -> Result<(bool, String, Vec<String>), EngineError> {
    let record = records[index].clone();
    let before = ops.len();
    let mut notes = Vec::new();
    let Some(i) = instance(b, &record) else { return Ok((false, name_of(b, &record), notes)) };
    let name = i.name.clone();
    let from = i.from.uuid.clone();
    let to = i.to.uuid.clone();
    let members: Vec<String> = i.members.iter().map(|f| f.uuid.clone()).collect();

    // Placement, as `reuse.replicate_placement` gives it.
    let pairs: Vec<(&Footprint, &Footprint)> =
        record.pairs.iter().filter_map(|(s, t)| Some((footprint(b, s)?, footprint(b, t)?))).collect();
    let unmapped: Vec<&str> = i
        .members
        .iter()
        .filter(|f| !pairs.iter().any(|(s, _)| s.uuid == f.uuid))
        .map(|f| f.reference.as_str())
        .collect();
    if !unmapped.is_empty() {
        notes.push(format!(
            "{name}: no copy of {}; run reuse.replicate_placement again",
            unmapped.join(", ")
        ));
    }
    let mut incomplete = !unmapped.is_empty();
    let mut lib_texts = b.lib_texts.clone();
    let (mut placement, mut locked, mut owned) = (Vec::new(), Vec::new(), Vec::new());
    let frame = Frame { from: i.from, to: i.to };
    if place(b, &pairs, &frame, &mut lib_texts, &mut placement, &mut locked, &mut owned, &mut BTreeSet::new()) {
        placement.push(Op::SetBoardPart(BoardPart::LibTexts(lib_texts)));
    }
    let left: Vec<String> = locked.into_iter().chain(owned).collect();
    apply_all(b, &placement)?;
    ops.extend(placement);

    // Routing, unless a component is not where the source's copper expects it.
    let member_uuids = members;
    let members: Vec<&Footprint> = member_uuids.iter().filter_map(|u| footprint(b, u)).collect();
    let instance_parts: Vec<&Footprint> = record.pairs.iter().filter_map(|(_, t)| footprint(b, t)).collect();
    let mut copper: BTreeSet<String> = BTreeSet::new();
    let mut routing = Vec::new();
    if !left.is_empty() {
        incomplete = true;
        notes.push(format!("{name}: locked or mechanically owned and left: {}", left.join(", ")));
        if record.routing {
            notes.push(format!("{name}: routing not updated because of them"));
        }
    } else if record.routing {
        let (Some(from), Some(to)) = (footprint(b, &from), footprint(b, &to)) else {
            return Err(error("an anchor component was lost"));
        };
        let all = copper_of(b);
        let pads = PadNets::of(b);
        let region = region_of(b, &record.sheet, &members);
        let (reference, _) = reference_copper(&all, &pads, &uuids(&members), &region);
        let mapping = mapping_of(b, &record, &members)?;
        let target = Target::new(Frame { from, to }, uuids(&instance_parts), &mapping);

        // The instance's routing now: what it was given and what was added to it.
        let foreign = foreign(b, &record, &members, records);
        let mut mine: BTreeSet<&str> =
            target.own(&all, &pads, &region).map(Copper::uuid).filter(|u| !foreign.contains(*u)).collect();
        // The source is never replaced.
        let source: BTreeSet<&str> = reference.iter().map(|c| c.uuid()).collect();
        mine.extend(all.iter().map(Copper::uuid).filter(|u| record.applied.contains_key(*u) && !source.contains(u)));
        let existing: BTreeMap<Vec<i64>, &str> = all
            .iter()
            .filter(|c| !(matches!(c, Copper::Zone(_)) && mine.contains(c.uuid())))
            .map(|c| (c.key(), c.uuid()))
            .collect();

        let (wanted, split) = target.copies(b, &reference);
        if !split.is_empty() {
            incomplete = true;
            let split: Vec<&str> = split.into_iter().collect();
            notes.push(format!("{name}: not copied, their pads are on several nets: {}", split.join(", ")));
        }
        let mut planned = BTreeSet::new();
        let mut copies = Vec::new();
        for (source, copy) in wanted {
            let key = copy.key();
            if let Some(&there) = existing.get(&key) {
                copper.insert(there.to_owned());
            } else if planned.insert(key) {
                copies.push((source, copy, 0));
            }
        }
        let old: Vec<&Copper> =
            all.iter().filter(|c| mine.contains(c.uuid()) && !copper.contains(c.uuid())).collect();
        let (stay, removed): (Vec<&Copper>, Vec<&Copper>) = old.into_iter().partition(|c| kept(b, c.uuid()));
        if !stay.is_empty() {
            incomplete = true;
            notes.push(format!("{name}: {} locked or mechanically owned item(s) of routing left", stay.len()));
            copper.extend(stay.iter().map(|c| c.uuid().to_owned()));
        }
        let emitted = emit(b, &removed, copies, std::slice::from_ref(&target));
        if emitted.zones > 0 {
            notes.push(format!("{name}: the new zones are unfilled, run zone.fill_all"));
        }
        copper.extend(emitted.added);
        routing = emitted.ops;
    }
    apply_all(b, &routing)?;
    ops.extend(routing);
    let changed = !incomplete || ops.len() > before;

    // The record of the instance as it now is.
    let (Some(from), Some(to)) = (footprint(b, &from), footprint(b, &to)) else {
        return Err(error("an anchor component was lost"));
    };
    let all = copper_of(b);
    let copied: Vec<&Copper> = all.iter().filter(|c| copper.contains(c.uuid())).collect();
    let members: Vec<&Footprint> = member_uuids.iter().filter_map(|u| footprint(b, u)).collect();
    let instance_parts: Vec<&Footprint> = record.pairs.iter().filter_map(|(_, t)| footprint(b, t)).collect();
    let mut applied = applied_of(b, to, &instance_parts, &copied);
    if record.routing && !left.is_empty() {
        applied.extend(
            record.applied.iter().filter(|(_, h)| !h.starts_with(COMPONENT)).map(|(u, h)| (u.clone(), h.clone())),
        );
    }
    let now = if incomplete {
        record.revision.clone()
    } else {
        revision(b, from, &record.sheet, &members, record.routing)
    };
    let pairs: Vec<(String, String)> =
        record.pairs.iter().filter(|(s, _)| footprint(b, s).is_some()).cloned().collect();
    records[index] = Record { pairs, revision: now, applied, ..record };

    let items: Vec<String> = instance_parts.iter().map(|f| f.uuid.clone()).chain(copper).collect();
    group_items(b, ops, &records[index].group.clone(), &name, &items)?;
    Ok((changed, name, notes))
}
