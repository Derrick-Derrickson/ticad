//! The metadata index of a footprint library (T3.088, REQ_LIB_073, REQ_LIB_074).
//!
//! Search must not parse footprint files, so each library keeps an index: for every
//! `.kicad_mod` file its name, description, keywords, pad count, attributes and a hash of its
//! content, with the file's size and modification time. [`LibraryIndex::refresh`] brings an
//! index up to date with one task per file and reparses only the files whose modification time
//! or size changed and whose content hash then differs. The index is kept in name order, so it
//! is the same at any thread count, and [`LibraryIndex::save`] caches it on disk.

use crate::library::LibError;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use ticad_model::footprint::{Attrs, MountType};
use ticad_model::par::TaskCtx;

/// Version of the cache file; a cache of another version is ignored and rebuilt.
pub const INDEX_VERSION: u64 = 1;

/// What the index holds about one footprint file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootprintMeta {
    /// The item name: the file name without `.kicad_mod`.
    pub name: String,
    pub description: String,
    /// The footprint's keywords, space separated as KiCad stores them.
    pub keywords: String,
    pub pad_count: usize,
    /// Attribute words as in the file (`smd`, `through_hole`, `exclude_from_bom`, ...), sorted.
    pub attributes: Vec<String>,
    /// SHA-256 of the file's bytes, in lower-case hex.
    pub hash: String,
    /// Modification time of the file, nanoseconds since the Unix epoch.
    pub mtime_ns: u64,
    /// Size of the file in bytes.
    pub size: u64,
    /// Why the file could not be read as a footprint. Such an entry is kept (so the file is not
    /// parsed again until it changes) but is never a search result.
    pub error: Option<String>,
    /// Name, description and keywords in lower case, for search (not part of the cache file).
    lower: [String; 3],
}

impl FootprintMeta {
    /// Fill in the lower-case copies used by search.
    fn finish(mut self) -> FootprintMeta {
        self.lower = [self.name.to_lowercase(), self.description.to_lowercase(), self.keywords.to_lowercase()];
        self
    }

    /// Name, description and keywords in lower case.
    pub(crate) fn lower_fields(&self) -> [&str; 3] {
        [&self.lower[0], &self.lower[1], &self.lower[2]]
    }
}

/// What a refresh did, file by file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshStats {
    /// Files read and parsed: new files and files whose content changed.
    pub parsed: usize,
    /// Files whose time or size changed but whose content hash did not: read, not parsed.
    pub touched: usize,
    /// Files not read at all: size and modification time as before.
    pub kept: usize,
    /// Entries dropped because the file is gone.
    pub removed: usize,
}

/// The index of one library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryIndex {
    /// The library's nickname.
    pub library: String,
    entries: Vec<FootprintMeta>,
}

/// The attribute words of a footprint, sorted.
fn attribute_words(a: &Attrs) -> Vec<String> {
    let mut w: Vec<String> = Vec::new();
    match a.mount {
        MountType::Smd => w.push("smd".into()),
        MountType::ThroughHole => w.push("through_hole".into()),
        MountType::Other => {}
    }
    for (on, word) in [
        (a.exclude_from_pos_files, "exclude_from_pos_files"),
        (a.exclude_from_bom, "exclude_from_bom"),
        (a.board_only, "board_only"),
        (a.dnp, "dnp"),
        (a.allow_missing_courtyard, "allow_missing_courtyard"),
        (a.allow_soldermask_bridges, "allow_soldermask_bridges"),
    ] {
        if on {
            w.push(word.into());
        }
    }
    w.extend(a.unknown.iter().cloned());
    w.sort();
    w.dedup();
    w
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The size and modification time of a file.
struct FileStamp {
    size: u64,
    mtime_ns: u64,
}

fn stamp(md: &std::fs::Metadata) -> FileStamp {
    let mtime_ns = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    FileStamp { size: md.len(), mtime_ns }
}

/// Parse a footprint file's bytes into an index entry.
fn parse_entry(name: &str, bytes: &[u8], st: &FileStamp) -> FootprintMeta {
    let hash = hex(&ticad_project::board_hash(bytes));
    let mut meta = FootprintMeta {
        name: name.to_owned(),
        description: String::new(),
        keywords: String::new(),
        pad_count: 0,
        attributes: Vec::new(),
        hash,
        mtime_ns: st.mtime_ns,
        size: st.size,
        error: None,
        lower: Default::default(),
    };
    match std::str::from_utf8(bytes) {
        Err(_) => meta.error = Some("not valid UTF-8 text".into()),
        Ok(src) => match ticad_model::read::read_footprint_file(src) {
            Ok((fp, _)) => {
                meta.description = fp.description;
                meta.keywords = fp.keywords;
                meta.pad_count = fp.pads.len();
                meta.attributes = attribute_words(&fp.attrs);
            }
            Err(e) => meta.error = Some(e.to_string()),
        },
    }
    meta.finish()
}

/// What one task found for one file.
enum Outcome {
    Kept(FootprintMeta),
    Touched(FootprintMeta),
    Parsed(FootprintMeta),
}

impl LibraryIndex {
    /// An empty index for the library `library`.
    pub fn new(library: impl Into<String>) -> LibraryIndex {
        LibraryIndex { library: library.into(), entries: Vec::new() }
    }

    /// An index of footprint files held in memory, given as (name, text) pairs: the entries
    /// [`LibraryIndex::build`] makes of files with those contents, without a modification time.
    pub fn from_texts(library: impl Into<String>, files: &[(&str, &str)]) -> LibraryIndex {
        let mut entries: Vec<FootprintMeta> = files
            .iter()
            .map(|(name, text)| parse_entry(name, text.as_bytes(), &FileStamp { size: text.len() as u64, mtime_ns: 0 }))
            .collect();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        entries.dedup_by(|a, b| a.name == b.name);
        LibraryIndex { library: library.into(), entries }
    }

    /// The entries, in name order.
    pub fn entries(&self) -> &[FootprintMeta] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry of footprint `name`.
    pub fn get(&self, name: &str) -> Option<&FootprintMeta> {
        self.entries.binary_search_by(|e| e.name.as_str().cmp(name)).ok().map(|i| &self.entries[i])
    }

    /// Files that could not be read as footprints, with the reason, in name order.
    pub fn problems(&self) -> Vec<(&str, &str)> {
        self.entries.iter().filter_map(|e| e.error.as_deref().map(|r| (e.name.as_str(), r))).collect()
    }

    /// An index of the `.kicad_mod` files in `dir`, built from nothing.
    pub fn build(library: impl Into<String>, dir: &Path, ctx: &dyn TaskCtx) -> Result<(LibraryIndex, RefreshStats), LibError> {
        let mut index = LibraryIndex::new(library);
        let stats = index.refresh(dir, ctx)?;
        Ok((index, stats))
    }

    /// Bring the index up to date with the `.kicad_mod` files in `dir`, one task per file. A file
    /// whose size and modification time are as recorded is not read; one whose time or size
    /// changed is read and hashed, and parsed only when its hash changed too. Entries of files
    /// that are gone are dropped. A directory that does not exist is an empty library.
    ///
    /// When `ctx` cancels the job the index is left as it was and an error is returned.
    pub fn refresh(&mut self, dir: &Path, ctx: &dyn TaskCtx) -> Result<RefreshStats, LibError> {
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        match std::fs::read_dir(dir) {
            Ok(rd) => {
                for entry in rd {
                    let path = entry.map_err(|e| LibError::Io(e).in_file(dir))?.path();
                    if path.extension().and_then(|s| s.to_str()) == Some("kicad_mod")
                        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                    {
                        files.push((stem.to_owned(), path));
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(LibError::Io(e).in_file(dir)),
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let old: BTreeMap<&str, &FootprintMeta> = self.entries.iter().map(|e| (e.name.as_str(), e)).collect();
        let slots: Vec<Mutex<Option<Outcome>>> = files.iter().map(|_| Mutex::new(None)).collect();
        ctx.run_tasks(files.len(), &|i| {
            let (name, path) = &files[i];
            let prior = old.get(name.as_str()).copied();
            let outcome = (|| {
                let md = std::fs::metadata(path).ok()?;
                let st = stamp(&md);
                if let Some(p) = prior
                    && p.size == st.size
                    && p.mtime_ns == st.mtime_ns
                {
                    return Some(Outcome::Kept(p.clone()));
                }
                let bytes = match std::fs::read(path) {
                    Ok(b) => b,
                    Err(e) => {
                        let mut m = parse_entry(name, b"", &st);
                        m.error = Some(format!("cannot read: {e}"));
                        return Some(Outcome::Parsed(m));
                    }
                };
                if let Some(p) = prior
                    && p.hash == hex(&ticad_project::board_hash(&bytes))
                {
                    let mut m = p.clone();
                    m.size = st.size;
                    m.mtime_ns = st.mtime_ns;
                    return Some(Outcome::Touched(m));
                }
                Some(Outcome::Parsed(parse_entry(name, &bytes, &st)))
            })();
            *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = outcome;
        });

        let mut stats = RefreshStats::default();
        let mut entries = Vec::with_capacity(files.len());
        for slot in slots {
            match slot.into_inner().unwrap_or_else(|e| e.into_inner()) {
                Some(Outcome::Kept(m)) => {
                    stats.kept += 1;
                    entries.push(m);
                }
                Some(Outcome::Touched(m)) => {
                    stats.touched += 1;
                    entries.push(m);
                }
                Some(Outcome::Parsed(m)) => {
                    stats.parsed += 1;
                    entries.push(m);
                }
                // The file vanished while we looked, or the job was cancelled before this task.
                None if ctx.cancelled() => {
                    return Err(LibError::Io(std::io::Error::new(std::io::ErrorKind::Interrupted, "index refresh cancelled")));
                }
                None => {}
            }
        }
        stats.removed = old.keys().filter(|n| entries.binary_search_by(|e| e.name.as_str().cmp(n)).is_err()).count();
        self.entries = entries;
        Ok(stats)
    }

    /// The index as the text of its cache file. Keys and entries are in a fixed order.
    pub fn to_json(&self) -> String {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|e| {
                let mut o = Map::new();
                o.insert("name".into(), json!(e.name));
                o.insert("description".into(), json!(e.description));
                o.insert("keywords".into(), json!(e.keywords));
                o.insert("pads".into(), json!(e.pad_count));
                o.insert("attributes".into(), json!(e.attributes));
                o.insert("hash".into(), json!(e.hash));
                o.insert("mtime_ns".into(), json!(e.mtime_ns));
                o.insert("size".into(), json!(e.size));
                if let Some(err) = &e.error {
                    o.insert("error".into(), json!(err));
                }
                Value::Object(o)
            })
            .collect();
        let mut text = json!({ "version": INDEX_VERSION, "entries": entries }).to_string();
        text.push('\n');
        text
    }

    /// An index read from the text of a cache file for library `library`; None when the text is
    /// not a cache of this version.
    pub fn from_json(library: impl Into<String>, text: &str) -> Option<LibraryIndex> {
        let v: Value = serde_json::from_str(text).ok()?;
        if v.get("version")?.as_u64()? != INDEX_VERSION {
            return None;
        }
        let mut entries = Vec::new();
        for e in v.get("entries")?.as_array()? {
            let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_owned);
            entries.push(FootprintMeta {
                name: s("name")?,
                description: s("description")?,
                keywords: s("keywords")?,
                pad_count: usize::try_from(e.get("pads")?.as_u64()?).ok()?,
                attributes: e.get("attributes")?.as_array()?.iter().map(|a| a.as_str().map(str::to_owned)).collect::<Option<_>>()?,
                hash: s("hash")?,
                mtime_ns: e.get("mtime_ns")?.as_u64()?,
                size: e.get("size")?.as_u64()?,
                error: s("error"),
                lower: Default::default(),
            }
            .finish());
        }
        // The order is part of the format: lookups bisect on it.
        if entries.windows(2).any(|w| w[0].name >= w[1].name) {
            return None;
        }
        Some(LibraryIndex { library: library.into(), entries })
    }

    /// Write the cache file: to a temporary file beside it, then renamed, so a reader never sees
    /// half a file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, self.to_json())?;
        std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }

    /// The index cached in `path` for library `library`, or an empty index when there is no
    /// usable cache there (it is then built by a refresh).
    pub fn load(library: &str, path: &Path) -> LibraryIndex {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| LibraryIndex::from_json(library, &t))
            .unwrap_or_else(|| LibraryIndex::new(library))
    }

    /// The cache file of the library `library` kept in directory `dir`: under the user's cache
    /// directory, named for the library and a hash of its directory so that one nickname in two
    /// projects does not share a file. None when the platform has no cache directory.
    pub fn cache_file(library: &str, dir: &Path) -> Option<PathBuf> {
        let base = ticad_platform::cache_dir()?;
        let tag = hex(&ticad_project::board_hash(dir.to_string_lossy().as_bytes()));
        let safe: String = library.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        Some(base.join("ticad").join("lib-index").join(format!("{safe}-{}.json", &tag[..16])))
    }
}
