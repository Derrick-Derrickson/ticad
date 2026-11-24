//! Pad shapes: the standard set, custom shapes from primitives, and their KiCad nodes.

use crate::board::*;
use crate::units::{fmt_mm, Nm, Point};
use ticad_sexpr::Sexpr;

/// Named pad shape definition.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadShapeDef {
    pub uuid: String,
}

/// Chamfer corner bits: top-left, top-right, bottom-left, bottom-right (top is -y).
pub const CORNER_TL: u8 = 1;
pub const CORNER_TR: u8 = 2;
pub const CORNER_BL: u8 = 4;
pub const CORNER_BR: u8 = 8;
pub const CORNERS_ALL: u8 = 15;

/// Chamfer of a regular octagon as a fraction of the shorter side: 1 / (2 + sqrt 2), kept to the six digits KiCad files hold.
pub const OCTAGON_CHAMFER_RATIO: f64 = 0.292_893;

impl PadShape {
    /// Octagon: a rectangle with all four corners chamfered at the regular-octagon ratio.
    pub fn octagon() -> PadShape {
        PadShape::ChamferedRect { rratio: 0.0, chamfer_ratio: OCTAGON_CHAMFER_RATIO, corners: CORNERS_ALL }
    }

    /// Rounded rectangle with an absolute corner radius.
    pub fn round_rect_abs(radius: Nm) -> PadShape {
        PadShape::RoundRectAbs { radius }
    }

    /// Corner radius in nm for a rounded rectangle of `size`, clamped to half the short side.
    /// Zero for the other shapes.
    pub fn corner_radius(&self, size: (Nm, Nm)) -> Nm {
        let half = size.0.min(size.1) / 2;
        match self {
            PadShape::RoundRect { rratio } => ((size.0.min(size.1) as f64 * rratio.clamp(0.0, 0.5)).round() as Nm).min(half),
            PadShape::RoundRectAbs { radius } => (*radius).clamp(0, half),
            _ => 0,
        }
    }

    /// The KiCad shape keyword this shape is saved as.
    pub fn kicad_name(&self) -> &'static str {
        match self {
            PadShape::Circle => "circle",
            PadShape::Rect => "rect",
            PadShape::Oval => "oval",
            PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } | PadShape::ChamferedRect { .. } => "roundrect",
            PadShape::Trapezoid { .. } => "trapezoid",
            PadShape::Custom { .. } => "custom",
        }
    }
}

fn node(head: &str, args: &[String]) -> Sexpr {
    let mut v = vec![Sexpr::atom(head)];
    v.extend(args.iter().map(Sexpr::atom));
    Sexpr::list(v)
}

fn ratio_str(r: f64) -> String {
    let s = format!("{:.6}", r);
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn xy(name: &str, p: Point) -> Sexpr {
    node(name, &[fmt_mm(p.x), fmt_mm(p.y)])
}

/// One custom-pad primitive in the pad's own frame (`to_local` undoes position and rotation).
fn primitive(g: &Graphic, to_local: &dyn Fn(Point) -> Point) -> Option<Sexpr> {
    let mut v = match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => vec![Sexpr::atom("gr_line"), xy("start", to_local(*a)), xy("end", to_local(*b))],
        GraphicGeom::Simple(Shape::Rect { a, b }) => vec![Sexpr::atom("gr_rect"), xy("start", to_local(*a)), xy("end", to_local(*b))],
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            vec![Sexpr::atom("gr_arc"), xy("start", to_local(*start)), xy("mid", to_local(*mid)), xy("end", to_local(*end))]
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            let c = to_local(*center);
            vec![Sexpr::atom("gr_circle"), xy("center", c), xy("end", Point::new(c.x + radius, c.y))]
        }
        GraphicGeom::Poly(pts) => {
            let mut p = vec![Sexpr::atom("pts")];
            p.extend(pts.iter().map(|q| xy("xy", to_local(*q))));
            vec![Sexpr::atom("gr_poly"), Sexpr::list(p)]
        }
        GraphicGeom::Text { .. } => return None,
    };
    v.push(node("width", &[fmt_mm(g.width)]));
    v.push(node("fill", &[(if g.filled { "yes" } else { "no" }).into()]));
    Some(Sexpr::list(v))
}

/// The shape-specific child nodes of a KiCad `(pad ...)` for `p`, after the shape keyword
/// (`kicad_name`): ratios, chamfer corners, trapezoid delta, custom options and primitives.
/// Custom primitives are written in the pad's own frame, arcs as arcs.
///
/// NOT yet wired into the product's save path: `ticad-core`'s save patches the original tree and
/// never emits shape nodes, so an in-memory octagon or absolute radius is not written by a real
/// save. A later task that writes pads from the model must call this. Known gaps for that task:
/// the custom `(options (clearance ...))` value is always written as `outline` (the model does not
/// hold the option, so a pad read with `convexhull` would change), and `primitive()` writes
/// `(fill no)` on `gr_line`, which KiCad does not.
pub fn shape_nodes(p: &Pad) -> Vec<Sexpr> {
    let mut out = Vec::new();
    match &p.shape {
        PadShape::Circle | PadShape::Rect | PadShape::Oval => {}
        PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => {
            let m = p.size.0.min(p.size.1).max(1) as f64;
            out.push(node("roundrect_rratio", &[ratio_str(p.shape.corner_radius(p.size) as f64 / m)]));
        }
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
            out.push(node("roundrect_rratio", &[ratio_str(*rratio)]));
            if *corners != 0 {
                out.push(node("chamfer_ratio", &[ratio_str(*chamfer_ratio)]));
                let names = [(CORNER_TL, "top_left"), (CORNER_TR, "top_right"), (CORNER_BL, "bottom_left"), (CORNER_BR, "bottom_right")];
                let list: Vec<String> = names.iter().filter(|(b, _)| corners & b != 0).map(|(_, n)| (*n).to_owned()).collect();
                out.push(node("chamfer", &list));
            }
        }
        PadShape::Trapezoid { delta } => out.push(xy("rect_delta", *delta)),
        PadShape::Custom { anchor_circle, prims } => {
            let anchor = if *anchor_circle { "circle" } else { "rect" };
            out.push(Sexpr::list(vec![Sexpr::atom("options"), node("clearance", &["outline".into()]), node("anchor", &[anchor.into()])]));
            let (ang, pos) = (p.angle, p.pos);
            let to_local = move |q: Point| (q - pos).rotated(-ang);
            let mut pr = vec![Sexpr::atom("primitives")];
            pr.extend(prims.iter().filter_map(|g| primitive(g, &to_local)));
            out.push(Sexpr::list(pr));
        }
    }
    out
}
