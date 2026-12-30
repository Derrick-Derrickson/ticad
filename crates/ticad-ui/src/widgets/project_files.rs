//! The Project Files tree (T4.103, ARCH_IO_007): the files of the open board's project, each with
//! its version-control status as an icon and text (UIG-133). A thread reads the files and their
//! status, and reads them again when a file or the state of the repository changes, so the UI
//! thread never reads the disk (UIG-107). A panel hosts the tree with [`ProjectFiles::show`], or
//! draws a tree of its own and takes the status of each row from here ([`ProjectFiles::follow`]
//! and [`ProjectFiles::row`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use egui::{vec2, Button, Response, RichText, Sense};
use ticad_engine::command::{Params, Value};
use ticad_project::{Change, FileStatus, Project, Vcs, VcsError, VcsRepo};

use crate::app::ShellState;
use crate::icons::{IconColorRole, IconSize};
use crate::tr;

/// How often the thread looks for changes.
const POLL: Duration = Duration::from_millis(250);

/// The version-control status of a file. A file with changes both staged and not staged is
/// `Modified`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    Unmodified,
    Modified,
    Staged,
    Untracked,
    Ignored,
    Conflicted,
}

impl FileState {
    fn of(f: &FileStatus) -> FileState {
        if [f.staged, f.unstaged].contains(&Some(Change::Conflicted)) {
            FileState::Conflicted
        } else if f.staged.is_none() && f.unstaged == Some(Change::New) {
            FileState::Untracked
        } else if f.unstaged.is_some() {
            FileState::Modified
        } else {
            FileState::Staged
        }
    }

    fn label(self) -> String {
        match self {
            FileState::Unmodified => tr!("project-files-unmodified"),
            FileState::Modified => tr!("project-files-modified"),
            FileState::Staged => tr!("project-files-staged"),
            FileState::Untracked => tr!("project-files-untracked"),
            FileState::Ignored => tr!("project-files-ignored"),
            FileState::Conflicted => tr!("project-files-conflicted"),
        }
    }

    fn tooltip(self) -> String {
        match self {
            FileState::Unmodified => tr!("project-files-tip-unmodified"),
            FileState::Modified => tr!("project-files-tip-modified"),
            FileState::Staged => tr!("project-files-tip-staged"),
            FileState::Untracked => tr!("project-files-tip-untracked"),
            FileState::Ignored => tr!("project-files-tip-ignored"),
            FileState::Conflicted => tr!("project-files-tip-conflicted"),
        }
    }

    /// The status of a folder that holds files in these states: the one most in need of notice,
    /// and `Ignored` only if every file is.
    pub fn of_folder(states: impl IntoIterator<Item = FileState>) -> Option<FileState> {
        states.into_iter().max_by_key(|s| match s {
            FileState::Ignored => 0,
            FileState::Unmodified => 1,
            FileState::Untracked => 2,
            FileState::Staged => 3,
            FileState::Modified => 4,
            FileState::Conflicted => 5,
        })
    }

    /// The icon of the state, with its meaning as tooltip.
    pub fn show_icon(self, ui: &mut egui::Ui, state: &mut ShellState) {
        let (icon, role) = self.icon();
        let colour = role.resolve(&state.ui_tokens);
        if let Some(image) = state.icons.image(ui, icon, IconSize::Menu, colour) {
            ui.add(image.alt_text(self.label())).on_hover_text(self.tooltip());
        }
    }

    /// The state in words (UIG-133).
    pub fn show_label(self, ui: &mut egui::Ui) {
        named_label(ui, &self.label(), None);
    }

    /// A different shape for each state, so the colour adds nothing that is needed.
    fn icon(self) -> (&'static str, IconColorRole) {
        match self {
            FileState::Unmodified => ("status-ok", IconColorRole::Inactive),
            FileState::Modified => ("status-warning", IconColorRole::Neutral),
            FileState::Staged => ("save", IconColorRole::Positive),
            FileState::Untracked => ("new", IconColorRole::Text),
            FileState::Ignored => ("more", IconColorRole::Inactive),
            FileState::Conflicted => ("status-error", IconColorRole::Negative),
        }
    }
}

/// What the tree asks of its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectFilesAction {
    /// Compare the board at this path, relative to the repository root, with the last commit.
    CompareWithLastCommit(String),
}

#[derive(Debug, PartialEq, Eq)]
struct ProjectFile {
    /// Relative to the project folder, with `/` separators.
    path: String,
    /// Relative to the repository root, as the `git.*` commands take it.
    repo_path: String,
    state: FileState,
    /// The index differs from HEAD.
    staged: bool,
    /// The last commit holds the file.
    committed: bool,
    /// Gone from the folder, though Git knows it.
    deleted: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Listing {
    NoRepository,
    /// The files, and the rows of the tree that shows them.
    Files(Vec<ProjectFile>, Vec<Row>),
    Failed(String),
}

/// The files of the project in `dir`: its inventory, with the files of its library folders.
fn project_files(dir: &Path) -> BTreeSet<String> {
    fn add(dir: &Path, path: String, out: &mut BTreeSet<String>) {
        let on_disk = dir.join(&path);
        match on_disk.symlink_metadata() {
            Ok(m) if m.is_dir() => {
                for entry in std::fs::read_dir(on_disk).into_iter().flatten().flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !name.starts_with('.') {
                        add(dir, format!("{path}/{name}"), out);
                    }
                }
            }
            Ok(_) => drop(out.insert(path)),
            Err(_) => {}
        }
    }
    let mut out = BTreeSet::new();
    let Ok(project) = Project::open_lenient(dir) else { return out };
    for entry in project.inventory().entries {
        // Libraries outside the project folder are not its files.
        let inside = Path::new(&entry.path).components().all(|c| matches!(c, Component::Normal(_)));
        if inside && !entry.path.is_empty() && !entry.path.starts_with('$') {
            add(project.dir(), entry.path, &mut out);
        }
    }
    out
}

/// The project folder relative to the root of the repository, ending in `/` unless it is the root.
fn prefix(repo: &VcsRepo, dir: &Path) -> String {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let (dir, root) = (real(dir), real(repo.root()));
    let inside = dir.strip_prefix(root).unwrap_or(Path::new(""));
    inside.components().map(|c| format!("{}/", c.as_os_str().to_string_lossy())).collect()
}

fn list(dir: &Path) -> Listing {
    let repo = match VcsRepo::open(dir) {
        Ok(repo) => repo,
        Err(VcsError::NotARepository(_)) => return Listing::NoRepository,
        Err(e) => return Listing::Failed(e.to_string()),
    };
    let status = match repo.status() {
        Ok(status) => status,
        Err(e) => return Listing::Failed(e.to_string()),
    };
    let prefix = prefix(&repo, dir);
    let mut changed = HashMap::new();
    // A repository inside this one is listed as its folder, ending in `/`.
    let mut nested = Vec::new();
    let mut paths = project_files(dir);
    for f in &status {
        let Some(path) = f.path.strip_prefix(&prefix) else { continue };
        if path.ends_with('/') {
            nested.push(path);
        } else {
            changed.insert(path, f);
            // Deleted and hidden files are not in the inventory.
            paths.insert(path.to_owned());
        }
    }
    let files = paths.into_iter().map(|path| {
        let repo_path = format!("{prefix}{path}");
        let found = changed.get(path.as_str());
        let state = match found {
            Some(f) => FileState::of(f),
            None if nested.iter().any(|n| path.starts_with(n)) => FileState::Untracked,
            None if repo.is_ignored(Path::new(&repo_path)).unwrap_or(false) => FileState::Ignored,
            None => FileState::Unmodified,
        };
        let staged = found.and_then(|f| f.staged);
        let committed = !matches!(state, FileState::Untracked | FileState::Ignored) && staged != Some(Change::New);
        let deleted = found.is_some_and(|f| {
            f.unstaged == Some(Change::Deleted) || (f.unstaged.is_none() && f.staged == Some(Change::Deleted))
        });
        ProjectFile { path, repo_path, state, staged: staged.is_some(), committed, deleted }
    });
    let files: Vec<ProjectFile> = files.collect();
    let rows = rows(&files);
    Listing::Files(files, rows)
}

/// Changes whenever a listing of `dir` may: the times and sizes of the project's files, of the
/// files `listed` last time, of the ignore files and of the repository's own state.
fn stamp(dir: &Path, listed: &[String]) -> u64 {
    fn add(path: PathBuf, hash: &mut DefaultHasher) {
        let Ok(meta) = path.symlink_metadata() else { return };
        (&path, meta.len(), meta.modified().ok()).hash(hash);
        if meta.is_dir() {
            let mut inside: Vec<_> = std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()).collect();
            inside.sort();
            for path in inside {
                add(path, hash);
            }
        }
    }
    let mut hash = DefaultHasher::new();
    let mut files = project_files(dir);
    files.extend(listed.iter().cloned());
    let mut paths: BTreeSet<PathBuf> = files.iter().map(|f| dir.join(f)).collect();
    let mut ignore: BTreeSet<PathBuf> = paths.iter().filter_map(|p| Some(p.parent()?.join(".gitignore"))).collect();
    let repo = VcsRepo::open(dir).ok();
    if let Some(repo) = &repo {
        let above = prefix(repo, dir);
        let mut folder = repo.root().to_path_buf();
        ignore.insert(folder.join(".gitignore"));
        for part in above.split_terminator('/') {
            folder.push(part);
            ignore.insert(folder.join(".gitignore"));
        }
    }
    repo.is_some().hash(&mut hash);
    paths.append(&mut ignore);
    paths.extend(repo.iter().flat_map(|r| r.state_files()));
    for path in paths {
        add(path, &mut hash);
    }
    hash.finish()
}

fn watch(dir: &Path, stop: &AtomicBool, tx: &Sender<Arc<Listing>>, wake: &dyn Fn()) {
    let mut listed = Vec::new();
    let mut seen = None;
    let mut sent: Option<Arc<Listing>> = None;
    while !stop.load(Ordering::Relaxed) {
        // Stamped before the listing is read, so a change made meanwhile is seen next time.
        let now = stamp(dir, &listed);
        if seen != Some(now) {
            seen = Some(now);
            let listing = Arc::new(list(dir));
            if let Listing::Files(files, _) = &*listing {
                listed = files.iter().map(|f| f.path.clone()).collect();
            }
            if sent.as_ref() != Some(&listing) {
                sent = Some(listing.clone());
                if tx.send(listing).is_err() {
                    return;
                }
                wake();
            }
        }
        std::thread::sleep(POLL);
    }
}

/// The thread that watches one project folder; dropping it stops the thread.
struct Watcher {
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<Arc<Listing>>,
}

impl Watcher {
    fn start(dir: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Watcher {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (folder, stopped) = (dir.clone(), stop.clone());
        // Without a thread the tree stays at "loading".
        let _ = std::thread::Builder::new()
            .name("ticad-project-files".to_owned())
            .spawn(move || watch(&folder, &stopped, &tx, &*wake));
        Watcher { dir, stop, rx }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Not joined: the UI thread must not wait for a status walk.
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// One line of the tree: a folder, or a file of the listing.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    depth: usize,
    name: String,
    /// The path of a folder, or of a file, relative to the project folder.
    path: String,
    file: Option<usize>,
}

/// The rows of the tree, folders before files at each level.
fn rows(files: &[ProjectFile]) -> Vec<Row> {
    let key = |path: &str| {
        let parts: Vec<&str> = path.split('/').collect();
        let last = parts.len() - 1;
        parts.into_iter().enumerate().map(|(i, p)| (i == last, p.to_owned())).collect::<Vec<_>>()
    };
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by_cached_key(|&i| key(&files[i].path));
    let mut out = Vec::new();
    let mut folders = HashSet::new();
    for i in order {
        let path = &files[i].path;
        for (depth, (end, _)) in path.match_indices('/').enumerate() {
            let folder = &path[..end];
            if folders.insert(folder) {
                let name = folder.rsplit('/').next().unwrap_or(folder);
                out.push(Row { depth, name: format!("{name}/"), path: folder.to_owned(), file: None });
            }
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        out.push(Row { depth: path.matches('/').count(), name, path: path.clone(), file: Some(i) });
    }
    out
}

/// A label whose text is also its accessible name.
fn named_label(ui: &mut egui::Ui, text: &str, colour: Option<egui::Color32>) {
    let mut rich = RichText::new(text);
    if let Some(colour) = colour {
        rich = rich.color(colour);
    }
    let response = ui.label(rich);
    crate::a11y::label_response(&response, egui::accesskit::Role::Label, text);
}

fn placeholder(ui: &mut egui::Ui, state: &ShellState, text: String) {
    named_label(ui, &text, Some(state.ui_tokens.fg_inactive));
}

/// Whether the statuses of a followed project are known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repository<'a> {
    /// Not read yet.
    Loading,
    /// The project is not in a Git repository.
    Missing,
    /// The status could not be read, and why.
    Failed(&'a str),
    Present,
}

/// The Project Files tree widget.
#[derive(Default)]
pub struct ProjectFiles {
    watcher: Option<Watcher>,
    listing: Option<Arc<Listing>>,
    /// The rows that are in no closed folder.
    visible: Vec<usize>,
    closed: HashSet<String>,
    selected: Option<String>,
}

impl ProjectFiles {
    pub fn new() -> Self {
        Self::default()
    }

    /// The status the tree shows for the file at `path`, relative to the project folder.
    pub fn state_of(&self, path: &str) -> Option<FileState> {
        self.file(path).map(|f| f.state)
    }

    /// The listed files, sorted by path.
    fn files(&self) -> &[ProjectFile] {
        match self.listing.as_deref() {
            Some(Listing::Files(files, _)) => files,
            _ => &[],
        }
    }

    fn file(&self, path: &str) -> Option<&ProjectFile> {
        let files = self.files();
        files.binary_search_by(|f| f.path.as_str().cmp(path)).ok().map(|i| &files[i])
    }

    /// The paths of the listed files, relative to the project folder, sorted.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files().iter().map(|f| f.path.as_str())
    }

    /// Whether Git knows the file at `path` and it is gone from the folder.
    pub fn is_deleted(&self, path: &str) -> bool {
        self.file(path).is_some_and(|f| f.deleted)
    }

    pub fn repository(&self) -> Repository<'_> {
        match self.listing.as_deref() {
            None => Repository::Loading,
            Some(Listing::NoRepository) => Repository::Missing,
            Some(Listing::Failed(error)) => Repository::Failed(error),
            Some(Listing::Files(..)) => Repository::Present,
        }
    }

    /// Follow the project folder `dir` on a thread and take the newest listing from it. True if
    /// the listing changed. [`ProjectFiles::show`] does this for the open board itself.
    pub fn follow(&mut self, dir: &Path, state: &ShellState) -> bool {
        let mut changed = false;
        if self.watcher.as_ref().is_none_or(|w| w.dir != dir) {
            self.watcher = Some(Watcher::start(dir.to_path_buf(), state.async_wake()));
            self.listing = None;
            self.closed.clear();
            self.visible.clear();
            changed = true;
        }
        if let Some(next) = self.watcher.as_ref().and_then(|w| w.rx.try_iter().last()) {
            self.listing = Some(next);
            self.update_visible();
            changed = true;
        }
        changed
    }

    /// One row of a host's tree for the file at `path`: the status icon, `name` to select, and the
    /// status in words, with the file's Git menu. `None`, and nothing drawn, for a file without a
    /// status.
    pub fn row(
        &self,
        ui: &mut egui::Ui,
        state: &mut ShellState,
        path: &str,
        name: &str,
        selected: bool,
    ) -> Option<(Response, Option<ProjectFilesAction>)> {
        let file = self.file(path)?;
        // A host does not compare boards, so it offers no comparison it could not make.
        Some(file_row(ui, state, file, name, selected, false))
    }

    fn update_visible(&mut self) {
        let Some(Listing::Files(_, rows)) = self.listing.as_deref() else {
            self.visible.clear();
            return;
        };
        let closed = &self.closed;
        let shown = |row: &Row| !row.path.match_indices('/').any(|(end, _)| closed.contains(&row.path[..end]));
        self.visible = rows.iter().enumerate().filter(|(_, row)| shown(row)).map(|(i, _)| i).collect();
    }

    /// Draw the tree of the open board's project. Stage and Unstage are sent to the engine; what
    /// the host has to do is returned.
    pub fn show(&mut self, ui: &mut egui::Ui, state: &mut ShellState) -> Option<ProjectFilesAction> {
        let Some(board) = state.board_path.as_deref() else {
            self.watcher = None;
            self.listing = None;
            placeholder(ui, state, tr!("project-files-no-board"));
            return None;
        };
        let dir = board.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
        self.follow(&dir, state);
        let Some(listing) = self.listing.clone() else {
            placeholder(ui, state, tr!("project-files-loading"));
            return None;
        };
        let (files, rows) = match &*listing {
            Listing::Files(files, rows) if !files.is_empty() => (files, rows),
            Listing::Files(..) => {
                placeholder(ui, state, tr!("project-files-empty"));
                return None;
            }
            Listing::NoRepository => {
                placeholder(ui, state, tr!("project-files-no-repository"));
                if ui.button(tr!("project-files-init")).clicked() {
                    state.send_command("git.init", Params::new());
                }
                return None;
            }
            Listing::Failed(error) => {
                placeholder(ui, state, error.clone());
                return None;
            }
        };
        let mut action = None;
        let mut toggled = None;
        let height = ui.spacing().interact_size.y;
        // Sideways too: a narrow panel must not hide the status.
        let scroll = egui::ScrollArea::both().id_salt("project_files").auto_shrink(false);
        scroll.show_rows(ui, height, self.visible.len(), |ui, range| {
            crate::a11y::record_scroll_clip(ui);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            for row in range.filter_map(|i| rows.get(*self.visible.get(i)?)) {
                ui.horizontal(|ui| {
                    ui.set_height(height);
                    ui.add_space(row.depth as f32 * ui.spacing().indent);
                    match row.file.map(|i| &files[i]) {
                        None => {
                            let open = !self.closed.contains(&row.path);
                            let (_, mut arrow) = ui.allocate_exact_size(vec2(16.0, height), Sense::hover());
                            arrow.rect = egui::Rect::from_center_size(arrow.rect.center(), vec2(8.0, 8.0));
                            egui::collapsing_header::paint_default_icon(ui, if open { 1.0 } else { 0.0 }, &arrow);
                            if ui.add(Button::selectable(false, &row.name)).clicked() {
                                toggled = Some(row.path.clone());
                            }
                        }
                        Some(file) => {
                            let selected = self.selected.as_ref() == Some(&file.path);
                            let (response, chosen) = file_row(ui, state, file, &row.name, selected, true);
                            if response.clicked() || response.secondary_clicked() {
                                self.selected = Some(file.path.clone());
                            }
                            action = chosen.or(action.take());
                        }
                    }
                });
            }
        });
        if let Some(folder) = toggled {
            if !self.closed.remove(&folder) {
                self.closed.insert(folder);
            }
            self.update_visible();
        }
        action
    }
}

fn file_row(
    ui: &mut egui::Ui,
    state: &mut ShellState,
    file: &ProjectFile,
    name: &str,
    selected: bool,
    can_compare: bool,
) -> (Response, Option<ProjectFilesAction>) {
    file.state.show_icon(ui, state);
    let response = ui.add(Button::selectable(selected, name)).on_hover_text(file.state.tooltip());
    // The row's menu takes the place of the panel's.
    state.panel_context_menu_handled |= response.secondary_clicked();
    let action = file_menu(&response, file, state, can_compare);
    file.state.show_label(ui);
    (response, action)
}

fn file_menu(
    response: &Response,
    file: &ProjectFile,
    state: &mut ShellState,
    can_compare: bool,
) -> Option<ProjectFilesAction> {
    let mut action = None;
    response.context_menu(|ui| {
        let item = |ui: &mut egui::Ui, enabled: bool, label: String| {
            let clicked = ui.add_enabled(enabled, Button::new(label)).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        let path = || Params::new().with("path", Value::Text(file.repo_path.clone()));
        let stageable = matches!(file.state, FileState::Modified | FileState::Untracked | FileState::Conflicted);
        if item(ui, stageable, tr!("project-files-stage")) {
            state.send_command("git.stage", path());
        }
        // Unstaging a conflicted file would throw away the sides of the conflict.
        if item(ui, file.staged && file.state != FileState::Conflicted, tr!("project-files-unstage")) {
            state.send_command("git.unstage", path());
        }
        // Boards are what ticad compares.
        let comparable = file.committed && file.path.ends_with(".kicad_pcb");
        if can_compare {
            if item(ui, comparable, tr!("project-files-compare")) {
                action = Some(ProjectFilesAction::CompareWithLastCommit(file.repo_path.clone()));
            }
        } else if file.path.ends_with(".kicad_pcb") {
            // Disabled, not hidden (UIG-008).
            ui.add_enabled(false, Button::new(tr!("project-files-compare")))
                .on_disabled_hover_text(tr!("project-panel-compare-unavailable"));
        }
    });
    action
}
