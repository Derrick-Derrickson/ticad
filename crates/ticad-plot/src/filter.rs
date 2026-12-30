//! Drill marks, content filters and sketch mode (REQ_OUT_058 to 060, ARCH_OUT_005): a
//! [`PlotHook`], so that every format gets them.
//!
//! Objects are chosen by their role in the model (see [`footprint_text_class`]), never by what a
//! text reads. The default changes nothing.
//!
//! A hole is bare paper: it is cut out of whatever is filled or stroked over it, which every
//! format can draw. In a sketched pad, where there is nothing to cut, its outline is drawn.
//!
//! [`PlotFilter`] applies the [`PlotTransform`] itself, between its two halves: holes are cut after
//! strokes have their final width, and the drawing sheet frame is neither scaled nor mirrored.
//! So give the transform to the filter rather than adding it as a hook of its own, and add hooks
//! that choose or restyle elements before the filter ([`crate::style::PlotStyle`] excepted: it
//! goes after). What the filter adds follows its own switches, not the object visibility of the
//! appearance.

use crate::options::PlotHook;
use crate::plotter::{Element, Page, PlotLayer, Primitive};
use crate::transform::{capsule, chords, PlotTransform};
use crate::traverse::{pad_class, pad_primitives};
use ticad_conn::Connectivity;
use ticad_fab::framework::Settings;
use ticad_geom::poly::{self, End, Join, Polys, Rule};
use ticad_geom::{CopperIndex, ItemRef, P};
use ticad_model::annot::vars::resolved_text;
use ticad_model::annot::{HAlign, TextItem};
use ticad_model::{Board, Footprint, Graphic, GraphicGeom, LayerId, Nm, Pad, Point, Rect};
use ticad_render::ObjectClass;

/// Diameter of a small drill mark (KiCad's), or the hole's if that is smaller.
pub const SMALL_MARK: Nm = 350_000;
/// Stroke width of a sketched outline.
pub const SKETCH_WIDTH: Nm = 100_000;
/// Stroke width of the drawing sheet frame.
const FRAME_WIDTH: Nm = 150_000;
/// Distance of the frame from the edge of the paper.
const FRAME_MARGIN: Nm = 10_000_000;
/// Size of the title block.
const TITLE_BLOCK: (Nm, Nm) = (110_000_000, 34_000_000);
/// How far a text may lie from its field's place and still be the field's (rotation rounds).
const FIELD_SLACK: Nm = 1_000;

/// How holes show in a plot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrillMarks {
    /// Not at all.
    #[default]
    Off,
    /// A dot of [`SMALL_MARK`].
    Small,
    /// The drilled size.
    Actual,
}

/// What one plot holds. See the module documentation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotFilter {
    pub drill_marks: DrillMarks,
    /// Footprint reference designators.
    pub references: bool,
    /// Footprint values.
    pub values: bool,
    /// The other texts of footprints.
    pub footprint_text: bool,
    /// The number of every pad the page shows; on F.Fab and B.Fab those of that side.
    pub pad_numbers: bool,
    /// The border and title block of the drawing sheet.
    pub sheet_frame: bool,
    /// Pads of F.Fab and B.Fab, those of that side's copper with them, as outlines.
    pub sketch_pads: bool,
    /// Scale, mirroring and corrections of the plot.
    pub transform: PlotTransform,
}

impl Default for PlotFilter {
    fn default() -> Self {
        PlotFilter {
            drill_marks: DrillMarks::Off,
            references: true,
            values: true,
            footprint_text: true,
            pad_numbers: false,
            sheet_frame: false,
            sketch_pads: false,
            transform: PlotTransform::default(),
        }
    }
}

impl PlotFilter {
    /// The options from the settings of an output definition: `drill_marks` (`none`, `small` or
    /// `actual`), the switches `references`, `values`, `footprint_text`, `pad_numbers`,
    /// `sheet_frame` and `sketch_pads`, and those of [`PlotTransform::from_settings`]. Those
    /// left out change nothing.
    pub fn from_settings(settings: &Settings) -> Result<PlotFilter, String> {
        let drill_marks = match settings.get_str("drill_marks") {
            None | Some("none") => DrillMarks::Off,
            Some("small") => DrillMarks::Small,
            Some("actual") => DrillMarks::Actual,
            Some(other) => return Err(format!("setting `drill_marks`: plot drill marks `{other}` are not none, small or actual")),
        };
        let default = PlotFilter::default();
        let switch = |key: &str, default: bool| settings.get_bool(key).unwrap_or(default);
        Ok(PlotFilter {
            drill_marks,
            references: switch("references", default.references),
            values: switch("values", default.values),
            footprint_text: switch("footprint_text", default.footprint_text),
            pad_numbers: switch("pad_numbers", default.pad_numbers),
            sheet_frame: switch("sheet_frame", default.sheet_frame),
            sketch_pads: switch("sketch_pads", default.sketch_pads),
            transform: PlotTransform::from_settings(settings)?,
        })
    }

    fn keeps(&self, element: &Element) -> bool {
        match (element.footprint, element.class) {
            (Some(_), ObjectClass::Reference) => self.references,
            (Some(_), ObjectClass::Value) => self.values,
            (Some(_), ObjectClass::Text) => self.footprint_text,
            _ => true,
        }
    }

    /// Add what the pads and vias give the page of layer `l`: sketched outlines and pad numbers
    /// to `elements`, holes to cut to `cut` and holes to outline to `outlined`.
    fn lands(&self, b: &Board, l: LayerId, elements: &mut Vec<Element>, cut: &mut Vec<Element>, outlined: &mut Vec<Element>) {
        let side = match l {
            LayerId::F_FAB => Some(LayerId::F_CU),
            LayerId::B_FAB => Some(LayerId::B_CU),
            _ => None,
        };
        let sketch = self.sketch_pads && side.is_some();
        let marks = self.drill_marks != DrillMarks::Off;
        if !(sketch || self.pad_numbers || marks) {
            return;
        }
        // Numbers go where pads are flashed: unused ones are removed as the traversal removes them.
        let conn: Option<Connectivity> = (self.pad_numbers && l.is_copper() && ticad_conn::any_unused_pad_removal(b))
            .then(|| ticad_conn::compute(b, &CopperIndex::build(b)));
        for (fp_index, (id, f)) in b.footprints.iter_ids().enumerate() {
            for (i, p) in f.pads.iter().enumerate() {
                let item = ItemRef::Pad { fp: fp_index as u32, pad: i as u32 };
                let listed = p.layers.contains(l) && (!l.is_copper() || ticad_conn::copper_on(b, item, l, conn.as_ref()));
                // The layer whose shape of the pad the page shows.
                let shown = match side {
                    Some(side) if p.layers.contains(side) => Some(side),
                    _ => listed.then_some(l),
                };
                let element = |shape| Element { class: pad_class(p), footprint: Some(id), shape };
                if let Some(shown) = shown {
                    if sketch {
                        elements.extend(sketched(p, shown).map(element));
                    }
                    if self.pad_numbers && !p.number.is_empty() {
                        elements.push(element(Primitive::Text(Box::new(pad_number(p, l)))));
                    }
                }
                // A drill goes through every copper layer, flashed there or not.
                if marks
                    && (l.is_copper() || shown.is_some() && (sketch || listed))
                    && let Some(ring) = self.pad_hole(p)
                {
                    if sketch {
                        outlined.push(element(outline(vec![ring])));
                    } else {
                        cut.push(element(filled(vec![ring])));
                    }
                }
            }
        }
        let stack = b.copper_stack();
        if let Some(at) = stack.iter().position(|c| *c == l).filter(|_| marks) {
            for v in &b.vias {
                let position = |x| stack.iter().position(|c| *c == x);
                let top = position(v.layers.0).unwrap_or(0);
                let bottom = position(v.layers.1).unwrap_or(stack.len() - 1);
                if (top.min(bottom)..=top.max(bottom)).contains(&at) && v.drill > 0 {
                    let ring = capsule(v.pos, v.pos, self.mark(v.drill), 1.0);
                    cut.push(Element { class: ObjectClass::Via, footprint: None, shape: filled(vec![ring]) });
                }
            }
        }
    }

    /// The diameter of the mark of a hole `drill` across.
    fn mark(&self, drill: Nm) -> Nm {
        match self.drill_marks {
            DrillMarks::Small => drill.min(SMALL_MARK),
            _ => drill,
        }
    }

    /// The mark of the hole of `p`: a circle, or the slot at its drilled size.
    fn pad_hole(&self, p: &Pad) -> Option<Vec<Point>> {
        let d = p.drill.as_ref()?;
        let (w, h) = d.size;
        let across = w.min(h);
        if across <= 0 {
            return None;
        }
        let centre = p.pos + d.offset.rotated(p.angle);
        let half = match self.drill_marks {
            DrillMarks::Small => Point::ZERO,
            _ => Point::new((w - across) / 2, (h - across) / 2).rotated(p.angle),
        };
        Some(capsule(centre - half, centre + half, self.mark(across), 1.0))
    }
}

impl PlotHook for PlotFilter {
    fn place(&self, page: &Page, points: &mut [Point]) {
        self.transform.place(page, points);
    }

    fn apply(&self, board: &Board, page: &mut Page, layer: &mut PlotLayer, elements: &mut Vec<Element>) {
        let l = layer.id;
        elements.retain(|e| self.keeps(e));
        if self.sketch_pads && matches!(l, LayerId::F_FAB | LayerId::B_FAB) {
            // The pads listed on the layer itself come back as outlines, with the side's.
            elements.retain(|e| !(e.footprint.is_some() && is_pad(e.class)));
        }
        let (mut holes, mut outlined) = (Vec::new(), Vec::new());
        self.lands(board, l, elements, &mut holes, &mut outlined);
        for list in [&mut holes, &mut outlined] {
            self.transform.apply(board, &mut page.clone(), layer, list);
        }
        self.transform.apply(board, page, layer, elements);
        cut(elements, &holes);
        elements.append(&mut outlined);
        if self.sheet_frame {
            frame(board, page, l, elements);
        }
    }
}

/// The role of a footprint's text, from the graphic as the model holds it (variables not
/// substituted): the Reference or Value field's own text or the matching variable is that role,
/// anything else is other text, whatever it reads. A legacy `fp_text reference` or `value` has no
/// field in the model, so there only the string tells.
pub(crate) fn footprint_text_class(f: &Footprint, g: &Graphic) -> ObjectClass {
    let GraphicGeom::Text { item, .. } = &g.geom else { return ObjectClass::Text };
    if item.text.eq_ignore_ascii_case("${REFERENCE}") || draws_field(f, g, "Reference", &f.reference) {
        ObjectClass::Reference
    } else if item.text.eq_ignore_ascii_case("${VALUE}") || draws_field(f, g, "Value", &f.value) {
        ObjectClass::Value
    } else {
        ObjectClass::Text
    }
}

/// Whether `g` is the text of the field `name`, which reads `text`: the one at the field's place
/// on its layer (or, should none be there, any on its layer that reads so).
fn draws_field(f: &Footprint, g: &Graphic, name: &str, text: &str) -> bool {
    let reads = |g: &Graphic| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == text);
    if text.is_empty() || !reads(g) {
        return false;
    }
    let Some(field) = f.field(name) else { return true };
    if !field.visible || g.layer != field.layer {
        return false;
    }
    let at = f.pos + field.position.rotated(f.angle);
    let there = |g: &Graphic| {
        matches!(&g.geom, GraphicGeom::Text { item, .. }
            if (item.at.x - at.x).abs() <= FIELD_SLACK && (item.at.y - at.y).abs() <= FIELD_SLACK)
    };
    there(g) || !f.graphics.iter().any(|o| o.layer == field.layer && reads(o) && there(o))
}

fn is_pad(class: ObjectClass) -> bool {
    matches!(class, ObjectClass::PadFront | ObjectClass::PadBack | ObjectClass::PadThru)
}

fn filled(rings: Vec<Vec<Point>>) -> Primitive {
    Primitive::Polygon { rings, filled: true, width: 0 }
}

fn outline(rings: Vec<Vec<Point>>) -> Primitive {
    Primitive::Polygon { rings, filled: false, width: SKETCH_WIDTH }
}

/// The outline of everything the pad draws on `l`, holes of its shape included.
fn sketched(p: &Pad, l: LayerId) -> impl Iterator<Item = Primitive> {
    let all = pad_primitives(p, l).iter().filter_map(area).fold(Polys::new(), |all, a| poly::union(all, a, Rule::NonZero));
    (!all.is_empty()).then(|| outline(points(&all))).into_iter()
}

/// The number of `p`, along its longer side and sized to fit in it.
fn pad_number(p: &Pad, l: LayerId) -> TextItem {
    let (w, h) = p.size;
    let (long, short, turn) = if h > w { (h, w, 90.0) } else { (w, h, 0.0) };
    let chars = p.number.chars().count().max(1) as Nm;
    let size = (short / 2).min(long * 9 / (10 * chars)).clamp(100_000, 1_500_000);
    let mut item = TextItem {
        text: p.number.clone(),
        at: p.pos,
        angle: p.angle + turn,
        layer: l,
        size: (size, size),
        thickness: size / 8,
        ..TextItem::default()
    };
    item.style.keep_upright = true;
    item
}

fn to_p(p: Point) -> P {
    P::new(p.x as f64, p.y as f64)
}

pub(crate) fn points(polys: &Polys) -> Vec<Vec<Point>> {
    polys.rings().iter().map(|r| r.iter().map(|p| Point::new(p.x.round() as Nm, p.y.round() as Nm)).collect()).collect()
}

/// The extents of what `shape` covers. None for a text, which is never cut.
pub(crate) fn extent(shape: &Primitive) -> Option<Rect> {
    let mut r = Rect::EMPTY;
    let width = match shape {
        Primitive::Line { a, b, width } => {
            r = Rect::from_points(*a, *b);
            *width
        }
        Primitive::Arc { start, mid, end, width } => {
            chords(*start, *mid, *end, 1.0).into_iter().for_each(|p| r.add_point(p));
            *width
        }
        Primitive::Polygon { rings, width, .. } => {
            rings.iter().flatten().for_each(|&p| r.add_point(p));
            *width
        }
        Primitive::Text(_) => return None,
    };
    (!r.is_empty()).then(|| r.inflate(width / 2))
}

/// The area `shape` covers. None for a text or a hairline.
pub(crate) fn area(shape: &Primitive) -> Option<Polys> {
    let stroke = |points: &[P], width: Nm| poly::stroke(points, width as f64 / 2.0, Join::Round, End::Round);
    match shape {
        Primitive::Line { a, b, width } if *width > 0 => {
            let ring: Vec<P> = capsule(*a, *b, *width, 1.0).into_iter().map(to_p).collect();
            Some(poly::union_all(Polys::ring(&ring)))
        }
        Primitive::Arc { start, mid, end, width } if *width > 0 => {
            let path: Vec<P> = chords(*start, *mid, *end, 1.0).into_iter().map(to_p).collect();
            Some(stroke(&path, *width))
        }
        Primitive::Polygon { rings, filled, width } => {
            let mut inside = Polys::new();
            if *filled {
                rings.iter().for_each(|r| inside.push_ring(&r.iter().map(|&p| to_p(p)).collect::<Vec<_>>()));
                inside = poly::union_all(inside);
            }
            if *width > 0 {
                for ring in rings {
                    let closed: Vec<P> = ring.iter().chain(ring.first()).map(|&p| to_p(p)).collect();
                    inside = poly::union(inside, stroke(&closed, *width), Rule::NonZero);
                }
            }
            (!inside.is_empty()).then_some(inside)
        }
        _ => None,
    }
}

/// Take the `holes` (filled polygons) out of every element they overlap. An element they touch
/// becomes a filled polygon; the others are left as they are.
fn cut(elements: &mut Vec<Element>, holes: &[Element]) {
    let mut holes: Vec<(Rect, Vec<P>)> = holes
        .iter()
        .filter_map(|h| match &h.shape {
            Primitive::Polygon { rings, .. } => Some(rings),
            _ => None,
        })
        .flatten()
        .map(|ring| {
            let mut r = Rect::EMPTY;
            ring.iter().for_each(|&p| r.add_point(p));
            (r, ring.iter().map(|&p| to_p(p)).collect())
        })
        .collect();
    // Sorted across the board, so that each element looks only at the holes beside it.
    holes.sort_by_key(|h| h.0.min.x);
    let Some(widest) = holes.iter().map(|h| h.0.width()).max() else { return };
    elements.retain_mut(|e| {
        let Some(bbox) = extent(&e.shape) else { return true };
        let from = holes.partition_point(|h| h.0.min.x < bbox.min.x - widest);
        let mut near = Polys::new();
        for (r, ring) in holes[from..].iter().take_while(|h| h.0.min.x <= bbox.max.x) {
            if r.intersects(&bbox) {
                near.push_ring(ring);
            }
        }
        if near.is_empty() {
            return true;
        }
        let Some(area) = area(&e.shape) else { return true };
        if poly::intersection(area.clone(), near.clone(), Rule::NonZero).is_empty() {
            return true;
        }
        let left = poly::difference(area, near, Rule::NonZero);
        e.shape = filled(points(&left));
        !left.is_empty()
    });
}

/// The border of the drawing sheet and its title block, in the sheet's own place; the page grows
/// to take the sheet in.
fn frame(b: &Board, page: &mut Page, l: LayerId, elements: &mut Vec<Element>) {
    let (w, h) = page.sheet.effective_size();
    if w <= 0 || h <= 0 {
        return;
    }
    page.bbox.add_point(Point::ZERO);
    page.bbox.add_point(Point::new(w, h));
    let margin = FRAME_MARGIN.min(w * 15 / 100).min(h * 15 / 100);
    let (min, max) = (Point::new(margin, margin), Point::new(w - margin, h - margin));
    let block = Point::new(TITLE_BLOCK.0.min((max.x - min.x) * 65 / 100), TITLE_BLOCK.1.min((max.y - min.y) * 35 / 100));
    let corner = max - block;
    let mut push = |shape| elements.push(Element { class: ObjectClass::Graphic, footprint: None, shape });
    let mut line = |a: Point, b: Point| push(Primitive::Line { a, b, width: FRAME_WIDTH });
    for (a, c) in [(min, max), (corner, max)] {
        let (right, left) = (Point::new(c.x, a.y), Point::new(a.x, c.y));
        line(a, right);
        line(right, c);
        line(c, left);
        line(left, a);
    }
    const ROWS: Nm = 4;
    let row = block.y / ROWS;
    for i in 1..ROWS {
        line(Point::new(corner.x, corner.y + row * i), Point::new(max.x, corner.y + row * i));
    }
    let v = &b.vars;
    let comments: Vec<&str> = v.comments.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).collect();
    let rows = [
        format!("Title: {}", v.title),
        format!("Company: {}  Rev: {}", v.company, v.revision),
        format!("Date: {}  Size: {}", v.date, page.sheet.kind),
        comments.join(" | "),
    ];
    let size = (row * 2 / 5).max(1);
    for (i, text) in (0..).zip(rows) {
        if text.is_empty() {
            continue;
        }
        let item = TextItem {
            text,
            at: Point::new(corner.x + size, corner.y + row * i + row / 2),
            layer: l,
            size: (size, size),
            thickness: size / 8,
            h: HAlign::Left,
            ..TextItem::default()
        };
        let item = resolved_text(b, None, &item).into_owned();
        push(Primitive::Text(Box::new(item)));
    }
}
