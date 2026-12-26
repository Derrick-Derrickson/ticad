//! ODB++ job reader (`ARCH_IO_003`): a directory or a `.zip`, `.tgz` or `.tar` archive of one,
//! read into a [`Job`] of matrix layers, step profile, layer features, drill tools, components,
//! nets and packages.
//!
//! A job is untrusted input. An archive is unpacked in memory, so nothing is ever written to
//! disk; an entry whose path leaves the job, or a link, rejects the whole job, and [`Limits`]
//! bounds the sizes. Whatever the reader does not understand is listed in [`Job::report`].
//!
//! Lengths are converted exactly to nanometres. Coordinates keep the ODB++ axes (Y up), and
//! rotations are in degrees clockwise, as the format defines them.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

use flate2::read::{DeflateDecoder, MultiGzDecoder};
use ticad_model::{Nm, Point};

use super::{ImportError, ImportReport};
use crate::loss::SourceLocation;

/// The net ODB++ uses for pins connected to nothing.
pub const NO_NET: &str = "$NONE$";

/// Largest accepted magnitude of any length (10 km), so later arithmetic cannot overflow.
const MAX_NM: i128 = 10_000_000_000_000;
const MAX_DEPTH: usize = 16;
/// Longest layer name accepted; names are repeated in feature references and the report.
const MAX_NAME: usize = 256;

/// Attributes whose value in a record is an index into the file's text table.
const TEXT_ATTRIBUTES: [&str; 5] = [".bit", ".customer", ".geometry", ".net_name", ".string"];

/// Bounds on what a job may hold.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Size of the archive file.
    pub archive_bytes: u64,
    /// Size of one file of the job, after decompression.
    pub file_bytes: u64,
    /// Size of all files of the job together, after decompression.
    pub total_bytes: u64,
    /// Number of files and directories.
    pub entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            archive_bytes: 256 << 20,
            file_bytes: 128 << 20,
            total_bytes: 256 << 20,
            entries: 100_000,
        }
    }
}

/// Attributes of an object, by name (with the leading dot); a flag has an empty value.
pub type Attributes = BTreeMap<String, String>;

/// An ODB++ job as read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Job {
    /// The step that was read.
    pub step: String,
    /// The matrix layers in row order.
    pub layers: Vec<Layer>,
    /// The step profile (board outline and cutouts).
    pub profile: Vec<Contour>,
    pub components: Vec<Component>,
    /// Nets of `eda/data`, in file order (components refer to them by index).
    pub nets: Vec<Net>,
    pub packages: Vec<Package>,
    /// Features of the user-defined symbols that layers use, by lower-case name.
    pub user_symbols: BTreeMap<String, Vec<Feature>>,
    /// Symbol table of each user-defined symbol, by lower-case name.
    pub user_symbol_tables: BTreeMap<String, Vec<Symbol>>,
    /// Everything that was not understood.
    pub report: ImportReport,
}

impl Job {
    /// Find a matrix layer by name, ignoring case.
    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name.eq_ignore_ascii_case(name))
    }

    /// Number of nets, not counting [`NO_NET`].
    pub fn net_count(&self) -> usize {
        self.nets.iter().filter(|n| n.name != NO_NET).count()
    }
}

/// One row of the matrix, with what the step holds for it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layer {
    pub name: String,
    pub row: u32,
    /// `BOARD` or `MISC`.
    pub context: String,
    /// Matrix type, for example `SIGNAL`, `SOLDER_MASK`, `DRILL` or `COMPONENT`.
    pub kind: String,
    /// `false` when the whole layer is negative.
    pub positive: bool,
    /// For drill and rout layers, the first layer of the span.
    pub start: Option<String>,
    /// For drill and rout layers, the last layer of the span.
    pub end: Option<String>,
    /// Symbols the features refer to by index.
    pub symbols: Vec<Symbol>,
    pub features: Vec<Feature>,
    pub tools: Vec<DrillTool>,
}

/// A symbol of a features file.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub shape: SymbolShape,
}

/// Corners of a rounded or chamfered rectangle: bits 0 to 3 are corners 1 to 4.
pub type Corners = u8;

/// The geometry a symbol name stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum SymbolShape {
    Round { diameter: Nm },
    Square { side: Nm },
    Rect { width: Nm, height: Nm },
    RoundedRect { width: Nm, height: Nm, radius: Nm, corners: Corners },
    ChamferedRect { width: Nm, height: Nm, chamfer: Nm, corners: Corners },
    Oval { width: Nm, height: Nm },
    HalfOval { width: Nm, height: Nm },
    Diamond { width: Nm, height: Nm },
    Octagon { width: Nm, height: Nm, corner: Nm },
    HexagonLong { width: Nm, height: Nm, corner: Nm },
    HexagonShort { width: Nm, height: Nm, corner: Nm },
    Triangle { base: Nm, height: Nm },
    Ellipse { width: Nm, height: Nm },
    ButterflyRound { diameter: Nm },
    ButterflySquare { side: Nm },
    /// The other standard families (donuts, thermals, moire, drill hole): the family prefix and
    /// its parameters in name order. Lengths are in nanometres, angles in thousandths of a degree,
    /// counts as written.
    Parametric { family: String, params: Vec<i64> },
    /// A standard family whose parameters are not read yet (reported): the family prefix.
    Unsupported { family: String },
    /// Draws nothing.
    Null,
    /// Defined by the job under `symbols/`; see [`Job::user_symbols`].
    User,
    /// Neither a standard name nor defined by the job (reported).
    Unknown,
}

/// One object of a features file.
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    pub kind: FeatureKind,
    /// `false` for a feature of negative polarity (it clears).
    pub positive: bool,
    pub attributes: Attributes,
}

/// What a [`Feature`] is. `symbol` indexes the symbol table of its layer or user symbol.
#[derive(Debug, Clone, PartialEq)]
pub enum FeatureKind {
    Line { from: Point, to: Point, symbol: usize },
    Pad { at: Point, symbol: usize, resize: f64, rotation: f64, mirrored: bool },
    Arc { from: Point, to: Point, center: Point, clockwise: bool, symbol: usize },
    Surface { contours: Vec<Contour> },
    Text { at: Point, font: String, rotation: f64, mirrored: bool, width: Nm, height: Nm, text: String },
}

/// A closed polygon with straight and arc edges.
#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    /// `true` for a hole, `false` for an island.
    pub hole: bool,
    pub start: Point,
    pub segments: Vec<Segment>,
}

/// One edge of a [`Contour`], from the previous point to `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub to: Point,
    /// Centre and direction (`true` is clockwise) of an arc edge.
    pub arc: Option<(Point, bool)>,
}

/// One entry of a drill layer's `tools` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrillTool {
    pub number: u32,
    /// `PLATED`, `NON_PLATED` or `VIA`.
    pub kind: String,
    pub finish_size: Nm,
    pub drill_size: Nm,
}

/// A placed component.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    /// Reference designator.
    pub name: String,
    pub part: String,
    /// `true` for a component of the bottom component layer.
    pub bottom: bool,
    /// Index into [`Job::packages`].
    pub package: usize,
    pub at: Point,
    pub rotation: f64,
    pub mirrored: bool,
    pub attributes: Attributes,
    pub properties: BTreeMap<String, String>,
    pub pins: Vec<Toeprint>,
}

/// A pin of a placed component.
#[derive(Debug, Clone, PartialEq)]
pub struct Toeprint {
    pub number: u32,
    pub name: String,
    pub at: Point,
    pub rotation: f64,
    pub mirrored: bool,
    /// Index into [`Job::nets`].
    pub net: Option<usize>,
    pub subnet: Option<usize>,
}

/// A net of `eda/data`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Net {
    pub name: String,
    pub attributes: Attributes,
    pub subnets: Vec<Subnet>,
}

/// A connected piece of a net and the features that draw it.
#[derive(Debug, Clone, PartialEq)]
pub struct Subnet {
    pub kind: SubnetKind,
    pub features: Vec<FeatureRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubnetKind {
    /// A pin of the component `component` on one side.
    Toeprint { bottom: bool, component: usize, pin: usize },
    Via,
    Trace,
    Plane,
}

/// A feature of a layer, named by `eda/data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureRef {
    /// `C` (copper), `L` (laminate) or `H` (hole).
    pub class: String,
    pub layer: String,
    pub feature: usize,
}

/// A component package of `eda/data`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Package {
    pub name: String,
    pub pitch: Nm,
    pub min: Point,
    pub max: Point,
    pub attributes: Attributes,
    pub outlines: Vec<Outline>,
    pub pins: Vec<PackagePin>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PackagePin {
    pub name: String,
    /// `T` through hole, `B` blind or `S` surface.
    pub kind: String,
    pub at: Point,
    pub outlines: Vec<Outline>,
}

/// A package or pin outline record.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    Rect { lower_left: Point, width: Nm, height: Nm },
    Circle { center: Point, radius: Nm },
    Square { center: Point, half_side: Nm },
    Contour(Contour),
}

/// Read the ODB++ job at `path`, a job directory or an archive of one.
pub fn read_job(path: &Path) -> Result<Job, ImportError> {
    read_job_with(path, &Limits::default())
}

/// [`read_job`] with the caller's bounds.
pub fn read_job_with(path: &Path, limits: &Limits) -> Result<Job, ImportError> {
    let io = |e: std::io::Error| ImportError(format!("{}: {e}", path.display()));
    let mut files = Files::new(*limits);
    if std::fs::metadata(path).map_err(io)?.is_dir() {
        files.walk(path, "", 0)?;
    } else {
        let file = std::fs::File::open(path).map_err(io)?;
        let data = bounded(file, limits.archive_bytes, "archive")?;
        files.unpack(&data)?;
    }
    parse_job(files.rooted()?)
}

fn err<T>(message: impl Into<String>) -> Result<T, ImportError> {
    Err(ImportError(message.into()))
}

fn bounded(reader: impl Read, limit: u64, what: &str) -> Result<Vec<u8>, ImportError> {
    let mut out = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| ImportError(format!("{what}: {e}")))?;
    if out.len() as u64 > limit {
        return err(format!("{what}: larger than {limit} bytes"));
    }
    Ok(out)
}

/// The files of a job, keyed by lower-case `/` separated path.
struct Files {
    limits: Limits,
    map: BTreeMap<String, Vec<u8>>,
    entries: usize,
    total: u64,
}

/// Check an archive entry's path and return it lower-cased, without `.` parts.
fn safe_path(raw: &str) -> Result<String, ImportError> {
    let parts: Vec<&str> = raw.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    let unsafe_part = |p: &&str| *p == ".." || p.contains(['\\', ':', '\0']);
    if raw.starts_with('/') || parts.len() > MAX_DEPTH || parts.iter().any(unsafe_part) {
        return err(format!("unsafe path in job: {raw:?}"));
    }
    Ok(parts.join("/").to_lowercase())
}

impl Files {
    fn new(limits: Limits) -> Self {
        Self {
            limits,
            map: BTreeMap::new(),
            entries: 0,
            total: 0,
        }
    }

    fn count(&mut self) -> Result<(), ImportError> {
        self.entries += 1;
        if self.entries > self.limits.entries {
            return err(format!("job has more than {} entries", self.limits.entries));
        }
        Ok(())
    }

    /// How much the next file may hold.
    fn room(&self) -> u64 {
        self.limits.file_bytes.min(self.limits.total_bytes - self.total)
    }

    fn add(&mut self, path: String, data: Vec<u8>) -> Result<(), ImportError> {
        if data.len() as u64 > self.room() {
            return err(format!("{path}: job exceeds the size limit"));
        }
        self.total += data.len() as u64;
        if self.map.insert(path.clone(), data).is_some() {
            return err(format!("{path}: present more than once"));
        }
        Ok(())
    }

    fn walk(&mut self, dir: &Path, prefix: &str, depth: usize) -> Result<(), ImportError> {
        let io = |e: std::io::Error| ImportError(format!("{}: {e}", dir.display()));
        if depth >= MAX_DEPTH {
            return err(format!("{}: nested too deeply", dir.display()));
        }
        for entry in std::fs::read_dir(dir).map_err(io)? {
            let entry = entry.map_err(io)?;
            self.count()?;
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy().to_lowercase());
            let kind = entry.file_type().map_err(io)?;
            if kind.is_dir() {
                self.walk(&entry.path(), &format!("{name}/"), depth + 1)?;
            } else if kind.is_file() {
                let file = std::fs::File::open(entry.path()).map_err(io)?;
                let data = bounded(file, self.room(), &name)?;
                self.add(name, data)?;
            } else {
                return err(format!("{name}: links and special files are not read"));
            }
        }
        Ok(())
    }

    fn unpack(&mut self, data: &[u8]) -> Result<(), ImportError> {
        let limit = self.limits.total_bytes.saturating_add(self.limits.archive_bytes);
        if data.starts_with(b"PK") {
            self.zip(data)
        } else if data.starts_with(&[0x1f, 0x8b]) {
            let tar = bounded(MultiGzDecoder::new(data), limit, "gzip stream")?;
            self.tar(&tar)
        } else if data.starts_with(&[0x1f, 0x9d]) {
            self.tar(&unlzw(data, limit)?)
        } else {
            self.tar(data)
        }
    }

    fn tar(&mut self, data: &[u8]) -> Result<(), ImportError> {
        let text = |b: &[u8]| {
            let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
            String::from_utf8_lossy(&b[..end]).into_owned()
        };
        let octal = |b: &[u8]| usize::from_str_radix(text(b).trim(), 8).ok();
        let mut pos = 0;
        let mut long_name: Option<String> = None;
        let mut seen = false;
        while let Some(header) = data.get(pos..pos + 512) {
            if header.iter().all(|&b| b == 0) {
                break;
            }
            let sum: usize = header
                .iter()
                .enumerate()
                .map(|(i, &b)| if (148..156).contains(&i) { 32 } else { usize::from(b) })
                .sum();
            if octal(&header[148..156]) != Some(sum) {
                return err("not a zip or tar archive, or a damaged one");
            }
            let size = octal(&header[124..136])
                .ok_or_else(|| ImportError("tar entry with an unreadable size".into()))?;
            let body = (pos + 512)
                .checked_add(size)
                .and_then(|end| data.get(pos + 512..end))
                .ok_or_else(|| ImportError("truncated tar archive".into()))?;
            pos += 512 + size.div_ceil(512) * 512;
            seen = true;
            self.count()?;
            let kind = header[156];
            match kind {
                // GNU long name and POSIX extended header name the next entry.
                b'L' => long_name = Some(text(body)),
                b'x' => {
                    let records = String::from_utf8_lossy(body);
                    let path = records.lines().find_map(|l| l.split_once(' ')?.1.strip_prefix("path="));
                    if let Some(path) = path {
                        long_name = Some(path.to_string());
                    }
                }
                b'g' => {}
                _ => {
                    let raw = long_name.take().unwrap_or_else(|| {
                        let name = text(&header[..100]);
                        let prefix = text(&header[345..500]);
                        if &header[257..263] == b"ustar\0" && !prefix.is_empty() {
                            format!("{prefix}/{name}")
                        } else {
                            name
                        }
                    });
                    let path = safe_path(&raw)?;
                    match kind {
                        b'0' | b'7' | 0 if !raw.ends_with('/') => self.add(path, body.to_vec())?,
                        b'0' | b'5' | 0 => {}
                        _ => return err(format!("{raw:?}: links and special files are not read")),
                    }
                }
            }
        }
        if !seen {
            return err("empty or unrecognised archive");
        }
        Ok(())
    }

    fn zip(&mut self, data: &[u8]) -> Result<(), ImportError> {
        let bad = || ImportError("damaged or unsupported zip archive".into());
        let u16_at = |p: usize| {
            let b = data.get(p..p + 2).ok_or_else(bad)?;
            Ok::<_, ImportError>(usize::from(u16::from_le_bytes([b[0], b[1]])))
        };
        let u32_at = |p: usize| Ok::<_, ImportError>(u16_at(p)? | (u16_at(p + 2)? << 16));
        // The end record is 22 bytes plus a comment of at most 65535.
        let last = data.len().checked_sub(22).ok_or_else(bad)?;
        let end = (last.saturating_sub(65_535)..=last)
            .rev()
            .find(|&p| data[p..].starts_with(b"PK\x05\x06"))
            .ok_or_else(bad)?;
        let count = u16_at(end + 10)?;
        let mut pos = u32_at(end + 16)?;
        if count == 0xffff || pos == 0xffff_ffff {
            return err("zip64 archives are not supported");
        }
        for _ in 0..count {
            if !data.get(pos..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
                return Err(bad());
            }
            let (made_by, flags, method) = (u16_at(pos + 4)?, u16_at(pos + 8)?, u16_at(pos + 10)?);
            let (crc, packed, size) = (u32_at(pos + 16)?, u32_at(pos + 20)?, u32_at(pos + 24)?);
            let (name_len, extra_len, comment_len) =
                (u16_at(pos + 28)?, u16_at(pos + 30)?, u16_at(pos + 32)?);
            let mode = u32_at(pos + 38)? >> 16;
            let local = u32_at(pos + 42)?;
            let name = data.get(pos + 46..pos + 46 + name_len).ok_or_else(bad)?;
            let raw = String::from_utf8_lossy(name).into_owned();
            pos += 46 + name_len + extra_len + comment_len;
            self.count()?;
            let path = safe_path(&raw)?;
            // Unix permissions of a symbolic link.
            if made_by >> 8 == 3 && mode & 0o170_000 == 0o120_000 {
                return err(format!("{raw:?}: links and special files are not read"));
            }
            if raw.ends_with('/') {
                continue;
            }
            if flags & 1 != 0 {
                return err(format!("{raw:?}: encrypted"));
            }
            if !data.get(local..).is_some_and(|d| d.starts_with(b"PK\x03\x04")) {
                return Err(bad());
            }
            let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
            let body = data.get(start..start + packed).ok_or_else(bad)?;
            let room = self.room();
            if size as u64 > room {
                return err(format!("{path}: job exceeds the size limit"));
            }
            let content = match method {
                0 => bounded(body, room, &path)?,
                8 => bounded(DeflateDecoder::new(body), room, &path)?,
                _ => return err(format!("{raw:?}: unsupported zip compression {method}")),
            };
            let mut check = flate2::Crc::new();
            check.update(&content);
            if content.len() != size || check.sum() as usize != crc {
                return err(format!("{raw:?}: size or checksum does not match"));
            }
            self.add(path, content)?;
        }
        Ok(())
    }

    /// Strip the folder that holds `matrix/matrix`, and expand compressed `.Z` files.
    fn rooted(self) -> Result<BTreeMap<String, Vec<u8>>, ImportError> {
        let mut roots: Vec<&str> = self
            .map
            .keys()
            .filter_map(|k| k.strip_suffix("matrix/matrix"))
            .filter(|p| p.is_empty() || p.ends_with('/'))
            .collect();
        roots.sort_by_key(|r| r.len());
        let Some(root) = roots.first().map(|r| r.to_string()) else {
            return err("not an ODB++ job: no matrix/matrix file");
        };
        if roots.get(1).is_some_and(|r| r.len() == root.len()) {
            return err("the archive holds more than one job");
        }
        let mut out = BTreeMap::new();
        let mut total = self.total;
        for (path, mut data) in self.map {
            let Some(mut path) = path.strip_prefix(&root).map(str::to_string) else {
                continue;
            };
            if let Some(stem) = path.strip_suffix(".z")
                && data.starts_with(&[0x1f, 0x9d])
            {
                path = stem.to_string();
                let limit = self.limits.file_bytes.min(self.limits.total_bytes.saturating_sub(total));
                data = unlzw(&data, limit)?;
                total += data.len() as u64;
            }
            if out.insert(path.clone(), data).is_some() {
                return err(format!("{path}: present more than once"));
            }
        }
        Ok(out)
    }
}

/// Decompress a Unix `compress` (`.Z`) stream, which ODB++ allows for large files.
fn unlzw(data: &[u8], limit: u64) -> Result<Vec<u8>, ImportError> {
    const CLEAR: usize = 256;
    let bad = || ImportError("damaged .Z stream".into());
    let flags = *data.get(2).ok_or_else(bad)?;
    let max_bits = usize::from(flags & 0x1f);
    let block = flags & 0x80 != 0;
    if !(9..=16).contains(&max_bits) {
        return Err(bad());
    }
    let body = &data[3..];
    let first = if block { CLEAR + 1 } else { CLEAR };
    let mut prefix = vec![0u16; 1 << max_bits];
    let mut suffix = vec![0u8; 1 << max_bits];
    let (mut bits, mut next, mut bit, mut group) = (9, first, 0, 0);
    let mut previous: Option<(usize, u8)> = None;
    let mut out = Vec::new();
    let mut word = Vec::new();
    // Codes are written in groups of eight; a change of width starts at the next group.
    let skip = |bit: usize, group: usize, bits: usize| group + (bit - group).div_ceil(bits * 8) * bits * 8;
    loop {
        if next > (1 << bits) - 1 && bits < max_bits {
            bit = skip(bit, group, bits);
            group = bit;
            bits += 1;
        }
        if bit + bits > body.len() * 8 {
            return Ok(out);
        }
        let mut code = 0;
        for i in 0..bits {
            code |= usize::from((body[(bit + i) / 8] >> ((bit + i) % 8)) & 1) << i;
        }
        bit += bits;
        if block && code == CLEAR {
            bit = skip(bit, group, bits);
            group = bit;
            (bits, next, previous) = (9, first, None);
            continue;
        }
        word.clear();
        let mut at = code;
        if let Some((_, head)) = previous {
            // A code not yet in the table repeats the previous word plus its first byte.
            if code == next {
                word.push(head);
                at = previous.map_or(0, |p| p.0);
            } else if code > next {
                return Err(bad());
            }
        } else if code >= 256 {
            return Err(bad());
        }
        while at >= 256 {
            if at >= next || word.len() > 1 << max_bits {
                return Err(bad());
            }
            word.push(suffix[at]);
            at = usize::from(prefix[at]);
        }
        let head = at as u8;
        word.push(head);
        if (out.len() + word.len()) as u64 > limit {
            return err(format!(".Z stream expands to more than {limit} bytes"));
        }
        out.extend(word.iter().rev());
        if let Some((last, _)) = previous
            && next < 1 << max_bits
        {
            prefix[next] = last as u16;
            suffix[next] = head;
            next += 1;
        }
        previous = Some((code, head));
    }
}

/// Exact decimal to integer: `text` times `scale`, rounded half away from zero.
fn scaled(text: &str, scale: i128) -> Option<i64> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = whole.bytes().chain(fraction.bytes()).all(|b| b.is_ascii_digit());
    if !all_digits || (whole.is_empty() && fraction.is_empty()) || whole.len() > 15 {
        return None;
    }
    // Digits past the eighteenth cannot change a nanometre.
    let fraction = &fraction[..fraction.len().min(18)];
    let mut value: i128 = 0;
    for b in whole.bytes().chain(fraction.bytes()) {
        value = value * 10 + i128::from(b - b'0');
    }
    let divisor = 10i128.pow(fraction.len() as u32);
    let result = value.checked_mul(scale)?.checked_add(divisor / 2)? / divisor;
    if result > MAX_NM {
        return None;
    }
    i64::try_from(if negative { -result } else { result }).ok()
}

/// The unit system of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Units {
    Mm,
    Inch,
}

impl Units {
    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_uppercase().as_str() {
            "MM" => Some(Self::Mm),
            "INCH" => Some(Self::Inch),
            _ => None,
        }
    }

    /// Nanometres per coordinate unit.
    fn coordinate(self) -> i128 {
        match self {
            Self::Mm => 1_000_000,
            Self::Inch => 25_400_000,
        }
    }

    /// Nanometres per symbol or tool size unit (micrometre or mil).
    fn size(self) -> i128 {
        match self {
            Self::Mm => 1_000,
            Self::Inch => 25_400,
        }
    }
}

/// The standard symbol families with parameters that have no shape of their own, with the kind of
/// each parameter: `l` length, `a` angle, `n` count. Longest prefixes first.
const PARAMETRIC: [(&str, &str); 18] = [
    ("oblong_ths", "llanll"),
    ("donut_rc", "lll"),
    ("donut_sr", "ll"),
    ("donut_o", "lll"),
    ("donut_r", "ll"),
    ("donut_s", "ll"),
    ("s_ths", "llanl"),
    ("s_tho", "llanl"),
    ("s_thr", "llanl"),
    ("sr_ths", "llanl"),
    ("rc_ths", "llanll"),
    ("rc_tho", "llanll"),
    ("o_ths", "llanll"),
    ("o_th", "llanll"),
    ("moire", "llnlla"),
    ("thr", "llanl"),
    ("ths", "llanl"),
    ("hole", "lnll"),
];

/// Standard symbol families that are recognised by name but whose parameters are not read.
const UNSUPPORTED: [&str; 8] = [
    "radhplate", "rhplate", "fhplate", "hplate", "dshape", "cross", "dogbone", "dpack",
];

/// The geometry of a standard symbol name, or `None` if the name is not a standard one. `unit` is
/// the number of nanometres per unit of the name's numbers.
fn standard_symbol(name: &str, unit: i128) -> Option<SymbolShape> {
    use SymbolShape as S;
    let len = |t: &str| scaled(t, unit).filter(|v| *v >= 0);
    // Exactly `N` lengths separated by `x`.
    fn split<const N: usize>(text: &str, len: impl Fn(&str) -> Option<i64>) -> Option<[i64; N]> {
        let values: Vec<i64> = text.split('x').map(len).collect::<Option<_>>()?;
        values.try_into().ok()
    }
    // `rect` and `s` may round (`xr`) or chamfer (`xc`) some corners.
    let cornered = |width: i64, height: i64, chamfered: bool, tail: &str| {
        let (size, which) = tail.split_once('x').unwrap_or((tail, "1234"));
        let mut corners = 0;
        for c in which.chars() {
            corners |= 1 << c.to_digit(10).filter(|d| (1..=4).contains(d))?.checked_sub(1)?;
        }
        let size = len(size)?;
        Some(if chamfered {
            S::ChamferedRect { width, height, chamfer: size, corners }
        } else {
            S::RoundedRect { width, height, radius: size, corners }
        })
    };

    // Before the other families: `rhplate` and `radhplate` would otherwise be read as `r`.
    let numbered = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    if let Some(family) = UNSUPPORTED.into_iter().find(|f| name.strip_prefix(f).is_some_and(numbered)) {
        return Some(S::Unsupported { family: family.to_string() });
    }
    for (family, kinds) in PARAMETRIC {
        let Some(rest) = name.strip_prefix(family) else {
            continue;
        };
        if !numbered(rest) {
            continue;
        }
        // Drill holes end in a plating status letter; oblong thermals in `r` or `s`.
        let params = rest
            .split('x')
            .enumerate()
            .map(|(i, t)| {
                if let ("oblong_ths", "r" | "s") = (family, t) {
                    return Some(i64::from(t == "r"));
                }
                if let ("hole", 1, "p" | "n" | "v") = (family, i, t) {
                    return Some(i64::from(t.as_bytes()[0]));
                }
                match kinds.as_bytes().get(i).copied().unwrap_or(b'l') {
                    b'a' => scaled(t, 1000),
                    b'n' => t.parse().ok(),
                    _ => len(t),
                }
            })
            .collect::<Option<Vec<_>>>()?;
        let optional = usize::from(family == "oblong_ths" || family.starts_with("rc_t"));
        return (params.len() >= kinds.len() && params.len() <= kinds.len() + optional)
            .then(|| S::Parametric { family: family.to_string(), params });
    }
    if let Some(rest) = name.strip_prefix("rect") {
        let mut parts = rest.splitn(3, 'x');
        let (width, height) = (len(parts.next()?)?, len(parts.next()?)?);
        return match parts.next() {
            None => Some(S::Rect { width, height }),
            Some(tail) => {
                let chamfered = tail.starts_with('c');
                let tail = tail.strip_prefix(['r', 'c'])?;
                cornered(width, height, chamfered, tail)
            }
        };
    }
    if let Some(rest) = name.strip_prefix("oval_h") {
        let [width, height] = split(rest, len)?;
        return Some(S::HalfOval { width, height });
    }
    if let Some(rest) = name.strip_prefix("oval") {
        let [width, height] = split(rest, len)?;
        return Some(S::Oval { width, height });
    }
    if let Some(rest) = name.strip_prefix("di") {
        let [width, height] = split(rest, len)?;
        return Some(S::Diamond { width, height });
    }
    if let Some(rest) = name.strip_prefix("oct") {
        let [width, height, corner] = split(rest, len)?;
        return Some(S::Octagon { width, height, corner });
    }
    if let Some(rest) = name.strip_prefix("hex_l") {
        let [width, height, corner] = split(rest, len)?;
        return Some(S::HexagonLong { width, height, corner });
    }
    if let Some(rest) = name.strip_prefix("hex_s") {
        let [width, height, corner] = split(rest, len)?;
        return Some(S::HexagonShort { width, height, corner });
    }
    if let Some(rest) = name.strip_prefix("tri") {
        let [base, height] = split(rest, len)?;
        return Some(S::Triangle { base, height });
    }
    if let Some(rest) = name.strip_prefix("el") {
        let [width, height] = split(rest, len)?;
        return Some(S::Ellipse { width, height });
    }
    if let Some(rest) = name.strip_prefix("bfr") {
        return Some(S::ButterflyRound { diameter: len(rest)? });
    }
    if let Some(rest) = name.strip_prefix("bfs") {
        return Some(S::ButterflySquare { side: len(rest)? });
    }
    if let Some(rest) = name.strip_prefix("null") {
        return len(rest).map(|_| S::Null);
    }
    if let Some(rest) = name.strip_prefix('r') {
        return Some(S::Round { diameter: len(rest)? });
    }
    if let Some(rest) = name.strip_prefix('s') {
        return match rest.split_once('x') {
            None => Some(S::Square { side: len(rest)? }),
            Some((side, tail)) => {
                let side = len(side)?;
                let chamfered = tail.starts_with('c');
                cornered(side, side, chamfered, tail.strip_prefix(['r', 'c'])?)
            }
        };
    }
    None
}

/// Collects losses, one entry per file and item however often it recurs.
struct Losses {
    report: ImportReport,
    seen: BTreeSet<(String, String)>,
}

impl Losses {
    fn drop(&mut self, file: &str, line: usize, item: &str, reason: &str) {
        let item: String = item.chars().take(80).collect();
        if self.seen.insert((file.to_string(), item.clone())) {
            let location = SourceLocation {
                file: Some(file.to_string()),
                line: (line > 0).then_some(line),
                ..SourceLocation::default()
            };
            self.report.drop_object(item, location, reason);
        }
    }
}

/// A text file of the job being read line by line.
struct Reader<'a> {
    file: &'a str,
    lines: std::iter::Enumerate<std::str::Lines<'a>>,
    line: usize,
    units: Units,
    names: BTreeMap<String, String>,
    texts: BTreeMap<String, String>,
    /// Bytes of attribute names and values that records may still copy out of the two tables, so
    /// that a long entry used by many records cannot exhaust memory.
    room: usize,
}

impl<'a> Reader<'a> {
    fn new(file: &'a str, text: &'a str, units: Units) -> Self {
        Self {
            file,
            lines: text.lines().enumerate(),
            line: 0,
            units,
            names: BTreeMap::new(),
            texts: BTreeMap::new(),
            room: text.len().saturating_mul(16).saturating_add(1 << 20),
        }
    }

    /// The next record. Blank lines, comments, units and attribute tables are consumed here.
    fn record(&mut self) -> Option<&'a str> {
        for (index, line) in self.lines.by_ref() {
            self.line = index + 1;
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(units) = line.strip_prefix("UNITS=").or_else(|| line.strip_prefix("U ")) {
                if let Some(units) = Units::parse(units) {
                    self.units = units;
                }
                continue;
            }
            if let Some((index, name)) = line.strip_prefix('@').and_then(|e| e.split_once(' ')) {
                self.names.insert(index.to_string(), name.trim().to_string());
                continue;
            }
            if let Some(entry) = line.strip_prefix('&') {
                let (index, text) = entry.split_once(' ').unwrap_or((entry, ""));
                self.texts.insert(index.to_string(), text.to_string());
                continue;
            }
            return Some(line);
        }
        None
    }

    fn fail<T>(&self, what: &str) -> Result<T, ImportError> {
        err(format!("{}:{}: {what}", self.file, self.line))
    }

    fn word<'t>(&self, words: &[&'t str], i: usize) -> Result<&'t str, ImportError> {
        match words.get(i) {
            Some(w) => Ok(w),
            None => self.fail("record is too short"),
        }
    }

    fn length(&self, words: &[&str], i: usize) -> Result<Nm, ImportError> {
        match scaled(self.word(words, i)?, self.units.coordinate()) {
            Some(v) => Ok(v),
            None => self.fail("not a length, or out of range"),
        }
    }

    fn point(&self, words: &[&str], i: usize) -> Result<Point, ImportError> {
        Ok(Point {
            x: self.length(words, i)?,
            y: self.length(words, i + 1)?,
        })
    }

    /// A rotation or factor: `nan` and `inf` are refused.
    fn real(&self, words: &[&str], i: usize) -> Result<f64, ImportError> {
        match self.number::<f64>(words, i)? {
            v if v.is_finite() => Ok(v),
            _ => self.fail("not a number"),
        }
    }

    fn number<T: std::str::FromStr>(&self, words: &[&str], i: usize) -> Result<T, ImportError> {
        match self.word(words, i)?.parse() {
            Ok(v) => Ok(v),
            Err(_) => self.fail("not a number"),
        }
    }

    /// An orientation: 0 to 7 (quarter turns, 4 and up mirrored), or 8 or 9 followed by an angle.
    /// Returns the rotation, whether mirrored and the number of words used.
    fn orientation(&self, words: &[&str], i: usize) -> Result<(f64, bool, usize), ImportError> {
        match self.number::<u8>(words, i)? {
            n @ 0..=7 => Ok((f64::from(n % 4) * 90.0, n >= 4, 1)),
            n @ (8 | 9) => Ok((self.real(words, i + 1)?, n == 9, 2)),
            _ => self.fail("unknown orientation"),
        }
    }

    /// Decode the `;0=1,2;ID=7` tail of a record.
    fn attributes(&mut self, tail: &str) -> Result<Attributes, ImportError> {
        let list = tail.split(';').next().unwrap_or("");
        let mut out = Attributes::new();
        for item in list.split(',').map(str::trim) {
            if item.is_empty() || item.starts_with("ID=") {
                continue;
            }
            let (index, value) = item.split_once('=').unwrap_or((item, ""));
            let name = self.names.get(index).map_or(index, String::as_str);
            let text = TEXT_ATTRIBUTES.contains(&name).then(|| self.texts.get(value));
            let value = text.flatten().map_or(value, String::as_str);
            let Some(room) = self.room.checked_sub(name.len() + value.len()) else {
                return self.fail("attributes expand to more than the file's size allows");
            };
            let (name, value) = (name.to_string(), value.to_string());
            self.room = room;
            out.insert(name, value);
        }
        Ok(out)
    }

    /// Split a record into its words and its decoded attributes.
    fn split(&mut self, record: &'a str) -> Result<(Vec<&'a str>, Attributes), ImportError> {
        let (head, tail) = record.split_once(';').unwrap_or((record, ""));
        Ok((head.split_whitespace().collect(), self.attributes(tail)?))
    }

    /// Read the rest of a contour that begins with the `OB` record in `words`.
    fn contour(&mut self, words: &[&str]) -> Result<Contour, ImportError> {
        let start = self.point(words, 1)?;
        let hole = words.get(3) == Some(&"H");
        let mut segments = Vec::new();
        while let Some(record) = self.record() {
            let w: Vec<&str> = record.split_whitespace().collect();
            match w[0] {
                "OS" => segments.push(Segment { to: self.point(&w, 1)?, arc: None }),
                "OC" => {
                    let clockwise = self.word(&w, 5)? == "Y";
                    let arc = Some((self.point(&w, 3)?, clockwise));
                    segments.push(Segment { to: self.point(&w, 1)?, arc });
                }
                "OE" => return Ok(Contour { hole, start, segments }),
                _ => return self.fail("expected OS, OC or OE"),
            }
        }
        self.fail("contour is not closed by OE")
    }
}

/// The symbols and features of a features file.
fn parse_features(
    mut r: Reader<'_>,
    losses: &mut Losses,
) -> Result<(Vec<Symbol>, Vec<Feature>), ImportError> {
    let mut table: BTreeMap<usize, Symbol> = BTreeMap::new();
    let mut symbols: Vec<Symbol> = Vec::new();
    let mut slots: BTreeMap<usize, usize> = BTreeMap::new();
    let mut features = Vec::new();
    let mut declared = None;
    let file = r.file;
    // Position in `symbols` of the symbol numbered `number` in the file.
    let mut slot = |r: &Reader<'_>, table: &BTreeMap<usize, Symbol>, symbols: &mut Vec<Symbol>, number| {
        if let Some(&at) = slots.get(&number) {
            return Ok(at);
        }
        let Some(symbol) = table.get(&number) else {
            return r.fail("refers to a symbol that is not declared");
        };
        symbols.push(symbol.clone());
        slots.insert(number, symbols.len() - 1);
        Ok(symbols.len() - 1)
    };
    while let Some(record) = r.record() {
        if let Some(rest) = record.strip_prefix('$') {
            let w: Vec<&str> = rest.split_whitespace().collect();
            let number = r.number(&w, 0)?;
            let name = r.word(&w, 1)?;
            let unit = match w.get(2) {
                Some(&"M") => Units::Mm,
                Some(&"I") => Units::Inch,
                _ => r.units,
            };
            let shape = standard_symbol(name, unit.size()).unwrap_or(SymbolShape::Unknown);
            table.insert(number, Symbol { name: name.to_string(), shape });
            continue;
        }
        // Identifier records name the file or object; nothing refers to them here.
        if record.starts_with("ID=") {
            continue;
        }
        let (w, attributes) = r.split(record)?;
        let Some(&tag) = w.first() else { continue };
        let (kind, polarity) = match tag {
            "F" => {
                declared = Some(r.number::<usize>(&w, 1)?);
                continue;
            }
            "L" => {
                let kind = FeatureKind::Line {
                    from: r.point(&w, 1)?,
                    to: r.point(&w, 3)?,
                    symbol: slot(&r, &table, &mut symbols, r.number(&w, 5)?)?,
                };
                (kind, r.word(&w, 6)?)
            }
            "P" => {
                // `-1 <symbol> <factor>` in place of the symbol number resizes it.
                let (number, resize, at) = if r.word(&w, 3)? == "-1" {
                    (r.number(&w, 4)?, r.real(&w, 5)?, 6)
                } else {
                    (r.number(&w, 3)?, 1.0, 4)
                };
                let (rotation, mirrored, _) = r.orientation(&w, at + 2)?;
                let kind = FeatureKind::Pad {
                    at: r.point(&w, 1)?,
                    symbol: slot(&r, &table, &mut symbols, number)?,
                    resize,
                    rotation,
                    mirrored,
                };
                (kind, r.word(&w, at)?)
            }
            "A" => {
                let kind = FeatureKind::Arc {
                    from: r.point(&w, 1)?,
                    to: r.point(&w, 3)?,
                    center: r.point(&w, 5)?,
                    symbol: slot(&r, &table, &mut symbols, r.number(&w, 7)?)?,
                    clockwise: r.word(&w, 10)? == "Y",
                };
                (kind, r.word(&w, 8)?)
            }
            "T" => {
                // The string is quoted and may hold spaces and semicolons.
                let (Some(open), Some(close)) = (record.find('\''), record.rfind('\'')) else {
                    return r.fail("text without a quoted string");
                };
                if close <= open {
                    return r.fail("text without a closing quote");
                }
                let w: Vec<&str> = record[..open].split_whitespace().collect();
                let (rotation, mirrored, used) = r.orientation(&w, 5)?;
                let kind = FeatureKind::Text {
                    at: r.point(&w, 1)?,
                    font: r.word(&w, 3)?.to_string(),
                    rotation,
                    mirrored,
                    width: r.length(&w, 5 + used)?,
                    height: r.length(&w, 6 + used)?,
                    text: record[open + 1..close].to_string(),
                };
                let tail = record[close + 1..].split_once(';').map_or("", |t| t.1);
                features.push(Feature {
                    kind,
                    positive: w.get(4) != Some(&"N"),
                    attributes: r.attributes(tail)?,
                });
                continue;
            }
            "S" => {
                let mut contours = Vec::new();
                loop {
                    let Some(record) = r.record() else {
                        return r.fail("surface is not closed by SE");
                    };
                    let w: Vec<&str> = record.split_whitespace().collect();
                    match w[0] {
                        "OB" => contours.push(r.contour(&w)?),
                        "SE" => break,
                        _ => return r.fail("expected OB or SE"),
                    }
                }
                (FeatureKind::Surface { contours }, r.word(&w, 1)?)
            }
            other => {
                losses.drop(file, r.line, &format!("{other} record"), "unsupported feature record");
                continue;
            }
        };
        features.push(Feature { kind, positive: polarity != "N", attributes });
    }
    // Barcodes and the like were reported; only an unexplained difference is news.
    if let Some(declared) = declared
        && declared != features.len()
    {
        let reason = format!("the file declares {declared} features, {} were read", features.len());
        losses.drop(file, 0, "feature count", &reason);
    }
    // Symbols no feature uses are kept after the used ones.
    for number in table.keys() {
        slot(&r, &table, &mut symbols, *number)?;
    }
    Ok((symbols, features))
}

/// The `NAME { KEY=VALUE ... }` blocks of a matrix or tools file.
fn blocks(text: &str) -> Vec<(&str, usize, BTreeMap<&str, &str>)> {
    let mut out = Vec::new();
    let mut open: Option<(&str, usize, BTreeMap<&str, &str>)> = None;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(name) = line.strip_suffix('{') {
            open = Some((name.trim(), index + 1, BTreeMap::new()));
        } else if line == "}" {
            out.extend(open.take());
        } else if let (Some(block), Some((key, value))) = (open.as_mut(), line.split_once('=')) {
            block.2.insert(key.trim(), value.trim());
        }
    }
    out
}

fn parse_tools(text: &str, default: Units) -> Vec<DrillTool> {
    let units = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("UNITS=").and_then(Units::parse))
        .unwrap_or(default);
    blocks(text)
        .into_iter()
        .filter(|b| b.0 == "TOOLS")
        .map(|(_, _, keys)| {
            let size = |key| keys.get(key).and_then(|v| scaled(v, units.size())).unwrap_or(0);
            DrillTool {
                number: keys.get("NUM").and_then(|v| v.parse().ok()).unwrap_or(0),
                kind: keys.get("TYPE").unwrap_or(&"").to_string(),
                finish_size: size("FINISH_SIZE"),
                drill_size: size("DRILL_SIZE"),
            }
        })
        .collect()
}

fn parse_components(
    mut r: Reader<'_>,
    bottom: bool,
    out: &mut Vec<Component>,
    losses: &mut Losses,
) -> Result<(), ImportError> {
    let first = out.len();
    let file = r.file;
    while let Some(record) = r.record() {
        let (w, attributes) = r.split(record)?;
        let Some(&tag) = w.first() else { continue };
        let current = out[first..].last_mut();
        match (tag, current) {
            ("CMP", _) => out.push(Component {
                package: r.number(&w, 1)?,
                at: r.point(&w, 2)?,
                rotation: r.real(&w, 4)?,
                mirrored: r.word(&w, 5)? == "M",
                name: r.word(&w, 6)?.to_string(),
                part: w.get(7..).map_or_else(String::new, |p| p.join(" ")),
                bottom,
                attributes,
                properties: BTreeMap::new(),
                pins: Vec::new(),
            }),
            ("PRP", Some(component)) => {
                let rest = record[3..].trim();
                let (name, value) = rest.split_once(' ').unwrap_or((rest, ""));
                let value = value.split_once('\'').and_then(|v| v.1.rsplit_once('\'')).map_or(value, |v| v.0);
                component.properties.insert(name.to_string(), value.to_string());
            }
            ("TOP", Some(component)) => component.pins.push(Toeprint {
                number: r.number(&w, 1)?,
                at: r.point(&w, 2)?,
                rotation: r.real(&w, 4)?,
                mirrored: r.word(&w, 5)? == "M",
                net: usize::try_from(r.number::<i64>(&w, 6)?).ok(),
                subnet: usize::try_from(r.number::<i64>(&w, 7)?).ok(),
                name: w.get(8..).map_or_else(String::new, |p| p.join(" ")),
            }),
            // Identifier and bill of material header records carry no placement.
            (tag, _) if tag == "ID" || tag.starts_with("ID=") => {}
            (other, _) => {
                losses.drop(file, r.line, &format!("{other} record"), "unsupported component record");
            }
        }
    }
    Ok(())
}

fn parse_eda(
    mut r: Reader<'_>,
    job: &mut Job,
    losses: &mut Losses,
) -> Result<(), ImportError> {
    let mut layers: Vec<String> = Vec::new();
    // Set once a `PKG` record is seen: later `PRP` and outline records belong to packages.
    let mut in_package = false;
    // Set by `FGR`: the `FID` records of a feature group belong to no subnet.
    let mut in_group = false;
    let file = r.file;
    while let Some(record) = r.record() {
        let (w, attributes) = r.split(record)?;
        let Some(&tag) = w.first() else { continue };
        let outline = match tag {
            "HDR" | "PRP" => continue,
            "FGR" => {
                in_group = true;
                losses.drop(file, r.line, "FGR record", "unsupported eda record");
                continue;
            }
            "LYR" => {
                if w.iter().any(|s| s.len() > MAX_NAME) {
                    return r.fail("layer name is too long");
                }
                layers = w[1..].iter().map(|s| s.to_string()).collect();
                continue;
            }
            "NET" => {
                job.nets.push(Net {
                    name: r.word(&w, 1)?.to_string(),
                    attributes,
                    subnets: Vec::new(),
                });
                (in_package, in_group) = (false, false);
                continue;
            }
            "SNT" => {
                let kind = match r.word(&w, 1)? {
                    "TOP" => SubnetKind::Toeprint {
                        bottom: r.word(&w, 2)? == "B",
                        component: r.number(&w, 3)?,
                        pin: r.number(&w, 4)?,
                    },
                    "VIA" => SubnetKind::Via,
                    "TRC" => SubnetKind::Trace,
                    "PLN" => SubnetKind::Plane,
                    _ => return r.fail("unknown subnet type"),
                };
                let Some(net) = job.nets.last_mut() else {
                    return r.fail("subnet before any net");
                };
                net.subnets.push(Subnet { kind, features: Vec::new() });
                continue;
            }
            "FID" if in_group => continue,
            "FID" => {
                let layer: usize = r.number(&w, 2)?;
                let Some(layer) = layers.get(layer).cloned() else {
                    return r.fail("feature id names an unknown layer");
                };
                let id = FeatureRef {
                    class: r.word(&w, 1)?.to_string(),
                    layer,
                    feature: r.number(&w, 3)?,
                };
                let Some(subnet) = job.nets.last_mut().and_then(|n| n.subnets.last_mut()) else {
                    return r.fail("feature id before any subnet");
                };
                subnet.features.push(id);
                continue;
            }
            "PKG" => {
                (in_package, in_group) = (true, false);
                job.packages.push(Package {
                    name: r.word(&w, 1)?.to_string(),
                    pitch: r.length(&w, 2)?,
                    min: r.point(&w, 3)?,
                    max: r.point(&w, 5)?,
                    attributes,
                    outlines: Vec::new(),
                    pins: Vec::new(),
                });
                continue;
            }
            "PIN" => {
                let pin = PackagePin {
                    name: r.word(&w, 1)?.to_string(),
                    kind: r.word(&w, 2)?.to_string(),
                    at: r.point(&w, 3)?,
                    outlines: Vec::new(),
                };
                let Some(package) = job.packages.last_mut() else {
                    return r.fail("pin before any package");
                };
                package.pins.push(pin);
                continue;
            }
            "RC" => Outline::Rect {
                lower_left: r.point(&w, 1)?,
                width: r.length(&w, 3)?,
                height: r.length(&w, 4)?,
            },
            "CR" => Outline::Circle {
                center: r.point(&w, 1)?,
                radius: r.length(&w, 3)?,
            },
            "SQ" => Outline::Square {
                center: r.point(&w, 1)?,
                half_side: r.length(&w, 3)?,
            },
            "CT" | "CE" => continue,
            "OB" => Outline::Contour(r.contour(&w)?),
            other => {
                losses.drop(file, r.line, &format!("{other} record"), "unsupported eda record");
                continue;
            }
        };
        match job.packages.last_mut().filter(|_| in_package) {
            Some(package) => match package.pins.last_mut() {
                Some(pin) => pin.outlines.push(outline),
                None => package.outlines.push(outline),
            },
            None => return r.fail("outline outside a package"),
        }
    }
    Ok(())
}

fn parse_job(files: BTreeMap<String, Vec<u8>>) -> Result<Job, ImportError> {
    let text = |path: &str| files.get(path).map(|d| String::from_utf8_lossy(d));
    let mut losses = Losses {
        report: ImportReport::new("odb++"),
        seen: BTreeSet::new(),
    };
    // Files without their own units use the job's; the format's default is inch.
    let default_units = text("misc/info")
        .and_then(|info| {
            info.lines().find_map(|l| l.trim().strip_prefix("UNITS=").and_then(Units::parse))
        })
        .unwrap_or(Units::Inch);
    let Some(matrix) = text("matrix/matrix") else {
        return err("not an ODB++ job: no matrix/matrix file");
    };

    let mut steps = Vec::new();
    let mut job = Job::default();
    for (kind, line, keys) in blocks(&matrix) {
        let value = |key| keys.get(key).map_or("", |v| *v);
        let name = value("NAME").to_string();
        // Names become path components below, so a name with a separator is refused.
        if name.contains(['/', '\\']) || name == ".." || name.len() > MAX_NAME {
            return err(format!("matrix/matrix:{line}: unsafe name {name:?}"));
        }
        let span = |key| Some(value(key).to_string()).filter(|s| !s.is_empty());
        match kind {
            "STEP" => steps.push(name),
            "LAYER" => job.layers.push(Layer {
                name,
                row: value("ROW").parse().unwrap_or(0),
                context: value("CONTEXT").to_string(),
                kind: value("TYPE").to_string(),
                positive: value("POLARITY") != "NEGATIVE",
                start: span("START_NAME"),
                end: span("END_NAME"),
                ..Layer::default()
            }),
            _ => {}
        }
    }
    job.layers.sort_by_key(|l| l.row);
    // Each row is read from the folder of its name, so a repeated name would copy that folder's
    // contents once per row.
    let mut names = BTreeSet::new();
    if let Some(layer) = job.layers.iter().find(|l| !names.insert(l.name.to_lowercase())) {
        return err(format!("matrix/matrix: layer {:?} is listed twice", layer.name));
    }

    let chosen = steps.iter().position(|s| s.eq_ignore_ascii_case("pcb")).unwrap_or(0);
    let Some(step) = steps.get(chosen) else {
        return err("matrix/matrix lists no step");
    };
    job.step = step.clone();
    for other in steps.iter().filter(|s| *s != step) {
        let item = format!("step {other}");
        losses.drop("matrix/matrix", 0, &item, "only one step is read");
    }
    let root = format!("steps/{}", step.to_lowercase());

    let path = format!("{root}/profile");
    if let Some(text) = text(&path) {
        let (_, features) = parse_features(Reader::new(&path, &text, default_units), &mut losses)?;
        for feature in features {
            match feature.kind {
                FeatureKind::Surface { contours } => job.profile.extend(contours),
                _ => losses.drop(&path, 0, "profile feature", "the profile holds surfaces only"),
            }
        }
    } else {
        losses.drop(&path, 0, "profile", "the step has no profile");
    }

    for layer in &mut job.layers {
        let dir = format!("{root}/layers/{}", layer.name.to_lowercase());
        let path = format!("{dir}/features");
        if let Some(text) = text(&path) {
            let reader = Reader::new(&path, &text, default_units);
            (layer.symbols, layer.features) = parse_features(reader, &mut losses)?;
        }
        if let Some(text) = text(&format!("{dir}/tools")) {
            layer.tools = parse_tools(&text, default_units);
        }
        if layer.kind == "COMPONENT" {
            let path = format!("{dir}/components");
            if let Some(text) = text(&path) {
                let bottom = layer.name.to_ascii_lowercase().ends_with("bot");
                let reader = Reader::new(&path, &text, default_units);
                parse_components(reader, bottom, &mut job.components, &mut losses)?;
            }
        }
    }

    let path = format!("{root}/eda/data");
    if let Some(text) = text(&path) {
        parse_eda(Reader::new(&path, &text, default_units), &mut job, &mut losses)?;
    } else {
        losses.drop(&path, 0, "eda data", "the step has no eda/data, so no nets or packages");
    }
    for component in &job.components {
        if component.package >= job.packages.len() {
            losses.drop(&path, 0, &format!("package of {}", component.name), "no such package");
        }
        if component.pins.iter().any(|p| p.net.is_some_and(|n| n >= job.nets.len())) {
            losses.drop(&path, 0, &format!("nets of {}", component.name), "no such net");
        }
    }

    // Resolve the names that are not standard symbols against the job's own symbols. A user symbol
    // may use further ones; each is read once.
    let mut wanted: Vec<String> = Vec::new();
    for layer in &mut job.layers {
        let path = format!("{root}/layers/{}/features", layer.name.to_lowercase());
        resolve(&mut layer.symbols, &path, &files, &mut wanted, &mut losses);
    }
    while let Some(name) = wanted.pop() {
        if job.user_symbols.contains_key(&name) {
            continue;
        }
        let path = format!("symbols/{name}/features");
        let Some(text) = text(&path) else { continue };
        let reader = Reader::new(&path, &text, default_units);
        let (mut symbols, features) = parse_features(reader, &mut losses)?;
        resolve(&mut symbols, &path, &files, &mut wanted, &mut losses);
        job.user_symbol_tables.insert(name.clone(), symbols);
        job.user_symbols.insert(name, features);
    }

    losses.report.imported_objects = job.layers.iter().map(|l| l.features.len()).sum::<usize>()
        + job.components.len()
        + job.nets.len()
        + job.packages.len();
    job.report = losses.report;
    Ok(job)
}

/// Point the names that the job defines at its own symbols, and report the ones with no geometry.
/// `file` is the features file that declares them.
fn resolve(
    symbols: &mut [Symbol],
    file: &str,
    files: &BTreeMap<String, Vec<u8>>,
    wanted: &mut Vec<String>,
    losses: &mut Losses,
) {
    for symbol in symbols {
        let reason = match &symbol.shape {
            SymbolShape::Unknown => "not a standard symbol and not defined by the job".to_string(),
            SymbolShape::Unsupported { family } => {
                format!("standard symbol family {family} is not supported")
            }
            _ => continue,
        };
        let name = symbol.name.to_lowercase();
        if files.contains_key(&format!("symbols/{name}/features")) {
            symbol.shape = SymbolShape::User;
            wanted.push(name);
        } else {
            losses.drop(file, 0, &format!("symbol {}", symbol.name), &reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_convert_exactly() {
        let mm = Units::Mm.coordinate();
        assert_eq!(scaled("110.49", mm), Some(110_490_000));
        assert_eq!(scaled("-0.000001", mm), Some(-1));
        assert_eq!(scaled(".5", mm), Some(500_000));
        assert_eq!(scaled("0.1", Units::Inch.coordinate()), Some(2_540_000));
        assert_eq!(scaled("10", Units::Inch.size()), Some(254_000));
        for bad in ["", ".", "1e3", "nan", "inf", "1.2.3", "99999999999999999", "20000000000"] {
            assert_eq!(scaled(bad, mm), None, "{bad}");
        }
    }

    #[test]
    fn every_standard_symbol_family_is_recognised() {
        for name in [
            "r100", "s100", "rect200x100", "rect200x100xr25", "rect200x100xc25x13", "s100xr10",
            "s100xc10x4", "oval200x100", "oval_h200x100", "di200x100", "oct200x100x20",
            "hex_l200x100x20", "hex_s200x100x20", "tri100x80", "el200x100", "bfr100", "bfs100",
            "donut_r200x100", "donut_s200x100", "donut_sr200x100", "donut_rc200x100x20",
            "donut_o200x100x20", "thr200x100x45x4x20", "ths200x100x45x4x20",
            "s_ths200x100x45x4x20", "s_tho200x100x45x4x20", "s_thr200x100x45x4x20",
            "sr_ths200x100x45x4x20", "rc_ths200x100x45x4x20x10", "rc_tho200x100x45x4x20x10",
            "o_th200x100x45x4x20x10", "oblong_ths200x100x45x4x20x10xr", "moire10x10x3x2x200x0",
            "hole100xpx5x5", "null0", "hplate200x100x20", "rhplate200x100x20",
            "fhplate200x100x20x20", "radhplate200x100x20", "dshape200x100x20",
            "cross200x200x20x20x100x100xr", "dogbone200x200x20x20x100x100xr",
            "dpack200x100x20x20x2x2",
        ] {
            assert!(standard_symbol(name, 1000).is_some(), "{name}");
        }
        for name in ["r", "rx1", "rect100", "logo", "s100x1", "rect1x2xr3x5", "thr1x2", "r-5"] {
            assert_eq!(standard_symbol(name, 1000), None, "{name}");
        }
        assert_eq!(
            standard_symbol("rect200x100xr25x13", 1000),
            Some(SymbolShape::RoundedRect { width: 200_000, height: 100_000, radius: 25_000, corners: 0b101 })
        );
    }

    #[test]
    fn compress_streams_expand_and_are_bounded() {
        // Nine-bit codes packed least significant bit first: 'a', 'b', the new code 257 ("ab")
        // and 259, which is used before the table holds it.
        let mut stream = vec![0x1f, 0x9d, 0x90];
        let (mut acc, mut have) = (0u32, 0);
        for code in [97u32, 98, 257, 259] {
            acc |= code << have;
            have += 9;
            while have >= 8 {
                stream.push(acc as u8);
                acc >>= 8;
                have -= 8;
            }
        }
        stream.push(acc as u8);
        assert_eq!(unlzw(&stream, 100).unwrap(), b"abababa");
        assert!(unlzw(&stream, 3).is_err());
        assert!(unlzw(&[0x1f, 0x9d], 10).is_err());
    }
}
