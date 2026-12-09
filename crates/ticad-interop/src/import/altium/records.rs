//! Typed Altium PcbDoc record definitions and single-point unit conversion.
//!
//! All Altium internal units (1/10,000 mil) are converted to integer nanometres
//! exclusively through the conversion functions in this module.

use crate::cfb::CfbError;
use std::fmt;

/// Ordered key/value property list preserved on every record for round-trip export.
pub type PropertyList = Vec<(String, String)>;

/// Look up the first value for `key` (case-insensitive) in a [`PropertyList`].
pub fn get_prop<'a>(props: &'a [(String, String)], key: &str) -> Option<&'a str> {
    props
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

/// Convert integer Altium internal units (1/10,000 mil) to nanometres.
///
/// Exact factor: `1 mil = 25,400 nm`, so `1/10,000 mil = 2.54 nm = 127/50 nm`.
#[inline]
pub fn altium_units_to_nm(units: i64) -> i64 {
    let num = (units as i128).saturating_mul(127);
    let rounded = if num >= 0 {
        num.saturating_add(25) / 50
    } else {
        num.saturating_sub(25) / 50
    };
    rounded.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// Convert floating-point Altium internal units (1/10,000 mil) to nanometres.
#[inline]
pub fn altium_f64_to_nm(units: f64) -> i64 {
    if !units.is_finite() {
        return 0;
    }
    (units * 2.54).round() as i64
}

/// Parse an Altium ASCII coordinate string (e.g. `"3708.9764mil"`, `"2.54mm"`, `"100"`)
/// into nanometres.
pub fn parse_ascii_coord_to_nm(s: &str) -> Result<i64, AltiumError> {
    let trimmed = s.trim();
    if let Some(rest) = trimmed.strip_suffix("mil") {
        let mils: f64 = rest
            .trim()
            .parse()
            .map_err(|_| AltiumError::InvalidField(format!("invalid mil value: {trimmed}")))?;
        return Ok(altium_f64_to_nm(mils * 10_000.0));
    }
    if let Some(rest) = trimmed.strip_suffix("mm") {
        let mm: f64 = rest
            .trim()
            .parse()
            .map_err(|_| AltiumError::InvalidField(format!("invalid mm value: {trimmed}")))?;
        return Ok(if mm.is_finite() {
            (mm * 1_000_000.0).round() as i64
        } else {
            0
        });
    }
    if let Some(rest) = trimmed.strip_suffix("in") {
        let inches: f64 = rest
            .trim()
            .parse()
            .map_err(|_| AltiumError::InvalidField(format!("invalid inch value: {trimmed}")))?;
        return Ok(altium_f64_to_nm(inches * 10_000_000.0));
    }
    let units: f64 = trimmed
        .parse()
        .map_err(|_| AltiumError::InvalidField(format!("invalid coordinate: {trimmed}")))?;
    Ok(altium_f64_to_nm(units))
}

/// Parse an `|KEY=VALUE|...` property string into an ordered [`PropertyList`].
pub fn parse_property_list(text: &str) -> PropertyList {
    let mut out = Vec::new();
    for part in text.split('|') {
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            out.push((k.trim().to_owned(), v.to_owned()));
        }
    }
    out
}

/// Map an Altium binary 8-bit layer ID to its canonical ASCII layer name.
pub fn layer_id_to_name(id: u8) -> &'static str {
    match id {
        0 => "UNKNOWN",
        1 => "TOP",
        2 => "MID1",
        3 => "MID2",
        4 => "MID3",
        5 => "MID4",
        6 => "MID5",
        7 => "MID6",
        8 => "MID7",
        9 => "MID8",
        10 => "MID9",
        11 => "MID10",
        12 => "MID11",
        13 => "MID12",
        14 => "MID13",
        15 => "MID14",
        16 => "MID15",
        17 => "MID16",
        18 => "MID17",
        19 => "MID18",
        20 => "MID19",
        21 => "MID20",
        22 => "MID21",
        23 => "MID22",
        24 => "MID23",
        25 => "MID24",
        26 => "MID25",
        27 => "MID26",
        28 => "MID27",
        29 => "MID28",
        30 => "MID29",
        31 => "MID30",
        32 => "BOTTOM",
        33 => "TOPOVERLAY",
        34 => "BOTTOMOVERLAY",
        35 => "TOPPASTE",
        36 => "BOTTOMPASTE",
        37 => "TOPSOLDER",
        38 => "BOTTOMSOLDER",
        39 => "INTERNALPLANE1",
        40 => "INTERNALPLANE2",
        41 => "INTERNALPLANE3",
        42 => "INTERNALPLANE4",
        43 => "INTERNALPLANE5",
        44 => "INTERNALPLANE6",
        45 => "INTERNALPLANE7",
        46 => "INTERNALPLANE8",
        47 => "INTERNALPLANE9",
        48 => "INTERNALPLANE10",
        49 => "INTERNALPLANE11",
        50 => "INTERNALPLANE12",
        51 => "INTERNALPLANE13",
        52 => "INTERNALPLANE14",
        53 => "INTERNALPLANE15",
        54 => "INTERNALPLANE16",
        55 => "DRILLGUIDE",
        56 => "KEEPOUT",
        57 => "MECHANICAL1",
        58 => "MECHANICAL2",
        59 => "MECHANICAL3",
        60 => "MECHANICAL4",
        61 => "MECHANICAL5",
        62 => "MECHANICAL6",
        63 => "MECHANICAL7",
        64 => "MECHANICAL8",
        65 => "MECHANICAL9",
        66 => "MECHANICAL10",
        67 => "MECHANICAL11",
        68 => "MECHANICAL12",
        69 => "MECHANICAL13",
        70 => "MECHANICAL14",
        71 => "MECHANICAL15",
        72 => "MECHANICAL16",
        73 => "DRILLDRAWING",
        74 => "MULTILAYER",
        75 => "CONNECTLAYER",
        76 => "BACKGROUNDCOLOR",
        77 => "DRCERRORLAYER",
        78 => "HIGHLIGHTLAYER",
        79 => "GRIDCOLOR1",
        80 => "GRIDCOLOR10",
        81 => "PADHOLES",
        82 => "VIAHOLES",
        _ => "UNKNOWN",
    }
}

/// Errors produced when decoding an Altium `.PcbDoc` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AltiumError {
    Cfb(CfbError),
    TruncatedStream { stream: String, offset: usize },
    InvalidRecordType { stream: String, found: u8 },
    InvalidField(String),
    RecordCountMismatch { stream: String, header: usize, decoded: usize },
}

impl fmt::Display for AltiumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cfb(e) => write!(f, "CFB container error: {e}"),
            Self::TruncatedStream { stream, offset } => {
                write!(f, "truncated Altium stream '{stream}' at offset {offset}")
            }
            Self::InvalidRecordType { stream, found } => {
                write!(f, "unexpected record type 0x{found:02x} in stream '{stream}'")
            }
            Self::InvalidField(msg) => write!(f, "invalid Altium field: {msg}"),
            Self::RecordCountMismatch {
                stream,
                header,
                decoded,
            } => write!(
                f,
                "stream '{stream}' header count {header} != decoded {decoded}"
            ),
        }
    }
}

impl std::error::Error for AltiumError {}

impl From<CfbError> for AltiumError {
    fn from(e: CfbError) -> Self {
        Self::Cfb(e)
    }
}

/// File container format detected when reading a `.PcbDoc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltiumFileFormat {
    Binary,
    Ascii,
}

/// Common header fields shared by all Altium PCB primitives.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrimitiveCommon {
    pub layer: String,
    pub flags: u16,
    pub net_index: Option<i16>,
    pub polygon_index: Option<i16>,
    pub component_index: Option<i16>,
}

/// Kind of property-text record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertyRecordKind {
    Board,
    Class,
    Net,
    Component,
    Polygon,
    Rule,
    Dimension,
    DifferentialPair,
    ParamItem,
    Embedded,
    Options,
    Violation,
    Unknown(String),
}

/// A property-text record (`|KEY=VALUE|...`), used for Board6, Classes6, Nets6, etc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AltiumPropertyRecord {
    pub kind: PropertyRecordKind,
    pub properties: PropertyList,
}

impl AltiumPropertyRecord {
    /// Look up a property value by key (case-insensitive).
    pub fn get(&self, key: &str) -> Option<&str> {
        get_prop(&self.properties, key)
    }
}

/// Decoded Altium Arc primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumArc {
    pub common: PrimitiveCommon,
    pub center_x_nm: i64,
    pub center_y_nm: i64,
    pub radius_nm: i64,
    pub start_angle_deg: f64,
    pub end_angle_deg: f64,
    pub width_nm: i64,
    pub subpoly_index: i16,
    pub properties: PropertyList,
}

/// Decoded Altium Track primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumTrack {
    pub common: PrimitiveCommon,
    pub x1_nm: i64,
    pub y1_nm: i64,
    pub x2_nm: i64,
    pub y2_nm: i64,
    pub width_nm: i64,
    pub subpoly_index: i16,
    pub properties: PropertyList,
}

/// Decoded Altium Fill primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumFill {
    pub common: PrimitiveCommon,
    pub x1_nm: i64,
    pub y1_nm: i64,
    pub x2_nm: i64,
    pub y2_nm: i64,
    pub rotation_deg: f64,
    pub properties: PropertyList,
}

/// Decoded Altium Via primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumVia {
    pub common: PrimitiveCommon,
    pub x_nm: i64,
    pub y_nm: i64,
    pub diameter_nm: i64,
    pub hole_size_nm: i64,
    pub start_layer: String,
    pub end_layer: String,
    pub properties: PropertyList,
}

/// Decoded Altium Pad primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumPad {
    pub common: PrimitiveCommon,
    pub name: String,
    pub x_nm: i64,
    pub y_nm: i64,
    pub x_size_top_nm: i64,
    pub y_size_top_nm: i64,
    pub x_size_mid_nm: i64,
    pub y_size_mid_nm: i64,
    pub x_size_bot_nm: i64,
    pub y_size_bot_nm: i64,
    pub hole_size_nm: i64,
    pub shape_top: u8,
    pub shape_mid: u8,
    pub shape_bot: u8,
    pub rotation_deg: f64,
    pub plated: bool,
    pub properties: PropertyList,
}

/// Decoded Altium Text primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumText {
    pub common: PrimitiveCommon,
    pub x_nm: i64,
    pub y_nm: i64,
    pub height_nm: i64,
    pub stroke_width_nm: i64,
    pub rotation_deg: f64,
    pub is_mirrored: bool,
    pub text: String,
    pub properties: PropertyList,
}

/// A 2D vertex (in nanometres) in an Altium Region or ComponentBody outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionVertex {
    pub x_nm: i64,
    pub y_nm: i64,
}

/// Decoded Altium Region (or BoardRegion / ShapeBasedRegion) primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumRegion {
    pub common: PrimitiveCommon,
    pub name: String,
    pub kind: i32,
    pub subpoly_index: i16,
    pub is_board_cutout: bool,
    pub is_keepout: bool,
    pub outline: Vec<RegionVertex>,
    pub properties: PropertyList,
}

/// Decoded Altium ComponentBody (3D body) primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumComponentBody {
    pub common: PrimitiveCommon,
    pub name: String,
    pub standoff_height_nm: i64,
    pub overall_height_nm: i64,
    pub outline: Vec<RegionVertex>,
    pub properties: PropertyList,
}

/// Record of an unknown record type encountered during decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownRecord {
    pub source: String,
    pub record_type: String,
}

/// Complete decoded representation of an Altium `.PcbDoc` file (binary or ASCII).
#[derive(Debug, Clone, PartialEq)]
pub struct AltiumBoardDoc {
    pub format: AltiumFileFormat,
    pub board: Vec<AltiumPropertyRecord>,
    pub classes: Vec<AltiumPropertyRecord>,
    pub nets: Vec<AltiumPropertyRecord>,
    pub components: Vec<AltiumPropertyRecord>,
    pub polygons: Vec<AltiumPropertyRecord>,
    pub rules: Vec<AltiumPropertyRecord>,
    pub dimensions: Vec<AltiumPropertyRecord>,
    pub differential_pairs: Vec<AltiumPropertyRecord>,
    pub options: Vec<AltiumPropertyRecord>,
    pub violations: Vec<AltiumPropertyRecord>,
    pub other_property_records: Vec<AltiumPropertyRecord>,
    pub arcs: Vec<AltiumArc>,
    pub pads: Vec<AltiumPad>,
    pub vias: Vec<AltiumVia>,
    pub tracks: Vec<AltiumTrack>,
    pub texts: Vec<AltiumText>,
    pub fills: Vec<AltiumFill>,
    pub regions: Vec<AltiumRegion>,
    pub shape_based_regions: Vec<AltiumRegion>,
    pub board_regions: Vec<AltiumRegion>,
    pub component_bodies: Vec<AltiumComponentBody>,
    pub unknown_records: Vec<UnknownRecord>,
}

impl AltiumBoardDoc {
    pub fn new(format: AltiumFileFormat) -> Self {
        Self {
            format,
            board: Vec::new(),
            classes: Vec::new(),
            nets: Vec::new(),
            components: Vec::new(),
            polygons: Vec::new(),
            rules: Vec::new(),
            dimensions: Vec::new(),
            differential_pairs: Vec::new(),
            options: Vec::new(),
            violations: Vec::new(),
            other_property_records: Vec::new(),
            arcs: Vec::new(),
            pads: Vec::new(),
            vias: Vec::new(),
            tracks: Vec::new(),
            texts: Vec::new(),
            fills: Vec::new(),
            regions: Vec::new(),
            shape_based_regions: Vec::new(),
            board_regions: Vec::new(),
            component_bodies: Vec::new(),
            unknown_records: Vec::new(),
        }
    }
}
