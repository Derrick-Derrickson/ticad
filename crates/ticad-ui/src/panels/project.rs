//! The Project panel (T5.023, REQ_UI_238, REQ_UI_241, ARCH_UI_015): a tree of the open board's
//! project files in their inventory groups, each with its version-control status from
//! [`ProjectFiles`] as icon and text, and marked when it is unsaved or missing. One thread reads
//! the inventory and another the status, so the UI thread never reads the disk (UIG-107).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use egui::{vec2, Button, EventFilter, Key, Modifiers, Response, RichText, Sense};
use ticad_engine::command::Params;
use ticad_project::{FileGroup, FileKind, Inventory, InventoryWatcher};

use crate::app::{Shell, ShellState};
use crate::documents::DocumentSlot;
use crate::icons::{IconColorRole, IconSize};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::project_files::{FileState, ProjectFiles, Repository};

/// Stable panel identifier used in saved layouts and `panel.show project` (UIG-021).
pub const PANEL_ID: &str = "project";

/// Opens a file with the application the desktop has for it.
pub type Opener = Box<dyn Fn(&Path) -> io::Result<()>>;

/// One file or library folder of the tree.
struct Item {
    group: FileGroup,
    /// Relative to the project folder, as the inventory writes it.
    path: String,
    /// Where `path` points, if it keeps a path variable.
    location: Option<PathBuf>,
    /// The library table nickname.
    name: Option<String>,
    /// `None` for a file only Git knows of.
    kind: Option<FileKind>,
    /// Named by a library table but not on disk.
    missing: bool,
    unsaved: bool,
    /// The files of a library folder.
    children: Vec<String>,
    /// The status of a library folder, from its files.
    folder_state: Option<FileState>,
}

/// What a row stands for; it stays the same when the tree is filled again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum RowKey {
    Group(FileGroup),
    File { path: String, name: Option<String> },
    /// A file inside a library folder.
    Child(String),
}

#[derive(Clone, Copy)]
enum RowKind {
    Group(FileGroup),
    Item(usize),
    Child(usize, usize),
}

/// The thread that follows the project's inventory.
struct Follower {
    dir: PathBuf,
    rx: Receiver<Inventory>,
    /// Some until dropped.
    watcher: Option<InventoryWatcher>,
}

impl Drop for Follower {
    fn drop(&mut self) {
        // Dropping the watcher waits for its scan, which the UI thread must not.
        if let Some(watcher) = self.watcher.take() {
            let _ = std::thread::Builder::new().spawn(move || drop(watcher));
        }
    }
}

/// The Project panel.
pub struct ProjectPanel {
    board: Option<PathBuf>,
    follower: Option<Follower>,
    inventory: Option<Inventory>,
    status: ProjectFiles,
    items: Vec<Item>,
    rows: Vec<RowKind>,
    /// The items and rows are older than the inventory, the status or what is open in the tree.
    stale: bool,
    closed_groups: BTreeSet<FileGroup>,
    open_libraries: HashSet<String>,
    selected: Option<RowKey>,
    /// The row that is to take the keyboard focus.
    focus: Option<usize>,
    /// The rows drawn last frame.
    drawn: std::ops::Range<usize>,
    /// The open documents' boards, as they were opened and made absolute.
    open: Vec<(PathBuf, PathBuf)>,
    unsaved: HashSet<PathBuf>,
    opener: Opener,
}

impl Default for ProjectPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// `path` as an absolute path, without reading the disk.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The group of a file that only Git knows of, such as a deleted one.
fn group_of(path: &str) -> FileGroup {
    if path.ends_with(".kicad_pcb") {
        FileGroup::Boards
    } else if path.ends_with(".kicad_dru") {
        FileGroup::Rules
    } else {
        FileGroup::Other
    }
}

fn group_label(group: FileGroup) -> String {
    match group {
        FileGroup::Boards => tr!("project-panel-boards", context: "Project tree group"),
        FileGroup::Rules => tr!("project-panel-rules", context: "Project tree group"),
        FileGroup::Libraries => tr!("project-panel-libraries", context: "Project tree group"),
        FileGroup::Outputs => tr!("project-panel-outputs", context: "Project tree group"),
        FileGroup::Other => tr!("project-panel-other", context: "Project tree group"),
    }
}

/// An icon and the word for it (UIG-133).
fn mark(ui: &mut egui::Ui, state: &mut ShellState, icon: &str, role: IconColorRole, text: &str) {
    if let Some(image) = state.icons.image(ui, icon, IconSize::Menu, role.resolve(&state.ui_tokens)) {
        ui.add(image.alt_text(text));
    }
    let response = ui.label(text);
    crate::a11y::label_response(&response, egui::accesskit::Role::Label, text);
}

fn note(ui: &mut egui::Ui, state: &ShellState, text: &str) {
    let response = ui.label(RichText::new(text).color(state.ui_tokens.fg_inactive));
    crate::a11y::label_response(&response, egui::accesskit::Role::Label, text);
}

/// The space of the arrow that opens a row, drawn if the row has one.
fn arrow(ui: &mut egui::Ui, height: f32, open: Option<bool>) -> Response {
    // Not focusable: from the keyboard the left and right arrows open and close a row.
    let (_, mut response) = ui.allocate_exact_size(vec2(16.0, height), Sense::CLICK);
    if let Some(open) = open {
        let cell = response.rect;
        response.rect = egui::Rect::from_center_size(cell.center(), vec2(8.0, 8.0));
        egui::collapsing_header::paint_default_icon(ui, if open { 1.0 } else { 0.0 }, &response);
        response.rect = cell;
    }
    response
}

impl ProjectPanel {
    pub fn new() -> Self {
        Self {
            board: None,
            follower: None,
            inventory: None,
            status: ProjectFiles::new(),
            items: Vec::new(),
            rows: Vec::new(),
            stale: false,
            closed_groups: BTreeSet::new(),
            open_libraries: HashSet::new(),
            selected: None,
            focus: None,
            drawn: 0..0,
            open: Vec::new(),
            unsaved: HashSet::new(),
            opener: Box::new(ticad_platform::open_path),
        }
    }

    /// Default placement: hidden on the leading dock edge (shown by `panel.show project`).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Leading)
    }

    /// Register the Project panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Replace the desktop's way of opening a file, so that a test starts no application.
    pub fn set_opener(&mut self, opener: Opener) {
        self.opener = opener;
    }

    /// Whether the files of the project and their statuses have both been read.
    pub fn is_loaded(&self) -> bool {
        self.inventory.is_some() && self.status.repository() != Repository::Loading
    }

    /// Note which boards are open as documents, and which of them have unsaved changes.
    pub(crate) fn set_documents(&mut self, slots: &[DocumentSlot]) {
        let paths = || slots.iter().filter_map(|s| s.path.as_ref().map(|p| (p, s.unsaved)));
        self.open = paths().map(|(p, _)| (p.clone(), absolute(p))).collect();
        self.unsaved = paths().filter(|(_, unsaved)| *unsaved).map(|(p, _)| absolute(p)).collect();
    }

    /// The folder of the project: that of the open board.
    fn dir(&self) -> Option<PathBuf> {
        let parent = self.board.as_deref()?.parent();
        Some(parent.filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf())
    }

    fn follow(&mut self, state: &ShellState) {
        let Some(dir) = self.dir() else { return };
        if self.follower.as_ref().is_none_or(|f| f.dir != dir) {
            let board = self.board.clone().unwrap_or_else(|| dir.clone());
            let (watcher, rx) = InventoryWatcher::start(board, state.async_wake());
            self.follower = Some(Follower { dir: dir.clone(), rx, watcher: Some(watcher) });
            self.inventory = None;
            self.selected = None;
            self.open_libraries.clear();
            self.stale = true;
        }
        if let Some(next) = self.follower.as_ref().and_then(|f| f.rx.try_iter().last()) {
            self.inventory = Some(next);
            self.stale = true;
        }
        self.stale |= self.status.follow(&dir, state);
    }

    /// Fill the items from the inventory and the files Git knows of, and the rows from them.
    fn rebuild(&mut self) {
        self.stale = false;
        self.items.clear();
        self.rows.clear();
        let Some(inventory) = &self.inventory else { return };
        let mut listed = HashSet::new();
        let mut libraries: HashMap<&str, usize> = HashMap::new();
        for e in &inventory.entries {
            // A table may name a library twice; a row is in the tree once.
            let twice = |i: &Item| i.group == e.group() && i.path == e.path && i.name == e.name;
            if self.items.last().is_some_and(twice) {
                continue;
            }
            if e.group() == FileGroup::Libraries {
                libraries.insert(e.path.as_str(), self.items.len());
            }
            listed.insert(e.path.as_str());
            self.items.push(Item {
                group: e.group(),
                path: e.path.clone(),
                location: e.location.clone(),
                name: e.name.clone(),
                kind: Some(e.kind),
                missing: e.missing,
                unsaved: e.modified,
                children: Vec::new(),
                folder_state: None,
            });
        }
        let mut extra = BTreeSet::new();
        for path in self.status.paths() {
            let library = path.match_indices('/').find_map(|(end, _)| libraries.get(&path[..end]));
            if let Some(&at) = library {
                self.items[at].children.push(path.to_owned());
            } else if !listed.contains(path) {
                extra.insert(path);
            }
        }
        self.items.extend(extra.into_iter().map(|path| Item {
            group: group_of(path),
            path: path.to_owned(),
            location: None,
            name: None,
            kind: None,
            missing: false,
            unsaved: false,
            children: Vec::new(),
            folder_state: None,
        }));
        for item in &mut self.items {
            item.folder_state =
                FileState::of_folder(item.children.iter().filter_map(|c| self.status.state_of(c)));
        }
        self.items.sort_by(|a, b| (a.group, &a.path, &a.name).cmp(&(b.group, &b.path, &b.name)));
        if self.items.is_empty() {
            return;
        }
        for group in FileGroup::ALL {
            self.rows.push(RowKind::Group(group));
            if self.closed_groups.contains(&group) {
                continue;
            }
            for (at, item) in self.items.iter().enumerate().filter(|(_, i)| i.group == group) {
                self.rows.push(RowKind::Item(at));
                if self.open_libraries.contains(&item.path) {
                    self.rows.extend((0..item.children.len()).map(|c| RowKind::Child(at, c)));
                }
            }
        }
        if self.focus.is_some() {
            self.focus = self.selected_row();
        }
    }

    /// Where the selected row is now.
    fn selected_row(&self) -> Option<usize> {
        let key = self.selected.as_ref()?;
        self.rows.iter().position(|&row| self.key(row) == *key)
    }

    fn key(&self, row: RowKind) -> RowKey {
        match row {
            RowKind::Group(group) => RowKey::Group(group),
            RowKind::Item(at) => {
                RowKey::File { path: self.items[at].path.clone(), name: self.items[at].name.clone() }
            }
            RowKind::Child(at, child) => RowKey::Child(self.items[at].children[child].clone()),
        }
    }

    /// Whether `row` is the file row `key`, found without building a key for every row.
    fn is_file(&self, row: RowKind, key: &RowKey) -> bool {
        match (row, key) {
            (RowKind::Item(at), RowKey::File { path, name }) => {
                self.items[at].path == *path && self.items[at].name == *name
            }
            (RowKind::Child(at, child), RowKey::Child(path)) => self.items[at].children[child] == *path,
            _ => false,
        }
    }

    /// Open or close what a row holds; `None` turns it over.
    fn set_open(&mut self, row: RowKind, open: Option<bool>) {
        match row {
            RowKind::Group(group) => {
                if open.unwrap_or_else(|| self.closed_groups.contains(&group)) {
                    self.closed_groups.remove(&group);
                } else {
                    self.closed_groups.insert(group);
                }
            }
            RowKind::Item(at) if !self.items[at].children.is_empty() => {
                let path = &self.items[at].path;
                if open.unwrap_or_else(|| !self.open_libraries.contains(path)) {
                    self.open_libraries.insert(path.clone());
                } else {
                    self.open_libraries.remove(path);
                }
            }
            _ => return,
        }
        self.stale = true;
    }

    /// Do what activating the file row `row` does.
    fn activate(&self, row: RowKind, state: &mut ShellState, ctx: &egui::Context) {
        let (item, path) = match row {
            RowKind::Group(_) => return,
            RowKind::Item(at) => (&self.items[at], self.items[at].path.as_str()),
            RowKind::Child(at, child) => (&self.items[at], self.items[at].children[child].as_str()),
        };
        let Some(dir) = self.dir() else { return };
        let missing = item.missing && matches!(row, RowKind::Item(_)) || self.status.is_deleted(path);
        if missing {
            state.status.set_transient(tr!(
                "project-panel-file-missing",
                context: "Status message on activating a missing file",
                file = path
            ));
            return;
        }
        let file = match (row, &item.location) {
            (RowKind::Item(_), Some(location)) => location.clone(),
            _ => absolute(&dir.join(path)),
        };
        match item.group {
            FileGroup::Boards => self.open_board(&file, path, state),
            FileGroup::Rules => {
                // The rules shown are the open board's: the file beside it that shares its name.
                let shown = self.board.as_deref().map(|b| absolute(b).with_extension("kicad_dru"));
                if shown.as_deref() == Some(&file) {
                    state.send_command("board.setup", Params::new().text("page", "design_rules"));
                } else {
                    state.status.set_transient(tr!(
                        "project-panel-rules-other-board",
                        context: "Status message on activating the rules of a board that is not shown",
                        file = path
                    ));
                }
            }
            FileGroup::Libraries if item.kind == Some(FileKind::FootprintLibrary) => {
                if item.name.is_none() {
                    state.status.set_transient(tr!(
                        "project-panel-library-unlisted",
                        context: "Status message on activating a library folder no table names",
                        file = path
                    ));
                }
                state.pending_open_library = Some(item.name.clone());
            }
            FileGroup::Libraries | FileGroup::Outputs | FileGroup::Other => {
                if let Err(error) = (self.opener)(&file) {
                    let error = error.to_string();
                    state.status.set_transient(tr!(
                        "project-panel-open-failed",
                        context: "Status message: the desktop could not open a file",
                        file = path,
                        error = error
                    ));
                }
            }
        }
        ctx.request_repaint();
    }

    /// Show the board at `file` in its tab, opening one if it has none.
    fn open_board(&self, file: &Path, path: &str, state: &mut ShellState) {
        if self.board.as_deref().map(absolute).as_deref() == Some(file) {
            return;
        }
        // Opening an open board again would read it again from disk.
        match self.open.iter().find(|(_, p)| p == file) {
            Some((opened, _)) => {
                let board = opened.display().to_string();
                state.send_command("board.switch", Params::new().text("board", &board));
            }
            None => state.send_command("project.open_file", Params::new().text("path", path)),
        }
    }

    fn label(&self, row: RowKind) -> String {
        match row {
            RowKind::Group(group) => group_label(group),
            RowKind::Item(at) => {
                let item = &self.items[at];
                match &item.name {
                    Some(name) => tr!(
                        "project-panel-library",
                        context: "A library of the project tree: its table nickname and path",
                        name = name,
                        path = &item.path
                    ),
                    None => item.path.clone(),
                }
            }
            RowKind::Child(at, child) => {
                let item = &self.items[at];
                item.children[child][item.path.len() + 1..].to_owned()
            }
        }
    }

    /// Draw row `at` and return the response of its name.
    fn row(&mut self, ui: &mut egui::Ui, state: &mut ShellState, at: usize, height: f32) -> (Response, Response) {
        let row = self.rows[at];
        let (label, key) = (self.label(row), self.key(row));
        let selected = self.selected.as_ref() == Some(&key);
        let depth = match row {
            RowKind::Group(_) => 0,
            RowKind::Item(_) => 1,
            RowKind::Child(..) => 2,
        };
        ui.add_space(depth as f32 * ui.spacing().indent);
        let open = match row {
            RowKind::Group(group) => Some(!self.closed_groups.contains(&group)),
            RowKind::Item(i) if !self.items[i].children.is_empty() => {
                Some(self.open_libraries.contains(&self.items[i].path))
            }
            _ => None,
        };
        let toggle = arrow(ui, height, open);
        let response = match row {
            RowKind::Group(_) => ui.add(Button::selectable(selected, RichText::new(&label).strong())),
            RowKind::Item(i) => {
                let item = &self.items[i];
                let response = match self.status.row(ui, state, &item.path, &label, selected) {
                    Some((response, _)) => response,
                    None => {
                        if let Some(folder) = item.folder_state {
                            folder.show_icon(ui, state);
                        }
                        let response = ui.add(Button::selectable(selected, &label));
                        if let Some(folder) = item.folder_state {
                            folder.show_label(ui);
                        }
                        response
                    }
                };
                let file = self.dir().map(|d| absolute(&d.join(&item.path)));
                let active = file.as_deref() == self.board.as_deref().map(absolute).as_deref();
                let unsaved = item.unsaved
                    || active && state.unsaved_cached
                    || file.is_some_and(|f| self.unsaved.contains(&f));
                if unsaved {
                    let text = tr!("project-panel-unsaved", context: "Mark of a file with unsaved changes");
                    mark(ui, state, "status-info", IconColorRole::Neutral, &text);
                }
                if item.missing || self.status.is_deleted(&item.path) {
                    let text = tr!("project-panel-missing", context: "Mark of a file that is not there");
                    mark(ui, state, "status-error", IconColorRole::Negative, &text);
                }
                response
            }
            RowKind::Child(i, c) => {
                let path = &self.items[i].children[c];
                let response = match self.status.row(ui, state, path, &label, selected) {
                    Some((response, _)) => response,
                    None => ui.add(Button::selectable(selected, &label)),
                };
                if self.status.is_deleted(path) {
                    let text = tr!("project-panel-missing", context: "Mark of a file that is not there");
                    mark(ui, state, "status-error", IconColorRole::Negative, &text);
                }
                response
            }
        };
        (toggle, response)
    }

    /// Arrow keys on the focused row `at`: up and down move, left and right close and open.
    fn keys(&mut self, ui: &egui::Ui, at: usize, response: &Response) {
        let filter = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let target = if pressed(Key::ArrowUp) {
            at.checked_sub(1)
        } else if pressed(Key::ArrowDown) {
            Some(at + 1).filter(|&t| t < self.rows.len())
        } else {
            if pressed(Key::ArrowRight) {
                self.set_open(self.rows[at], Some(true));
                ui.ctx().request_repaint();
            } else if pressed(Key::ArrowLeft) {
                self.set_open(self.rows[at], Some(false));
                ui.ctx().request_repaint();
            }
            None
        };
        if let Some(target) = target {
            self.selected = Some(self.key(self.rows[target]));
            self.focus = Some(target);
            ui.ctx().request_repaint();
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui, state: &mut ShellState, footer: f32) {
        let height = ui.spacing().interact_size.y;
        let step = height + ui.spacing().item_spacing.y;
        let view = (ui.available_height() - footer).max(step * 3.0);
        // Sideways too: a narrow panel must not hide the status.
        let mut scroll = egui::ScrollArea::both()
            .id_salt("project_tree")
            .auto_shrink(false)
            .max_height(view);
        // A row out of sight is not drawn, so it is scrolled to before it can take the focus.
        if let Some(at) = self.focus
            && !(self.drawn.start + 1..self.drawn.end.saturating_sub(1)).contains(&at)
        {
            scroll = scroll.vertical_scroll_offset((at as f32 * step - view / 2.0).max(0.0));
        }
        let mut focused = None;
        let mut toggled = None;
        let mut activated = None;
        scroll.show_rows(ui, height, self.rows.len(), |ui, range| {
            crate::a11y::record_scroll_clip(ui);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            self.drawn = range.clone();
            for at in range {
                // By what the row stands for, not where it is, so that the keyboard focus stays
                // on a file when rows appear or go above it.
                let id = ui.scope_id().with(self.key(self.rows[at]));
                ui.scope_builder(egui::UiBuilder::new().scope_id(id), |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(height);
                        let (toggle, response) = self.row(ui, state, at, height);
                        let row = self.rows[at];
                        if self.focus == Some(at) {
                            response.request_focus();
                            self.focus = None;
                        }
                        if toggle.clicked() {
                            toggled = Some(row);
                        }
                        if response.clicked() || response.secondary_clicked() {
                            self.selected = Some(self.key(row));
                        }
                        // So that the arrows and Enter carry on from a row that was clicked.
                        if response.clicked() {
                            response.request_focus();
                        }
                        let enter = response.clicked() && ui.input(|i| i.key_pressed(Key::Enter));
                        match row {
                            RowKind::Group(_) if response.clicked() => toggled = Some(row),
                            RowKind::Group(_) => {}
                            _ if enter || response.double_clicked() => activated = Some(row),
                            _ => {}
                        }
                        if response.has_focus() {
                            focused = Some((at, response));
                        }
                    });
                });
            }
        });
        if let Some(row) = activated {
            self.activate(row, state, ui.ctx());
        }
        if let Some((at, response)) = focused {
            self.keys(ui, at, &response);
        }
        if let Some(row) = toggled {
            self.set_open(row, None);
            ui.ctx().request_repaint();
        }
    }
}

impl Panel for ProjectPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-project-title", context: "Title of the Project dockable panel")
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        if state.board_path.is_some() {
            self.board.clone_from(&state.board_path);
        } else if !state.has_pending_replies() {
            // A board that is being opened in a new tab keeps the tree until it is there.
            self.board = None;
            self.follower = None;
            self.inventory = None;
            self.status = ProjectFiles::new();
        }
        if self.board.is_none() {
            note(ui, state, &tr!("project-panel-no-board", context: "Placeholder of the Project panel"));
            return;
        }
        self.follow(state);
        if self.stale {
            self.rebuild();
        }
        if self.inventory.is_none() {
            note(ui, state, &tr!("project-panel-loading", context: "Placeholder while the project is read"));
            return;
        }
        if self.rows.is_empty() {
            note(ui, state, &tr!("project-files-empty"));
            return;
        }
        // What activating does is also a visible button (UIG-003).
        let selected = self.selected.as_ref().and_then(|key| {
            self.rows.iter().copied().find(|&row| self.is_file(row, key))
        });
        let open = tr!("project-panel-open", context: "Button: open the file selected in the Project panel");
        let button = ui.add_enabled(selected.is_some(), Button::new(&open));
        if button.clicked()
            && let Some(row) = selected
        {
            self.activate(row, state, ui.ctx());
        }
        let repository = self.status.repository();
        let no_repository = repository == Repository::Missing;
        if let Repository::Failed(error) = repository {
            note(ui, state, error);
        }
        let footer = if no_repository { ui.spacing().interact_size.y * 3.0 } else { 0.0 };
        self.tree(ui, state, footer);
        if no_repository {
            note(ui, state, &tr!("project-files-no-repository"));
            if ui.button(tr!("project-files-init")).clicked() {
                state.send_command("git.init", Params::new());
            }
        }
    }
}
