//! Read-only footprint libraries over Altium `.PcbLib` and `.IntLib` files (REQ_LIB_082,
//! ARCH_LIB_007).
//!
//! A `.PcbLib` is a compound file ([`crate::cfb`]) with one storage per footprint. The storage
//! holds a `Parameters` stream (property text with `PATTERN`, `HEIGHT` and `DESCRIPTION`), a
//! `Data` stream (the footprint name, then one record per primitive) and optionally a
//! `WideStrings` stream (the text of text primitives). The primitive records are those of a
//! `.PcbDoc` and are decoded by [`crate::import::altium::binary`]. An `.IntLib` is a compound file
//! that holds PcbLib files, each in a stream of its own, stored as they are or deflated (zlib,
//! after one optional byte); its footprints are listed together, the first of a name winning.
//!
//! The file is read in place: [`AltiumLibrary`] keeps only the list of footprint names, rebuilt
//! when the file's size or modification time changes, and reads the file again to load one
//! footprint, so that a large library costs no memory between calls. Input that does not parse is
//! an error and never a panic; records of an unknown type are skipped and logged per footprint
//! in a [`LossLog`] (see [`AltiumLibrary::load_with_loss`]).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use ticad_lib::{LibError, Library};
use ticad_model::Footprint;

use crate::cfb::CfbFile;
use crate::import::altium::binary::{
    decode_arc, decode_fill, decode_pad_record, decode_region, decode_text_record, decode_track,
};
use crate::import::altium::records::{
    get_prop, parse_property_list, AltiumArc, AltiumError, AltiumFill, AltiumPad, AltiumRegion, AltiumText, AltiumTrack,
};
use crate::lib_eagle::{at, is_bottom, is_multiple_of_90, n, q, rotate_about, text_head, xy};
use crate::loss::{LossLog, SourceLocation};

/// The largest library file that is read; a larger one is an error, not an allocation.
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// The largest size an embedded library of an `.IntLib` may inflate to.
const MAX_EMBEDDED_BYTES: u64 = 256 * 1024 * 1024;

/// Footprint wide-string indices above this are ignored (they only make a table of strings).
const MAX_WIDE_STRINGS: usize = 1 << 16;

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

fn parse_err(msg: impl std::fmt::Display) -> LibError {
    LibError::Parse(msg.to_string())
}

fn altium_err(e: AltiumError) -> LibError {
    parse_err(e)
}

fn cfb_err(e: crate::cfb::CfbError) -> LibError {
    parse_err(format!("compound file: {e}"))
}

// ---------------------------------------------------------------------------------------------
// Container
// ---------------------------------------------------------------------------------------------

/// Where a footprint's storage is: the stream of an embedded library in an `.IntLib` (none for a
/// `.PcbLib`) and the footprint's storage in that library.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    embedded: Option<String>,
    storage: String,
}

struct Index {
    /// Footprint names with their storages, sorted by name.
    entries: Vec<(String, Source)>,
}

fn is_cfb(bytes: &[u8]) -> bool {
    bytes.starts_with(&CFB_MAGIC)
}

fn decode_latin1(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end].iter().map(|&b| b as char).collect()
}

/// Property text of a stream: an optional `u32` length in front, then `|KEY=VALUE|...`.
fn stream_properties(bytes: &[u8]) -> Vec<(String, String)> {
    let body = match bytes.get(..4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")) as usize) {
        Some(len) if len <= bytes.len() - 4 => &bytes[4..4 + len],
        _ => bytes,
    };
    parse_property_list(&decode_latin1(body))
}

/// The name in the first, length-prefixed block of a footprint `Data` stream: a `u32` length, then
/// a string with a one byte length.
fn data_name(data: &[u8]) -> Option<String> {
    let len = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let block = data.get(4..4usize.checked_add(len)?)?;
    let slen = *block.first()? as usize;
    let s = block.get(1..1 + slen)?;
    Some(decode_latin1(s)).filter(|s| !s.is_empty())
}

/// Inflate zlib `bytes`, producing at most [`MAX_EMBEDDED_BYTES`].
fn inflate(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut dec = flate2::read::ZlibDecoder::new(bytes).take(MAX_EMBEDDED_BYTES + 1);
    dec.read_to_end(&mut out).ok()?;
    (out.len() as u64 <= MAX_EMBEDDED_BYTES).then_some(out)
}

/// The compound file inside an `.IntLib` stream: the stream itself, or what it inflates to
/// (directly or after one leading byte).
fn embedded_cfb(stream: Vec<u8>) -> Result<Vec<u8>, LibError> {
    if is_cfb(&stream) {
        return Ok(stream);
    }
    for skip in [0usize, 1] {
        if let Some(out) = stream.get(skip..).and_then(inflate)
            && is_cfb(&out)
        {
            return Ok(out);
        }
    }
    Err(parse_err("an embedded library of the IntLib is neither a compound file nor a deflated one"))
}

/// Streams of an `.IntLib` that hold PcbLib files.
fn embedded_pcblibs(cfb: &CfbFile<'_>) -> Vec<String> {
    cfb.stream_paths()
        .filter(|p| {
            let l = p.to_ascii_lowercase();
            l.starts_with("pcblib/") || l.ends_with(".pcblib")
        })
        .map(str::to_owned)
        .collect()
}

/// The footprint storages of a PcbLib with their names: top-level storages that have `Data` and
/// `Parameters` streams. The name is the `PATTERN` of the parameters (the storage name may be a
/// shortened form), else the name stored in `Data`, else the storage name.
fn footprint_storages(cfb: &CfbFile<'_>) -> Result<Vec<(String, String)>, LibError> {
    let mut out = Vec::new();
    for s in cfb.storages() {
        if s.contains('/') || !cfb.stream_exists(&format!("{s}/Data")) || !cfb.stream_exists(&format!("{s}/Parameters")) {
            continue;
        }
        let params = stream_properties(&cfb.read_stream(&format!("{s}/Parameters")).map_err(cfb_err)?);
        let name = match get_prop(&params, "PATTERN").map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => p.to_owned(),
            None => cfb
                .read_stream(&format!("{s}/Data"))
                .ok()
                .and_then(|d| data_name(&d))
                .unwrap_or_else(|| s.clone()),
        };
        out.push((name, s.clone()));
    }
    Ok(out)
}

fn read_limited(path: &Path) -> Result<Vec<u8>, LibError> {
    let read = |e| LibError::Io(e).in_file(path);
    let len = std::fs::metadata(path).map_err(read)?.len();
    if len > MAX_FILE_BYTES {
        return Err(parse_err(format!("{} is {len} bytes, more than the {MAX_FILE_BYTES} read", path.display())));
    }
    std::fs::read(path).map_err(read)
}

fn build_index(bytes: &[u8]) -> Result<Index, LibError> {
    let outer = CfbFile::parse(bytes).map_err(cfb_err)?;
    let embedded = embedded_pcblibs(&outer);
    let mut entries: Vec<(String, Source)> = Vec::new();
    if embedded.is_empty() {
        for (name, storage) in footprint_storages(&outer)? {
            entries.push((name, Source { embedded: None, storage }));
        }
    } else {
        for stream in embedded {
            let inner_bytes = embedded_cfb(outer.read_stream(&stream).map_err(cfb_err)?)?;
            let inner = CfbFile::parse(&inner_bytes).map_err(cfb_err)?;
            for (name, storage) in footprint_storages(&inner)? {
                entries.push((name, Source { embedded: Some(stream.clone()), storage }));
            }
        }
    }
    // The first of a name wins; the order is by name.
    let mut seen = BTreeSet::new();
    entries.retain(|(name, _)| seen.insert(name.clone()));
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Index { entries })
}

// ---------------------------------------------------------------------------------------------
// Footprint records
// ---------------------------------------------------------------------------------------------

/// One primitive of a footprint, in file order.
enum Prim {
    Arc(AltiumArc),
    Pad(AltiumPad),
    Track(AltiumTrack),
    Text(AltiumText),
    Fill(AltiumFill),
    Region(AltiumRegion),
    /// A record the footprint cannot hold or the reader does not know: its type byte.
    Skipped(u8),
}

struct Records {
    prims: Vec<Prim>,
}

/// The `ENCODEDTEXTn` strings of a `WideStrings` stream: comma separated character codes.
fn wide_strings(bytes: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (k, v) in stream_properties(bytes) {
        let Some(idx) = k.to_ascii_uppercase().strip_prefix("ENCODEDTEXT").and_then(|i| i.parse::<usize>().ok()) else {
            continue;
        };
        if idx >= MAX_WIDE_STRINGS {
            continue;
        }
        let text: String = v
            .split(',')
            .filter_map(|c| c.trim().parse::<u32>().ok().and_then(char::from_u32))
            .collect();
        if idx >= out.len() {
            out.resize(idx + 1, String::new());
        }
        out[idx] = text;
    }
    out
}

fn le_u32(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// Decode the `Data` stream of a footprint. Records are a type byte and a length-prefixed body,
/// except pads and texts, which carry several blocks and are read by their own decoders.
fn decode_records(data: &[u8], wide: &[String]) -> Result<Records, LibError> {
    let name_len = le_u32(data, 0).ok_or_else(|| parse_err("footprint data is shorter than its name block"))?;
    let mut off = 4usize
        .checked_add(name_len)
        .filter(|&o| o <= data.len())
        .ok_or_else(|| parse_err("footprint name block runs past the end of its data"))?;
    let mut prims = Vec::new();
    while off < data.len() {
        let rtype = data[off];
        match rtype {
            0x02 => {
                let (pad, used) = decode_pad_record(&data[off..]).map_err(altium_err)?;
                prims.push(Prim::Pad(pad));
                off += used;
            }
            0x05 => {
                let (text, used) = decode_text_record(&data[off..], wide).map_err(altium_err)?;
                prims.push(Prim::Text(text));
                off += used;
            }
            _ => {
                let len = le_u32(data, off + 1).ok_or_else(|| parse_err("record header runs past the end of the data"))?;
                let start = off + 5;
                let body = start
                    .checked_add(len)
                    .and_then(|end| data.get(start..end))
                    .ok_or_else(|| parse_err(format!("record 0x{rtype:02x} at offset {off} runs past the end of the data")))?;
                prims.push(match rtype {
                    0x01 => Prim::Arc(decode_arc(body).map_err(altium_err)?),
                    0x04 => Prim::Track(decode_track(body).map_err(altium_err)?),
                    0x06 => Prim::Fill(decode_fill(body).map_err(altium_err)?),
                    0x0B => Prim::Region(decode_region(body, "Regions6", false).map_err(altium_err)?),
                    other => Prim::Skipped(other),
                });
                off = start + len;
            }
        }
    }
    Ok(Records { prims })
}

// ---------------------------------------------------------------------------------------------
// Conversion to a footprint
// ---------------------------------------------------------------------------------------------

fn mm(nm: i64) -> f64 {
    nm as f64 / 1e6
}

/// The footprint layer of an Altium layer name, with whether the mapping is only approximate.
fn kicad_layer(altium: &str) -> Option<(&'static str, bool)> {
    let exact = |l| Some((l, false));
    match altium.to_ascii_uppercase().as_str() {
        "TOP" => exact("F.Cu"),
        "BOTTOM" => exact("B.Cu"),
        "TOPOVERLAY" => exact("F.SilkS"),
        "BOTTOMOVERLAY" => exact("B.SilkS"),
        "TOPPASTE" => exact("F.Paste"),
        "BOTTOMPASTE" => exact("B.Paste"),
        "TOPSOLDER" => exact("F.Mask"),
        "BOTTOMSOLDER" => exact("B.Mask"),
        "MECHANICAL13" => exact("F.Fab"),
        "MECHANICAL15" => exact("F.CrtYd"),
        l if l.starts_with("MECHANICAL") => Some(("Dwgs.User", true)),
        _ => None,
    }
}

struct Ctx<'a> {
    file: &'a str,
    footprint: &'a str,
    log: LossLog,
}

impl Ctx<'_> {
    fn loc(&self, tag: &str) -> SourceLocation {
        SourceLocation::with_path(format!("{}/{tag}", self.footprint)).in_file(self.file)
    }

    fn lost(&mut self, tag: &str, reason: impl Into<String>) {
        let loc = self.loc(tag);
        self.log.drop_object(tag, loc, reason);
    }

    fn approx(&mut self, tag: &str, reason: impl Into<String>) {
        let loc = self.loc(tag);
        self.log.approx_object(tag, loc, reason);
    }

    /// The footprint layer of a graphic on `layer`, or `None` (logged as dropped).
    fn graphic_layer(&mut self, tag: &str, layer: &str) -> Option<&'static str> {
        match kicad_layer(layer) {
            Some((l, approx)) => {
                if approx {
                    self.approx(tag, format!("layer {layer} drawn on {l}"));
                }
                Some(l)
            }
            None => {
                self.lost(tag, format!("layer {layer} has no footprint layer"));
                None
            }
        }
    }
}

fn finite(vals: &[f64]) -> bool {
    vals.iter().all(|v| v.is_finite())
}

fn arc_text(a: &AltiumArc, layer: &str) -> Option<String> {
    let (cx, cy, r) = (mm(a.center_x_nm), mm(a.center_y_nm), mm(a.radius_nm));
    if !finite(&[a.start_angle_deg, a.end_angle_deg]) || r <= 0.0 {
        return None;
    }
    let stroke = format!("(stroke (width {}) (type solid))", n(mm(a.width_nm)));
    let sweep = (a.end_angle_deg - a.start_angle_deg).rem_euclid(360.0);
    if sweep < 1e-6 || 360.0 - sweep < 1e-6 {
        return Some(format!(
            "\t(fp_circle (center {}) (end {}) {stroke} (fill none) (layer {}))\n",
            at(cx, cy),
            at(cx + r, cy),
            q(layer)
        ));
    }
    let on_circle = |deg: f64| (cx + r * deg.to_radians().cos(), cy + r * deg.to_radians().sin());
    let (s, m, e) = (on_circle(a.start_angle_deg), on_circle(a.start_angle_deg + sweep / 2.0), on_circle(a.start_angle_deg + sweep));
    Some(format!(
        "\t(fp_arc (start {}) (mid {}) (end {}) {stroke} (layer {}))\n",
        at(s.0, s.1),
        at(m.0, m.1),
        at(e.0, e.1),
        q(layer)
    ))
}

/// The `.kicad_mod` text of one footprint, and the log of what it could not hold.
fn records_to_kicad_mod(name: &str, params: &[(String, String)], recs: &Records, file: &str) -> (String, LossLog) {
    let mut c = Ctx { file, footprint: name, log: LossLog::new() };
    let (mut fields, mut body) = (String::new(), String::new());
    let (mut has_smd, mut has_thru) = (false, false);
    let (mut reference_done, mut value_done) = (false, false);
    for prim in &recs.prims {
        match prim {
            Prim::Pad(p) => {
                let multilayer = p.common.layer.eq_ignore_ascii_case("MULTILAYER");
                let bottom = p.common.layer.eq_ignore_ascii_case("BOTTOM");
                if !multilayer && !p.common.layer.eq_ignore_ascii_case("TOP") && !bottom {
                    c.lost("pad", format!("pad {} is on layer {}, which has no footprint layer", p.name, p.common.layer));
                    continue;
                }
                let (sx, sy, code) = if bottom {
                    (p.x_size_bot_nm, p.y_size_bot_nm, p.shape_bot)
                } else {
                    (p.x_size_top_nm, p.y_size_top_nm, p.shape_top)
                };
                let (sx, sy) = (mm(sx.max(1)), mm(sy.max(1)));
                let (shape, extra) = match code {
                    1 if (sx - sy).abs() < 1e-9 => ("circle", String::new()),
                    1 => ("oval", String::new()),
                    3 => ("chamfered_rect", " (chamfer_ratio 0.25) (chamfer top_left top_right bottom_left bottom_right)".to_owned()),
                    9 => {
                        c.approx("pad", format!("pad {}: rounded-rectangle corner radius is not read, 25% is used", p.name));
                        ("roundrect", " (roundrect_rratio 0.25)".to_owned())
                    }
                    2 => ("rect", String::new()),
                    other => {
                        c.approx("pad", format!("pad {}: shape code {other} drawn as a rectangle", p.name));
                        ("rect", String::new())
                    }
                };
                let angle = if p.rotation_deg.is_finite() && p.rotation_deg.rem_euclid(360.0) != 0.0 {
                    format!(" {}", n(p.rotation_deg))
                } else {
                    String::new()
                };
                let hole = mm(p.hole_size_nm.max(0));
                let slot = get_prop(&p.properties, "HOLETYPE").map(str::trim) == Some("2");
                let slot_len = get_prop(&p.properties, "HOLEWIDTH")
                    .and_then(|v| crate::import::altium::records::parse_ascii_coord_to_nm(v).ok())
                    .map_or(0.0, mm);
                let (kind, layers) = if multilayer && hole > 0.0 {
                    has_thru = true;
                    (if p.plated { "thru_hole" } else { "np_thru_hole" }, "\"*.Cu\" \"*.Mask\"".to_owned())
                } else {
                    if multilayer {
                        c.approx("pad", format!("pad {} is on every layer but has no hole: drawn as a top surface pad", p.name));
                    }
                    has_smd = true;
                    let side = if bottom { "B" } else { "F" };
                    (
                        "smd",
                        format!("\"{side}.Cu\" \"{side}.Paste\" \"{side}.Mask\""),
                    )
                };
                let drill = if kind == "smd" || hole <= 0.0 {
                    String::new()
                } else if slot && slot_len > hole {
                    format!(" (drill oval {} {})", n(slot_len), n(hole))
                } else {
                    if slot {
                        c.approx("pad", format!("pad {}: slot hole without a length drawn as a round hole", p.name));
                    }
                    format!(" (drill {})", n(hole))
                };
                let _ = writeln!(
                    body,
                    "\t(pad {} {kind} {shape} (at {}{angle}) (size {} {}){drill} (layers {layers}){extra})",
                    q(&p.name),
                    at(mm(p.x_nm), mm(p.y_nm)),
                    n(sx),
                    n(sy)
                );
            }
            Prim::Track(t) => {
                let Some(layer) = c.graphic_layer("track", &t.common.layer) else { continue };
                let _ = writeln!(
                    body,
                    "\t(fp_line (start {}) (end {}) (stroke (width {}) (type solid)) (layer {}))",
                    at(mm(t.x1_nm), mm(t.y1_nm)),
                    at(mm(t.x2_nm), mm(t.y2_nm)),
                    n(mm(t.width_nm)),
                    q(layer)
                );
            }
            Prim::Arc(a) => {
                let Some(layer) = c.graphic_layer("arc", &a.common.layer) else { continue };
                match arc_text(a, layer) {
                    Some(t) => body.push_str(&t),
                    None => c.lost("arc", "arc with a zero radius or an angle that is not a number"),
                }
            }
            Prim::Fill(f) => {
                let Some(layer) = c.graphic_layer("fill", &f.common.layer) else { continue };
                let (x1, y1, x2, y2) = (mm(f.x1_nm), mm(f.y1_nm), mm(f.x2_nm), mm(f.y2_nm));
                let angle = if f.rotation_deg.is_finite() { f.rotation_deg } else { 0.0 };
                let centre = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
                let corners: Vec<(f64, f64)> = [(x1, y1), (x2, y1), (x2, y2), (x1, y2)]
                    .into_iter()
                    .map(|p| rotate_about(p, centre, angle))
                    .collect();
                if is_multiple_of_90(angle) {
                    let minx = corners.iter().fold(f64::MAX, |a, p| a.min(p.0));
                    let maxx = corners.iter().fold(f64::MIN, |a, p| a.max(p.0));
                    let miny = corners.iter().fold(f64::MAX, |a, p| a.min(p.1));
                    let maxy = corners.iter().fold(f64::MIN, |a, p| a.max(p.1));
                    let _ = writeln!(
                        body,
                        "\t(fp_rect (start {}) (end {}) (stroke (width 0) (type solid)) (fill solid) (layer {}))",
                        at(minx, miny),
                        at(maxx, maxy),
                        q(layer)
                    );
                } else {
                    let pts: Vec<String> = corners.iter().map(|p| xy(p.0, p.1)).collect();
                    let _ = writeln!(
                        body,
                        "\t(fp_poly (pts {}) (stroke (width 0) (type solid)) (fill solid) (layer {}))",
                        pts.join(" "),
                        q(layer)
                    );
                }
            }
            Prim::Region(r) => {
                if r.is_board_cutout || r.is_keepout {
                    c.lost("region", "cut-out and keep-out regions have no counterpart in a footprint");
                    continue;
                }
                let Some(layer) = c.graphic_layer("region", &r.common.layer) else { continue };
                let pts: Vec<(f64, f64)> = r.outline.iter().map(|v| (mm(v.x_nm), mm(v.y_nm))).collect();
                if pts.len() < 3 {
                    c.lost("region", "fewer than three vertices");
                    continue;
                }
                if !r.holes.is_empty() {
                    c.approx("region", "holes of the region are not read");
                }
                let list: Vec<String> = pts.iter().map(|p| xy(p.0, p.1)).collect();
                let _ = writeln!(
                    body,
                    "\t(fp_poly (pts {}) (stroke (width 0) (type solid)) (fill solid) (layer {}))",
                    list.join(" "),
                    q(layer)
                );
            }
            Prim::Text(t) => {
                let Some(layer) = c.graphic_layer("text", &t.common.layer) else { continue };
                if !finite(&[t.rotation_deg]) {
                    c.lost("text", "rotation is not a number");
                    continue;
                }
                let lower = t.text.trim().to_ascii_lowercase();
                let (kind, content) = if (t.is_designator || lower == ".designator") && !reference_done {
                    reference_done = true;
                    ("reference", "REF**".to_owned())
                } else if (t.is_comment || lower == ".comment") && !value_done {
                    value_done = true;
                    ("value", name.to_owned())
                } else {
                    ("user", t.text.clone())
                };
                let height = mm(t.height_nm.max(1));
                let thick = if t.stroke_width_nm > 0 { mm(t.stroke_width_nm) } else { height / 8.0 };
                let just = if t.is_mirrored || is_bottom(layer) { " (justify left bottom mirror)" } else { " (justify left bottom)" };
                let angle = if t.rotation_deg.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(t.rotation_deg)) };
                // The fields go ahead of the drawing, where the native writer puts them.
                let sink = if kind == "user" { &mut body } else { &mut fields };
                let _ = writeln!(
                    sink,
                    "\t{} (at {}{angle}) (layer {}) (effects (font (size {} {}) (thickness {})){just}))",
                    text_head(kind, &content),
                    at(mm(t.x_nm), mm(t.y_nm)),
                    q(layer),
                    n(height),
                    n(height),
                    n(thick)
                );
            }
            Prim::Skipped(rtype) => {
                let what = match rtype {
                    0x03 => "via".to_owned(),
                    0x0C => "3D body".to_owned(),
                    other => format!("record type 0x{other:02x}"),
                };
                let reason = match rtype {
                    0x03 | 0x0C => format!("{what} has no counterpart in a footprint"),
                    _ => format!("{what} is not read"),
                };
                c.lost(&what, reason);
            }
        }
    }
    let mut out = String::new();
    let _ = writeln!(out, "(footprint {}", q(name));
    let _ = writeln!(out, "\t(version 20241229)");
    let _ = writeln!(out, "\t(generator \"ticad-altium\")");
    let _ = writeln!(out, "\t(layer \"F.Cu\")");
    if let Some(d) = get_prop(params, "DESCRIPTION").map(str::trim).filter(|d| !d.is_empty()) {
        let _ = writeln!(out, "\t(descr {})", q(d));
    }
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

struct Cached {
    modified: Option<SystemTime>,
    len: u64,
    index: Arc<Index>,
}

/// A read-only footprint library over an Altium `.PcbLib` or `.IntLib` file, read in place.
///
/// The list of footprints is rebuilt when the file's modification time or size changes, so the
/// library always reflects the file on disk. `save` and `delete` refuse.
pub struct AltiumLibrary {
    path: PathBuf,
    cache: Mutex<Option<Cached>>,
}

impl AltiumLibrary {
    /// Library over the file at `path`. The file is not read until the first call.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), cache: Mutex::new(None) }
    }

    /// Library for a library table entry of type `altium` (compared without regard to case) with
    /// the resolved file `uri`. Another type is an error: the caller picks the reader by type.
    pub fn from_table_entry(format: &str, uri: impl Into<PathBuf>) -> Result<Self, LibError> {
        if format.eq_ignore_ascii_case("altium") {
            Ok(Self::open(uri))
        } else {
            Err(LibError::InvalidId(format!("library format \"{format}\" is not altium")))
        }
    }

    /// Path of the library file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn index(&self) -> Result<Arc<Index>, LibError> {
        let meta = std::fs::metadata(&self.path).map_err(|e| LibError::Io(e).in_file(&self.path))?;
        let modified = meta.modified().ok();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref()
            && c.modified == modified
            && c.len == meta.len()
        {
            return Ok(c.index.clone());
        }
        let bytes = read_limited(&self.path)?;
        let index = Arc::new(build_index(&bytes).map_err(|e| e.in_file(&self.path))?);
        *cache = Some(Cached { modified, len: meta.len(), index: index.clone() });
        Ok(index)
    }

    /// The footprint `name` and the log of what it could not hold.
    pub fn load_with_loss(&self, name: &str) -> Result<(Footprint, LossLog), LibError> {
        let index = self.index()?;
        let source = index
            .entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.clone())
            .ok_or_else(|| LibError::NotFound(name.to_owned()))?;
        let outer_bytes = read_limited(&self.path)?;
        let inner_bytes;
        let bytes: &[u8] = match &source.embedded {
            None => &outer_bytes,
            Some(stream) => {
                let outer = CfbFile::parse(&outer_bytes).map_err(cfb_err)?;
                inner_bytes = embedded_cfb(outer.read_stream(stream).map_err(cfb_err)?)?;
                &inner_bytes
            }
        };
        let cfb = CfbFile::parse(bytes).map_err(cfb_err)?;
        let storage = &source.storage;
        let data = cfb.read_stream(&format!("{storage}/Data")).map_err(cfb_err)?;
        let params = stream_properties(&cfb.read_stream(&format!("{storage}/Parameters")).map_err(cfb_err)?);
        let wide = if cfb.stream_exists(&format!("{storage}/WideStrings")) {
            wide_strings(&cfb.read_stream(&format!("{storage}/WideStrings")).map_err(cfb_err)?)
        } else {
            Vec::new()
        };
        let recs = decode_records(&data, &wide).map_err(|e| parse_err(format!("footprint {name}: {e}")))?;
        let file = self.path.file_name().and_then(|f| f.to_str()).unwrap_or("library.PcbLib");
        let (text, log) = records_to_kicad_mod(name, &params, &recs, file);
        let (fp, _) = ticad_model::read::read_footprint_file(&text).map_err(|e| parse_err(format!("footprint {name}: {e}")))?;
        Ok((fp, log))
    }

    /// The loss log of footprint `name`.
    pub fn loss_log(&self, name: &str) -> Result<LossLog, LibError> {
        self.load_with_loss(name).map(|(_, log)| log)
    }
}

impl Library<Footprint> for AltiumLibrary {
    fn list(&self) -> Result<Vec<String>, LibError> {
        Ok(self.index()?.entries.iter().map(|(n, _)| n.clone()).collect())
    }

    fn load(&self, name: &str) -> Result<Footprint, LibError> {
        self.load_with_loss(name).map(|(fp, _)| fp)
    }

    fn save(&self, name: &str, _item: &Footprint) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("Altium library {} cannot be written (saving {name})", self.path.display())))
    }

    fn delete(&self, name: &str) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("Altium library {} cannot be written (deleting {name})", self.path.display())))
    }

    fn is_read_only(&self) -> bool {
        true
    }
}
