//! Altium Designer `.PcbDoc` reader (binary CFB and ASCII formats).

pub mod ascii;
pub mod binary;
pub mod build;
pub mod keepout;
pub mod records;

pub use build::{build_board, AltiumImporter};

pub use records::{
    altium_f64_to_nm, altium_units_to_nm, AltiumArc, AltiumBoardDoc, AltiumComponentBody,
    AltiumError, AltiumFileFormat, AltiumFill, AltiumPad, AltiumPropertyRecord, AltiumRegion,
    AltiumText, AltiumTrack, AltiumVia, PrimitiveCommon, PropertyList, PropertyRecordKind,
    RegionVertex, UnknownRecord,
};

/// Board variable prefix marking a zone imported from an Altium copper Region (the key ends
/// with the zone UUID). The Altium writer saves such zones as Region records, not Polygons.
pub const ALTIUM_REGION_ZONE_PREFIX: &str = "altium:region_zone.";
/// Region-zone marker value for a zone imported from an Altium copper Fill: the writer
/// saves it as a Fill record again while it is still a rectangle.
pub const ALTIUM_FILL_ZONE_MARK: &str = "fill";
/// Board variable prefix naming a board-wide Altium rule folded into a board setting (the
/// key ends with the Altium rule kind, the value is the rule name).
pub const ALTIUM_BOARD_RULE_PREFIX: &str = "altium:board_rule.";
/// Board variable prefix marking a filled graphic imported from an Altium Region (the key
/// ends with the graphic UUID). The Altium writer saves it as a Region, not as a Fill.
pub const ALTIUM_REGION_GRAPHIC_PREFIX: &str = "altium:region_graphic.";
/// Board variable prefix recording the Altium layer a ticad user layer was imported from (the
/// key ends with the ticad layer name, the value is e.g. `MECHANICAL13`). The Altium writer
/// puts the layer back there.
pub const ALTIUM_LAYER_PREFIX: &str = "altium:layer.";

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Detect whether `data` is a binary CFB `.PcbDoc` or an ASCII `.PcbDoc` and decode it.
pub fn read_pcbdoc_bytes(data: &[u8]) -> Result<AltiumBoardDoc, AltiumError> {
    if data.starts_with(&CFB_MAGIC) {
        binary::decode_pcbdoc_binary(data)
    } else {
        ascii::decode_pcbdoc_ascii(data)
    }
}
