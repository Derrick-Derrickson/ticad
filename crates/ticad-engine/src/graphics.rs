//! Graphic primitives on any layer (`draw.line`, `draw.arc`, `draw.circle`, `draw.rect`,
//! `draw.polygon`, `draw.bezier`) (T2.425, REQ_BRD_001).

use ticad_core::{new_uuid, Op};
use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape};
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};
use ticad_model::Item;

use crate::{fmt_mm, resolve_layer, Engine, EngineError, R};

const BEZIER_STEPS: usize = 24;

fn check_pt(pt: (f64, f64), label: &str) -> R<()> {
    if !pt.0.is_finite() || !pt.1.is_finite() {
        return Err(EngineError(format!("{label} coordinates must be finite")));
    }
    Ok(())
}

fn make_graphic_op(layer: LayerId, geom: GraphicGeom, width: Nm) -> Op {
    Op::Add(Item::Graphic(Graphic {
        geom,
        layer,
        width,
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    }))
}

pub(crate) fn line_op(layer: LayerId, start: (f64, f64), end: (f64, f64), width: Nm) -> R<Op> {
    check_pt(start, "start")?;
    check_pt(end, "end")?;
    let a = Point::mm(start.0, start.1);
    let b = Point::mm(end.0, end.1);
    if a == b {
        return Err(EngineError("line start and end points must be distinct".into()));
    }
    Ok(make_graphic_op(layer, GraphicGeom::Simple(Shape::Segment { a, b }), width))
}

pub(crate) fn arc_op(
    layer: LayerId,
    start: (f64, f64),
    mid: (f64, f64),
    end: (f64, f64),
    width: Nm,
) -> R<Op> {
    check_pt(start, "start")?;
    check_pt(mid, "mid")?;
    check_pt(end, "end")?;
    let cross = (mid.0 - start.0) * (end.1 - start.1) - (mid.1 - start.1) * (end.0 - start.0);
    if cross.abs() <= 1e-6 {
        return Err(EngineError("arc start, mid, and end points must not be collinear".into()));
    }
    Ok(make_graphic_op(
        layer,
        GraphicGeom::Simple(Shape::Arc {
            start: Point::mm(start.0, start.1),
            mid: Point::mm(mid.0, mid.1),
            end: Point::mm(end.0, end.1),
        }),
        width,
    ))
}

pub(crate) fn circle_op(layer: LayerId, center: (f64, f64), radius_mm: f64, width: Nm) -> R<Op> {
    check_pt(center, "center")?;
    if !radius_mm.is_finite() || radius_mm <= 1e-4 {
        return Err(EngineError("circle radius must be positive".into()));
    }
    let radius = (radius_mm * 1e6).round() as Nm;
    Ok(make_graphic_op(
        layer,
        GraphicGeom::Simple(Shape::Circle {
            center: Point::mm(center.0, center.1),
            radius,
        }),
        width,
    ))
}

pub(crate) fn rect_op(layer: LayerId, start: (f64, f64), end: (f64, f64), width: Nm) -> R<Op> {
    check_pt(start, "start")?;
    check_pt(end, "end")?;
    if (end.0 - start.0).abs() <= 1e-4 || (end.1 - start.1).abs() <= 1e-4 {
        return Err(EngineError("rectangle must have non-zero width and height".into()));
    }
    Ok(make_graphic_op(
        layer,
        GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(start.0, start.1),
            b: Point::mm(end.0, end.1),
        }),
        width,
    ))
}

pub(crate) fn polygon_op(layer: LayerId, points: &[(f64, f64)], width: Nm) -> R<Op> {
    if points.len() < 3 {
        return Err(EngineError("polygon needs at least 3 points".into()));
    }
    for pt in points {
        check_pt(*pt, "polygon")?;
    }
    let mut area2 = 0.0_f64;
    for i in 0..points.len() {
        let (x0, y0) = points[i];
        let (x1, y1) = points[(i + 1) % points.len()];
        area2 += x0 * y1 - x1 * y0;
    }
    if area2.abs() <= 1e-6 {
        return Err(EngineError("polygon must have non-zero area".into()));
    }
    let pts = points.iter().map(|&(x, y)| Point::mm(x, y)).collect();
    Ok(make_graphic_op(layer, GraphicGeom::Poly(pts), width))
}

pub(crate) fn bezier_ops(
    layer: LayerId,
    start: (f64, f64),
    ctrl1: (f64, f64),
    ctrl2: (f64, f64),
    end: (f64, f64),
    width: Nm,
) -> R<Vec<Op>> {
    check_pt(start, "start")?;
    check_pt(ctrl1, "ctrl1")?;
    check_pt(ctrl2, "ctrl2")?;
    check_pt(end, "end")?;

    let mut ops = Vec::with_capacity(BEZIER_STEPS);
    let mut prev = Point::mm(start.0, start.1);
    for i in 1..=BEZIER_STEPS {
        let pt = if i == BEZIER_STEPS {
            Point::mm(end.0, end.1)
        } else {
            let t = i as f64 / BEZIER_STEPS as f64;
            let u = 1.0 - t;
            let x = u * u * u * start.0
                + 3.0 * u * u * t * ctrl1.0
                + 3.0 * u * t * t * ctrl2.0
                + t * t * t * end.0;
            let y = u * u * u * start.1
                + 3.0 * u * u * t * ctrl1.1
                + 3.0 * u * t * t * ctrl2.1
                + t * t * t * end.1;
            Point::mm(x, y)
        };
        if pt != prev {
            ops.push(make_graphic_op(
                layer,
                GraphicGeom::Simple(Shape::Segment { a: prev, b: pt }),
                width,
            ));
            prev = pt;
        }
    }
    if ops.is_empty() {
        return Err(EngineError("bezier curve must have non-zero length".into()));
    }
    Ok(ops)
}

impl Engine {
    fn resolve_draw_layer_width(&self, layer_name: &str, width_nm: Option<Nm>) -> R<(LayerId, Nm)> {
        let board = self.board()?;
        let layer = resolve_layer(board, layer_name)?;
        let width = match width_nm {
            Some(w) if w > 0 => w,
            Some(_) => return Err(EngineError("stroke width must be positive".into())),
            None => board.text_graphic_defaults.for_layer(layer).line_width,
        };
        Ok((layer, width))
    }

    /// Draw a straight graphic line on `layer_name`.
    pub fn draw_line(
        &mut self,
        layer_name: &str,
        start: (f64, f64),
        end: (f64, f64),
        width_nm: Option<Nm>,
    ) -> R<String> {
        let (layer, width) = self.resolve_draw_layer_width(layer_name, width_nm)?;
        let op = line_op(layer, start, end, width)?;
        self.apply(vec![op])?;
        Ok(format!(
            "drew line on {layer} from {},{} to {},{} (width {})",
            start.0, start.1, end.0, end.1, fmt_mm(width)
        ))
    }

    /// Draw a circular arc through `start`, `mid`, `end` on `layer_name` (stored as a true arc).
    pub fn draw_arc(
        &mut self,
        layer_name: &str,
        start: (f64, f64),
        mid: (f64, f64),
        end: (f64, f64),
        width_nm: Option<Nm>,
    ) -> R<String> {
        let (layer, width) = self.resolve_draw_layer_width(layer_name, width_nm)?;
        let op = arc_op(layer, start, mid, end, width)?;
        self.apply(vec![op])?;
        Ok(format!(
            "drew arc on {layer} from {},{} via {},{} to {},{} (width {})",
            start.0, start.1, mid.0, mid.1, end.0, end.1, fmt_mm(width)
        ))
    }

    /// Draw a circle on `layer_name`.
    pub fn draw_circle(
        &mut self,
        layer_name: &str,
        center: (f64, f64),
        radius_mm: f64,
        width_nm: Option<Nm>,
    ) -> R<String> {
        let (layer, width) = self.resolve_draw_layer_width(layer_name, width_nm)?;
        let op = circle_op(layer, center, radius_mm, width)?;
        self.apply(vec![op])?;
        Ok(format!(
            "drew circle on {layer} at {},{} radius {}mm (width {})",
            center.0, center.1, radius_mm, fmt_mm(width)
        ))
    }

    /// Draw a rectangle on `layer_name`.
    pub fn draw_rect(
        &mut self,
        layer_name: &str,
        start: (f64, f64),
        end: (f64, f64),
        width_nm: Option<Nm>,
    ) -> R<String> {
        let (layer, width) = self.resolve_draw_layer_width(layer_name, width_nm)?;
        let op = rect_op(layer, start, end, width)?;
        self.apply(vec![op])?;
        Ok(format!(
            "drew rectangle on {layer} from {},{} to {},{} (width {})",
            start.0, start.1, end.0, end.1, fmt_mm(width)
        ))
    }

    /// Draw a closed polygon on `layer_name`.
    pub fn draw_polygon(
        &mut self,
        layer_name: &str,
        points: &[(f64, f64)],
        width_nm: Option<Nm>,
    ) -> R<String> {
        let (layer, width) = self.resolve_draw_layer_width(layer_name, width_nm)?;
        let op = polygon_op(layer, points, width)?;
        self.apply(vec![op])?;
        Ok(format!(
            "drew {}-point polygon on {layer} (width {})",
            points.len(),
            fmt_mm(width)
        ))
    }

    /// Draw a cubic Bezier curve on `layer_name` in one commit.
    pub fn draw_bezier(
        &mut self,
        layer_name: &str,
        start: (f64, f64),
        ctrl1: (f64, f64),
        ctrl2: (f64, f64),
        end: (f64, f64),
        width_nm: Option<Nm>,
    ) -> R<String> {
        let (layer, width) = self.resolve_draw_layer_width(layer_name, width_nm)?;
        let ops = bezier_ops(layer, start, ctrl1, ctrl2, end, width)?;
        let segs = ops.len();
        self.apply(ops)?;
        Ok(format!(
            "drew bezier on {layer} from {},{} to {},{} ({segs} segments, width {})",
            start.0, start.1, end.0, end.1, fmt_mm(width)
        ))
    }
}
