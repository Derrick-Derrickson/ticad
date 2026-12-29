//! Paste, paste special, and paste between boards (T2.435,
//! REQ_UI_166, REQ_UI_167, REQ_BRD_112, REQ_BRD_113, ARCH_EDIT_004).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use ticad_core::ops::BoardPart;
use ticad_core::{new_uuid, Op};
use ticad_model::annot::Anchor;
use ticad_model::area::RoomBinding;
use ticad_model::board::{Board, Footprint, NetId, PadShape, TrackGeom};
use ticad_model::group::Group;
use ticad_model::units::{Point, Rect};
use ticad_model::item::ItemKind;
use ticad_model::read::{from_sexpr, translate_graphic};
use ticad_model::region::BendLine;
use ticad_model::Item;

use crate::duplicate::{board_has_uuid, split_reference};
use crate::reuse::append::{map_layers, remap_nets, NetOption, NetRemap, NetTarget};
use crate::transform::item_bbox;
use crate::{Engine, EngineError};

/// How footprint reference designators are handled on paste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RefMode {
    Keep,
    #[default]
    Reset,
}

/// How net assignments are handled on paste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetMode {
    #[default]
    Keep,
    Reset,
}

/// Options controlling [`paste`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PasteOptions {
    /// Target position (mm -> nm) for the pasted selection's bounding-box center.
    pub at: Option<Point>,
    /// Keep or renumber footprint reference designators.
    pub refs: RefMode,
    /// Keep net names (creating missing nets) or clear them.
    pub nets: NetMode,
    /// Place pasted items at their original coordinates.
    pub original_location: bool,
}

fn has_pasteable_items(b: &Board) -> bool {
    !b.footprints.is_empty()
        || !b.tracks.is_empty()
        || !b.vias.is_empty()
        || !b.zones.is_empty()
        || !b.graphics.is_empty()
        || !b.texts.is_empty()
        || !b.dimensions.is_empty()
        || !b.leaders.is_empty()
        || !b.tables.is_empty()
        || !b.barcodes.is_empty()
        || !b.fab_notes.is_empty()
        || !b.areas.is_empty()
        || !b.regions.is_empty()
        || !b.groups.is_empty()
}

fn selection_bbox(b: &Board) -> Rect {
    let mut r = Rect::EMPTY;
    for f in &b.footprints {
        r = r.union(&item_bbox(b, ItemKind::Footprint, &f.uuid));
    }
    for t in &b.tracks {
        r = r.union(&item_bbox(b, ItemKind::Track, &t.uuid));
    }
    for v in &b.vias {
        r = r.union(&item_bbox(b, ItemKind::Via, &v.uuid));
    }
    for z in &b.zones {
        r = r.union(&item_bbox(b, ItemKind::Zone, &z.uuid));
    }
    for g in &b.graphics {
        r = r.union(&item_bbox(b, ItemKind::Graphic, &g.uuid));
    }
    for t in &b.texts {
        r = r.union(&item_bbox(b, ItemKind::Text, &t.uuid));
    }
    for d in &b.dimensions {
        r = r.union(&item_bbox(b, ItemKind::Dimension, &d.uuid));
    }
    for l in &b.leaders {
        r = r.union(&item_bbox(b, ItemKind::Leader, &l.uuid));
    }
    for t in &b.tables {
        r = r.union(&item_bbox(b, ItemKind::Table, &t.uuid));
    }
    for bc in &b.barcodes {
        r = r.union(&item_bbox(b, ItemKind::Barcode, &bc.uuid));
    }
    for reg in &b.regions {
        r = r.union(&item_bbox(b, ItemKind::Region, &reg.uuid));
    }
    r
}

fn fresh_uuid(dst: &Board, used: &mut HashSet<String>) -> String {
    loop {
        let u = new_uuid();
        if !board_has_uuid(dst, &u) && used.insert(u.clone()) {
            return u;
        }
    }
}

fn next_reset_reference(taken: &mut HashSet<String>, original: &str) -> String {
    let (raw_prefix, _) = split_reference(original);
    let prefix = raw_prefix.trim_end_matches('?');
    let mut n = 1usize;
    loop {
        let candidate = format!("{prefix}{n}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

/// Gives each source net its destination id, numbering the nets that the board is to gain in the
/// order they are first asked for.
struct Nets<'a> {
    remap: NetRemap,
    dst: &'a Board,
    ids: HashMap<String, NetId>,
    new: Vec<String>,
}

impl Nets<'_> {
    fn id(&mut self, source: NetId) -> NetId {
        match self.remap.target(source) {
            NetTarget::NoNet => NetId::NONE,
            NetTarget::Existing(id) => *id,
            NetTarget::New(name) => {
                if let Some(id) = self.dst.net(name).or_else(|| self.ids.get(name).copied()) {
                    return id;
                }
                let id = NetId((self.dst.nets.len() + self.new.len()) as u32);
                self.new.push(name.clone());
                self.ids.insert(name.clone(), id);
                id
            }
        }
    }
}

/// Points an anchor at the copy of its item. An anchor to an item that is not copied is removed,
/// so the annotation stays where it was put.
fn reanchor(anchor: &mut Option<Anchor>, copies: &HashMap<String, String>) {
    *anchor = anchor.take().and_then(|mut a| {
        match &mut a {
            Anchor::Pad { uuid }
            | Anchor::TrackEnd { uuid, .. }
            | Anchor::Vertex { uuid, .. }
            | Anchor::ArcCentre { uuid } => *uuid = copies.get(uuid)?.clone(),
            Anchor::RefPoint { .. } => return None,
        }
        Some(a)
    });
}

/// `wanted`, or `wanted 2`, ... when the board has a group of that name.
fn free_group_name(dst: &Board, wanted: String) -> String {
    let mut name = wanted.clone();
    let mut n = 2usize;
    while dst.groups.iter().any(|g| g.name == name) {
        name = format!("{wanted} {n}");
        n += 1;
    }
    name
}

fn paste_footprint(
    f: &Footprint,
    new_uuid_str: String,
    new_ref: String,
    delta: Point,
    dst: &Board,
    used_uuids: &mut HashSet<String>,
    mut map_net: impl FnMut(NetId) -> NetId,
) -> Footprint {
    let mut fc = f.clone();
    let old_ref = f.reference.clone();
    fc.uuid = new_uuid_str;
    fc.reference = new_ref.clone();
    fc.locked = false;
    fc.pos = fc.pos + delta;

    if let Some(rf) = fc.field_mut("Reference") {
        rf.text = new_ref.clone();
    }

    for p in &mut fc.pads {
        p.uuid = fresh_uuid(dst, used_uuids);
        p.net = map_net(p.net);
        p.pos = p.pos + delta;
        if let PadShape::Custom { prims, .. } = &mut p.shape {
            for g in prims {
                translate_graphic(g, delta);
            }
        }
    }

    for g in &mut fc.graphics {
        if !g.uuid.is_empty() {
            g.uuid = fresh_uuid(dst, used_uuids);
        }
        g.net = map_net(g.net);
        translate_graphic(g, delta);
        if let ticad_model::board::GraphicGeom::Text { item, .. } = &mut g.geom
            && !old_ref.is_empty()
            && item.text == old_ref
        {
            item.text = new_ref.clone();
        }
    }

    for z in &mut fc.zones {
        z.uuid = fresh_uuid(dst, used_uuids);
        z.net = map_net(z.net);
    }

    for bc in &mut fc.barcodes {
        bc.uuid = fresh_uuid(dst, used_uuids);
    }

    fc
}

/// What a paste or an append did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    /// Objects added, not counting a group made to hold them.
    pub count: usize,
    /// Content left out for want of a layer, as `layer: count, ...`; empty when none.
    pub unmapped: String,
    /// Nets renamed to the net a matching component has, as `source->destination, ...`.
    pub renamed: String,
    /// The group made to hold the objects.
    pub group: Option<String>,
    /// Generators not carried over (their items are added as plain items), as `kind: count, ...`.
    pub generators: String,
    /// Room bindings left out because the group they name is not added, as a count.
    pub rooms_unbound: usize,
}

impl Pasted {
    /// What a reply adds about nets and layers; empty when there is nothing to say.
    pub fn notes(&self) -> String {
        let mut text = String::new();
        if !self.renamed.is_empty() {
            text.push_str(&format!("; nets taken from matching components: {}", self.renamed));
        }
        if !self.unmapped.is_empty() {
            text.push_str(&format!("; left out, the board has no such layer: {}", self.unmapped));
        }
        if !self.generators.is_empty() {
            text.push_str(&format!("; added as plain items, without their generator: {}", self.generators));
        }
        if self.rooms_unbound > 0 {
            text.push_str(&format!("; room bindings left out, their group is not added: {}", self.rooms_unbound));
        }
        text
    }
}

/// How [`insert_board`] adds a board.
pub(crate) struct Insert<'a> {
    /// Where the bounding-box centre goes; the source's own coordinates without one.
    pub at: Option<Point>,
    pub refs: RefMode,
    pub nets: &'a NetOption,
    /// Hold everything added in one group of this name.
    pub group: Option<String>,
}

/// Parse `.kicad_pcb` clipboard text and paste its items into `engine` as one commit.
///
/// Malformed or empty clipboard text is rejected whole before any state changes. Returns the
/// number of pasted top-level items.
pub fn paste(engine: &mut Engine, text: &str, options: PasteOptions) -> Result<usize, EngineError> {
    let nets = match options.nets {
        NetMode::Keep => NetOption::Keep,
        NetMode::Reset => NetOption::Reset,
    };
    paste_with(engine, text, options, &nets).map(|done| done.count)
}

/// [`paste`] with the net option of paste between boards (REQ_BRD_176), which replaces
/// `options.nets`.
pub fn paste_with(
    engine: &mut Engine,
    text: &str,
    options: PasteOptions,
    nets: &NetOption,
) -> Result<Pasted, EngineError> {
    if options.original_location && options.at.is_some() {
        return Err(EngineError(
            "cannot specify both 'at' and 'original_location'".into(),
        ));
    }
    if text.trim().is_empty() {
        return Err(EngineError("clipboard text is empty".into()));
    }

    let tree = ticad_sexpr::parse(text)
        .map_err(|e| EngineError(format!("invalid clipboard text: {e}")))?;
    let src = from_sexpr(&tree)
        .map_err(|e| EngineError(format!("invalid clipboard board text: {e}")))?;

    if !has_pasteable_items(&src) {
        return Err(EngineError("clipboard contains no pasteable items".into()));
    }

    insert_board(engine, src, Insert { at: options.at, refs: options.refs, nets, group: None })
}

/// Adds the content of `src` to the open board as one commit: on its layers, with its nets
/// remapped and fresh uuids. Paste and `reuse.append` both do this.
pub(crate) fn insert_board(engine: &mut Engine, mut src: Board, insert: Insert) -> Result<Pasted, EngineError> {
    let snap = engine.snapshot()?;
    let dst = &snap.board;
    let unmapped = map_layers(&mut src, dst);
    if !has_pasteable_items(&src) {
        return Err(EngineError(format!("nothing to add: the board has no layer for {unmapped}")));
    }

    let delta = if let Some(target) = insert.at {
        let bbox = selection_bbox(&src);
        let anchor = if bbox.is_empty() {
            Point::ZERO
        } else {
            bbox.center()
        };
        target - anchor
    } else {
        Point::ZERO
    };

    let mut nets = Nets {
        remap: remap_nets(&src, dst, insert.nets)?,
        dst,
        ids: HashMap::new(),
        new: Vec::new(),
    };
    let mut taken_refs: HashSet<String> =
        dst.footprints.iter().map(|f| f.reference.clone()).collect();
    let mut used_uuids = HashSet::new();
    let mut uuid_map: HashMap<String, String> = HashMap::new();
    let mut ops: Vec<Op> = Vec::new();

    let mut fps: Vec<&Footprint> = src.footprints.iter().collect();
    fps.sort_by(|a, c| {
        let (pa, na) = split_reference(&a.reference);
        let (pc, nc) = split_reference(&c.reference);
        (pa, na, a.reference.as_str(), a.uuid.as_str())
            .cmp(&(pc, nc, c.reference.as_str(), c.uuid.as_str()))
    });

    let mut lib_texts = dst.lib_texts.clone();
    for f in fps {
        let new_ref = match insert.refs {
            RefMode::Keep => f.reference.clone(),
            RefMode::Reset => next_reset_reference(&mut taken_refs, &f.reference),
        };
        let u = fresh_uuid(dst, &mut used_uuids);
        let fc = paste_footprint(f, u.clone(), new_ref, delta, dst, &mut used_uuids, |id| nets.id(id));
        let pads = f.pads.iter().zip(&fc.pads).map(|(old, new)| (&old.uuid, &new.uuid));
        let graphics = f.graphics.iter().zip(&fc.graphics).map(|(old, new)| (&old.uuid, &new.uuid));
        uuid_map.extend(pads.chain(graphics).map(|(old, new)| (old.clone(), new.clone())));
        if let Some(texts) = src.lib_texts.get(&f.uuid) {
            lib_texts.insert(u.clone(), texts.clone());
        }
        uuid_map.insert(f.uuid.clone(), u);
        ops.push(Op::Add(Item::Footprint(fc)));
    }

    for t in &src.tracks {
        let mut tc = t.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        tc.uuid = u.clone();
        tc.locked = false;
        tc.net = nets.id(t.net);
        match &mut tc.geom {
            TrackGeom::Segment { a, b } => {
                *a = *a + delta;
                *b = *b + delta;
            }
            TrackGeom::Arc { start, mid, end } => {
                *start = *start + delta;
                *mid = *mid + delta;
                *end = *end + delta;
            }
        }
        uuid_map.insert(t.uuid.clone(), u);
        ops.push(Op::Add(Item::Track(tc)));
    }

    for v in &src.vias {
        let mut vc = v.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        vc.uuid = u.clone();
        vc.locked = false;
        vc.net = nets.id(v.net);
        vc.pos = vc.pos + delta;
        uuid_map.insert(v.uuid.clone(), u);
        ops.push(Op::Add(Item::Via(vc)));
    }

    let mut cutouts = dst.zone_cutouts.clone();
    let mut fill_styles = dst.zone_fill_styles.clone();
    let mut degassing = dst.zone_degassing.clone();
    for z in &src.zones {
        let mut zc = z.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        zc.uuid = u.clone();
        zc.net = nets.id(z.net);
        for ring in &mut zc.outline {
            for p in ring.iter_mut() {
                *p = *p + delta;
            }
        }
        if !zc.fills.is_empty() {
            zc.fills = Arc::new(
                zc.fills
                    .iter()
                    .map(|(l, ring)| (*l, ring.iter().map(|&p| p + delta).collect()))
                    .collect(),
            );
        }
        if let Some(rings) = src.zone_cutouts.get(&z.uuid) {
            let moved = rings.iter().map(|(l, ring)| (*l, ring.iter().map(|&p| p + delta).collect()));
            cutouts.insert(u.clone(), moved.collect());
        }
        if let Some(style) = src.zone_fill_styles.get(&z.uuid) {
            fill_styles.insert(u.clone(), *style);
        }
        if let Some(d) = src.zone_degassing.get(&z.uuid) {
            degassing.insert(u.clone(), *d);
        }
        uuid_map.insert(z.uuid.clone(), u);
        ops.push(Op::Add(Item::Zone(zc)));
    }

    for g in &src.graphics {
        let mut gc = g.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        gc.uuid = u.clone();
        gc.net = nets.id(g.net);
        translate_graphic(&mut gc, delta);
        uuid_map.insert(g.uuid.clone(), u);
        ops.push(Op::Add(Item::Graphic(gc)));
    }

    for t in &src.texts {
        let mut tc = t.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        tc.uuid = u.clone();
        tc.at = tc.at + delta;
        uuid_map.insert(t.uuid.clone(), u);
        ops.push(Op::Add(Item::Text(tc)));
    }

    for t in &src.tables {
        let mut tc = t.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        tc.uuid = u.clone();
        tc.at = tc.at + delta;
        uuid_map.insert(t.uuid.clone(), u);
        ops.push(Op::Add(Item::Table(tc)));
    }

    for bc in &src.barcodes {
        let mut bcc = bc.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        bcc.uuid = u.clone();
        bcc.at = bcc.at + delta;
        uuid_map.insert(bc.uuid.clone(), u);
        ops.push(Op::Add(Item::Barcode(bcc)));
    }

    for fn_ in &src.fab_notes {
        let mut fnc = fn_.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        fnc.uuid = u.clone();
        uuid_map.insert(fn_.uuid.clone(), u);
        ops.push(Op::Add(Item::FabNote(fnc)));
    }

    for a in &src.areas {
        let mut ac = a.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        ac.uuid = u.clone();
        uuid_map.insert(a.uuid.clone(), u);
        ops.push(Op::Add(Item::Area(ac)));
    }

    for r in &src.regions {
        let mut rc = r.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        rc.uuid = u.clone();
        for p in &mut rc.outline {
            *p = *p + delta;
        }
        uuid_map.insert(r.uuid.clone(), u);
        ops.push(Op::Add(Item::Region(rc)));
    }

    for d in &src.dimensions {
        let mut dc = d.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        dc.uuid = u.clone();
        dc.last[0] = dc.last[0] + delta;
        dc.last[1] = dc.last[1] + delta;
        dc.last_c = dc.last_c + delta;
        for anchor in [&mut dc.a, &mut dc.b, &mut dc.c] {
            reanchor(anchor, &uuid_map);
        }
        uuid_map.insert(d.uuid.clone(), u);
        ops.push(Op::Add(Item::Dimension(dc)));
    }

    for l in &src.leaders {
        let mut lc = l.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        lc.uuid = u.clone();
        lc.callout.at = lc.callout.at + delta;
        lc.last = lc.last + delta;
        reanchor(&mut lc.target, &uuid_map);
        uuid_map.insert(l.uuid.clone(), u);
        ops.push(Op::Add(Item::Leader(lc)));
    }

    // Every group has its new uuid before any lists its members, so nested groups stay nested.
    for g in &src.groups {
        let u = fresh_uuid(dst, &mut used_uuids);
        uuid_map.insert(g.uuid.clone(), u);
    }
    for g in &src.groups {
        let mut gc = g.clone();
        gc.uuid = uuid_map[&g.uuid].clone();
        gc.members = g
            .members
            .iter()
            .filter_map(|m| uuid_map.get(m).cloned())
            .collect();
        ops.push(Op::Add(Item::Group(gc)));
    }

    let count = ops.len();
    let group = insert.group.map(|wanted| {
        let held: HashSet<&String> = ops
            .iter()
            .filter_map(|op| match op {
                Op::Add(Item::Group(g)) => Some(&g.members),
                _ => None,
            })
            .flatten()
            .collect();
        let members = ops
            .iter()
            .filter_map(|op| match op {
                Op::Add(item) => Some(item.uuid().to_owned()),
                _ => None,
            })
            .filter(|u| !held.contains(u))
            .collect();
        let name = free_group_name(dst, wanted);
        let uuid = fresh_uuid(dst, &mut used_uuids);
        ops.push(Op::Add(Item::Group(Group { name: name.clone(), uuid, members })));
        name
    });

    // Wire bonds join pads, so they follow the footprints and are not group members.
    let mut bonds = 0;
    for w in &src.wire_bonds {
        let (Some(die), Some(finger)) = (uuid_map.get(&w.die_pad), uuid_map.get(&w.finger_pad)) else { continue };
        let mut wc = w.clone();
        wc.uuid = fresh_uuid(dst, &mut used_uuids);
        wc.die_pad = die.clone();
        wc.finger_pad = finger.clone();
        wc.net = nets.id(w.net);
        ops.push(Op::Add(Item::WireBond(wc)));
        bonds += 1;
    }

    // Rooms are bound by the uuid of their keep-out zone, and a room of a group names that group.
    let mut rooms = dst.rooms.clone();
    let mut rooms_unbound = 0;
    for z in &src.zones {
        let (Some(binding), Some(zone)) = (src.rooms.get(&z.uuid), uuid_map.get(&z.uuid)) else { continue };
        let binding = match binding {
            RoomBinding::Group(g) => uuid_map.get(g).cloned().map(RoomBinding::Group),
            other => Some(other.clone()),
        };
        match binding {
            Some(binding) => {
                rooms.insert(zone.clone(), binding);
            }
            None => rooms_unbound += 1,
        }
    }
    let mut bend_lines = dst.bend_lines.clone();
    for bend in &src.bend_lines {
        let Some(region) = uuid_map.get(&bend.region) else { continue };
        let line = (bend.line.0 + delta, bend.line.1 + delta);
        bend_lines.push(BendLine { region: region.clone(), line, ..bend.clone() });
    }
    // A generator's parameters hold its own positions, layers and names, which are not mapped.
    let mut generators: BTreeMap<&str, usize> = BTreeMap::new();
    for g in src.generated.iter().filter(|g| g.members.iter().any(|m| uuid_map.contains_key(m))) {
        *generators.entry(&g.kind).or_default() += 1;
    }
    let generators: Vec<String> = generators.iter().map(|(kind, n)| format!("{kind}: {n}")).collect();
    if rooms != dst.rooms {
        ops.push(Op::SetRooms(rooms));
    }

    // The tables kept beside the items, keyed by their uuids.
    let parts = [
        (cutouts != dst.zone_cutouts).then_some(BoardPart::ZoneCutouts(cutouts)),
        (fill_styles != dst.zone_fill_styles).then_some(BoardPart::ZoneFillStyles(fill_styles)),
        (degassing != dst.zone_degassing).then_some(BoardPart::ZoneDegassing(degassing)),
        (lib_texts != dst.lib_texts).then_some(BoardPart::LibTexts(lib_texts)),
        (bend_lines != dst.bend_lines).then_some(BoardPart::BendLines(bend_lines)),
    ];
    ops.extend(parts.into_iter().flatten().map(Op::SetBoardPart));

    let renamed: Vec<String> =
        nets.remap.through_components().iter().map(|(from, to)| format!("{from}->{to}")).collect();
    for name in &nets.new {
        engine.s_mut()?.board.intern_net(name);
    }
    if let Err(e) = engine.apply(ops) {
        let _ = engine.s_mut().map(|s| s.discard_new_nets());
        return Err(e);
    }

    let renamed = renamed.join(", ");
    Ok(Pasted { count: count + bonds, unmapped, renamed, group, generators: generators.join(", "), rooms_unbound })
}
