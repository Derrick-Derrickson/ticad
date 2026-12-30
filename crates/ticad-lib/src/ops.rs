//! Editing operations on native libraries (T3.089, REQ_LIB_077, ARCH_LIB_001): create, rename,
//! copy, move and delete `.pretty` libraries and their footprints, and cut, copy and paste of
//! footprints through the clipboard text format.
//!
//! Nothing is left half written: every file and library directory is made under a temporary name
//! beside its destination and then renamed into place. Files are copied byte for byte (only the
//! footprint's name is rewritten when it changes), so content the board model does not hold is
//! kept. A library whose directory cannot be written refuses with [`LibError::ReadOnly`]; reading
//! from it is allowed. Nothing replaces an existing library, and a footprint is replaced only when
//! the caller says so. These functions work on files; the library tables are the caller's.

use crate::library::{LibError, LibId, Library};
use crate::pretty::PrettyLibrary;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use ticad_sexpr::{FormatMode, Sexpr};

/// The extension of a native library directory.
const LIBRARY_EXT: &str = "pretty";
/// The file format version of the footprints and clipboard text written here.
const VERSION: &str = "20241229";

/// How a delete disposes of what it removes.
#[derive(Clone, Copy)]
pub enum Disposal<'a> {
    /// Move it to a trash, from which it can be restored; the function does the moving.
    Trash(&'a dyn Fn(&Path) -> std::io::Result<()>),
    /// Remove it for good.
    Permanent,
}

impl Disposal<'static> {
    /// The desktop's trash.
    pub fn desktop() -> Disposal<'static> {
        Disposal::Trash(&ticad_platform::move_to_trash)
    }
}

impl Disposal<'_> {
    fn trash(f: &dyn Fn(&Path) -> std::io::Result<()>, path: &Path) -> Result<(), LibError> {
        f(path).map_err(|e| LibError::Io(std::io::Error::new(e.kind(), format!("{} was not moved to the trash: {e}", path.display()))))
    }
}

/// The library directory a path names: the path itself, with `.pretty` added when it is missing.
pub fn library_path(path: &Path) -> PathBuf {
    if path.extension().is_some_and(|e| e == LIBRARY_EXT) {
        return path.to_owned();
    }
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(".");
    name.push(LIBRARY_EXT);
    path.with_file_name(name)
}

/// A name for a new library or footprint: one path component, without `:`.
pub fn check_name(name: &str) -> Result<(), LibError> {
    let bad = name.is_empty()
        || name != name.trim()
        || name == "."
        || name == ".."
        || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'));
    if bad { Err(LibError::InvalidId(name.to_owned())) } else { Ok(()) }
}

fn exists_error(what: &Path) -> LibError {
    LibError::Io(std::io::Error::new(ErrorKind::AlreadyExists, format!("{} exists already", what.display())))
}

/// A name beside `path`, for what is being written before it takes `path`'s place.
pub(crate) fn temp_beside(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!(".{name}.{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// Refuse a directory that cannot be written, which is what makes a native library read-only.
fn check_writable(dir: &Path) -> Result<(), LibError> {
    let probe = temp_beside(&dir.join("probe"));
    match std::fs::File::create_new(&probe) {
        Ok(file) => {
            drop(file);
            std::fs::remove_file(&probe)?;
            Ok(())
        }
        Err(e) if matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem) => {
            Err(LibError::ReadOnly(format!("{} cannot be written ({e})", dir.display())))
        }
        Err(e) => Err(e.into()),
    }
}

/// The library at `dir` must be a directory.
fn check_is_library(dir: &Path) -> Result<(), LibError> {
    if dir.is_dir() { Ok(()) } else { Err(LibError::NotFound(format!("no library directory {}", dir.display()))) }
}

/// A library whose directory is renamed, moved or deleted: a `.pretty` directory, so that a table
/// row pointing elsewhere (a project directory, say) never takes that directory with it.
fn check_removable(dir: &Path) -> Result<(), LibError> {
    check_is_library(dir)?;
    if dir.extension().is_none_or(|e| e != LIBRARY_EXT) {
        return Err(LibError::InvalidId(format!("{} is not a .{LIBRARY_EXT} directory", dir.display())));
    }
    check_writable(dir)
}

/// The library must exist and accept changes.
pub(crate) fn check_editable(lib: &PrettyLibrary) -> Result<(), LibError> {
    check_is_library(lib.dir())?;
    if lib.is_read_only() {
        return Err(LibError::ReadOnly(format!("{} holds a format ticad does not write", lib.dir().display())));
    }
    check_writable(lib.dir())
}

/// Write files, each through a temporary file: all the temporary files first, so that a failure
/// to write any of them changes nothing, then the renames.
pub(crate) fn write_files(files: &[(PathBuf, Vec<u8>)]) -> Result<(), LibError> {
    let mut temps: Vec<PathBuf> = Vec::new();
    let result = (|| {
        for (dest, bytes) in files {
            let tmp = temp_beside(dest);
            temps.push(tmp.clone());
            let mut file = std::fs::File::create_new(&tmp)?;
            file.write_all(bytes)?;
            ticad_platform::sync_file(&file)?;
        }
        for (tmp, (dest, _)) in temps.iter().zip(files) {
            std::fs::rename(tmp, dest)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for tmp in &temps {
            // Renamed ones are gone already.
            let _ = std::fs::remove_file(tmp);
        }
    }
    result
}

/// Create an empty library; `.pretty` is added to the path when missing. Returns its directory.
pub fn create_library(path: &Path) -> Result<PathBuf, LibError> {
    let dir = library_path(path);
    check_name(&dir.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())?;
    if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::create_dir(&dir) {
        Ok(()) => Ok(dir),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(exists_error(&dir)),
        Err(e) => Err(e.into()),
    }
}

/// Copy the files of a directory tree. They are written anew, so that a copy of a read-only
/// library is writable, and reach the disk before the caller renames the tree into place. A link
/// to a directory is refused: following it could copy anything at all, or never end.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (source, dest) = (entry.path(), to.join(entry.file_name()));
        if !source.is_dir() {
            let mut file = std::fs::File::create_new(dest)?;
            file.write_all(&std::fs::read(source)?)?;
            ticad_platform::sync_file(&file)?;
        } else if entry.file_type()?.is_symlink() {
            let why = format!("{} is a link to a directory, which is not copied", source.display());
            return Err(std::io::Error::new(ErrorKind::Unsupported, why));
        } else {
            copy_tree(&source, &dest)?;
        }
    }
    ticad_platform::sync_dir(to)
}

/// Whether `dest` is `dir` or lies inside it. `dest` need not exist.
fn is_inside(dest: &Path, dir: &Path) -> std::io::Result<bool> {
    let dir = dir.canonicalize()?;
    Ok(dest.ancestors().filter_map(|a| a.canonicalize().ok()).any(|a| a == dir))
}

/// The destination of a library copy or move: new, and outside the source.
fn destination(from: &Path, to: &Path) -> Result<PathBuf, LibError> {
    let to = library_path(to);
    check_name(&to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())?;
    if to.exists() {
        return Err(exists_error(&to));
    }
    if is_inside(&to, from)? {
        return Err(LibError::InvalidId(format!("{} is inside {}", to.display(), from.display())));
    }
    if let Some(parent) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    Ok(to)
}

/// Copy a library to a new directory (also its save-as). The source may be read-only. Returns the
/// new directory.
pub fn copy_library(from: &Path, to: &Path) -> Result<PathBuf, LibError> {
    check_is_library(from)?;
    let to = destination(from, to)?;
    let tmp = temp_beside(&to);
    let copied = copy_tree(from, &tmp).and_then(|()| std::fs::rename(&tmp, &to));
    if let Err(e) = copied {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e.into());
    }
    Ok(to)
}

/// Move a library to a new directory, also across file systems. Returns the new directory.
pub fn move_library(from: &Path, to: &Path) -> Result<PathBuf, LibError> {
    check_removable(from)?;
    let to = destination(from, to)?;
    match std::fs::rename(from, &to) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            copy_library(from, &to)?;
            std::fs::remove_dir_all(from)?;
        }
        Err(e) => return Err(e.into()),
    }
    Ok(to)
}

/// Rename a library in place. Returns the new directory.
pub fn rename_library(dir: &Path, name: &str) -> Result<PathBuf, LibError> {
    check_name(name)?;
    move_library(dir, &library_path(&dir.with_file_name(name)))
}

/// Delete a library with everything in it.
pub fn delete_library(dir: &Path, disposal: Disposal<'_>) -> Result<(), LibError> {
    check_removable(dir)?;
    match disposal {
        Disposal::Trash(f) => Disposal::trash(f, dir),
        Disposal::Permanent => Ok(std::fs::remove_dir_all(dir)?),
    }
}

/// The file of footprint `name`, which need not exist. `name` must be one path component.
fn item_file(lib: &PrettyLibrary, name: &str) -> Result<PathBuf, LibError> {
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return Err(LibError::InvalidId(name.to_owned()));
    }
    Ok(lib.dir().join(format!("{name}.kicad_mod")))
}

/// The file of a footprint that exists.
fn existing_item(lib: &PrettyLibrary, name: &str) -> Result<PathBuf, LibError> {
    let file = item_file(lib, name)?;
    if file.is_file() { Ok(file) } else { Err(LibError::NotFound(format!("{name} in {}", lib.dir().display()))) }
}

fn read_item(path: &Path) -> Result<(String, Sexpr), LibError> {
    let text = std::fs::read_to_string(path).map_err(|e| LibError::Io(e).in_file(path))?;
    let tree = ticad_sexpr::parse(&text).map_err(|e| LibError::Parse(format!("{}: {e}", path.display())))?;
    if !tree.is("footprint") && !tree.is("module") {
        return Err(LibError::Parse(format!("{} is not a footprint file", path.display())));
    }
    Ok((text, tree))
}

/// Give a footprint node a name.
fn set_name(tree: &mut Sexpr, name: &str) -> Result<(), LibError> {
    match tree.as_list_mut().and_then(|l| l.get_mut(1)) {
        Some(node) => {
            *node = Sexpr::Str(name.to_owned());
            Ok(())
        }
        None => Err(LibError::Parse("a footprint without a name".to_owned())),
    }
}

/// The bytes of a footprint file under `name`: the file's own when it has that name already.
fn renamed(source: &Path, name: &str) -> Result<Vec<u8>, LibError> {
    let (text, mut tree) = read_item(source)?;
    if tree.arg(0).and_then(|a| a.as_str()) == Some(name) {
        return Ok(text.into_bytes());
    }
    set_name(&mut tree, name)?;
    Ok(ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal).into_bytes())
}

/// Create an empty footprint: a reference and a value, no pads.
pub fn create_footprint(lib: &PrettyLibrary, name: &str) -> Result<(), LibError> {
    check_name(name)?;
    check_editable(lib)?;
    let file = item_file(lib, name)?;
    if file.exists() {
        return Err(exists_error(&file));
    }
    let q = ticad_sexpr::to_compact(&Sexpr::Str(name.to_owned()));
    let field = |key: &str, value: &str, y: &str, layer: &str| {
        format!("(property \"{key}\" {value} (at 0 {y} 0) (layer \"{layer}\") (effects (font (size 1 1) (thickness 0.15))))")
    };
    let source = format!(
        "(footprint {q} (version {VERSION}) (generator \"ticad\") (layer \"F.Cu\") {} {})",
        field("Reference", "\"REF**\"", "-1.5", "F.SilkS"),
        field("Value", &q, "1.5", "F.Fab"),
    );
    let tree = ticad_sexpr::parse(&source).map_err(|e| LibError::Parse(e.to_string()))?;
    write_files(&[(file, ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal).into_bytes())])
}

/// Whether `new_name` only spells footprint `name` of the same directory in another case, so that
/// a file system that ignores case finds one file under both. Not so where the directory holds a
/// file of each spelling.
fn is_respelling(from: &PrettyLibrary, name: &str, to: &PrettyLibrary, new_name: &str) -> Result<bool, LibError> {
    if name == new_name || name.to_lowercase() != new_name.to_lowercase() || from.dir().canonicalize()? != to.dir().canonicalize()? {
        return Ok(false);
    }
    let entries: BTreeSet<OsString> = std::fs::read_dir(from.dir())?.map(|e| e.map(|e| e.file_name())).collect::<Result<_, _>>()?;
    Ok(![name, new_name].iter().all(|n| entries.contains(&OsString::from(format!("{n}.kicad_mod")))))
}

/// A checked copy or move of a footprint.
struct Transfer {
    source: PathBuf,
    dest: PathBuf,
    /// See [`is_respelling`].
    respelling: bool,
}

/// Where footprint `name` of `from` goes as `new_name` of `to`, checked: the source exists, the
/// destination library accepts it, and no other footprint is replaced unless `overwrite`.
fn transfer(from: &PrettyLibrary, name: &str, to: &PrettyLibrary, new_name: &str, overwrite: bool) -> Result<Transfer, LibError> {
    let source = existing_item(from, name)?;
    check_name(new_name)?;
    check_editable(to)?;
    let dest = item_file(to, new_name)?;
    if name == new_name && from.dir().canonicalize()? == to.dir().canonicalize()? {
        return Err(same_footprint(name));
    }
    let respelling = is_respelling(from, name, to, new_name)?;
    if dest.exists() && !overwrite && !respelling {
        return Err(exists_error(&dest));
    }
    Ok(Transfer { source, dest, respelling })
}

fn same_footprint(name: &str) -> LibError {
    LibError::InvalidId(format!("{name}: the source and the destination are the same footprint"))
}

/// Save footprint `name` of `from` as `new_name` of `to`, which may be the same library or another:
/// the copy and save-as of a footprint. The source may be read-only.
pub fn save_footprint_as(from: &PrettyLibrary, name: &str, to: &PrettyLibrary, new_name: &str, overwrite: bool) -> Result<(), LibError> {
    let Transfer { source, dest, respelling } = transfer(from, name, to, new_name, overwrite)?;
    // Where case is ignored there is one file, and no copy of it to make.
    if respelling && dest.exists() {
        return Err(same_footprint(name));
    }
    write_files(&[(dest, renamed(&source, new_name)?)])
}

/// Replace `source` by `dest`, a name that differs from it in case only, holding `bytes`. The old
/// file is set aside, not written over, until the new one is in place, so this works whether or
/// not the file system tells the two names apart.
fn respell(source: &Path, dest: &Path, bytes: Vec<u8>) -> Result<(), LibError> {
    let staged = temp_beside(dest);
    write_files(&[(staged.clone(), bytes)])?;
    let aside = temp_beside(source);
    let swapped = std::fs::rename(source, &aside).and_then(|()| {
        std::fs::rename(&staged, dest).inspect_err(|_| {
            let _ = std::fs::rename(&aside, source);
        })
    });
    if let Err(e) = swapped {
        let _ = std::fs::remove_file(&staged);
        return Err(e.into());
    }
    // The footprint is renamed by now; a leftover hidden file does not undo that.
    let _ = std::fs::remove_file(&aside);
    Ok(())
}

/// Move footprint `name` of `from` to `new_name` of `to`.
pub fn move_footprint(from: &PrettyLibrary, name: &str, to: &PrettyLibrary, new_name: &str, overwrite: bool) -> Result<(), LibError> {
    check_editable(from)?;
    let Transfer { source, dest, respelling } = transfer(from, name, to, new_name, overwrite)?;
    let bytes = renamed(&source, new_name)?;
    if respelling {
        return respell(&source, &dest, bytes);
    }
    let created = !dest.exists();
    write_files(&[(dest.clone(), bytes)])?;
    if let Err(e) = std::fs::remove_file(&source) {
        if created {
            let _ = std::fs::remove_file(&dest);
        }
        return Err(e.into());
    }
    Ok(())
}

/// Rename a footprint within its library; never replaces another.
pub fn rename_footprint(lib: &PrettyLibrary, name: &str, new_name: &str) -> Result<(), LibError> {
    move_footprint(lib, name, lib, new_name, false)
}

/// Delete a footprint.
pub fn delete_footprint(lib: &PrettyLibrary, name: &str, disposal: Disposal<'_>) -> Result<(), LibError> {
    check_editable(lib)?;
    let file = existing_item(lib, name)?;
    match disposal {
        Disposal::Trash(f) => Disposal::trash(f, &file),
        Disposal::Permanent => Ok(std::fs::remove_file(&file)?),
    }
}

/// A footprint as clipboard text: board-file text (the format of the board clipboard) holding the
/// footprint's node as the library has it, under its item name and not placed anywhere. A file in
/// the old `module` form is refused, since its text could not be pasted.
pub fn copy_footprint(lib: &PrettyLibrary, name: &str) -> Result<String, LibError> {
    let (_, mut tree) = read_item(&existing_item(lib, name)?)?;
    if !tree.is("footprint") {
        return Err(LibError::Parse(format!("{name} is in the old module format, which the clipboard does not take; move or save it instead")));
    }
    // The file name names the item, whatever the node says.
    if tree.arg(0).and_then(|a| a.as_str()) != Some(name) {
        set_name(&mut tree, name)?;
    }
    let version = tree.child_str("version").unwrap_or(VERSION).to_owned();
    let header = format!(
        "(kicad_pcb (version {version}) (generator \"ticad\") (generator_version \"0.1\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)))"
    );
    let mut board = ticad_sexpr::parse(&header).map_err(|e| LibError::Parse(e.to_string()))?;
    if let Some(list) = board.as_list_mut() {
        list.push(tree);
    }
    Ok(ticad_sexpr::to_kicad_string(&board, FormatMode::Normal))
}

/// Copy a footprint to clipboard text and delete it.
pub fn cut_footprint(lib: &PrettyLibrary, name: &str, disposal: Disposal<'_>) -> Result<String, LibError> {
    check_editable(lib)?;
    let text = copy_footprint(lib, name)?;
    delete_footprint(lib, name, disposal)?;
    Ok(text)
}

/// The footprint nodes of clipboard text: board-file text, or one bare footprint (what KiCad's
/// footprint editor copies). Placement and the data of an instance are removed; a footprint that
/// is turned, moved or flipped on a board is refused, since its file would not describe it.
fn clipboard_footprints(text: &str) -> Result<Vec<Sexpr>, LibError> {
    let tree = ticad_sexpr::parse(text).map_err(|e| LibError::Parse(format!("the clipboard text: {e}")))?;
    if tree.is("footprint") {
        return Ok(vec![tree]);
    }
    if !tree.is("kicad_pcb") {
        return Err(LibError::Parse("the clipboard holds no footprint".to_owned()));
    }
    let mut out = Vec::new();
    for node in tree.children("footprint") {
        let mut fp = node.clone();
        if let Some(at) = fp.child("at") {
            let zero = at.args().iter().all(|a| a.as_str().and_then(|v| v.parse::<f64>().ok()) == Some(0.0));
            if !zero || fp.child_str("layer") == Some("B.Cu") {
                let name = fp.arg(0).and_then(|a| a.as_str()).unwrap_or_default();
                return Err(LibError::Parse(format!(
                    "footprint {name} is copied from its place on a board; copy it from a library"
                )));
            }
        }
        strip_instance_data(&mut fp);
        out.push(fp);
    }
    if out.is_empty() {
        return Err(LibError::Parse("the clipboard holds no footprint".to_owned()));
    }
    Ok(out)
}

/// Remove what belongs to a footprint on a board and not to a library item.
pub(crate) fn strip_instance_data(fp: &mut Sexpr) {
    let Some(list) = fp.as_list_mut() else { return };
    list.retain(|c| !["at", "path", "sheetname", "sheetfile"].iter().any(|k| c.is(k)));
    for node in list.iter_mut() {
        if node.is("pad") {
            if let Some(pad) = node.as_list_mut() {
                pad.retain(|c| !["net", "pinfunction", "pintype"].iter().any(|k| c.is(k)));
            }
        } else if node.is("property")
            && node.arg(0).and_then(|a| a.as_str()) == Some("Reference")
            && let Some(value) = node.as_list_mut().and_then(|l| l.get_mut(2))
        {
            *value = Sexpr::Str("REF**".to_owned());
        }
    }
}

/// Give a pasted footprint the header a library file has.
fn add_header(fp: &mut Sexpr) {
    let missing_version = fp.child("version").is_none();
    let missing_generator = fp.child("generator").is_none();
    let Some(list) = fp.as_list_mut() else { return };
    let at = 2.min(list.len());
    if missing_generator {
        list.insert(at, Sexpr::List(vec![Sexpr::Atom("generator".into()), Sexpr::Str("ticad".into())]));
    }
    if missing_version {
        list.insert(at, Sexpr::List(vec![Sexpr::Atom("version".into()), Sexpr::Atom(VERSION.into())]));
    }
}

/// Paste the footprints of clipboard text into a library, all of them or none. Each keeps its own
/// name unless `name` gives the one footprint another. Returns the names written.
pub fn paste_footprints(lib: &PrettyLibrary, text: &str, name: Option<&str>, overwrite: bool) -> Result<Vec<String>, LibError> {
    check_editable(lib)?;
    let nodes = clipboard_footprints(text)?;
    if name.is_some() && nodes.len() > 1 {
        return Err(LibError::InvalidId(format!("one name cannot be given to {} footprints", nodes.len())));
    }
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    let mut files = Vec::new();
    for mut node in nodes {
        let own = node.arg(0).and_then(|a| a.as_str()).unwrap_or_default();
        // A footprint from a board is named `Library:name`.
        let new_name = name.unwrap_or_else(|| LibId::split(own).1).to_owned();
        check_name(&new_name)?;
        let file = item_file(lib, &new_name)?;
        if !seen.insert(new_name.clone()) {
            return Err(LibError::InvalidId(format!("the clipboard holds {new_name} twice")));
        }
        if file.exists() && !overwrite {
            return Err(exists_error(&file));
        }
        set_name(&mut node, &new_name)?;
        add_header(&mut node);
        let out = ticad_sexpr::to_kicad_string(&node, FormatMode::Normal);
        ticad_model::read::read_footprint_file(&out).map_err(|e| LibError::Parse(format!("footprint {new_name}: {e}")))?;
        files.push((file, out.into_bytes()));
        names.push(new_name);
    }
    write_files(&files)?;
    Ok(names)
}
