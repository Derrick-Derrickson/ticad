//! Paste, paste special, and paste between boards (T2.435,
//! REQ_UI_166, REQ_UI_167, REQ_BRD_112, REQ_BRD_113, ARCH_EDIT_004).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use ticad_core::{new_uuid, Op};
use ticad_model::board::{Board, Footprint, NetId, PadShape, TrackGeom};
use ticad_model::units::{Point, Rect};
use ticad_model::item::ItemKind;
use ticad_model::read::{from_sexpr, translate_graphic};
use ticad_model::Item;

use crate::duplicate::{board_has_uuid, split_reference};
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

fn resolve_net_id(
    src: &Board,
    dst: &Board,
    src_net: NetId,
    mode: NetMode,
    extra_nets: &mut HashMap<String, NetId>,
    pending_new_nets: &mut Vec<String>,
) -> NetId {
    if mode == NetMode::Reset {
        return NetId::NONE;
    }
    let name = src.net_name(src_net);
    if name.is_empty() {
        return NetId::NONE;
    }
    if let Some(id) = dst.net(name) {
        return id;
    }
    if let Some(&id) = extra_nets.get(name) {
        return id;
    }
    let id = NetId((dst.nets.len() + pending_new_nets.len()) as u32);
    pending_new_nets.push(name.to_owned());
    extra_nets.insert(name.to_owned(), id);
    id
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

/// Parse `.kicad_pcb` clipboard text and paste its items into `engine` as one commit.
///
/// Malformed or empty clipboard text is rejected whole before any state changes. Returns the
/// number of pasted top-level items.
pub fn paste(engine: &mut Engine, text: &str, options: PasteOptions) -> Result<usize, EngineError> {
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

    let delta = if options.original_location {
        Point::ZERO
    } else if let Some(target) = options.at {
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

    let snap = engine.snapshot()?;
    let dst = &snap.board;

    let mut taken_refs: HashSet<String> =
        dst.footprints.iter().map(|f| f.reference.clone()).collect();
    let mut used_uuids = HashSet::new();
    let mut uuid_map: HashMap<String, String> = HashMap::new();
    let mut extra_nets: HashMap<String, NetId> = HashMap::new();
    let mut pending_new_nets: Vec<String> = Vec::new();
    let mut ops: Vec<Op> = Vec::new();

    let mut fps: Vec<&Footprint> = src.footprints.iter().collect();
    fps.sort_by(|a, c| {
        let (pa, na) = split_reference(&a.reference);
        let (pc, nc) = split_reference(&c.reference);
        (pa, na, a.reference.as_str(), a.uuid.as_str())
            .cmp(&(pc, nc, c.reference.as_str(), c.uuid.as_str()))
    });

    for f in fps {
        let new_ref = match options.refs {
            RefMode::Keep => f.reference.clone(),
            RefMode::Reset => next_reset_reference(&mut taken_refs, &f.reference),
        };
        let u = fresh_uuid(dst, &mut used_uuids);
        let fc = paste_footprint(f, u.clone(), new_ref, delta, dst, &mut used_uuids, |id| {
            resolve_net_id(&src, dst, id, options.nets, &mut extra_nets, &mut pending_new_nets)
        });
        uuid_map.insert(f.uuid.clone(), u);
        ops.push(Op::Add(Item::Footprint(fc)));
    }

    for t in &src.tracks {
        let mut tc = t.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        tc.uuid = u.clone();
        tc.locked = false;
        tc.net = resolve_net_id(
            &src,
            dst,
            t.net,
            options.nets,
            &mut extra_nets,
            &mut pending_new_nets,
        );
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
        vc.net = resolve_net_id(
            &src,
            dst,
            v.net,
            options.nets,
            &mut extra_nets,
            &mut pending_new_nets,
        );
        vc.pos = vc.pos + delta;
        uuid_map.insert(v.uuid.clone(), u);
        ops.push(Op::Add(Item::Via(vc)));
    }

    for z in &src.zones {
        let mut zc = z.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        zc.uuid = u.clone();
        zc.net = resolve_net_id(
            &src,
            dst,
            z.net,
            options.nets,
            &mut extra_nets,
            &mut pending_new_nets,
        );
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
        uuid_map.insert(z.uuid.clone(), u);
        ops.push(Op::Add(Item::Zone(zc)));
    }

    for g in &src.graphics {
        let mut gc = g.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        gc.uuid = u.clone();
        gc.net = resolve_net_id(
            &src,
            dst,
            g.net,
            options.nets,
            &mut extra_nets,
            &mut pending_new_nets,
        );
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

    for d in &src.dimensions {
        let mut dc = d.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        dc.uuid = u.clone();
        dc.last[0] = dc.last[0] + delta;
        dc.last[1] = dc.last[1] + delta;
        dc.last_c = dc.last_c + delta;
        uuid_map.insert(d.uuid.clone(), u);
        ops.push(Op::Add(Item::Dimension(dc)));
    }

    for l in &src.leaders {
        let mut lc = l.clone();
        let u = fresh_uuid(dst, &mut used_uuids);
        lc.uuid = u.clone();
        lc.callout.at = lc.callout.at + delta;
        lc.last = lc.last + delta;
        uuid_map.insert(l.uuid.clone(), u);
        ops.push(Op::Add(Item::Leader(lc)));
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

    for g in &src.groups {
        let mut gc = g.clone();
        gc.uuid = fresh_uuid(dst, &mut used_uuids);
        gc.members = g
            .members
            .iter()
            .filter_map(|m| uuid_map.get(m).cloned())
            .collect();
        ops.push(Op::Add(Item::Group(gc)));
    }

    let count = ops.len();
    for name in &pending_new_nets {
        engine.s_mut()?.board.intern_net(name);
    }
    if let Err(e) = engine.apply(ops) {
        let _ = engine.s_mut().map(|s| s.discard_new_nets());
        return Err(e);
    }

    Ok(count)
}
