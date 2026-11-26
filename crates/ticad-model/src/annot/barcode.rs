//! Barcode and QR-code annotation (REQ_BRD_232, REQ_LIB_050, REQ_OUT_126). A barcode sits on
//! silkscreen or copper. Its content is fixed text or text with `${...}` variables, resolved
//! through the text-variable rules. `layout` gives the dark geometry as polygons and as cells;
//! the copper index (DRC, zone fill) reads the cells, and copper outputs do not draw barcodes yet.
//! Module geometry is exact integers on the board grid; only the final placement rotates.

use crate::annot::encode::{encode, EncodeError, Matrix};
use crate::annot::vars::resolve_text;
use crate::annot::TextItem;
use crate::board::Board;
use crate::footprint::Footprint;
use crate::layer::LayerId;
use crate::units::{Nm, Point};

/// The symbologies a barcode can hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarcodeKind {
    Code39,
    #[default]
    Code128,
    DataMatrix,
    QrCode,
}

impl BarcodeKind {
    pub fn name(self) -> &'static str {
        match self {
            BarcodeKind::Code39 => "code39",
            BarcodeKind::Code128 => "code128",
            BarcodeKind::DataMatrix => "datamatrix",
            BarcodeKind::QrCode => "qrcode",
        }
    }

    pub fn from_name(s: &str) -> Option<BarcodeKind> {
        Some(match s {
            "code39" => BarcodeKind::Code39,
            "code128" => BarcodeKind::Code128,
            "datamatrix" => BarcodeKind::DataMatrix,
            "qrcode" => BarcodeKind::QrCode,
            _ => return None,
        })
    }

    /// Linear symbologies draw bars of `Barcode::height`; the two-dimensional ones are square
    /// or rectangular module grids.
    pub fn is_linear(self) -> bool {
        matches!(self, BarcodeKind::Code39 | BarcodeKind::Code128)
    }
}

/// QR error-correction level (L 7%, M 15%, Q 25%, H 30%). Other kinds ignore it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QrEcc {
    L,
    #[default]
    M,
    Q,
    H,
}

impl QrEcc {
    pub fn name(self) -> &'static str {
        match self {
            QrEcc::L => "L",
            QrEcc::M => "M",
            QrEcc::Q => "Q",
            QrEcc::H => "H",
        }
    }

    pub fn from_name(s: &str) -> Option<QrEcc> {
        Some(match s {
            "L" => QrEcc::L,
            "M" => QrEcc::M,
            "Q" => QrEcc::Q,
            "H" => QrEcc::H,
            _ => return None,
        })
    }
}

/// Barcode annotation. `at` is the top-left corner of the symbol's quiet zone in the item's own
/// frame, and `angle` the rotation about it. `module` is the width of one module (and the size
/// of a two-dimensional module); `height` is the bar height of a linear symbol; `quiet` is the
/// blank margin kept around the symbol, which is part of the item but not drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Barcode {
    pub uuid: String,
    pub kind: BarcodeKind,
    /// Fixed text, or text with `${...}` variable references.
    pub content: String,
    pub at: Point,
    /// Degrees, relative to the parent (0 on the board).
    pub angle: f64,
    /// Silkscreen or copper.
    pub layer: LayerId,
    pub module: Nm,
    pub height: Nm,
    pub quiet: Nm,
    pub ecc: QrEcc,
    /// Light modules on a dark background: the drawn geometry is the quiet-zone square less
    /// the dark modules.
    pub inverted: bool,
}

impl Default for Barcode {
    fn default() -> Self {
        Barcode {
            uuid: String::new(),
            kind: BarcodeKind::default(),
            content: String::new(),
            at: Point::ZERO,
            angle: 0.0,
            layer: LayerId::F_SILKS,
            module: 250_000,
            height: 5_000_000,
            quiet: 2_500_000,
            ecc: QrEcc::default(),
            inverted: false,
        }
    }
}

/// Why a barcode cannot be laid out.
#[derive(Clone, Debug, PartialEq)]
pub enum BarcodeError {
    /// The layer is neither silkscreen nor copper.
    Layer(LayerId),
    /// A module or quiet-zone size is not positive (or the quiet zone is negative).
    Size(Nm),
    /// A linear symbol has no bar height.
    Height(Nm),
    Encode(EncodeError),
}

/// Dark geometry of one barcode, in board coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct BarcodeLayout {
    pub layer: LayerId,
    /// Outer rings and holes of the drawn geometry. Dark modules are merged, so no two rings
    /// overlap, and the rings are closed by their first point.
    pub polygons: Vec<Vec<Point>>,
    /// The same dark geometry as closed rectangles (four points each, in board coordinates)
    /// whose union is exactly the dark area. The copper index uses these: a region with holes
    /// cannot be stated as filled polygons, but a union of rectangles can.
    pub cells: Vec<Vec<Point>>,
}

impl BarcodeLayout {
    /// True when the geometry is on a copper layer. Copper barcodes are in the copper index
    /// (DRC clearance and shorts, zone fill knock-out) through [`BarcodeLayout::cells`].
    pub fn is_copper(&self) -> bool {
        self.layer.is_copper()
    }
}

/// True for the layers a barcode may sit on.
pub fn allowed_layer(layer: LayerId) -> bool {
    layer == LayerId::F_SILKS || layer == LayerId::B_SILKS || layer.is_copper()
}

impl Barcode {
    /// Checks the item's own fields (layer, sizes); the content is checked by `layout`.
    pub fn check(&self) -> Result<(), BarcodeError> {
        if !allowed_layer(self.layer) {
            return Err(BarcodeError::Layer(self.layer));
        }
        if self.module <= 0 {
            return Err(BarcodeError::Size(self.module));
        }
        if self.quiet < 0 {
            return Err(BarcodeError::Size(self.quiet));
        }
        if self.kind.is_linear() && self.height <= 0 {
            return Err(BarcodeError::Height(self.height));
        }
        Ok(())
    }

    /// The content with its variables substituted (REQ_LIB_050). `fp` is the footprint the
    /// barcode belongs to, or None for board barcodes. The item itself is not changed.
    pub fn resolved_content(&self, board: &Board, fp: Option<&Footprint>) -> String {
        let item = TextItem {
            text: self.content.clone(),
            layer: self.layer,
            ..TextItem::default()
        };
        resolve_text(board, &item, fp)
    }

    /// The dark geometry of the barcode as placed on the board (`fp` None) or in `fp`: the content
    /// is resolved with the footprint's variables, and the layout follows the footprint's
    /// position and rotation (REQ_LIB_050).
    pub fn layout_in(&self, board: &Board, fp: Option<&Footprint>) -> Result<BarcodeLayout, BarcodeError> {
        let text = self.resolved_content(board, fp);
        match fp {
            Some(f) => self.layout(&text, f.pos, f.angle),
            None => self.layout(&text, Point::ZERO, 0.0),
        }
    }

    /// The dark geometry for `content` (already resolved, see [`Barcode::resolved_content`]).
    /// `parent_pos` and `parent_angle` place the item in its parent; on the board both are zero.
    pub fn layout(&self, content: &str, parent_pos: Point, parent_angle: f64) -> Result<BarcodeLayout, BarcodeError> {
        self.check()?;
        let m = encode(self.kind, content, self.ecc).map_err(BarcodeError::Encode)?;
        let dark = dark_rects(self, &m);
        let cells = if self.inverted { inverted_cells(self, &m) } else { dark.clone() };
        let local = if self.inverted {
            let q = self.quiet;
            let (sx, sy) = symbol_extent(self, &m);
            let square = rect_path(0, 0, sx + 2 * q, sy + 2 * q);
            difference(vec![square], dark)
        } else {
            union(dark)
        };
        let angle = self.angle + parent_angle;
        let origin = self.at.rotated(parent_angle) + parent_pos;
        let place = |ring: Ring| -> Vec<Point> {
            ring.into_iter()
                .map(|(x, y)| Point::new(x, y).rotated(angle) + origin)
                .collect()
        };
        Ok(BarcodeLayout {
            layer: self.layer,
            polygons: local.into_iter().map(place).collect(),
            cells: cells.into_iter().map(place).collect(),
        })
    }
}

/// Width and height of the symbol without its quiet zone.
fn symbol_extent(b: &Barcode, m: &Matrix) -> (Nm, Nm) {
    let sx = m.cols as Nm * b.module;
    let sy = if b.kind.is_linear() {
        b.height
    } else {
        m.rows as Nm * b.module
    };
    (sx, sy)
}

/// The rectangle of module (`col`, `row`) in integer board units, before placement. A linear
/// symbol's module spans the full bar height.
fn module_rect(b: &Barcode, m: &Matrix, col: usize, row: usize) -> Ring {
    let q = b.quiet;
    let (_, sy) = symbol_extent(b, m);
    let x0 = q + col as Nm * b.module;
    let x1 = x0 + b.module;
    let (y0, y1) = if b.kind.is_linear() {
        (q, q + sy)
    } else {
        let y0 = q + row as Nm * b.module;
        (y0, y0 + b.module)
    };
    rect_path(x0, y0, x1, y1)
}

/// One unit square (in integer board units, before placement) per dark module.
fn dark_rects(b: &Barcode, m: &Matrix) -> Vec<Ring> {
    let mut out = Vec::new();
    for row in 0..m.rows {
        for col in 0..m.cols {
            if m.is_dark(col, row) {
                out.push(module_rect(b, m, col, row));
            }
        }
    }
    out
}

/// The dark area of an inverted symbol as rectangles: the quiet-zone frame around the symbol
/// plus every light module. Their union is the quiet-zone square less the dark modules.
fn inverted_cells(b: &Barcode, m: &Matrix) -> Vec<Ring> {
    let q = b.quiet;
    let (sx, sy) = symbol_extent(b, m);
    let (w, h) = (sx + 2 * q, sy + 2 * q);
    let mut out = Vec::new();
    if q > 0 {
        out.push(rect_path(0, 0, w, q));
        out.push(rect_path(0, q + sy, w, h));
        out.push(rect_path(0, q, q, q + sy));
        out.push(rect_path(q + sx, q, w, q + sy));
    }
    for row in 0..m.rows {
        for col in 0..m.cols {
            if !m.is_dark(col, row) {
                out.push(module_rect(b, m, col, row));
            }
        }
    }
    out
}

/// A closed ring of integer points.
type Ring = Vec<(Nm, Nm)>;

fn rect_path(x0: Nm, y0: Nm, x1: Nm, y1: Nm) -> Ring {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

fn to_paths(rings: Vec<Ring>) -> clipper2::Paths<clipper2::One> {
    clipper2::Paths::<clipper2::One>::new(
        rings
            .into_iter()
            .map(|r| {
                r.into_iter()
                    .map(|(x, y)| clipper2::Point::<clipper2::One>::from((x as f64, y as f64)))
                    .collect()
            })
            .collect(),
    )
}

fn from_paths(paths: clipper2::Paths<clipper2::One>) -> Vec<Ring> {
    paths
        .iter()
        .map(|path| path.iter().map(|p| (p.x() as Nm, p.y() as Nm)).collect())
        .collect()
}

/// Union of the rings with the non-zero fill rule (merges touching modules into outlines).
fn union(rings: Vec<Ring>) -> Vec<Ring> {
    let empty = clipper2::Paths::<clipper2::One>::new(Vec::new());
    match clipper2::union::<clipper2::One>(to_paths(rings), empty, clipper2::FillRule::NonZero) {
        Ok(p) => from_paths(p),
        Err(_) => Vec::new(),
    }
}

/// `subject` less `clip`, with the non-zero fill rule.
fn difference(subject: Vec<Ring>, clip: Vec<Ring>) -> Vec<Ring> {
    match clipper2::difference::<clipper2::One>(to_paths(subject), to_paths(clip), clipper2::FillRule::NonZero) {
        Ok(p) => from_paths(p),
        Err(_) => Vec::new(),
    }
}
