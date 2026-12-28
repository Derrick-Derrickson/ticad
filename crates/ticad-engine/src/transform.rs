//! Numeric move and rotate operations for arbitrary selections (T2.438, REQ_BRD_089,
//! REQ_BRD_091, REQ_BRD_092, ARCH_PLACE_001).

use std::collections::HashSet;
use std::sync::Arc;
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::mech_owner::skip_owned;
use ticad_core::ops::{find_item, norm_angle, BoardPart, ItemRef};
use ticad_core::{Op, Snapshot};
use ticad_model::annot::Anchor;
use ticad_model::board::{Board, Graphic, GraphicGeom, PadShape, Shape, TrackGeom, Zone};
use ticad_model::geom::{graphic_bbox, pad_bbox, track_bbox};
use ticad_model::item::{Item, ItemKind};
use ticad_model::numeric::{parse_length, LengthUnit, Udeg, UDEG_PER_DEG};
use ticad_model::read::translate_graphic;
use ticad_model::units::{Point, Rect};

use crate::EngineError;

/// Target for `edit.move`: absolute board position or relative offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveTarget {
    Absolute(Point),
    Relative(Point),
}

/// Direction for `edit.rotate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotateDirection {
    Cw,
    Ccw,
}

/// Pivot mode for `edit.rotate` and `edit.rotate_by`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotatePivot {
    /// Rotate each selected item about its own origin or anchor.
    Origin,
    /// Rotate the entire selection about the selection's bounding-box centre.
    Centre,
}

fn parse_angle_deg(raw: &str) -> Result<f64, EngineError> {
    let s = raw.trim();
    let s = s.strip_suffix("deg").or_else(|| s.strip_suffix('°')).unwrap_or(s).trim();
    let deg: f64 = s
        .parse()
        .map_err(|_| EngineError(format!("invalid angle '{raw}': expected degrees")))?;
    if !deg.is_finite() {
        return Err(EngineError(format!("invalid angle '{raw}': must be finite")));
    }
    Ok(deg)
}

fn parse_len(raw: &str, default_unit: LengthUnit) -> Result<i64, EngineError> {
    parse_length(raw.trim(), default_unit)
        .map_err(|e| EngineError(format!("invalid length '{}': {e}", raw.trim())))
}

/// Parse a Cartesian (`X,Y` or `+DX,+DY`) or polar (`R<ANGLE` or `+R<ANGLE`) coordinate string.
/// A leading `+` marks the coordinates as relative; when `force_relative` is true, unprefixed
/// coordinates are also treated as relative. Bare numbers without a unit suffix are interpreted
/// in `default_unit`.
pub fn parse_move_target_with_unit(
    raw: &str,
    force_relative: bool,
    default_unit: LengthUnit,
) -> Result<MoveTarget, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError(
            "expected coordinates: X,Y, +DX,+DY, or +R<ANGLE".into(),
        ));
    }

    let (is_rel, rest) = if let Some(after_plus) = trimmed.strip_prefix('+') {
        // Keep a single leading '+' for parse_length when the next char is a digit or '.',
        // but strip it if followed by another sign (e.g. "+-5,+10") or for polar parsing.
        let body = if after_plus.starts_with(['+', '-']) || trimmed.contains('<') {
            after_plus
        } else {
            trimmed
        };
        (true, body)
    } else {
        (force_relative, trimmed)
    };

    if let Some((r_str, a_str)) = rest.split_once('<') {
        if a_str.contains('<') {
            return Err(EngineError(format!(
                "invalid polar coordinates '{trimmed}': multiple '<'"
            )));
        }
        let r_nm = parse_len(r_str, default_unit)?;
        let angle_deg = parse_angle_deg(a_str)?;
        let pt = Point::new(r_nm, 0).rotated(angle_deg);
        return Ok(if is_rel {
            MoveTarget::Relative(pt)
        } else {
            MoveTarget::Absolute(pt)
        });
    }

    if let Some((x_str, y_str)) = rest.split_once(',') {
        if y_str.contains(',') {
            return Err(EngineError(format!(
                "invalid Cartesian coordinates '{trimmed}': expected two values"
            )));
        }
        let x_nm = parse_len(x_str, default_unit)?;
        let y_nm = parse_len(y_str, default_unit)?;
        let pt = Point::new(x_nm, y_nm);
        return Ok(if is_rel {
            MoveTarget::Relative(pt)
        } else {
            MoveTarget::Absolute(pt)
        });
    }

    Err(EngineError(format!(
        "invalid coordinates '{trimmed}': expected X,Y, +DX,+DY, or +R<ANGLE"
    )))
}

/// Parse a Cartesian (`X,Y` or `+DX,+DY`) or polar (`R<ANGLE` or `+R<ANGLE`) coordinate string,
/// interpreting unsuffixed numbers in millimetres.
pub fn parse_move_target(raw: &str, force_relative: bool) -> Result<MoveTarget, EngineError> {
    parse_move_target_with_unit(raw, force_relative, LengthUnit::Mm)
}

pub(crate) fn find_target(b: &Board, uuid: &str) -> Result<Option<ItemKind>, EngineError> {
    for kind in ItemKind::ALL {
        if find_item(b, &ItemRef::new(kind, uuid)).is_some() {
            return Ok(Some(kind));
        }
    }
    Ok(None)
}

pub(crate) fn collect_targets(b: &Board, selection: &[String]) -> Result<Vec<(ItemKind, String)>, EngineError> {
    if selection.is_empty() {
        return Err(EngineError(
            "nothing selected; select objects or pass their UUIDs or references".into(),
        ));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut stack: Vec<String> = selection.iter().rev().cloned().collect();

    while let Some(uuid) = stack.pop() {
        if !seen.insert(uuid.clone()) {
            continue;
        }
        let Some(kind) = find_target(b, &uuid)? else {
            return Err(EngineError(format!("no board object {uuid}")));
        };
        if is_locked(b, &uuid) {
            return Err(EngineError(format!(
                "{} is locked",
                describe_item(b, Some(kind), &uuid)
            )));
        }
        match kind {
            ItemKind::Group => {
                if let Some(g) = b.groups.iter().find(|g| g.uuid == uuid) {
                    for m in g.members.iter().rev() {
                        stack.push(m.clone());
                    }
                }
            }
            ItemKind::Pad => {
                return Err(EngineError(format!(
                    "cannot transform pad {uuid}: transform its parent footprint instead"
                )));
            }
            ItemKind::Stackup
            | ItemKind::Padstack
            | ItemKind::PadShape
            | ItemKind::Variant
            | ItemKind::FabNote
            | ItemKind::Area => {
                return Err(EngineError(format!(
                    "cannot transform {} {uuid}",
                    kind.name()
                )));
            }
            _ => out.push((kind, uuid)),
        }
    }

    if out.is_empty() {
        return Err(EngineError("selection contains no movable objects".into()));
    }
    check_anchored_dimensions(b, &out)?;
    Ok(out)
}

fn anchor_owner_uuid(b: &Board, a: &Anchor) -> Option<String> {
    match a {
        Anchor::Pad { uuid } => b
            .footprints
            .iter()
            .find(|f| f.pads.iter().any(|p| p.uuid == *uuid))
            .map(|f| f.uuid.clone()),
        Anchor::TrackEnd { uuid, .. } => Some(uuid.clone()),
        Anchor::Vertex { uuid, .. } => {
            if b.graphics.iter().any(|g| g.uuid == *uuid) {
                Some(uuid.clone())
            } else {
                b.footprints
                    .iter()
                    .find(|f| f.graphics.iter().any(|g| g.uuid == *uuid))
                    .map(|f| f.uuid.clone())
            }
        }
        Anchor::ArcCentre { uuid } => {
            if b.tracks.iter().any(|t| t.uuid == *uuid)
                || b.graphics.iter().any(|g| g.uuid == *uuid)
            {
                Some(uuid.clone())
            } else {
                b.footprints
                    .iter()
                    .find(|f| f.graphics.iter().any(|g| g.uuid == *uuid))
                    .map(|f| f.uuid.clone())
            }
        }
        Anchor::RefPoint { .. } => None,
    }
}

/// Refuse transforming a dimension whose anchors still resolve unless every anchor's owning item
/// is also in the selection; otherwise `Dimension::layout()` keeps using the unmoved anchors and
/// the transform would have no visible effect.
fn check_anchored_dimensions(
    b: &Board,
    targets: &[(ItemKind, String)],
) -> Result<(), EngineError> {
    let target_uuids: HashSet<&str> = targets.iter().map(|(_, u)| u.as_str()).collect();
    for (kind, uuid) in targets {
        if *kind != ItemKind::Dimension {
            continue;
        }
        let d = b.dimensions.iter().find(|d| d.uuid == *uuid).unwrap();
        if d.anchored_points(b).is_none() {
            continue;
        }
        for anchor in [&d.a, &d.b, &d.c].into_iter().flatten() {
            let Some(owner) = anchor_owner_uuid(b, anchor) else {
                continue;
            };
            if !target_uuids.contains(owner.as_str()) {
                return Err(EngineError(format!(
                    "cannot transform anchored dimension {uuid} without its anchor targets"
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn item_bbox(b: &Board, kind: ItemKind, uuid: &str) -> Rect {
    match kind {
        ItemKind::Footprint => {
            let f = &b.footprints[b.footprints.by_uuid(uuid).unwrap()];
            let mut r = Rect::from_points(f.pos, f.pos);
            for p in &f.pads {
                r = r.union(&pad_bbox(p));
            }
            for g in &f.graphics {
                r = r.union(&graphic_bbox(g));
            }
            r
        }
        ItemKind::Track => track_bbox(&b.tracks[b.tracks.by_uuid(uuid).unwrap()]),
        ItemKind::Via => {
            let v = &b.vias[b.vias.by_uuid(uuid).unwrap()];
            Rect::from_points(v.pos, v.pos).inflate(v.size / 2)
        }
        ItemKind::Zone => {
            let z = b.zones.iter().find(|z| z.uuid == uuid).unwrap();
            let mut r = Rect::EMPTY;
            for ring in &z.outline {
                for &p in ring {
                    r.add_point(p);
                }
            }
            r
        }
        ItemKind::Graphic => graphic_bbox(b.graphics.iter().find(|g| g.uuid == uuid).unwrap()),
        ItemKind::Text => {
            let t = b.texts.iter().find(|t| t.uuid == uuid).unwrap();
            Rect::from_points(t.at, t.at)
        }
        ItemKind::Dimension => {
            let d = b.dimensions.iter().find(|d| d.uuid == uuid).unwrap();
            let mut r = Rect::from_points(d.last[0], d.last[1]);
            r.add_point(d.last_c);
            r
        }
        ItemKind::Leader => {
            let l = b.leaders.iter().find(|l| l.uuid == uuid).unwrap();
            Rect::from_points(l.callout.at, l.last)
        }
        ItemKind::WireBond => {
            let w = b.wire_bonds.iter().find(|w| w.uuid == uuid).unwrap();
            w.endpoints(b).map(|(a, c)| Rect::from_points(a, c)).unwrap_or(Rect::EMPTY)
        }
        ItemKind::Table => {
            let t = b.tables.iter().find(|t| t.uuid == uuid).unwrap();
            let w: i64 = t.column_widths.iter().sum();
            let h: i64 = t.row_heights.iter().sum();
            Rect::from_points(t.at, t.at + Point::new(w, h))
        }
        ItemKind::Barcode => {
            let bc = b.barcodes.iter().find(|bc| bc.uuid == uuid).unwrap();
            Rect::from_points(bc.at, bc.at)
        }
        ItemKind::Region => {
            let reg = b.regions.iter().find(|r| r.uuid == uuid).unwrap();
            let mut r = Rect::EMPTY;
            for &p in &reg.outline {
                r.add_point(p);
            }
            r
        }
        _ => Rect::EMPTY,
    }
}

pub(crate) fn item_anchor(b: &Board, kind: ItemKind, uuid: &str) -> Point {
    match kind {
        ItemKind::Footprint => b.footprints[b.footprints.by_uuid(uuid).unwrap()].pos,
        ItemKind::Via => b.vias[b.vias.by_uuid(uuid).unwrap()].pos,
        ItemKind::Text => b.texts.iter().find(|t| t.uuid == uuid).unwrap().at,
        ItemKind::Table => b.tables.iter().find(|t| t.uuid == uuid).unwrap().at,
        ItemKind::Barcode => b.barcodes.iter().find(|bc| bc.uuid == uuid).unwrap().at,
        _ => item_bbox(b, kind, uuid).center(),
    }
}

pub(crate) fn selection_centre(b: &Board, targets: &[(ItemKind, String)]) -> Point {
    let mut r = Rect::EMPTY;
    for (kind, uuid) in targets {
        r = r.union(&item_bbox(b, *kind, uuid));
    }
    r.center()
}

pub(crate) fn rotate_about(p: Point, pivot: Point, deg: f64) -> Point {
    (p - pivot).rotated(deg) + pivot
}

fn rotate_graphic_about(g: &mut Graphic, pivot: Point, deg: f64) {
    let xf = |p: Point| rotate_about(p, pivot, deg);
    match &mut g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            *a = xf(*a);
            *b = xf(*b);
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            if deg.rem_euclid(90.0) == 0.0 {
                *a = xf(*a);
                *b = xf(*b);
            } else {
                let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)];
                g.geom = GraphicGeom::Poly(c.into_iter().map(xf).collect());
            }
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            *start = xf(*start);
            *mid = xf(*mid);
            *end = xf(*end);
        }
        GraphicGeom::Simple(Shape::Circle { center, .. }) => *center = xf(*center),
        GraphicGeom::Poly(pts) => {
            for p in pts {
                *p = xf(*p);
            }
        }
        GraphicGeom::Text { item, .. } => {
            item.at = xf(item.at);
            item.angle = norm_angle(item.angle + deg);
        }
    }
}

fn translate_zone(z: &mut Zone, delta: Point) {
    for ring in &mut z.outline {
        for p in ring.iter_mut() {
            *p = *p + delta;
        }
    }
    if !z.fills.is_empty() {
        z.fills = Arc::new(
            z.fills
                .iter()
                .map(|(l, ring)| (*l, ring.iter().map(|&p| p + delta).collect()))
                .collect(),
        );
    }
}

fn rotate_zone_about(z: &mut Zone, pivot: Point, deg: f64) {
    for ring in &mut z.outline {
        for p in ring.iter_mut() {
            *p = rotate_about(*p, pivot, deg);
        }
    }
    if !z.fills.is_empty() {
        z.fills = Arc::new(
            z.fills
                .iter()
                .map(|(l, ring)| (*l, ring.iter().map(|&p| rotate_about(p, pivot, deg)).collect()))
                .collect(),
        );
    }
}

pub(crate) fn translate_footprint(f: &ticad_model::footprint::Footprint, delta: Point) -> Op {
    // Moved by UUID with a whole-footprint replace, not Op::PlaceFootprint (which looks
    // up by reference and would hit only the first footprint when several share a ref,
    // such as REF** mounting holes or unannotated parts).
    let mut f = f.clone();
    f.pos = f.pos + delta;
    for p in &mut f.pads {
        p.pos = p.pos + delta;
        if let PadShape::Custom { prims, .. } = &mut p.shape {
            for g in prims {
                translate_graphic(g, delta);
            }
        }
    }
    for g in &mut f.graphics {
        translate_graphic(g, delta);
    }
    Op::Replace(Item::Footprint(f))
}

pub(crate) fn move_one(b: &Board, kind: ItemKind, uuid: &str, delta: Point) -> Op {
    match kind {
        ItemKind::Footprint => {
            let f = &b.footprints[b.footprints.by_uuid(uuid).unwrap()];
            let Op::Replace(Item::Footprint(mut updated)) = translate_footprint(f, delta) else {
                unreachable!()
            };
            crate::place_region::remap_footprint_to_region_stack(b, &mut updated, f.pos);
            Op::Replace(Item::Footprint(updated))
        }
        ItemKind::Track => {
            let mut t = b.tracks[b.tracks.by_uuid(uuid).unwrap()].clone();
            match &mut t.geom {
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
            Op::Replace(Item::Track(t))
        }
        ItemKind::Via => {
            let mut v = b.vias[b.vias.by_uuid(uuid).unwrap()].clone();
            v.pos = v.pos + delta;
            Op::Replace(Item::Via(v))
        }
        ItemKind::Zone => {
            let mut z = b.zones.iter().find(|z| z.uuid == uuid).unwrap().clone();
            translate_zone(&mut z, delta);
            Op::Replace(Item::Zone(z))
        }
        ItemKind::Graphic => {
            let mut g = b.graphics.iter().find(|g| g.uuid == uuid).unwrap().clone();
            translate_graphic(&mut g, delta);
            Op::Replace(Item::Graphic(g))
        }
        ItemKind::Text => {
            let mut t = b.texts.iter().find(|t| t.uuid == uuid).unwrap().clone();
            t.at = t.at + delta;
            Op::Replace(Item::Text(t))
        }
        ItemKind::Dimension => {
            let mut d = b.dimensions.iter().find(|d| d.uuid == uuid).unwrap().clone();
            d.last[0] = d.last[0] + delta;
            d.last[1] = d.last[1] + delta;
            d.last_c = d.last_c + delta;
            Op::Replace(Item::Dimension(d))
        }
        ItemKind::Leader => {
            let mut l = b.leaders.iter().find(|l| l.uuid == uuid).unwrap().clone();
            l.callout.at = l.callout.at + delta;
            l.last = l.last + delta;
            Op::Replace(Item::Leader(l))
        }
        ItemKind::WireBond => {
            let w = b.wire_bonds.iter().find(|w| w.uuid == uuid).unwrap().clone();
            Op::Replace(Item::WireBond(w))
        }
        ItemKind::Table => {
            let mut t = b.tables.iter().find(|t| t.uuid == uuid).unwrap().clone();
            t.at = t.at + delta;
            Op::Replace(Item::Table(t))
        }
        ItemKind::Barcode => {
            let mut bc = b.barcodes.iter().find(|bc| bc.uuid == uuid).unwrap().clone();
            bc.at = bc.at + delta;
            Op::Replace(Item::Barcode(bc))
        }
        ItemKind::Region => {
            let mut r = b.regions.iter().find(|r| r.uuid == uuid).unwrap().clone();
            for p in &mut r.outline {
                *p = *p + delta;
            }
            Op::Replace(Item::Region(r))
        }
        _ => unreachable!("collect_targets filters non-movable kinds"),
    }
}

/// Rotate an [`Item`] in-place about `pivot` by `deg` degrees.
pub(crate) fn rotate_item_about(item: &mut Item, pivot: Point, deg: f64) {
    match item {
        Item::Footprint(f) => {
            for p in &mut f.pads {
                p.pos = rotate_about(p.pos, pivot, deg);
                p.angle = norm_angle(p.angle + deg);
                if let PadShape::Custom { prims, .. } = &mut p.shape {
                    for g in prims {
                        rotate_graphic_about(g, pivot, deg);
                    }
                }
            }
            for g in &mut f.graphics {
                rotate_graphic_about(g, pivot, deg);
            }
            for fl in &mut f.fields {
                fl.style.angle = norm_angle(fl.style.angle + deg);
            }
            for z in &mut f.zones {
                rotate_zone_about(z, pivot, deg);
            }
            for bc in &mut f.barcodes {
                bc.at = rotate_about(bc.at, pivot, deg);
                bc.angle = norm_angle(bc.angle + deg);
            }
            f.pos = rotate_about(f.pos, pivot, deg);
            f.angle = norm_angle(f.angle + deg);
        }
        Item::Track(t) => match &mut t.geom {
            TrackGeom::Segment { a, b } => {
                *a = rotate_about(*a, pivot, deg);
                *b = rotate_about(*b, pivot, deg);
            }
            TrackGeom::Arc { start, mid, end } => {
                *start = rotate_about(*start, pivot, deg);
                *mid = rotate_about(*mid, pivot, deg);
                *end = rotate_about(*end, pivot, deg);
            }
        },
        Item::Via(v) => v.pos = rotate_about(v.pos, pivot, deg),
        Item::Zone(z) => rotate_zone_about(z, pivot, deg),
        Item::Graphic(g) => rotate_graphic_about(g, pivot, deg),
        Item::Text(t) => {
            t.at = rotate_about(t.at, pivot, deg);
            t.angle = norm_angle(t.angle + deg);
        }
        Item::Dimension(d) => {
            d.last[0] = rotate_about(d.last[0], pivot, deg);
            d.last[1] = rotate_about(d.last[1], pivot, deg);
            d.last_c = rotate_about(d.last_c, pivot, deg);
        }
        Item::Leader(l) => {
            l.callout.at = rotate_about(l.callout.at, pivot, deg);
            l.callout.angle = norm_angle(l.callout.angle + deg);
            l.last = rotate_about(l.last, pivot, deg);
        }
        Item::Table(t) => t.at = rotate_about(t.at, pivot, deg),
        Item::Barcode(bc) => {
            bc.at = rotate_about(bc.at, pivot, deg);
            bc.angle = norm_angle(bc.angle + deg);
        }
        Item::Region(r) => {
            for p in &mut r.outline {
                *p = rotate_about(*p, pivot, deg);
            }
        }
        _ => {}
    }
}

fn rotate_one(b: &Board, kind: ItemKind, uuid: &str, deg: f64, pivot: Point) -> Op {
    let mut item = match kind {
        ItemKind::Footprint => Item::Footprint(b.footprints[b.footprints.by_uuid(uuid).unwrap()].clone()),
        ItemKind::Track => Item::Track(b.tracks[b.tracks.by_uuid(uuid).unwrap()].clone()),
        ItemKind::Via => Item::Via(b.vias[b.vias.by_uuid(uuid).unwrap()].clone()),
        ItemKind::Zone => Item::Zone(b.zones.iter().find(|z| z.uuid == uuid).unwrap().clone()),
        ItemKind::Graphic => Item::Graphic(b.graphics.iter().find(|g| g.uuid == uuid).unwrap().clone()),
        ItemKind::Text => Item::Text(b.texts.iter().find(|t| t.uuid == uuid).unwrap().clone()),
        ItemKind::Dimension => Item::Dimension(b.dimensions.iter().find(|d| d.uuid == uuid).unwrap().clone()),
        ItemKind::Leader => Item::Leader(b.leaders.iter().find(|l| l.uuid == uuid).unwrap().clone()),
        ItemKind::WireBond => Item::WireBond(b.wire_bonds.iter().find(|w| w.uuid == uuid).unwrap().clone()),
        ItemKind::Table => Item::Table(b.tables.iter().find(|t| t.uuid == uuid).unwrap().clone()),
        ItemKind::Barcode => Item::Barcode(b.barcodes.iter().find(|bc| bc.uuid == uuid).unwrap().clone()),
        ItemKind::Region => Item::Region(b.regions.iter().find(|r| r.uuid == uuid).unwrap().clone()),
        _ => unreachable!("collect_targets filters non-movable kinds"),
    };
    rotate_item_about(&mut item, pivot, deg);
    Op::Replace(item)
}

/// Build operations for one commit to move `selection` (UUIDs) according to `target`,
/// returning the operations and any items partly outside a moved room that stayed in place.
///
/// Mechanically owned objects of a mixed selection are left out without a report; use
/// [`move_items_skipping_owned`] to get their names.
pub fn move_items_with_report(
    snapshot: &Snapshot,
    selection: &[String],
    target: MoveTarget,
) -> Result<(Vec<Op>, Vec<String>), EngineError> {
    move_items_skipping_owned(snapshot, selection, target).map(|m| (m.ops, m.partly_outside))
}

/// What a move or rotation of a selection does.
pub struct TransformPlan {
    pub ops: Vec<Op>,
    /// Items partly outside a moved room, which stay in place.
    pub partly_outside: Vec<String>,
    /// Mechanically owned objects of a group move, which stay in place.
    pub owned: Vec<String>,
}

/// [`move_items_with_report`], also reporting the mechanically owned objects left in place.
pub fn move_items_skipping_owned(
    snapshot: &Snapshot,
    selection: &[String],
    target: MoveTarget,
) -> Result<TransformPlan, EngineError> {
    let b = &snapshot.board;
    let targets = collect_targets(b, selection)?;
    let delta = match target {
        MoveTarget::Relative(d) => d,
        MoveTarget::Absolute(pos) => {
            let anchor = if targets.len() == 1 {
                item_anchor(b, targets[0].0, &targets[0].1)
            } else {
                selection_centre(b, &targets)
            };
            pos - anchor
        }
    };

    let mut seen: HashSet<String> = HashSet::new();
    let mut expanded: Vec<(ItemKind, String)> = Vec::new();
    let mut partly_outside: Vec<String> = Vec::new();
    let mut seen_outside: HashSet<String> = HashSet::new();

    let push = |kind: ItemKind,
                uuid: &str,
                seen: &mut HashSet<String>,
                expanded: &mut Vec<(ItemKind, String)>|
     -> Result<(), EngineError> {
        if !seen.insert(uuid.to_owned()) {
            return Ok(());
        }
        if is_locked(b, uuid) {
            return Err(EngineError(format!(
                "{} is locked",
                describe_item(b, Some(kind), uuid)
            )));
        }
        expanded.push((kind, uuid.to_owned()));
        Ok(())
    };

    let areas = targets
        .iter()
        .any(|(k, u)| *k == ItemKind::Zone && b.rooms.contains_key(u))
        .then(|| b.areas());

    for (kind, uuid) in &targets {
        push(*kind, uuid, &mut seen, &mut expanded)?;
        if *kind == ItemKind::Zone
            && let Some(ref area_list) = areas
            && let Some(room) = area_list.iter().find(|a| a.uuid == *uuid && a.room.is_some())
        {
            let contents = crate::room_move::collect_room_contents(b, room);
            for u in contents.components {
                push(ItemKind::Footprint, &u, &mut seen, &mut expanded)?;
            }
            for u in contents.tracks {
                push(ItemKind::Track, &u, &mut seen, &mut expanded)?;
            }
            for u in contents.vias {
                push(ItemKind::Via, &u, &mut seen, &mut expanded)?;
            }
            for u in contents.partly_outside {
                if seen_outside.insert(u.clone()) {
                    partly_outside.push(u);
                }
            }
        }
    }

    let owned = skip_owned(b, &mut expanded, |(_, u)| u);
    let mut ops: Vec<Op> = expanded
        .iter()
        .map(|(kind, uuid)| move_one(b, *kind, uuid, delta))
        .collect();
    let moved_zones: Vec<&str> = expanded
        .iter()
        .filter(|(k, u)| *k == ItemKind::Zone && b.zone_cutouts.contains_key(u))
        .map(|(_, u)| u.as_str())
        .collect();
    if !moved_zones.is_empty() {
        let mut cutouts = b.zone_cutouts.clone();
        for uuid in moved_zones {
            if let Some(list) = cutouts.get_mut(uuid) {
                for (_, pts) in list.iter_mut() {
                    for p in pts.iter_mut() {
                        *p = *p + delta;
                    }
                }
            }
        }
        ops.push(Op::SetBoardPart(BoardPart::ZoneCutouts(cutouts)));
    }
    Ok(TransformPlan { ops, partly_outside, owned })
}

/// Build operations for one commit to move `selection` (UUIDs) according to `target`.
///
/// Mechanically owned objects of a mixed selection are left out without a report; use
/// [`move_items_skipping_owned`] to get their names.
pub fn move_items(
    snapshot: &Snapshot,
    selection: &[String],
    target: MoveTarget,
) -> Result<Vec<Op>, EngineError> {
    move_items_with_report(snapshot, selection, target).map(|(ops, _)| ops)
}

/// Build operations for one commit to rotate `selection` (UUIDs) by `angle_deg` degrees
/// (positive = CCW, negative = CW) about `pivot`.
///
/// Mechanically owned objects of a mixed selection are left out without a report; use
/// [`rotate_items_skipping_owned`] to get their names.
pub fn rotate_items(
    snapshot: &Snapshot,
    selection: &[String],
    angle_deg: f64,
    pivot: RotatePivot,
) -> Result<Vec<Op>, EngineError> {
    rotate_items_skipping_owned(snapshot, selection, angle_deg, pivot).map(|p| p.ops)
}

/// [`rotate_items`], also reporting the mechanically owned objects left in place.
pub fn rotate_items_skipping_owned(
    snapshot: &Snapshot,
    selection: &[String],
    angle_deg: f64,
    pivot: RotatePivot,
) -> Result<TransformPlan, EngineError> {
    if !angle_deg.is_finite() {
        return Err(EngineError("rotation angle must be finite".into()));
    }
    let b = &snapshot.board;
    let mut targets = collect_targets(b, selection)?;
    let shared_pivot = (pivot == RotatePivot::Centre).then(|| selection_centre(b, &targets));
    let owned = skip_owned(b, &mut targets, |(_, u)| u);
    let mut ops: Vec<Op> = targets
        .iter()
        .map(|(kind, uuid)| {
            let p = shared_pivot.unwrap_or_else(|| item_anchor(b, *kind, uuid));
            rotate_one(b, *kind, uuid, angle_deg, p)
        })
        .collect();
    let rotated_zones: Vec<(&str, Point)> = targets
        .iter()
        .filter(|(k, u)| *k == ItemKind::Zone && b.zone_cutouts.contains_key(u))
        .map(|(k, u)| (u.as_str(), shared_pivot.unwrap_or_else(|| item_anchor(b, *k, u))))
        .collect();
    if !rotated_zones.is_empty() {
        let mut cutouts = b.zone_cutouts.clone();
        for (uuid, p) in rotated_zones {
            if let Some(list) = cutouts.get_mut(uuid) {
                for (_, pts) in list.iter_mut() {
                    for pt in pts.iter_mut() {
                        *pt = rotate_about(*pt, p, angle_deg);
                    }
                }
            }
        }
        ops.push(Op::SetBoardPart(BoardPart::ZoneCutouts(cutouts)));
    }
    Ok(TransformPlan { ops, partly_outside: Vec::new(), owned })
}

fn is_placement_kind(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Footprint | ItemKind::Track | ItemKind::Via | ItemKind::Zone
    )
}

/// Build operations for one commit to rotate `selection` (UUIDs) in `direction` by the configured
/// `Udeg` increments (`placement_step_udeg` for footprints/copper, `graphics_step_udeg` for
/// graphics/annotations).
///
/// Mechanically owned objects of a mixed selection are left out without a report; use
/// [`rotate_by_increment_skipping_owned`] to get their names.
pub fn rotate_by_increment(
    snapshot: &Snapshot,
    selection: &[String],
    direction: RotateDirection,
    placement_step_udeg: Udeg,
    graphics_step_udeg: Udeg,
    pivot: RotatePivot,
) -> Result<Vec<Op>, EngineError> {
    rotate_by_increment_skipping_owned(snapshot, selection, direction, placement_step_udeg, graphics_step_udeg, pivot)
        .map(|p| p.ops)
}

/// [`rotate_by_increment`], also reporting the mechanically owned objects left in place.
pub fn rotate_by_increment_skipping_owned(
    snapshot: &Snapshot,
    selection: &[String],
    direction: RotateDirection,
    placement_step_udeg: Udeg,
    graphics_step_udeg: Udeg,
    pivot: RotatePivot,
) -> Result<TransformPlan, EngineError> {
    if placement_step_udeg <= 0 || graphics_step_udeg <= 0 {
        return Err(EngineError(
            "rotation increment must be greater than 0 degrees".into(),
        ));
    }
    let b = &snapshot.board;
    let mut targets = collect_targets(b, selection)?;
    let sign = match direction {
        RotateDirection::Ccw => 1.0,
        RotateDirection::Cw => -1.0,
    };
    let shared_pivot = (pivot == RotatePivot::Centre).then(|| selection_centre(b, &targets));
    let shared_deg = if targets.iter().any(|(k, _)| is_placement_kind(*k)) {
        sign * (placement_step_udeg as f64 / UDEG_PER_DEG as f64)
    } else {
        sign * (graphics_step_udeg as f64 / UDEG_PER_DEG as f64)
    };
    let owned = skip_owned(b, &mut targets, |(_, u)| u);

    let ops = targets
        .iter()
        .map(|(kind, uuid)| {
            let (p, deg) = match shared_pivot {
                Some(cp) => (cp, shared_deg),
                None => {
                    let step = if is_placement_kind(*kind) {
                        placement_step_udeg
                    } else {
                        graphics_step_udeg
                    };
                    (
                        item_anchor(b, *kind, uuid),
                        sign * (step as f64 / UDEG_PER_DEG as f64),
                    )
                }
            };
            rotate_one(b, *kind, uuid, deg, p)
        })
        .collect();
    Ok(TransformPlan { ops, partly_outside: Vec::new(), owned })
}
