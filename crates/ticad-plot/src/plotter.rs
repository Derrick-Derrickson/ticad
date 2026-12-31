//! The drawing interface every vector format implements, and the values passed through it.
//! All coordinates and widths are board nanometres with y down; a format does its own units.

use ticad_fab::framework::Snapshot;
use ticad_model::annot::TextItem;
use ticad_model::sheet::Sheet;
use ticad_model::store::ItemId;
use ticad_model::{LayerId, Nm, Point, Rect};
use ticad_render::ObjectClass;

/// One page of a plot. A page holds one layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Position of the page in the plot, from 0.
    pub index: usize,
    /// Number of pages in the plot.
    pub count: usize,
    /// Board extents.
    pub bbox: Rect,
    /// The board's drawing sheet.
    pub sheet: Sheet,
    /// RGB the whole page is filled with before anything is drawn, if any.
    pub background: Option<[u8; 3]>,
}

/// The layer a page draws.
#[derive(Clone, Debug, PartialEq)]
pub struct PlotLayer {
    pub id: LayerId,
    /// The name shown to the user (the board's own name for the layer when it has one).
    pub name: String,
    /// RGBA colour of the layer in the appearance.
    pub color: [u8; 4],
}

/// One drawing call.
#[derive(Clone, Debug, PartialEq)]
pub enum Primitive {
    /// A round-ended stroke. With `a == b` it is a filled disc of diameter `width`.
    Line { a: Point, b: Point, width: Nm },
    /// A stroked arc through three points. With `start == end` it is the full circle whose
    /// diameter runs from `start` to `mid`.
    Arc { start: Point, mid: Point, end: Point, width: Nm },
    /// Closed rings (outer rings and holes, non-zero fill rule), filled or not, with an outline
    /// stroke of `width` (0: none when filled, a hairline when not).
    Polygon { rings: Vec<Vec<Point>>, filled: bool, width: Nm },
    /// A text in board coordinates with its variables substituted. A format without text draws
    /// `TextItem::layout(Point::ZERO, 0.0)`. The frame of a text box comes as separate lines.
    Text(Box<TextItem>),
}

/// A primitive with the role of the object it came from, which plot hooks select by.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub class: ObjectClass,
    /// The footprint (in `Board::footprints`) the object belongs to.
    pub footprint: Option<ItemId>,
    pub shape: Primitive,
}

/// Where one footprint lies on a page, for a format that describes components.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The footprint, in `Board::footprints`.
    pub footprint: ItemId,
    /// The box of its pads and drawings, texts apart, where the plot puts it.
    pub area: Rect,
    /// Whether the page draws anything of it.
    pub shown: bool,
}

/// A vector output. Calls come as `begin_page`, `begin_layer`, drawing calls, then the next
/// page; `end` closes a document (after every page, or after the last: see `PlotFiles`).
pub trait Plotter {
    fn begin_page(&mut self, page: &Page);
    fn begin_layer(&mut self, layer: &PlotLayer);
    /// The role of the object the following drawing calls come from, for a format that draws
    /// tracks, pads and zones by their own options.
    fn object(&mut self, _class: ObjectClass) {}
    /// Whether the format takes [`Plotter::components`].
    fn describes_components(&self) -> bool {
        false
    }
    /// Every footprint of the board, in its order, as it lies on the page: after `begin_layer`,
    /// for a format that [`Plotter::describes_components`].
    fn components(&mut self, _snapshot: &Snapshot, _placed: &[Placed]) {}
    /// See [`Primitive::Line`].
    fn line(&mut self, a: Point, b: Point, width: Nm);
    /// See [`Primitive::Arc`].
    fn arc(&mut self, start: Point, mid: Point, end: Point, width: Nm);
    /// See [`Primitive::Polygon`].
    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm);
    /// See [`Primitive::Text`].
    fn text(&mut self, text: &TextItem);
    fn end(&mut self);
}
