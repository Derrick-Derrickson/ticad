//! Read-only footprint library over Allegro package symbols in their ASCII export form
//! (REQ_LIB_082, ARCH_LIB_007).
//!
//! The binary Allegro symbol files (`.dra` drawings and `.psm` package symbols) are not read.
//! The tool that wrote them is the only one that decodes them, so the library lists each such
//! file with an entry [`EntryStatus::NeedsExport`] whose message names the export needed, and
//! `load` of that entry gives the same message as an error. In Allegro, open the symbol and
//! run the `extracta` tool with a view of the symbol's pins and graphics to write the ASCII form
//! this reader takes, then add that file to the library table.
//!
//! # The format as read
//!
//! A bang-delimited extract file. A line `A!COLUMN!COLUMN!...!` names the columns of a view and
//! every line `S!value!value!...!` (or `J!...`) after it is one row of that view. Two views are
//! read, told apart by their columns:
//!
//! * Pins, with `SYM_NAME`, `PIN_NUMBER`, `PIN_X` and `PIN_Y`, and optionally `PAD_SHAPE_NAME`
//!   (`CIRCLE`, `SQUARE`, `RECTANGLE`, `OBLONG`, `OCTAGON`), `PAD_WIDTH`, `PAD_HEIGHT`,
//!   `PAD_ROTATION`, `DRILL_SIZE` (0 or empty for a surface-mount pad), `DRILL_PLATING`
//!   (`NON_PLATED` for an unplated hole) and `PAD_LAYER` (`TOP` or `BOTTOM`).
//! * Graphics, with `SYM_NAME`, `CLASS`, `SUBCLASS`, `GRAPHIC_DATA_NAME` and
//!   `GRAPHIC_DATA_1` to `GRAPHIC_DATA_10`. `LINE` holds `x1 y1 x2 y2 width`; `RECTANGLE`
//!   holds `x1 y1 x2 y2 width`; `CIRCLE` holds `x y radius width`; `ARC` holds
//!   `xs ys xe ye xc yc radius direction width` with `CW` or `CCW`; `TEXT` holds
//!   `x y rotation height string`. Other graphics (shapes, for one) are dropped and logged.
//!
//! The optional column `DRAWING_UNITS` (`MILS`, `INCH`, `MM`, `MICRONS`, `CENTIMETERS`) gives the
//! unit of the row's lengths; mils when absent. Y is up in Allegro and down in the model.
//! Classes and subclasses map to footprint layers: `SILKSCREEN_TOP` and `_BOTTOM`,
//! `ASSEMBLY_TOP` and `_BOTTOM`, `PLACE_BOUND_TOP` and `_BOTTOM` (courtyard),
//! `SOLDERMASK_*`, `PASTEMASK_*`, and `ETCH/TOP` and `ETCH/BOTTOM`. Text of the class
//! `REF DES` is the reference and of `COMPONENT VALUE` the value.
//!
//! The column layouts above follow Cadence's description of the extract views. No extract file
//! written by Allegro was available when the reader was written, so they, the arc columns in
//! particular, are as documented and not checked against a real file. A real board extract
//! disagrees with them on arcs, circles and `J!` lines: see [`crate::import::allegro`], whose
//! reader is separate from this one (issue #822). A directory library leaves
//! out the binary padstack (`.pad`) and board (`.brd`) files: they are not symbols.
//!
//! The library path is one file, or a directory whose files are read together.
//!
//! Input that does not parse is an error and never a panic.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use ticad_lib::{LibError, Library};
use ticad_model::Footprint;

use crate::lib_eagle::{at, n, q, text_head};
use crate::lib_pads::{MAX_FILE_BYTES, decode_text, num};
use crate::loss::{LossLog, SourceLocation};

fn parse_err(msg: impl std::fmt::Display) -> LibError {
    LibError::Parse(msg.to_string())
}

/// The most columns a view may name.
const MAX_COLUMNS: usize = 256;

/// Whether an entry of the library can be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryStatus {
    /// Read from an ASCII export.
    Readable,
    /// A binary Allegro file: it is listed, and the message says what to export.
    NeedsExport(String),
}

/// A listed symbol and whether it can be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllegroEntry {
    pub name: String,
    pub status: EntryStatus,
}

/// A pin of a symbol, in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct AllegroPin {
    pub number: String,
    pub x: f64,
    pub y: f64,
    pub shape: String,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
    pub drill: f64,
    pub plated: bool,
    pub bottom: bool,
    pub line: usize,
}

/// A graphic of a symbol, in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct AllegroGraphic {
    pub class: String,
    pub subclass: String,
    /// `LINE`, `ARC`, `TEXT`, ...
    pub kind: String,
    /// The ten `GRAPHIC_DATA_n` columns as written, in the unit of the row.
    pub data: Vec<String>,
    /// Millimetres in a unit of the row.
    pub mm_per_unit: f64,
    pub line: usize,
}

/// One symbol of an ASCII export.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AllegroSymbol {
    pub name: String,
    pub pins: Vec<AllegroPin>,
    pub graphics: Vec<AllegroGraphic>,
    /// 1-based line of the first row of the symbol.
    pub line: usize,
}

fn units_factor(name: &str, line: usize) -> Result<f64, LibError> {
    Ok(match name.trim().to_ascii_uppercase().as_str() {
        "" | "MILS" | "MIL" => 0.0254,
        "INCH" | "INCHES" => 25.4,
        "MM" | "MILLIMETER" | "MILLIMETERS" => 1.0,
        "MICRONS" | "MICRON" | "UM" => 0.001,
        "CENTIMETERS" | "CENTIMETER" | "CM" => 10.0,
        other => return Err(parse_err(format!("line {line}: unknown DRAWING_UNITS \"{other}\""))),
    })
}

/// Split `S!a!b!c!` into its fields after the record letter.
fn fields(line: &str) -> Vec<&str> {
    let body = &line[2..];
    let body = body.strip_suffix('!').unwrap_or(body);
    body.split('!').map(str::trim).collect()
}

struct Row<'a> {
    cols: &'a [String],
    vals: Vec<&'a str>,
}

impl Row<'_> {
    fn get(&self, col: &str) -> &str {
        self.cols.iter().position(|c| c == col).and_then(|i| self.vals.get(i)).copied().unwrap_or("")
    }

    fn number(&self, col: &str, line: usize, default: Option<f64>) -> Result<f64, LibError> {
        let v = self.get(col);
        if v.is_empty() {
            return default.ok_or_else(|| parse_err(format!("line {line}: row has no {col}")));
        }
        num(v, line).map_err(|_| parse_err(format!("line {line}: {col} \"{v}\" is not a number")))
    }
}

/// Parse an Allegro ASCII export into its symbols. Malformed input is an error and never a panic.
pub fn parse_export(src: &str) -> Result<BTreeMap<String, AllegroSymbol>, LibError> {
    if src.contains('\0') {
        return Err(parse_err("binary data in an ASCII export; export the symbol with extracta first"));
    }
    let mut symbols: BTreeMap<String, AllegroSymbol> = BTreeMap::new();
    let mut cols: Option<Vec<String>> = None;
    let mut any_header = false;
    for (idx, raw) in src.lines().enumerate() {
        let ln = idx + 1;
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with("//") {
            continue;
        }
        if l.starts_with("A!") {
            let names: Vec<String> = fields(l).iter().map(|c| c.to_ascii_uppercase()).collect();
            if names.len() > MAX_COLUMNS {
                return Err(parse_err(format!("line {ln}: view names {} columns (at most {MAX_COLUMNS})", names.len())));
            }
            cols = Some(names);
            any_header = true;
            continue;
        }
        if !(l.starts_with("S!") || l.starts_with("J!")) {
            return Err(parse_err(format!("line {ln}: not an extract record (expected A!, S! or J!)")));
        }
        let Some(cols) = cols.as_ref() else {
            return Err(parse_err(format!("line {ln}: data row before any A! column header")));
        };
        let mut vals = fields(l);
        // Empty fields at the end of a row, past the last column, are padding.
        while vals.len() > cols.len() && vals.last().is_some_and(|v| v.is_empty()) {
            vals.pop();
        }
        if vals.len() > cols.len() {
            return Err(parse_err(format!("line {ln}: row has {} fields, its header names {}", vals.len(), cols.len())));
        }
        let row = Row { cols, vals };
        let is_pin = cols.iter().any(|c| c == "PIN_NUMBER");
        let is_graphic = cols.iter().any(|c| c == "GRAPHIC_DATA_NAME");
        if !is_pin && !is_graphic {
            continue;
        }
        let name = row.get("SYM_NAME");
        if name.is_empty() {
            return Err(parse_err(format!("line {ln}: row has no SYM_NAME")));
        }
        let f = units_factor(row.get("DRAWING_UNITS"), ln)?;
        let sym = symbols.entry(name.to_owned()).or_insert_with(|| AllegroSymbol { name: name.to_owned(), line: ln, ..Default::default() });
        if is_pin {
            let width = row.number("PAD_WIDTH", ln, Some(0.0))? * f;
            let height = match row.get("PAD_HEIGHT") {
                "" => width,
                _ => row.number("PAD_HEIGHT", ln, None)? * f,
            };
            sym.pins.push(AllegroPin {
                number: row.get("PIN_NUMBER").to_owned(),
                x: row.number("PIN_X", ln, None)? * f,
                y: row.number("PIN_Y", ln, None)? * f,
                shape: match row.get("PAD_SHAPE_NAME") {
                    "" => "CIRCLE".to_owned(),
                    s => s.to_ascii_uppercase(),
                },
                width,
                height,
                rotation: row.number("PAD_ROTATION", ln, Some(0.0))?,
                drill: row.number("DRILL_SIZE", ln, Some(0.0))? * f,
                plated: !row.get("DRILL_PLATING").to_ascii_uppercase().starts_with("NON"),
                bottom: row.get("PAD_LAYER").eq_ignore_ascii_case("BOTTOM"),
                line: ln,
            });
        } else {
            let mut data = Vec::new();
            for k in 1..=10 {
                data.push(row.get(&format!("GRAPHIC_DATA_{k}")).to_owned());
            }
            sym.graphics.push(AllegroGraphic {
                class: row.get("CLASS").to_ascii_uppercase(),
                subclass: row.get("SUBCLASS").to_ascii_uppercase(),
                kind: row.get("GRAPHIC_DATA_NAME").to_ascii_uppercase(),
                data,
                mm_per_unit: f,
                line: ln,
            });
        }
    }
    if !any_header {
        return Err(parse_err("not an Allegro ASCII export (no A! column header line)"));
    }
    if symbols.is_empty() {
        return Err(parse_err("the export holds no symbol (no pin or graphic rows)"));
    }
    Ok(symbols)
}

// ---------------------------------------------------------------------------------------------
// Footprint
// ---------------------------------------------------------------------------------------------

fn kicad_layer(class: &str, subclass: &str) -> Option<&'static str> {
    if class == "ETCH" {
        return match subclass {
            "TOP" => Some("F.Cu"),
            "BOTTOM" => Some("B.Cu"),
            _ => None,
        };
    }
    Some(match subclass {
        "SILKSCREEN_TOP" => "F.SilkS",
        "SILKSCREEN_BOTTOM" => "B.SilkS",
        "ASSEMBLY_TOP" => "F.Fab",
        "ASSEMBLY_BOTTOM" => "B.Fab",
        "PLACE_BOUND_TOP" => "F.CrtYd",
        "PLACE_BOUND_BOTTOM" => "B.CrtYd",
        "SOLDERMASK_TOP" => "F.Mask",
        "SOLDERMASK_BOTTOM" => "B.Mask",
        "PASTEMASK_TOP" => "F.Paste",
        "PASTEMASK_BOTTOM" => "B.Paste",
        _ => return None,
    })
}

struct Ctx<'a> {
    file: &'a str,
    symbol: &'a str,
    log: LossLog,
}

impl Ctx<'_> {
    fn loc(&self, line: usize, tag: &str) -> SourceLocation {
        SourceLocation::at(self.file, line).with_item_path(format!("{}/{tag}", self.symbol))
    }
}

/// Build the `.kicad_mod` text of one symbol, and the log of what it could not hold.
pub fn symbol_to_kicad_mod(s: &AllegroSymbol, file: &str) -> (String, LossLog) {
    let mut c = Ctx { file, symbol: &s.name, log: LossLog::new() };
    let (mut fields, mut body) = (String::new(), String::new());
    let mut has_smd = false;
    let mut has_thru = false;
    let mut reference_done = false;
    let mut value_done = false;

    for g in &s.graphics {
        let kind = g.kind.as_str();
        let tag = kind.to_ascii_lowercase();
        let Some(kl) = kicad_layer(&g.class, &g.subclass) else {
            let loc = c.loc(g.line, &tag);
            c.log.drop_object(tag, loc, format!("class {} subclass {} has no footprint layer", g.class, g.subclass));
            continue;
        };
        let f = g.mm_per_unit;
        // The numeric value of data column `k` (1-based) in millimetres, if it is one.
        let v = |k: usize| -> Option<f64> { g.data[k - 1].parse::<f64>().ok().filter(|x| x.is_finite() && x.abs() < 1e9) };
        let l = |k: usize| v(k).map(|x| x * f);
        let stroke = |k: usize| format!("(stroke (width {}) (type solid))", n(l(k).unwrap_or(0.0).max(0.0)));
        match kind {
            "LINE" | "RECTANGLE" => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (l(1), l(2), l(3), l(4)) else {
                    let loc = c.loc(g.line, &tag);
                    c.log.drop_object(tag, loc, "end points are not numbers");
                    continue;
                };
                if kind == "LINE" {
                    let _ = writeln!(
                        body,
                        "\t(fp_line (start {}) (end {}) {} (layer {}))",
                        at(x1, y1),
                        at(x2, y2),
                        stroke(5),
                        q(kl)
                    );
                } else {
                    let _ = writeln!(
                        body,
                        "\t(fp_rect (start {}) (end {}) {} (fill none) (layer {}))",
                        at(x1, y1),
                        at(x2, y2),
                        stroke(5),
                        q(kl)
                    );
                }
            }
            "CIRCLE" => {
                let (Some(x), Some(y), Some(r)) = (l(1), l(2), l(3)) else {
                    let loc = c.loc(g.line, &tag);
                    c.log.drop_object(tag, loc, "centre or radius is not a number");
                    continue;
                };
                let _ = writeln!(
                    body,
                    "\t(fp_circle (center {}) (end {}) {} (fill none) (layer {}))",
                    at(x, y),
                    at(x + r, y),
                    stroke(4),
                    q(kl)
                );
            }
            "ARC" => {
                let (Some(xs), Some(ys), Some(xe), Some(ye), Some(xc), Some(yc)) = (l(1), l(2), l(3), l(4), l(5), l(6)) else {
                    let loc = c.loc(g.line, &tag);
                    c.log.drop_object(tag, loc, "arc points are not numbers");
                    continue;
                };
                let cw = g.data[7].eq_ignore_ascii_case("CW") || g.data[7].eq_ignore_ascii_case("CLOCKWISE");
                let a_s = (ys - yc).atan2(xs - xc).to_degrees();
                let a_e = (ye - yc).atan2(xe - xc).to_degrees();
                let mut sweep = if cw { (a_s - a_e).rem_euclid(360.0) } else { (a_e - a_s).rem_euclid(360.0) };
                if sweep < 1e-9 {
                    sweep = 360.0;
                }
                let r = (xs - xc).hypot(ys - yc);
                let half = if cw { -sweep / 2.0 } else { sweep / 2.0 };
                let a_m = (a_s + half).to_radians();
                let _ = writeln!(
                    body,
                    "\t(fp_arc (start {}) (mid {}) (end {}) {} (layer {}))",
                    at(xs, ys),
                    at(xc + r * a_m.cos(), yc + r * a_m.sin()),
                    at(xe, ye),
                    stroke(9),
                    q(kl)
                );
            }
            "TEXT" => {
                let (Some(x), Some(y)) = (l(1), l(2)) else {
                    let loc = c.loc(g.line, &tag);
                    c.log.drop_object(tag, loc, "text position is not a number");
                    continue;
                };
                let rot = v(3).unwrap_or(0.0);
                let size = l(4).filter(|h| *h > 0.0).unwrap_or(1.0);
                let rot_s = if rot.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(rot)) };
                let mirror = if kl.starts_with("B.") { " (justify mirror)" } else { "" };
                let (tkind, content) = match g.class.as_str() {
                    "REF DES" if !reference_done => {
                        reference_done = true;
                        ("reference", "REF**".to_owned())
                    }
                    "COMPONENT VALUE" if !value_done => {
                        value_done = true;
                        ("value", s.name.clone())
                    }
                    "REF DES" => ("user", "${REFERENCE}".to_owned()),
                    "COMPONENT VALUE" => ("user", "${VALUE}".to_owned()),
                    _ => ("user", g.data[4].clone()),
                };
                // The fields go ahead of the drawing, where the native writer puts them.
                let sink = if tkind == "user" { &mut body } else { &mut fields };
                let _ = writeln!(
                    sink,
                    "\t{} (at {}{rot_s}) (layer {}) (effects (font (size {} {}) (thickness {})){mirror}))",
                    text_head(tkind, &content),
                    at(x, y),
                    q(kl),
                    n(size),
                    n(size),
                    n(size * 0.15)
                );
            }
            other => {
                let loc = c.loc(g.line, &tag);
                c.log.drop_object(tag, loc, format!("graphic {other} has no counterpart in a footprint"));
            }
        }
    }

    for p in &s.pins {
        if p.width <= 0.0 || p.height <= 0.0 {
            let loc = c.loc(p.line, "pad");
            c.log.drop_object("pad", loc, format!("pin {} has no pad size", p.number));
            continue;
        }
        let mut note: Option<String> = None;
        let (shape, extra) = match p.shape.as_str() {
            "CIRCLE" | "ROUND" => ("circle", String::new()),
            "SQUARE" | "RECTANGLE" | "RECT" => ("rect", String::new()),
            "OBLONG" | "OVAL" => ("oval", String::new()),
            "OCTAGON" => (
                "chamfered_rect",
                " (chamfer_ratio 0.292893) (chamfer top_left top_right bottom_left bottom_right)".to_owned(),
            ),
            other => {
                note = Some(format!("pad shape {other} drawn as a rectangle of its bounding size"));
                ("rect", String::new())
            }
        };
        if let Some(note) = note {
            let loc = c.loc(p.line, "pad");
            c.log.approx_object("pad", loc, note);
        }
        let (w, h) = if shape == "circle" { (p.width, p.width) } else { (p.width, p.height) };
        let ang = if p.rotation.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(p.rotation)) };
        if p.drill > 0.0 {
            has_thru = true;
            let kind = if p.plated { "thru_hole" } else { "np_thru_hole" };
            let _ = writeln!(
                body,
                "\t(pad {} {kind} {shape} (at {}{ang}) (size {} {}) (drill {}) (layers \"*.Cu\" \"*.Mask\"){extra})",
                q(&p.number),
                at(p.x, p.y),
                n(w),
                n(h),
                n(p.drill)
            );
        } else {
            has_smd = true;
            let side = if p.bottom { "B" } else { "F" };
            let _ = writeln!(
                body,
                "\t(pad {} smd {shape} (at {}{ang}) (size {} {}) (layers \"{side}.Cu\" \"{side}.Mask\" \"{side}.Paste\"){extra})",
                q(&p.number),
                at(p.x, p.y),
                n(w),
                n(h)
            );
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "(footprint {}", q(&s.name));
    let _ = writeln!(out, "\t(version 20241229)");
    let _ = writeln!(out, "\t(generator \"ticad-allegro\")");
    let _ = writeln!(out, "\t(layer \"F.Cu\")");
    if has_thru {
        let _ = writeln!(out, "\t(attr through_hole)");
    } else if has_smd {
        let _ = writeln!(out, "\t(attr smd)");
    }
    if !reference_done {
        let _ = writeln!(out, "\t(property \"Reference\" \"REF**\" (at 0 0) (layer \"F.SilkS\") (hide yes) (effects (font (size 1 1) (thickness 0.15))))");
    }
    out.push_str(&fields);
    out.push_str(&body);
    out.push_str(")\n");
    (out, c.log)
}

// ---------------------------------------------------------------------------------------------
// The library
// ---------------------------------------------------------------------------------------------

/// The message of a binary symbol file: what it is and the export that makes it readable.
fn needs_export_message(file: &Path) -> String {
    let name = file.file_name().and_then(|f| f.to_str()).unwrap_or("symbol");
    format!(
        "{name} is a binary Allegro symbol file, which only Allegro can decode. In Allegro open the symbol and run the \
         extracta tool (Tools > Extract) with a view of the symbol's pins and graphics to write it as ASCII, then add the \
         exported file to the library table (format allegro)"
    )
}

/// Whether the file name is one of Allegro's binary symbol types. Padstacks (`.pad`) and boards
/// (`.brd`) are binary too but are not symbols: a directory library leaves them out, and a pad
/// shape is read from the pins of a symbol export.
fn has_binary_extension(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("dra" | "psm"))
}

#[derive(Clone, PartialEq)]
struct Signature(Vec<(PathBuf, Option<SystemTime>, u64)>);

struct Data {
    symbols: BTreeMap<String, AllegroSymbol>,
    binary: BTreeMap<String, String>,
    /// The file each symbol came from, by name.
    files: BTreeMap<String, String>,
}

struct Cached {
    sig: Signature,
    data: Arc<Data>,
}

/// A read-only footprint library over Allegro ASCII exports, read in place. Binary `.dra` and
/// `.psm` files are listed with an entry status that names the export needed.
pub struct AllegroLibrary {
    path: PathBuf,
    cache: Mutex<Option<Cached>>,
}

impl AllegroLibrary {
    /// Library over the file or directory at `path`. Nothing is read until the first call.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), cache: Mutex::new(None) }
    }

    /// Library for a library table entry of type `allegro` (compared without regard to case) with
    /// the resolved `uri`. Another type is an error: the caller picks the reader by type.
    pub fn from_table_entry(format: &str, uri: impl Into<PathBuf>) -> Result<Self, LibError> {
        if format.eq_ignore_ascii_case("allegro") {
            Ok(Self::open(uri))
        } else {
            Err(LibError::InvalidId(format!("library format \"{format}\" is not allegro")))
        }
    }

    /// Path of the file or directory.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn sources(&self) -> Result<(Vec<PathBuf>, Signature), LibError> {
        let read = |e| LibError::Io(e).in_file(&self.path);
        let meta = std::fs::metadata(&self.path).map_err(read)?;
        let mut files = Vec::new();
        if meta.is_dir() {
            for e in std::fs::read_dir(&self.path).map_err(read)? {
                let p = e.map_err(read)?.path();
                if p.is_file() {
                    files.push(p);
                }
            }
            files.sort();
        } else {
            files.push(self.path.clone());
        }
        let mut sig = Vec::new();
        for f in &files {
            let read = |e| LibError::Io(e).in_file(f);
            let m = std::fs::metadata(f).map_err(read)?;
            sig.push((f.clone(), m.modified().ok(), m.len()));
        }
        Ok((files, Signature(sig)))
    }

    fn data(&self) -> Result<Arc<Data>, LibError> {
        let (files, sig) = self.sources()?;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref()
            && c.sig == sig
        {
            return Ok(c.data.clone());
        }
        let single = !self.path.is_dir();
        let mut data = Data { symbols: BTreeMap::new(), binary: BTreeMap::new(), files: BTreeMap::new() };
        for f in &files {
            let read = |e| LibError::Io(e).in_file(f);
            let len = std::fs::metadata(f).map_err(read)?.len();
            if len > MAX_FILE_BYTES {
                return Err(parse_err(format!("{} is {len} bytes, more than the {MAX_FILE_BYTES} that are read", f.display())));
            }
            let mut head = vec![0u8; 4096.min(usize::try_from(len).unwrap_or(4096))];
            {
                use std::io::Read as _;
                std::fs::File::open(f).and_then(|mut file| file.read_exact(&mut head)).map_err(read)?;
            }
            let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("symbol").to_owned();
            let fname = f.file_name().and_then(|s| s.to_str()).unwrap_or("symbol").to_owned();
            let nul = head.contains(&0);
            if has_binary_extension(f) || (single && nul) {
                data.binary.entry(stem).or_insert_with(|| needs_export_message(f));
                continue;
            }
            if nul {
                // Some other binary file of a directory (an image, say): not a symbol.
                continue;
            }
            let parsed = parse_export(&decode_text(&std::fs::read(f).map_err(read)?));
            match parsed {
                Ok(syms) => {
                    for (name, s) in syms {
                        data.files.entry(name.clone()).or_insert_with(|| fname.clone());
                        data.symbols.entry(name).or_insert(s);
                    }
                }
                // A directory holds other files too: only the one named by the library is
                // required to be an export.
                Err(e) if single => return Err(e.in_file(f)),
                Err(_) => {}
            }
        }
        let data = Arc::new(data);
        *cache = Some(Cached { sig, data: data.clone() });
        Ok(data)
    }

    /// Every listed symbol with its status, in name order.
    pub fn entries(&self) -> Result<Vec<AllegroEntry>, LibError> {
        let d = self.data()?;
        let mut out: BTreeMap<String, AllegroEntry> = BTreeMap::new();
        for (name, msg) in &d.binary {
            out.insert(name.clone(), AllegroEntry { name: name.clone(), status: EntryStatus::NeedsExport(msg.clone()) });
        }
        for name in d.symbols.keys() {
            out.insert(name.clone(), AllegroEntry { name: name.clone(), status: EntryStatus::Readable });
        }
        Ok(out.into_values().collect())
    }

    /// The footprint of symbol `name` and the log of what it could not hold. A binary file gives
    /// the error that names the export needed.
    pub fn load_with_loss(&self, name: &str) -> Result<(Footprint, LossLog), LibError> {
        let d = self.data()?;
        let Some(s) = d.symbols.get(name) else {
            return match d.binary.get(name) {
                Some(msg) => Err(parse_err(msg)),
                None => Err(LibError::NotFound(name.to_owned())),
            };
        };
        let file = d.files.get(name).map(String::as_str).unwrap_or("export.txt");
        let (text, log) = symbol_to_kicad_mod(s, file);
        let (fp, _) = ticad_model::read::read_footprint_file(&text).map_err(|e| parse_err(format!("symbol {name}: {e}")))?;
        Ok((fp, log))
    }

    /// The loss log of symbol `name`.
    pub fn loss_log(&self, name: &str) -> Result<LossLog, LibError> {
        self.load_with_loss(name).map(|(_, log)| log)
    }
}

impl Library<Footprint> for AllegroLibrary {
    fn list(&self) -> Result<Vec<String>, LibError> {
        Ok(self.entries()?.into_iter().map(|e| e.name).collect())
    }

    fn load(&self, name: &str) -> Result<Footprint, LibError> {
        self.load_with_loss(name).map(|(fp, _)| fp)
    }

    fn save(&self, name: &str, _item: &Footprint) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("Allegro library {} cannot be written (saving {name})", self.path.display())))
    }

    fn delete(&self, name: &str) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("Allegro library {} cannot be written (deleting {name})", self.path.display())))
    }

    fn is_read_only(&self) -> bool {
        true
    }
}
