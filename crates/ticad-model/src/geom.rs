//! Small geometry helpers on model items (bounding boxes, arc centres, pad outlines).

use crate::board::*;
use crate::units::{Nm, Point, Rect};

/// Circumcentre and radius of the arc through three points (None if collinear).
pub fn arc_center(a: Point, m: Point, b: Point) -> Option<(f64, f64, f64)> {
    let (ax, ay, mx, my, bx, by) = (a.x as f64, a.y as f64, m.x as f64, m.y as f64, b.x as f64, b.y as f64);
    let d = 2.0 * (ax * (my - by) + mx * (by - ay) + bx * (ay - my));
    if d.abs() < 1e-9 {
        return None;
    }
    let a2 = ax * ax + ay * ay;
    let m2 = mx * mx + my * my;
    let b2 = bx * bx + by * by;
    let ux = (a2 * (my - by) + m2 * (by - ay) + b2 * (ay - my)) / d;
    let uy = (a2 * (bx - mx) + m2 * (ax - bx) + b2 * (mx - ax)) / d;
    Some((ux, uy, ((ax - ux).powi(2) + (ay - uy).powi(2)).sqrt()))
}

/// Polyline approximation of an arc, max chord error `err` nm.
pub fn arc_points(a: Point, m: Point, b: Point, err: f64) -> Vec<Point> {
    let Some((cx, cy, r)) = arc_center(a, m, b) else {
        return vec![a, b];
    };
    let ang = |p: Point| (p.y as f64 - cy).atan2(p.x as f64 - cx);
    let (a0, am, a1) = (ang(a), ang(m), ang(b));
    // Choose the sweep direction that passes through m.
    let norm = |x: f64| x.rem_euclid(std::f64::consts::TAU);
    let ccw_to_end = norm(a1 - a0);
    let ccw_to_mid = norm(am - a0);
    let sweep = if ccw_to_mid <= ccw_to_end { ccw_to_end } else { ccw_to_end - std::f64::consts::TAU };
    let step = if r > err { 2.0 * (1.0 - err / r).acos() } else { std::f64::consts::FRAC_PI_2 };
    let n = ((sweep.abs() / step.max(1e-3)).ceil() as usize).clamp(2, 720);
    (0..=n)
        .map(|i| {
            if i == 0 {
                return a;
            }
            if i == n {
                return b;
            }
            let t = a0 + sweep * i as f64 / n as f64;
            Point::new((cx + r * t.cos()).round() as Nm, (cy + r * t.sin()).round() as Nm)
        })
        .collect()
}

pub fn track_bbox(t: &Track) -> Rect {
    let r = match &t.geom {
        TrackGeom::Segment { a, b } => Rect::from_points(*a, *b),
        TrackGeom::Arc { start, mid, end } => {
            let mut r = Rect::EMPTY;
            for p in arc_points(*start, *mid, *end, 1000.0) {
                r.add_point(p);
            }
            r
        }
    };
    r.inflate(t.width / 2)
}

pub fn shape_bbox(s: &Shape) -> Rect {
    match *s {
        Shape::Segment { a, b } | Shape::Rect { a, b } => Rect::from_points(a, b),
        Shape::Arc { start, mid, end } => {
            let mut r = Rect::EMPTY;
            for p in arc_points(start, mid, end, 1000.0) {
                r.add_point(p);
            }
            r
        }
        Shape::Circle { center, radius } => Rect::from_points(center, center).inflate(radius),
    }
}

pub fn graphic_bbox(g: &Graphic) -> Rect {
    let r = match &g.geom {
        GraphicGeom::Simple(s) => shape_bbox(s),
        GraphicGeom::Poly(pts) => {
            let mut r = Rect::EMPTY;
            for p in pts {
                r.add_point(*p);
            }
            r
        }
        GraphicGeom::Text { item, .. } => {
            let l = item.layout(Point::ZERO, 0.0);
            let mut r = Rect::EMPTY;
            for p in l.bbox {
                r.add_point(p);
            }
            r
        }
    };
    r.inflate(g.width / 2)
}

/// Pad outline as a closed polygon in absolute coords (arcs approximated to `err` nm).
pub fn pad_polygon(p: &Pad, err: f64) -> Vec<Point> {
    let (w, h) = (p.size.0 as f64, p.size.1 as f64);
    let local: Vec<(f64, f64)> = match &p.shape {
        PadShape::Circle => circle_pts(0.0, 0.0, w / 2.0, err),
        PadShape::Rect => rect_pts(w, h, 0.0),
        PadShape::Oval => rect_pts(w, h, w.min(h) / 2.0).into_iter().collect(),
        PadShape::RoundRect { rratio } => rect_pts(w, h, w.min(h) * rratio.clamp(0.0, 0.5)),
        PadShape::RoundRectAbs { radius } => rect_pts(w, h, (*radius as f64).clamp(0.0, w.min(h) / 2.0)),
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => chamfer_pts(w, h, w.min(h) * rratio, w.min(h) * chamfer_ratio, *corners),
        PadShape::Trapezoid { delta } => {
            // KiCad: a positive delta y narrows the top edge (top is -y), a positive delta x
            // lowers the right edge's ends relative to the left's (left edge taller).
            let (dx, dy) = (delta.x as f64 / 2.0, delta.y as f64 / 2.0);
            vec![
                (-w / 2.0 + dy, -h / 2.0 - dx),
                (w / 2.0 - dy, -h / 2.0 + dx),
                (w / 2.0 + dy, h / 2.0 - dx),
                (-w / 2.0 - dy, h / 2.0 + dx),
            ]
        }
        PadShape::Custom { anchor_circle, .. } => {
            if *anchor_circle {
                circle_pts(0.0, 0.0, w / 2.0, err)
            } else {
                rect_pts(w, h, 0.0)
            }
        }
    };
    local
        .into_iter()
        .map(|(x, y)| Point::new(x.round() as Nm, y.round() as Nm).rotated(p.angle) + p.pos)
        .collect()
}

fn circle_pts(cx: f64, cy: f64, r: f64, err: f64) -> Vec<(f64, f64)> {
    let step = if r > err { 2.0 * (1.0 - err / r).acos() } else { 1.0 };
    let n = ((std::f64::consts::TAU / step).ceil() as usize).clamp(8, 360);
    (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            (cx + r * t.cos(), cy + r * t.sin())
        })
        .collect()
}

fn rect_pts(w: f64, h: f64, r: f64) -> Vec<(f64, f64)> {
    let (hw, hh) = (w / 2.0, h / 2.0);
    if r <= 0.0 {
        return vec![(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)];
    }
    let mut v = Vec::new();
    let corners = [(hw - r, -hh + r, -90.0f64), (hw - r, hh - r, 0.0), (-hw + r, hh - r, 90.0), (-hw + r, -hh + r, 180.0)];
    for (cx, cy, a0) in corners {
        for k in 0..=6 {
            let t = (a0 + 90.0 * k as f64 / 6.0).to_radians();
            v.push((cx + r * t.cos(), cy + r * t.sin()));
        }
    }
    v
}

/// Rectangle with per-corner chamfers (bit 1=top-left, 2=top-right, 4=bottom-left,
/// 8=bottom-right; top = -y) and rounding radius `r` on the other corners.
fn chamfer_pts(w: f64, h: f64, r: f64, c: f64, corners: u8) -> Vec<(f64, f64)> {
    let (hw, hh) = (w / 2.0, h / 2.0);
    let mut v = Vec::new();
    // Clockwise in screen space starting at top-left: TL, TR, BR, BL.
    let spec = [(1u8, -hw, -hh, 180.0f64), (2, hw, -hh, 270.0), (8, hw, hh, 0.0), (4, -hw, hh, 90.0)];
    for (bit, x, y, a0) in spec {
        let sx = if x < 0.0 { 1.0 } else { -1.0 };
        let sy = if y < 0.0 { 1.0 } else { -1.0 };
        if corners & bit != 0 && c > 0.0 {
            // Two points of the 45-degree cut, in traversal order.
            let p1 = (x, y + sy * c);
            let p2 = (x + sx * c, y);
            let pts = if bit == 1 || bit == 8 { [p1, p2] } else { [p2, p1] };
            v.extend(pts);
        } else if r > 0.0 {
            let (cx, cy) = (x + sx * r, y + sy * r);
            for k in 0..=6 {
                let t = (a0 + 90.0 * k as f64 / 6.0).to_radians();
                v.push((cx + r * t.cos(), cy + r * t.sin()));
            }
        } else {
            v.push((x, y));
        }
    }
    v
}

pub fn pad_bbox(p: &Pad) -> Rect {
    let mut r = Rect::EMPTY;
    for q in pad_polygon(p, 5000.0) {
        r.add_point(q);
    }
    if let PadShape::Custom { prims, .. } = &p.shape {
        for g in prims {
            r = r.union(&graphic_bbox(g));
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chamfered_square() {
        let v = chamfer_pts(2.0, 2.0, 0.0, 0.5, 15);
        assert_eq!(v.len(), 8);
        // Corner points are cut away.
        assert!(!v.iter().any(|&(x, y)| x.abs() == 1.0 && y.abs() == 1.0));
        // Area of a 2x2 square minus four 0.5x0.5/2 triangles = 3.5
        let n = v.len();
        let a: f64 = (0..n).map(|i| v[i].0 * v[(i + 1) % n].1 - v[(i + 1) % n].0 * v[i].1).sum::<f64>() / 2.0;
        assert!((a.abs() - 3.5).abs() < 1e-9, "{a}");
    }
}
