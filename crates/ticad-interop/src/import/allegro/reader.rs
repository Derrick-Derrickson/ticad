//! Version detection and the binary `.brd` block reader.
//!
//! The block layouts follow KiCad 10.0.9's Allegro importer (`pcbnew/pcb_io/allegro`,
//! GPL-3.0-or-later, copyright Quilter and the KiCad developers), which documents them.
//!
//! A file is a header, a string table at `0x1200` and a run of blocks. A block starts with its
//! type byte and does not record its length, so every type has to be read exactly. Blocks refer
//! to each other by 32-bit keys, mostly in linked lists whose tail is the key of the owner.
//!
//! Input that does not parse is an error and never a panic. Every count read from the file is
//! checked against the bytes left before anything is allocated for it, and following lists is
//! limited to a number of steps in proportion to the size of the file.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use super::extract;
use super::records::*;

/// Why a board could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllegroError {
    /// Neither an Allegro binary board nor an extract.
    NotAllegro,
    /// A binary version whose block layout is not known.
    UnsupportedVersion { magic: u32, release: String, older: bool },
    /// The file ends before its data does.
    Truncated { offset: usize },
    /// The data does not make sense.
    Corrupt { offset: usize, what: String },
    /// A line of an extract does not parse.
    Extract { line: usize, what: String },
    /// The file, of either form, is larger than the reader takes.
    TooLarge { bytes: usize },
}

const EXPORT_HINT: &str = "export the board from Allegro as an ASCII extract (the extracta tool, \
    with the board, layer, net, padstack, geometry and symbol views) and import that file instead";

impl fmt::Display for AllegroError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AllegroError::NotAllegro => {
                write!(f, "not an Allegro board: expected a binary .brd or an ASCII extract")
            }
            AllegroError::UnsupportedVersion { magic, release, older } => {
                write!(f, "unsupported Allegro binary board version {magic:#010x}")?;
                if !release.is_empty() {
                    write!(f, " (written by \"{release}\")")?;
                }
                if *older {
                    write!(
                        f,
                        ": versions before 16.0 are not supported. Open the board in Allegro 16.0 \
                         or later and save it, or {EXPORT_HINT}"
                    )
                } else {
                    write!(f, ": {EXPORT_HINT}")
                }
            }
            AllegroError::Truncated { offset } => {
                write!(f, "Allegro board is truncated at offset {offset:#x}")
            }
            AllegroError::Corrupt { offset, what } => {
                write!(f, "Allegro board is corrupt at offset {offset:#x}: {what}")
            }
            AllegroError::Extract { line, what } => {
                write!(f, "Allegro extract line {line}: {what}")
            }
            AllegroError::TooLarge { bytes } => write!(
                f,
                "Allegro board is too large: {bytes} bytes, and at most {MAX_FILE_BYTES} (1 GiB) \
                 are read"
            ),
        }
    }
}

impl std::error::Error for AllegroError {}

/// The largest board read, bytes.
const MAX_FILE_BYTES: usize = 1 << 30;
const STRING_TABLE: usize = 0x1200;
/// Where the release string starts before version 18.
const RELEASE_OFFSET: usize = 0xF8;

/// Tell the format of a board from its first bytes, before anything else is read.
pub fn detect_format(data: &[u8]) -> Result<SourceFormat, AllegroError> {
    if data.starts_with(b"A!") || data.starts_with(b"\xef\xbb\xbfA!") {
        return Ok(SourceFormat::AsciiExtract);
    }
    let Some(&[a, b, c, d]) = data.get(..4) else {
        return Err(AllegroError::NotAllegro);
    };
    let magic = u32::from_le_bytes([a, b, c, d]);
    let version = match magic & 0xFFFF_FF00 {
        0x0013_0000 => Version::V160,
        0x0013_0400 => Version::V162,
        0x0013_0C00 => Version::V164,
        0x0013_1000 => Version::V165,
        0x0013_1500 => Version::V166,
        0x0014_0400..=0x0014_0700 => Version::V172,
        0x0014_0900 | 0x0014_0E00 => Version::V174,
        0x0014_1500 => Version::V175,
        0x0015_0000 => Version::V180,
        0x0015_0200 => Version::V181,
        0x0016_0100 => Version::V190,
        _ => {
            let major = magic >> 16;
            if !(0x000C..=0x0030).contains(&major) {
                return Err(AllegroError::NotAllegro);
            }
            let older = major <= 0x12;
            let release = if older { release_string(data) } else { String::new() };
            return Err(AllegroError::UnsupportedVersion { magic, release, older });
        }
    };
    Ok(SourceFormat::Binary { version, magic })
}

fn release_string(data: &[u8]) -> String {
    let bytes = data.get(RELEASE_OFFSET..).unwrap_or_default();
    bytes
        .iter()
        .take(60)
        .take_while(|&&b| b != 0)
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| b as char)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Read a board, binary or extract.
pub fn read_board(data: &[u8]) -> Result<AllegroBoard, AllegroError> {
    // The format first, so that a large board of an unsupported version is reported as such.
    let format = detect_format(data)?;
    if data.len() > MAX_FILE_BYTES {
        return Err(AllegroError::TooLarge { bytes: data.len() });
    }
    match format {
        SourceFormat::AsciiExtract => extract::read(data),
        SourceFormat::Binary { version, magic } => {
            let db = Db::parse(data, version)?;
            db.assemble(SourceFormat::Binary { version, magic })
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Stream

struct Cur<'a> {
    data: &'a [u8],
    pos: usize,
    ver: Version,
}

impl<'a> Cur<'a> {
    fn truncated(&self) -> AllegroError {
        AllegroError::Truncated { offset: self.pos }
    }

    fn corrupt(&self, what: impl Into<String>) -> AllegroError {
        AllegroError::Corrupt { offset: self.pos, what: what.into() }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], AllegroError> {
        let end = self.pos.checked_add(n).ok_or_else(|| self.truncated())?;
        let s = self.data.get(self.pos..end).ok_or_else(|| self.truncated())?;
        self.pos = end;
        Ok(s)
    }

    fn skip(&mut self, n: usize) -> Result<(), AllegroError> {
        self.take(n).map(|_| ())
    }

    fn words(&mut self, n: usize) -> Result<(), AllegroError> {
        self.skip(n.saturating_mul(4))
    }

    /// Skip one word when the version is at least `v`.
    fn since(&mut self, v: Version) -> Result<(), AllegroError> {
        if self.ver >= v {
            self.words(1)?;
        }
        Ok(())
    }

    fn u8(&mut self) -> Result<u8, AllegroError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, AllegroError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, AllegroError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&mut self) -> Result<i32, AllegroError> {
        Ok(self.u32()? as i32)
    }

    fn point(&mut self) -> Result<[i32; 2], AllegroError> {
        Ok([self.i32()?, self.i32()?])
    }

    /// A double stored as two words, high word first.
    fn float(&mut self) -> Result<f64, AllegroError> {
        let hi = u64::from(self.u32()?);
        let lo = u64::from(self.u32()?);
        let v = f64::from_bits((hi << 32) | lo);
        Ok(if v.is_finite() { v } else { 0.0 })
    }

    fn align(&mut self) -> Result<(), AllegroError> {
        match self.pos % 4 {
            0 => Ok(()),
            r => self.skip(4 - r),
        }
    }

    /// A string in a field of `n` bytes, padded to a word.
    fn fixed(&mut self, n: usize) -> Result<Name, AllegroError> {
        let b = self.take(n)?;
        self.align()?;
        let len = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Ok(text(&b[..len]))
    }

    /// A nul-terminated string, padded to a word.
    fn cstr(&mut self) -> Result<Name, AllegroError> {
        let rest = self.data.get(self.pos..).unwrap_or_default();
        let len = rest.iter().position(|&c| c == 0).ok_or_else(|| self.truncated())?;
        let s = text(&rest[..len]);
        self.pos += len + 1;
        self.align()?;
        Ok(s)
    }

    /// A linked list of the header, as `(head, tail)`.
    fn list(&mut self) -> Result<(u32, u32), AllegroError> {
        let a = self.u32()?;
        let b = self.u32()?;
        Ok(if self.ver >= Version::V180 { (a, b) } else { (b, a) })
    }
}

fn text(b: &[u8]) -> Name {
    match std::str::from_utf8(b) {
        Ok(s) => s.into(),
        // Allegro writes the code page of the machine; read it as Latin-1.
        Err(_) => b.iter().map(|&c| c as char).collect::<String>().into(),
    }
}

// ---------------------------------------------------------------------------------------------
// Header

type List = (u32, u32);

struct Header {
    object_count: u32,
    string_count: u32,
    end_0x27: u32,
    /// Raw units per board unit.
    divisor: u32,
    mm_per_unit: f64,
    shapes: List,
    graphics: List,
    nets: List,
    padstacks: List,
    rects_shapes: List,
    footprints: List,
    constraints: List,
    tables: List,
    layer_lists: [u32; 25],
    /// The tail of every list of the header.
    sentinels: Vec<u32>,
}

fn parse_header(c: &mut Cur) -> Result<Header, AllegroError> {
    let v18 = c.ver >= Version::V180;
    // Magic and four words, the object count, and two words.
    c.words(5)?;
    let object_count = c.u32()?;
    c.words(2)?;
    let (mut string_count, mut end_0x27) = (0, 0);
    if v18 {
        c.words(2)?;
        end_0x27 = c.u32()?;
        c.words(2)?;
        string_count = c.u32()?;
        c.words(1)?;
        // Five lists only version 18 has.
        c.words(10)?;
    } else {
        c.words(7)?;
    }
    let mut lists = [(0, 0); 18];
    for l in &mut lists {
        *l = c.list()?;
    }
    let mut sentinels: Vec<u32> = lists.iter().map(|l| l.1).collect();
    if !v18 {
        c.words(2)?; // extents of the file references
    }
    if v18 {
        sentinels.push(c.list()?.1);
    }
    let tables = c.list()?;
    sentinels.push(tables.1);
    if !v18 {
        sentinels.push(c.list()?.1);
    }
    sentinels.push(c.list()?.1);
    sentinels.push(c.list()?.1);
    if v18 {
        sentinels.push(c.list()?.1);
        c.words(1)?;
        if c.ver >= Version::V181 {
            c.words(8)?;
        }
        c.words(1)?;
    } else {
        c.words(1)?;
    }
    c.skip(60)?; // release string
    c.words(2)?;
    c.words(if v18 { 9 } else { 17 })?;
    let mm_per_unit = match c.u8()? {
        1 => 0.0254,
        2 => 25.4,
        3 => 1.0,
        4 => 10.0,
        5 => 0.001,
        u => return Err(c.corrupt(format!("unknown board unit {u}"))),
    };
    c.skip(3)?;
    c.words(1)?;
    if !v18 {
        c.words(1)?;
        end_0x27 = c.u32()?;
    }
    c.words(1)?;
    if !v18 {
        string_count = c.u32()?;
    }
    c.words(50 + 3)?;
    let divisor = c.u32()?;
    if divisor == 0 {
        return Err(c.corrupt("units divisor is zero"));
    }
    c.words(if c.ver >= Version::V181 { 102 } else { 110 })?;
    let mut layer_lists = [0; 25];
    for l in &mut layer_lists {
        c.words(1)?;
        *l = c.u32()?;
    }
    Ok(Header {
        object_count,
        string_count,
        end_0x27,
        divisor,
        mm_per_unit,
        shapes: lists[3],
        graphics: lists[4],
        nets: lists[5],
        padstacks: lists[6],
        rects_shapes: lists[7],
        footprints: lists[9],
        constraints: lists[12],
        tables,
        layer_lists,
        sentinels,
    })
}

// ---------------------------------------------------------------------------------------------
// Blocks

#[derive(Clone, Copy)]
struct LayerCode {
    class: u8,
    sub: u8,
}

struct RawComp {
    kind: u8,
    size: [i32; 2],
    corner: i32,
    offset: [i32; 2],
    shape: u32,
}

struct RawPadstack {
    name: u32,
    drill: u32,
    slot: [u32; 2],
    plated: bool,
    fixed: usize,
    per_layer: usize,
    comps: Vec<RawComp>,
}

struct RawInstance {
    mirrored: bool,
    rotation: u32,
    at: [i32; 2],
    component: u32,
    graphic: u32,
    pad: u32,
    text: u32,
    assembly: u32,
    areas: u32,
}

enum FieldValue {
    Word(u32),
    Str(Name),
    Other,
}

enum Body {
    Other,
    Arc { start: [i32; 2], end: [i32; 2], center: [f64; 2], radius: f64, clockwise: bool, width: u32 },
    Line { start: [i32; 2], end: [i32; 2], width: u32 },
    Field { code: u16, value: FieldValue },
    Assignment { net: u32, item: u32 },
    Track { layer: LayerCode, first: u32 },
    ComponentInstance { refdes: u32 },
    Pad { name: u32, at: [i32; 2], padstack: u32, rotation: u32 },
    Rect { layer: LayerCode, coords: [i32; 4], rotation: u32 },
    Graphic { layer: LayerCode, first: u32 },
    Net { name: u32, assignment: u32, fields: u32 },
    Padstack(Box<RawPadstack>),
    Constraint { name: u32, field: u32, layers: Vec<[i32; 14]> },
    Footprint { name: u32, first_instance: u32 },
    Instance(Box<RawInstance>),
    Shape { layer: LayerCode, first_void: u32, first: u32, table: u32 },
    Void { first: u32 },
    Table { pointers: u32 },
    Group { member: u32 },
    Pointers(Vec<u32>),
    LayerList(Vec<Name>),
    TextWrapper { layer: LayerCode, font: u8, mirrored: bool, graphic: u32, at: [i32; 2], rotation: u32 },
    TextValue(Name),
    PlacedPad { assignment: u32, next_in_footprint: u32, pad: u32 },
    Via { at: [i32; 2], padstack: u32 },
    /// Character width and height of each font.
    Fonts(Vec<[u32; 2]>),
    /// The name table that constraint sets index before 17.2.
    Names(Vec<Name>),
}

struct Block {
    kind: u8,
    next: u32,
    body: Body,
}

fn layer_code(c: &mut Cur) -> Result<LayerCode, AllegroError> {
    Ok(LayerCode { class: c.u8()?, sub: c.u8()? })
}

/// Read the block after its type byte `kind`, giving its key (0 for none).
fn parse_block(
    c: &mut Cur,
    kind: u8,
    strings: &HashMap<u32, Name>,
    end_0x27: usize,
) -> Result<(u32, Block), AllegroError> {
    use Version::*;
    let ver = c.ver;
    let mut key = 0;
    let mut next = 0;
    let mut body = Body::Other;
    // Most blocks have three more bytes (often a layer) and then the key.
    macro_rules! head {
        () => {{
            c.skip(3)?;
            key = c.u32()?;
        }};
    }
    macro_rules! layer_head {
        () => {{
            c.skip(1)?;
            let layer = layer_code(c)?;
            key = c.u32()?;
            layer
        }};
    }
    match kind {
        0x01 => {
            c.skip(1)?;
            let sub = {
                c.skip(1)?;
                c.u8()?
            };
            key = c.u32()?;
            next = c.u32()?;
            c.words(2)?;
            c.since(V172)?;
            let width = c.u32()?;
            let (start, end) = (c.point()?, c.point()?);
            let center = [c.float()?, c.float()?];
            let radius = c.float()?;
            c.words(4)?;
            body = Body::Arc { start, end, center, radius, clockwise: sub & 0x40 != 0, width };
        }
        0x03 => {
            c.skip(1)?;
            let code = c.u16()?;
            key = c.u32()?;
            next = c.u32()?;
            c.since(V172)?;
            let sub = c.u8()?;
            c.skip(1)?;
            let size = usize::from(c.u16()?);
            c.since(V172)?;
            let value = match sub {
                0x65 => FieldValue::Other,
                0x64 | 0x66 | 0x67 | 0x6A => FieldValue::Word(c.u32()?),
                0x69 => {
                    c.words(2)?;
                    FieldValue::Other
                }
                0x68 | 0x6B | 0x6D | 0x6E | 0x6F | 0x71 | 0x73 | 0x78 => FieldValue::Str(c.fixed(size)?),
                0x6C => {
                    let n = c.u32()? as usize;
                    c.words(n)?;
                    FieldValue::Other
                }
                0x70 | 0x74 => {
                    let x0 = usize::from(c.u16()?);
                    let x1 = usize::from(c.u16()?);
                    c.skip(x1 + 4 * x0)?;
                    FieldValue::Other
                }
                0xF6 => {
                    c.words(20)?;
                    FieldValue::Other
                }
                _ if size == 4 => FieldValue::Word(c.u32()?),
                _ if size == 8 => {
                    c.words(2)?;
                    FieldValue::Other
                }
                _ => return Err(c.corrupt(format!("unknown field type {sub:#04x} of size {size}"))),
            };
            body = Body::Field { code, value };
        }
        0x04 => {
            head!();
            next = c.u32()?;
            body = Body::Assignment { net: c.u32()?, item: c.u32()? };
            c.since(V174)?;
        }
        0x05 => {
            let layer = layer_head!();
            next = c.u32()?;
            c.words(9)?;
            c.since(V172)?;
            c.since(V172)?;
            body = Body::Track { layer, first: c.u32()? };
            c.words(2)?;
        }
        0x06 => {
            head!();
            next = c.u32()?;
            c.words(6)?;
            c.since(V172)?;
        }
        0x07 => {
            head!();
            next = c.u32()?;
            if ver >= V172 {
                c.words(3)?;
            }
            c.words(1)?;
            if ver < V172 {
                c.words(1)?;
            }
            body = Body::ComponentInstance { refdes: c.u32()? };
            c.words(4)?;
        }
        0x08 => {
            head!();
            c.words(1)?; // previous (17.2+) or string (before)
            next = c.u32()?;
            c.since(V172)?;
            c.words(1)?;
            c.since(V172)?;
            c.words(1)?;
        }
        0x09 => {
            head!();
            c.words(4)?;
            c.since(V172)?;
            c.words(5)?;
            c.since(V174)?;
        }
        0x0A => {
            head!();
            next = c.u32()?;
            c.words(1)?;
            c.since(V172)?;
            c.words(13)?;
            c.since(V174)?;
        }
        0x0C => {
            head!();
            next = c.u32()?;
            c.words(2)?;
            c.words(if ver < V172 { 1 } else { 3 })?;
            c.words(1)?;
            c.since(V180)?;
            c.words(7)?;
            if ver >= V174 && ver < V180 {
                c.words(1)?;
            }
        }
        0x0D => {
            head!();
            let name = c.u32()?;
            next = c.u32()?;
            c.since(V174)?;
            let at = c.point()?;
            let padstack = c.u32()?;
            c.words(1)?;
            c.since(V172)?;
            c.words(1)?;
            body = Body::Pad { name, at, padstack, rotation: c.u32()? };
        }
        0x0E => {
            let layer = layer_head!();
            next = c.u32()?;
            c.words(4)?;
            c.since(V172)?;
            c.since(V172)?;
            let coords = [c.i32()?, c.i32()?, c.i32()?, c.i32()?];
            c.words(3)?;
            body = Body::Rect { layer, coords, rotation: c.u32()? };
        }
        0x0F => {
            head!();
            c.words(1)?;
            c.since(V174)?;
            if ver < V190 {
                c.skip(32)?;
            }
            c.since(V190)?;
            c.since(V172)?;
            c.words(3)?;
        }
        0x10 => {
            head!();
            c.since(V172)?;
            c.words(1)?;
            c.since(V174)?;
            c.words(5)?;
        }
        0x11 => {
            head!();
            c.words(1)?;
            next = c.u32()?;
            c.words(2)?;
            c.since(V174)?;
        }
        0x12 => {
            head!();
            c.words(4)?;
            c.since(V165)?;
            c.since(V174)?;
        }
        0x14 => {
            let layer = layer_head!();
            next = c.u32()?;
            c.words(2)?;
            c.since(V172)?;
            body = Body::Graphic { layer, first: c.u32()? };
            c.words(2)?;
        }
        0x15..=0x17 => {
            head!();
            next = c.u32()?;
            c.words(2)?;
            c.since(V172)?;
            let width = c.u32()?;
            body = Body::Line { start: c.point()?, end: c.point()?, width };
        }
        0x1B => {
            head!();
            next = c.u32()?;
            let name = c.u32()?;
            c.words(1)?;
            c.since(V172)?;
            c.words(1)?;
            let assignment = c.u32()?;
            c.words(1)?;
            body = Body::Net { name, assignment, fields: c.u32()? };
            c.words(5)?;
        }
        0x1C => {
            c.skip(1)?;
            let extra = usize::from(c.u8()?);
            c.skip(1)?;
            key = c.u32()?;
            next = c.u32()?;
            body = Body::Padstack(Box::new(parse_padstack(c, extra)?));
        }
        0x1D => {
            head!();
            next = c.u32()?;
            let name = c.u32()?;
            let field = c.u32()?;
            let size_a = usize::from(c.u16()?);
            let size_b = usize::from(c.u16()?);
            let mut layers = Vec::with_capacity(size_b.min(c.remaining() / 56));
            for _ in 0..size_b {
                let mut r = [0; 14];
                for f in &mut r {
                    *f = c.i32()?;
                }
                layers.push(r);
            }
            c.skip(size_a * 256)?;
            c.since(V172)?;
            body = Body::Constraint { name, field, layers };
        }
        0x1E => {
            head!();
            next = c.u32()?;
            c.since(V164)?; // two halves of one word
            c.words(1)?;
            let size = c.u32()? as usize;
            c.fixed(size)?;
            c.since(V172)?;
        }
        0x1F => {
            head!();
            next = c.u32()?;
            c.words(3)?;
            c.skip(2)?;
            let n = usize::from(c.u16()?);
            c.skip(match ver {
                v if v >= V175 => n * 384 + 8,
                v if v >= V172 => n * 280 + 8,
                v if v >= V162 => n * 280 + 4,
                _ => n * 240 + 4,
            })?;
        }
        0x20 => {
            head!();
            next = c.u32()?;
            c.words(7)?;
            if ver >= V174 {
                c.words(10)?;
            }
        }
        0x21 => {
            c.skip(3)?;
            let size = c.u32()? as usize;
            if size < 12 {
                return Err(c.corrupt(format!("block 0x21 of size {size}")));
            }
            key = c.u32()?;
            c.skip(size - 12)?;
        }
        0x22 => {
            head!();
            c.since(V172)?;
            c.words(8)?;
        }
        0x23 => {
            head!();
            next = c.u32()?;
            c.words(14)?;
            if ver >= V164 {
                c.words(4)?;
            }
            c.since(V174)?;
        }
        0x24 => {
            let layer = layer_head!();
            next = c.u32()?;
            c.words(2)?;
            c.since(V172)?;
            let coords = [c.i32()?, c.i32()?, c.i32()?, c.i32()?];
            c.words(3)?;
            body = Body::Rect { layer, coords, rotation: c.u32()? };
        }
        0x26 => {
            head!();
            let member = c.u32()?;
            c.since(V172)?;
            c.words(2)?;
            c.since(V174)?;
            body = Body::Group { member };
        }
        0x27 => {
            // Runs to an offset the header gives.
            let n = end_0x27
                .checked_sub(1)
                .and_then(|e| e.checked_sub(c.pos))
                .ok_or_else(|| c.corrupt("block 0x27 ends before it starts"))?;
            c.skip(n)?;
        }
        0x28 => {
            let layer = layer_head!();
            next = c.u32()?;
            c.words(2)?;
            c.since(V172)?;
            c.since(V172)?;
            c.words(2)?;
            let first_void = c.u32()?;
            let first = c.u32()?;
            c.words(2)?;
            let mut table = if ver >= V172 { c.u32()? } else { 0 };
            c.words(1)?;
            if ver < V172 {
                table = c.u32()?;
            }
            c.words(4)?;
            body = Body::Shape { layer, first_void, first, table };
        }
        0x29 => {
            head!();
            c.words(13)?;
        }
        0x2A => {
            c.skip(1)?;
            let n = usize::from(c.u16()?);
            c.since(V174)?;
            let size = if ver < V165 { 36 } else { 12 };
            let mut names = Vec::with_capacity(n.min(c.remaining() / size));
            for _ in 0..n {
                if ver < V165 {
                    names.push(c.fixed(36)?);
                } else {
                    let id = c.u32()?;
                    c.words(2)?;
                    names.push(strings.get(&id).cloned().unwrap_or_else(|| "".into()));
                }
            }
            key = c.u32()?;
            body = Body::LayerList(names);
        }
        0x2B => {
            head!();
            let name = c.u32()?;
            c.words(5)?;
            next = c.u32()?;
            let first_instance = c.u32()?;
            c.words(7)?;
            c.since(V164)?;
            c.since(V172)?;
            body = Body::Footprint { name, first_instance };
        }
        0x2C => {
            head!();
            next = c.u32()?;
            if ver >= V172 {
                c.words(3)?;
            }
            c.words(1)?;
            if ver < V172 {
                c.words(1)?;
            }
            body = Body::Table { pointers: c.u32()? };
            c.words(3)?;
        }
        0x2D => {
            c.skip(1)?;
            let side = c.u8()?;
            c.skip(1)?;
            key = c.u32()?;
            next = c.u32()?;
            c.since(V172)?;
            let mut component = if ver < V172 { c.u32()? } else { 0 };
            c.words(1)?;
            c.since(V172)?;
            c.words(1)?;
            let rotation = c.u32()?;
            let at = c.point()?;
            if ver >= V172 {
                component = c.u32()?;
            }
            let (graphic, pad, text) = (c.u32()?, c.u32()?, c.u32()?);
            let (assembly, areas) = (c.u32()?, c.u32()?);
            c.words(2)?;
            body = Body::Instance(Box::new(RawInstance {
                mirrored: side == 1,
                rotation,
                at,
                component,
                graphic,
                pad,
                text,
                assembly,
                areas,
            }));
        }
        0x2E => {
            head!();
            next = c.u32()?;
            c.words(6)?;
            c.since(V172)?;
        }
        0x2F => {
            head!();
            c.words(6)?;
        }
        0x30 => {
            let layer = layer_head!();
            next = c.u32()?;
            // Font: key, flags, alignment, reversal.
            let mut font = [0; 4];
            if ver >= V172 {
                c.words(2)?;
                font.copy_from_slice(c.take(4)?);
                c.words(1)?;
            }
            c.since(V174)?;
            let graphic = c.u32()?;
            c.words(1)?;
            if ver < V172 {
                font.copy_from_slice(c.take(4)?);
            }
            c.since(V172)?;
            let at = c.point()?;
            c.words(1)?;
            let rotation = c.u32()?;
            if ver < V172 {
                c.words(1)?;
            }
            let mirrored = matches!(font[3], 1 | 3);
            body = Body::TextWrapper { layer, font: font[0], mirrored, graphic, at, rotation };
        }
        0x31 => {
            head!();
            c.words(3)?;
            c.skip(2)?;
            let len = usize::from(c.u16()?);
            c.since(V174)?;
            body = Body::TextValue(c.fixed(len)?);
        }
        0x32 => {
            head!();
            next = c.u32()?;
            let assignment = c.u32()?;
            c.words(1)?;
            c.since(V172)?;
            let next_in_footprint = c.u32()?;
            c.words(2)?;
            let pad = c.u32()?;
            c.words(4)?;
            c.since(V172)?;
            c.words(6)?;
            body = Body::PlacedPad { assignment, next_in_footprint, pad };
        }
        0x33 => {
            head!();
            next = c.u32()?;
            c.words(2)?;
            c.since(V172)?;
            c.words(1)?;
            c.since(V172)?;
            let at = c.point()?;
            c.words(1)?;
            let padstack = c.u32()?;
            c.words(8)?;
            body = Body::Via { at, padstack };
        }
        0x34 => {
            head!();
            next = c.u32()?;
            c.words(1)?;
            c.since(V172)?;
            c.words(1)?;
            body = Body::Void { first: c.u32()? };
            c.words(2)?;
        }
        0x35 => c.skip(3 + 120)?,
        0x36 => {
            c.skip(1)?;
            let code = c.u16()?;
            key = c.u32()?;
            next = c.u32()?;
            body = parse_definitions(c, code)?;
        }
        0x37 => {
            head!();
            c.words(1)?;
            next = c.u32()?;
            c.words(1)?;
            let count = c.u32()?;
            c.words(1)?;
            c.since(V174)?;
            let mut p = Vec::with_capacity(100);
            for _ in 0..100 {
                p.push(c.u32()?);
            }
            p.truncate(count.min(100) as usize);
            body = Body::Pointers(p);
        }
        0x38 => {
            head!();
            next = c.u32()?;
            c.words(1)?;
            if ver < V166 {
                c.fixed(20)?;
            } else {
                c.words(2)?;
            }
            c.words(7)?;
            c.since(V174)?;
        }
        0x39 => {
            head!();
            c.words(2)?;
            c.skip(44)?;
        }
        0x3A => {
            head!();
            next = c.u32()?;
            c.words(1)?;
            c.since(V174)?;
        }
        0x3B => {
            c.skip(3)?;
            let len = c.u32()? as usize;
            c.fixed(128)?;
            c.fixed(32)?;
            c.words(2)?;
            c.since(V172)?;
            c.fixed(len)?;
        }
        0x3C => {
            head!();
            c.since(V174)?;
            let n = c.u32()? as usize;
            c.words(n)?;
        }
        0x3E => {
            head!();
            c.words(9)?;
        }
        _ => return Err(c.corrupt(format!("unknown block type {kind:#04x}"))),
    }
    Ok((key, Block { kind, next, body }))
}

fn parse_padstack(c: &mut Cur, extra: usize) -> Result<RawPadstack, AllegroError> {
    use Version::*;
    let ver = c.ver;
    let name = c.u32()?;
    let (drill, slot, plated, layers);
    if ver < V172 {
        drill = c.u32()?;
        c.words(5)?;
        c.skip(1)?;
        plated = c.u8()? & 0x01 != 0;
        c.skip(8)?;
        layers = usize::from(c.u16()?);
        c.words(5)?;
        slot = [c.u32()?, c.u32()?];
        c.words(1)?;
        c.since(V165)?;
    } else {
        c.words(3)?;
        c.skip(2)?;
        plated = c.u8()? & 0x20 != 0;
        c.skip(1)?;
        c.words(2)?;
        c.skip(4)?;
        layers = usize::from(c.u16()?);
        c.skip(2)?;
        c.words(4)?;
        drill = c.u32()?;
        c.words(2)?;
        slot = [c.u32()?, c.u32()?];
        c.words(6 + 21)?;
        if ver >= V180 {
            c.words(8)?;
        }
    }
    let fixed = match ver {
        v if v < V165 => 10,
        v if v < V172 => 11,
        _ => 21,
    };
    let per_layer = if ver < V172 { 3 } else { 4 };
    let n = fixed + layers * per_layer;
    let mut comps = Vec::with_capacity(n.min(c.remaining() / 24));
    for i in 0..n {
        let kind = c.u8()?;
        c.skip(3)?;
        c.since(V172)?;
        let size = c.point()?;
        let corner = if ver >= V172 { c.i32()? } else { 0 };
        let offset = c.point()?;
        if ver >= V172 {
            c.words(1)?;
        }
        let shape = c.u32()?;
        if ver < V172 && i + 1 < n {
            c.words(1)?;
        }
        comps.push(RawComp { kind, size, corner, offset, shape });
    }
    c.words(extra * if ver < V172 { 8 } else { 10 })?;
    Ok(RawPadstack { name, drill, slot, plated, fixed, per_layer, comps })
}

/// A block 0x36: a table of records of one type.
fn parse_definitions(c: &mut Cur, code: u16) -> Result<Body, AllegroError> {
    use Version::*;
    let ver = c.ver;
    c.since(V172)?;
    let capacity = c.u32()?;
    let used = c.u32()?;
    c.words(2)?;
    c.since(V174)?;
    if used > capacity || capacity > 1_000_000 {
        return Err(c.corrupt(format!("table of {used} records in {capacity} slots")));
    }
    let mut fonts = Vec::new();
    let mut names = Vec::new();
    for i in 0..capacity {
        let keep = i < used;
        match code {
            0x02 => {
                c.fixed(32)?;
                c.words(14)?;
                if ver >= V164 {
                    c.words(3)?;
                }
                if ver >= V172 {
                    c.words(2)?;
                }
            }
            0x03 => {
                let s = c.fixed(if ver >= V172 { 64 } else { 32 })?;
                c.since(V174)?;
                if keep {
                    names.push(s);
                }
            }
            0x05 => {
                c.skip(28)?;
                c.since(V175)?;
            }
            0x06 => c.skip(if ver < V172 { 208 } else { 8 })?,
            0x08 => {
                c.words(2)?;
                let height = c.u32()?;
                let width = c.u32()?;
                if ver >= V174 && ver < V190 {
                    c.words(1)?;
                }
                c.words(4)?;
                if ver >= V172 {
                    c.words(8)?;
                }
                if keep {
                    fonts.push([width, height]);
                }
            }
            0x0B => c.skip(1016)?,
            0x0C => c.skip(232)?,
            0x0D => c.skip(200)?,
            0x0F => c.words(5)?,
            0x10 => {
                c.skip(108)?;
                c.since(V180)?;
            }
            0x12 => c.skip(1052)?,
            _ => return Err(c.corrupt(format!("unknown table type {code:#04x}"))),
        }
    }
    Ok(match code {
        0x03 => Body::Names(names),
        0x08 => Body::Fonts(fonts),
        _ => Body::Other,
    })
}

// ---------------------------------------------------------------------------------------------
// Database

struct Db {
    header: Header,
    ver: Version,
    strings: HashMap<u32, Name>,
    blocks: Vec<Block>,
    keys: HashMap<u32, usize>,
    /// List steps left; a damaged file could otherwise loop or grow without limit.
    steps: Cell<usize>,
    size: usize,
}

impl Db {
    fn parse(data: &[u8], ver: Version) -> Result<Db, AllegroError> {
        let mut c = Cur { data, pos: 0, ver };
        let header = parse_header(&mut c)?;
        if c.pos > STRING_TABLE {
            return Err(c.corrupt("header overlaps the string table"));
        }
        c.pos = STRING_TABLE;
        let n = header.string_count as usize;
        let mut strings = HashMap::with_capacity(n.min(c.remaining() / 8));
        for _ in 0..n {
            let id = c.u32()?;
            strings.insert(id, c.cstr()?);
        }
        let mut blocks = Vec::with_capacity((header.object_count as usize).min(c.remaining() / 16));
        let mut keys = HashMap::new();
        loop {
            let start = c.pos;
            // The list of objects ends with a zero type byte; running out of file first means
            // the file was cut short.
            if c.remaining() == 0 {
                break;
            }
            let kind = c.u8()?;
            if kind == 0 {
                // Version 18 leaves runs of zeros between groups of blocks.
                if ver >= Version::V180
                    && let Some(n) = data[c.pos..].iter().position(|&b| b != 0)
                {
                    let resume = (c.pos + n) & !3;
                    if resume > start && (1..=0x3E).contains(&data[resume]) {
                        c.pos = resume;
                        continue;
                    }
                }
                break;
            }
            let (key, block) = parse_block(&mut c, kind, &strings, header.end_0x27 as usize)?;
            if key != 0 {
                keys.insert(key, blocks.len());
            }
            blocks.push(block);
        }
        // Block 0x27 runs to an offset the header gives: a shorter file has been cut.
        if data.len() < (header.end_0x27 as usize).saturating_sub(1) {
            return Err(AllegroError::Truncated { offset: data.len() });
        }
        let steps = Cell::new(blocks.len() * 16 + 4096);
        Ok(Db { header, ver, strings, blocks, keys, steps, size: data.len() })
    }

    fn get(&self, key: u32) -> Option<&Block> {
        self.keys.get(&key).and_then(|&i| self.blocks.get(i))
    }

    fn string(&self, id: u32) -> Name {
        self.strings.get(&id).cloned().unwrap_or_else(|| "".into())
    }

    fn step(&self) -> Result<(), AllegroError> {
        match self.steps.get().checked_sub(1) {
            Some(n) => {
                self.steps.set(n);
                Ok(())
            }
            None => Err(AllegroError::Corrupt {
                offset: self.size,
                what: "object lists loop or share their members too often".into(),
            }),
        }
    }

    /// The keys and blocks of the list from `head` up to `tail`. A reference that does not
    /// resolve ends the list.
    fn walk(&self, head: u32, tail: u32) -> Result<Vec<(u32, &Block)>, AllegroError> {
        let mut out = Vec::new();
        let mut key = head;
        while key != 0 && key != tail {
            let Some(b) = self.get(key) else { break };
            self.step()?;
            out.push((key, b));
            key = match b.body {
                Body::PlacedPad { next_in_footprint, .. } if self.get(tail).is_some_and(is_instance) => {
                    next_in_footprint
                }
                _ => b.next,
            };
        }
        Ok(out)
    }

    /// A list of the header. Each of its members must be there: a missing one means the file
    /// was cut between two blocks, which nothing else would show.
    fn top(&self, list: List) -> Result<Vec<(u32, &Block)>, AllegroError> {
        let (head, tail) = list;
        let out = self.walk(head, tail)?;
        let end = out.last().map_or(head, |(_, b)| b.next);
        // Version 18 can end a list on the sentinel of its neighbour.
        if end != 0 && end != tail && !self.header.sentinels.contains(&end) {
            return Err(AllegroError::Truncated { offset: self.size });
        }
        Ok(out)
    }

    fn mm(&self, raw: f64) -> f64 {
        raw * self.header.mm_per_unit / f64::from(self.header.divisor)
    }

    fn len(&self, raw: i32) -> f64 {
        self.mm(f64::from(raw))
    }

    fn pt(&self, p: [i32; 2]) -> Point {
        Point { x: self.len(p[0]), y: self.len(p[1]) }
    }

    fn segments(&self, first: u32, owner: u32) -> Result<Vec<Segment>, AllegroError> {
        let mut out = Vec::new();
        for (_, b) in self.walk(first, owner)? {
            match b.body {
                Body::Line { start, end, width } => out.push(Segment::Line {
                    start: self.pt(start),
                    end: self.pt(end),
                    width: self.mm(width.into()),
                }),
                Body::Arc { start, end, center, radius, clockwise, width } => out.push(Segment::Arc {
                    start: self.pt(start),
                    end: self.pt(end),
                    center: Point { x: self.mm(center[0]), y: self.mm(center[1]) },
                    radius: self.mm(radius),
                    clockwise,
                    width: self.mm(width.into()),
                }),
                _ => {}
            }
        }
        Ok(out)
    }

    fn rectangle(&self, coords: [i32; 4], rotation: u32) -> Vec<Segment> {
        let [x0, y0, x1, y1] = coords.map(|v| self.len(v));
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (s, c) = (f64::from(rotation) / 1000.0).to_radians().sin_cos();
        let corner = |x: f64, y: f64| {
            let (dx, dy) = (x - cx, y - cy);
            Point { x: cx + dx * c - dy * s, y: cy + dx * s + dy * c }
        };
        let p = [corner(x0, y0), corner(x1, y0), corner(x1, y1), corner(x0, y1)];
        (0..4).map(|i| Segment::Line { start: p[i], end: p[(i + 1) % 4], width: 0.0 }).collect()
    }

    fn layer(&self, code: LayerCode) -> Layer {
        let listed = self
            .header
            .layer_lists
            .get(usize::from(code.class))
            .and_then(|&k| self.get(k))
            .and_then(|b| match &b.body {
                Body::LayerList(names) => names.get(usize::from(code.sub)).filter(|n| !n.is_empty()),
                _ => None,
            });
        let subclass = match (listed, subclass_name(code.class, code.sub)) {
            (Some(n), _) => n.clone(),
            (None, Some(n)) => n.into(),
            (None, None) => format!("{:#04x}", code.sub).into(),
        };
        let class = match CLASSES.get(usize::from(code.class)) {
            Some(&n) if !n.is_empty() => n.into(),
            _ => format!("{:#04x}", code.class).into(),
        };
        Layer { class, subclass }
    }

    /// The area of a 0x28, 0x0E or 0x24 block.
    fn shape(&self, key: u32, b: &Block, net: Option<usize>) -> Result<Option<Shape>, AllegroError> {
        Ok(match b.body {
            Body::Rect { layer, coords, rotation } => Some(Shape {
                layer: self.layer(layer),
                net,
                outline: self.rectangle(coords, rotation),
                voids: Vec::new(),
            }),
            Body::Shape { layer, first_void, first, .. } => {
                let mut voids = Vec::new();
                for (void_key, v) in self.walk(first_void, key)? {
                    if let Body::Void { first } = v.body {
                        voids.push(self.segments(first, void_key)?);
                    }
                }
                Some(Shape { layer: self.layer(layer), net, outline: self.segments(first, key)?, voids })
            }
            _ => None,
        })
    }

    /// The net a zone boundary belongs to, found through its table.
    fn boundary_net(&self, b: &Block, nets: &HashMap<u32, usize>) -> Option<usize> {
        let Body::Shape { mut table, .. } = b.body else { return None };
        // Boundaries in module groups go through a group block first.
        for _ in 0..8 {
            match self.get(table)?.body {
                Body::Group { member } => table = member,
                Body::Table { pointers } => {
                    let Body::Pointers(p) = &self.get(pointers)?.body else { return None };
                    return p.iter().find_map(|k| nets.get(k).copied());
                }
                _ => return None,
            }
        }
        None
    }

    fn text(&self, b: &Block, fonts: &[[u32; 2]]) -> Option<Text> {
        let Body::TextWrapper { layer, font, mirrored, graphic, at, rotation } = b.body else {
            return None;
        };
        let Body::TextValue(value) = &self.get(graphic)?.body else { return None };
        let size = usize::from(font)
            .checked_sub(1)
            .and_then(|i| fonts.get(i))
            .map(|&[w, h]| (self.mm(w.into()), self.mm(h.into())));
        Some(Text {
            layer: self.layer(layer),
            value: value.clone(),
            at: self.pt(at),
            rotation: f64::from(rotation) / 1000.0,
            mirrored,
            size,
        })
    }

    fn pad_shape(&self, comp: &RawComp) -> Result<Option<PadShape>, AllegroError> {
        if comp.kind == 0 {
            return Ok(None);
        }
        let mut outline = Vec::new();
        if comp.kind == 0x16
            && let Some(&Body::Shape { first, .. }) = self.get(comp.shape).map(|b| &b.body)
        {
            outline = self.segments(first, comp.shape)?;
        }
        Ok(Some(PadShape {
            kind: pad_kind(comp.kind).map_or_else(|| format!("{:#04x}", comp.kind).into(), Name::from),
            width: self.len(comp.size[0]),
            height: self.len(comp.size[1]),
            offset: self.pt(comp.offset),
            corner: self.len(comp.corner),
            outline,
        }))
    }

    fn padstack(&self, p: &RawPadstack, stack: &[StackLayer]) -> Result<Padstack, AllegroError> {
        let mut layers = Vec::new();
        // Which fixed slots are the mask and paste layers.
        let fixed: &[(usize, &str)] = match self.ver {
            v if v >= Version::V172 => &[
                (14, "SOLDERMASK_TOP"),
                (15, "SOLDERMASK_BOTTOM"),
                (16, "PASTEMASK_TOP"),
                (17, "PASTEMASK_BOTTOM"),
            ],
            Version::V165 | Version::V166 => &[(1, "SOLDERMASK_TOP"), (6, "PASTEMASK_TOP")],
            _ => &[(0, "SOLDERMASK_TOP"), (5, "PASTEMASK_TOP")],
        };
        for &(slot, name) in fixed {
            if let Some(comp) = p.comps.get(slot)
                && let Some(pad) = self.pad_shape(comp)?
            {
                layers.push(PadstackLayer { layer: name.into(), pad: Some(pad), antipad: None, thermal: None });
            }
        }
        let copper = p.comps.get(p.fixed..).unwrap_or_default().chunks_exact(p.per_layer);
        for (i, group) in copper.enumerate() {
            let (antipad, thermal, pad) =
                (self.pad_shape(&group[0])?, self.pad_shape(&group[1])?, self.pad_shape(&group[2])?);
            if antipad.is_none() && thermal.is_none() && pad.is_none() {
                continue;
            }
            let layer = stack.get(i).map_or_else(|| format!("L{}", i + 1).into(), |l| l.name.clone());
            layers.push(PadstackLayer { layer, pad, antipad, thermal });
        }
        Ok(Padstack {
            name: self.string(p.name),
            drill: self.mm(p.drill.into()),
            slot: (self.mm(p.slot[0].into()), self.mm(p.slot[1].into())),
            plated: Some(p.plated),
            layers,
        })
    }

    fn field(&self, head: u32, owner: u32, code: u16) -> Result<Option<&FieldValue>, AllegroError> {
        Ok(self.walk(head, owner)?.into_iter().find_map(|(_, b)| match &b.body {
            Body::Field { code: c, value } if *c == code => Some(value),
            _ => None,
        }))
    }

    /// The key of the symbol or definition at the end of the chain that starts at `key`, or 0.
    /// `owners` remembers the answers, so that each block is followed once.
    fn owner(&self, key: u32, owners: &mut HashMap<u32, u32>) -> u32 {
        let mut path = Vec::new();
        let mut at = key;
        let owner = loop {
            if let Some(&o) = owners.get(&at) {
                break o;
            }
            let Some(b) = self.get(at) else { break 0 };
            let next = match b.body {
                Body::Instance(_) | Body::Footprint { .. } => break at,
                Body::TextWrapper { .. } => b.next,
                Body::PlacedPad { next_in_footprint, .. } => next_in_footprint,
                _ => break 0,
            };
            // Marked before moving on, so that a loop ends on its own mark.
            owners.insert(at, 0);
            path.push(at);
            at = next;
        };
        for k in path {
            owners.insert(k, owner);
        }
        owner
    }

    fn assemble(&self, format: SourceFormat) -> Result<AllegroBoard, AllegroError> {
        let h = &self.header;
        let mut out = AllegroBoard::empty(format);
        for b in &self.blocks {
            *out.block_counts.entry(b.kind).or_insert(0) += 1;
        }

        // Stack: the subclasses of ETCH, class 6.
        if let Some(Body::LayerList(names)) = self.get(h.layer_lists[6]).map(|b| &b.body) {
            out.stack = names
                .iter()
                .map(|n| StackLayer { name: n.clone(), conductor: true, thickness: None, material: None })
                .collect();
        }

        let mut fonts: Vec<[u32; 2]> = Vec::new();
        let mut set_names: &[Name] = &[];
        for (_, b) in self.top(h.tables)? {
            match &b.body {
                Body::Fonts(f) => fonts.extend_from_slice(f),
                Body::Names(n) if set_names.is_empty() => set_names = n,
                _ => {}
            }
        }

        let mut padstack_of = HashMap::new();
        for (key, b) in self.top(h.padstacks)? {
            if let Body::Padstack(p) = &b.body {
                padstack_of.insert(key, out.padstacks.len());
                out.padstacks.push(self.padstack(p, &out.stack)?);
            }
        }

        // Constraint sets, and the names nets use to refer to them.
        let mut set_of = HashMap::new();
        // Sets can share a field: its name is copied once, however long it is.
        let mut field_names: HashMap<u32, Option<Name>> = HashMap::new();
        for (_, b) in self.top(h.constraints)? {
            let Body::Constraint { name, field, layers } = &b.body else { continue };
            let mut set = self.strings.get(name).filter(|s| !s.is_empty()).cloned();
            if set.is_none() {
                // A schematic cross-reference ending `:\NAME\`.
                set = field_names
                    .entry(*field)
                    .or_insert_with(|| match &self.get(*field)?.body {
                        Body::Field { value: FieldValue::Str(s), .. } => {
                            s.rsplit_once(":\\").map(|(_, n)| n.trim_end_matches('\\').into())
                        }
                        _ => None,
                    })
                    .clone();
            }
            if set.is_none() && self.ver < Version::V172 && name >> 24 == 0x03 {
                set = set_names.get((name & 0x00FF_FFFF) as usize).cloned();
            }
            let set = set.unwrap_or_else(|| format!("CS_{}", out.constraint_sets.len()).into());
            set_of.insert(*name, set.clone());
            let new = self.ver >= Version::V172;
            out.constraint_sets.push(ConstraintSet {
                name: set,
                layers: layers
                    .iter()
                    .map(|f| ConstraintValues {
                        line_width: self.len(f[usize::from(new)]),
                        spacing: self.len(f[if new { 2 } else { 1 }]),
                        clearance: self.len(f[if new { 4 } else { 1 }]),
                        diff_pair_gap: self.len(f[7]),
                        neck_width: self.len(f[8]),
                        neck_gap: self.len(f[9]),
                    })
                    .collect(),
            });
        }
        let set_name = |v: Option<&FieldValue>| match v {
            Some(FieldValue::Word(k)) => set_of.get(k).cloned(),
            Some(FieldValue::Str(s)) => Some(s.clone()),
            _ => None,
        };

        // Nets, and their keys and assignments' keys.
        let mut net_of = HashMap::new();
        let mut net_blocks = Vec::new();
        for (key, b) in self.top(h.nets)? {
            let Body::Net { name, assignment, fields } = b.body else { continue };
            let min_line_width = match self.field(fields, key, 0x55)? {
                Some(&FieldValue::Word(w)) => Some(self.mm(w.into())),
                _ => None,
            };
            net_of.insert(key, out.nets.len());
            net_blocks.push((out.nets.len(), key, assignment));
            out.nets.push(Net {
                name: self.string(name),
                physical_set: set_name(self.field(fields, key, 0x1a0)?),
                spacing_set: set_name(self.field(fields, key, 0x1a1)?),
                min_line_width,
            });
        }
        let net_at = |assignment: u32| match self.get(assignment).map(|b| &b.body) {
            Some(Body::Assignment { net, .. }) => net_of.get(net).copied(),
            _ => None,
        };

        // What each net connects: clines, vias and filled shapes.
        let mut seen_shapes = HashSet::new();
        for &(net, key, assignment) in &net_blocks {
            for (assign_key, a) in self.walk(assignment, key)? {
                let Body::Assignment { item, .. } = a.body else { continue };
                for (item_key, b) in self.walk(item, assign_key)? {
                    match b.body {
                        Body::Track { layer, first } => out.clines.push(Cline {
                            net: Some(net),
                            layer: self.layer(layer),
                            segments: self.segments(first, item_key)?,
                        }),
                        Body::Via { at, padstack } => out.vias.push(Via {
                            net: Some(net),
                            padstack: padstack_of.get(&padstack).copied(),
                            at: self.pt(at),
                        }),
                        Body::Shape { .. } if seen_shapes.insert(item_key) => {
                            out.shapes.extend(self.shape(item_key, b, Some(net))?);
                        }
                        _ => {}
                    }
                }
            }
        }

        // Board shapes and line work.
        for list in [h.rects_shapes, h.shapes] {
            for (key, b) in self.top(list)? {
                if seen_shapes.insert(key) {
                    let net = self.boundary_net(b, &net_of);
                    out.shapes.extend(self.shape(key, b, net)?);
                }
            }
        }
        for (key, b) in self.top(h.graphics)? {
            if let Body::Graphic { layer, first } = b.body {
                out.graphics.push(Graphic { layer: self.layer(layer), segments: self.segments(first, key)? });
            }
        }

        // Symbols, under their definitions.
        let mut symbol_texts = HashSet::new();
        let mut symbol_of = HashMap::new();
        let mut definition_of = HashMap::new();
        for (def_key, def) in self.top(h.footprints)? {
            let Body::Footprint { name, first_instance } = def.body else { continue };
            let name = self.string(name);
            definition_of.insert(def_key, out.symbol_definitions.len());
            out.symbol_definitions.push(SymbolDefinition { name: name.clone(), texts: Vec::new() });
            for (key, b) in self.walk(first_instance, def_key)? {
                let Body::Instance(inst) = &b.body else { continue };
                let refdes = match self.get(inst.component).map(|b| &b.body) {
                    Some(&Body::ComponentInstance { refdes }) => self.string(refdes),
                    _ => "".into(),
                };
                let mut symbol = Symbol {
                    name: name.clone(),
                    refdes,
                    at: self.pt(inst.at),
                    rotation: f64::from(inst.rotation) / 1000.0,
                    mirrored: inst.mirrored,
                    pins_on_board: false,
                    pins: Vec::new(),
                    graphics: Vec::new(),
                    shapes: Vec::new(),
                    texts: Vec::new(),
                };
                for (_, p) in self.walk(inst.pad, key)? {
                    let Body::PlacedPad { assignment, pad, .. } = p.body else { continue };
                    let Some(&Body::Pad { name, at, padstack, rotation }) = self.get(pad).map(|b| &b.body)
                    else {
                        continue;
                    };
                    symbol.pins.push(Pin {
                        number: self.string(name),
                        padstack: padstack_of.get(&padstack).copied(),
                        net: net_at(assignment),
                        at: self.pt(at),
                        rotation: f64::from(rotation) / 1000.0,
                    });
                }
                for head in [inst.graphic, inst.assembly, inst.areas, inst.text] {
                    for (item_key, item) in self.walk(head, key)? {
                        match item.body {
                            Body::Graphic { layer, first } => symbol.graphics.push(Graphic {
                                layer: self.layer(layer),
                                segments: self.segments(first, item_key)?,
                            }),
                            Body::TextWrapper { .. } => {
                                symbol_texts.insert(item_key);
                                symbol.texts.extend(self.text(item, &fonts));
                            }
                            _ => {
                                seen_shapes.insert(item_key);
                                symbol.shapes.extend(self.shape(item_key, item, None)?);
                            }
                        }
                    }
                }
                symbol_of.insert(key, out.symbols.len());
                out.symbols.push(symbol);
            }
        }

        // Board text is on no list of its own: it is what is left after the text of symbols. The
        // chain of a pin number, or of a definition's text, ends at its symbol or definition.
        let mut free: BTreeMap<usize, u32> = BTreeMap::new();
        for (&key, &i) in &self.keys {
            if matches!(self.blocks[i].body, Body::TextWrapper { .. }) && !symbol_texts.contains(&key) {
                free.insert(i, key);
            }
        }
        let mut owners = HashMap::new();
        for (&i, &key) in &free {
            let Some(text) = self.text(&self.blocks[i], &fonts) else { continue };
            let owner = self.owner(key, &mut owners);
            if let Some(&s) = symbol_of.get(&owner) {
                out.symbols[s].texts.push(text);
            } else if let Some(&d) = definition_of.get(&owner) {
                out.symbol_definitions[d].texts.push(text);
            } else {
                out.texts.push(text);
            }
        }
        Ok(out)
    }
}

fn is_instance(b: &Block) -> bool {
    matches!(b.body, Body::Instance(_))
}

const CLASSES: [&str; 23] = [
    "",
    "BOARD GEOMETRY",
    "COMPONENT VALUE",
    "DEVICE TYPE",
    "DRAWING FORMAT",
    "DRC ERROR",
    "ETCH",
    "MANUFACTURING",
    "ANALYSIS",
    "PACKAGE GEOMETRY",
    "PACKAGE KEEPIN",
    "PACKAGE KEEPOUT",
    "PIN",
    "REF DES",
    "ROUTE KEEPIN",
    "ROUTE KEEPOUT",
    "TOLERANCE",
    "USER PART NUMBER",
    "VIA CLASS",
    "VIA KEEPOUT",
    "ANTI ETCH",
    "BOUNDARY",
    "CONSTRAINT REGION",
];

/// The names of the reserved subclass codes; other codes index the class's layer list.
fn subclass_name(class: u8, sub: u8) -> Option<&'static str> {
    Some(match (class, sub) {
        (0x01, 0xEA) => "OUTLINE",
        (0x01, 0xEB) => "CONSTRAINT_AREA",
        (0x01, 0xED) => "SOLDERMASK_BOTTOM",
        (0x01, 0xEE) => "SOLDERMASK_TOP",
        (0x01, 0xEF) => "ASSEMBLY_DETAIL",
        (0x01, 0xF0) => "SILKSCREEN_BOTTOM",
        (0x01, 0xF1) => "SILKSCREEN_TOP",
        (0x01, 0xF9) => "DIMENSION",
        (0x01, 0xFD) => "DESIGN_OUTLINE",
        (0x04, 0xFD) => "OUTLINE",
        (0x02 | 0x03 | 0x0D | 0x10 | 0x11, 0xF8) => "DISPLAY_BOTTOM",
        (0x02 | 0x03 | 0x0D | 0x10 | 0x11, 0xF9) => "DISPLAY_TOP",
        (0x02 | 0x03 | 0x0D | 0x10 | 0x11, 0xFA) => "SILKSCREEN_BOTTOM",
        (0x02 | 0x03 | 0x0D | 0x10 | 0x11, 0xFB) => "SILKSCREEN_TOP",
        (0x02 | 0x03 | 0x0D | 0x10 | 0x11, 0xFC) => "ASSEMBLY_BOTTOM",
        (0x02 | 0x03 | 0x0D | 0x10 | 0x11, 0xFD) => "ASSEMBLY_TOP",
        (0x07, 0xF3) => "AUTOSILK_BOTTOM",
        (0x07, 0xF4) => "AUTOSILK_TOP",
        (0x09, 0xEC) => "PASTEMASK_BOTTOM",
        (0x09, 0xED) => "PASTEMASK_TOP",
        (0x09, 0xEE) => "DFA_BOUND_BOTTOM",
        (0x09, 0xEF) => "DFA_BOUND_TOP",
        (0x09, 0xF3) => "SOLDERMASK_BOTTOM",
        (0x09, 0xF4) => "SOLDERMASK_TOP",
        (0x09, 0xF5) => "BODY_CENTER",
        (0x09, 0xF6) => "SILKSCREEN_BOTTOM",
        (0x09, 0xF7) => "SILKSCREEN_TOP",
        (0x09, 0xF9) => "PIN_NUMBER",
        (0x09, 0xFA) => "PLACE_BOUND_BOTTOM",
        (0x09, 0xFB) => "PLACE_BOUND_TOP",
        (0x09, 0xFC) => "ASSEMBLY_BOTTOM",
        (0x09, 0xFD) => "ASSEMBLY_TOP",
        (0x0B | 0x0F | 0x13, 0xFB) => "BOTTOM",
        (0x0B | 0x0F | 0x13, 0xFC) => "TOP",
        (0x0A | 0x0B | 0x0E | 0x0F | 0x13 | 0x16, 0xFD) => "ALL",
        _ => return None,
    })
}

fn pad_kind(kind: u8) -> Option<&'static str> {
    Some(match kind {
        0x02 => "CIRCLE",
        0x03 => "OCTAGON",
        0x04 => "CROSS",
        0x05 => "SQUARE",
        0x06 => "RECTANGLE",
        0x07 => "DIAMOND",
        0x0A => "PENTAGON",
        0x0B => "OBLONG_X",
        0x0C => "OBLONG_Y",
        0x0F => "HEXAGON_X",
        0x10 => "HEXAGON_Y",
        0x12 => "TRIANGLE",
        0x16 => "SHAPE",
        0x17 => "FLASH",
        0x19 => "DONUT",
        0x1B => "ROUNDED_RECTANGLE",
        0x1C => "CHAMFERED_RECTANGLE",
        0x1E => "POLYGON",
        _ => return None,
    })
}
