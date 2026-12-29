//! The capacitive touch sensor generators (T3.153, ARCH_LIB_004, REQ_LIB_066): buttons, linear
//! sliders and wheels.
//!
//! A sensor is bare front copper under the solder mask: its pads are edge connector pads, which
//! take no paste and need no mask opening, and the footprint is left out of the BOM and the
//! placement files. A slider or wheel segment is a custom pad, a filled polygon with a round
//! anchor inside it, and its neighbour's edge is the same zigzag shifted by the gap, so the
//! chevrons interdigitate and the clearance is the same all along. The ground ring of a button is
//! a custom pad of strokes: two outlines and a 45 degree cross-hatch between them.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use ticad_model::units::fmt_mm;
use ticad_model::{Footprint, Graphic, GraphicGeom, LayerId, LayerSet, Nm, Pad, PadKind, PadShape, Point, Rect, Shape};

use super::ipc7351;
use super::tht::{centred_box, count, int, length, positive};
use super::{
    ASSEMBLY_WIDTH, Generator, GeneratorRegistry, PadStyle, Param, ParamKind, ParamValue, Params, Schema,
    add_reference_value, clip_segment, courtyard, courtyard_rect, graphic, new_footprint, pads_extent,
};

/// The most segments of a slider or wheel.
const MAX_SEGMENTS: i64 = 64;
/// The most chevrons along one gap.
const MAX_TEETH: i64 = 16;
/// The most hatch strokes each way.
const MAX_HATCH: Nm = 1_000;
/// Courtyard margin round the copper.
const COURTYARD_EXCESS: Nm = 250_000;
/// The anchor of a segment is at most and at least this wide.
const ANCHOR: (Nm, Nm) = (1_000_000, 50_000);
/// Added to the gap so that rounding to whole nanometres cannot take it under the clearance.
const ROUNDING: Nm = 8;
/// The most angle one chord of a wheel segment's arc spans.
const ARC_STEP: f64 = PI / 90.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Button,
    Slider,
    Wheel,
}

/// Add the touch sensor generators to `registry`.
pub(super) fn register(registry: &mut GeneratorRegistry) -> Result<(), String> {
    [Family::Button, Family::Slider, Family::Wheel]
        .into_iter()
        .try_for_each(|f| registry.register(Arc::new(Touch(f))))
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x.round() as Nm, y.round() as Nm)
}

/// The point at `radius` and `angle` from the origin.
fn polar(radius: f64, angle: f64) -> Point {
    point(radius * angle.cos(), radius * angle.sin())
}

/// A sensor pad: front copper only.
fn style(shape: PadShape, size: (Nm, Nm)) -> PadStyle {
    PadStyle { kind: PadKind::Connect, shape, size, drill: None, layers: LayerSet::single(LayerId::F_CU) }
}

/// The custom pad `number` of `prims`, anchored by a circle of diameter `anchor` at `pos`.
fn custom(number: &str, pos: Point, anchor: Nm, prims: Vec<Graphic>) -> Pad {
    style(PadShape::Custom { anchor_circle: true, prims }, (anchor, anchor)).at(number, pos)
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { ((px * dx + py * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    (px - t * dx).hypot(py - t * dy)
}

/// The segment pad `number` filling `outline`, anchored at `anchor`, a point inside it.
fn segment(number: usize, outline: Vec<Point>, anchor: Point) -> Result<Pad, String> {
    let n = outline.len();
    let clear = (0..n).map(|i| distance_to_segment(anchor, outline[i], outline[(i + 1) % n])).fold(f64::MAX, f64::min);
    // Half the room there is, so the anchor stays well inside.
    let size = ANCHOR.0.min(clear as Nm);
    if size < ANCHOR.1 {
        return Err("the segments are too narrow for an anchor pad".to_owned());
    }
    let copper = graphic(GraphicGeom::Poly(outline), LayerId::F_CU, 0, true);
    Ok(custom(&number.to_string(), anchor, size, vec![copper]))
}

/// The horizontal distance between two zigzag edges `clearance` apart, whose runs advance `run`
/// for each `depth` they move sideways.
fn shift(clearance: Nm, depth: Nm, run: f64) -> Nm {
    (clearance as f64 * (depth as f64).hypot(run) / run).ceil() as Nm + ROUNDING
}

/// The sideways offset of vertex `k` of a zigzag.
fn zig(k: usize, depth: Nm) -> Nm {
    if k % 2 == 1 { depth } else { 0 }
}

/// A sensor footprint of `pads`, its assembly drawing `outline` on the fabrication layer.
fn sensor(name: &str, pads: Vec<Pad>, outline: Vec<Shape>) -> Result<Footprint, String> {
    let (grid, _, _) = ipc7351::drawing_rules();
    let extent = pads_extent(&pads);
    let mut fp = new_footprint(name)?;
    fp.graphics.push(courtyard(extent, COURTYARD_EXCESS, grid));
    fp.graphics
        .extend(outline.into_iter().map(|s| graphic(GraphicGeom::Simple(s), LayerId::F_FAB, ASSEMBLY_WIDTH, false)));
    fp.pads = pads;
    fp.attrs.exclude_from_bom = true;
    fp.attrs.exclude_from_pos_files = true;
    add_reference_value(&mut fp, courtyard_rect(extent, COURTYARD_EXCESS, grid));
    Ok(fp)
}

fn slider(p: &Params) -> Result<Footprint, String> {
    let segments = count(p, "segments", 2, MAX_SEGMENTS)?;
    let teeth = count(p, "teeth", 1, MAX_TEETH)?;
    let (width, height) = (positive(p, "segment_width")?, positive(p, "height")?);
    let (depth, clearance) = (positive(p, "tooth_depth")?, positive(p, "clearance")?);
    if depth > width {
        return Err(format!("tooth_depth is at most the segment width, not {}mm", fmt_mm(depth)));
    }
    let runs = 2 * teeth;
    let run = height / runs as Nm;
    if run < ANCHOR.1 {
        return Err(format!("height is too small for {teeth} teeth"));
    }
    let gap = shift(clearance, depth, run as f64);
    let length = segments as Nm * width + (segments as Nm - 1) * gap;
    let y = |k: usize| -height / 2 + height * k as Nm / runs as Nm;
    let pads = (0..segments)
        .map(|i| {
            // Where the zigzag edge starts; the straight ends lie half a tooth in from it.
            let x = -length / 2 - depth / 2 + i as Nm * (width + gap);
            let (first, last) = (i == 0, i == segments - 1);
            let mut outline = Vec::new();
            if last {
                let end = x + width + depth / 2;
                outline.extend([Point::new(end, y(0)), Point::new(end, y(runs))]);
            } else {
                outline.extend((0..=runs).map(|k| Point::new(x + width + zig(k, depth), y(k))));
            }
            if first {
                let end = x + depth / 2;
                outline.extend([Point::new(end, y(runs)), Point::new(end, y(0))]);
            } else {
                outline.extend((0..=runs).rev().map(|k| Point::new(x + zig(k, depth), y(k))));
            }
            // Midway along the first run, where both edges are half a tooth out.
            let anchor = Point::new(x + width / 2 + depth / 2, (y(0) + y(1)) / 2);
            segment(i + 1, outline, anchor)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let body = centred_box(length, height);
    let name = format!("TouchSlider_{segments}x_{}x{}mm", fmt_mm(length / 1000 * 1000), fmt_mm(height));
    sensor(&name, pads, vec![Shape::Rect { a: body.min, b: body.max }])
}

fn wheel(p: &Params) -> Result<Footprint, String> {
    let segments = count(p, "segments", 3, MAX_SEGMENTS)?;
    let teeth = count(p, "teeth", 1, MAX_TEETH)?;
    let (outer, inner) = (positive(p, "outer_diameter")?, positive(p, "inner_diameter")?);
    let (depth, clearance) = (positive(p, "tooth_depth")?, positive(p, "clearance")?);
    if inner >= outer {
        return Err("inner_diameter is less than the outer diameter".to_owned());
    }
    let (r_in, r_out) = (inner as f64 / 2.0, outer as f64 / 2.0);
    let runs = 2 * teeth;
    let step = (r_out - r_in) / runs as f64;
    let too_deep = || format!("tooth_depth {}mm is too large for this ring", fmt_mm(depth));
    // Each boundary between segments is a zigzag along a ray; its two sides are `half` to
    // either side of the ray, and end on the circles. The last run is a little short for that.
    let end = |radius: f64, half: f64| (radius * radius - half * half).max(0.0).sqrt();
    // The gap follows from the last run and the last run from the gap; this settles fast.
    let (mut gap, mut short) = (0.0, step);
    for _ in 0..8 {
        gap = shift(clearance, depth, short) as f64;
        short = end(r_out, gap / 2.0) - (r_out - step);
        if short < ANCHOR.1 as f64 {
            return Err("outer_diameter leaves too narrow a ring for the teeth and clearance".to_owned());
        }
    }
    let half = gap / 2.0;
    let narrowest = 2.0 * r_in * (PI / segments as f64).sin() - gap;
    if depth as f64 >= narrowest || (end(r_out - step, 0.0)).hypot(depth as f64 + half) >= r_out {
        return Err(too_deep());
    }
    let along = |k: usize| match k {
        0 => end(r_in, half),
        k if k == runs => end(r_out, half),
        k => r_in + step * k as f64,
    };
    let sector = TAU / segments as f64;
    // Vertex `k` of the side `offset` from the ray at `angle`.
    let vertex = |angle: f64, k: usize, offset: f64| {
        let (x, y) = (along(k), zig(k, depth) as f64 + offset);
        let (sin, cos) = angle.sin_cos();
        point(x * cos - y * sin, x * sin + y * cos)
    };
    // The points strictly between the two ends of an arc.
    let arc = |radius: f64, from: f64, to: f64| {
        let n = ((to - from).abs() / ARC_STEP).ceil().max(1.0) as usize;
        (1..n).map(move |i| polar(radius, from + (to - from) * i as f64 / n as f64))
    };
    let pads = (0..segments)
        .map(|i| {
            // The first segment starts at the top; they follow clockwise on the screen.
            let from = -PI / 2.0 + sector * i as f64;
            let to = from + sector;
            let mut outline: Vec<Point> = (0..=runs).map(|k| vertex(from, k, half)).collect();
            let out = (half / r_out).asin();
            outline.extend(arc(r_out, from + out, to - out));
            outline.extend((0..=runs).rev().map(|k| vertex(to, k, -half)));
            let back = (half / r_in).asin();
            outline.extend(arc(r_in, to - back, from + back));
            // Midway along the first run, between the two sides.
            let radius = (along(0) + along(1)) / 2.0;
            let mid = depth as f64 / 2.0;
            let angle = from + (((mid + half) / radius).atan() + sector + ((mid - half) / radius).atan()) / 2.0;
            segment(i + 1, outline, polar(radius, angle))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let circle = |d: Nm| Shape::Circle { center: Point::ZERO, radius: d / 2 };
    let name = format!("TouchWheel_{segments}x_D{}x{}mm", fmt_mm(outer), fmt_mm(inner));
    sensor(&name, pads, vec![circle(outer), circle(inner)])
}

/// The hatch and outlines of the ground ring `gap` from a button of `size`.
struct Ring {
    gap: Nm,
    width: Nm,
    stroke: Nm,
    pitch: Nm,
}

impl Ring {
    fn read(p: &Params) -> Result<Ring, String> {
        let ring = Ring {
            gap: positive(p, "ring_gap")?,
            width: positive(p, "ring_width")?,
            stroke: positive(p, "hatch_width")?,
            pitch: positive(p, "hatch_pitch")?,
        };
        if ring.width < 2 * ring.stroke {
            return Err("ring_width is at least two hatch widths".to_owned());
        }
        if ring.pitch <= ring.stroke {
            return Err("hatch_pitch is more than the hatch width".to_owned());
        }
        Ok(ring)
    }

    /// How far the inner and outer outlines' centre lines are from the button.
    fn centre_lines(&self) -> (Nm, Nm) {
        (self.gap + self.stroke / 2, self.gap + self.width - self.stroke / 2)
    }

    fn line(&self, shape: Shape) -> Graphic {
        graphic(GraphicGeom::Simple(shape), LayerId::F_CU, self.stroke, false)
    }

    /// The distances of the hatch strokes from the centre, out to `reach`.
    fn offsets(&self, reach: Nm) -> Result<impl Iterator<Item = Nm> + use<>, String> {
        let n = reach / self.pitch;
        if n > MAX_HATCH {
            return Err("hatch_pitch is too small for a button of this size".to_owned());
        }
        let pitch = self.pitch;
        Ok((-n..=n).map(move |k| k * pitch))
    }

    /// The pad round a button of `diameter`, anchored at the top of the inner outline.
    fn round(&self, diameter: Nm) -> Result<Pad, String> {
        let (near, far) = self.centre_lines();
        let (r_in, r_out) = (diameter / 2 + near, diameter / 2 + far);
        // Quarter arcs, not circles: the geometry kernel takes an arc exactly and draws a circle
        // as chords, which on a large button cut into the gap.
        let mut prims: Vec<Graphic> = [r_in, r_out]
            .into_iter()
            .flat_map(|r| {
                let m = (r as f64 * std::f64::consts::FRAC_1_SQRT_2).round() as Nm;
                let ends = [Point::new(0, -r), Point::new(r, 0), Point::new(0, r), Point::new(-r, 0)];
                let mids = [Point::new(m, -m), Point::new(m, m), Point::new(-m, m), Point::new(-m, -m)];
                (0..4).map(move |i| Shape::Arc { start: ends[i], mid: mids[i], end: ends[(i + 1) % 4] })
            })
            .map(|arc| self.line(arc))
            .collect();
        let (inner, outer) = (r_in as f64, r_out as f64);
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        for slope in [1.0, -1.0] {
            for offset in self.offsets(r_out)? {
                let o = offset as f64;
                if o.abs() >= outer {
                    continue;
                }
                // The stroke runs along (1, slope) at `o` from the centre.
                let at = |s: f64| point((s - o * slope) * diagonal, (s * slope + o) * diagonal);
                let chord = (outer * outer - o * o).sqrt();
                let parts = if o.abs() < inner {
                    let hole = (inner * inner - o * o).sqrt();
                    vec![(-chord, -hole), (hole, chord)]
                } else {
                    vec![(-chord, chord)]
                };
                prims.extend(parts.into_iter().map(|(a, b)| self.line(Shape::Segment { a: at(a), b: at(b) })));
            }
        }
        Ok(custom("2", Point::new(0, -r_in), self.stroke, prims))
    }

    /// The pad round a button of `width` by `height`, anchored at the top of the inner outline.
    fn rect(&self, width: Nm, height: Nm) -> Result<Pad, String> {
        let (near, far) = self.centre_lines();
        let inner = centred_box(width, height).inflate(near);
        let outer = centred_box(width, height).inflate(far);
        let mut prims: Vec<Graphic> =
            [inner, outer].map(|r: Rect| self.line(Shape::Rect { a: r.min, b: r.max })).into();
        // The strokes y = x + c and y = c - x, each cut to the outer box and then round the inner.
        let step = (self.pitch as f64 * std::f64::consts::SQRT_2).round() as Nm;
        let reach = outer.max.x + outer.max.y;
        let n = reach / step;
        if n > MAX_HATCH {
            return Err("hatch_pitch is too small for a button of this size".to_owned());
        }
        for slope in [1, -1] {
            for c in (-n..=n).map(|k| k * step) {
                // y = slope * x + c within the outer box.
                let (lo, hi) = if slope > 0 { (outer.min.y - c, outer.max.y - c) } else { (c - outer.max.y, c - outer.min.y) };
                let (from, to) = (lo.max(outer.min.x), hi.min(outer.max.x));
                if from >= to {
                    continue;
                }
                let at = |x: Nm| Point::new(x, slope * x + c);
                prims.extend(
                    clip_segment(at(from), at(to), &[inner])
                        .into_iter()
                        .filter(|(a, b)| a != b)
                        .map(|(a, b)| self.line(Shape::Segment { a, b })),
                );
            }
        }
        Ok(custom("2", Point::new(0, inner.min.y), self.stroke, prims))
    }
}

fn button(p: &Params) -> Result<Footprint, String> {
    let ring = p.bool("ground_ring").unwrap_or(false).then(|| Ring::read(p)).transpose()?;
    let suffix = if ring.is_some() { "_GndRing" } else { "" };
    if p.text("shape") == Some("rect") {
        let (width, height) = (positive(p, "width")?, positive(p, "height")?);
        let mut pads = vec![style(PadShape::Rect, (width, height)).at("1", Point::ZERO)];
        if let Some(ring) = &ring {
            pads.push(ring.rect(width, height)?);
        }
        let body = centred_box(width, height);
        let name = format!("TouchButton_Rect_{}x{}mm{suffix}", fmt_mm(width), fmt_mm(height));
        sensor(&name, pads, vec![Shape::Rect { a: body.min, b: body.max }])
    } else {
        let diameter = positive(p, "diameter")?;
        let mut pads = vec![style(PadShape::Circle, (diameter, diameter)).at("1", Point::ZERO)];
        if let Some(ring) = &ring {
            pads.push(ring.round(diameter)?);
        }
        let name = format!("TouchButton_Round_D{}mm{suffix}", fmt_mm(diameter));
        sensor(&name, pads, vec![Shape::Circle { center: Point::ZERO, radius: diameter / 2 }])
    }
}

/// One generator of the three.
struct Touch(Family);

impl Generator for Touch {
    fn id(&self) -> &str {
        match self.0 {
            Family::Button => "touch_button",
            Family::Slider => "touch_slider",
            Family::Wheel => "touch_wheel",
        }
    }

    fn description(&self) -> &str {
        match self.0 {
            Family::Button => "Capacitive touch button, round or rectangular, with an optional hatched ground ring",
            Family::Slider => "Capacitive touch slider of interdigitated chevron segments",
            Family::Wheel => "Capacitive touch wheel of interdigitated segments round a ring",
        }
    }

    fn params(&self) -> Schema {
        let clearance = length("clearance", 0.5, "Gap between neighbouring segments.");
        let teeth = int("teeth", 1, "Chevrons along each gap.");
        match self.0 {
            Family::Button => Schema::new()
                .with(
                    Param::with_default("shape", ParamKind::Text, ParamValue::Text("round".to_owned()))
                        .choices(["round", "rect"])
                        .doc("Shape of the button."),
                )
                .with(length("diameter", 10.0, "Diameter of a round button."))
                .with(length("width", 10.0, "Width of a rectangular button."))
                .with(length("height", 10.0, "Height of a rectangular button."))
                .with(
                    Param::with_default("ground_ring", ParamKind::Bool, ParamValue::Bool(false))
                        .doc("Add a hatched ground ring as pad 2."),
                )
                .with(length("ring_gap", 1.0, "Gap between the button and the ground ring."))
                .with(length("ring_width", 2.0, "Width of the ground ring."))
                .with(length("hatch_width", 0.2, "Width of the ring's strokes."))
                .with(length("hatch_pitch", 1.0, "Distance between the ring's hatch strokes.")),
            Family::Slider => Schema::new()
                .with(int("segments", 5, "Number of segments."))
                .with(length("segment_width", 8.0, "Width of a segment, along the slider."))
                .with(length("height", 12.0, "Height of the slider."))
                .with(length("tooth_depth", 3.0, "How far a chevron reaches along the slider."))
                .with(teeth)
                .with(clearance),
            Family::Wheel => Schema::new()
                .with(int("segments", 8, "Number of segments."))
                .with(length("outer_diameter", 40.0, "Outer diameter of the ring."))
                .with(length("inner_diameter", 16.0, "Inner diameter of the ring."))
                .with(length("tooth_depth", 2.0, "How far a chevron reaches round the ring."))
                .with(teeth)
                .with(clearance),
        }
    }

    fn generate(&self, params: &Params) -> Result<Footprint, String> {
        match self.0 {
            Family::Button => button(params),
            Family::Slider => slider(params),
            Family::Wheel => wheel(params),
        }
    }
}
