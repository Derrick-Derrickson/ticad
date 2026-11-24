//! Reversible edit operations.

use ticad_model::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    AddTrack(Track),
    RemoveTrack { uuid: String },
    AddVia(Via),
    RemoveVia { uuid: String },
    /// Move/rotate a footprint to an absolute position and orientation.
    PlaceFootprint { reference: String, pos: Point, angle: f64 },
    /// Change a track's or via's net (by uuid).
    SetNet { uuid: String, net: String },
    /// Assign a pad's net ("U3", "7", net name).
    SetPadNet { reference: String, pad: String, net: String },
    /// Replace a zone's filled polygons (by zone uuid).
    SetZoneFills { uuid: String, fills: Vec<(LayerId, Vec<Point>)> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpError(pub String);
impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for OpError {}

pub fn new_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Apply one op, returning its inverse.
pub fn apply(b: &mut Board, op: Op) -> Result<Op, OpError> {
    match op {
        Op::AddTrack(mut t) => {
            if t.uuid.is_empty() {
                t.uuid = new_uuid();
            }
            let inv = Op::RemoveTrack { uuid: t.uuid.clone() };
            b.tracks.push(t);
            Ok(inv)
        }
        Op::RemoveTrack { uuid } => {
            // Malformed boards with two live items sharing a UUID: only the first is indexed, so
            // after it is removed the duplicate is not findable (the old Vec scan would find it).
            let i = b.tracks.by_uuid(&uuid).ok_or_else(|| OpError(format!("no track {uuid}")))?;
            Ok(Op::AddTrack(b.tracks.remove(i).expect("indexed track is live")))
        }
        Op::AddVia(mut v) => {
            if v.uuid.is_empty() {
                v.uuid = new_uuid();
            }
            let inv = Op::RemoveVia { uuid: v.uuid.clone() };
            b.vias.push(v);
            Ok(inv)
        }
        Op::RemoveVia { uuid } => {
            let i = b.vias.by_uuid(&uuid).ok_or_else(|| OpError(format!("no via {uuid}")))?;
            Ok(Op::AddVia(b.vias.remove(i).expect("indexed via is live")))
        }
        Op::PlaceFootprint { reference, pos, angle } => {
            let f = b.footprints.iter_mut().find(|f| f.reference == reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            if f.locked {
                return Err(OpError(format!("{reference} is locked")));
            }
            let inv = Op::PlaceFootprint { reference: reference.clone(), pos: f.pos, angle: f.angle };
            let (old_pos, old_angle) = (f.pos, f.angle);
            let delta = angle - old_angle;
            let xf = |p: Point| (p - old_pos).rotated(delta) + pos;
            for p in &mut f.pads {
                p.pos = xf(p.pos);
                p.angle = norm_angle(p.angle + delta);
                if let PadShape::Custom { prims, .. } = &mut p.shape {
                    for g in prims {
                        transform_graphic(g, &xf, delta);
                    }
                }
            }
            for g in &mut f.graphics {
                transform_graphic(g, &xf, delta);
            }
            f.pos = pos;
            f.angle = norm_angle(angle);
            Ok(inv)
        }
        Op::SetPadNet { reference, pad, net } => {
            let id = b.intern_net(&net);
            let f = b.footprints.iter_mut().find(|f| f.reference == reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            let mut old = None;
            for p in f.pads.iter_mut().filter(|p| p.number == pad) {
                old = Some(p.net);
                p.net = id;
            }
            let old = old.ok_or_else(|| OpError(format!("no pad {reference}.{pad}")))?;
            Ok(Op::SetPadNet { reference, pad, net: b.net_name(old).to_owned() })
        }
        Op::SetZoneFills { uuid, fills } => {
            let z = b.zones.iter_mut().find(|z| z.uuid == uuid).ok_or_else(|| OpError(format!("no zone {uuid}")))?;
            let old = std::mem::replace(&mut z.fills, fills);
            Ok(Op::SetZoneFills { uuid, fills: old })
        }
        Op::SetNet { uuid, net } => {
            let id = b.intern_net(&net);
            if let Some(t) = b.tracks.by_uuid(&uuid).and_then(|i| b.tracks.get_mut(i)) {
                let old = std::mem::replace(&mut t.net, id);
                return Ok(Op::SetNet { uuid, net: b.net_name(old).to_owned() });
            }
            if let Some(v) = b.vias.by_uuid(&uuid).and_then(|i| b.vias.get_mut(i)) {
                let old = std::mem::replace(&mut v.net, id);
                return Ok(Op::SetNet { uuid, net: b.net_name(old).to_owned() });
            }
            Err(OpError(format!("no track/via {uuid}")))
        }
    }
}

pub fn norm_angle(a: f64) -> f64 {
    let r = a.rem_euclid(360.0);
    let r = if r > 180.0 { r - 360.0 } else { r };
    // Clean float noise.
    (r * 1e6).round() / 1e6
}

fn transform_graphic(g: &mut Graphic, xf: &impl Fn(Point) -> Point, delta: f64) {
    match &mut g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            *a = xf(*a);
            *b = xf(*b);
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            if delta.rem_euclid(90.0) == 0.0 {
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
        GraphicGeom::Text { at, angle, .. } => {
            *at = xf(*at);
            *angle = norm_angle(*angle + delta);
        }
    }
}
