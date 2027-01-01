//! The files related to a project, grouped for the project context (REQ_UI_238, ARCH_UI_015).
//!
//! [`Project::inventory`] reads the project folder and its library tables. [`InventoryWatcher`]
//! keeps an inventory up to date on its own thread, so a UI never reads the disk for it.

use crate::watch::{FileWatcher, WatchTarget, WatchedKind};
use crate::{PathVars, Project, read_user_vars};
use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

/// How many folder levels below the project folder are listed.
const MAX_DEPTH: usize = 4;

/// Folders whose files are generated outputs, whatever their names.
const OUTPUT_DIRS: [&str; 10] =
    ["assembly", "fab", "fabrication", "gerber", "gerbers", "manufacturing", "output", "outputs", "plots", "production"];

/// The group a file is listed under, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FileGroup {
    Boards,
    Rules,
    Libraries,
    /// Output jobs and generated outputs.
    Outputs,
    Other,
}

impl FileGroup {
    pub const ALL: [FileGroup; 5] =
        [FileGroup::Boards, FileGroup::Rules, FileGroup::Libraries, FileGroup::Outputs, FileGroup::Other];

    pub fn as_str(self) -> &'static str {
        match self {
            FileGroup::Boards => "boards",
            FileGroup::Rules => "rules",
            FileGroup::Libraries => "libraries",
            FileGroup::Outputs => "outputs",
            FileGroup::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Board,
    Rules,
    FootprintLibrary,
    SymbolLibrary,
    ModelLibrary,
    OutputJob,
    Output,
    Project,
    Schematic,
    Config,
    Netlist,
    LibraryTable,
    Other,
}

impl FileKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Board => "board",
            FileKind::Rules => "rules",
            FileKind::FootprintLibrary => "footprint library",
            FileKind::SymbolLibrary => "symbol library",
            FileKind::ModelLibrary => "3D model library",
            FileKind::OutputJob => "output job",
            FileKind::Output => "output",
            FileKind::Project => "project",
            FileKind::Schematic => "schematic",
            FileKind::Config => "config",
            FileKind::Netlist => "netlist",
            FileKind::LibraryTable => "library table",
            FileKind::Other => "file",
        }
    }

    pub fn group(self) -> FileGroup {
        match self {
            FileKind::Board => FileGroup::Boards,
            FileKind::Rules => FileGroup::Rules,
            FileKind::FootprintLibrary | FileKind::SymbolLibrary | FileKind::ModelLibrary => FileGroup::Libraries,
            FileKind::OutputJob | FileKind::Output => FileGroup::Outputs,
            FileKind::Project
            | FileKind::Schematic
            | FileKind::Config
            | FileKind::Netlist
            | FileKind::LibraryTable
            | FileKind::Other => FileGroup::Other,
        }
    }
}

/// One file or library folder of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryEntry {
    /// Relative to the project folder, with `/` separators. A library table entry outside the
    /// project that is written with a path variable keeps its written form.
    pub path: String,
    /// Where `path` points, for an entry that keeps its written form and whose variables are
    /// all defined.
    pub location: Option<PathBuf>,
    pub kind: FileKind,
    /// The library table nickname, for a library a project table names.
    pub name: Option<String>,
    /// Set by [`Inventory::mark`].
    pub open: bool,
    /// Holds changes that are not saved yet.
    pub modified: bool,
    /// Named by a library table but not found on disk.
    pub missing: bool,
}

impl InventoryEntry {
    pub fn group(&self) -> FileGroup {
        self.kind.group()
    }
}

/// The files of a project, sorted by group and then path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    /// The absolute project folder the entry paths are relative to.
    root: PathBuf,
    pub entries: Vec<InventoryEntry>,
}

impl Inventory {
    pub fn group(&self, group: FileGroup) -> impl Iterator<Item = &InventoryEntry> {
        self.entries.iter().filter(move |e| e.group() == group)
    }

    /// Mark the files a session has open and those with unsaved changes.
    pub fn mark(&mut self, open: &[PathBuf], modified: &[PathBuf]) {
        let open: HashSet<PathBuf> = open.iter().map(|p| same_file_key(p)).collect();
        let modified: HashSet<PathBuf> = modified.iter().map(|p| same_file_key(p)).collect();
        if open.is_empty() && modified.is_empty() {
            return;
        }
        for e in &mut self.entries {
            let key = same_file_key(&self.root.join(&e.path));
            e.open |= open.contains(&key);
            e.modified |= modified.contains(&key);
        }
    }
}

/// `p` as an absolute path without `.` and `..` parts, without reading the disk.
fn normal(p: &Path) -> PathBuf {
    let p = if p.as_os_str().is_empty() { Path::new(".") } else { p };
    let mut out = PathBuf::new();
    for c in std::path::absolute(p).unwrap_or_else(|_| p.to_owned()).components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

fn same_file_key(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| normal(p))
}

fn slashed(p: &Path) -> String {
    let parts: Vec<_> = p.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    // The OS split the components; "/" is the inventory's separator on every system.
    parts.join("/")
}

/// `p` relative to `root`, both normal; `..` parts where `p` is outside it.
fn relative(p: &Path, root: &Path) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (p.components().collect(), root.components().collect());
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if common == 0 {
        return p.display().to_string();
    }
    let mut out = PathBuf::new();
    out.extend(std::iter::repeat_n("..", b.len() - common));
    out.extend(&a[common..]);
    slashed(&out)
}

/// Hidden, backup, autosave, lock and temporary files are not part of the project's contents.
pub(crate) fn ignored(name: &str) -> bool {
    name.starts_with(['.', '~', '#'])
        || name.starts_with("_autosave-")
        || name.ends_with('~')
        || name.ends_with("-bak")
        || name.ends_with("-backups")
        || name.ends_with(".bak")
        || name.ends_with(".lck")
        || name.rsplit_once('.').is_some_and(|(_, ext)| ext.starts_with("tmp"))
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

fn folder_library(name: &str) -> Option<FileKind> {
    match extension(name).as_str() {
        "pretty" => Some(FileKind::FootprintLibrary),
        "kicad_symdir" => Some(FileKind::SymbolLibrary),
        "3dshapes" => Some(FileKind::ModelLibrary),
        _ => None,
    }
}

/// The kind of the file at `rel`; `designs` are the names of the project's boards.
fn file_kind(rel: &str, designs: &BTreeSet<String>) -> FileKind {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if name == "fp-lib-table" || name == "sym-lib-table" {
        return FileKind::LibraryTable;
    }
    if name == "ticad.toml" {
        return FileKind::Config;
    }
    if name.ends_with(".ticad.net") {
        return FileKind::Netlist;
    }
    let ext = extension(name);
    match ext.as_str() {
        "kicad_pcb" => FileKind::Board,
        "kicad_dru" => FileKind::Rules,
        "kicad_pro" => FileKind::Project,
        "kicad_sch" => FileKind::Schematic,
        "kicad_mod" => FileKind::FootprintLibrary,
        "kicad_sym" => FileKind::SymbolLibrary,
        "kicad_jobset" | "ticad_job" => FileKind::OutputJob,
        // Extensions only fabrication output uses.
        "gbr" | "gbrjob" | "gtl" | "gbl" | "gts" | "gbs" | "gto" | "gbo" | "gtp" | "gbp" | "gko" | "gm1" | "drl"
        | "xln" | "pos" | "d356" => FileKind::Output,
        // Formats that are also inputs or documentation: outputs when they are in an output
        // folder or named after a board.
        "pdf" | "svg" | "dxf" | "csv" | "xml" | "net" | "ipc" | "step" | "stp" | "stl" | "glb" | "wrl" | "png"
        | "zip" => {
            let in_output_dir = rel
                .split_once('/')
                .is_some_and(|(top, _)| OUTPUT_DIRS.contains(&top.to_ascii_lowercase().as_str()));
            let named_after_board = designs.iter().any(|d| {
                name.strip_prefix(d.as_str()).is_some_and(|rest| rest.starts_with(['-', '_', '.']))
            });
            if in_output_dir || named_after_board { FileKind::Output } else { FileKind::Other }
        }
        _ => FileKind::Other,
    }
}

#[derive(Default)]
struct Walk {
    /// Relative paths of files.
    files: Vec<String>,
    /// Relative paths of library folders.
    libraries: Vec<(String, FileKind)>,
    /// Every folder that was listed.
    folders: Vec<PathBuf>,
}

impl Walk {
    fn folder(&mut self, dir: &Path, rel: &str, depth: usize) {
        self.folders.push(dir.to_owned());
        let Ok(read) = std::fs::read_dir(dir) else { return };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if ignored(&name) {
                continue;
            }
            let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let path = entry.path();
            if !path.is_dir() {
                self.files.push(child);
            } else if let Some(kind) = folder_library(&name) {
                self.libraries.push((child, kind));
            } else if depth < MAX_DEPTH && entry.file_type().is_ok_and(|t| !t.is_symlink()) {
                // Links to folders are not followed, so a link cycle cannot be walked.
                self.folder(&path, &child, depth + 1);
            }
        }
    }
}

/// The inventory of `project`, and what to watch to notice that it has changed: the listed
/// folders, the files that say where libraries are, and the folders libraries are expected in.
fn scan(project: &Project) -> (Inventory, Vec<WatchTarget>) {
    let root = normal(project.dir());
    let mut walk = Walk::default();
    walk.folder(&root, "", 0);

    let user = ticad_platform::config_dir()
        .and_then(|c| read_user_vars(&c.join("ticad").join("paths.toml")).ok())
        .unwrap_or_default();
    // `${KIPRJMOD}` is the absolute folder, whatever form the project was opened by.
    let vars = PathVars::new(&root, crate::vars_from_table(project.config()), user);

    let mut entries: Vec<InventoryEntry> = Vec::new();
    let entry = |path: String, kind, name, missing| InventoryEntry { path, location: None, kind, name, open: false, modified: false, missing };
    let mut listed: HashSet<PathBuf> = HashSet::new();
    let mut config: BTreeSet<PathBuf> = [project.config_path().file_name(), Some("fp-lib-table".as_ref()), Some("sym-lib-table".as_ref())]
        .into_iter()
        .flatten()
        .map(|n| root.join(n))
        .collect();
    let mut expected: BTreeSet<PathBuf> = BTreeSet::new();

    for (table, kind) in [("fp-lib-table", FileKind::FootprintLibrary), ("sym-lib-table", FileKind::SymbolLibrary)] {
        // A table that cannot be read is still listed as a file; it names no libraries.
        let Ok(text) = std::fs::read_to_string(root.join(table)) else { continue };
        let Ok(tree) = ticad_sexpr::parse(&text) else { continue };
        for lib in tree.children("lib") {
            let (Some(name), Some(uri)) = (lib.child_str("name"), lib.child_str("uri")) else { continue };
            let Some(resolved) = vars.resolve_path(uri).ok().map(|p| normal(&root.join(p))) else {
                entries.push(entry(uri.to_owned(), kind, Some(name.to_owned()), true));
                continue;
            };
            let by_variable = uri.contains("${") && !uri.starts_with("${KIPRJMOD}");
            let written = by_variable && !resolved.starts_with(&root);
            let path = if written { uri.to_owned() } else { relative(&resolved, &root) };
            if let Some(dir) = resolved.ancestors().skip(1).find(|a| a.is_dir()) {
                expected.insert(dir.to_owned());
            }
            let mut e = entry(path, kind, Some(name.to_owned()), !resolved.exists());
            e.location = written.then(|| resolved.clone());
            entries.push(e);
            listed.insert(resolved);
        }
    }

    let mut designs: BTreeSet<String> = walk
        .files
        .iter()
        .filter(|f| !f.contains('/'))
        .filter_map(|f| f.strip_suffix(".kicad_pcb").or_else(|| f.strip_suffix(".kicad_pro")))
        .map(str::to_owned)
        .collect();
    designs.extend(project.pro_path().file_stem().map(|n| n.to_string_lossy().into_owned()));

    let unsaved: HashSet<PathBuf> = project.unsaved_files().iter().map(|p| normal(p)).collect();
    let files = walk.files.iter().map(|f| (f, file_kind(f, &designs)));
    for (rel, kind) in files.chain(walk.libraries.iter().map(|(p, k)| (p, *k))) {
        // A footprint inside a library folder is not walked; a loose one is an ordinary file.
        let kind = if kind == FileKind::FootprintLibrary && extension(rel) == "kicad_mod" { FileKind::Other } else { kind };
        let path = root.join(rel);
        if !listed.contains(&path) {
            let mut e = entry(rel.clone(), kind, None, false);
            e.modified = unsaved.contains(&path);
            entries.push(e);
        }
    }
    entries.sort_by(|a, b| (a.group(), &a.path, &a.name).cmp(&(b.group(), &b.path, &b.name)));

    config.extend(expected.iter().cloned());
    config.extend(walk.folders.iter().cloned());
    let targets = config
        .into_iter()
        .map(|p| {
            let kind = if p.is_dir() { WatchedKind::Library } else { WatchedKind::Rules };
            WatchTarget::new(p, kind)
        })
        .collect();
    (Inventory { root, entries }, targets)
}

impl Project {
    /// The project's related files (REQ_UI_238): what is in the project folder, down to a few
    /// levels, and the libraries its project library tables name. This reads the disk; a UI
    /// uses [`InventoryWatcher`] instead.
    pub fn inventory(&self) -> Inventory {
        scan(self).0
    }
}

/// A thread that sends the inventory of a project, and sends it again each time it changes.
/// Dropping the handle stops the thread.
pub struct InventoryWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl InventoryWatcher {
    /// Watch the project of a board file or folder, as [`Project::open`] takes it, looking for
    /// changes every `interval`. `wake` runs after each inventory is sent.
    pub fn start_with_interval(
        dir_or_board: impl Into<PathBuf>,
        interval: Duration,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> (InventoryWatcher, Receiver<Inventory>) {
        let path = dir_or_board.into();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let stopped = stop.clone();
        let thread = std::thread::Builder::new()
            .name("ticad-inventory".into())
            .spawn(move || watch(&path, interval, &stopped, &tx, &*wake))
            .expect("spawn ticad-inventory thread");
        (InventoryWatcher { stop, thread: Some(thread) }, rx)
    }

    /// [`InventoryWatcher::start_with_interval`] at the file watcher's usual interval.
    pub fn start(
        dir_or_board: impl Into<PathBuf>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> (InventoryWatcher, Receiver<Inventory>) {
        Self::start_with_interval(dir_or_board, crate::watch::DEFAULT_WATCH_INTERVAL, wake)
    }
}

impl Drop for InventoryWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn watch(path: &Path, interval: Duration, stop: &AtomicBool, tx: &mpsc::Sender<Inventory>, wake: &dyn Fn()) {
    let (watcher, events) = FileWatcher::start_with_interval(Vec::new(), interval, Arc::new(|| {}));
    let read = || match Project::open_lenient(path) {
        Ok(project) => scan(&project),
        // No project there (yet): watch the folder for one.
        Err(_) => (Inventory::default(), vec![WatchTarget::new(path, WatchedKind::Library)]),
    };
    let mut sent: Option<Inventory> = None;
    while !stop.load(Ordering::Relaxed) {
        // The watcher takes its stamps before the scan that is sent, so no change is lost
        // between the two. The rounds are limited in case folders never stop changing.
        let (mut inventory, mut targets) = read();
        for _ in 0..3 {
            watcher.set_targets_and_wait(targets.clone());
            let (next, next_targets) = read();
            inventory = next;
            let settled = next_targets == targets;
            targets = next_targets;
            if settled {
                break;
            }
        }
        if sent.as_ref() != Some(&inventory) {
            if tx.send(inventory.clone()).is_err() {
                return;
            }
            sent = Some(inventory);
            wake();
        }
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            match events.recv_timeout(Duration::from_millis(50)) {
                Ok(_) => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        while events.try_recv().is_ok() {}
    }
}
