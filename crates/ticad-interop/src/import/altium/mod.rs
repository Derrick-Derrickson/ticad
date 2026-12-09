//! Altium Designer `.PcbDoc` reader (binary CFB and ASCII formats).

pub mod ascii;
pub mod binary;
pub mod build;
pub mod records;

pub use build::{build_board, AltiumImporter};

pub use records::{
    altium_f64_to_nm, altium_units_to_nm, AltiumArc, AltiumBoardDoc, AltiumComponentBody,
    AltiumError, AltiumFileFormat, AltiumFill, AltiumPad, AltiumPropertyRecord, AltiumRegion,
    AltiumText, AltiumTrack, AltiumVia, PrimitiveCommon, PropertyList, PropertyRecordKind,
    RegionVertex, UnknownRecord,
};

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Detect whether `data` is a binary CFB `.PcbDoc` or an ASCII `.PcbDoc` and decode it.
pub fn read_pcbdoc_bytes(data: &[u8]) -> Result<AltiumBoardDoc, AltiumError> {
    if data.starts_with(&CFB_MAGIC) {
        binary::decode_pcbdoc_binary(data)
    } else {
        ascii::decode_pcbdoc_ascii(data)
    }
}
