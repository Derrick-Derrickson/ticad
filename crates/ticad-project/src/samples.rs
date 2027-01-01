//! The shipped sample designs (REQ_UI_270, ARCH_UI_015). Each is a project folder under the
//! samples directory with a `sample.toml` that describes it and a board named after the folder.
//! The installed files are read-only, so a sample is opened as a writable copy.

use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct SampleError(pub String);

impl std::fmt::Display for SampleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SampleError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub name: String,
    pub description: String,
    /// The installed project folder.
    pub dir: PathBuf,
}

/// A user's copy of a sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleCopy {
    pub board: PathBuf,
    /// The copy was already there and was left as it is.
    pub existed: bool,
}

fn at(path: &Path, e: impl std::fmt::Display) -> SampleError {
    SampleError(format!("{}: {e}", path.display()))
}

/// Where the shipped samples are: `samples` in ticad's data directory (see
/// [`ticad_platform::bundled_data_dir`]), else the source tree, beside the program, or a system
/// data folder.
pub fn samples_dir() -> Option<PathBuf> {
    if let Some(data) = ticad_platform::bundled_data_dir() {
        return Some(data.join("samples")).filter(|d| d.is_dir());
    }
    // Found at run time, so that no path of the build machine is in the binary: cargo sets the
    // variable for `cargo run` and `cargo test`.
    let mut candidates: Vec<PathBuf> =
        std::env::var_os("CARGO_MANIFEST_DIR").map(|d| PathBuf::from(d).join("../../share/samples")).into_iter().collect();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.extend(["share/samples", "../../share/samples"].map(|r| dir.join(r)));
    }
    candidates.extend(ticad_platform::system_data_dirs().into_iter().map(|d| d.join("ticad").join("samples")));
    candidates.into_iter().find(|c| c.is_dir())
}

/// The folder copies go to when none is named: `ticad/samples` in the user's documents folder.
pub fn default_copy_dir() -> Option<PathBuf> {
    ticad_platform::documents_dir().map(|d| d.join("ticad").join("samples"))
}

/// The samples under `root`, by name.
pub fn list_samples(root: &Path) -> Result<Vec<Sample>, SampleError> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root).map_err(|e| at(root, e))? {
        let dir = entry.map_err(|e| at(root, e))?.path();
        let meta = dir.join("sample.toml");
        let Some(name) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
        if !meta.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&meta).map_err(|e| at(&meta, e))?;
        let table: toml::Table = text.parse().map_err(|e| at(&meta, e))?;
        let description = table.get("description").and_then(|v| v.as_str()).ok_or_else(|| at(&meta, "no description"))?.to_owned();
        out.push(Sample { name, description, dir });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Every file under `dir`, as paths relative to it, sorted.
fn files_under(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<(), SampleError> {
    let here = dir.join(rel);
    for entry in std::fs::read_dir(&here).map_err(|e| at(&here, e))? {
        let entry = entry.map_err(|e| at(&here, e))?;
        let child = rel.join(entry.file_name());
        if entry.path().is_dir() {
            files_under(dir, &child, out)?;
        } else {
            out.push(child);
        }
    }
    out.sort();
    Ok(())
}

/// `path` with the links of its existing part resolved, so that it can be compared.
fn resolved(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    for ancestor in path.ancestors() {
        if let Ok(real) = ancestor.canonicalize() {
            return real.join(path.strip_prefix(ancestor).unwrap_or(Path::new("")));
        }
    }
    path
}

/// A new file with the bytes of `source`: writable even when `source` is read-only, and never
/// written over an existing file.
fn copy_new(source: &Path, target: &Path) -> Result<(), SampleError> {
    let bytes = std::fs::read(source).map_err(|e| at(source, e))?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(target).map_err(|e| at(target, e))?;
    file.write_all(&bytes).map_err(|e| {
        // A part-written board would pass for a complete copy.
        let _ = std::fs::remove_file(target);
        at(target, e)
    })
}

/// Copy the sample `name` of `root` to the folder `parent/name`. A copy that already holds the
/// sample's board is returned as it is. Any other file in the way is an error, and nothing is
/// written then.
pub fn copy_sample(root: &Path, name: &str, parent: &Path) -> Result<SampleCopy, SampleError> {
    let samples = list_samples(root)?;
    let sample = samples.iter().find(|s| s.name == name).ok_or_else(|| {
        let names: Vec<&str> = samples.iter().map(|s| s.name.as_str()).collect();
        SampleError(format!("no sample '{name}': the samples are {}", names.join(", ")))
    })?;
    let dest = parent.join(name);
    if resolved(&dest).starts_with(resolved(root)) {
        return Err(SampleError(format!("{}: choose a folder outside the installed samples", dest.display())));
    }
    let board_name = PathBuf::from(format!("{name}.kicad_pcb"));
    let board = dest.join(&board_name);
    if board.is_file() {
        return Ok(SampleCopy { board, existed: true });
    }
    let mut files = Vec::new();
    files_under(&sample.dir, Path::new(""), &mut files)?;
    if let Some(taken) = files.iter().map(|f| dest.join(f)).find(|t| t.exists()) {
        return Err(SampleError(format!("{} already exists", taken.display())));
    }
    // The board goes last: its presence marks a complete copy.
    files.sort_by_key(|f| *f == board_name);
    let mut written = Vec::new();
    for file in &files {
        let target = dest.join(file);
        let folder = target.parent().unwrap_or(&dest);
        let done = std::fs::create_dir_all(folder).map_err(|e| at(folder, e)).and_then(|()| copy_new(&sample.dir.join(file), &target));
        if let Err(e) = done {
            for w in written {
                let _ = std::fs::remove_file(w);
            }
            return Err(e);
        }
        written.push(target);
    }
    Ok(SampleCopy { board, existed: false })
}
