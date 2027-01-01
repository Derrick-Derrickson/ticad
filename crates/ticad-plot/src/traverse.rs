//! The one traversal of the board behind every plot. It knows nothing of output formats.
//!
//! The objects of each page are listed in a fixed order, turned into primitives in parallel and
//! joined in that order, so a plot does not depend on the thread count (ARCH_CORE_009).

use crate::filter::footprint_text_class;
use crate::options::{PlotAppearance, PlotFiles, PlotOptions};
use crate::plotter::{Element, Page, Placed, PlotLayer, Plotter, Primitive};
use ticad_conn::Connectivity;
use ticad_fab::framework::Snapshot;
use ticad_geom::par::{par_items, NoCtx};
use std::collections::HashSet;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::annot::{Barcode, DimKind, Dimension, TextItem, TextOrientation};
use ticad_model::geom::{graphic_bbox, pad_bbox, pad_polygon};
use ticad_model::store::ItemId;
use ticad_model::{Board, Footprint, Graphic, GraphicGeom, LayerId, Nm, Pad, PadKind, PadShape, Point, Rect, Shape, TrackGeom};
use ticad_render::{ClassTable, FillMode, ObjectClass, ZoneDisplayMode};

/// Chord error of polygon pads, nm (the renderer's).
const ARC_ERR: f64 = 2_000.0;
/// Stroke width of dimension and leader lines and text, which the model does not store.
const ANNOTATION_WIDTH: Nm = 150_000;
/// Half the smallest side of a footprint's box.
const MIN_AREA: Nm = 500_000;

/// The layers a plot of `board` draws, one page each. A plot is a fabrication output, so the
/// review markup layer is never one of them, even when named.
pub fn plot_layers<A: PlotAppearance + ?Sized>(board: &Board, appearance: &A, options: &PlotOptions) -> Vec<LayerId> {
    let mut out = Vec::new();
    match &options.layers {
        Some(layers) => {
            for &l in layers {
                if !out.contains(&l) {
                    out.push(l);
                }
            }
        }
        None => {
            let stack = board.copper_stack();
            let listed: Vec<LayerId> = board.layers.iter().map(|d| d.id).collect();
            for l in appearance.draw_order().into_iter().chain(stack).chain(listed.iter().copied()) {
                if listed.contains(&l) && appearance.shows_layer(l) && !out.contains(&l) {
                    out.push(l);
                }
            }
        }
    }
    out.retain(|&l| !board.is_review_markup(l));
    out
}

/// Plot `snapshot` into `plotter` as `appearance` and `options` say.
pub fn plot<A: PlotAppearance + ?Sized>(snapshot: &Snapshot, appearance: &A, options: &PlotOptions, plotter: &mut dyn Plotter) {
    let board = &*snapshot.board;
    let layers = plot_layers(board, appearance, options);
    let classes = appearance.classes();
    let pages = build(board, &layers, &classes);
    let bbox = board.bbox();
    let count = layers.len();
    let areas: Option<Vec<(ItemId, Rect)>> = plotter
        .describes_components()
        .then(|| board.footprints.iter_ids().map(|(id, f)| (id, footprint_area(f))).collect());
    for (index, (id, mut elements)) in layers.into_iter().zip(pages).enumerate() {
        let mut page = Page { index, count, bbox, sheet: board.sheet.clone(), background: None };
        let name = board.layers.iter().find(|d| d.id == id).map_or_else(|| id.name(), |d| d.name());
        let mut layer = PlotLayer { id, name, color: appearance.color_of(id) };
        // The two corners of each footprint's box, moved as the hooks move the drawing.
        let mut corners: Vec<Point> = areas.iter().flatten().flat_map(|(_, a)| [a.min, a.max]).collect();
        for hook in &options.hooks {
            hook.place(&page, &mut corners);
            hook.apply(board, &mut page, &mut layer, &mut elements);
        }
        plotter.begin_page(&page);
        plotter.begin_layer(&layer);
        if let Some(areas) = &areas {
            let shown: HashSet<ItemId> = elements.iter().filter_map(|e| e.footprint).collect();
            let placed: Vec<Placed> = areas
                .iter()
                .zip(corners.as_chunks::<2>().0)
                .map(|(&(footprint, _), &[a, b])| Placed { footprint, area: Rect::from_points(a, b), shown: shown.contains(&footprint) })
                .collect();
            plotter.components(snapshot, &placed);
        }
        for element in &elements {
            plotter.object(element.class);
            match &element.shape {
                Primitive::Line { a, b, width } => plotter.line(*a, *b, *width),
                Primitive::Arc { start, mid, end, width } => plotter.arc(*start, *mid, *end, *width),
                Primitive::Polygon { rings, filled, width } => plotter.polygon(rings, *filled, *width),
                Primitive::Text(text) => plotter.text(text),
            }
        }
        if options.files == PlotFiles::PerLayer {
            plotter.end();
        }
    }
    if options.files == PlotFiles::MultiPage && count > 0 {
        plotter.end();
    }
}

/// The box of the pads and drawings of `f`, texts apart; a small one about its place when it
/// has neither.
fn footprint_area(f: &Footprint) -> Rect {
    let drawings = f.board_graphics().filter(|(_, g)| !matches!(g.geom, GraphicGeom::Text { .. })).map(|(_, g)| graphic_bbox(g));
    let area = f.pads.iter().map(pad_bbox).chain(drawings).fold(Rect::EMPTY, |all, r| all.union(&r));
    let area = if area.is_empty() { Rect::from_points(f.pos, f.pos) } else { area };
    let grow = |size: Nm| (MIN_AREA - size / 2).max(0);
    let (x, y) = (grow(area.width()), grow(area.height()));
    Rect::from_points(Point::new(area.min.x - x, area.min.y - y), Point::new(area.max.x + x, area.max.y + y))
}

/// One object on one layer, in the order it is drawn.
#[derive(Clone, Copy)]
enum Item {
    ZoneFill(ItemId, usize),
    ZoneOutline(ItemId),
    FpGraphic(ItemId, usize),
    Pad(ItemId, usize),
    FpBarcode(ItemId, usize),
    Graphic(ItemId),
    Text(ItemId),
    Table(ItemId),
    Dimension(ItemId),
    Leader(ItemId),
    Barcode(ItemId),
    Track(ItemId),
    Via(ItemId),
}

/// The elements of each of `layers`, restricted to the visible object classes.
fn build(b: &Board, layers: &[LayerId], classes: &ClassTable) -> Vec<Vec<Element>> {
    let zones = if classes.is_visible(ObjectClass::Zone) { classes.zone_display_mode() } else { ZoneDisplayMode::Hidden };
    let zones = match zones {
        ZoneDisplayMode::Filled if classes.fill_mode(ObjectClass::Zone) == FillMode::Outline => ZoneDisplayMode::Outline,
        other => other,
    };
    // Unused pads are removed as the renderer and the fabrication outputs remove them.
    let conn = (layers.iter().any(|l| l.is_copper()) && ticad_conn::any_unused_pad_removal(b))
        .then(|| ticad_conn::compute(b, &CopperIndex::build(b)));
    let mut work: Vec<(usize, Item)> = Vec::new();
    for (page, &l) in layers.iter().enumerate() {
        items(b, l, zones, conn.as_ref(), &mut |item| work.push((page, item)));
    }
    let built = par_items(&work, &NoCtx, |_, &(page, item), _| {
        let mut out = Vec::new();
        emit(b, layers[page], item, &mut out);
        out.retain(|e: &Element| classes.is_visible(e.class));
        out
    })
    .expect("NoCtx never cancels");
    let mut pages: Vec<Vec<Element>> = layers.iter().map(|_| Vec::new()).collect();
    for ((page, _), elements) in work.into_iter().zip(built) {
        pages[page].extend(elements);
    }
    pages
}

/// The objects on layer `l`.
fn items(b: &Board, l: LayerId, zones: ZoneDisplayMode, conn: Option<&Connectivity>, push: &mut impl FnMut(Item)) {
    for (id, z) in b.zones.iter_ids().filter(|(_, z)| z.keepout.is_none()) {
        match zones {
            ZoneDisplayMode::Filled => {
                (0..z.fills.len()).filter(|&i| z.fills[i].0 == l).for_each(|i| push(Item::ZoneFill(id, i)));
            }
            ZoneDisplayMode::Outline if z.layers.contains(l) => push(Item::ZoneOutline(id)),
            _ => {}
        }
    }
    for (fp_index, (id, f)) in b.footprints.iter_ids().enumerate() {
        f.board_graphics().filter(|(_, g)| g.layer == l).for_each(|(i, _)| push(Item::FpGraphic(id, i)));
        for (i, p) in f.pads.iter().enumerate() {
            let item = ItemRef::Pad { fp: fp_index as u32, pad: i as u32 };
            if p.layers.contains(l) && (!l.is_copper() || ticad_conn::copper_on(b, item, l, conn)) {
                push(Item::Pad(id, i));
            }
        }
        if !f.is_private(l) {
            f.barcodes.iter().enumerate().filter(|(_, c)| c.layer == l).for_each(|(i, _)| push(Item::FpBarcode(id, i)));
        }
    }
    b.graphics.iter_ids().filter(|(_, g)| g.layer == l).for_each(|(id, _)| push(Item::Graphic(id)));
    b.texts.iter_ids().filter(|(_, t)| t.layer == l).for_each(|(id, _)| push(Item::Text(id)));
    b.tables.iter_ids().filter(|(_, t)| t.layer == l).for_each(|(id, _)| push(Item::Table(id)));
    b.dimensions.iter_ids().filter(|(_, d)| d.layer == l).for_each(|(id, _)| push(Item::Dimension(id)));
    b.leaders.iter_ids().filter(|(_, d)| d.callout.layer == l).for_each(|(id, _)| push(Item::Leader(id)));
    b.barcodes.iter_ids().filter(|(_, c)| c.layer == l).for_each(|(id, _)| push(Item::Barcode(id)));
    b.tracks.iter_ids().filter(|(_, t)| t.layer == l).for_each(|(id, _)| push(Item::Track(id)));
    let stack = b.copper_stack();
    if let Some(at) = stack.iter().position(|c| *c == l) {
        for (index, (id, v)) in b.vias.iter_ids().enumerate() {
            let position = |x| stack.iter().position(|c| *c == x);
            let top = position(v.layers.0).unwrap_or(0);
            let bottom = position(v.layers.1).unwrap_or(stack.len() - 1);
            if (top.min(bottom)..=top.max(bottom)).contains(&at) && ticad_conn::copper_on(b, ItemRef::Via(index as u32), l, conn) {
                push(Item::Via(id));
            }
        }
    }
}

/// Where the elements of one object go.
struct Out<'a> {
    elements: &'a mut Vec<Element>,
    class: ObjectClass,
    footprint: Option<ItemId>,
}

impl Out<'_> {
    fn push(&mut self, shape: Primitive) {
        self.elements.push(Element { class: self.class, footprint: self.footprint, shape });
    }

    fn line(&mut self, a: Point, b: Point, width: Nm) {
        self.push(Primitive::Line { a, b, width });
    }

    fn polygon(&mut self, rings: Vec<Vec<Point>>, filled: bool, width: Nm) {
        self.push(Primitive::Polygon { rings, filled, width });
    }

    /// A text and, for a text box, its frame. An empty text draws nothing.
    fn text(&mut self, item: TextItem) {
        if item.text.is_empty() {
            return;
        }
        if item.frame.is_some() {
            let layout = item.layout(Point::ZERO, 0.0);
            layout.frame.iter().for_each(|&(a, b)| self.line(a, b, layout.pen));
        }
        self.push(Primitive::Text(Box::new(item)));
    }

    fn graphic(&mut self, g: &Graphic) {
        let width = g.width;
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => self.line(*a, *b, width),
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                self.push(Primitive::Arc { start: *start, mid: *mid, end: *end, width });
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                if g.filled {
                    self.line(*center, *center, 2 * radius + width);
                } else {
                    let start = Point::new(center.x + radius, center.y);
                    let mid = Point::new(center.x - radius, center.y);
                    self.push(Primitive::Arc { start, mid, end: start, width });
                }
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                self.polygon(vec![vec![*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)]], g.filled, width);
            }
            GraphicGeom::Poly(points) => self.polygon(vec![points.clone()], g.filled, width),
            GraphicGeom::Text { item, .. } => self.text(item.clone()),
        }
    }

    fn pad(&mut self, p: &Pad, l: LayerId) {
        let per_layer;
        let p = if p.padstack.is_per_layer() {
            per_layer = p.on_layer(l);
            &per_layer
        } else {
            p
        };
        match &p.shape {
            PadShape::Circle => self.line(p.pos, p.pos, p.size.0),
            PadShape::Oval => {
                let (w, h) = p.size;
                let r = w.min(h) / 2;
                let half = Point::new(w / 2 - r, h / 2 - r).rotated(p.angle);
                self.line(p.pos - half, p.pos + half, 2 * r);
            }
            PadShape::Custom { prims, .. } => {
                self.polygon(vec![pad_polygon(p, ARC_ERR)], true, 0);
                for prim in prims {
                    let mut prim = prim.clone();
                    prim.filled |= matches!(prim.geom, GraphicGeom::Poly(_));
                    self.graphic(&prim);
                }
            }
            _ => self.polygon(vec![pad_polygon(p, ARC_ERR)], true, 0),
        }
    }

    fn barcode(&mut self, b: &Board, code: &Barcode, footprint: Option<&Footprint>) {
        if let Ok(layout) = code.layout_in(b, footprint) {
            self.polygon(layout.polygons, true, 0);
        }
    }

    fn dimension(&mut self, b: &Board, d: &Dimension) {
        let layout = d.layout(b);
        layout.lines.iter().for_each(|&(a, c)| self.line(a, c, ANNOTATION_WIDTH));
        // The text runs along the dimension unless the style keeps it horizontal.
        let angle = match (d.style.text_orientation, d.kind) {
            (TextOrientation::Horizontal, _) => 0.0,
            (_, DimKind::Vertical | DimKind::OrdinateY) => 90.0,
            (_, DimKind::Aligned) => {
                let [p, q] = d.last;
                -((q.y - p.y) as f64).atan2((q.x - p.x) as f64).to_degrees()
            }
            _ => 0.0,
        };
        self.class = ObjectClass::Text;
        for (at, text) in layout.texts {
            let mut item = TextItem {
                text,
                at,
                angle,
                layer: d.layer,
                size: (layout.text_size, layout.text_size),
                thickness: ANNOTATION_WIDTH,
                ..TextItem::default()
            };
            item.style.keep_upright = true;
            self.text(item);
        }
    }
}

/// What the pad draws on `l`.
pub(crate) fn pad_primitives(p: &Pad, l: LayerId) -> Vec<Primitive> {
    let mut elements = Vec::new();
    Out { elements: &mut elements, class: pad_class(p), footprint: None }.pad(p, l);
    elements.into_iter().map(|e| e.shape).collect()
}

pub(crate) fn pad_class(p: &Pad) -> ObjectClass {
    match p.kind {
        PadKind::ThruHole | PadKind::NpThruHole => ObjectClass::PadThru,
        _ if p.layers.contains(LayerId::B_CU) && !p.layers.contains(LayerId::F_CU) => ObjectClass::PadBack,
        _ => ObjectClass::PadFront,
    }
}

/// The elements of one object on layer `l`, classed as the renderer classes them, save that a
/// footprint text takes its role from the model (see [`footprint_text_class`]).
fn emit(b: &Board, l: LayerId, item: Item, elements: &mut Vec<Element>) {
    let mut out = Out { elements, class: ObjectClass::Graphic, footprint: None };
    let footprint = |id: ItemId| b.footprints.get(id).expect("listed footprint");
    match item {
        Item::ZoneFill(id, i) => {
            out.class = ObjectClass::Zone;
            let z = b.zones.get(id).expect("listed zone");
            out.polygon(vec![z.fills[i].1.clone()], true, 0);
        }
        Item::ZoneOutline(id) => {
            out.class = ObjectClass::Zone;
            let z = b.zones.get(id).expect("listed zone");
            out.polygon(z.outline.clone(), false, 0);
        }
        Item::FpGraphic(id, i) => {
            let f = footprint(id);
            out.footprint = Some(id);
            let g = resolved_graphic(b, Some(f), &f.graphics[i]);
            out.class = match &g.geom {
                GraphicGeom::Text { .. } => footprint_text_class(f, &f.graphics[i]),
                _ if f.layer == LayerId::B_CU => ObjectClass::FootprintBack,
                _ => ObjectClass::FootprintFront,
            };
            out.graphic(&g);
        }
        Item::Pad(id, i) => {
            let p = &footprint(id).pads[i];
            out.footprint = Some(id);
            out.class = pad_class(p);
            out.pad(p, l);
        }
        Item::FpBarcode(id, i) => {
            let f = footprint(id);
            out.footprint = Some(id);
            out.barcode(b, &f.barcodes[i], Some(f));
        }
        Item::Graphic(id) => {
            let g = resolved_graphic(b, None, b.graphics.get(id).expect("listed graphic"));
            if matches!(g.geom, GraphicGeom::Text { .. }) {
                out.class = ObjectClass::Text;
            }
            out.graphic(&g);
        }
        Item::Text(id) => {
            out.class = ObjectClass::Text;
            out.text(resolved_text(b, None, b.texts.get(id).expect("listed text")).into_owned());
        }
        Item::Table(id) => {
            let table = b.tables.get(id).expect("listed table");
            let layout = table.layout(b);
            layout.lines.iter().for_each(|&(a, c)| out.line(a, c, layout.line_width));
            out.class = ObjectClass::Text;
            table.cell_texts(b).into_iter().for_each(|t| out.text(t));
        }
        Item::Dimension(id) => out.dimension(b, b.dimensions.get(id).expect("listed dimension")),
        Item::Leader(id) => {
            let leader = b.leaders.get(id).expect("listed leader");
            leader.layout(b).lines.iter().for_each(|&(a, c)| out.line(a, c, ANNOTATION_WIDTH));
            out.class = ObjectClass::Text;
            out.text(resolved_text(b, None, &leader.callout).into_owned());
        }
        Item::Barcode(id) => out.barcode(b, b.barcodes.get(id).expect("listed barcode"), None),
        Item::Track(id) => {
            out.class = ObjectClass::Track;
            let t = b.tracks.get(id).expect("listed track");
            match t.geom {
                TrackGeom::Segment { a, b } => out.line(a, b, t.width),
                TrackGeom::Arc { start, mid, end } => out.push(Primitive::Arc { start, mid, end, width: t.width }),
            }
        }
        Item::Via(id) => {
            out.class = ObjectClass::Via;
            let v = b.vias.get(id).expect("listed via");
            out.line(v.pos, v.pos, v.size_on(l));
        }
    }
}
