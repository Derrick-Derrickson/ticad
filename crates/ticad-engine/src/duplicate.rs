//! Duplicate selection with reference designator increment (T2.436, REQ_BRD_111, ARCH_EDIT_004).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::board::{Board, Footprint, GraphicGeom, NetId, PadShape, TrackGeom};
use ticad_model::read::translate_graphic;
use ticad_model::units::Point;
use ticad_model::Item;

use crate::EngineError;

/// Split a reference designator into `(prefix, trailing_number)`.
/// If there are no trailing ASCII digits, returns `(reference, 0)`.
pub(crate) fn split_reference(reference: &str) -> (&str, usize) {
    let split = reference
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + reference[i..].chars().next().map_or(0, char::len_utf8));
    if split == reference.len() {
        return (reference, 0);
    }
    match reference[split..].parse::<usize>() {
        Ok(n) => (&reference[..split], n),
        Err(_) => (reference, 0),
    }
}

/// Pick the next free reference designator with the same prefix, skipping taken numbers,
/// and mark it taken so no duplicate reference can result.
pub(crate) fn next_free_reference(taken: &mut HashSet<String>, original: &str) -> String {
    let (prefix, num) = split_reference(original);
    let mut n = num.saturating_add(1).max(1);
    loop {
        let candidate = format!("{prefix}{n}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

pub(crate) fn board_has_uuid(b: &Board, uuid: &str) -> bool {
    b.footprints.iter().any(|x| x.uuid == uuid)
        || b.tracks.iter().any(|x| x.uuid == uuid)
        || b.vias.iter().any(|x| x.uuid == uuid)
        || b.zones.iter().any(|x| x.uuid == uuid)
        || b.graphics.iter().any(|x| x.uuid == uuid)
        || b.texts.iter().any(|x| x.uuid == uuid)
        || b.dimensions.iter().any(|x| x.uuid == uuid)
        || b.leaders.iter().any(|x| x.uuid == uuid)
        || b.tables.iter().any(|x| x.uuid == uuid)
        || b.groups.iter().any(|x| x.uuid == uuid)
        || b.areas.iter().any(|x| x.uuid == uuid)
        || b.barcodes.iter().any(|x| x.uuid == uuid)
        || b.fab_notes.iter().any(|x| x.uuid == uuid)
        || b.regions.iter().any(|x| x.uuid == uuid)
}

pub(crate) fn duplicate_footprint(
    f: &Footprint,
    new_ref: String,
    delta: Point,
) -> Footprint {
    let mut fc = f.clone();
    let old_ref = f.reference.clone();
    fc.uuid = new_uuid();
    fc.reference = new_ref.clone();
    fc.locked = false;
    fc.pos = fc.pos + delta;

    if let Some(rf) = fc.field_mut("Reference") {
        rf.text = new_ref.clone();
    }

    for p in &mut fc.pads {
        p.uuid = new_uuid();
        p.net = NetId::NONE;
        p.pos = p.pos + delta;
        if let PadShape::Custom { prims, .. } = &mut p.shape {
            for g in prims {
                translate_graphic(g, delta);
            }
        }
    }

    for g in &mut fc.graphics {
        if !g.uuid.is_empty() {
            g.uuid = new_uuid();
        }
        g.net = NetId::NONE;
        translate_graphic(g, delta);
        if let GraphicGeom::Text { item, .. } = &mut g.geom
            && !old_ref.is_empty()
            && item.text == old_ref
        {
            item.text = new_ref.clone();
        }
    }

    for z in &mut fc.zones {
        z.uuid = new_uuid();
        z.net = NetId::NONE;
    }

    for bc in &mut fc.barcodes {
        bc.uuid = new_uuid();
    }

    fc
}

/// Duplicate the selected board items (by UUID) in place or at `delta`, returning operations for
/// one commit. Each copied footprint takes the next free reference with the same prefix; copied
/// tracks, vias, and board zones keep their nets, while copied footprint pads have none.
pub fn duplicate(
    snapshot: &Snapshot,
    selection: &[String],
    delta: Point,
) -> Result<Vec<Op>, EngineError> {
    if selection.is_empty() {
        return Err(EngineError("give at least one object to duplicate".into()));
    }

    let b = &snapshot.board;
    let mut selected = HashSet::with_capacity(selection.len());
    for uuid in selection {
        if !board_has_uuid(b, uuid) {
            return Err(EngineError(format!("no board object {uuid}")));
        }
        selected.insert(uuid.as_str());
    }

    let mut taken: HashSet<String> = b.footprints.iter().map(|f| f.reference.clone()).collect();
    let mut uuid_map: HashMap<String, String> = HashMap::new();
    let mut ops: Vec<Op> = Vec::new();

    // Sort selected footprints deterministically by (prefix, number, full reference, uuid)
    // so reference assignment does not depend on selection slice order.
    let mut fps: Vec<&Footprint> = b
        .footprints
        .iter()
        .filter(|f| selected.contains(f.uuid.as_str()))
        .collect();
    fps.sort_by(|a, c| {
        let (pa, na) = split_reference(&a.reference);
        let (pc, nc) = split_reference(&c.reference);
        (pa, na, a.reference.as_str(), a.uuid.as_str())
            .cmp(&(pc, nc, c.reference.as_str(), c.uuid.as_str()))
    });

    for f in fps {
        let new_ref = next_free_reference(&mut taken, &f.reference);
        let fc = duplicate_footprint(f, new_ref, delta);
        uuid_map.insert(f.uuid.clone(), fc.uuid.clone());
        ops.push(Op::Add(Item::Footprint(fc)));
    }

    duplicate_non_footprints(b, &selected, delta, &mut uuid_map, &mut ops);
    Ok(ops)
}

/// Duplicate all selected non-footprint items by `delta`, recording UUID mappings and pushing
/// `Op::Add` operations into `ops`.
pub(crate) fn duplicate_non_footprints(
    b: &Board,
    selected: &HashSet<&str>,
    delta: Point,
    uuid_map: &mut HashMap<String, String>,
    ops: &mut Vec<Op>,
) {

    for t in &b.tracks {
        if selected.contains(t.uuid.as_str()) {
            let mut tc = t.clone();
            tc.uuid = new_uuid();
            tc.locked = false;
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
            uuid_map.insert(t.uuid.clone(), tc.uuid.clone());
            ops.push(Op::Add(Item::Track(tc)));
        }
    }

    for v in &b.vias {
        if selected.contains(v.uuid.as_str()) {
            let mut vc = v.clone();
            vc.uuid = new_uuid();
            vc.locked = false;
            vc.pos = vc.pos + delta;
            uuid_map.insert(v.uuid.clone(), vc.uuid.clone());
            ops.push(Op::Add(Item::Via(vc)));
        }
    }

    for z in &b.zones {
        if selected.contains(z.uuid.as_str()) {
            let mut zc = z.clone();
            zc.uuid = new_uuid();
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
            uuid_map.insert(z.uuid.clone(), zc.uuid.clone());
            ops.push(Op::Add(Item::Zone(zc)));
        }
    }

    for g in &b.graphics {
        if selected.contains(g.uuid.as_str()) {
            let mut gc = g.clone();
            gc.uuid = new_uuid();
            translate_graphic(&mut gc, delta);
            uuid_map.insert(g.uuid.clone(), gc.uuid.clone());
            ops.push(Op::Add(Item::Graphic(gc)));
        }
    }

    for t in &b.texts {
        if selected.contains(t.uuid.as_str()) {
            let mut tc = t.clone();
            tc.uuid = new_uuid();
            tc.at = tc.at + delta;
            uuid_map.insert(t.uuid.clone(), tc.uuid.clone());
            ops.push(Op::Add(Item::Text(tc)));
        }
    }

    for d in &b.dimensions {
        if selected.contains(d.uuid.as_str()) {
            let mut dc = d.clone();
            dc.uuid = new_uuid();
            dc.last[0] = dc.last[0] + delta;
            dc.last[1] = dc.last[1] + delta;
            dc.last_c = dc.last_c + delta;
            uuid_map.insert(d.uuid.clone(), dc.uuid.clone());
            ops.push(Op::Add(Item::Dimension(dc)));
        }
    }

    for l in &b.leaders {
        if selected.contains(l.uuid.as_str()) {
            let mut lc = l.clone();
            lc.uuid = new_uuid();
            lc.callout.at = lc.callout.at + delta;
            lc.last = lc.last + delta;
            uuid_map.insert(l.uuid.clone(), lc.uuid.clone());
            ops.push(Op::Add(Item::Leader(lc)));
        }
    }

    for t in &b.tables {
        if selected.contains(t.uuid.as_str()) {
            let mut tc = t.clone();
            tc.uuid = new_uuid();
            tc.at = tc.at + delta;
            uuid_map.insert(t.uuid.clone(), tc.uuid.clone());
            ops.push(Op::Add(Item::Table(tc)));
        }
    }

    for bc in &b.barcodes {
        if selected.contains(bc.uuid.as_str()) {
            let mut bcc = bc.clone();
            bcc.uuid = new_uuid();
            bcc.at = bcc.at + delta;
            uuid_map.insert(bc.uuid.clone(), bcc.uuid.clone());
            ops.push(Op::Add(Item::Barcode(bcc)));
        }
    }

    for fn_ in &b.fab_notes {
        if selected.contains(fn_.uuid.as_str()) {
            let mut fnc = fn_.clone();
            fnc.uuid = new_uuid();
            uuid_map.insert(fn_.uuid.clone(), fnc.uuid.clone());
            ops.push(Op::Add(Item::FabNote(fnc)));
        }
    }

    for a in &b.areas {
        if selected.contains(a.uuid.as_str()) {
            let mut ac = a.clone();
            ac.uuid = new_uuid();
            uuid_map.insert(a.uuid.clone(), ac.uuid.clone());
            ops.push(Op::Add(Item::Area(ac)));
        }
    }

    for r in &b.regions {
        if selected.contains(r.uuid.as_str()) {
            let mut rc = r.clone();
            rc.uuid = new_uuid();
            for p in &mut rc.outline {
                *p = *p + delta;
            }
            uuid_map.insert(r.uuid.clone(), rc.uuid.clone());
            ops.push(Op::Add(Item::Region(rc)));
        }
    }

    for g in &b.groups {
        if selected.contains(g.uuid.as_str()) {
            let mut gc = g.clone();
            gc.uuid = new_uuid();
            gc.members = g
                .members
                .iter()
                .filter_map(|m| uuid_map.get(m).cloned())
                .collect();
            ops.push(Op::Add(Item::Group(gc)));
        }
    }
}
