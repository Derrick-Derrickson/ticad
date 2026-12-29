//! Graphics import types (ARCH_IO_004): what a DXF or SVG parser produces, the options the user
//! picks, and the one conversion to board graphics. Parsers fill a [`ParsedDrawing`] in source
//! units and never round; [`to_graphics`] converts every coordinate to nanometres with a single
//! rounding step. Arcs and circles stay arcs and circles; the board model has no Bézier, so
//! Béziers are flattened to segments here and nowhere else. A source layer with no entry in the
//! layer map is reported in [`GraphicsImport::unmapped_layers`], never dropped silently.

use std::collections::BTreeMap;
use ticad_model::annot::text::TextItem;
use ticad_model::group::Group;
use ticad_model::units::{Nm, Point};
use ticad_model::uuids::new_uuid;
use ticad_model::{Graphic, GraphicGeom, LayerId, NetId, Shape};

/// The length unit of a drawing's coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceUnit {
    Nm,
    Um,
    Mm,
    Cm,
    M,
    Mil,
    In,
    /// PostScript point, 1/72 inch.
    Pt,
    /// CSS pixel, 1/96 inch (SVG user units).
    Px,
}

impl SourceUnit {
    /// Nanometres in one unit.
    pub fn nm(self) -> f64 {
        match self {
            SourceUnit::Nm => 1.0,
            SourceUnit::Um => 1e3,
            SourceUnit::Mm => 1e6,
            SourceUnit::Cm => 1e7,
            SourceUnit::M => 1e9,
            SourceUnit::Mil => 25_400.0,
            SourceUnit::In => 25_400_000.0,
            SourceUnit::Pt => 25_400_000.0 / 72.0,
            SourceUnit::Px => 25_400_000.0 / 96.0,
        }
    }
}

/// A point in source units. The axes are the board's (y grows downward): a parser of a y-up
/// format (DXF) negates y when it fills the drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SrcPoint {
    pub x: f64,
    pub y: f64,
}

impl SrcPoint {
    pub const fn new(x: f64, y: f64) -> Self {
        SrcPoint { x, y }
    }
}

/// One drawing entity, in source units.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceEntity {
    Line { a: SrcPoint, b: SrcPoint },
    /// Arc through three points, as the board model holds it.
    Arc { start: SrcPoint, mid: SrcPoint, end: SrcPoint },
    Circle { center: SrcPoint, radius: f64 },
    /// Open polyline; a closed outline is a [`SourceEntity::Region`].
    Polyline(Vec<SrcPoint>),
    /// Cubic Bézier: start, two control points, end.
    Bezier { p0: SrcPoint, p1: SrcPoint, p2: SrcPoint, p3: SrcPoint },
    /// Closed outline; the last point joins the first.
    Region(Vec<SrcPoint>),
    /// Text anchored at `at`, `height` in source units, `angle` in degrees.
    Text { at: SrcPoint, text: String, height: f64, angle: f64 },
}

/// A named layer of the source file and its entities.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceLayer {
    pub name: String,
    pub entities: Vec<SourceEntity>,
}

/// A parsed drawing, before any conversion.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedDrawing {
    /// The unit the file declares; None when it declares none.
    pub units: Option<SourceUnit>,
    pub layers: Vec<SourceLayer>,
}

/// How a drawing becomes board graphics.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsOptions {
    /// Overrides the file's unit; with neither, millimetres.
    pub unit: Option<SourceUnit>,
    /// Multiplies every length after the unit.
    pub scale: f64,
    /// Where the source origin lands on the board.
    pub origin: Point,
    /// Source layer name to board layer. Layers not listed are not imported and are reported.
    pub layer_map: BTreeMap<String, LayerId>,
    /// Stroke width of every imported line, arc, circle and outline.
    pub line_width: Nm,
    /// Closed regions and circles become filled shapes.
    pub fill_closed: bool,
    /// Name of a group to put every imported graphic in; None for no group.
    pub group: Option<String>,
}

impl Default for GraphicsOptions {
    fn default() -> Self {
        GraphicsOptions {
            unit: None,
            scale: 1.0,
            origin: Point::ZERO,
            layer_map: BTreeMap::new(),
            line_width: 100_000,
            fill_closed: false,
            group: None,
        }
    }
}

/// The result of a conversion.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsImport {
    pub graphics: Vec<Graphic>,
    /// Source layers with entities that have no entry in the layer map, in file order.
    pub unmapped_layers: Vec<String>,
    /// The group holding every graphic, when the options ask for one.
    pub group: Option<Group>,
    /// The unit the conversion used.
    pub unit: SourceUnit,
}

/// Largest distance, in nanometres, between a Bézier and the segments that replace it.
pub const BEZIER_TOLERANCE_NM: f64 = 1_000.0;

/// Convert a drawing to board graphics, rounding once, at this conversion.
pub fn to_graphics(drawing: &ParsedDrawing, opts: &GraphicsOptions) -> GraphicsImport {
    let unit = opts.unit.or(drawing.units).unwrap_or(SourceUnit::Mm);
    let conv = Conv { k: unit.nm() * opts.scale, origin: opts.origin };
    let mut graphics = Vec::new();
    let mut unmapped_layers = Vec::new();
    for layer in &drawing.layers {
        let Some(&board_layer) = opts.layer_map.get(&layer.name) else {
            if !layer.entities.is_empty() && !unmapped_layers.contains(&layer.name) {
                unmapped_layers.push(layer.name.clone());
            }
            continue;
        };
        for e in &layer.entities {
            convert_entity(e, board_layer, opts, &conv, &mut graphics);
        }
    }
    let group = opts.group.as_ref().map(|name| Group {
        name: name.clone(),
        uuid: new_uuid(),
        members: graphics.iter().map(|g| g.uuid.clone()).collect(),
    });
    GraphicsImport { graphics, unmapped_layers, group, unit }
}

/// Source units to nanometres: `origin + round(v * k)`.
struct Conv {
    k: f64,
    origin: Point,
}

impl Conv {
    fn len(&self, v: f64) -> Nm {
        (v * self.k).round() as Nm
    }
    fn pt(&self, p: SrcPoint) -> Point {
        Point::new(self.origin.x + self.len(p.x), self.origin.y + self.len(p.y))
    }
}

fn convert_entity(e: &SourceEntity, layer: LayerId, opts: &GraphicsOptions, c: &Conv, out: &mut Vec<Graphic>) {
    let stroke = |geom: GraphicGeom, filled: bool| Graphic {
        geom,
        layer,
        width: opts.line_width,
        filled,
        net: NetId::NONE,
        uuid: new_uuid(),
    };
    let segments = |pts: &[Point], out: &mut Vec<Graphic>| {
        for w in pts.windows(2).filter(|w| w[0] != w[1]) {
            out.push(stroke(GraphicGeom::Simple(Shape::Segment { a: w[0], b: w[1] }), false));
        }
    };
    match e {
        SourceEntity::Line { a, b } => segments(&[c.pt(*a), c.pt(*b)], out),
        SourceEntity::Arc { start, mid, end } => out.push(stroke(
            GraphicGeom::Simple(Shape::Arc { start: c.pt(*start), mid: c.pt(*mid), end: c.pt(*end) }),
            false,
        )),
        SourceEntity::Circle { center, radius } => out.push(stroke(
            GraphicGeom::Simple(Shape::Circle { center: c.pt(*center), radius: c.len(*radius) }),
            opts.fill_closed,
        )),
        SourceEntity::Polyline(pts) => segments(&pts.iter().map(|p| c.pt(*p)).collect::<Vec<_>>(), out),
        SourceEntity::Bezier { p0, p1, p2, p3 } => segments(&flatten_bezier([*p0, *p1, *p2, *p3], c), out),
        SourceEntity::Region(pts) => {
            let mut pts: Vec<Point> = pts.iter().map(|p| c.pt(*p)).collect();
            pts.dedup();
            if pts.len() > 1 && pts.first() == pts.last() {
                pts.pop();
            }
            if pts.len() >= 3 {
                out.push(stroke(GraphicGeom::Poly(pts), opts.fill_closed));
            }
        }
        SourceEntity::Text { at, text, height, angle } => {
            let h = c.len(*height);
            let item = TextItem {
                uuid: new_uuid(),
                text: text.clone(),
                at: c.pt(*at),
                angle: *angle,
                layer,
                size: (h, h),
                thickness: opts.line_width,
                ..TextItem::default()
            };
            out.push(stroke(GraphicGeom::Text { item, face: None }, false));
        }
    }
}

/// A cubic Bézier as board points: exact end points (they meet the neighbouring entities), and
/// enough uniform steps that the chord error stays under [`BEZIER_TOLERANCE_NM`]. The bound uses
/// the second differences of the control polygon, computed in nanometres before rounding.
fn flatten_bezier(p: [SrcPoint; 4], c: &Conv) -> Vec<Point> {
    let f = |q: SrcPoint| (q.x * c.k, q.y * c.k);
    let [a, b, d, e] = p.map(f);
    let dd = |u: (f64, f64), v: (f64, f64), w: (f64, f64)| (u.0 - 2.0 * v.0 + w.0).hypot(u.1 - 2.0 * v.1 + w.1);
    let m = dd(a, b, d).max(dd(b, d, e));
    // Chord error of n uniform steps is at most 3/4 * m / n^2.
    let n = ((0.75 * m / BEZIER_TOLERANCE_NM).sqrt().ceil() as usize).clamp(1, 1024);
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let s = 1.0 - t;
            let (w0, w1, w2, w3) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
            let x = w0 * a.0 + w1 * b.0 + w2 * d.0 + w3 * e.0;
            let y = w0 * a.1 + w1 * b.1 + w2 * d.1 + w3 * e.1;
            Point::new(c.origin.x + x.round() as Nm, c.origin.y + y.round() as Nm)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(units: Option<SourceUnit>, layers: &[(&str, Vec<SourceEntity>)]) -> ParsedDrawing {
        ParsedDrawing {
            units,
            layers: layers.iter().map(|(n, e)| SourceLayer { name: n.to_string(), entities: e.clone() }).collect(),
        }
    }

    fn map(pairs: &[(&str, LayerId)]) -> BTreeMap<String, LayerId> {
        pairs.iter().map(|(n, l)| (n.to_string(), *l)).collect()
    }

    fn p(x: f64, y: f64) -> SrcPoint {
        SrcPoint::new(x, y)
    }

    #[test]
    fn to_graphics_applies_unit_scale_and_origin() {
        let line = SourceEntity::Line { a: p(0.0, 0.0), b: p(1.0, 0.5) };
        let d = drawing(Some(SourceUnit::In), &[("0", vec![line])]);
        let opts = GraphicsOptions {
            scale: 2.0,
            origin: Point::new(10_000_000, -5_000_000),
            layer_map: map(&[("0", LayerId::DWGS_USER)]),
            ..GraphicsOptions::default()
        };
        let r = to_graphics(&d, &opts);
        assert_eq!(r.unit, SourceUnit::In);
        assert_eq!(r.graphics.len(), 1);
        let g = &r.graphics[0];
        assert_eq!(g.layer, LayerId::DWGS_USER);
        assert_eq!(g.width, opts.line_width);
        assert_eq!(
            g.geom,
            GraphicGeom::Simple(Shape::Segment {
                a: Point::new(10_000_000, -5_000_000),
                b: Point::new(10_000_000 + 50_800_000, -5_000_000 + 25_400_000),
            })
        );

        // The option's unit overrides the file's; with neither, millimetres.
        let r = to_graphics(&d, &GraphicsOptions { unit: Some(SourceUnit::Mil), ..opts.clone() });
        assert_eq!(r.unit, SourceUnit::Mil);
        let GraphicGeom::Simple(Shape::Segment { b, .. }) = r.graphics[0].geom else { panic!() };
        assert_eq!(b, Point::new(10_000_000 + 50_800, -5_000_000 + 25_400));
        let r = to_graphics(&ParsedDrawing { units: None, ..d.clone() }, &GraphicsOptions { scale: 1.0, ..opts.clone() });
        assert_eq!(r.unit, SourceUnit::Mm);

        // One rounding step: 1/3 px at 3x scale is exactly one px, not three rounded thirds.
        let third = SourceEntity::Line { a: p(0.0, 0.0), b: p(1.0 / 3.0, 0.0) };
        let d = drawing(Some(SourceUnit::Px), &[("0", vec![third])]);
        let r = to_graphics(&d, &GraphicsOptions { scale: 3.0, origin: Point::ZERO, ..opts });
        let GraphicGeom::Simple(Shape::Segment { b, .. }) = r.graphics[0].geom else { panic!() };
        assert_eq!(b.x, (SourceUnit::Px.nm()).round() as Nm);
    }

    #[test]
    fn to_graphics_maps_layers_and_reports_unmapped() {
        let line = SourceEntity::Line { a: p(0.0, 0.0), b: p(1.0, 0.0) };
        let d = drawing(
            Some(SourceUnit::Mm),
            &[
                ("OUTLINE", vec![line.clone()]),
                ("SILK", vec![line.clone(), line.clone()]),
                ("NOTES", vec![line.clone()]),
                ("EMPTY", vec![]),
                ("HATCH", vec![line]),
            ],
        );
        let opts = GraphicsOptions {
            layer_map: map(&[("OUTLINE", LayerId::EDGE_CUTS), ("SILK", LayerId::F_SILKS)]),
            group: Some("logo".into()),
            ..GraphicsOptions::default()
        };
        let r = to_graphics(&d, &opts);
        let layers: Vec<LayerId> = r.graphics.iter().map(|g| g.layer).collect();
        assert_eq!(layers, vec![LayerId::EDGE_CUTS, LayerId::F_SILKS, LayerId::F_SILKS]);
        assert_eq!(r.unmapped_layers, vec!["NOTES".to_string(), "HATCH".to_string()]);
        let group = r.group.expect("group asked for");
        assert_eq!(group.name, "logo");
        assert_eq!(group.members, r.graphics.iter().map(|g| g.uuid.clone()).collect::<Vec<_>>());
        let mut uuids: Vec<&String> = r.graphics.iter().map(|g| &g.uuid).collect();
        uuids.sort();
        uuids.dedup();
        assert_eq!(uuids.len(), 3);
    }

    #[test]
    fn closed_shapes_become_filled_polygons_when_asked() {
        let square = SourceEntity::Region(vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0), p(0.0, 0.0)]);
        let circle = SourceEntity::Circle { center: p(5.0, 5.0), radius: 2.0 };
        let open = SourceEntity::Polyline(vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0)]);
        let d = drawing(Some(SourceUnit::Mm), &[("L", vec![square, circle, open])]);
        let base = GraphicsOptions { layer_map: map(&[("L", LayerId::F_SILKS)]), ..GraphicsOptions::default() };

        let filled = to_graphics(&d, &GraphicsOptions { fill_closed: true, ..base.clone() });
        let sq = Point::new;
        assert_eq!(
            filled.graphics[0].geom,
            GraphicGeom::Poly(vec![sq(0, 0), sq(1_000_000, 0), sq(1_000_000, 1_000_000), sq(0, 1_000_000)])
        );
        assert!(filled.graphics[0].filled);
        assert_eq!(filled.graphics[1].geom, GraphicGeom::Simple(Shape::Circle { center: sq(5_000_000, 5_000_000), radius: 2_000_000 }));
        assert!(filled.graphics[1].filled);
        // An open polyline is two segments and never filled.
        assert_eq!(filled.graphics.len(), 4);
        assert!(filled.graphics[2..].iter().all(|g| !g.filled && matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. }))));

        let outline = to_graphics(&d, &base);
        assert!(matches!(outline.graphics[0].geom, GraphicGeom::Poly(_)));
        assert!(outline.graphics.iter().all(|g| !g.filled));
    }

    #[test]
    fn curves_stay_arcs_and_beziers() {
        let arc = SourceEntity::Arc { start: p(1.0, 0.0), mid: p(0.0, 1.0), end: p(-1.0, 0.0) };
        let bez = SourceEntity::Bezier { p0: p(0.0, 0.0), p1: p(0.0, 10.0), p2: p(10.0, 10.0), p3: p(10.0, 0.0) };
        let d = drawing(Some(SourceUnit::Mm), &[("L", vec![arc, bez])]);
        let opts = GraphicsOptions { layer_map: map(&[("L", LayerId::F_SILKS)]), ..GraphicsOptions::default() };
        let r = to_graphics(&d, &opts);

        // The arc stays one arc.
        assert_eq!(
            r.graphics[0].geom,
            GraphicGeom::Simple(Shape::Arc {
                start: Point::new(1_000_000, 0),
                mid: Point::new(0, 1_000_000),
                end: Point::new(-1_000_000, 0),
            })
        );

        // The model has no Bézier: it becomes a chain of segments from its exact start to its
        // exact end, every vertex on the curve and within tolerance of it.
        let segs: Vec<(Point, Point)> = r.graphics[1..]
            .iter()
            .map(|g| match g.geom {
                GraphicGeom::Simple(Shape::Segment { a, b }) => (a, b),
                ref o => panic!("expected a segment, got {o:?}"),
            })
            .collect();
        assert!(segs.len() > 4);
        assert_eq!(segs.first().unwrap().0, Point::new(0, 0));
        assert_eq!(segs.last().unwrap().1, Point::new(10_000_000, 0));
        assert!(segs.windows(2).all(|w| w[0].1 == w[1].0));
        // Midpoint of the curve (t = 1/2) is (5, 7.5) mm; the chain passes within tolerance.
        let mid = (5_000_000.0, 7_500_000.0);
        let near = segs.iter().any(|(a, b)| {
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((mid.0 - ax) * dx + (mid.1 - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (ax + t * dx - mid.0).hypot(ay + t * dy - mid.1) <= BEZIER_TOLERANCE_NM
        });
        assert!(near);
    }
}
