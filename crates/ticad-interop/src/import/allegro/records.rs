//! Typed records of an Allegro board (`ARCH_IO_003`), as read from a binary `.brd` or from an
//! ASCII extract. Nothing here is mapped to a ticad board.
//!
//! Lengths are in millimetres and Y is up, as in Allegro. Angles are in degrees. Layers keep
//! Allegro's `CLASS/SUBCLASS` names. References between records are indices into the vectors of
//! [`AllegroBoard`].

use std::collections::BTreeMap;
use std::sync::Arc;

/// A name shared between the records that use it.
pub type Name = Arc<str>;

/// A point, millimetres.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A binary format version, told apart by the file's magic number.
///
/// No sample board of 16.0 to 16.5 or of 18.0 was available: [`Version::V160`], [`Version::V162`],
/// [`Version::V164`], [`Version::V165`] and [`Version::V180`] are untested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Version {
    V160,
    V162,
    V164,
    V165,
    V166,
    V172,
    V174,
    V175,
    V180,
    V181,
    V190,
}

impl Version {
    /// The Allegro release that writes this version.
    pub fn release(self) -> &'static str {
        match self {
            Version::V160 => "16.0",
            Version::V162 => "16.2",
            Version::V164 => "16.4",
            Version::V165 => "16.5",
            Version::V166 => "16.6",
            Version::V172 => "17.2",
            Version::V174 => "17.4",
            Version::V175 => "17.5",
            Version::V180 => "18.0",
            Version::V181 => "18.1",
            Version::V190 => "19.0",
        }
    }
}

/// The form a board was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFormat {
    Binary { version: Version, magic: u32 },
    AsciiExtract,
}

/// An Allegro `CLASS/SUBCLASS` pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    pub class: Name,
    pub subclass: Name,
}

/// One copper layer of the stack, top first. The extract form also gives dielectrics.
#[derive(Debug, Clone, PartialEq)]
pub struct StackLayer {
    /// Empty for an unnamed dielectric.
    pub name: Name,
    pub conductor: bool,
    /// Millimetres; the binary form does not give it.
    pub thickness: Option<f64>,
    pub material: Option<Name>,
}

/// The outline of one pad on one layer.
#[derive(Debug, Clone, PartialEq)]
pub struct PadShape {
    /// `CIRCLE`, `RECTANGLE`, `OBLONG_X`, `SHAPE`, ...
    pub kind: Name,
    pub width: f64,
    pub height: f64,
    pub offset: Point,
    /// Corner radius or chamfer of a rounded or chamfered rectangle.
    pub corner: f64,
    /// The outline of a custom (shape symbol) pad.
    pub outline: Vec<Segment>,
}

/// The pads of a padstack on one layer.
#[derive(Debug, Clone, PartialEq)]
pub struct PadstackLayer {
    /// Copper layer name, or `SOLDERMASK_TOP` and the like for a mask or paste layer.
    pub layer: Name,
    pub pad: Option<PadShape>,
    pub antipad: Option<PadShape>,
    pub thermal: Option<PadShape>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Padstack {
    pub name: Name,
    /// Drill diameter; 0 for a surface-mount pad or when the form does not give it.
    pub drill: f64,
    /// Slot length and width, both 0 for a round hole.
    pub slot: (f64, f64),
    /// `None` when the form does not say.
    pub plated: Option<bool>,
    pub layers: Vec<PadstackLayer>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Line { start: Point, end: Point, width: f64 },
    Arc { start: Point, end: Point, center: Point, radius: f64, clockwise: bool, width: f64 },
}

/// A net and what the file says about its routing rules.
#[derive(Debug, Clone, PartialEq)]
pub struct Net {
    /// Empty for Allegro's unnamed net.
    pub name: Name,
    pub physical_set: Option<Name>,
    pub spacing_set: Option<Name>,
    pub min_line_width: Option<f64>,
}

/// A connected run of etch.
#[derive(Debug, Clone, PartialEq)]
pub struct Cline {
    pub net: Option<usize>,
    pub layer: Layer,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Via {
    pub net: Option<usize>,
    pub padstack: Option<usize>,
    pub at: Point,
}

/// A closed area: copper, a zone boundary, a keepout and so on, told apart by its layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub layer: Layer,
    pub net: Option<usize>,
    pub outline: Vec<Segment>,
    pub voids: Vec<Vec<Segment>>,
}

/// Unfilled line work.
#[derive(Debug, Clone, PartialEq)]
pub struct Graphic {
    pub layer: Layer,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub layer: Layer,
    pub value: Name,
    pub at: Point,
    pub rotation: f64,
    pub mirrored: bool,
    /// Character width and height, when the file gives them.
    pub size: Option<(f64, f64)>,
}

/// A pin of a placed symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub number: Name,
    pub padstack: Option<usize>,
    pub net: Option<usize>,
    /// Binary form: relative to the symbol, before its rotation and mirroring. Extract form:
    /// on the board. [`Symbol::pins_on_board`] tells which.
    pub at: Point,
    /// Degrees, in the same frame as `at`.
    pub rotation: f64,
}

/// A symbol definition (package) of the board.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolDefinition {
    pub name: Name,
    /// The definition's own text, in its own coordinates. Empty for an extract, which lists
    /// only placed symbols.
    pub texts: Vec<Text>,
}

/// A placed symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    /// Symbol (package) name.
    pub name: Name,
    /// Empty for a mechanical symbol.
    pub refdes: Name,
    pub at: Point,
    pub rotation: f64,
    pub mirrored: bool,
    /// Whether [`Pin::at`] is a board position.
    pub pins_on_board: bool,
    pub pins: Vec<Pin>,
    /// Board positions.
    pub graphics: Vec<Graphic>,
    pub shapes: Vec<Shape>,
    pub texts: Vec<Text>,
}

/// The values of a constraint set on one copper layer. A value of 0 is not set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConstraintValues {
    pub line_width: f64,
    pub spacing: f64,
    pub clearance: f64,
    pub diff_pair_gap: f64,
    pub neck_width: f64,
    pub neck_gap: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstraintSet {
    pub name: Name,
    /// Per copper layer, top first. Empty when the form names the set without its values.
    pub layers: Vec<ConstraintValues>,
}

/// Everything read from one board.
///
/// An extract's symbol row with no reference designator goes to the nearest instance of its symbol.
/// The comparisons this takes are bounded; past the bound such a row goes to the first instance,
/// and nothing here says that it did.
#[derive(Debug, Clone, PartialEq)]
pub struct AllegroBoard {
    pub format: SourceFormat,
    pub stack: Vec<StackLayer>,
    pub padstacks: Vec<Padstack>,
    pub symbol_definitions: Vec<SymbolDefinition>,
    pub symbols: Vec<Symbol>,
    pub nets: Vec<Net>,
    pub clines: Vec<Cline>,
    pub vias: Vec<Via>,
    pub shapes: Vec<Shape>,
    pub graphics: Vec<Graphic>,
    /// Text that belongs to no symbol or symbol definition.
    pub texts: Vec<Text>,
    pub constraint_sets: Vec<ConstraintSet>,
    /// Binary form: the number of blocks of each type code. Empty for an extract.
    pub block_counts: BTreeMap<u8, usize>,
}

impl AllegroBoard {
    pub(super) fn empty(format: SourceFormat) -> Self {
        AllegroBoard {
            format,
            stack: Vec::new(),
            padstacks: Vec::new(),
            symbol_definitions: Vec::new(),
            symbols: Vec::new(),
            nets: Vec::new(),
            clines: Vec::new(),
            vias: Vec::new(),
            shapes: Vec::new(),
            graphics: Vec::new(),
            texts: Vec::new(),
            constraint_sets: Vec::new(),
            block_counts: BTreeMap::new(),
        }
    }
}
