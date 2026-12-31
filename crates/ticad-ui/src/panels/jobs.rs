//! Dockable Output Jobs panel (T4.144, REQ_OUT_152, REQ_OUT_153, ARCH_OUT_009): the job files of
//! the project, the steps of the chosen job in a table with the status and freshness of each, and
//! Run Job, Run Step, Preview Step and Open Folder. The settings of the picked step are edited in
//! the Properties panel through its generator's schema.
//!
//! The job files, the output record and the outputs are read on a worker thread (UIG-107). A run
//! is `job.run`; its progress and Cancel are those of its background job in the status bar
//! (UIG-110). A run that ends while the window is not focused sends one desktop notification
//! (UIG-112).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use egui::RichText;
use ticad_core::Snapshot;
use ticad_edit::registry::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Reply;
use ticad_fab::framework::{SettingKind, SettingSpec};
use ticad_project::{Job, JobStep, JOB_EXT};

use crate::app::{Shell, ShellState};
use crate::icons::{IconColorRole, IconSize};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::{
    CellMark, CellValue, ColumnKind, FieldKind, FieldValue, FormEdit, FormField, FormSection, ItemTable,
    ItemTableState, PropertyForm, PropertyFormOptions, RowId, TableColumn, TableModel, TableRow,
};

/// Stable panel identifier used in saved layouts and `panel.show output_jobs` (UIG-021).
pub const PANEL_ID: &str = "output_jobs";

/// How long a scan of the job files and outputs stays good while the panel is on show.
const RESCAN: Duration = Duration::from_secs(1);

/// Opens a folder with the application the desktop has for it.
pub type Opener = Box<dyn Fn(&Path) -> io::Result<()>>;

/// Sends one desktop notification with a title and a body.
pub type Notifier = Box<dyn Fn(&str, &str) -> io::Result<()>>;

/// Whether the outputs a step has written still say what the design says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fresh {
    NotGenerated,
    Current,
    Stale,
    Changed,
    Missing,
    /// The record holds files that may be this step's, but not which step wrote them.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
struct StepEntry {
    step: JobStep,
    enabled: bool,
    /// The folder, and the file name template if there is one, relative to the project.
    destination: String,
    fresh: Fresh,
}

#[derive(Clone, Debug, PartialEq)]
struct JobEntry {
    name: String,
    error: Option<String>,
    folder: PathBuf,
    has_folder: bool,
    steps: Vec<StepEntry>,
}

/// What the worker thread read.
#[derive(Clone, Debug, Default, PartialEq)]
struct Scan {
    board: Option<PathBuf>,
    jobs: Vec<JobEntry>,
    variants: Vec<String>,
    schemas: Arc<BTreeMap<String, Vec<SettingSpec>>>,
}

impl Scan {
    fn job(&self, name: &str) -> Option<&JobEntry> {
        self.jobs.iter().find(|j| j.name == name)
    }
}

/// The step whose settings the Properties panel shows.
#[derive(Clone, Debug)]
struct Target {
    job: String,
    step: usize,
    board: Option<PathBuf>,
    /// The canvas selection when the step was picked: a later one takes the Properties panel back.
    selection: Vec<String>,
}

/// What the Properties panel needs of this panel.
struct Inspector {
    target: Option<Target>,
    scan: Arc<Scan>,
    form: PropertyForm,
    form_of: Option<(String, usize)>,
    /// `job.set` calls not yet answered, each with its field and the value it replaces.
    edits: Vec<(String, String, Receiver<Reply>)>,
    /// A command changed a job file: read it again.
    dirty: bool,
}

type Shared = Arc<Mutex<Inspector>>;

fn lock(shared: &Shared) -> MutexGuard<'_, Inspector> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

fn shared_id() -> egui::Id {
    egui::Id::unique("output_jobs_inspector")
}

/// Modification time, length and content hash of the files already hashed.
type Hashes = HashMap<PathBuf, (Option<SystemTime>, u64, String)>;

struct ScanInput {
    handle: EngineHandle,
    board: Option<PathBuf>,
    snapshot: Option<Arc<Snapshot>>,
    unsaved: bool,
    /// The files this session has generated, with the board revision they are of.
    ran: BTreeMap<PathBuf, u64>,
    hashes: Arc<Mutex<Hashes>>,
    previous: Arc<Scan>,
}

fn hex(bytes: &[u8]) -> String {
    ticad_project::board_hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The content hash of `path`, `None` if it cannot be read.
fn file_hash(path: &Path, hashes: &Mutex<Hashes>) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let (modified, len) = (meta.modified().ok(), meta.len());
    let mut known = hashes.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((m, l, hash)) = known.get(path)
        && (*m, *l) == (modified, len)
    {
        return Some(hash.clone());
    }
    let hash = hex(&std::fs::read(path).ok()?);
    known.insert(path.to_path_buf(), (modified, len, hash.clone()));
    Some(hash)
}

/// The `output_path` and `file_name` templates of the job and of each step, as written.
fn destinations(job: &Job, name: &str) -> Vec<String> {
    let doc: toml::Table = job.to_text().parse().unwrap_or_default();
    let text = |t: &toml::Table, key: &str| t.get(key).and_then(toml::Value::as_str).map(str::to_owned);
    let steps = doc.get("step").and_then(toml::Value::as_array);
    steps
        .into_iter()
        .flatten()
        .map(|step| {
            let step = step.as_table().cloned().unwrap_or_default();
            let mut parts = vec!["outputs".to_owned(), name.to_owned()];
            parts.extend(text(&doc, "output_path"));
            parts.extend(text(&step, "output_path"));
            parts.extend(text(&step, "file_name").or_else(|| text(&doc, "file_name")));
            parts.join("/")
        })
        .collect()
}

fn scan_job(dir: &Path, name: String, input: &ScanInput, board_hash: Option<&str>) -> JobEntry {
    let folder = ticad_project::default_output_dir(dir, &name);
    let mut entry = JobEntry { has_folder: folder.is_dir(), name, error: None, folder, steps: Vec::new() };
    let job = match Job::load(dir, &entry.name) {
        Ok(job) => job,
        Err(e) => {
            entry.error = Some(e.to_string());
            return entry;
        }
    };
    let records = ticad_project::read_lock(&entry.folder).unwrap_or_else(|e| {
        entry.error = Some(e);
        Vec::new()
    });
    let rev = input.snapshot.as_ref().map(|s| s.rev);
    // What each recorded file is now.
    let states: Vec<Fresh> = records
        .iter()
        .map(|r| {
            let path = entry.folder.join(&r.path);
            match file_hash(&path, &input.hashes) {
                None => Fresh::Missing,
                Some(hash) if hash != r.sha256 => Fresh::Changed,
                Some(_) => {
                    let ran_now = input.ran.get(&path).copied().is_some_and(|at| Some(at) == rev);
                    let saved = !input.unsaved && board_hash == Some(r.revision.as_str());
                    if ran_now || saved { Fresh::Current } else { Fresh::Stale }
                }
            }
        })
        .collect();
    let destinations = destinations(&job, &entry.name);
    let mut owned = ticad_project::step_records(&job, &records).into_iter();
    entry.steps = job
        .steps()
        .into_iter()
        .enumerate()
        .map(|(i, step)| {
            let mine = owned.next().unwrap_or_default();
            let worst = [Fresh::Missing, Fresh::Changed, Fresh::Stale, Fresh::Current]
                .into_iter()
                .find(|f| mine.files.iter().any(|&at| states[at] == *f));
            let fresh = match worst {
                Some(Fresh::Current) if mine.outdated => Fresh::Stale,
                Some(found) => found,
                None if mine.unsure => Fresh::Unknown,
                None => Fresh::NotGenerated,
            };
            let destination = destinations.get(i).cloned().unwrap_or_default();
            StepEntry { enabled: job.enabled(i + 1), destination, fresh, step }
        })
        .collect();
    entry
}

/// The settings of every generator of the open board's project.
fn schemas(handle: &EngineHandle) -> BTreeMap<String, Vec<SettingSpec>> {
    handle.read(|e| {
        let Ok(registry) = e.output_registry(&[]) else { return BTreeMap::new() };
        registry
            .ids()
            .filter_map(|id| Some((id.to_owned(), registry.get(id)?.settings().fields)))
            .collect()
    })
}

fn scan(input: &ScanInput) -> Scan {
    let Some(board) = input.board.as_ref() else { return Scan::default() };
    let parent = board.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let dir = std::path::absolute(parent).unwrap_or_else(|_| parent.to_path_buf());
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == JOB_EXT))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .collect();
    names.sort();
    let board_hash = if names.is_empty() { None } else { file_hash(board, &input.hashes) };
    let schemas = if input.previous.board == input.board && !input.previous.schemas.is_empty() {
        Arc::clone(&input.previous.schemas)
    } else {
        Arc::new(schemas(&input.handle))
    };
    Scan {
        jobs: names.into_iter().map(|n| scan_job(&dir, n, input, board_hash.as_deref())).collect(),
        variants: input.snapshot.iter().flat_map(|s| s.board.variants.iter().map(|v| v.name.clone())).collect(),
        board: input.board.clone(),
        schemas,
    }
}

/// How a step of the last run went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunState {
    Done,
    Failed,
    Disabled,
    Cancelled,
}

/// The line of one step in the reply of `job.run`.
#[derive(Debug, PartialEq, Eq)]
struct StepLine {
    step: usize,
    state: RunState,
    /// The files written, or why the step failed.
    message: String,
}

/// The step lines and warnings of a `job.run` reply. A line that starts neither continues the
/// message of the step above it.
fn parse_run_reply(text: &str) -> (Vec<StepLine>, Vec<String>) {
    let mut steps: Vec<StepLine> = Vec::new();
    let mut warnings = Vec::new();
    let step_line = |line: &str| {
        let (number, rest) = line.strip_prefix("step ")?.split_once(' ')?;
        let step = number.parse().ok()?;
        let (_, how) = rest.split_once(": ")?;
        let (state, message) = if let Some(files) = how.strip_prefix("done: ") {
            (RunState::Done, files)
        } else if let Some(why) = how.strip_prefix("failed: ") {
            (RunState::Failed, why)
        } else if how == "disabled, not run" {
            (RunState::Disabled, "")
        } else {
            return None;
        };
        Some(StepLine { step, state, message: message.to_owned() })
    };
    for line in text.lines().skip(1) {
        if let Some(step) = step_line(line) {
            steps.push(step);
        } else if line.starts_with("warning: ") {
            warnings.push(line.to_owned());
        } else if let Some(last) = steps.last_mut() {
            last.message.push('\n');
            last.message.push_str(line);
        }
    }
    (steps, warnings)
}

struct Running {
    job: String,
    board: Option<PathBuf>,
    /// Each step being run, with its generator.
    steps: Vec<(usize, String)>,
    folder: PathBuf,
    rev: Option<u64>,
    rx: Receiver<Reply>,
}

/// The last run of one job in this session.
#[derive(Default)]
struct Outcome {
    /// By step number, with the generator the step had.
    steps: BTreeMap<usize, (String, RunState, String)>,
    summary: String,
    failed: bool,
}

/// The Output Jobs panel.
pub struct JobsPanel {
    shared: Shared,
    scan: Arc<Scan>,
    loaded: bool,
    loading: Option<Receiver<Scan>>,
    /// The board, revision and unsaved state of the last scan, and when it ended.
    last_scan: Option<(Option<PathBuf>, Option<u64>, bool)>,
    scanned_at: Option<Instant>,
    /// Something changed that a scan already under way may have missed.
    rescan: bool,
    hashes: Arc<Mutex<Hashes>>,
    job: Option<String>,
    table_state: ItemTableState,
    selection: HashSet<RowId>,
    model: TableModel,
    model_stale: bool,
    locale: String,
    running: Option<Running>,
    outcomes: BTreeMap<String, Outcome>,
    ran: BTreeMap<PathBuf, u64>,
    opener: Opener,
    notifier: Notifier,
}

impl Default for JobsPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// The status cell: a mark and a word (UIG-133).
fn status_cell(state: Option<RunState>, running: bool) -> CellValue {
    let (mark, text) = match state {
        _ if running => (CellMark::Busy, tr!("jobs-status-running")),
        None => (CellMark::Neutral, tr!("jobs-status-not-run")),
        Some(RunState::Done) => (CellMark::Ok, tr!("jobs-status-done")),
        Some(RunState::Failed) => (CellMark::Error, tr!("jobs-status-failed")),
        Some(RunState::Disabled) => (CellMark::Neutral, tr!("jobs-status-disabled")),
        Some(RunState::Cancelled) => (CellMark::Warning, tr!("jobs-status-cancelled")),
    };
    CellValue::Marked { mark, text }
}

fn fresh_cell(fresh: Fresh) -> CellValue {
    let (mark, text) = match fresh {
        Fresh::NotGenerated => (CellMark::Neutral, tr!("jobs-fresh-none")),
        Fresh::Current => (CellMark::Ok, tr!("jobs-fresh-current")),
        Fresh::Stale => (CellMark::Warning, tr!("jobs-fresh-stale")),
        Fresh::Changed => (CellMark::Warning, tr!("jobs-fresh-changed")),
        Fresh::Missing => (CellMark::Error, tr!("jobs-fresh-missing")),
        Fresh::Unknown => (CellMark::Warning, tr!("jobs-fresh-unknown")),
    };
    CellValue::Marked { mark, text }
}

fn source_label(source: &str) -> String {
    match source {
        "panel" => tr!("jobs-source-panel"),
        "drawing" => tr!("jobs-source-drawing"),
        _ => tr!("jobs-source-board"),
    }
}

fn variant_label(variant: Option<&str>) -> String {
    match variant {
        None => tr!("jobs-variant-active"),
        Some("base") => tr!("jobs-variant-base"),
        Some(name) => name.to_owned(),
    }
}

fn column(id: &str, title: String, kind: ColumnKind, default_width: f32) -> TableColumn {
    TableColumn { id: id.to_owned(), title, unit: None, kind, editable: false, default_width }
}

/// A line of text that assistive technology and tests can find.
fn say(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    let response = ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
    crate::a11y::label_response(&response, egui::accesskit::Role::Label, text);
}

/// An icon and the words for what it shows (UIG-133).
fn mark(ui: &mut egui::Ui, state: &mut ShellState, failed: bool, text: &str) {
    let (icon, role) = if failed {
        ("status-error", IconColorRole::Negative)
    } else {
        ("status-ok", IconColorRole::Positive)
    };
    ui.horizontal(|ui| {
        if let Some(image) = state.icons.image(ui, icon, IconSize::Menu, role.resolve(&state.ui_tokens)) {
            ui.add(image.alt_text(text));
        }
        say(ui, text, state.ui_tokens.fg_text);
    });
}

/// The name of the first parameter of `command`, `None` if the registry has no such command.
fn first_param(state: &ShellState, command: &str) -> Option<String> {
    let dispatch = state.handle.dispatcher()?;
    let spec = dispatch.as_any().downcast_ref::<Registry>()?.get(command)?;
    spec.params.first().map(|p| p.name.clone())
}

impl JobsPanel {
    pub fn new() -> Self {
        let mut table_state = ItemTableState::new(egui::Id::unique("output_jobs_table"));
        table_state.snap_to_whole_rows = true;
        Self {
            shared: Arc::new(Mutex::new(Inspector {
                target: None,
                scan: Arc::default(),
                form: PropertyForm::new("output_job_step"),
                form_of: None,
                edits: Vec::new(),
                dirty: false,
            })),
            scan: Arc::default(),
            loaded: false,
            loading: None,
            last_scan: None,
            scanned_at: None,
            rescan: false,
            hashes: Arc::default(),
            job: None,
            table_state,
            selection: HashSet::new(),
            model: TableModel::default(),
            model_stale: true,
            locale: String::new(),
            running: None,
            outcomes: BTreeMap::new(),
            ran: BTreeMap::new(),
            opener: Box::new(ticad_platform::open_path),
            notifier: Box::new(ticad_platform::notify_desktop),
        }
    }

    /// Default placement: hidden in the bottom dock, where a wide table fits.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Bottom)
    }

    /// Register the panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Replace the desktop's way of opening a folder, so that a test starts no application.
    pub fn set_opener(&mut self, opener: Opener) {
        self.opener = opener;
    }

    /// Replace the desktop's notifications, so that a test sends none.
    pub fn set_notifier(&mut self, notifier: Notifier) {
        self.notifier = notifier;
    }

    /// Whether the job files have been read.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// The step table as last drawn.
    pub fn table(&self) -> &TableModel {
        &self.model
    }

    /// The words of the cells of the step table as last drawn.
    pub fn rows(&self) -> Vec<Vec<String>> {
        self.model.rows.iter().map(|r| r.cells.iter().map(|c| c.display_str().to_owned()).collect()).collect()
    }

    /// Run by the shell every frame, on show or not: takes the answers of the commands sent, so
    /// that a run is reported when it ends. `shown` is whether the panel is in the layout: the
    /// step picked in a hidden panel leaves the Properties panel.
    pub(crate) fn background_tick(&mut self, ctx: &egui::Context, state: &mut ShellState, shown: bool) {
        if !shown {
            lock(&self.shared).target = None;
        }
        ctx.data_mut(|d| d.insert_temp(shared_id(), Arc::clone(&self.shared)));
        self.finish_run(ctx, state);
        self.finish_edits(ctx, state);
        let inspecting = lock(&self.shared).target.is_some();
        if inspecting {
            self.refresh(ctx, state);
        }
    }

    fn finish_edits(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        let mut inspector = lock(&self.shared);
        if inspector.edits.is_empty() {
            return;
        }
        for (field, old, rx) in std::mem::take(&mut inspector.edits) {
            match rx.try_recv() {
                Ok(reply) => {
                    state.log.push(reply.text.clone());
                    if reply.is_error {
                        inspector.form.reject_field(&field, old, reply.text);
                    }
                    inspector.dirty = true;
                    ctx.request_repaint();
                }
                Err(TryRecvError::Empty) => inspector.edits.push((field, old, rx)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
    }

    /// Read the job files again when something may have changed them.
    fn refresh(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        self.rescan |= std::mem::take(&mut lock(&self.shared).dirty);
        if self.last_scan.as_ref().is_some_and(|k| k.0 != state.board_path) {
            self.job = None;
            self.selection.clear();
            self.outcomes.clear();
            self.ran.clear();
            self.loaded = false;
            // A scan under way is of the other board.
            self.loading = None;
            self.last_scan = None;
            lock(&self.shared).target = None;
        }
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(scan) => {
                    self.loading = None;
                    self.scanned_at = Some(Instant::now());
                    self.loaded = true;
                    if scan != *self.scan {
                        self.scan = Arc::new(scan);
                        lock(&self.shared).scan = Arc::clone(&self.scan);
                        self.model_stale = true;
                        ctx.request_repaint();
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.loading = None,
            }
        }
        let rev = state.snapshot.as_ref().map(|s| s.rev);
        let key = (state.board_path.clone(), rev, state.handle.is_unsaved());
        let old = self.rescan || self.scanned_at.is_none_or(|at| at.elapsed() >= RESCAN);
        if self.loading.is_none() && (old || self.last_scan.as_ref() != Some(&key)) {
            let input = ScanInput {
                handle: state.handle.clone(),
                board: key.0.clone(),
                snapshot: state.snapshot.clone(),
                unsaved: key.2,
                ran: self.ran.clone(),
                hashes: Arc::clone(&self.hashes),
                previous: Arc::clone(&self.scan),
            };
            self.last_scan = Some(key);
            self.rescan = false;
            let (tx, rx) = mpsc::channel();
            let waker = ctx.clone();
            self.loading = std::thread::Builder::new()
                .name("ticad-output-jobs-panel".to_owned())
                .spawn(move || {
                    let found = scan(&input);
                    let changed = found != *input.previous;
                    let _ = tx.send(found);
                    if changed {
                        waker.request_repaint();
                    }
                })
                .ok()
                .map(|_| rx);
        }
        // Another process or a typed command may change the files without a sign.
        let wait = if self.loading.is_some() { Duration::from_millis(50) } else { RESCAN };
        ctx.request_repaint_after(wait);
    }

    fn run(&mut self, state: &mut ShellState, job: &JobEntry, only: Option<usize>) {
        let steps: Vec<(usize, String)> = job
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| (i + 1, s.step.generator.clone()))
            .filter(|(n, _)| only.is_none_or(|o| o == *n))
            .collect();
        let mut params = Params::new().text("job", &job.name);
        if let Some(n) = only {
            params = params.with("step", Value::Int(n as i64));
        }
        self.running = Some(Running {
            job: job.name.clone(),
            board: state.board_path.clone(),
            steps,
            folder: job.folder.clone(),
            rev: state.snapshot.as_ref().map(|s| s.rev),
            rx: state.handle.invoke("job.run", params),
        });
        self.model_stale = true;
    }

    fn finish_run(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        let Some(running) = self.running.as_ref() else { return };
        let reply = match running.rx.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => {
                // The status bar lists the job from the frame after it starts (UIG-110).
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => Reply::error(tr!("jobs-run-lost")),
        };
        let Some(running) = self.running.take() else { return };
        state.log.push(reply.text.clone());
        self.model_stale = true;
        self.rescan = true;
        ctx.request_repaint();
        // UIG-112: the run is reported even if another board has been opened meanwhile.
        if !state.window_focused {
            let title = tr!("jobs-notify-title");
            let body = if reply.is_error {
                tr!("jobs-notify-failed", job = running.job.as_str())
            } else {
                tr!("jobs-notify-done", job = running.job.as_str())
            };
            // Without a notification service the panel still shows the outcome.
            let _ = (self.notifier)(&title, &body);
        }
        // The jobs of another board are not the ones that ran.
        if running.board != state.board_path {
            return;
        }

        let (lines, warnings) = parse_run_reply(&reply.text);
        let cancelled = lines.is_empty() && reply.text.contains("was cancelled");
        let mut outcome = self.outcomes.remove(&running.job).unwrap_or_default();
        let (mut done, mut total) = (0usize, 0usize);
        for (n, generator) in &running.steps {
            let line = lines.iter().find(|l| l.step == *n);
            let Some((how, message)) = line
                .map(|l| (l.state, l.message.clone()))
                .or_else(|| cancelled.then(|| (RunState::Cancelled, String::new())))
            else {
                outcome.steps.remove(n);
                continue;
            };
            done += usize::from(how == RunState::Done);
            total += usize::from(how != RunState::Disabled);
            if how == RunState::Done && running.rev == state.snapshot.as_ref().map(|s| s.rev) {
                for file in message.split(", ") {
                    if let Some(rev) = running.rev {
                        self.ran.insert(running.folder.join(file), rev);
                    }
                }
            }
            outcome.steps.insert(*n, (generator.clone(), how, message));
        }
        outcome.failed = reply.is_error;
        outcome.summary = if cancelled {
            tr!("jobs-summary-cancelled")
        } else if lines.is_empty() {
            reply.text.clone()
        } else {
            let mut summary = tr!("jobs-summary", done = done, total = total);
            for warning in &warnings {
                summary.push('\n');
                summary.push_str(warning);
            }
            summary
        };
        self.outcomes.insert(running.job, outcome);
    }

    fn build_model(&mut self) {
        let job = self.job.as_deref().and_then(|j| self.scan.job(j));
        let outcome = job.and_then(|j| self.outcomes.get(&j.name));
        let running = job.and_then(|j| self.running.as_ref().filter(|r| r.job == j.name));
        let rows = job
            .into_iter()
            .flat_map(|j| j.steps.iter().enumerate())
            .map(|(i, s)| {
                let n = i + 1;
                let last = outcome
                    .and_then(|o| o.steps.get(&n))
                    .filter(|(generator, ..)| *generator == s.step.generator);
                let busy = running.is_some_and(|r| r.steps.iter().any(|(at, _)| *at == n)) && s.enabled;
                let state = if s.enabled { last.map(|l| l.1) } else { Some(RunState::Disabled) };
                let message = if busy { String::new() } else { last.map(|l| l.2.replace('\n', " ")).unwrap_or_default() };
                TableRow {
                    id: n as RowId,
                    cells: vec![
                        CellValue::Number { value: n as f64, display: n.to_string() },
                        CellValue::Text(s.step.generator.clone()),
                        CellValue::Text(variant_label(s.step.variant.as_deref())),
                        CellValue::Text(source_label(s.step.source.as_str())),
                        CellValue::Text(s.destination.clone()),
                        status_cell(state, busy),
                        fresh_cell(s.fresh),
                        CellValue::Text(message),
                    ],
                    editable_cells: None,
                }
            })
            .collect();
        let empty_message = match job {
            Some(j) => tr!("jobs-no-steps", job = j.name.as_str()),
            None => String::new(),
        };
        self.model = TableModel {
            version: self.model.version + 1,
            columns: vec![
                column("step", tr!("jobs-col-step"), ColumnKind::Number, 40.0),
                column("generator", tr!("jobs-col-generator"), ColumnKind::Text, 100.0),
                column("variant", tr!("jobs-col-variant"), ColumnKind::Text, 80.0),
                column("source", tr!("jobs-col-source"), ColumnKind::Text, 70.0),
                column("destination", tr!("jobs-col-destination"), ColumnKind::Text, 160.0),
                column("status", tr!("jobs-col-status"), ColumnKind::Text, 110.0),
                column("fresh", tr!("jobs-col-fresh"), ColumnKind::Text, 120.0),
                column("message", tr!("jobs-col-message"), ColumnKind::Text, 320.0),
            ],
            rows,
            empty_message,
        };
        self.model_stale = false;
    }

    /// The number of the step picked in the table.
    fn picked(&self) -> Option<usize> {
        self.selection.iter().next().map(|id| *id as usize)
    }

    fn buttons(&mut self, ui: &mut egui::Ui, state: &mut ShellState, job: &JobEntry) {
        let idle = self.running.is_none();
        let busy = tr!("jobs-busy");
        let pick = tr!("jobs-pick-step");
        let step = self.picked().and_then(|n| job.steps.get(n - 1).map(|s| (n, s)));
        let runnable = job.steps.iter().any(|s| s.enabled);
        let run_job = ui
            .add_enabled(idle && runnable, egui::Button::new(tr!("jobs-run-job")))
            .on_disabled_hover_text(if idle { tr!("jobs-no-enabled-step") } else { busy.clone() });
        if run_job.clicked() {
            self.run(state, job, None);
        }
        let run_step = ui
            .add_enabled(idle && step.is_some_and(|(_, s)| s.enabled), egui::Button::new(tr!("jobs-run-step")))
            .on_disabled_hover_text(match step {
                _ if !idle => busy,
                None => pick.clone(),
                Some(_) => tr!("jobs-step-disabled"),
            });
        if run_step.clicked()
            && let Some((n, _)) = step
        {
            self.run(state, job, Some(n));
        }
        // `output.preview` is T4.147's. This sends the generator alone, so that task has to pass
        // the step instead, in the form its `GENERATOR|STEP` parameter takes, for the preview to
        // use the step's variant, source and settings.
        let preview = first_param(state, "output.preview");
        let response = ui
            .add_enabled(preview.is_some() && step.is_some(), egui::Button::new(tr!("jobs-preview")))
            .on_disabled_hover_text(if preview.is_some() { pick } else { tr!("jobs-preview-unavailable") });
        if response.clicked()
            && let (Some(param), Some((_, s))) = (preview, step)
        {
            state.send_command("output.preview", Params::new().text(&param, &s.step.generator));
        }
        let open = ui
            .add_enabled(job.has_folder, egui::Button::new(tr!("jobs-open-folder")))
            .on_disabled_hover_text(tr!("jobs-no-folder"));
        if open.clicked()
            && let Err(e) = (self.opener)(&job.folder)
        {
            let folder = job.folder.display().to_string();
            state.status.set_transient(tr!("jobs-open-failed", folder = folder, error = e.to_string()));
        }
    }

    fn job_list(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.set_width(120.0);
            egui::ScrollArea::vertical().id_salt("output_jobs_list").show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                for job in &self.scan.jobs {
                    let chosen = self.job.as_deref() == Some(job.name.as_str());
                    if ui.add(egui::Button::selectable(chosen, &job.name).truncate()).clicked() && !chosen {
                        self.job = Some(job.name.clone());
                        self.selection.clear();
                        self.model_stale = true;
                        lock(&self.shared).target = None;
                    }
                }
            });
        });
    }

    fn pick(&mut self, ui: &egui::Ui, state: &ShellState, rows: &HashSet<RowId>) {
        // One step at a time: the newly picked one.
        let next = rows.iter().find(|r| !self.selection.contains(r)).or_else(|| rows.iter().next()).copied();
        self.selection = next.into_iter().collect();
        let target = self.job.clone().zip(self.picked()).map(|(job, step)| Target {
            job,
            step,
            board: state.board_path.clone(),
            selection: crate::panels::properties::PropertiesPanel::selection_uuids(state),
        });
        lock(&self.shared).target = target;
        ui.ctx().request_repaint();
    }
}

impl Panel for JobsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-output-jobs-title")
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn min_bottom_dock_height(&self) -> Option<f32> {
        // The buttons, the outcome, the message, the filter, the header and a few rows.
        Some(280.0)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let placeholder = |ui: &mut egui::Ui, msg: String| {
            ui.centered_and_justified(|ui| say(ui, &msg, tokens.fg_inactive));
        };
        if state.snapshot.is_none() || state.board_path.is_none() {
            placeholder(ui, tr!("jobs-no-board"));
            return;
        }
        self.refresh(ui.ctx(), state);
        if !self.loaded {
            placeholder(ui, tr!("jobs-loading"));
            return;
        }
        let scan = Arc::clone(&self.scan);
        if self.job.as_deref().and_then(|j| scan.job(j)).is_none() {
            self.job = scan.jobs.first().map(|j| j.name.clone());
            self.selection.clear();
            self.model_stale = true;
        }
        let Some(job) = self.job.as_deref().and_then(|j| scan.job(j)) else {
            placeholder(ui, tr!("jobs-none"));
            return;
        };
        self.selection.retain(|n| *n as usize <= job.steps.len());

        ui.horizontal_wrapped(|ui| {
            self.buttons(ui, state, job);
            if let Some(outcome) = self.outcomes.get(&job.name)
                && self.running.as_ref().is_none_or(|r| r.job != job.name)
            {
                mark(ui, state, outcome.failed, &outcome.summary);
            }
        });
        if let Some(error) = &job.error {
            mark(ui, state, true, error);
        }
        // The whole message of the picked step: its cell shows only the start.
        if let Some(n) = self.picked()
            && let Some((_, how, message)) = self.outcomes.get(&job.name).and_then(|o| o.steps.get(&n))
            && !message.is_empty()
        {
            mark(ui, state, *how == RunState::Failed, message);
        }

        let locale = crate::i18n::locale();
        if self.locale != locale {
            self.locale = locale;
            self.model_stale = true;
        }
        if self.model_stale {
            self.build_model();
        }
        ui.horizontal_top(|ui| {
            self.job_list(ui);
            ui.separator();
            ui.vertical(|ui| {
                let out = ItemTable::show(ui, &tokens, &self.model, &mut self.table_state, &self.selection);
                if let Some(rows) = out.selection_change {
                    self.pick(ui, state, &rows);
                }
            });
        });
        if self.model_stale {
            ui.ctx().request_repaint();
        }
    }
}

/// A parameter's value as the text `job.set` reads back.
fn param_text(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => s.clone(),
        toml::Value::Array(a) if a.iter().all(|v| v.as_str().is_some_and(|s| !s.contains(','))) => {
            a.iter().filter_map(toml::Value::as_str).collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    }
}

/// `include_edge_cuts` as a sentence-case label.
fn param_title(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => words,
    }
}

fn choice(name: &str, title: String, value: &str, options: Vec<(String, String)>) -> FormField {
    FormField::new(name, title, FieldKind::TranslatedChoice { options }, FieldValue::Text(value.to_owned()))
}

fn param_field(step: &JobStep, name: &str, spec: Option<&SettingSpec>) -> FormField {
    let value = step.params.get(name);
    let field = format!("param.{name}");
    let flag = spec.map_or_else(|| value.is_some_and(toml::Value::is_bool), |s| s.kind == SettingKind::Bool);
    let form = if flag {
        let options = vec![
            (String::new(), tr!("jobs-default")),
            ("true".to_owned(), tr!("jobs-yes")),
            ("false".to_owned(), tr!("jobs-no")),
        ];
        choice(&field, param_title(name), &value.map(param_text).unwrap_or_default(), options)
    } else {
        let text = value.map(param_text).unwrap_or_default();
        FormField::new(field, param_title(name), FieldKind::Text, FieldValue::Text(text))
    };
    match spec {
        Some(s) => form.with_description(s.description),
        None => form,
    }
}

fn sections(scan: &Scan, entry: &StepEntry) -> Vec<FormSection> {
    let step = &entry.step;
    let mut variants = vec![(String::new(), variant_label(None)), ("base".to_owned(), variant_label(Some("base")))];
    variants.extend(scan.variants.iter().map(|v| (v.clone(), v.clone())));
    let sources = ["board", "panel", "drawing"].map(|s| (s.to_owned(), source_label(s))).to_vec();
    let general = vec![
        choice("variant", tr!("jobs-col-variant"), step.variant.as_deref().unwrap_or_default(), variants),
        choice("source", tr!("jobs-col-source"), step.source.as_str(), sources),
        FormField::new("enabled", tr!("jobs-enabled"), FieldKind::Check, FieldValue::Bool(entry.enabled)),
    ];
    // A plugin's generator has no schema here: its parameters are those the step has.
    let schema = scan.schemas.get(&step.generator).map_or(&[][..], Vec::as_slice);
    let mut settings: Vec<FormField> = schema.iter().map(|s| param_field(step, s.name, Some(s))).collect();
    settings.extend(
        step.params
            .keys()
            .filter(|k| schema.iter().all(|s| s.name != k.as_str()))
            .map(|k| param_field(step, k, None)),
    );
    let mut out = vec![FormSection::new(tr!("jobs-section-step"), general)];
    if !settings.is_empty() {
        out.push(FormSection::new(tr!("jobs-section-settings"), settings));
    }
    out
}

/// Draw the settings of the step picked in the Output Jobs panel in the Properties panel.
/// `false` if no step is picked, or the canvas selection is newer than the pick.
pub(crate) fn show_step_properties(ui: &mut egui::Ui, state: &mut ShellState, selection: &[String]) -> bool {
    let Some(shared) = ui.ctx().data(|d| d.get_temp::<Shared>(shared_id())) else { return false };
    let mut inspector = lock(&shared);
    let Some(target) = inspector.target.clone() else { return false };
    let scan = Arc::clone(&inspector.scan);
    let entry = scan.job(&target.job).and_then(|j| j.steps.get(target.step - 1));
    let Some(entry) = entry.filter(|_| target.selection == selection && target.board == state.board_path) else {
        inspector.target = None;
        return false;
    };
    let of = (target.job.clone(), target.step);
    if inspector.form_of.as_ref() != Some(&of) {
        inspector.form = PropertyForm::new(format!("output_job_step_{}_{}", of.0, of.1));
        inspector.form_of = Some(of);
    }
    let tokens = state.ui_tokens.clone();
    let sections = sections(&scan, entry);
    let unit = ticad_model::numeric::LengthUnit::Mm;
    let mut opts = PropertyFormOptions::panel(unit);
    opts.label_width = (ui.available_width() * 0.42).clamp(80.0, 140.0);
    let mut edits: Vec<FormEdit> = Vec::new();
    egui::ScrollArea::vertical().id_salt("properties_panel_job_step").show(ui, |ui| {
        crate::a11y::record_scroll_clip(ui);
        ui.horizontal(|ui| {
            ui.add_space(tokens.space_m);
            let heading = tr!("jobs-step-heading", step = target.step, generator = entry.step.generator.as_str());
            say(ui, &heading, tokens.fg_text);
        });
        edits = inspector.form.show(ui, &sections, &tokens, &opts);
    });
    for edit in edits {
        let key = edit.name.strip_prefix("param.").unwrap_or(&edit.name);
        let old = sections
            .iter()
            .flat_map(|s| &s.fields)
            .find(|f| f.name == edit.name)
            .map(|f| match &f.value {
                FieldValue::Text(t) => t.clone(),
                FieldValue::Bool(b) => b.to_string(),
                _ => String::new(),
            })
            .unwrap_or_default();
        let params = Params::new()
            .text("job", &target.job)
            .with("step", Value::Int(target.step as i64))
            .text("key", key)
            .text("value", &edit.value);
        let rx = state.handle.invoke("job.set", params);
        inspector.edits.push((edit.name, old, rx));
        ui.ctx().request_repaint();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_reply_gives_each_step_its_outcome() {
        let text = "output job `r`: 1 of 2 steps succeeded, 1 disabled, output in /p/outputs/r\n\
            step 1 gerber: done: a-F_Cu.gbr, a-B_Cu.gbr\n\
            step 2 excellon: disabled, not run\n\
            step 3 bom: failed: bad column\nsecond line\n\
            warning: 1 zone(s) not filled: GND; run zone.fill_all";
        let (steps, warnings) = parse_run_reply(text);
        let got: Vec<(usize, RunState, &str)> = steps.iter().map(|s| (s.step, s.state, s.message.as_str())).collect();
        assert_eq!(
            got,
            [
                (1, RunState::Done, "a-F_Cu.gbr, a-B_Cu.gbr"),
                (2, RunState::Disabled, ""),
                (3, RunState::Failed, "bad column\nsecond line"),
            ]
        );
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn a_reply_without_steps_has_none() {
        let (steps, warnings) = parse_run_reply("output job `r` was cancelled: nothing was written");
        assert!(steps.is_empty() && warnings.is_empty());
    }

    #[test]
    fn parameters_read_back_as_typed() {
        let t: toml::Table = "a = [\"F.Cu\", \"B.Cu\"]\nb = 3\nc = \"mm\"".parse().unwrap();
        assert_eq!([param_text(&t["a"]), param_text(&t["b"]), param_text(&t["c"])], ["F.Cu, B.Cu", "3", "mm"]);
        assert_eq!(param_title("include_edge_cuts"), "Include edge cuts");
    }
}
