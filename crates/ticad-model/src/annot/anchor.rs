//! Anchors: the link from one end of a dimension to a feature of a board item, by UUID.
//!
//! An anchor is resolved against the board on every read, so a dimension follows its feature
//! when the feature moves. An anchor whose item has been deleted (or has no such feature) does
//! not resolve; the dimension then keeps its last known position (see `Dimension::layout`).

use crate::board::{Board, Graphic, GraphicGeom, Shape, TrackGeom};
use crate::units::{Nm, Point};

/// A feature a dimension end follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Centre of a pad (`Pad::pos`), by the pad's UUID.
    Pad { uuid: String },
    /// One end of a track: `end` 0 is the start, 1 the end.
    TrackEnd { uuid: String, end: u8 },
    /// Vertex `index` of a board or footprint graphic. A segment has vertices 0 and 1, an arc
    /// 0 (start), 1 (mid) and 2 (end), a rectangle its four corners in order, a polygon its
    /// points. An outline corner is a vertex of a graphic on `Edge.Cuts`.
    Vertex { uuid: String, index: u32 },
    /// Centre of a track arc, or of a graphic arc or circle.
    ArcCentre { uuid: String },
    /// Named reference point on the board (`Board::guides.points`).
    RefPoint { name: String },
}

impl Anchor {
    /// UUID of the item the anchor names.
    pub fn uuid(&self) -> &str {
        match self {
            Anchor::Pad { uuid } | Anchor::TrackEnd { uuid, .. } | Anchor::Vertex { uuid, .. } | Anchor::ArcCentre { uuid } => uuid,
            Anchor::RefPoint { name } => name,
        }
    }

    /// Text form stored in the board's extension properties: `p:<uuid>`, `t:<uuid>:<end>`,
    /// `v:<uuid>:<index>`, `c:<uuid>`.
    pub fn encode(&self) -> String {
        match self {
            Anchor::Pad { uuid } => format!("p:{uuid}"),
            Anchor::TrackEnd { uuid, end } => format!("t:{uuid}:{end}"),
            Anchor::Vertex { uuid, index } => format!("v:{uuid}:{index}"),
            Anchor::ArcCentre { uuid } => format!("c:{uuid}"),
            Anchor::RefPoint { name } => format!("r:{name}"),
        }
    }

    /// Reads the text form of [`Anchor::encode`]. None for anything else.
    pub fn decode(s: &str) -> Option<Anchor> {
        let (kind, rest) = s.split_once(':')?;
        match kind {
            "p" if !rest.is_empty() => Some(Anchor::Pad { uuid: rest.to_owned() }),
            "c" if !rest.is_empty() => Some(Anchor::ArcCentre { uuid: rest.to_owned() }),
            "r" if !rest.is_empty() => Some(Anchor::RefPoint { name: rest.to_owned() }),
            "t" => {
                let (uuid, end) = rest.rsplit_once(':')?;
                let end: u8 = end.parse().ok().filter(|e| *e <= 1)?;
                Some(Anchor::TrackEnd { uuid: uuid.to_owned(), end })
            }
            "v" => {
                let (uuid, index) = rest.rsplit_once(':')?;
                let index: u32 = index.parse().ok()?;
                Some(Anchor::Vertex { uuid: uuid.to_owned(), index })
            }
            _ => None,
        }
    }

    /// Current position of the feature, or None when the item is gone or has no such feature.
    /// Pads are found by a scan of the footprints; a board has few anchors, so that is cheap.
    pub fn resolve(&self, b: &Board) -> Option<Point> {
        match self {
            Anchor::Pad { uuid } => b.footprints.iter().flat_map(|f| f.pads.iter()).find(|p| &p.uuid == uuid).map(|p| p.pos),
            Anchor::TrackEnd { uuid, end } => {
                let t = b.tracks.iter().find(|t| &t.uuid == uuid)?;
                let (a, c) = t.endpoints();
                Some(if *end == 0 { a } else { c })
            }
            Anchor::Vertex { uuid, index } => vertex(find_graphic(b, uuid)?, *index as usize),
            Anchor::ArcCentre { uuid } => {
                if let Some(t) = b.tracks.iter().find(|t| &t.uuid == uuid) {
                    return match t.geom {
                        TrackGeom::Arc { start, mid, end } => circumcentre(start, mid, end),
                        TrackGeom::Segment { .. } => None,
                    };
                }
                match &find_graphic(b, uuid)?.geom {
                    GraphicGeom::Simple(Shape::Arc { start, mid, end }) => circumcentre(*start, *mid, *end),
                    GraphicGeom::Simple(Shape::Circle { center, .. }) => Some(*center),
                    _ => None,
                }
            }
            Anchor::RefPoint { name } => b.guides.point(name).map(|p| p.pos),
        }
    }
}

/// A board graphic or a footprint graphic with this UUID.
fn find_graphic<'a>(b: &'a Board, uuid: &str) -> Option<&'a Graphic> {
    b.graphics.iter().chain(b.footprints.iter().flat_map(|f| f.graphics.iter())).find(|g| g.uuid == uuid)
}

fn vertex(g: &Graphic, i: usize) -> Option<Point> {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => [*a, *b].get(i).copied(),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => [*start, *mid, *end].get(i).copied(),
        GraphicGeom::Simple(Shape::Rect { a, b }) => [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)].get(i).copied(),
        GraphicGeom::Simple(Shape::Circle { .. }) | GraphicGeom::Text { .. } => None,
        GraphicGeom::Poly(pts) => pts.get(i).copied(),
    }
}

/// Centre of the circle through three points, rounded to the nearest nanometre. The numerator
/// and denominator are computed in 128-bit integers, so the only rounding is the last one.
/// None when the points are collinear.
fn circumcentre(a: Point, b: Point, c: Point) -> Option<Point> {
    let (ax, ay, bx, by, cx, cy) = (a.x as i128, a.y as i128, b.x as i128, b.y as i128, c.x as i128, c.y as i128);
    let d = 2 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d == 0 {
        return None;
    }
    let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
    let ux = a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by);
    let uy = a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax);
    Some(Point::new(div_round(ux, d), div_round(uy, d)))
}

/// `n / d` rounded half away from zero, for `d != 0`.
fn div_round(n: i128, d: i128) -> Nm {
    let q = n / d;
    let r = n % d;
    let away = if (n < 0) != (d < 0) { -1 } else { 1 };
    let q = if 2 * r.abs() >= d.abs() { q + away } else { q };
    q as Nm
}
