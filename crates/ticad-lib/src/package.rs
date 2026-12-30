//! Import of a downloaded library package (T3.160, REQ_LIB_106, ARCH_LIB_007): a local ZIP archive
//! holding a footprint, a 3D model and metadata is filed into a native library in one action.
//!
//! Where an archive keeps each is data: `data/package_layouts.toml`, to which the user adds rows.
//! The footprint goes into the library (a foreign one is converted by the reader the caller
//! passes), the model beside it with the footprint's model reference set to it, and the metadata
//! into the footprint's fields. Everything is checked and prepared before anything is written.
//! A footprint's model is the one it references, else the one named like it, else the only one;
//! a model that several footprints use is stored once, and what is written is limited.
//!
//! Archive entries are never extracted under their own paths: the names written are footprint
//! names, checked to be one path component. An archive with an entry that names a place outside
//! itself, or that exceeds the size limits, is refused as a whole.

use crate::library::{LibError, Library};
use crate::ops::{check_editable, check_name, temp_beside, write_files};
use crate::pretty::{PrettyLibrary, new_footprint_text};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use ticad_model::Footprint;
use ticad_sexpr::{FormatMode, Sexpr};

const MAX_ARCHIVE_BYTES: u64 = 256 << 20;
const MAX_ENTRY_BYTES: u64 = 64 << 20;
const MAX_TOTAL_BYTES: u64 = 512 << 20;
/// The most that an import writes, as a request's `max_bytes` normally sets it.
pub const MAX_OUTPUT_BYTES: u64 = MAX_TOTAL_BYTES;
/// A larger metadata file is not read.
const MAX_METADATA_BYTES: u64 = 1 << 20;
/// Entries named in the report of an unrecognised archive.
const LISTED: usize = 50;
/// The footprint field that holds the part number.
const PART_NUMBER: &str = "Manufacturer Part Number";

fn bad(message: impl Into<String>) -> LibError {
    LibError::Parse(message.into())
}

/// The metadata keys of each footprint field, in order of preference.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Keys {
    description: Vec<String>,
    keywords: Vec<String>,
    part_number: Vec<String>,
    datasheet: Vec<String>,
}

/// One row of the layout table.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub name: String,
    pub footprint: Vec<String>,
    pub format: String,
    #[serde(default)]
    pub model: Vec<String>,
    #[serde(default)]
    pub metadata: Vec<String>,
}

/// The layouts of library packages, in the order they are tried.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayoutTable {
    keys: Keys,
    #[serde(rename = "layout")]
    pub layouts: Vec<Layout>,
}

impl LayoutTable {
    pub fn parse(text: &str) -> Result<LayoutTable, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// The table ticad ships.
    pub fn builtin() -> LayoutTable {
        LayoutTable::parse(include_str!("../data/package_layouts.toml")).expect("the built-in package layouts parse")
    }

    /// The user's table file.
    pub fn user_path() -> Option<PathBuf> {
        ticad_platform::config_dir().map(|d| d.join("ticad").join("package_layouts.toml"))
    }

    /// The built-in table with the user's rows before it. A file that does not exist adds nothing.
    pub fn with_user(path: Option<&Path>) -> Result<LayoutTable, LibError> {
        let mut table = LayoutTable::builtin();
        let Some(path) = path else { return Ok(table) };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(table),
            Err(e) => return Err(LibError::Io(e).in_file(path)),
        };
        let mut user = LayoutTable::parse(&text).map_err(|e| bad(format!("{}: {e}", path.display())))?;
        user.layouts.append(&mut table.layouts);
        table.layouts = user.layouts;
        for (mine, theirs) in [
            (&mut table.keys.description, user.keys.description),
            (&mut table.keys.keywords, user.keys.keywords),
            (&mut table.keys.part_number, user.keys.part_number),
            (&mut table.keys.datasheet, user.keys.datasheet),
        ] {
            mine.splice(0..0, theirs);
        }
        Ok(table)
    }
}

/// Whether `text` matches `pattern`: `**/` is any number of folders, `*` and `?` stay within one.
fn glob(pattern: &[char], text: &[char]) -> bool {
    // `reach[j]`: the pattern so far matches the first `j` characters of the text.
    let mut reach = vec![false; text.len() + 1];
    reach[0] = true;
    let mut i = 0;
    while i < pattern.len() {
        let mut next = vec![false; text.len() + 1];
        if pattern[i..].starts_with(&['*', '*', '/']) {
            let mut seen = false;
            for j in 0..=text.len() {
                next[j] = reach[j] || (seen && j > 0 && text[j - 1] == '/');
                seen |= reach[j];
            }
            i += 3;
        } else if pattern[i] == '*' {
            for j in 0..=text.len() {
                next[j] = reach[j] || (j > 0 && next[j - 1] && text[j - 1] != '/');
            }
            i += 1;
        } else {
            for j in 1..=text.len() {
                next[j] = reach[j - 1] && (pattern[i] == text[j - 1] || (pattern[i] == '?' && text[j - 1] != '/'));
            }
            i += 1;
        }
        reach = next;
    }
    reach[text.len()]
}

/// The position of the first pattern that matches `name`, without regard to case.
fn rank(patterns: &[String], name: &str) -> Option<usize> {
    let lower = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
    let name = lower(name);
    patterns.iter().position(|p| glob(&lower(p), &name))
}

/// One file of an archive.
struct Entry {
    /// The path inside the archive, `/` separated, checked to stay inside it.
    name: String,
    flags: u16,
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    header: u64,
}

struct Archive {
    bytes: Vec<u8>,
    /// The files, in name order. Folders and hidden files are left out.
    entries: Vec<Entry>,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, LibError> {
    let s = at.checked_add(2).and_then(|end| b.get(at..end)).ok_or_else(|| bad("the archive is truncated"))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, LibError> {
    let s = at.checked_add(4).and_then(|end| b.get(at..end)).ok_or_else(|| bad("the archive is truncated"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// An entry's path, `/` separated, or `None` for one that is not a file to look at. A path that
/// is absolute, names a drive or climbs out of the archive is an error.
fn safe_name(raw: &str) -> Result<Option<String>, LibError> {
    let name = raw.replace('\\', "/");
    let drive = name.as_bytes().get(1) == Some(&b':');
    if name.starts_with('/') || drive || name.split('/').any(|c| c == "..") || name.chars().any(char::is_control) {
        return Err(bad(format!("the archive has an entry with an unsafe path: {raw:?}")));
    }
    if name.is_empty() || name.ends_with('/') {
        return Ok(None);
    }
    let parts: Vec<&str> = name.split('/').filter(|c| !c.is_empty() && *c != ".").collect();
    // Hidden files and the Mac's resource forks are not part of a package.
    let hidden = parts.iter().any(|c| c.starts_with('.') || *c == "__MACOSX");
    Ok((!hidden).then(|| parts.join("/")))
}

impl Archive {
    fn open(path: &Path) -> Result<Archive, LibError> {
        let read = |e| LibError::Io(e).in_file(path);
        let file = std::fs::File::open(path).map_err(read)?;
        let mut bytes = Vec::new();
        file.take(MAX_ARCHIVE_BYTES + 1).read_to_end(&mut bytes).map_err(read)?;
        if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
            return Err(bad(format!("the archive is too large (over {} MiB)", MAX_ARCHIVE_BYTES >> 20)));
        }
        // The end record is 22 bytes and a comment of up to 65535.
        let end = (bytes.len().saturating_sub(22 + 0xffff)..=bytes.len().saturating_sub(22))
            .rev()
            .find(|&i| bytes.get(i..i + 4) == Some(b"PK\x05\x06"))
            .ok_or_else(|| bad("not a ZIP archive"))?;
        let count = u16_at(&bytes, end + 10)?;
        let mut at = u32_at(&bytes, end + 16)?;
        if count == u16::MAX || at == u32::MAX {
            return Err(bad("ZIP64 archives are not read"));
        }
        let mut entries = Vec::new();
        let mut total = 0u64;
        for _ in 0..count {
            let p = at as usize;
            if u32_at(&bytes, p)? != 0x0201_4b50 {
                return Err(bad("the archive's directory is damaged"));
            }
            let name_len = u16_at(&bytes, p + 28)?;
            let skip = 46 + u32::from(name_len) + u32::from(u16_at(&bytes, p + 30)?) + u32::from(u16_at(&bytes, p + 32)?);
            let raw = bytes.get(p + 46..p + 46 + usize::from(name_len)).ok_or_else(|| bad("the archive is truncated"))?;
            let size = u64::from(u32_at(&bytes, p + 24)?);
            total += size;
            if size > MAX_ENTRY_BYTES || total > MAX_TOTAL_BYTES {
                return Err(bad("the archive's contents are too large"));
            }
            if let Some(name) = safe_name(&String::from_utf8_lossy(raw))? {
                entries.push(Entry {
                    name,
                    flags: u16_at(&bytes, p + 8)?,
                    method: u16_at(&bytes, p + 10)?,
                    crc: u32_at(&bytes, p + 16)?,
                    packed: u64::from(u32_at(&bytes, p + 20)?),
                    size,
                    header: u64::from(u32_at(&bytes, p + 42)?),
                });
            }
            at = at.checked_add(skip).ok_or_else(|| bad("the archive's directory is damaged"))?;
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Archive { bytes, entries })
    }

    /// The contents of an entry, no longer than it declares.
    fn read(&self, e: &Entry) -> Result<Vec<u8>, LibError> {
        let fail = |why: &str| bad(format!("{}: {why}", e.name));
        if e.flags & 1 != 0 {
            return Err(fail("the entry is encrypted"));
        }
        let header = usize::try_from(e.header).map_err(|_| fail("the archive is truncated"))?;
        if u32_at(&self.bytes, header)? != 0x0403_4b50 {
            return Err(fail("the entry's header is damaged"));
        }
        let start = header + 30 + usize::from(u16_at(&self.bytes, header + 26)?) + usize::from(u16_at(&self.bytes, header + 28)?);
        let packed = usize::try_from(e.packed)
            .ok()
            .and_then(|n| start.checked_add(n))
            .and_then(|end| self.bytes.get(start..end))
            .ok_or_else(|| fail("the archive is truncated"))?;
        let mut out = Vec::new();
        match e.method {
            0 => out.extend_from_slice(packed),
            8 => {
                flate2::read::DeflateDecoder::new(packed).take(e.size + 1).read_to_end(&mut out)?;
            }
            m => return Err(fail(&format!("compression method {m} is not read"))),
        }
        if out.len() as u64 != e.size {
            return Err(fail("the entry is not of the size the archive declares"));
        }
        let mut crc = flate2::Crc::new();
        crc.update(&out);
        if crc.sum() != e.crc {
            return Err(fail("the entry's checksum is wrong"));
        }
        Ok(out)
    }
}

/// A directory in the temp directory, removed on drop.
struct Staging(PathBuf);

impl Staging {
    fn new() -> Result<Staging, LibError> {
        let dir = temp_beside(&std::env::temp_dir().join("ticad-package"));
        std::fs::create_dir(&dir)?;
        Ok(Staging(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A footprint read from a foreign file, with what the model could not hold.
pub struct ForeignFootprint {
    pub name: String,
    pub footprint: Footprint,
    pub notes: Vec<String>,
}

/// Reads every footprint of a file in a foreign format, named as the layout table names it.
pub type ForeignReader<'a> = dyn Fn(&str, &Path) -> Result<Vec<ForeignFootprint>, LibError> + 'a;

/// What to import and where to.
pub struct ImportRequest<'a> {
    pub archive: &'a Path,
    pub library: &'a PrettyLibrary,
    /// The library's directory as model references are to write it, with its path variables.
    pub model_dir: &'a str,
    /// Replace footprints and models that the library has already.
    pub overwrite: bool,
    /// Refuse an import that would write more than this: see [`MAX_OUTPUT_BYTES`].
    pub max_bytes: u64,
    pub layouts: &'a LayoutTable,
    pub foreign: &'a ForeignReader<'a>,
}

/// What an import did.
#[derive(Debug, Default)]
pub struct ImportReport {
    pub layout: String,
    /// Each footprint written, with the model file beside it.
    pub footprints: Vec<(String, Option<String>)>,
    /// The fields set from the metadata, with their values.
    pub fields: Vec<(&'static str, String)>,
    pub notes: Vec<String>,
}

impl ImportReport {
    pub fn to_text(&self, nickname: &str) -> String {
        let mut out = format!("imported {} footprint(s) (layout {})", self.footprints.len(), self.layout);
        for (name, model) in &self.footprints {
            out.push_str(&format!("\n{nickname}:{name}, 3D model {}", model.as_deref().unwrap_or("none attached")));
        }
        for (field, value) in &self.fields {
            out.push_str(&format!("\n{field}: {value}"));
        }
        for note in &self.notes {
            out.push_str(&format!("\nnote: {note}"));
        }
        out
    }
}

/// A footprint found in the archive: its library name and the text of a native file of it.
struct Found {
    name: String,
    text: String,
}

/// A foreign name as one path component.
fn file_name_of(name: &str) -> Result<String, LibError> {
    let safe: String = name.trim().chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':') { '_' } else { c }).collect();
    let safe = safe.trim().to_owned();
    check_name(&safe)?;
    Ok(safe)
}

fn stem_and_extension(entry: &str) -> (&str, &str) {
    let file = entry.rsplit('/').next().unwrap_or(entry);
    file.rsplit_once('.').unwrap_or((file, ""))
}

fn footprints_of(
    archive: &Archive,
    layout: &Layout,
    matched: &[&Entry],
    foreign: &ForeignReader<'_>,
    notes: &mut Vec<String>,
) -> Result<Vec<Found>, LibError> {
    let mut found: Vec<Found> = Vec::new();
    let mut add = |f: Found, from: &str, notes: &mut Vec<String>| match found.iter().find(|o| o.name == f.name) {
        None => found.push(f),
        Some(o) if o.text == f.text => {}
        Some(_) => notes.push(format!("{from}: another footprint named {} is in the package; this one is left out", f.name)),
    };
    for entry in matched {
        let bytes = archive.read(entry)?;
        let (stem, ext) = stem_and_extension(&entry.name);
        if layout.format.eq_ignore_ascii_case("kicad") {
            let name = stem.to_owned();
            check_name(&name)?;
            let text = String::from_utf8(bytes).map_err(|_| bad(format!("{}: not UTF-8 text", entry.name)))?;
            let text = match crate::upgrade::upgraded_text(&name, &text).map_err(|e| bad(format!("{}: {e}", entry.name)))? {
                Some((current, _)) => current,
                None => text,
            };
            add(Found { name, text }, &entry.name, notes);
        } else {
            // The readers take a file; it has a name of ours, with the entry's extension.
            let staging = Staging::new()?;
            let ext: String = ext.chars().filter(char::is_ascii_alphanumeric).collect();
            let file = staging.0.join(format!("footprint.{ext}"));
            std::fs::write(&file, &bytes)?;
            let read = foreign(&layout.format, &file).map_err(|e| bad(format!("{}: {e}", entry.name)))?;
            for f in read {
                let name = file_name_of(&f.name)?;
                notes.extend(f.notes);
                let text = new_footprint_text(&name, &f.footprint)?;
                add(Found { name, text }, &entry.name, notes);
            }
        }
    }
    Ok(found)
}

/// The value of each footprint field that the package's metadata files give.
fn metadata(archive: &Archive, layout: &Layout, keys: &Keys, notes: &mut Vec<String>) -> Result<Vec<(&'static str, String)>, LibError> {
    let normal = |k: &str| k.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    fn json(value: &serde_json::Value, out: &mut Vec<(String, String)>) {
        match value {
            serde_json::Value::Object(map) => {
                for (k, v) in map {
                    match v {
                        serde_json::Value::String(s) => out.push((k.clone(), s.clone())),
                        serde_json::Value::Number(n) => out.push((k.clone(), n.to_string())),
                        other => json(other, out),
                    }
                }
            }
            serde_json::Value::Array(list) => list.iter().for_each(|v| json(v, out)),
            _ => {}
        }
    }
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for entry in archive.entries.iter().filter(|e| rank(&layout.metadata, &e.name).is_some()) {
        if entry.size > MAX_METADATA_BYTES {
            notes.push(format!("{}: too large for metadata, not read", entry.name));
            continue;
        }
        let bytes = archive.read(entry)?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}');
        let mut pairs = Vec::new();
        match serde_json::from_str::<serde_json::Value>(text) {
            Ok(v) => json(&v, &mut pairs),
            Err(_) => pairs.extend(text.lines().filter_map(|l| {
                let (k, v) = l.split_once([':', '='])?;
                Some((k.to_owned(), v.trim().trim_matches('"').to_owned()))
            })),
        }
        for (k, v) in pairs {
            let v = v.split_whitespace().collect::<Vec<_>>().join(" ");
            if !v.is_empty() {
                values.entry(normal(&k)).or_insert(v);
            }
        }
    }
    let fields: [(&'static str, &[String]); 4] = [
        ("Description", &keys.description),
        ("Keywords", &keys.keywords),
        (PART_NUMBER, &keys.part_number),
        ("Datasheet", &keys.datasheet),
    ];
    Ok(fields.into_iter().filter_map(|(field, names)| Some((field, names.iter().find_map(|n| values.get(&normal(n)))?.clone()))).collect())
}

fn set_fields(fp: &mut Footprint, fields: &[(&'static str, String)]) {
    for (field, value) in fields {
        match *field {
            "Description" => {
                fp.description.clone_from(value);
                if fp.prop(field).is_some() {
                    fp.set_prop(field, value);
                }
            }
            "Keywords" => fp.keywords.clone_from(value),
            "Datasheet" => {
                fp.datasheet.clone_from(value);
                fp.set_prop(field, value);
            }
            _ => fp.set_prop(field, value),
        }
    }
}

/// The file name of a path as an archive or a footprint of any system writes it, in lower case.
fn file_name_lower(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase()
}

/// The file name that a `(model ...)` node refers to, in lower case.
fn model_name(node: &Sexpr) -> Option<String> {
    node.arg(0).and_then(|a| a.as_str()).map(file_name_lower)
}

/// The archive model of a footprint: one that it references, else one named like it, else the
/// only one; of several kinds, the one of the best rank. `None` when the package has no model, or
/// has different ones and none is referenced or named so.
fn choose_model<'a>(models: &[(&'a Entry, usize)], footprint: &str, referenced: &[String]) -> Option<&'a Entry> {
    let stem = |name: &str| stem_and_extension(&file_name_lower(name)).0.to_owned();
    let kind = |name: &str| stem_and_extension(&file_name_lower(name)).1.to_owned();
    let footprint = footprint.to_lowercase();
    let class = |e: &Entry| {
        let own = stem(&e.name);
        if referenced.iter().any(|r| stem(r) == own) {
            0
        } else if own == footprint {
            1
        } else {
            2
        }
    };
    let &(best, _) = models.iter().min_by_key(|(e, rank)| (class(e), *rank, !referenced.contains(&file_name_lower(&e.name))))?;
    // The same body as several kinds of file is one model.
    let one = models.iter().all(|(e, _)| {
        stem(&e.name) == stem(&best.name) && (kind(&e.name) != kind(&best.name) || (e.crc, e.size) == (best.crc, best.size))
    });
    (class(best) < 2 || one).then_some(best)
}

/// Point the footprint's model at `reference`, a copy of the archive's file `source`. The node
/// that referred to that file keeps its placement, else one of the same name, else of the same
/// kind, else the first; other model nodes named files that are not imported.
fn set_model(tree: &mut Sexpr, reference: &str, source: &str) {
    let Some(list) = tree.as_list_mut() else { return };
    let source = file_name_lower(source);
    let (stem, ext) = stem_and_extension(&source);
    let models: Vec<usize> = (0..list.len()).filter(|&i| list[i].is("model")).collect();
    let keep = models.iter().copied().min_by_key(|&i| {
        let name = model_name(&list[i]).unwrap_or_default();
        let (other_stem, other_ext) = stem_and_extension(&name);
        (name != source, other_stem != stem, other_ext != ext)
    });
    let mut node = match keep {
        Some(i) => list[i].clone(),
        None => {
            let xyz = |head: &str, v: &str| {
                let v = std::iter::once(Sexpr::atom("xyz")).chain([v; 3].map(Sexpr::atom)).collect();
                Sexpr::List(vec![Sexpr::atom(head), Sexpr::List(v)])
            };
            Sexpr::List(vec![Sexpr::atom("model"), Sexpr::Str(String::new()), xyz("offset", "0"), xyz("scale", "1"), xyz("rotate", "0")])
        }
    };
    if let Some(path) = node.as_list_mut().and_then(|n| n.get_mut(1)) {
        *path = Sexpr::Str(reference.to_owned());
    }
    let at = models.first().copied().unwrap_or(list.len());
    list.retain(|c| !c.is("model"));
    list.insert(at.min(list.len()), node);
}

/// The first `LISTED` of the names, and how many more there are.
fn listed<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let more = names.len().saturating_sub(LISTED);
    let mut out = names.take(LISTED).collect::<Vec<_>>().join(", ");
    if more > 0 {
        out.push_str(&format!(", and {more} more"));
    }
    out
}

/// Import the package: every footprint its layout finds, each with the model beside it and the
/// metadata in its fields. Nothing is written unless all of it can be.
pub fn import_package(req: &ImportRequest<'_>) -> Result<ImportReport, LibError> {
    check_editable(req.library)?;
    let archive = Archive::open(req.archive)?;
    let matching = |l: &Layout| archive.entries.iter().filter(|e| rank(&l.footprint, &e.name).is_some()).collect::<Vec<_>>();
    let Some((layout, matched)) = req.layouts.layouts.iter().map(|l| (l, matching(l))).find(|(_, m)| !m.is_empty()) else {
        let looked: Vec<&str> = req.layouts.layouts.iter().flat_map(|l| l.footprint.iter().map(String::as_str)).collect();
        return Err(bad(format!(
            "no package layout finds a footprint (looked for {}); the archive holds {} file(s): {}",
            looked.join(", "),
            archive.entries.len(),
            listed(archive.entries.iter().map(|e| e.name.as_str()))
        )));
    };

    let mut report = ImportReport { layout: layout.name.clone(), ..ImportReport::default() };
    let found = footprints_of(&archive, layout, &matched, req.foreign, &mut report.notes)?;
    if found.is_empty() {
        return Err(bad("the package's footprint files hold no footprint"));
    }
    report.fields = metadata(&archive, layout, &req.layouts.keys, &mut report.notes)?;

    let staging = Staging::new()?;
    let model_dir = req.model_dir.trim_end_matches('/');
    let models: Vec<(&Entry, usize)> = archive.entries.iter().filter_map(|e| Some((e, rank(&layout.model, &e.name)?))).collect();
    // The file each archive model is stored as: one, however many footprints use it.
    let mut stored: BTreeMap<&str, String> = BTreeMap::new();
    let mut unmatched: Vec<String> = Vec::new();
    let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut total = 0u64;
    let mut count = |bytes: u64| {
        total = total.saturating_add(bytes);
        if total > req.max_bytes { Err(bad(format!("the import would write too much (over {} bytes)", req.max_bytes))) } else { Ok(()) }
    };
    for f in found {
        let file = format!("{}.kicad_mod", f.name);
        let path = staging.0.join(&file);
        std::fs::write(&path, &f.text)?;
        // A library of its own, so that no footprint stays cached.
        let staged = PrettyLibrary::open(&staging.0);
        let mut footprint = staged.load(&f.name)?;
        set_fields(&mut footprint, &report.fields);
        staged.save(&f.name, &footprint)?;
        let text = std::fs::read_to_string(&path)?;
        std::fs::remove_file(&path)?;
        let mut tree = ticad_sexpr::parse(&text).map_err(|e| bad(e.to_string()))?;

        let referenced: Vec<String> = tree.children("model").filter_map(model_name).collect();
        let mut model_file = None;
        if let Some(entry) = choose_model(&models, &f.name, &referenced) {
            let name = match stored.get(entry.name.as_str()) {
                Some(name) => name.clone(),
                None => {
                    let ext = stem_and_extension(&entry.name).1.to_lowercase();
                    if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                        return Err(bad(format!("{}: not a 3D model file name", entry.name)));
                    }
                    let name = format!("{}.{ext}", f.name);
                    count(entry.size)?;
                    files.push((req.library.dir().join(&name), archive.read(entry)?));
                    stored.insert(&entry.name, name.clone());
                    name
                }
            };
            set_model(&mut tree, &format!("{model_dir}/{name}"), &entry.name);
            model_file = Some(name);
        } else if !models.is_empty() {
            unmatched.push(f.name.clone());
        }
        let bytes = ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal).into_bytes();
        count(bytes.len() as u64)?;
        files.push((req.library.dir().join(file), bytes));
        report.footprints.push((f.name, model_file));
    }
    if !unmatched.is_empty() {
        report.notes.push(format!(
            "no 3D model attached to {}: none of the package's model files ({}) is referenced by it or named like it",
            listed(unmatched.iter().map(String::as_str)),
            listed(models.iter().map(|(e, _)| e.name.as_str()))
        ));
    }

    let existing: Vec<String> =
        files.iter().filter(|(p, _)| p.exists()).filter_map(|(p, _)| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
    if !req.overwrite && !existing.is_empty() {
        return Err(LibError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("the library has {} already", existing.join(", ")),
        )));
    }
    write_files(&files)?;
    Ok(report)
}
