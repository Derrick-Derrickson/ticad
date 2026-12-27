//! Flip-to-other-side and component-swap operations (T2.439, REQ_BRD_093, REQ_BRD_094,
//! ARCH_PLACE_001).

use std::sync::Arc;
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::ops::{flip_corners, flip_local, BoardPart};
pub use ticad_core::ops::FlipAxis;
use ticad_core::{Op, Snapshot};
use ticad_model::board::{Board, Graphic, GraphicGeom, PadShape, Shape, TrackGeom};
use ticad_model::item::{Item, ItemKind};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::layerdefs::LayerPairs;
use ticad_model::units::{Point, Rect};

use crate::transform::{collect_targets, find_target};
use crate::EngineError;

/// Parse a flip axis string (`x` / `top-bottom` / `tb`, or `y` / `left-right` / `lr`).
/// Mirroring about the horizontal X-axis flips top-to-bottom (default); mirroring about the
/// vertical Y-axis flips left-to-right.
pub fn parse_flip_axis(raw: &str) -> Result<FlipAxis, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "x" | "top-bottom" | "tb" => Ok(FlipAxis::TopBottom),
        "y" | "left-right" | "lr" => Ok(FlipAxis::LeftRight),
        other => Err(EngineError(format!(
            "axis must be 'x' (top-bottom) or 'y' (left-right), not '{other}'"
        ))),
    }
}

/// Mirror a point using exact bounding-box coordinate sums `(min + max)` so that
/// flipping twice restores the exact integer nanometre coordinates even for odd-width shapes.
fn mirror_sum(p: Point, axis: FlipAxis, sum: Point) -> Point {
    match axis {
        FlipAxis::LeftRight => Point::new(sum.x - p.x, p.y),
        FlipAxis::TopBottom => Point::new(p.x, sum.y - p.y),
    }
}

fn flip_layer_set(pairs: &LayerPairs, set: LayerSet) -> LayerSet {
    let mut out = LayerSet::EMPTY;
    for i in 0..=127u8 {
        let l = LayerId(i);
        if set.contains(l) {
            out.insert(pairs.partner(l));
        }
    }
    out
}

fn flip_graphic_in_place(g: &mut Graphic, axis: FlipAxis, sum: Point, pairs: &LayerPairs) {
    g.layer = pairs.partner(g.layer);
    match &mut g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b })
        | GraphicGeom::Simple(Shape::Rect { a, b }) => {
            *a = mirror_sum(*a, axis, sum);
            *b = mirror_sum(*b, axis, sum);
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            *start = mirror_sum(*start, axis, sum);
            *mid = mirror_sum(*mid, axis, sum);
            *end = mirror_sum(*end, axis, sum);
        }
        GraphicGeom::Simple(Shape::Circle { center, .. }) => {
            *center = mirror_sum(*center, axis, sum);
        }
        GraphicGeom::Poly(pts) => {
            for p in pts {
                *p = mirror_sum(*p, axis, sum);
            }
        }
        GraphicGeom::Text { item, .. } => {
            let paired = pairs.partner(item.layer) != item.layer;
            item.at = mirror_sum(item.at, axis, sum);
            item.angle = axis.text_angle(item.angle);
            item.layer = pairs.partner(item.layer);
            if paired {
                item.style.mirrored = !item.style.mirrored;
            }
        }
    }
}

fn flip_pad_shape(shape: &mut PadShape, axis: FlipAxis, sum: Point, pairs: &LayerPairs) {
    match shape {
        PadShape::Trapezoid { delta } => *delta = flip_local(*delta),
        PadShape::ChamferedRect { corners, .. } => *corners = flip_corners(*corners),
        PadShape::Custom { prims, .. } => {
            for g in prims {
                flip_graphic_in_place(g, axis, sum, pairs);
            }
        }
        _ => {}
    }
}

fn flip_one(
    b: &Board,
    kind: ItemKind,
    uuid: &str,
    axis: FlipAxis,
    sum: Point,
    ops: &mut Vec<Op>,
) {
    let pairs = &b.layer_pairs;

    match kind {
        ItemKind::Footprint => {
            let f = &b.footprints[b.footprints.by_uuid(uuid).unwrap()];
            ops.push(Op::FlipFootprint {
                reference: f.reference.clone(),
                axis,
            });
            let new_pos = mirror_sum(f.pos, axis, sum);
            if new_pos != f.pos {
                ops.push(Op::PlaceFootprint {
                    reference: f.reference.clone(),
                    pos: new_pos,
                    angle: axis.angle(f.angle),
                });
            }
        }
        ItemKind::Track => {
            let mut t = b.tracks[b.tracks.by_uuid(uuid).unwrap()].clone();
            t.layer = pairs.partner(t.layer);
            match &mut t.geom {
                TrackGeom::Segment { a, b } => {
                    *a = mirror_sum(*a, axis, sum);
                    *b = mirror_sum(*b, axis, sum);
                }
                TrackGeom::Arc { start, mid, end } => {
                    *start = mirror_sum(*start, axis, sum);
                    *mid = mirror_sum(*mid, axis, sum);
                    *end = mirror_sum(*end, axis, sum);
                }
            }
            ops.push(Op::Replace(Item::Track(t)));
        }
        ItemKind::Via => {
            let mut v = b.vias[b.vias.by_uuid(uuid).unwrap()].clone();
            v.pos = mirror_sum(v.pos, axis, sum);
            // Via layers are stored in (top, bottom) order; flipping reverses which side is top.
            v.layers = (pairs.partner(v.layers.1), pairs.partner(v.layers.0));
            v.unused.zone_connections = flip_layer_set(pairs, v.unused.zone_connections);
            for (l, shape) in &mut v.padstack.layers {
                *l = pairs.partner(*l);
                flip_pad_shape(&mut shape.shape, axis, sum, pairs);
            }
            for (l, extra) in &mut v.padstack.extra {
                *l = pairs.partner(*l);
                for s in [
                    &mut extra.anti_pad,
                    &mut extra.thermal,
                    &mut extra.keepout,
                ]
                .into_iter()
                .flatten()
                {
                    flip_pad_shape(&mut s.shape, axis, sum, pairs);
                }
            }
            v.padstack.map_sizing_layers(|d| d.on_layer(|l| pairs.partner(l)));
            ops.push(Op::Replace(Item::Via(v)));
        }
        ItemKind::Zone => {
            let mut z = b.zones.iter().find(|z| z.uuid == uuid).unwrap().clone();
            z.layers = flip_layer_set(pairs, z.layers);
            for ring in &mut z.outline {
                for p in ring {
                    *p = mirror_sum(*p, axis, sum);
                }
            }
            let new_fills: Vec<(LayerId, Vec<Point>)> = z
                .fills
                .iter()
                .map(|(l, ring)| {
                    let pts = ring.iter().map(|p| mirror_sum(*p, axis, sum)).collect();
                    (pairs.partner(*l), pts)
                })
                .collect();
            z.fills = Arc::new(new_fills);
            ops.push(Op::Replace(Item::Zone(z)));
        }
        ItemKind::Graphic => {
            let mut g = b.graphics.iter().find(|g| g.uuid == uuid).unwrap().clone();
            flip_graphic_in_place(&mut g, axis, sum, pairs);
            ops.push(Op::Replace(Item::Graphic(g)));
        }
        ItemKind::Text => {
            let mut t = b.texts.iter().find(|t| t.uuid == uuid).unwrap().clone();
            let paired = pairs.partner(t.layer) != t.layer;
            t.at = mirror_sum(t.at, axis, sum);
            t.angle = axis.text_angle(t.angle);
            t.layer = pairs.partner(t.layer);
            if paired {
                t.style.mirrored = !t.style.mirrored;
            }
            ops.push(Op::Replace(Item::Text(t)));
        }
        ItemKind::Dimension => {
            let mut d = b.dimensions.iter().find(|d| d.uuid == uuid).unwrap().clone();
            d.layer = pairs.partner(d.layer);
            d.last[0] = mirror_sum(d.last[0], axis, sum);
            d.last[1] = mirror_sum(d.last[1], axis, sum);
            d.last_c = mirror_sum(d.last_c, axis, sum);
            ops.push(Op::Replace(Item::Dimension(d)));
        }
        ItemKind::Leader => {
            let mut l = b.leaders.iter().find(|l| l.uuid == uuid).unwrap().clone();
            let paired = pairs.partner(l.callout.layer) != l.callout.layer;
            l.callout.at = mirror_sum(l.callout.at, axis, sum);
            l.callout.angle = axis.text_angle(l.callout.angle);
            l.callout.layer = pairs.partner(l.callout.layer);
            if paired {
                l.callout.style.mirrored = !l.callout.style.mirrored;
            }
            l.last = mirror_sum(l.last, axis, sum);
            ops.push(Op::Replace(Item::Leader(l)));
        }
        ItemKind::WireBond => {}
        ItemKind::Table => {
            let mut t = b.tables.iter().find(|t| t.uuid == uuid).unwrap().clone();
            let w: i64 = t.column_widths.iter().sum();
            let h: i64 = t.row_heights.iter().sum();
            let br = mirror_sum(t.at + Point::new(w, h), axis, sum);
            let tl = mirror_sum(t.at, axis, sum);
            t.at = Point::new(tl.x.min(br.x), tl.y.min(br.y));
            t.layer = pairs.partner(t.layer);
            ops.push(Op::Replace(Item::Table(t)));
        }
        ItemKind::Barcode => {
            let mut bc = b.barcodes.iter().find(|bc| bc.uuid == uuid).unwrap().clone();
            bc.at = mirror_sum(bc.at, axis, sum);
            bc.layer = pairs.partner(bc.layer);
            bc.angle = axis.angle(bc.angle);
            ops.push(Op::Replace(Item::Barcode(bc)));
        }
        ItemKind::Region => {
            let mut r = b.regions.iter().find(|r| r.uuid == uuid).unwrap().clone();
            for p in &mut r.outline {
                *p = mirror_sum(*p, axis, sum);
            }
            ops.push(Op::Replace(Item::Region(r)));
        }
        _ => unreachable!("collect_targets filters non-movable kinds"),
    }
}

fn add_graphic_points(r: &mut Rect, g: &Graphic) {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) | GraphicGeom::Simple(Shape::Rect { a, b }) => {
            r.add_point(*a);
            r.add_point(*b);
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            r.add_point(*start);
            r.add_point(*mid);
            r.add_point(*end);
        }
        GraphicGeom::Simple(Shape::Circle { center, .. }) => {
            r.add_point(*center);
        }
        GraphicGeom::Poly(pts) => {
            for p in pts {
                r.add_point(*p);
            }
        }
        GraphicGeom::Text { item, .. } => {
            r.add_point(item.at);
        }
    }
}

/// Bounding box built strictly from exact stored integer points so that mirroring twice
/// produces the exact same `min + max` sum with zero floating-point drift.
fn exact_item_bbox(b: &Board, kind: ItemKind, uuid: &str) -> Rect {
    let mut r = Rect::EMPTY;
    match kind {
        ItemKind::Footprint => {
            let f = &b.footprints[b.footprints.by_uuid(uuid).unwrap()];
            r.add_point(f.pos);
            for p in &f.pads {
                r.add_point(p.pos);
            }
            for g in &f.graphics {
                add_graphic_points(&mut r, g);
            }
        }
        ItemKind::Track => match &b.tracks[b.tracks.by_uuid(uuid).unwrap()].geom {
            TrackGeom::Segment { a, b } => {
                r.add_point(*a);
                r.add_point(*b);
            }
            TrackGeom::Arc { start, mid, end } => {
                r.add_point(*start);
                r.add_point(*mid);
                r.add_point(*end);
            }
        },
        ItemKind::Via => {
            r.add_point(b.vias[b.vias.by_uuid(uuid).unwrap()].pos);
        }
        ItemKind::Zone => {
            let z = b.zones.iter().find(|z| z.uuid == uuid).unwrap();
            for ring in &z.outline {
                for &p in ring {
                    r.add_point(p);
                }
            }
        }
        ItemKind::Graphic => {
            add_graphic_points(&mut r, b.graphics.iter().find(|g| g.uuid == uuid).unwrap());
        }
        ItemKind::Text => {
            r.add_point(b.texts.iter().find(|t| t.uuid == uuid).unwrap().at);
        }
        ItemKind::Dimension => {
            let d = b.dimensions.iter().find(|d| d.uuid == uuid).unwrap();
            r.add_point(d.last[0]);
            r.add_point(d.last[1]);
            r.add_point(d.last_c);
        }
        ItemKind::Leader => {
            let l = b.leaders.iter().find(|l| l.uuid == uuid).unwrap();
            r.add_point(l.callout.at);
            r.add_point(l.last);
        }
        ItemKind::WireBond => {
            let w = b.wire_bonds.iter().find(|w| w.uuid == uuid).unwrap();
            if let Some((a, c)) = w.endpoints(b) {
                r.add_point(a);
                r.add_point(c);
            }
        }
        ItemKind::Table => {
            let t = b.tables.iter().find(|t| t.uuid == uuid).unwrap();
            let w: i64 = t.column_widths.iter().sum();
            let h: i64 = t.row_heights.iter().sum();
            r.add_point(t.at);
            r.add_point(t.at + Point::new(w, h));
        }
        ItemKind::Barcode => {
            r.add_point(b.barcodes.iter().find(|bc| bc.uuid == uuid).unwrap().at);
        }
        ItemKind::Region => {
            let reg = b.regions.iter().find(|r| r.uuid == uuid).unwrap();
            for &p in &reg.outline {
                r.add_point(p);
            }
        }
        _ => {}
    }
    r
}

/// Build operations for one commit to flip `selection` (UUIDs) to the opposite board side,
/// mirroring geometry about `axis` and swapping paired layers.
pub fn flip_items(
    snapshot: &Snapshot,
    selection: &[String],
    axis: FlipAxis,
) -> Result<Vec<Op>, EngineError> {
    let b = &snapshot.board;
    let targets = collect_targets(b, selection)?;
    let sum = if targets.len() == 1 && targets[0].0 == ItemKind::Footprint {
        let f = &b.footprints[b.footprints.by_uuid(&targets[0].1).unwrap()];
        Point::new(2 * f.pos.x, 2 * f.pos.y)
    } else {
        let mut sel_bbox = Rect::EMPTY;
        for (kind, uuid) in &targets {
            sel_bbox = sel_bbox.union(&exact_item_bbox(b, *kind, uuid));
        }
        Point::new(sel_bbox.min.x + sel_bbox.max.x, sel_bbox.min.y + sel_bbox.max.y)
    };
    let mut ops = Vec::with_capacity(targets.len());
    for (kind, uuid) in &targets {
        flip_one(b, *kind, uuid, axis, sum, &mut ops);
    }
    let flipped_zones: Vec<&str> = targets
        .iter()
        .filter(|(k, u)| *k == ItemKind::Zone && b.zone_cutouts.contains_key(u))
        .map(|(_, u)| u.as_str())
        .collect();
    if !flipped_zones.is_empty() {
        let mut cutouts = b.zone_cutouts.clone();
        for uuid in flipped_zones {
            if let Some(list) = cutouts.get_mut(uuid) {
                for (layer, pts) in list.iter_mut() {
                    *layer = b.layer_pairs.partner(*layer);
                    for p in pts.iter_mut() {
                        *p = mirror_sum(*p, axis, sum);
                    }
                }
            }
        }
        ops.push(Op::SetBoardPart(BoardPart::ZoneCutouts(cutouts)));
    }
    Ok(ops)
}

/// Build operations for one commit to swap the positions, orientations, and sides of exactly
/// two selected components.
pub fn swap_components(
    snapshot: &Snapshot,
    selection: &[String],
) -> Result<Vec<Op>, EngineError> {
    if selection.len() != 2 {
        return Err(EngineError(format!(
            "component.swap requires exactly 2 selected components, got {}",
            selection.len()
        )));
    }
    if selection[0] == selection[1] {
        return Err(EngineError(
            "component.swap requires two distinct components".into(),
        ));
    }
    let b = &snapshot.board;
    let mut fps = Vec::with_capacity(2);
    for uuid in selection {
        let Some(kind) = find_target(b, uuid)? else {
            return Err(EngineError(format!("no board object {uuid}")));
        };
        if kind != ItemKind::Footprint {
            return Err(EngineError(format!(
                "component.swap only supports components, not {} {uuid}",
                kind.name()
            )));
        }
        if is_locked(b, uuid) {
            return Err(EngineError(format!(
                "{} is locked",
                describe_item(b, Some(kind), uuid)
            )));
        }
        let fp = &b.footprints[b.footprints.by_uuid(uuid).unwrap()];
        fps.push(fp);
    }

    let (a, b_fp) = (fps[0], fps[1]);
    let mut ops = Vec::with_capacity(4);
    if a.layer != b_fp.layer {
        ops.push(Op::FlipFootprint {
            reference: a.reference.clone(),
            axis: FlipAxis::TopBottom,
        });
        ops.push(Op::FlipFootprint {
            reference: b_fp.reference.clone(),
            axis: FlipAxis::TopBottom,
        });
    }
    ops.push(Op::PlaceFootprint {
        reference: a.reference.clone(),
        pos: b_fp.pos,
        angle: b_fp.angle,
    });
    ops.push(Op::PlaceFootprint {
        reference: b_fp.reference.clone(),
        pos: a.pos,
        angle: a.angle,
    });
    Ok(ops)
}
