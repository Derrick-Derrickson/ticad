//! Import of other tools' footprint libraries into native libraries (T3.158, REQ_LIB_084,
//! REQ_LIB_085, ARCH_LIB_007).
//!
//! [`migrate`] reads every footprint of an Altium `.PcbLib` or `.IntLib`, an Eagle `.lbr`, a PADS
//! ASCII decal library or an Allegro ASCII export through its read-only [`Library`] and writes it
//! into a `.pretty` directory, one task per footprint. What could not be carried over is listed
//! per footprint in a [`LossLog`], sorted by footprint and then item, which is returned and written
//! as text beside the target (empty when nothing was lost). Only local files are read and written.
//!
//! Each footprint file is written in a directory of its own inside the target and then renamed into
//! place, so none is left half written. A footprint the target has already is kept unless
//! [`MigrateOptions::overwrite`] is set.

use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_lib::{LibError, Library, PrettyLibrary};
use ticad_model::{Footprint, GraphicGeom};
use ticad_model::par::{NoCtx, TaskCtx, par_items};

use crate::lib_allegro::AllegroLibrary;
use crate::lib_altium::AltiumLibrary;
use crate::lib_eagle::EagleLibrary;
use crate::lib_pads::PadsLibrary;
use crate::loss::{LossEntry, LossKind, LossLog, SourceLocation};

/// The format of a foreign library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFormat {
    Altium,
    Eagle,
    Pads,
    Allegro,
}

impl SourceFormat {
    /// The names [`SourceFormat::parse`] takes: the library table types.
    pub const NAMES: [&'static str; 4] = ["altium", "eagle", "pads", "allegro"];

    /// The format of a library table type name, without regard to case.
    pub fn parse(name: &str) -> Option<Self> {
        let all = [Self::Altium, Self::Eagle, Self::Pads, Self::Allegro];
        all.into_iter().find(|f| name.eq_ignore_ascii_case(f.as_str()))
    }

    /// The library table type name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Altium => Self::NAMES[0],
            Self::Eagle => Self::NAMES[1],
            Self::Pads => Self::NAMES[2],
            Self::Allegro => Self::NAMES[3],
        }
    }

    /// The format of the library at `path`: by its content, else by its extension. A directory is
    /// an Allegro symbol directory.
    pub fn detect(path: &Path) -> Result<Self, LibError> {
        let read = |e| LibError::Io(e).in_file(path);
        if std::fs::metadata(path).map_err(read)?.is_dir() {
            return Ok(Self::Allegro);
        }
        let mut head = Vec::new();
        std::fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut head)).map_err(read)?;
        if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            return Ok(Self::Altium);
        }
        let text = String::from_utf8_lossy(&head);
        let first = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//"))
            .unwrap_or_default();
        if first.starts_with("*PADS") {
            return Ok(Self::Pads);
        }
        if first.starts_with('<') && text.contains("<eagle") {
            return Ok(Self::Eagle);
        }
        if first.starts_with("A!") {
            return Ok(Self::Allegro);
        }
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("pcblib" | "intlib") => Ok(Self::Altium),
            Some("lbr") => Ok(Self::Eagle),
            Some("d") => Ok(Self::Pads),
            Some("dra" | "psm") => Ok(Self::Allegro),
            _ => Err(LibError::Parse(format!(
                "{} is not recognised as a foreign footprint library; give its format ({})",
                path.display(),
                Self::NAMES.join(", ")
            ))),
        }
    }
}

/// The read-only reader of a foreign library.
enum Source {
    Altium(AltiumLibrary),
    Eagle(EagleLibrary),
    Pads(PadsLibrary),
    Allegro(AllegroLibrary),
}

impl Source {
    fn open(format: SourceFormat, path: &Path) -> Self {
        match format {
            SourceFormat::Altium => Self::Altium(AltiumLibrary::open(path)),
            SourceFormat::Eagle => Self::Eagle(EagleLibrary::open(path)),
            SourceFormat::Pads => Self::Pads(PadsLibrary::open(path)),
            SourceFormat::Allegro => Self::Allegro(AllegroLibrary::open(path)),
        }
    }

    fn list(&self) -> Result<Vec<String>, LibError> {
        match self {
            Self::Altium(l) => l.list(),
            Self::Eagle(l) => l.list(),
            Self::Pads(l) => l.list(),
            Self::Allegro(l) => l.list(),
        }
    }

    fn load_with_loss(&self, name: &str) -> Result<(Footprint, LossLog), LibError> {
        match self {
            Self::Altium(l) => l.load_with_loss(name),
            Self::Eagle(l) => l.load_with_loss(name),
            Self::Pads(l) => l.load_with_loss(name),
            Self::Allegro(l) => l.load_with_loss(name),
        }
    }
}

/// How to import.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MigrateOptions {
    /// The source format; `None` detects it ([`SourceFormat::detect`]).
    pub format: Option<SourceFormat>,
    /// Replace footprints of the same name in the target.
    pub overwrite: bool,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migration {
    pub format: SourceFormat,
    /// The footprints written, under their names in the target, in the source's order of names.
    pub imported: Vec<String>,
    /// What could not be carried over, sorted by footprint and then item.
    pub log: LossLog,
    /// The text file beside the target that holds the log.
    pub log_file: PathBuf,
}

/// Import every footprint of the library at `source` into the native library directory `target`
/// and return what was lost. See [`migrate_with`].
pub fn migrate(source: &Path, target: &Path) -> Result<LossLog, LibError> {
    migrate_with(source, target, &MigrateOptions::default(), &NoCtx).map(|m| m.log)
}

/// Import every footprint of the library at `source` into the native library directory `target`,
/// which is created when it does not exist, as one task of `ctx` per footprint. A source that
/// cannot be read is an error and changes nothing; a footprint that cannot be read or written is
/// left out and logged.
pub fn migrate_with(source: &Path, target: &Path, options: &MigrateOptions, ctx: &dyn TaskCtx) -> Result<Migration, LibError> {
    let format = match options.format {
        Some(f) => f,
        None => SourceFormat::detect(source)?,
    };
    let library = Source::open(format, source);
    let names = library.list()?;
    if names.is_empty() {
        return Err(LibError::Parse(format!("{} holds no {} footprint", source.display(), format.as_str())));
    }
    let file = source.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();

    std::fs::create_dir_all(target).map_err(|e| LibError::Io(e).in_file(target))?;
    let staging = Staging::new(target)?;
    let plan = plan(names, &PrettyLibrary::open(target).list()?, options.overwrite);
    let done = par_items(&plan, ctx, |_, item, _| import_one(&library, item, &file, &staging.0, target))
        .map_err(|_| LibError::Io(std::io::Error::new(std::io::ErrorKind::Interrupted, "the import was cancelled")))?;
    drop(staging);

    let mut imported = Vec::new();
    let mut log = LossLog::new();
    for (name, mut entries) in done {
        imported.extend(name);
        entries.sort_by(|a, b| {
            let key = |e: &LossEntry| (e.location.line, e.location.path.clone(), e.reason.clone(), e.kind);
            a.item.cmp(&b.item).then_with(|| key(a).cmp(&key(b)))
        });
        entries.into_iter().for_each(|e| log.push(e));
    }
    let log_file = log_path(source, target);
    std::fs::write(&log_file, log.to_text()).map_err(|e| LibError::Io(e).in_file(&log_file))?;
    Ok(Migration { format, imported, log, log_file })
}

/// Where the log of an import is written: beside the target, named after the target and the source.
fn log_path(source: &Path, target: &Path) -> PathBuf {
    let stem = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!("{}.import-{}.log", stem(target.file_stem()), stem(source.file_name())))
}

/// One footprint of the source and what is to be done with it.
struct Item {
    /// Its name in the source.
    name: String,
    /// Its name in the target.
    native: String,
    /// The target has a footprint of that name, which stays.
    kept: bool,
}

/// A name that is a file name on every system.
fn file_name_of(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    match clean.as_str() {
        "" | "." | ".." => "footprint".to_owned(),
        _ => clean,
    }
}

/// Give each source name its name in the target, in name order. Names are compared without regard
/// to case, so that the result is one file per footprint on every file system.
fn plan(mut names: Vec<String>, existing: &[String], overwrite: bool) -> Vec<Item> {
    names.sort();
    names.dedup();
    let existing: BTreeSet<String> = existing.iter().map(|n| n.to_lowercase()).collect();
    let mut taken = BTreeSet::new();
    names
        .into_iter()
        .map(|name| {
            let base = file_name_of(&name);
            let mut native = base.clone();
            let mut k = 1;
            while !taken.insert(native.to_lowercase()) {
                k += 1;
                native = format!("{base}_{k}");
            }
            let kept = !overwrite && existing.contains(&native.to_lowercase());
            Item { name, native, kept }
        })
        .collect()
}

/// A directory inside the target where footprint files are written before they are renamed into
/// place; removed when dropped.
struct Staging(PathBuf);

impl Staging {
    fn new(target: &Path) -> Result<Self, LibError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = target.join(format!(".import-{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).map_err(|e| LibError::Io(e).in_file(&dir))?;
        Ok(Self(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A footprint without the ids of its drawn texts: the native format gives the texts of the fields
/// ids, which no foreign format has.
fn without_ids(mut footprint: Footprint) -> Footprint {
    for g in &mut footprint.graphics {
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.uuid.clear();
        }
        g.uuid.clear();
    }
    footprint
}

/// Read one footprint and write it to the target. Returns the name written, if it was, and the
/// losses.
fn import_one(library: &Source, item: &Item, file: &str, staging: &Path, target: &Path) -> (Option<String>, Vec<LossEntry>) {
    let entry = |kind, tag: &str, reason: String| LossEntry {
        kind,
        item: tag.to_owned(),
        location: SourceLocation::with_path(format!("{}/{tag}", item.name)).in_file(file),
        reason,
    };
    let dropped = |reason: String| entry(LossKind::DroppedObject, "footprint", reason);
    if item.kept {
        let why = format!("the library already has a footprint `{}`; overwrite it to replace it", item.native);
        return (None, vec![dropped(why)]);
    }
    let (mut footprint, log) = match library.load_with_loss(&item.name) {
        Ok(loaded) => loaded,
        Err(e) => return (None, vec![dropped(format!("not read: {e}"))]),
    };
    let mut entries = log.entries().to_vec();
    if item.native != item.name {
        let why = format!("the name `{}` cannot name a file of the library; imported as `{}`", item.name, item.native);
        entries.push(entry(LossKind::ApproximatedObject, "name", why));
    }
    footprint.lib_id.clone_from(&item.native);
    // A library object of its own for each footprint: it remembers what it has loaded and saved.
    let staged = PrettyLibrary::open(staging);
    let written = staged.save(&item.native, &footprint).and_then(|()| {
        let back = PrettyLibrary::open(staging).load(&item.native)?;
        let name = format!("{}.kicad_mod", item.native);
        std::fs::rename(staging.join(&name), target.join(&name))?;
        Ok(back)
    });
    match written {
        Ok(back) => {
            if without_ids(back) != without_ids(footprint) {
                let why = "the native file does not hold every property of the source footprint".to_owned();
                entries.push(entry(LossKind::ApproximatedObject, "footprint", why));
            }
            (Some(item.native.clone()), entries)
        }
        Err(e) => {
            // The staging directory has a new name each run: name the target, so that the log of
            // the same import is the same text.
            let why = e.to_string().replace(&staging.display().to_string(), &target.display().to_string());
            entries.push(dropped(format!("not written: {why}")));
            (None, entries)
        }
    }
}
