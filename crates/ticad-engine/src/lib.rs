//! The ticad engine: one object that owns a board session, the GPU renderer and the active
//! route, and exposes every capability as plain methods returning compact text (+ images).
//! MCP, the streaming DSL harness and the UI are thin front-ends over this.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use ticad_core::{Op, Session};

pub use ticad_core::jobs::default_threads;

/// Set the worker-thread limit (the `--threads N` option) before any work. It sizes the engine's
/// `Jobs`, the process's shared pool (REQ_UI_294). Parallel compute steps run on that pool
/// (`run_in_pool`), so their `par_iter` calls use it too. `RAYON_NUM_THREADS` and `LP_NUM_THREADS`
/// are set from the limit, as a bound for any parallel call outside the pool and for the
/// software GPU adapter's rasteriser threads.
pub fn set_default_threads(n: usize) {
    ticad_core::jobs::set_default_threads(n);
    let n = n.max(1);
    // SAFETY: called from `main` before any thread of ours exists (the option is read first).
    unsafe {
        std::env::set_var("RAYON_NUM_THREADS", n.to_string());
        if std::env::var_os("LP_NUM_THREADS").is_none() {
            std::env::set_var("LP_NUM_THREADS", n.to_string());
        }
    }
}

/// The process's one scheduler (REQ_UI_294): every engine uses it, so one pool of workers serves
/// all engine jobs. Built on first use, with the limit in force then ([`default_threads`]).
pub fn shared_jobs() -> Arc<ticad_core::jobs::Jobs> {
    static JOBS: std::sync::OnceLock<Arc<ticad_core::jobs::Jobs>> = std::sync::OnceLock::new();
    JOBS.get_or_init(|| Arc::new(ticad_core::jobs::Jobs::with_default_threads())).clone()
}

/// Run `f` on the job pool and wait (the caller must not be a worker of that pool), so its
/// `par_iter` calls use the thread limit. The caller's uuid sequence handle is shared with the
/// worker for the duration of `f` (never forked) and the worker's prior sequence is restored on
/// exit, even if `f` panics or another task is stolen onto the same worker.
fn install_carrying_uuids<T: Send>(jobs: &ticad_core::jobs::Jobs, f: impl FnOnce() -> T + Send) -> T {
    if rayon::current_thread_index().is_some() {
        return f();
    }
    let seq = ticad_core::capture_uuid_sequence();
    jobs.install(|| ticad_core::with_captured_uuid_sequence(seq, f))
}

/// Run `f` on the process's pool and wait, so the `par_iter` calls in it use the thread limit.
/// Does not nest: on a worker already, `f` runs in place.
pub fn run_in_pool<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    install_carrying_uuids(&shared_jobs(), f)
}
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_drc::courtyard::{courtyard_box, courtyard_shape, shapes_overlap, CourtyardShape};
use ticad_drc::variant_filter::alternates;
pub use ticad_drc::courtyard::{courtyard_gaps, CourtyardGap, Hit, Trial};
use ticad_model::*;
use ticad_render::{overlay, Gpu, GpuScene, LayerFilter, Scene, TokenModel, View, ViewRequest};
use ticad_route::{Outcome, PairRoute, Route, Start};
pub use ticad_route::{arc_corner, layer_change, sizes, ConflictMode, CornerStyle, OptimiserEffort, Posture, RouteSettings, ViaChoice, WidthChoice};

/// How long a query waits for a pipeline stage before it reports a stall.
const STAGE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

pub mod align;
pub mod array;
pub mod array_polar;
pub mod bulk_edit;
pub mod clipboard;
pub mod clipboard_paste;
pub mod command;
pub mod component_text;
pub mod convert;
pub mod cutout;
pub mod duplicate;
pub mod eco;
pub mod explode;
mod fab_refill;
pub use fab_refill::refill_for_output;
pub mod find_text;
pub mod flip;
pub mod free_via;
pub mod global_edit;
pub mod graphics;
pub mod handle;
pub mod idf;
pub mod invocation;
pub mod journal_writer;
pub mod library_compare;
pub mod markers;
pub mod mech;
pub mod outline;
pub mod pipeline;
pub mod place_modes;
pub mod place_auto;
pub mod place_region;
pub mod report;
pub mod reuse;
pub mod room_move;
pub mod route_job;
mod route_pair;
pub mod setup;
pub mod shape_boolean;
pub mod silk;
pub mod structure;
pub mod transform;
pub mod variants;
pub mod vertex;
pub mod via_array;
pub mod zone_edit;
pub use structure::Outline;


#[derive(Debug, Clone)]
pub struct EngineError(pub String);

/// Outcome of checking/replaying the recovery journal when opening a board (REQ_UI_181).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryStatus {
    /// Commits (and/or in-progress tool state) were replayed onto the saved board.
    Recovered {
        journal_path: std::path::PathBuf,
        commits_replayed: usize,
        last_record_ms: Option<u64>,
        last_tool_state: Option<(String, Vec<u8>)>,
    },
    /// A recovery journal existed beside the board but could not be applied; kept untouched.
    Failed {
        journal_path: std::path::PathBuf,
        reason: String,
    },
}
impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for EngineError {}

pub type R<T> = Result<T, EngineError>;

/// The seed of the uuid sequence a route job runs under; a job adds the revision of the board it
/// routes, so distinct boards states get distinct sequences.
const ROUTE_JOB_SEED: u64 = 0x726f_7574_655f_6a62;

/// Runs a route job under a uuid sequence derived from the caller's sequence `caller` (read on the
/// commit thread), keyed by the revision it routes. A caller with a deterministic sequence (the
/// parity kit, the stage 1 scenario) gets the same uuids for the same board state wherever the job
/// runs, and the routing of `route.finish` runs on a worker thread for the command reply and on the
/// commit thread otherwise. With no caller sequence the job mints random uuids, as the rest of a
/// session does: a sequence fixed by the revision alone would repeat the uuids of earlier routes
/// when a board is reopened at the same revision.
fn route_job_uuids<T>(caller: Option<(u64, u64)>, rev: u64, f: impl FnOnce() -> T) -> T {
    match caller {
        Some((seed, _)) => ticad_core::with_uuid_sequence((seed ^ ROUTE_JOB_SEED ^ rev, 0), f),
        None => f(),
    }
}

fn err<T>(s: impl Into<String>) -> R<T> {
    Err(EngineError(s.into()))
}

/// A tool result: text plus optional PNG.
#[derive(Clone, Default)]
pub struct Reply {
    pub text: String,
    pub png: Option<Vec<u8>>,
    /// A note that goes with the reply but is not part of its (frozen) text; surfaces send it
    /// as a separate item (MCP content block, a line after the result in tl).
    pub warning: Option<String>,
    /// Brief on-screen indicator text for display-mode changes invoked by hotkey (REQ_UI_078).
    /// Not part of the reply's frozen text.
    pub indicator: Option<String>,
    pub is_error: bool,
}

impl Reply {
    pub fn text(s: impl Into<String>) -> Reply {
        Reply { text: s.into(), png: None, warning: None, indicator: None, is_error: false }
    }
    pub fn error(s: impl Into<String>) -> Reply {
        Reply { text: s.into(), png: None, warning: None, indicator: None, is_error: true }
    }
    /// Attach an on-screen display indicator label to this reply (REQ_UI_078).
    pub fn with_indicator(mut self, indicator: impl Into<String>) -> Self {
        self.indicator = Some(indicator.into());
        self
    }
}

/// Image policy for route steps.
#[derive(Clone, Copy, Debug)]
pub struct RouteImage {
    pub tokens: u32,
    pub size_mm: f64,
    pub enabled: bool,
    /// Accepted steps reply with only a tiny square image (`terse_px` a side, no grid, no
    /// text); rejections keep their full text.
    pub terse: bool,
    pub terse_px: u32,
}

impl Default for RouteImage {
    fn default() -> Self {
        RouteImage { tokens: 192, size_mm: 6.0, enabled: true, terse: false, terse_px: 28 }
    }
}

pub struct Engine {
    pub session: Option<Session>,
    /// The derived-data pipeline of `session` (index and connectivity), started when a board opens.
    pipeline: Option<Arc<ticad_core::pipeline::Pipeline>>,
    /// Worker threads of the pipeline's jobs. Created by the first `open`, so an engine that never
    /// opens a board starts no threads.
    jobs: Option<Arc<ticad_core::jobs::Jobs>>,
    /// The undo depth the user chose (`usize::MAX` when unlimited). It is a user-level value, so
    /// it outlives the board: `open` applies it to each new session. Not saved in the board file.
    // TODO(ARCH_UI_012): move this into the Prefs store (stage 2a) once it exists.
    pub undo_depth: usize,
    gpu: Option<Gpu>,
    scene: Option<(u64, Arc<Board>, Arc<GpuScene>)>,
    pub route: Option<Route>,
    /// The differential pair route in progress. At most one of `route` and this is set.
    pub pair_route: Option<PairRoute>,
    pub tokens: TokenModel,
    pub route_image: RouteImage,
    pub route_settings: ticad_route::RouteSettings,
    /// Copper layers the auto-routers (`>>`, `?alt`, `fin`) may put tracks on; None = the
    /// board's routing layers (every layer not typed `power`).
    pub auto_layers: Option<Vec<LayerId>>,
    /// Project config file (fields carried from netlists, output templates). None: the
    /// board folder's `ticad.toml`, if any.
    pub config_path: Option<std::path::PathBuf>,
    /// Last resolved view (for coordinate conversion of follow-ups).
    pub last_view: Option<View>,
    /// GPU compute for DRC (`TICAD_DRC=gpu|both`), created on first use.
    broadphase: Option<Arc<ticad_gpu::CapsuleBroadphase>>,
    /// Render and compute devices, built once on first GPU compute use.
    pool: Option<Arc<ticad_gpu::GpuPool>>,
    /// Candidate routes from the last `route_variants` call.
    pub variants: Vec<Route>,
    /// Violations present when the board was opened, so `drc` can tell new ones from old.
    drc_baseline: Option<Arc<std::collections::HashSet<ticad_drc::ViolationKey>>>,
    last_import_report: Option<ticad_interop::import::ImportReport>,
    /// Severities present in the board files when opened, so `drc` only tags `[warning]` on overrides.
    initial_rule_severities: std::collections::BTreeMap<String, ticad_drc::Severity>,
    initial_custom_rule_severities: std::collections::BTreeMap<String, ticad_drc::Severity>,
    /// The DRC stage's cache and rules epoch (see `pipeline::drc`).
    drc_shared: Arc<pipeline::drc::DrcShared>,
    /// Command registry hook (see `command.rs`).
    dispatch: Option<Arc<dyn command::Dispatch>>,
    /// Set by the commit thread while it runs a command: the command may answer later (see
    /// `Deferred`) instead of holding the commit thread.
    defer_ok: bool,
    invoke_depth: usize,
    /// The later answer of the command that just ran, if it chose to give one.
    deferred: Option<Deferred>,
    /// Groups entered for editing, outermost first (editor state, not part of the board).
    pub group_scope: Vec<String>,
    /// Last planned netlist ECO awaiting `netlist.apply`, if any.
    pub pending_eco: Option<Arc<eco::Eco>>,
    /// Monotonic generation bumped whenever `pending_eco` changes.
    pub(crate) pending_eco_gen: u64,
    /// Clock used to timestamp ECO log entries (injectable in tests for determinism).
    pub(crate) eco_clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// Clock used to timestamp DRC waivers (injectable in tests for determinism).
    pub(crate) waiver_clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// Author name from the user's profile (may be empty).
    pub(crate) user_author: String,
    /// Applied ECO metadata keyed by session history entry ID, so `undo` logs a reversal.
    pub(crate) eco_undo_meta: std::collections::HashMap<u64, eco::record::EcoLogMeta>,
    /// Background commit journal writer for the open board file, if any.
    journal: Option<journal_writer::JournalWriter>,
    /// Filesystem layer used by [`JournalWriter`] (real filesystem by default, injectable in tests).
    journal_fs: Arc<dyn ticad_project::JournalFs>,
    /// Periodic autosave-to-history policy (REQ_UI_183).
    autosave_policy: ticad_project::AutosaveHistoryPolicy,
    /// Recovery status from the most recent `open` call, if a journal was present.
    recovery_status: Option<RecoveryStatus>,
    /// Optional wrapper around `JobTasks` for `check.drc` jobs (used in tests to gate mid-run).
    drc_task_wrap: Option<DrcTaskWrap>,
    /// Optional wrapper around `JobTasks` for `zone.fill*` jobs (used in tests to gate mid-run).
    zone_task_wrap: Option<DrcTaskWrap>,
    /// Optional hook called after each zone finishes in `ZoneStage` (used in tests).
    zone_stage_hook: pipeline::zones::ZoneHookSlot,
    /// Optional hook called at the start of `ConnStage::run` (used in tests).
    conn_stage_hook: Option<pipeline::conn::ConnHook>,
    /// SHA-256 hash of the board bytes last opened, written by [`Engine::save`], or reverted to.
    last_saved_hash: Option<[u8; 32]>,
    /// Whether the background online DRC stage runs in the pipeline (default `true`).
    online_drc: bool,
    /// The auto-routing run that is going or waits for keep or discard (`route_job`).
    route_run: route_job::RunCell,
    /// The result of the run in `route_run` once it has stopped and waits.
    route_held: Option<Box<ticad_route::finish::Finished>>,
}

/// A fork that is not built yet (see [`Engine::fork_seed`]).
pub struct ForkSeed {
    /// The fork's engine, still without a board.
    engine: Engine,
    copy: ticad_core::WorkingCopySeed,
    drc_baseline: Option<Arc<std::collections::HashSet<ticad_drc::ViolationKey>>>,
    initial_rule_severities: std::collections::BTreeMap<String, ticad_drc::Severity>,
    initial_custom_rule_severities: std::collections::BTreeMap<String, ticad_drc::Severity>,
}

impl ForkSeed {
    /// The branch that takes the fork's changes, on the board as it was when the seed was taken.
    pub fn branch(&self) -> ticad_core::Branch {
        self.copy.branch()
    }

    /// Finish the copy of the board and build the fork's engine on it.
    pub fn engine(self) -> R<Engine> {
        let mut e = self.engine;
        e.install(self.copy.finish())?;
        e.drc_baseline = self.drc_baseline;
        e.initial_rule_severities = self.initial_rule_severities;
        e.initial_custom_rule_severities = self.initial_custom_rule_severities;
        Ok(e)
    }
}

type DrcTaskWrap = Arc<
    dyn Fn(ticad_core::jobs::JobTasks) -> Box<dyn ticad_geom::par::TaskCtx + Send + Sync>
        + Send
        + Sync,
>;

/// A command's answer that is still being computed on a worker. `wait` blocks (on the handle's
/// own thread, never the commit thread) until the work is done and returns the step that turns
/// the result into the reply; the commit thread runs that step in queue order.
pub struct Deferred {
    pub(crate) wait: Box<dyn FnOnce() -> Finish + Send>,
}

/// The last step of a deferred command, run on the commit thread with the engine.
pub type Finish = Box<dyn FnOnce(&mut Engine) -> Reply + Send>;
type DrcJobResult = Option<std::thread::Result<Option<(Arc<pipeline::drc::DrcOut>, String)>>>;

/// How a DRC check of one snapshot stands.
enum CheckStart {
    Ready(Arc<pipeline::drc::DrcOut>, String),
    Running(ticad_core::jobs::JobHandle<Option<(Arc<pipeline::drc::DrcOut>, String)>>),
}

fn commit(s: &mut ticad_core::Session, ops: Vec<Op>, exchange: Option<&str>) -> Result<(), ticad_core::SessionError> {
    match exchange {
        Some(title) => s.apply_mechanical_exchange(title, ops),
        None => s.apply(ops),
    }
}

impl Engine {
    /// Allow (or not) the command about to run to answer later. Used by the commit thread.
    pub fn set_defer_ok(&mut self, on: bool) {
        self.defer_ok = on;
        self.invoke_depth = 0;
    }
    /// The later answer the command that just ran asked for, if any.
    pub fn take_deferred(&mut self) -> Option<Deferred> {
        self.deferred.take()
    }

    /// Run `work` and then `done` with its result. `work` only reads its inputs (a copy of the
    /// board, options), never the engine. Under the commit thread the work is handed to a helper
    /// thread, `done` runs on the commit thread when it finishes, and the reply comes then, so
    /// commits and reads go on meanwhile. Otherwise both run here.
    fn run_or_defer<T: Send + 'static>(&mut self, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut Engine, T) -> Reply + Send + 'static) -> Reply {
        self.run_or_defer_with(true, work, done)
    }

    /// Like [`Engine::run_or_defer`], but runs `work` on the calling or helper thread instead of
    /// installing onto the job pool. Used when `work` queues and waits on its own scheduler job.
    pub fn run_or_defer_uninstalled<T: Send + 'static>(&mut self, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut Engine, T) -> Reply + Send + 'static) -> Reply {
        self.run_or_defer_with(false, work, done)
    }

    /// Run `work` as the foreground job `key`, which the status bar shows with its progress and
    /// can cancel, then `done` with its result. Under the commit thread the reply comes when the
    /// job ends and the commit thread is free meanwhile; otherwise the caller waits for it.
    /// `done` gets an error if the job panicked or never delivered.
    pub fn run_job<T: Send + 'static>(
        &mut self,
        key: &str,
        title: &str,
        work: impl FnOnce(&ticad_core::jobs::JobCtx) -> T + Send + 'static,
        done: impl FnOnce(&mut Engine, Result<T, String>) -> Reply + Send + 'static,
    ) -> Reply {
        let jobs = self.jobs();
        let (key, title) = (key.to_owned(), title.to_owned());
        self.run_or_defer_uninstalled(
            move || {
                let handle = jobs.spawn_titled(ticad_core::jobs::JobClass::Foreground, key.clone(), title, work);
                match handle.recv() {
                    Some(Ok(out)) => Ok(out),
                    Some(Err(_)) | None => Err(format!("the job {key} failed")),
                }
            },
            done,
        )
    }

    fn run_or_defer_with<T: Send + 'static>(&mut self, install: bool, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut Engine, T) -> Reply + Send + 'static) -> Reply {
        let jobs = install.then(|| self.jobs.get_or_insert_with(shared_jobs).clone());
        let run = move || match jobs {
            Some(jobs) => install_carrying_uuids(&jobs, work),
            None => work(),
        };
        if !self.defer_ok {
            let out = run();
            return done(self, out);
        }
        self.deferred = Some(Deferred {
            wait: Box::new(move || -> Finish {
                let out = run();
                Box::new(move |e: &mut Engine| done(e, out))
            }),
        });
        // The commit thread discards this placeholder: the deferred answer replaces it.
        Reply::text(String::new())
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

pub fn mm(nm: Nm) -> String {
    fmt_mm(nm)
}

/// Add `line` to the notes that go with `reply`.
pub(crate) fn add_note(reply: &mut Reply, line: String) {
    reply.warning = Some(match reply.warning.take() {
        Some(existing) => format!("{existing}\n{line}"),
        None => line,
    });
}

/// A netclass parameter: its value, or "-" when the class leaves it unset.
pub(crate) fn opt_mm(nm: Option<Nm>) -> String {
    nm.map_or("-".to_owned(), fmt_mm)
}

fn parse_layer(s: &str) -> R<LayerId> {
    let s2 = match s.to_ascii_lowercase().as_str() {
        "f" | "top" | "f.cu" | "l1" => "F.Cu".to_string(),
        "b" | "bot" | "bottom" | "b.cu" => "B.Cu".to_string(),
        _ => s.to_string(),
    };
    LayerId::from_name(&s2).ok_or_else(|| EngineError(format!("unknown layer '{s}'")))
}

/// Resolve a layer name, mapping `"L1".."Ln"` to `b`'s copper stack.
pub fn resolve_layer(b: &Board, s: &str) -> R<LayerId> {
    if let Some(n) = s.strip_prefix(['L', 'l']).and_then(|n| n.parse::<usize>().ok()) {
        let st = b.copper_stack();
        return st
            .get(n.wrapping_sub(1))
            .copied()
            .ok_or_else(|| EngineError(format!("board has {} copper layers", st.len())));
    }
    parse_layer(s)
}

impl Engine {
    pub fn new() -> Engine {
        Engine { session: None, pipeline: None, jobs: None, gpu: None, scene: None, route: None, pair_route: None, tokens: TokenModel::default(), route_image: RouteImage::default(), route_settings: ticad_route::RouteSettings::default(), auto_layers: None, config_path: None, last_view: None, broadphase: None, pool: None, variants: Vec::new(), drc_baseline: None, last_import_report: None, initial_rule_severities: Default::default(), initial_custom_rule_severities: Default::default(), drc_shared: Arc::new(pipeline::drc::DrcShared::default()), dispatch: None, defer_ok: false, invoke_depth: 0, deferred: None, group_scope: Vec::new(), pending_eco: None, pending_eco_gen: 0, eco_clock: Arc::new(eco::record::now_ms), waiver_clock: Arc::new(eco::record::now_ms), user_author: String::new(), eco_undo_meta: std::collections::HashMap::new(), journal: None, journal_fs: Arc::new(ticad_project::RealJournalFs), autosave_policy: ticad_project::AutosaveHistoryPolicy::new(true, 300_000), recovery_status: None, undo_depth: usize::MAX, drc_task_wrap: None, zone_task_wrap: None, zone_stage_hook: Default::default(), conn_stage_hook: None, last_saved_hash: None, online_drc: true, route_run: Default::default(), route_held: None }
    }

    /// Enable or disable the background online DRC pipeline stage (enabled by default).
    /// One-shot batch commands such as CLI `drc` disable it so no background DRC job runs
    /// alongside report formatting or teardown.
    pub fn set_online_drc(&mut self, enabled: bool) {
        self.online_drc = enabled;
    }

    pub(crate) fn set_pending_eco(&mut self, eco: eco::Eco) {
        self.pending_eco = Some(Arc::new(eco));
        self.pending_eco_gen = self.pending_eco_gen.wrapping_add(1);
    }

    pub(crate) fn clear_pending_eco(&mut self) {
        if self.pending_eco.take().is_some() {
            self.pending_eco_gen = self.pending_eco_gen.wrapping_add(1);
        }
    }

    pub(crate) fn take_pending_eco(&mut self) -> Option<Arc<eco::Eco>> {
        let out = self.pending_eco.take();
        if out.is_some() {
            self.pending_eco_gen = self.pending_eco_gen.wrapping_add(1);
        }
        out
    }

    /// Wrap the `JobTasks` passed to `check.drc` foreground jobs (for deterministic test gating).
    #[doc(hidden)]
    pub fn set_drc_task_wrap(
        &mut self,
        wrap: impl Fn(ticad_core::jobs::JobTasks) -> Box<dyn ticad_geom::par::TaskCtx + Send + Sync>
            + Send
            + Sync
            + 'static,
    ) {
        self.drc_task_wrap = Some(Arc::new(wrap));
    }

    /// Pin the number of background/foreground job workers used when opening a board (for
    /// deterministic thread-count tests).
    #[doc(hidden)]
    pub fn set_workers(&mut self, workers: usize) {
        self.jobs = Some(Arc::new(ticad_core::jobs::Jobs::new(workers.max(1))));
    }

    /// Wrap the `JobTasks` passed to `zone.fill*` foreground jobs (for deterministic test gating).
    #[doc(hidden)]
    pub fn set_zone_task_wrap(
        &mut self,
        wrap: impl Fn(ticad_core::jobs::JobTasks) -> Box<dyn ticad_geom::par::TaskCtx + Send + Sync>
            + Send
            + Sync
            + 'static,
    ) {
        self.zone_task_wrap = Some(Arc::new(wrap));
    }

    /// Hook called after each zone finishes in `ZoneStage` (for deterministic test gating).
    #[doc(hidden)]
    pub fn set_zone_stage_hook(&mut self, hook: impl Fn(&str) + Send + Sync + 'static) {
        *self.zone_stage_hook.lock().unwrap() = Some(Arc::new(hook));
    }

    /// Hook called at the start of `ConnStage::run` (for deterministic test gating).
    #[doc(hidden)]
    pub fn set_conn_stage_hook(
        &mut self,
        hook: impl Fn(&ticad_core::jobs::JobCtx) + Send + Sync + 'static,
    ) {
        self.conn_stage_hook = Some(Arc::new(hook));
    }

    /// Inject a clock for ECO log timestamps (milliseconds since Unix epoch).
    pub fn set_eco_clock(&mut self, clock: impl Fn() -> u64 + Send + Sync + 'static) {
        self.eco_clock = Arc::new(clock);
    }

    /// Inject a clock for DRC waiver timestamps (milliseconds since Unix epoch).
    pub fn set_waiver_clock(&mut self, clock: impl Fn() -> u64 + Send + Sync + 'static) {
        self.waiver_clock = Arc::new(clock);
    }

    /// Set the author name from the user's profile (may be empty).
    pub fn set_user_author(&mut self, author: impl Into<String>) {
        self.user_author = author.into();
    }

    /// Current user author string (may be empty).
    pub fn user_author(&self) -> &str {
        &self.user_author
    }

    /// Current ECO log timestamp in milliseconds since Unix epoch.
    pub fn eco_now_ms(&self) -> u64 {
        (self.eco_clock)()
    }

    /// Read the project's ECO log (`<name>.ticad.eco.log`), if any.
    pub fn netlist_log(&self) -> R<String> {
        let Some(bp) = self.s()?.path.as_deref() else {
            return Ok("no ECO log (board has no file path)".to_owned());
        };
        let proj = ticad_project::Project::open_lenient(bp)
            .map_err(|e| EngineError(e.to_string()))?;
        match eco::record::read_log(&proj).map_err(EngineError)? {
            Some(text) if !text.trim().is_empty() => Ok(text.trim_end().to_owned()),
            _ => Ok("no ECO records".to_owned()),
        }
    }

    /// Inject a custom [`ticad_project::JournalFs`] for subsequent [`Engine::open`] / [`Engine::save`] calls.
    pub fn set_journal_fs(&mut self, fs: Arc<dyn ticad_project::JournalFs>) {
        self.journal_fs = fs;
    }

    /// Use `jobs` as this engine's scheduler instead of the process's shared one (an embedder with
    /// its own pool, or a test of a pool of one worker). Call before a board is opened.
    pub fn set_jobs(&mut self, jobs: Arc<ticad_core::jobs::Jobs>) {
        self.jobs = Some(jobs);
    }

    /// The job scheduler used by this engine.
    pub fn jobs(&self) -> Arc<ticad_core::jobs::Jobs> {
        self.jobs.clone().unwrap_or_else(shared_jobs)
    }

    pub fn s(&self) -> R<&Session> {
        self.session.as_ref().ok_or_else(|| EngineError("no board open (use board_open)".into()))
    }
    pub fn s_mut(&mut self) -> R<&mut Session> {
        self.session.as_mut().ok_or_else(|| EngineError("no board open (use board_open)".into()))
    }
    pub fn board(&self) -> R<&Board> {
        Ok(&self.s()?.board)
    }
    /// The file of the open board, if it has one.
    pub fn board_path(&self) -> Option<std::path::PathBuf> {
        self.session.as_ref().and_then(|s| s.path.clone())
    }

    /// Resolve a layer name, mapping "L1".."Ln" to the copper stack.
    pub fn layer(&self, s: &str) -> R<LayerId> {
        resolve_layer(self.board()?, s)
    }

    /// Tell the front end that the project of the board at `path` was opened or saved.
    fn note_project_used(&self, path: &Path) {
        if let Some(d) = &self.dispatch {
            d.project_used(path);
        }
    }

    // ------------------------------------------------------------------ board
    /// Open a board. A recovery journal beside it is left on disk and not replayed; callers
    /// that offer recovery (the GUI and CLI) use [`Self::open_with_recovery`] instead.
    pub fn open(&mut self, path: &Path) -> R<String> {
        self.open_with_recovery(path, false)
    }

    /// Open a footprint document (ARCH_LIB_002): a board holding one footprint, which saves to
    /// its footprint file. It has no journal, project or online DRC.
    pub fn open_footprint_document(&mut self, doc: ticad_lib::FootprintDoc) -> R<String> {
        let clean = !self.session.as_ref().is_some_and(Session::unsaved);
        if let Some(jw) = self.journal.take()
            && clean
        {
            let _ = jw.clean_close();
        }
        self.recovery_status = None;
        self.last_saved_hash = None;
        let mut s = Session::from_board(doc.board);
        let name = doc.path.display().to_string();
        s.path = Some(doc.path);
        s.set_depth(self.undo_depth);
        self.install(s)?;
        Ok(format!("footprint document {name}\n{}", self.info()?))
    }

    /// Whether the open document is a footprint document.
    pub fn is_footprint_document(&self) -> bool {
        self.session.as_ref().and_then(|s| s.path.as_deref()).is_some_and(ticad_lib::fpdoc::is_footprint_file)
    }

    /// Save a footprint document: to its own file, or to the footprint file `path`, which it
    /// then belongs to. Another path gets a copy of the document's board.
    fn save_footprint(&mut self, path: Option<&Path>) -> R<String> {
        let current = self.board_path().ok_or_else(|| EngineError("no path".into()))?;
        let target = path.map_or_else(|| current.clone(), Path::to_path_buf);
        if ticad_lib::fpdoc::is_footprint_file(&target) {
            ticad_lib::fpdoc::save_document(self.board()?, &current, &target).map_err(EngineError)?;
            let s = self.s_mut()?;
            s.path = Some(target.clone());
            s.mark_saved();
        } else {
            let text = self.s()?.to_kicad_string();
            std::fs::write(&target, text).map_err(|e| EngineError(format!("write {}: {e}", target.display())))?;
        }
        Ok(format!("saved {}", target.display()))
    }

    /// Open a board, optionally replaying any recovery journal beside it (`recover = false` for
    /// `--no-recover`).
    pub fn open_with_recovery(&mut self, path: &Path, recover: bool) -> R<String> {
        if ticad_lib::fpdoc::is_footprint_file(path) {
            let doc = ticad_lib::FootprintDoc::open_file(path).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
            return self.open_footprint_document(doc);
        }
        // Reloading the same path discards in-memory edits, and switching away from a clean
        // board has nothing unsaved to recover: clean-close the old writer in both cases so no
        // empty journal stays beside the old board (or blocks a fresh journal on reload).
        let same_path = self.board_path().as_deref() == Some(path);
        let clean = same_path || !self.session.as_ref().is_some_and(Session::unsaved);
        if let Some(jw) = self.journal.take()
            && clean
        {
            let _ = jw.clean_close();
        }
        self.recovery_status = None;
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        let board_bytes = std::fs::read(path).map_err(|e| EngineError(format!("read {}: {e}", path.display())))?;
        let hash = ticad_project::board_hash(&board_bytes);
        let mut s = install_carrying_uuids(&jobs, || Session::open(path)).map_err(|e| EngineError(e.0))?;
        s.set_depth(self.undo_depth);
        let rev = s.rev();
        let mut journal_note: Option<String> = None;
        let journal_path = ticad_project::Journal::path_for_board(path);
        let has_records = ticad_project::Journal::has_recoverable_records(path);

        if recover && has_records {
            if std::env::var_os("TICAD_LOG_REPLAY").is_some() {
                eprintln!("TICAD_REPLAY_START");
            }
            let j_board_path = path.to_path_buf();
            let j_bytes = board_bytes.clone();
            let j_fs = self.journal_fs.clone();
            let replay_handle = jobs.spawn(
                ticad_core::jobs::JobClass::Foreground,
                "journal.recover",
                move |ctx| {
                    let res = journal_writer::replay_journal_on_session(
                        &j_board_path,
                        &j_bytes,
                        &mut s,
                        j_fs.as_ref(),
                        |done, total| {
                            ctx.progress(done, total);
                        },
                    );
                    (s, res)
                },
            );
            let (replayed_session, replay_res) = match replay_handle.recv() {
                Some(Ok(pair)) => pair,
                Some(Err(_)) | None => return err("recovery journal replay job failed"),
            };
            s = replayed_session;
            match replay_res {
                Ok(Some(replay))
                    if replay.commits_replayed > 0 || replay.last_tool_state.is_some() =>
                {
                    match journal_writer::JournalWriter::start_recovered_with_session(
                        path.to_path_buf(),
                        hash,
                        rev,
                        replay.valid_end_offset,
                        &mut s,
                        self.journal_fs.clone(),
                        Arc::new(journal_writer::system_clock_ms),
                        journal_writer::DEFAULT_BATCH_WINDOW_MS,
                    ) {
                        Ok(jw) => self.journal = Some(jw),
                        Err(e) => {
                            journal_note = Some(format!(
                                "WARNING: recovered journal at {} could not be reopened for append: {e}",
                                journal_path.display()
                            ));
                        }
                    }
                    let note = format!(
                        "Recovered {} change(s) from recovery journal {}",
                        replay.commits_replayed,
                        journal_path.display()
                    );
                    journal_note.get_or_insert(note);
                    self.recovery_status = Some(RecoveryStatus::Recovered {
                        journal_path,
                        commits_replayed: replay.commits_replayed,
                        last_record_ms: replay.last_timestamp_ms,
                        last_tool_state: replay.last_tool_state,
                    });
                }
                Ok(_) => {
                    // Only a torn trailing record after header: remove and start fresh.
                    let _ = ticad_project::Journal::remove_with_fs(path, self.journal_fs.as_ref());
                    match journal_writer::JournalWriter::start_with_session(
                        path.to_path_buf(),
                        hash,
                        rev,
                        &mut s,
                        self.journal_fs.clone(),
                        Arc::new(journal_writer::system_clock_ms),
                        journal_writer::DEFAULT_BATCH_WINDOW_MS,
                    ) {
                        Ok(jw) => self.journal = Some(jw),
                        Err(e) => journal_note = Some(format!("WARNING: {e}")),
                    }
                }
                Err(e) => {
                    let reason = e.to_string();
                    journal_note = Some(format!(
                        "WARNING: recovery journal {} could not be applied ({reason}); kept untouched on disk",
                        journal_path.display()
                    ));
                    self.recovery_status = Some(RecoveryStatus::Failed {
                        journal_path,
                        reason,
                    });
                }
            }
        } else if !recover && has_records {
            journal_note = Some(format!(
                "WARNING: Skipped recovery journal {} (not replayed); kept untouched on disk",
                journal_path.display()
            ));
        } else {
            match journal_writer::JournalWriter::start_with_session(
                path.to_path_buf(),
                hash,
                rev,
                &mut s,
                self.journal_fs.clone(),
                Arc::new(journal_writer::system_clock_ms),
                journal_writer::DEFAULT_BATCH_WINDOW_MS,
            ) {
                Ok(jw) => self.journal = Some(jw),
                Err(e) => journal_note = Some(format!("WARNING: {e}")),
            }
        }
        self.install(s)?;
        self.last_saved_hash = Some(hash);
        // Snapshot existing violations (skipped on very large boards, where it is slow).
        let ix = self.item_index()?;
        if ix.copper().items.len() <= 20_000 {
            let snap = self.s()?.snapshot();
            let board_path = path.to_path_buf();
            let handle = jobs.spawn(ticad_core::jobs::JobClass::Foreground, "drc.baseline", move |_ctx| {
                let b = &snap.board;
                let lib_cmp = ticad_drc::DrcConfig::from_board(b)
                    .is_enabled("lib_footprint_mismatch", ticad_drc::DrcMode::Batch)
                    .then(|| {
                        let libs = crate::structure::FootprintLibs::new(&[], Some(&board_path));
                        crate::library_compare::compare_board(b, &libs)
                    });
                let v = ticad_drc::run_with_library(
                    b,
                    ix.copper(),
                    &ticad_drc::DrcOptions::default(),
                    None,
                    lib_cmp.as_ref(),
                );
                v.iter().map(ticad_drc::Violation::key).collect::<std::collections::HashSet<_>>()
            });
            let baseline = match handle.recv() {
                Some(Ok(keys)) => keys,
                Some(Err(_)) | None => return err("the DRC baseline check failed"),
            };
            self.drc_baseline = Some(Arc::new(baseline));
            // Settle the initial pipeline stages so queries and view-only commands see a stable
            // snapshot on normal-sized boards.
            let _ = self.connectivity()?;
            let _ = self.stage_part::<pipeline::zones::Stale>(pipeline::zones::KEY)?;
            if self.online_drc {
                let _ = self.stage_part::<pipeline::drc::DrcOut>(pipeline::drc::KEY)?;
            }
        }
        let mut notes = self.s()?.notes.clone();
        if let Some(n) = journal_note {
            notes.push(n);
        }
        self.resume_route_from_recovery(&mut notes);
        {
            let b = &self.s()?.board;
            let mut count: std::collections::BTreeMap<&str, usize> = Default::default();
            for f in b.footprints.iter().filter(|f| !f.reference.is_empty() && !f.reference.starts_with('#')) {
                *count.entry(f.reference.as_str()).or_default() += 1;
            }
            let dups: Vec<String> = count.iter().filter(|(_, n)| **n > 1).map(|(r, n)| format!("{r} ({n}x)")).collect();
            if !dups.is_empty() {
                notes.push(format!("WARNING: several footprints share a reference: {}. Commands that name a reference (mv, @REF.PAD, netlist) reach only the first.", dups.join(", ")));
            }
        }
        if let Some(s) = self.session.as_mut() {
            s.notes = notes.clone();
        }
        let info = self.info()?;
        self.note_project_used(path);
        Ok(if notes.is_empty() { info } else { format!("{}\n{info}", notes.join("\n")) })
    }

    /// Import a foreign board file (`ARCH_IO_003`, `REQ_LIB_170`) and open it as a new board.
    ///
    /// `format`: optional importer ID; when `None`, the file is probed by content.
    /// `map`: optional layer mapping overrides (`FOREIGN=NATIVE,...`).
    pub fn import_board(&mut self, path: &Path, format: Option<&str>, map: Option<&str>) -> R<String> {
        let mut options = ticad_interop::import::ImportOptions::default();
        if let Some(spec) = map.filter(|s| !s.trim().is_empty()) {
            options.layer_map = ticad_interop::import::LayerMap::parse_spec(spec)
                .map_err(EngineError)?;
        }
        let reg = ticad_interop::import::ImporterRegistry::with_builtins();
        // A scheduler job, so the import is listed with its title and can be cancelled.
        let job = {
            let path = path.to_path_buf();
            let format = format.map(str::to_owned);
            self.jobs().spawn_titled(
                ticad_core::jobs::JobClass::Foreground,
                "import.board",
                "Importing board",
                move |ctx| {
                    let out = reg.import_file(&path, format.as_deref(), &options);
                    (ctx.cancelled(), out)
                },
            )
        };
        let (board, report) = match job.recv() {
            Some(Ok((true, _))) => return Err(EngineError("import cancelled".to_owned())),
            Some(Ok((false, out))) => out.map_err(|e| EngineError(e.0))?,
            Some(Err(_)) => return Err(EngineError("import.board panicked".to_owned())),
            None => return Err(EngineError("import cancelled".to_owned())),
        };
        let findings = ticad_model::integrity::check_integrity(&board);
        if !findings.is_empty() {
            return Err(EngineError(format!(
                "imported board failed integrity check: {} finding(s)",
                findings.len()
            )));
        }
        let clean = !self.session.as_ref().is_some_and(Session::unsaved);
        if let Some(jw) = self.journal.take()
            && clean
        {
            let _ = jw.clean_close();
        }
        self.recovery_status = None;
        self.last_saved_hash = None;
        self.drc_baseline = None;

        let mut s = Session::from_board(board);
        s.set_depth(self.undo_depth);
        self.install(s)?;
        let info = self.info()?;
        let report_text = report.to_text();
        self.last_import_report = Some(report);
        Ok(format!("{report_text}{info}"))
    }

    /// The translation report of the latest successful [`Engine::import_board`].
    pub fn last_import_report(&self) -> Option<&ticad_interop::import::ImportReport> {
        self.last_import_report.as_ref()
    }

    /// Export the open board as an Altium Designer ASCII `.PcbDoc` (`REQ_LIB_190`, `ARCH_IO_008`).
    pub fn export_altium(&self, path: &Path) -> R<String> {
        if path.as_os_str().is_empty() {
            return Err(EngineError("export file path must not be empty".into()));
        }
        let board = self.board()?;
        let options = ticad_interop::export::ExportOptions::default();
        let reg = ticad_interop::export::ExporterRegistry::with_builtins();
        let report = reg
            .export_file(board, path, Some("altium"), &options)
            .map_err(|e| EngineError(e.0))?;
        Ok(report.to_text())
    }

    /// Export the open board as a P-CAD ASCII PCB file (`REQ_LIB_174`, `ARCH_IO_008`).
    pub fn export_pcad(&self, path: &Path) -> R<String> {
        if path.as_os_str().is_empty() {
            return Err(EngineError("export file path must not be empty".into()));
        }
        let board = self.board()?;
        let options = ticad_interop::export::ExportOptions::default();
        let reg = ticad_interop::export::ExporterRegistry::with_builtins();
        let report = reg
            .export_file(board, path, Some("pcad"), &options)
            .map_err(|e| EngineError(e.0))?;
        Ok(report.to_text())
    }

    /// Export the open board as a SPECCTRA DSN design (`REQ_RTE_151`, `ARCH_IO_008`).
    pub fn export_dsn(&self, path: &Path) -> R<String> {
        if path.as_os_str().is_empty() {
            return Err(EngineError("export file path must not be empty".into()));
        }
        let board = self.board()?;
        let options = ticad_interop::export::ExportOptions::default();
        let reg = ticad_interop::export::ExporterRegistry::with_builtins();
        let report = reg
            .export_file(board, path, Some("dsn"), &options)
            .map_err(|e| EngineError(e.0))?;
        Ok(report.to_text())
    }

    /// SHA-256 hash of the board bytes last opened, written by [`Engine::save`], or reverted to.
    pub fn last_saved_hash(&self) -> Option<[u8; 32]> {
        self.last_saved_hash
    }

    /// Save the open board to `path` (or its current path when `None`) and record a timestamped
    /// `Save` entry in the local history store beside the saved file (REQ_UI_182).
    ///
    /// If recording the history entry fails after the board file was written, the save still
    /// succeeds and a `WARNING:` line is appended to the returned status message rather than
    /// failing the save.
    pub fn save(&mut self, path: Option<&Path>) -> R<String> {
        if self.is_footprint_document() {
            return self.save_footprint(path);
        }
        if let Some(p) = path.filter(|p| ticad_lib::fpdoc::is_footprint_file(p)) {
            return err(format!("{}: only a footprint document saves as a footprint file", p.display()));
        }
        let old_path = self.board_path();
        if let Some(pipe) = self.s()?.pipeline()
            && self.board()?.auto_refill
        {
            let _ = pipe.wait_stage(ticad_zone::job::KEY, STAGE_WAIT);
        }
        let p = self.s_mut()?.save(path).map_err(|e| EngineError(e.0))?;
        let saved_text = self.s()?.to_kicad_string();
        let rev = self.s()?.rev();
        let mut out = format!("saved {}", p.display());
        if let Some(w) = self.take_journal_warning() {
            out.push_str(&format!("\n{w}"));
        }
        let saved_to_new_path = old_path.as_deref() != Some(p.as_path());
        if let Ok(disk_bytes) = std::fs::read(&p) {
            let hash = ticad_project::board_hash(&disk_bytes);
            self.last_saved_hash = Some(hash);
            if saved_to_new_path {
                if let Some(jw) = self.journal.take() {
                    let _ = jw.clean_close();
                }
                let fs = self.journal_fs.clone();
                if let Some(s) = self.session.as_mut() {
                    match journal_writer::JournalWriter::start_with_session(
                        p.clone(),
                        hash,
                        rev,
                        s,
                        fs,
                        Arc::new(journal_writer::system_clock_ms),
                        journal_writer::DEFAULT_BATCH_WINDOW_MS,
                    ) {
                        Ok(jw) => self.journal = Some(jw),
                        Err(e) => out.push_str(&format!("\nWARNING: journal start failed: {e}")),
                    }
                }
            } else if let Some(jw) = &self.journal
                && let Err(e) = jw.compact(hash, rev)
            {
                out.push_str(&format!("\nWARNING: journal compaction failed: {e}"));
            }
        }
        if let Err(e) = ticad_project::History::open(&p)
            .and_then(|h| h.record(&saved_text, ticad_project::HistoryKind::Save))
        {
            out.push_str(&format!("\nWARNING: local history not recorded: {e}"));
        }
        if let Err(e) = ticad_project::Journal::remove_discarded_for_board(&p) {
            out.push_str(&format!("\nWARNING: discarded journal cleanup failed: {e}"));
        }
        self.recovery_status = None;
        self.note_project_used(&p);
        Ok(out)
    }

    /// Update the periodic autosave-to-history policy from user preferences (REQ_UI_183).
    pub fn set_autosave_history(&mut self, enabled: bool, interval_ms: u64) {
        self.autosave_policy.enabled = enabled;
        self.autosave_policy.interval_ms = interval_ms;
    }

    /// Record an [`ticad_project::HistoryKind::Autosave`] version in the local history if
    /// enabled, there are unsaved changes, and the interval has elapsed (REQ_UI_183).
    pub fn maybe_record_autosave_history(
        &mut self,
        now_ms: u64,
    ) -> R<Option<ticad_project::HistoryEntry>> {
        let Some(s) = self.session.as_ref() else {
            return Ok(None);
        };
        let Some(path) = s.path.as_deref() else {
            return Ok(None);
        };
        // A footprint library holds footprints only: no history store beside them.
        if ticad_lib::fpdoc::is_footprint_file(path) {
            return Ok(None);
        }
        let unsaved = s.unsaved();
        if !self.autosave_policy.should_record(now_ms, unsaved) {
            return Ok(None);
        }
        let history = ticad_project::History::open(path)
            .map_err(|e| EngineError(format!("open history {}: {e}", path.display())))?;
        self.autosave_policy
            .maybe_record(now_ms, unsaved, || s.to_kicad_string(), &history)
            .map_err(|e| EngineError(format!("autosave history: {e}")))
    }

    /// Replace the open session's board with `board` as one undoable step and reset per-board
    /// derived caches without dropping the session, pipeline, or view.
    fn apply_whole_board_replacement(&mut self, title: &str, mut board: Board, mark_saved: bool) -> R<()> {
        ticad_model::annot::table_gen::refresh_all(&mut board);
        let s = self.s_mut()?;
        if !s.replace_board_undoable(title, board) {
            return err(ticad_core::READ_ONLY_REASON);
        }
        if mark_saved {
            s.mark_saved();
        }
        self.scene = None;
        self.discard_route();
        self.sync_route_sizes();
        self.group_scope.clear();
        self.clear_pending_eco();
        self.eco_undo_meta.clear();
        Ok(())
    }

    /// Discard unsaved changes and reload the last saved board file as one undoable step
    /// (REQ_UI_186).
    pub fn revert_to_saved(&mut self) -> R<String> {
        let path = self
            .board_path()
            .ok_or_else(|| EngineError("no board file path (save the board first)".into()))?;
        let board = if ticad_lib::fpdoc::is_footprint_file(&path) {
            ticad_lib::FootprintDoc::open_file(&path)
                .map_err(|e| EngineError(format!("read {}: {e}", path.display())))?
                .board
        } else {
            let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
            install_carrying_uuids(&jobs, || ticad_model::read::load_with_notes(&path))
                .map_err(|e| EngineError(format!("read {}: {e}", path.display())))?
                .0
        };
        self.apply_whole_board_replacement("Revert to saved", board, true)?;
        self.last_saved_hash = std::fs::read(&path).ok().map(|b| ticad_project::board_hash(&b));
        Ok(format!("reverted to {}", path.display()))
    }

    /// List local history versions for the open board, newest first (REQ_UI_185).
    pub fn history_list(&self, limit: Option<usize>) -> R<Vec<ticad_project::HistoryEntry>> {
        let path = self
            .board_path()
            .ok_or_else(|| EngineError("no board file path".into()))?;
        if !ticad_project::History::dir_for_board(&path).exists() {
            return Ok(Vec::new());
        }
        let history = ticad_project::History::open(&path)
            .map_err(|e| EngineError(format!("open history {}: {e}", path.display())))?;
        let mut entries = history
            .list()
            .map_err(|e| EngineError(format!("list history {}: {e}", path.display())))?;
        if let Some(n) = limit {
            entries.truncate(n);
        }
        Ok(entries)
    }

    /// Replace the open board with the version `id` (or `"latest"`) from local history as one
    /// undoable step (REQ_UI_185).
    pub fn history_restore(&mut self, id: &str) -> R<String> {
        let id = id.trim();
        if id.is_empty() {
            return Err(EngineError("history version ID cannot be empty".into()));
        }
        let path = self
            .board_path()
            .ok_or_else(|| EngineError("no board file path".into()))?;
        let history = ticad_project::History::open(&path)
            .map_err(|e| EngineError(format!("open history {}: {e}", path.display())))?;
        let resolved_id = if id == "latest" {
            history
                .list()
                .map_err(|e| EngineError(format!("list history {}: {e}", path.display())))?
                .into_iter()
                .next()
                .ok_or_else(|| EngineError("no local history versions".into()))?
                .id
        } else {
            id.to_owned()
        };
        let text = history
            .read(&resolved_id)
            .map_err(|e| EngineError(format!("read history version '{resolved_id}': {e}")))?;
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        let board = install_carrying_uuids(&jobs, || {
            let mut tree = ticad_model::read::parse_parallel(&text)
                .map_err(|e| EngineError(format!("parse history version '{resolved_id}': {e}")))?;
            ticad_model::read::dedup_uuids(&mut tree);
            ticad_model::read::board_from_tree(&tree, Some(&path))
                .map_err(|e| EngineError(format!("load history version '{resolved_id}': {e}")))
        })?;
        self.apply_whole_board_replacement(
            &format!("Restore from history {resolved_id}"),
            board,
            false,
        )?;
        let reply = if id == "latest" {
            "restored latest history version".to_owned()
        } else {
            format!("restored history version {resolved_id}")
        };
        Ok(reply)
    }

    /// Flush all pending commits to the recovery journal and fsync.
    pub fn flush_journal(&self) {
        if let Some(jw) = &self.journal {
            jw.flush();
        }
    }

    /// Current size in bytes of the active recovery journal (for status bar details).
    pub fn journal_size(&self) -> Option<u64> {
        self.journal
            .as_ref()
            .filter(|j| j.error().is_none())
            .map(|j| j.size_bytes())
    }

    /// Take any pending background journal failure warning (`"WARNING: ..."`), stopping the
    /// failed writer so the session continues unjournaled.
    pub fn take_journal_warning(&mut self) -> Option<String> {
        let err = self.journal.as_ref()?.take_error()?;
        self.journal = None;
        Some(format!("WARNING: {err}"))
    }

    /// Inspect any pending background journal failure warning (`"WARNING: ..."`).
    pub fn journal_warning(&self) -> Option<String> {
        self.journal
            .as_ref()?
            .error()
            .map(|err| format!("WARNING: {err}"))
    }

    /// Shared atomic journal size in bytes for lock-free UI/handle reads.
    pub fn journal_size_atomic(&self) -> Option<Arc<std::sync::atomic::AtomicU64>> {
        self.journal
            .as_ref()
            .map(journal_writer::JournalWriter::size_bytes_atomic)
    }

    /// Non-blocking sender for in-progress tool state records (T2.581).
    pub fn tool_state_sender(&self) -> Option<journal_writer::ToolStateSender> {
        self.journal
            .as_ref()
            .and_then(journal_writer::JournalWriter::tool_state_sender)
    }

    pub fn persist_route_to_journal(&self) {
        // A pair route (`pair_route`) has no serialised form yet: it is not written to the
        // journal, so it is not resumed after a crash (the board itself is recovered as usual).
        #[derive(serde::Serialize)]
        enum RouteToolEnvelope {
            Route(ticad_route::session_state::RouteSessionState),
        }
        if let (Some(jw), Some(route), Ok(b)) = (&self.journal, &self.route, self.board()) {
            let state = route.persist(b);
            jw.send_tool_state_deferred(move || {
                let bytes = serde_json::to_vec(&RouteToolEnvelope::Route(state)).unwrap_or_default();
                ("route".to_owned(), bytes)
            });
        }
    }

    fn clear_tool_state_in_journal(&self) {
        if let Some(jw) = &self.journal {
            jw.clear_tool_state();
        }
    }

    pub(crate) fn discard_route(&mut self) {
        let single = self.route.take().is_some();
        if self.pair_route.take().is_some() || single {
            self.clear_tool_state_in_journal();
        }
    }

    /// Whether a route session is currently active on this engine (including one resumed from a
    /// recovery journal).
    pub fn has_active_route(&self) -> bool {
        self.route.is_some() || self.pair_route.is_some()
    }

    /// Number of fixed segments in the active route session, if any.
    pub fn active_route_segment_count(&self) -> Option<usize> {
        self.route.as_ref().map(|r| r.fixed_tracks().len())
    }

    /// Fixed segment endpoints and widths `(start, end, width_nm)` in the active route session.
    pub fn active_route_segments(
        &self,
    ) -> Vec<(ticad_model::Point, ticad_model::Point, ticad_model::Nm)> {
        self.route
            .as_ref()
            .map(|r| {
                r.fixed_tracks()
                    .iter()
                    .map(|t| match t.geom {
                        ticad_model::TrackGeom::Segment { a, b } => (a, b, t.width),
                        ticad_model::TrackGeom::Arc { start, end, .. } => (start, end, t.width),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn resume_route_from_recovery(&mut self, notes: &mut Vec<String>) {
        #[derive(serde::Deserialize)]
        enum RouteToolEnvelope {
            Route(ticad_route::session_state::RouteSessionState),
        }
        let Some(RecoveryStatus::Recovered {
            last_tool_state: Some((tool, steps)),
            ..
        }) = &self.recovery_status
        else {
            return;
        };
        if tool != "route" {
            return;
        }
        let Ok(RouteToolEnvelope::Route(route_state)) = serde_json::from_slice(steps) else {
            notes.push("Dropped unreadable route state from recovery journal; board restored".to_owned());
            return;
        };
        let Ok(snap) = self.snapshot() else {
            return;
        };
        match ticad_route::Route::resume(route_state, snap) {
            Ok(route) => {
                self.route = Some(route);
                notes.push("Resumed in-progress route session".to_owned());
            }
            Err(e) => {
                self.route = None;
                notes.push(format!("Dropped stale route state ({e}); board restored"));
            }
        }
    }

    /// Outcome of checking/replaying the recovery journal on the last `open` call.
    pub fn recovery_status(&self) -> Option<&RecoveryStatus> {
        self.recovery_status.as_ref()
    }

    /// Discard recovered changes: archive the active journal as a dated file beside the board
    /// (kept until the next clean save) and reopen the saved board from disk (REQ_UI_181).
    pub fn discard_recovered_changes(&mut self) -> R<String> {
        let path = self
            .board_path()
            .ok_or_else(|| EngineError("no board file path".into()))?;
        if let Some(jw) = self.journal.take() {
            jw.flush();
            drop(jw);
        }
        let archived = ticad_project::Journal::archive_discarded(
            &path,
            journal_writer::system_clock_ms(),
        )
        .map_err(|e| EngineError(format!("archive recovery journal: {e}")))?;
        self.recovery_status = None;
        let msg = self.open_with_recovery(&path, false)?;
        if let Some(dest) = archived {
            Ok(format!("Discarded recovered changes (journal kept at {}); {msg}", dest.display()))
        } else {
            Ok(format!("Discarded recovered changes; {msg}"))
        }
    }

    /// Compare the current (recovered) board against the saved board on disk (REQ_UI_181).
    pub fn compare_with_saved(&self) -> R<String> {
        let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
        let now_unrouted = self.connectivity()?.ratsnest.len();
        let s = self.s()?;
        Ok(Self::format_board_diff("saved board", s.orig_board(), &s.board, now_unrouted, &jobs))
    }

    /// Cleanly close the current board: if nothing is unsaved, remove the recovery journal.
    pub fn close_clean(&mut self) -> R<()> {
        let unsaved = self.session.as_ref().is_some_and(Session::unsaved);
        if let Some(jw) = self.journal.take() {
            if !unsaved {
                jw.clean_close().map_err(EngineError)?;
            } else {
                jw.flush();
            }
        }
        self.session = None;
        self.pipeline = None;
        self.group_scope.clear();
        self.clear_pending_eco();
        self.eco_undo_meta.clear();
        Ok(())
    }

    /// Make `s` the open board: its derived-data pipeline starts, and the per-board state is reset.
    fn install(&mut self, mut s: Session) -> R<()> {
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        // The online DRC stage runs after the index and connectivity stages, on the same workers.
        self.drc_shared = Arc::new(pipeline::drc::DrcShared::default());
        let stages = pipeline::engine_stages(
            self.drc_shared.clone(),
            self.zone_stage_hook.clone(),
            self.conn_stage_hook.clone(),
            // A footprint document is checked by the footprint checker, on request.
            self.online_drc && !s.path.as_deref().is_some_and(ticad_lib::fpdoc::is_footprint_file),
        );
        let p = Arc::new(ticad_core::pipeline::Pipeline::new(jobs, s.latest(), stages).map_err(|e| EngineError(e.0))?);
        // A read-only engine stays read-only: opening another board does not clear the flag.
        if self.session.as_ref().is_some_and(Session::read_only) {
            s.set_read_only();
        }
        s.set_pipeline(p.clone());
        // Generated objects that follow the routing are updated in the commit that moves it.
        s.set_follow_up(Arc::new(ticad_route::edit::teardrop_update::teardrop_updates));
        self.pipeline = Some(p);
        self.session = Some(s);
        self.scene = None;
        self.discard_route();
        self.sync_route_sizes();
        self.drc_baseline = None;
        {
            let b = &self.session.as_ref().unwrap().board;
            self.initial_rule_severities = b
                .rules
                .rule_severities
                .iter()
                .filter_map(|(k, v)| ticad_drc::config::parse_severity(v).map(|sev| (k.clone(), sev)))
                .collect();
            self.initial_custom_rule_severities = parse_custom_rule_severities(&b.custom_rules);
        }
        // A run routes the board that was open.
        self.abandon_route_run();
        // The group stack holds UUIDs of the board that was open; they mean nothing here.
        self.group_scope.clear();
        self.clear_pending_eco();
        self.eco_undo_meta.clear();
        Ok(())
    }

    /// A private engine on a copy of the open board, for a run that is not accepted yet (an agent
    /// run on a branch, T1.109). Its commits, undo included, touch only the copy and its own
    /// history; the board of this engine changes only through `Session::accept` of a branch that
    /// holds the copy's operations (see `Session::take_log`). Dispatch, settings, the DRC
    /// baseline and the job threads are shared with this engine.
    pub fn fork(&self) -> R<Engine> {
        self.fork_seed()?.engine()
    }

    /// The first half of [`Engine::fork`], the part that needs this engine. It is cheap enough for
    /// the commit thread ([`Session::working_copy_seed`]); [`ForkSeed::engine`] builds the fork
    /// and may run on any thread.
    pub fn fork_seed(&self) -> R<ForkSeed> {
        let copy = self.s()?.working_copy_seed();
        let mut e = Engine::new();
        e.undo_depth = self.undo_depth;
        e.auto_layers = self.auto_layers.clone();
        e.config_path = self.config_path.clone();
        e.dispatch = self.dispatch.clone();
        e.jobs = self.jobs.clone();
        e.online_drc = self.online_drc;
        Ok(ForkSeed {
            engine: e,
            copy,
            drc_baseline: self.drc_baseline.clone(),
            initial_rule_severities: self.initial_rule_severities.clone(),
            initial_custom_rule_severities: self.initial_custom_rule_severities.clone(),
        })
    }

    pub fn info(&self) -> R<String> {
        Ok(self.report(ticad_fab::report::ReportKind::Info, None)?.text())
    }

    /// Full design rules: board minimums, netclasses and any custom `.kicad_dru` rules.
    pub fn rules_text(&self) -> R<String> {
        let b = self.board()?;
        let r = &b.rules;
        let mut o = String::new();
        let _ = writeln!(o, "defaults: clearance {} track {} via {}/{}", mm(r.clearance), mm(r.track_width), mm(r.via_size), mm(r.via_drill));
        let _ = writeln!(
            o,
            "minimums: clearance {} track {} via {} through-hole {} annular ring {} hole clearance {} hole-to-hole {} copper-to-edge {}",
            mm(r.min_clearance),
            mm(r.min_track_width),
            mm(r.min_via_diameter),
            mm(r.min_through_hole),
            mm(r.min_annular_ring),
            mm(r.min_hole_clearance),
            mm(r.min_hole_to_hole),
            mm(r.min_copper_edge_clearance)
        );
        for c in r.netclasses() {
            let prio = c.priority.map_or("-".to_string(), |p| p.to_string());
            let _ = writeln!(
                o,
                "netclass {}: clearance {} track {} via {}/{} microvia {}/{} diffpair width {} gap {} via-gap {} priority {} patterns {:?}",
                c.name, opt_mm(c.clearance), opt_mm(c.track_width), opt_mm(c.via_diameter), opt_mm(c.via_drill), opt_mm(c.microvia_diameter), opt_mm(c.microvia_drill),
                opt_mm(c.diff_pair_width), opt_mm(c.diff_pair_gap), opt_mm(c.diff_pair_via_gap), prio, c.patterns
            );
        }
        let mut classes: Vec<(&String, &Vec<usize>)> = r.net_to_class().iter().collect();
        classes.sort();
        for (net, cis) in classes {
            let names: Vec<&str> = cis.iter().filter_map(|&ci| r.netclasses().get(ci)).map(|c| c.name.as_str()).collect();
            if !names.is_empty() {
                let _ = writeln!(o, "net {net} -> {}", names.join(", "));
            }
        }
        if let Some(dru) = self.s()?.path.as_ref().map(|p| p.with_extension("kicad_dru")).filter(|p| p.exists()) {
            let _ = writeln!(o, "\ncustom rules ({}):\n{}", dru.display(), std::fs::read_to_string(&dru).unwrap_or_default());
        }
        Ok(o)
    }

    /// Netlist: every net with its pads (REF.PAD), one net per line.
    pub fn netlist_text(&self) -> R<String> {
        let b = self.board()?;
        let mut pads: Vec<Vec<String>> = vec![Vec::new(); b.nets.len()];
        for f in &b.footprints {
            for p in &f.pads {
                if p.net.0 != 0 && (p.net.0 as usize) < pads.len() {
                    pads[p.net.0 as usize].push(format!("{}.{}", f.reference, p.number));
                }
            }
        }
        let mut o = String::new();
        for (i, name) in b.nets.iter().enumerate().skip(1) {
            let _ = writeln!(o, "{name}: {}", pads[i].join(" "));
        }
        Ok(o)
    }

    // ------------------------------------------------------------------ queries
    pub fn footprints(&self, filter: Option<&str>, limit: usize) -> R<String> {
        Ok(ticad_fab::report::footprints(self.board()?, filter, limit).text())
    }

    pub fn footprint(&self, reference: &str) -> R<String> {
        let b = self.board()?;
        let f = b.footprint(reference).ok_or_else(|| EngineError(format!("no footprint {reference}")))?;
        let mut o = format!("{} {} @{} r{} on {} {}\n", f.reference, f.value, f.pos, f.angle, f.layer, f.lib_id);
        for p in &f.pads {
            let _ = writeln!(
                o,
                "  {}.{} @{} {:?} {}x{} {} net={}",
                f.reference,
                p.number,
                p.pos,
                p.kind,
                mm(p.size.0),
                mm(p.size.1),
                p.layers.copper().iter().map(|l| l.name()).collect::<Vec<_>>().join("+"),
                b.net_name(p.net)
            );
        }
        Ok(o)
    }

    /// The connectivity of the newest revision, read from the pipeline (ARCH_CONN_001).
    pub fn connectivity(&self) -> R<Arc<ticad_conn::Connectivity>> {
        self.stage_part(pipeline::conn::KEY)
    }

    /// The item index (and its copper index) of the newest revision, read from the pipeline
    /// (ARCH_GEOM_002). Like `connectivity`, it never computes the index on this thread.
    pub fn item_index(&self) -> R<Arc<ticad_geom::ItemIndex>> {
        self.stage_part(pipeline::index::KEY)
    }

    /// Placement density and connection congestion grids of the newest revision, read from the
    /// pipeline (ARCH_PLACE_002).
    pub fn density_map(&self) -> R<Arc<place_auto::density::DensityMaps>> {
        self.stage_part(place_auto::density::STAGE_KEY)
    }

    /// Stage `key`'s result for the newest revision. The snapshot is read first, so a result that
    /// is already current costs nothing; otherwise the call waits for the stage, for at most
    /// `STAGE_WAIT`, and then reports the stall as an error.
    fn stage_part<T: std::any::Any + Send + Sync>(&self, key: &str) -> R<Arc<T>> {
        let s = self.s()?;
        let Some(p) = self.pipeline.as_ref() else {
            return self.stage_part_frozen(key, &s.snapshot());
        };
        let t0 = std::time::Instant::now();
        loop {
            if let Some(v) = pipeline::current::<T>(&s.snapshot(), key) {
                return Ok(v);
            }
            let left = STAGE_WAIT.checked_sub(t0.elapsed()).filter(|d| !d.is_zero()).ok_or_else(|| {
                EngineError(format!("pipeline stage '{key}' has no result for the current board after {}s: the pipeline is stalled", STAGE_WAIT.as_secs()))
            })?;
            if p.wait_stage(key, left) {
                // The stage is done for the newest commit, but the snapshot read above may be older:
                // give the publish a moment rather than spin.
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    /// Stage `key` of a frozen snapshot (a reader engine has no pipeline): the part the pipeline
    /// attached to it, or else the part worked out here from the snapshot's board. Only the
    /// index and connectivity stages can be worked out this way.
    fn stage_part_frozen<T: std::any::Any + Send + Sync>(&self, key: &str, snap: &ticad_core::Snapshot) -> R<Arc<T>> {
        if let Some(v) = pipeline::current::<T>(snap, key) {
            return Ok(v);
        }
        let made: Arc<dyn std::any::Any + Send + Sync> = if key == pipeline::index::KEY {
            let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
            Arc::new(install_carrying_uuids(&jobs, || ticad_geom::ItemIndex::build(&snap.board)))
        } else if key == pipeline::conn::KEY {
            let idx = self.stage_part_frozen::<ticad_geom::ItemIndex>(pipeline::index::KEY, snap)?;
            let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
            Arc::new(install_carrying_uuids(&jobs, || ticad_conn::compute(&snap.board, idx.copper())))
        } else {
            return err(format!("stage '{key}' is not available on a snapshot reader"));
        };
        made.downcast::<T>().map_err(|_| EngineError(format!("stage '{key}' has another type")))
    }

    /// A read-only engine over `snap`, for answering questions off the commit thread. It holds a
    /// copy of the board as of `snap`, no pipeline and no jobs, and starts no thread. Commands
    /// that change state must not be run on it.
    pub fn reader(snap: Option<&Arc<ticad_core::Snapshot>>, path: Option<std::path::PathBuf>, dispatch: Option<Arc<dyn command::Dispatch>>) -> Engine {
        let mut e = Engine::new();
        e.session = snap.map(|s| Session::from_snapshot(s, path));
        e.dispatch = dispatch;
        e
    }

    pub fn net(&self, name: &str) -> R<String> {
        let b = self.board()?;
        let id = b.net(name).ok_or_else(|| EngineError(format!("no net '{name}'")))?;
        let classes: Vec<&str> = ticad_model::netclass::classes_of_net(b, id).into_iter().map(|i| b.rules.netclasses()[i].name.as_str()).collect();
        let mut o = format!("net {name}: class {} clearance {} width {}\n", if classes.is_empty() { "Default".to_owned() } else { classes.join(", ") }, mm(b.net_clearance(id)), mm(b.net_track_width(id)));
        let pads: Vec<String> = b.footprints.iter().flat_map(|f| f.pads.iter().filter(|p| p.net == id).map(move |p| format!("{}.{}@{}", f.reference, p.number, p.pos))).collect();
        let _ = writeln!(o, "pads ({}): {}", pads.len(), pads.join(" "));
        let tracks = b.tracks.iter().filter(|t| t.net == id).count();
        let vias = b.vias.iter().filter(|v| v.net == id).count();
        let _ = writeln!(o, "tracks: {tracks}, vias: {vias}");
        let conn = self.connectivity()?;
        let rn: Vec<_> = conn.ratsnest.iter().filter(|e| e.net == id).collect();
        let _ = writeln!(o, "unrouted: {}", rn.len());
        for e in rn {
            let _ = writeln!(o, "  {} -> {} ({:.2} mm)", self.anchor_name(b, e.a_item, e.a), self.anchor_name(b, e.b_item, e.b), e.length / 1e6);
        }
        Ok(o)
    }

    fn anchor_name(&self, b: &Board, it: ItemRef, p: Point) -> String {
        ticad_fab::report::anchor_name(b, it, p)
    }

    pub fn unrouted(&self, limit: usize) -> R<String> {
        let conn = self.connectivity()?;
        Ok(ticad_fab::report::unrouted(self.board()?, &conn.ratsnest, limit).text())
    }

    /// Items touching a point (or within `radius` mm) on any or one layer.
    pub fn probe(&mut self, at: Point, layer: Option<LayerId>, radius: Nm) -> R<String> {
        let ix = self.item_index()?;
        let idx = ix.copper();
        let b = self.board()?;
        let pp = P::from(at);
        let probe = Prim::Cap { a: pp, b: pp, r: radius as f64 };
        let layers: Vec<LayerId> = match layer {
            Some(l) => vec![l],
            None => b.copper_stack(),
        };
        let mut o = String::new();
        let mut seen = std::collections::HashSet::new();
        for l in layers {
            for j in idx.query_items(l, &Rect::from_points(at, at).inflate(radius + 10)) {
                if idx.gap_prims_item(std::slice::from_ref(&probe), l, j, 10.0) <= 0.0 && seen.insert((j, l)) {
                    let _ = writeln!(o, "{} on {}", ticad_drc::describe(b, idx.items[j as usize].item), l);
                }
            }
            for f in idx.fills_containing(l, pp) {
                if seen.insert((f, l)) {
                    let _ = writeln!(o, "{} on {}", ticad_drc::describe(b, idx.items[f as usize].item), l);
                }
            }
        }
        for f in &b.footprints {
            let mut r = Rect::EMPTY;
            for g in f.graphics.iter().filter(|g| g.layer == LayerId::F_CRTYD || g.layer == LayerId::B_CRTYD) {
                r = r.union(&ticad_model::geom::graphic_bbox(g));
            }
            if !r.is_empty() && r.contains(at) {
                let _ = writeln!(o, "inside courtyard of {} ({})", f.reference, f.value);
            }
        }
        if o.is_empty() {
            o = format!("nothing at {at}\n");
        }
        Ok(o)
    }

    // ------------------------------------------------------------------ edits
    fn sync_route_sizes(&mut self) {
        if let Some(s) = &self.session {
            self.route_settings.predefined_sizes = s.board.sizes.clone();
        }
    }

    fn clear_never_moved_for_ops(&self, ops: &mut Vec<Op>) {
        if let Some(s) = &self.session {
            crate::place_auto::unplaced::clear_never_moved_for_placed_ops(&s.board, ops);
        }
    }

    pub fn apply(&mut self, ops: Vec<Op>) -> R<()> {
        self.apply_gated(ops, None)
    }

    /// [`Engine::apply`] for a change that comes from mechanical CAD, which may move and delete
    /// mechanically owned objects (REQ_LIB_152). Object locks still apply.
    pub fn apply_mechanical_exchange(&mut self, title: &str, ops: Vec<Op>) -> R<()> {
        self.apply_gated(ops, Some(title))
    }

    fn apply_gated(&mut self, mut ops: Vec<Op>, exchange: Option<&str>) -> R<()> {
        self.clear_never_moved_for_ops(&mut ops);
        let affected_splits = self.affected_split_planes(&ops);
        let affected_thiev = self.affected_thieving(&ops);
        if affected_splits.is_empty() && affected_thiev.is_empty() {
            commit(self.s_mut()?, ops, exchange).map_err(|e| EngineError(e.0))?;
            self.sync_route_sizes();
            return Ok(());
        }
        let mark = self.s_mut()?.begin_scope();
        if let Err(e) = commit(self.s_mut()?, ops, exchange) {
            self.s_mut()?.abort_scope(mark);
            return Err(EngineError(e.0));
        }
        if !affected_splits.is_empty() {
            self.regenerate_split_planes(&affected_splits);
        }
        if !affected_thiev.is_empty()
            && let Err(e) = self.regenerate_thieving(&affected_thiev)
        {
            self.s_mut()?.abort_scope(mark);
            return Err(e);
        }
        let scope_name = if let Some(title) = exchange {
            title
        } else if !affected_splits.is_empty() {
            "Regenerate split plane"
        } else {
            "Regenerate copper thieving"
        };
        self.s_mut()?.end_scope(scope_name);
        self.scene = None;
        self.invalidate_drc();
        self.sync_route_sizes();
        Ok(())
    }

    pub(crate) fn apply_ops_with_thieving_regen(&mut self, mut ops: Vec<Op>) -> R<()> {
        self.clear_never_moved_for_ops(&mut ops);
        let affected_thiev = self.affected_thieving(&ops);
        if affected_thiev.is_empty() {
            self.s_mut()?.apply(ops).map_err(|e| EngineError(e.0))?;
            return Ok(());
        }
        let has_zone_fills = ops.iter().any(|op| matches!(op, Op::SetZoneFills { .. }));
        let mark = self.s_mut()?.begin_scope();
        if let Err(e) = self.s_mut()?.apply(ops) {
            self.s_mut()?.abort_scope(mark);
            return Err(EngineError(e.0));
        }
        if let Err(e) = self.regenerate_thieving(&affected_thiev) {
            self.s_mut()?.abort_scope(mark);
            return Err(e);
        }
        if has_zone_fills {
            // Recompute zone fills after thieving under/around the zone has been regenerated,
            // so the new pour does not keep knock-out holes from removed thieving items.
            let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
            let refills = {
                let b = self.board()?;
                let thiev_members: std::collections::HashSet<&str> = b
                    .generated
                    .iter()
                    .filter(|g| ThievingParams::from_generated(g).is_some())
                    .flat_map(|g| g.members.iter().map(String::as_str))
                    .collect();
                let (fills, _) = install_carrying_uuids(&jobs, || {
                    fill_ops(b, &std::collections::BTreeSet::new(), false, true)
                });
                fills
                    .into_iter()
                    .filter(|op| !matches!(op, Op::SetZoneFills { uuid, .. } if thiev_members.contains(uuid.as_str())))
                    .collect::<Vec<_>>()
            };
            if !refills.is_empty() {
                if let Err(e) = self.s_mut()?.apply(refills) {
                    self.s_mut()?.abort_scope(mark);
                    return Err(EngineError(e.0));
                }
                if let Err(e) = self.regenerate_thieving(&affected_thiev) {
                    self.s_mut()?.abort_scope(mark);
                    return Err(e);
                }
            }
        }
        self.s_mut()?.end_scope("Update zone and regenerate thieving");
        Ok(())
    }

    /// Split a copper plane `layer` along graphic `lines` separated by `gap` nm, creating one
    /// filled positive copper zone per assigned net in a single undoable commit (T2.466).
    pub fn split_plane(
        &mut self,
        layer: &str,
        gap: Nm,
        lines: &[String],
        nets: &[String],
    ) -> R<String> {
        let lid = self.layer(layer)?;
        let (res, canonical_lines) = {
            let b = self.board()?;
            let mut canonical = Vec::with_capacity(lines.len());
            for sel in lines {
                let g = ticad_zone::split::resolve_graphic(b, sel).map_err(EngineError)?;
                canonical.push(g.uuid.clone());
            }
            let res = ticad_zone::split::split_plane(b, lid, gap, &canonical, nets)
                .map_err(EngineError)?;
            (res, canonical)
        };

        let zone_uuids: Vec<String> = res.zones.iter().map(|z| z.uuid.clone()).collect();
        let zone_count = res.zones.len();
        let params = SplitPlaneParams {
            layer: lid,
            gap,
            line_uuids: canonical_lines,
            nets: nets.to_vec(),
        };
        let gen_obj = params.to_generated(ticad_core::new_uuid(), zone_uuids);
        let mut ops: Vec<Op> = res.zones.into_iter().map(|z| Op::Add(Item::Zone(z))).collect();
        ops.push(Op::Add(Item::Generated(gen_obj)));
        let (all_ops, fill_msg) = self.with_zone_fills(ops, true)?;
        self.s_mut()?
            .apply_named("Split plane", all_ops)
            .map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.invalidate_drc();
        self.sync_route_sizes();

        let mut msg = format!(
            "split plane {lid} into {zone_count} zone(s) (gap {}); {fill_msg}",
            fmt_mm(gap)
        );
        if !res.unassigned_centroids.is_empty() {
            let pts: Vec<String> = res
                .unassigned_centroids
                .iter()
                .map(|p| format!("({:.2}, {:.2}) mm", p.x as f64 / 1e6, p.y as f64 / 1e6))
                .collect();
            let _ = write!(
                msg,
                "; {} region(s) had no net assigned and were not filled: {}",
                res.unassigned_centroids.len(),
                pts.join(", ")
            );
        }
        Ok(msg)
    }

    fn affected_split_planes(&self, ops: &[Op]) -> Vec<String> {
        let Ok(b) = self.board() else {
            return Vec::new();
        };
        if b.generated.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for g in &b.generated {
            let Some(params) = SplitPlaneParams::from_generated(g) else {
                continue;
            };
            let live = g
                .members
                .iter()
                .any(|u| b.zones.iter().any(|z| z.uuid == *u));
            if !live {
                continue;
            }
            let line_set: std::collections::HashSet<&str> =
                params.line_uuids.iter().map(String::as_str).collect();
            if ops.iter().any(|op| op_touches_split_line(op, &line_set, b)) {
                out.push(g.uuid.clone());
            }
        }
        out
    }

    fn regenerate_split_planes(&mut self, gen_uuids: &[String]) {
        for gen_uuid in gen_uuids {
            let prepared = {
                let Ok(b) = self.board() else {
                    continue;
                };
                let Some(g) = b.generated.iter().find(|g| g.uuid == *gen_uuid) else {
                    continue;
                };
                let Some(params) = SplitPlaneParams::from_generated(g) else {
                    continue;
                };
                let Ok(res) = ticad_zone::split::split_plane(
                    b,
                    params.layer,
                    params.gap,
                    &params.line_uuids,
                    &params.nets,
                ) else {
                    // Regeneration is impossible right now (e.g. split line deleted or Edge.Cuts
                    // outline open); keep the generated object stale so the user's edit succeeds.
                    continue;
                };
                let new_uuids: Vec<String> = res.zones.iter().map(|z| z.uuid.clone()).collect();
                let mut ops: Vec<Op> = g
                    .members
                    .iter()
                    .filter(|u| b.zones.iter().any(|z| z.uuid == **u))
                    .map(|u| Op::Remove(ticad_core::ops::ItemRef::new(ItemKind::Zone, u.clone())))
                    .collect();
                ops.extend(res.zones.into_iter().map(|z| Op::Add(Item::Zone(z))));
                let mut updated = g.clone();
                updated.members = new_uuids;
                ops.push(Op::Replace(Item::Generated(updated)));
                ops
            };
            let Ok((all_ops, _)) = self.with_zone_fills(prepared, true) else {
                continue;
            };
            if let Ok(s) = self.s_mut() {
                let _ = s.apply(all_ops);
            }
        }
    }
}

const SPLIT_PLANE_KIND: &str = "split_plane";

struct SplitPlaneParams {
    layer: LayerId,
    gap: Nm,
    line_uuids: Vec<String>,
    nets: Vec<String>,
}

impl SplitPlaneParams {
    fn to_generated(&self, uuid: String, members: Vec<String>) -> ticad_model::group::Generated {
        let mut lines_node = vec![ticad_sexpr::Sexpr::atom("lines")];
        lines_node.extend(self.line_uuids.iter().map(ticad_sexpr::Sexpr::string));
        let mut nets_node = vec![ticad_sexpr::Sexpr::atom("nets")];
        nets_node.extend(self.nets.iter().map(ticad_sexpr::Sexpr::string));
        ticad_model::group::Generated {
            uuid,
            kind: SPLIT_PLANE_KIND.to_owned(),
            name: format!("split_plane:{}", self.layer.name()),
            params: vec![
                ticad_sexpr::Sexpr::List(vec![
                    ticad_sexpr::Sexpr::atom("layer"),
                    ticad_sexpr::Sexpr::string(self.layer.name()),
                ]),
                ticad_sexpr::Sexpr::List(vec![
                    ticad_sexpr::Sexpr::atom("gap"),
                    ticad_sexpr::Sexpr::atom(self.gap.to_string()),
                ]),
                ticad_sexpr::Sexpr::List(lines_node),
                ticad_sexpr::Sexpr::List(nets_node),
            ],
            members,
        }
    }

    fn from_generated(g: &ticad_model::group::Generated) -> Option<SplitPlaneParams> {
        if g.kind != SPLIT_PLANE_KIND {
            return None;
        }
        let param = |head: &str| g.params.iter().find(|p| p.is(head));
        let layer_name = param("layer")?.arg(0)?.as_str()?;
        let layer = LayerId::from_name(layer_name)?;
        let gap = param("gap")?.arg(0)?.as_str()?.parse::<Nm>().ok()?;
        let line_uuids = param("lines")?
            .args()
            .iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect();
        let nets = param("nets")?
            .args()
            .iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect();
        Some(SplitPlaneParams {
            layer,
            gap,
            line_uuids,
            nets,
        })
    }
}

fn op_touches_split_line(
    op: &Op,
    line_uuids: &std::collections::HashSet<&str>,
    board: &Board,
) -> bool {
    match op {
        Op::Replace(Item::Graphic(g)) => {
            line_uuids.contains(g.uuid.as_str()) || g.layer == LayerId::EDGE_CUTS
        }
        Op::Add(Item::Graphic(g)) | Op::Insert { item: Item::Graphic(g), .. } => {
            g.layer == LayerId::EDGE_CUTS
        }
        Op::Remove(r) if r.kind == ItemKind::Graphic => {
            line_uuids.contains(r.uuid.as_str())
                || board
                    .graphics
                    .iter()
                    .any(|g| g.uuid == r.uuid && g.layer == LayerId::EDGE_CUTS)
        }
        Op::Group(inner) => inner
            .iter()
            .any(|o| op_touches_split_line(o, line_uuids, board)),
        _ => false,
    }
}

const THIEVING_KIND: &str = "thieving";

struct ThievingParams {
    area: Vec<Vec<Point>>,
    layer: LayerId,
    shape: ticad_zone::pattern::ThievingShape,
    size: Nm,
    pitch: Nm,
    clearance: Nm,
}

impl ThievingParams {
    fn to_generated(&self, uuid: String, members: Vec<String>) -> ticad_model::group::Generated {
        use ticad_sexpr::Sexpr;
        let mut params = vec![
            Sexpr::List(vec![Sexpr::atom("layer"), Sexpr::string(self.layer.name())]),
            Sexpr::List(vec![Sexpr::atom("pattern"), Sexpr::atom(self.shape.name())]),
            Sexpr::List(vec![Sexpr::atom("size"), Sexpr::atom(self.size.to_string())]),
            Sexpr::List(vec![Sexpr::atom("pitch"), Sexpr::atom(self.pitch.to_string())]),
            Sexpr::List(vec![Sexpr::atom("clearance"), Sexpr::atom(self.clearance.to_string())]),
        ];
        for ring in &self.area {
            let mut pts = vec![Sexpr::atom("area")];
            for p in ring {
                pts.push(Sexpr::List(vec![
                    Sexpr::atom("xy"),
                    Sexpr::atom(p.x.to_string()),
                    Sexpr::atom(p.y.to_string()),
                ]));
            }
            params.push(Sexpr::List(pts));
        }
        ticad_model::group::Generated {
            uuid,
            kind: THIEVING_KIND.to_owned(),
            name: format!("thieving:{}:{}", self.layer.name(), self.shape.name()),
            params,
            members,
        }
    }

    fn from_generated(g: &ticad_model::group::Generated) -> Option<ThievingParams> {
        if g.kind != THIEVING_KIND {
            return None;
        }
        let param = |head: &str| g.params.iter().find(|p| p.is(head));
        let layer = LayerId::from_name(param("layer")?.arg(0)?.as_str()?)?;
        let shape = ticad_zone::pattern::ThievingShape::from_name(param("pattern")?.arg(0)?.as_str()?)?;
        let size = param("size")?.arg(0)?.as_str()?.parse::<Nm>().ok()?;
        let pitch = param("pitch")?.arg(0)?.as_str()?.parse::<Nm>().ok()?;
        let clearance = param("clearance")?.arg(0)?.as_str()?.parse::<Nm>().ok()?;
        let mut area = Vec::new();
        for node in g.params.iter().filter(|p| p.is("area")) {
            let mut ring = Vec::new();
            for pt in node.args() {
                let x = pt.arg(0)?.as_str()?.parse::<Nm>().ok()?;
                let y = pt.arg(1)?.as_str()?.parse::<Nm>().ok()?;
                ring.push(Point::new(x, y));
            }
            if ring.len() >= 3 {
                area.push(ring);
            }
        }
        Some(ThievingParams {
            area,
            layer,
            shape,
            size,
            pitch,
            clearance,
        })
    }
}

fn parse_thieving_area(b: &Board, spec: &str) -> Result<Vec<Vec<Point>>, EngineError> {
    let s = spec.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("board") || s.eq_ignore_ascii_case("outline") {
        return Ok(Vec::new());
    }
    let nums4: Option<Vec<f64>> = s.split(',').map(|x| x.trim().parse().ok()).collect();
    if let Some(v) = nums4
        && v.len() == 4
    {
        let (x0, x1) = (mm_f64(v[0].min(v[2])), mm_f64(v[0].max(v[2])));
        let (y0, y1) = (mm_f64(v[1].min(v[3])), mm_f64(v[1].max(v[3])));
        return Ok(vec![vec![
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x0, y1),
        ]]);
    }
    let pairs: Option<Vec<(f64, f64)>> = s
        .split(|c: char| c.is_whitespace() || c == ';')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let (a, b) = w.split_once(',')?;
            Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
        })
        .collect();
    if let Some(pts) = pairs {
        if pts.len() == 2 {
            let (x0, x1) = (mm_f64(pts[0].0.min(pts[1].0)), mm_f64(pts[0].0.max(pts[1].0)));
            let (y0, y1) = (mm_f64(pts[0].1.min(pts[1].1)), mm_f64(pts[0].1.max(pts[1].1)));
            return Ok(vec![vec![
                Point::new(x0, y0),
                Point::new(x1, y0),
                Point::new(x1, y1),
                Point::new(x0, y1),
            ]]);
        }
        if pts.len() >= 3 {
            return Ok(vec![pts.into_iter().map(|(x, y)| Point::mm(x, y)).collect()]);
        }
    }
    if let Some(z) = b.zones.iter().find(|z| {
        (!z.name.is_empty() && z.name.eq_ignore_ascii_case(s)) || z.uuid.starts_with(s)
    }) {
        return Ok(z.outline.clone());
    }
    Err(EngineError(format!(
        "invalid thieving area '{spec}': use 'board', 'x0,y0,x1,y1', polygon points, or a zone name/uuid"
    )))
}

fn op_touches_copper_layer(op: &Op, layer: LayerId, ignore: &std::collections::HashSet<&str>, board: &Board) -> bool {
    match op {
        Op::Add(item) | Op::Insert { item, .. } => match item {
            Item::Track(t) => t.layer == layer && !ignore.contains(t.uuid.as_str()),
            Item::Via(v) => !ignore.contains(v.uuid.as_str()),
            Item::Zone(z) => z.layers.contains(layer) && !ignore.contains(z.uuid.as_str()),
            Item::Footprint(_) => true,
            Item::Graphic(g) => g.layer == layer || g.layer == LayerId::EDGE_CUTS,
            _ => false,
        },
        Op::Replace(item) => match item {
            Item::Track(t) => {
                !ignore.contains(t.uuid.as_str())
                    && (t.layer == layer
                        || board.tracks.iter().any(|old| old.uuid == t.uuid && old.layer == layer))
            }
            Item::Via(v) => !ignore.contains(v.uuid.as_str()),
            Item::Zone(z) => {
                !ignore.contains(z.uuid.as_str())
                    && (z.layers.contains(layer)
                        || board.zones.iter().any(|old| old.uuid == z.uuid && old.layers.contains(layer)))
            }
            Item::Footprint(_) => true,
            Item::Graphic(g) => {
                g.layer == layer
                    || g.layer == LayerId::EDGE_CUTS
                    || board
                        .graphics
                        .iter()
                        .any(|old| old.uuid == g.uuid && (old.layer == layer || old.layer == LayerId::EDGE_CUTS))
            }
            _ => false,
        },
        Op::AddTrack(t) => t.layer == layer && !ignore.contains(t.uuid.as_str()),
        Op::RemoveTrack { uuid } => {
            !ignore.contains(uuid.as_str())
                && board.tracks.iter().any(|t| t.uuid == *uuid && t.layer == layer)
        }
        Op::AddVia(v) => !ignore.contains(v.uuid.as_str()),
        Op::RemoveVia { uuid } => !ignore.contains(uuid.as_str()),
        Op::PlaceFootprint { .. } | Op::FlipFootprint { .. } | Op::AddPad { .. } => true,
        Op::Remove(r) => {
            if ignore.contains(r.uuid.as_str()) {
                return false;
            }
            match r.kind {
                ItemKind::Track => board.tracks.iter().any(|t| t.uuid == r.uuid && t.layer == layer),
                ItemKind::Zone => board.zones.iter().any(|z| z.uuid == r.uuid && z.layers.contains(layer)),
                ItemKind::Via | ItemKind::Footprint => true,
                ItemKind::Graphic => board.graphics.iter().any(|g| g.uuid == r.uuid && (g.layer == layer || g.layer == LayerId::EDGE_CUTS)),
                _ => false,
            }
        }
        Op::Group(inner) => inner.iter().any(|o| op_touches_copper_layer(o, layer, ignore, board)),
        _ => false,
    }
}

impl Engine {
    /// Generate a non-functional copper thieving pattern (`dots`, `squares`, or `lines`) in
    /// the empty parts of `area_spec` on `layer`, clear of other copper and the board edge,
    /// stored as a [`Generated`] object that regenerates when copper under it changes (T2.467).
    pub fn add_thieving(
        &mut self,
        area_spec: &str,
        layer: &str,
        pattern: &str,
        size: Nm,
        pitch: Nm,
        clearance: Nm,
    ) -> R<String> {
        let lid = self.layer(layer)?;
        let shape = ticad_zone::pattern::ThievingShape::from_name(pattern).ok_or_else(|| {
            EngineError(format!("unknown thieving pattern '{pattern}': use dots, squares, or lines"))
        })?;
        let (out, area) = {
            let b = self.board()?;
            let area = parse_thieving_area(b, area_spec)?;
            let out = ticad_zone::pattern::generate_thieving(
                b,
                &area,
                lid,
                shape,
                size,
                pitch,
                clearance,
                &std::collections::HashSet::new(),
            )
            .map_err(EngineError)?;
            (out, area)
        };
        let mut members: Vec<String> = out.zones.iter().map(|z| z.uuid.clone()).collect();
        members.extend(out.tracks.iter().map(|t| t.uuid.clone()));
        let count = members.len();
        let params = ThievingParams {
            area,
            layer: lid,
            shape,
            size,
            pitch,
            clearance,
        };
        let gen_obj = params.to_generated(ticad_core::new_uuid(), members);
        let mut ops: Vec<Op> = out.zones.into_iter().map(|z| Op::Add(Item::Zone(z))).collect();
        ops.extend(out.tracks.into_iter().map(|t| Op::Add(Item::Track(t))));
        ops.push(Op::Add(Item::Generated(gen_obj)));
        self.s_mut()?
            .apply_named("Add copper thieving", ops)
            .map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.invalidate_drc();
        Ok(format!(
            "added {} thieving on {} ({count} item(s), size {}, pitch {}, clearance {}). One undo step.",
            shape.name(),
            lid.name(),
            fmt_mm(size),
            fmt_mm(pitch),
            fmt_mm(clearance)
        ))
    }

    fn affected_thieving(&self, ops: &[Op]) -> Vec<String> {
        let Ok(b) = self.board() else {
            return Vec::new();
        };
        if b.generated.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for g in &b.generated {
            let Some(params) = ThievingParams::from_generated(g) else {
                continue;
            };
            let ignore: std::collections::HashSet<&str> = g.members.iter().map(String::as_str).collect();
            let being_removed = ops.iter().any(|op| {
                matches!(op, Op::Remove(r) if r.kind == ItemKind::Generated && r.uuid == g.uuid)
            });
            if being_removed {
                continue;
            }
            if ops.iter().any(|op| op_touches_copper_layer(op, params.layer, &ignore, b)) {
                out.push(g.uuid.clone());
            }
        }
        out
    }

    fn regenerate_thieving(&mut self, gen_uuids: &[String]) -> R<()> {
        for gen_uuid in gen_uuids {
            let ops = {
                let b = self.board()?;
                let Some(g) = b.generated.iter().find(|g| g.uuid == *gen_uuid) else {
                    continue;
                };
                let Some(params) = ThievingParams::from_generated(g) else {
                    continue;
                };
                let ignore: std::collections::HashSet<&str> = g.members.iter().map(String::as_str).collect();
                let Ok(out) = ticad_zone::pattern::generate_thieving(
                    b,
                    &params.area,
                    params.layer,
                    params.shape,
                    params.size,
                    params.pitch,
                    params.clearance,
                    &ignore,
                ) else {
                    continue;
                };
                let mut new_members: Vec<String> = out.zones.iter().map(|z| z.uuid.clone()).collect();
                new_members.extend(out.tracks.iter().map(|t| t.uuid.clone()));
                let mut ops = Vec::new();
                for u in &g.members {
                    if b.zones.iter().any(|z| z.uuid == *u) {
                        ops.push(Op::Remove(ticad_core::ops::ItemRef::new(ItemKind::Zone, u.clone())));
                    } else if b.tracks.iter().any(|t| t.uuid == *u) {
                        ops.push(Op::Remove(ticad_core::ops::ItemRef::new(ItemKind::Track, u.clone())));
                    }
                }
                ops.extend(out.zones.into_iter().map(|z| Op::Add(Item::Zone(z))));
                ops.extend(out.tracks.into_iter().map(|t| Op::Add(Item::Track(t))));
                let mut updated = g.clone();
                updated.members = new_members;
                ops.push(Op::Replace(Item::Generated(updated)));
                ops
            };
            self.s_mut()?.apply(ops).map_err(|e| EngineError(e.0))?;
        }
        Ok(())
    }
}

impl Engine {

    /// Apply operations with an explicit lock override (for authorized system commands such as
    /// netlist updates).
    pub fn apply_with_lock_override(&mut self, mut ops: Vec<Op>) -> R<()> {
        self.clear_never_moved_for_ops(&mut ops);
        self.s_mut()?.apply_with_lock_override(ops).map_err(|e| EngineError(e.0))?;
        self.sync_route_sizes();
        Ok(())
    }

    pub fn place(&mut self, reference: &str, x: Option<f64>, y: Option<f64>, rot: Option<f64>) -> R<String> {
        let b = self.board()?;
        let f = b.footprint(reference).ok_or_else(|| EngineError(format!("no footprint {reference}")))?;
        let pos = Point::new(x.map_or(f.pos.x, mm_f64), y.map_or(f.pos.y, mm_f64));
        let angle = rot.unwrap_or(f.angle);
        let op = place_region::region_place_op(b, reference, pos, angle)?;
        self.apply(vec![op])?;
        // Report courtyard overlaps as a heads-up.
        let b = self.board()?;
        let me = b.footprint(reference).unwrap();
        let shape = courtyard_shape(me, Trial::NONE);
        let mr = shape.rect;
        let neighbours = || b.footprints.iter().filter(|o| o.reference != reference && o.layer == me.layer);
        let mine = b.footprints.iter().position(|f| f.uuid == me.uuid).expect("footprint is on the board");
        let overlaps: Vec<&str> = b
            .footprints
            .iter()
            .enumerate()
            .filter(|(i, o)| {
                o.reference != reference
                    && o.layer == me.layer
                    && shapes_overlap(&shape, &courtyard_shape(o, Trial::NONE))
                    && !alternates(b, mine, *i)
            })
            .map(|(_, o)| o.reference.as_str())
            .collect();
        // An open outline is not checked: name it, with the neighbours whose box it may touch.
        let mut open: Vec<&str> = Vec::new();
        if courtyard_is_open(me) {
            open.push(reference);
        }
        open.extend(neighbours().filter(|o| courtyard_is_open(o) && !mr.is_empty() && mr.intersects(&courtyard(o))).map(|o| o.reference.as_str()));
        let mut s = format!("placed {reference} @{} r{}", me.pos, me.angle);
        if !overlaps.is_empty() {
            let _ = write!(s, " (courtyard overlaps: {})", overlaps.join(", "));
        }
        if !open.is_empty() {
            let _ = write!(s, " (courtyard open: {})", open.join(", "));
        }
        Ok(s)
    }

    /// Place a component on an internal copper layer inside a cavity of sufficient height with
    /// `up` or `down` orientation (REQ_BRD_046).
    pub fn embed_component(&mut self, target: &str, layer: &str, orientation: &str) -> R<String> {
        place_region::embed_component(self, target, layer, orientation)
    }

    /// Placement quality: airwire length (pad-to-pad minimum spanning tree per net, ignoring
    /// tracks), remaining unrouted ratsnest, courtyard overlaps and the footprints that carry
    /// the most airwire. Nets joined by a zone (planes) are left out of the airwire total.
    pub fn placement_score(&self, top: usize) -> R<String> {
        let b = self.board()?;
        let (total, per_fp, nets, planes) = airwires(b);
        let conn = self.connectivity()?;
        let unrouted: f64 = conn.ratsnest.iter().map(|e| e.a.dist(e.b) / 1e6).sum::<f64>().abs();
        let overlaps = courtyard_overlaps(b);
        let mut o = format!(
            "placement: airwire {total:.1} mm over {nets} nets ({planes} plane nets excluded) | unrouted ratsnest {unrouted:.1} mm | courtyard overlaps {}",
            overlaps.len()
        );
        if !overlaps.is_empty() {
            let list: Vec<String> = overlaps.iter().take(12).map(|(a, c)| format!("{a}/{c}")).collect();
            let _ = write!(o, " ({})", list.join(", "));
        }
        let open = courtyard_open_refs(b);
        if !open.is_empty() {
            let _ = write!(o, " | open courtyard: {}", open.join(", "));
        }
        let missing = courtyard_missing_refs(b);
        if !missing.is_empty() {
            let shown: Vec<&str> = missing.iter().take(12).copied().collect();
            let _ = write!(o, " | no courtyard: {} ({})", missing.len(), shown.join(", "));
        }
        o.push('\n');
        let mut v: Vec<(&String, &f64)> = per_fp.iter().collect();
        v.sort_by(|a, c| c.1.total_cmp(a.1));
        let heavy: Vec<String> = v.iter().take(top).map(|(r, l)| format!("{r} {l:.1}")).collect();
        let _ = writeln!(o, "most airwire (mm): {}", heavy.join(", "));
        Ok(o)
    }

    /// Delete the tracks and vias under a point. Without a layer, refuses when they belong to
    /// different layers or nets (it would cut unrelated copper): name the layer, or use
    /// [`Engine::delete_all_at`].
    pub fn delete_track_at(&mut self, at: Point, layer: Option<LayerId>) -> R<String> {
        if layer.is_none() {
            let b = self.board()?;
            let pp = P::from(at);
            let mut groups: Vec<String> = Vec::new();
            for t in &b.tracks {
                let (a, e) = t.endpoints();
                if ticad_geom::prim::pt_seg(pp, a.into(), e.into()) <= t.width as f64 / 2.0 {
                    let g = format!("{} [{}]", t.layer, b.net_name(t.net));
                    if !groups.contains(&g) {
                        groups.push(g);
                    }
                }
            }
            if groups.len() > 1 {
                return err(format!(
                    "tracks on more than one layer or net at {at}: {}. Say which: del X,Y LAYER (or del X,Y all)",
                    groups.join(", ")
                ));
            }
        }
        self.delete_at_inner(at, layer)
    }

    /// Delete every track and via under a point, on all layers.
    pub fn delete_all_at(&mut self, at: Point) -> R<String> {
        self.delete_at_inner(at, None)
    }

    fn delete_at_inner(&mut self, at: Point, layer: Option<LayerId>) -> R<String> {
        fn scoped_unit_of(b: &Board, scope: &[String], uuid: &str) -> String {
            if let Some(inner) = scope.last() {
                let mut cur = uuid.to_owned();
                while let Some(pi) = b.group_of_uuid(&cur) {
                    let p_uuid = &b.groups[pi].uuid;
                    if p_uuid == inner {
                        return cur;
                    }
                    cur = p_uuid.clone();
                }
            }
            let mut cur = uuid.to_owned();
            while let Some(pi) = b.group_of_uuid(&cur) {
                cur = b.groups[pi].uuid.clone();
            }
            cur
        }

        fn is_via_structure_group(b: &Board, g: &ticad_model::group::Group) -> bool {
            g.name.rsplit_once('_').is_some_and(|(prefix, suffix)| {
                !suffix.is_empty()
                    && suffix.bytes().all(|c| c.is_ascii_digit())
                    && b.via_structures.get(prefix).is_some()
            })
        }

        let snap = self.snapshot()?;
        let b = &snap.board;
        let pp = P::from(at);
        let mut hit_uuids = Vec::new();
        for t in &b.tracks {
            if layer.is_some_and(|l| l != t.layer) {
                continue;
            }
            let (a, e) = t.endpoints();
            if ticad_geom::prim::pt_seg(pp, a.into(), e.into()) <= t.width as f64 / 2.0 {
                hit_uuids.push(t.uuid.clone());
            }
        }
        for v in &b.vias {
            if v.pos.dist(at) <= v.size as f64 / 2.0 {
                hit_uuids.push(v.uuid.clone());
            }
        }
        if hit_uuids.is_empty() {
            return err(format!("no track/via at {at}"));
        }

        // Expand only placed via-structure groups (honouring `group_scope` via `scoped_unit_of`),
        // so plain user groups, stitching/thieving groups, and entered groups only delete the hit item.
        let mut seen = std::collections::HashSet::new();
        let mut routing_uuids = Vec::new();
        let mut leaf_ops = Vec::new();
        let mut leaf_what = Vec::new();
        let mut group_ops = Vec::new();
        let mut group_what = Vec::new();
        let push_leaf = |uuid: String,
                         routing_uuids: &mut Vec<String>,
                         leaf_ops: &mut Vec<Op>,
                         leaf_what: &mut Vec<String>,
                         seen: &mut std::collections::HashSet<String>| {
            if !seen.insert(uuid.clone()) {
                return;
            }
            if let Some(i) = b.vias.by_uuid(&uuid) {
                if let Some(v) = b.vias.get(i) {
                    leaf_what.push(format!("via [{}]", b.net_name(v.net)));
                }
                routing_uuids.push(uuid);
            } else if let Some(i) = b.tracks.by_uuid(&uuid) {
                if let Some(t) = b.tracks.get(i) {
                    leaf_what.push(format!("track {} [{}]", t.layer, b.net_name(t.net)));
                }
                routing_uuids.push(uuid);
            } else if let Some(i) = b.zones.by_uuid(&uuid) {
                if let Some(z) = b.zones.get(i) {
                    leaf_what.push(format!("zone [{}]", b.net_name(z.net)));
                }
                leaf_ops.push(Op::Remove(ticad_core::ops::ItemRef::new(ItemKind::Zone, uuid)));
            } else if let Some(kind) = ItemKind::ALL.iter().copied().find(|&k| {
                k != ItemKind::Group
                    && ticad_core::ops::find_item(b, &ticad_core::ops::ItemRef::new(k, uuid.clone())).is_some()
            }) {
                leaf_what.push(format!("{kind:?}").to_lowercase());
                leaf_ops.push(Op::Remove(ticad_core::ops::ItemRef::new(kind, uuid)));
            }
        };
        let push_group = |uuid: String,
                          group_ops: &mut Vec<Op>,
                          group_what: &mut Vec<String>,
                          seen: &mut std::collections::HashSet<String>| {
            if !seen.insert(uuid.clone()) {
                return;
            }
            let label = b
                .group_index_of_uuid(&uuid)
                .map(|i| format!("group {}", b.groups[i].name))
                .unwrap_or_else(|| "group".to_owned());
            group_what.push(label);
            group_ops.push(Op::Remove(ticad_core::ops::ItemRef::new(ItemKind::Group, uuid)));
        };

        for u in hit_uuids {
            let unit = scoped_unit_of(b, &self.group_scope, &u);
            if let Some(gi) = b.group_index_of_uuid(&unit)
                && is_via_structure_group(b, &b.groups[gi])
            {
                let root_uuid = b.groups[gi].uuid.clone();
                for m in b.members_deep(gi) {
                    if b.group_index_of_uuid(&m).is_some() {
                        push_group(m, &mut group_ops, &mut group_what, &mut seen);
                    } else {
                        push_leaf(m, &mut routing_uuids, &mut leaf_ops, &mut leaf_what, &mut seen);
                    }
                }
                push_group(root_uuid, &mut group_ops, &mut group_what, &mut seen);
            } else {
                push_leaf(u, &mut routing_uuids, &mut leaf_ops, &mut leaf_what, &mut seen);
            }
        }

        let mut ops = ticad_route::edit::unroute::unroute_including_locked(
            &snap,
            &ticad_route::edit::unroute::UnrouteScope::Segments(routing_uuids),
        );
        ops.extend(leaf_ops);
        ops.extend(group_ops);
        let mut what = leaf_what;
        what.extend(group_what);
        let n = ops.len();
        self.apply(ops)?;
        Ok(format!("deleted {n} item(s) at {at}: {}", what.join(", ")))
    }

    /// Remove all tracks and vias of a net (rip-up).
    pub fn rip_net(&mut self, net: &str) -> R<String> {
        let snap = self.snapshot()?;
        let id = snap.board.net(net).ok_or_else(|| EngineError(format!("no net '{net}'")))?;
        let ops = ticad_route::edit::unroute::unroute_including_locked(
            &snap,
            &ticad_route::edit::unroute::UnrouteScope::Net(id),
        );
        let n = ops.len();
        self.apply(ops)?;
        Ok(format!("ripped up {n} items of {net}"))
    }

    /// Copper use per layer (track length and count, zone fills), or per net on one layer.
    pub fn layer_report(&self, layer: Option<LayerId>) -> R<String> {
        let b = self.board()?;
        let len = |t: &Track| {
            let (a, e) = t.endpoints();
            match t.geom {
                TrackGeom::Segment { .. } => a.dist(e),
                TrackGeom::Arc { mid, .. } => a.dist(mid) + mid.dist(e),
            }
        };
        let mut o = String::new();
        match layer {
            None => {
                let _ = writeln!(o, "copper use per layer (tracks; vias {} in total):", b.vias.len());
                for l in b.copper_stack() {
                    let ts: Vec<&Track> = b.tracks.iter().filter(|t| t.layer == l).collect();
                    let total: f64 = ts.iter().map(|t| len(t)).sum();
                    let mut nets: Vec<NetId> = ts.iter().map(|t| t.net).collect();
                    nets.sort();
                    nets.dedup();
                    let kind = b.layers.iter().find(|d| d.id == l).map(|d| d.kind.as_str()).unwrap_or("signal");
                    let zones: Vec<String> = b.zones.iter().filter(|z| z.keepout.is_none() && z.layers.contains(l)).map(|z| b.net_name(z.net).to_owned()).collect();
                    let _ = writeln!(
                        o,
                        "  {:<7} {:<6} {:>9.1} mm in {:>4} tracks, {:>3} nets{}",
                        l.name(),
                        kind,
                        total / 1e6,
                        ts.len(),
                        nets.len(),
                        if zones.is_empty() { String::new() } else { format!(" | zones: {}", zones.join(", ")) }
                    );
                }
            }
            Some(l) => {
                let mut per: std::collections::BTreeMap<String, (f64, usize)> = Default::default();
                for t in b.tracks.iter().filter(|t| t.layer == l) {
                    let e = per.entry(b.net_name(t.net).to_owned()).or_default();
                    e.0 += len(t);
                    e.1 += 1;
                }
                let mut v: Vec<_> = per.into_iter().collect();
                v.sort_by(|a, c| c.1 .0.total_cmp(&a.1 .0));
                let _ = writeln!(o, "{l}: {} net(s) with tracks", v.len());
                for (n, (mm_, k)) in v {
                    let _ = writeln!(o, "  {n:<28} {:>8.1} mm  {k} tracks", mm_ / 1e6);
                }
            }
        }
        Ok(o)
    }

    /// The project config and where it came from (None = defaults).
    pub fn project_config(&self) -> R<(ticad_fab::outputs::Config, Option<std::path::PathBuf>)> {
        let path = match &self.config_path {
            Some(p) => Some(p.clone()),
            None => self.s().ok().and_then(|s| s.path.as_deref().and_then(ticad_fab::outputs::project_config_path)),
        };
        match path {
            Some(p) => Ok((ticad_fab::outputs::load(&p).map_err(EngineError)?, Some(p))),
            None => Ok((Default::default(), None)),
        }
    }

    /// Re-read the project rules (netclasses in `.kicad_pro`, custom rules in `.kicad_dru`).
    pub fn reload_rules(&mut self) -> R<String> {
        self.s_mut()?.reload_rules().map_err(|e| EngineError(e.0))?;
        self.invalidate_drc();
        let n = self.board()?.rules.netclasses().len();
        let t = self.rules_text()?;
        Ok(format!("project rules re-read: {n} netclass(es); {}", t.lines().next().unwrap_or("")))
    }

    /// Load a capability profile (REQ_RUL_023): its limits become ordinary rules in the board's
    /// custom design rules, which the resolver and DRC read. The load is one undoable commit;
    /// loading the same profile again replaces its rules, so the board never holds two copies.
    pub fn load_profile(&mut self, path: &Path) -> R<String> {
        let at = path.display();
        let text = std::fs::read_to_string(path).map_err(|e| EngineError(format!("{at}: {e}")))?;
        let profile = ticad_rules::profile::Profile::parse(&text).map_err(|e| EngineError(format!("{at}: {e}")))?;
        let before = self.board()?.custom_rules.clone();
        let merged = ticad_rules::profile::merge_profile(&before, &profile).map_err(|e| EngineError(format!("profile {}: {e}", profile.name)))?;
        let n = profile.to_rules().len();
        let same = merged == before;
        if !same {
            let op = Op::SetSetting { path: "rules.custom_text".into(), value: ticad_model::reflect::Value::Str(merged) };
            self.s_mut()?.apply_named(&format!("load profile {}", profile.name), vec![op]).map_err(|e| EngineError(e.0))?;
        }
        self.invalidate_drc();
        Ok(format!("profile {} from {at}: {n} rule(s){}", profile.name, if same { " (already loaded, unchanged)" } else { "" }))
    }

    /// Set (or with `None`, reset) the copper layers auto-routing may put tracks on.
    pub fn set_auto_layers(&mut self, spec: Option<&str>) -> R<String> {
        match spec.map(str::trim) {
            None | Some("") | Some("default") => self.auto_layers = None,
            Some("all") => self.auto_layers = Some(self.board()?.copper_stack()),
            Some(list) => {
                let mut v = Vec::new();
                for n in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    v.push(self.layer(n)?);
                }
                self.auto_layers = Some(v);
            }
        }
        let b = self.board()?;
        let o = ticad_route::auto::AutoOptions { layers: self.auto_layers.clone(), ..Default::default() };
        let on = o.track_layers(b);
        let off: Vec<String> = b.copper_stack().into_iter().filter(|l| !on.contains(l)).map(|l| l.name()).collect();
        Ok(format!(
            "auto-routing (>>, ?alt, fin) puts tracks on: {}{}{}",
            on.iter().map(|l| l.name()).collect::<Vec<_>>().join(", "),
            if off.is_empty() { String::new() } else { format!(" | kept off: {} (vias still pass through)", off.join(", ")) },
            if self.auto_layers.is_none() { " | default: every layer not typed `power` in the stackup" } else { "" }
        ))
    }

    /// Route the remaining connections automatically, ripping up and re-routing other nets'
    /// tracks where a connection has no free path (`rip`). One undoable change.
    pub fn finish(&mut self, secs: f64, rip: bool) -> R<String> {
        if self.has_active_route() {
            return Err(EngineError("a route is active: commit (.) or abort (x) it first".into()));
        }
        let b = self.board()?.clone();
        let rev = self.s()?.rev();
        let o = finish_options(secs, rip, self.auto_layers.clone());
        let t = std::time::Instant::now();
        let seq = ticad_core::uuid_sequence();
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        let f = install_carrying_uuids(&jobs, || route_job_uuids(seq, rev, || ticad_route::finish::finish(&b, &o)));
        Ok(self.finish_apply(f, t.elapsed())?.text)
    }

    /// `route.finish` as a command reply. The routing is a job on a branch (`route_job`), and its
    /// result is applied on the commit thread when it finishes. If the board moved on meanwhile
    /// nothing is applied: the routes were made for another board.
    pub fn finish_reply(&mut self, secs: f64, rip: bool) -> Reply {
        let o = finish_options(secs, rip, self.auto_layers.clone());
        self.finish_job("route.finish", o, false, |e, f, took| e.finish_apply(f, took))
    }

    /// Autoroute only the connections of `scope` (`route.auto scope=` and `route.selected`), as
    /// one undoable change. Rip-up stays inside the scope unless `rip_outside`. With `hold` the
    /// routes wait on a branch for `route.auto_keep` or `route.auto_discard`.
    pub fn route_scope_reply(&mut self, command: &'static str, scope: ticad_route::RouteScope, secs: f64, rip: bool, rip_outside: bool, hold: bool) -> Reply {
        if let Some(Err(why)) = self.s().ok().map(|s| scope.check(&s.board)) {
            return Reply::error(format!("{command}: {why}"));
        }
        let o = ticad_route::finish::FinishOptions { scope, rip_outside, ..finish_options(secs, rip, self.auto_layers.clone()) };
        self.finish_job(command, o, hold, move |e, f, took| e.scope_apply(command, f, took).map(Reply::text))
    }

    /// `route.bundle_route` as a command reply: the members of the bundle are routed through its
    /// channel off the commit thread, and applied as one undoable change.
    pub fn route_bundle_reply(&mut self, name: &str) -> Reply {
        if self.route.is_some() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let (board, rev) = match self.s() {
            Ok(s) => (s.board.clone(), s.rev()),
            Err(e) => return Reply::error(e.0),
        };
        let name = name.to_owned();
        let caller = ticad_core::uuid_sequence();
        self.run_or_defer(
            move || (route_job_uuids(caller, rev, || ticad_route::bundle::route(&board, &name)), name),
            move |e, (routed, name)| {
                let same_board = e.s().is_ok_and(|s| s.rev() == rev);
                if !same_board || e.route.is_some() {
                    return Reply::error("the board changed while route.bundle_route ran, so nothing was changed: run it again");
                }
                let done = match routed {
                    Ok(done) => done,
                    Err(why) => return Reply::error(why),
                };
                if !done.ops.is_empty()
                    && let Err(err) = e.apply(done.ops)
                {
                    return Reply::error(err.0);
                }
                let mut o = format!(
                    "BUNDLE {name}: {} routed, {} already connected, {} did not fit",
                    done.routed.len(),
                    done.connected.len(),
                    done.unrouted.len()
                );
                for net in &done.routed {
                    let _ = write!(o, "\n  {net}: routed");
                }
                for (net, why) in &done.unrouted {
                    let _ = write!(o, "\n  {net}: not routed: {why}");
                }
                Reply::text(o)
            },
        )
    }

    /// `route.sketch` as a command reply: the chosen connections are routed along the sketch off
    /// the commit thread, on the layers auto-routing may use, and applied as one undoable change.
    /// A sketch that routes nothing and reports a failure is an error.
    pub fn route_sketch_reply(&mut self, mut params: ticad_route::sketch::SketchParams) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let (board, rev) = match self.s() {
            Ok(s) => (s.board.clone(), s.rev()),
            Err(e) => return Reply::error(e.0),
        };
        params.layers = self.auto_layers.clone();
        let caller = ticad_core::uuid_sequence();
        self.run_or_defer(
            move || route_job_uuids(caller, rev, || ticad_route::sketch::route(&board, &params)),
            move |e, routed| {
                let same_board = e.s().is_ok_and(|s| s.rev() == rev);
                if !same_board || e.has_active_route() {
                    return Reply::error("the board changed while route.sketch ran, so nothing was changed: run it again");
                }
                let done = match routed {
                    Ok(done) => done,
                    Err(why) => return Reply::error(format!("route.sketch: {why}")),
                };
                if !done.ops.is_empty()
                    && let Err(err) = e.apply(done.ops)
                {
                    return Reply::error(err.0);
                }
                if done.routed.is_empty() && done.failed.is_empty() {
                    return Reply::text("SKETCH: nothing to route: the chosen connections are already routed");
                }
                let mut o = format!("SKETCH: {} routed, {} not routed", done.routed.len(), done.failed.len());
                for connection in &done.routed {
                    let _ = write!(o, "\n  {connection}: routed");
                }
                for failure in &done.failed {
                    let _ = write!(o, "\n  {failure}");
                }
                if done.routed.is_empty() && !done.failed.is_empty() { Reply::error(o) } else { Reply::text(o) }
            },
        )
    }

    /// Apply the connections `finish` routed, as one undoable change, and report them. The reply's
    /// text is the frozen v0.2.0 report; the progress of the run goes with it as notes.
    fn finish_apply(&mut self, f: ticad_route::finish::Finished, took: std::time::Duration) -> R<Reply> {
        self.apply_finished(&f)?;
        let mut o = format!(
            "FINISH in {:.1?}: unrouted {} -> {} ({} routed directly, {} by ripping up and re-routing others; {} tracks and {} vias removed, {} and {} added; zones refilled). Run drc to check.\n",
            took,
            f.before,
            f.after,
            f.routed,
            f.routed_by_rip,
            f.removed_tracks.len(),
            f.removed_vias.len(),
            f.added_tracks.len(),
            f.added_vias.len()
        );
        if f.cancelled {
            o.push_str("Stopped on request: what was routed is kept.\n");
        }
        push_finish_log(&mut o, &f.log);
        let mut reply = Reply::text(o);
        for (done, total, unrouted) in &f.progress {
            add_note(&mut reply, format!("  progress: {done}/{total} connections, {unrouted} unrouted"));
        }
        Ok(reply)
    }

    /// Apply a scoped run and report the routed, failed and ripped counts.
    fn scope_apply(&mut self, command: &str, f: ticad_route::finish::Finished, took: std::time::Duration) -> R<String> {
        self.apply_finished(&f)?;
        let mut o = format!(
            "{command} in {:.1?}: routed {}, failed {}, ripped up {} tracks and {} vias ({} routed by rip-up; unrouted {} -> {}). Run drc to check.\n",
            took,
            f.routed + f.routed_by_rip,
            f.failed,
            f.removed_tracks.len(),
            f.removed_vias.len(),
            f.routed_by_rip,
            f.before,
            f.after
        );
        if f.cancelled {
            o.push_str("Stopped on request: what was routed is kept.\n");
        }
        push_finish_log(&mut o, &f.log);
        Ok(o)
    }

    fn apply_finished(&mut self, f: &ticad_route::finish::Finished) -> R<()> {
        let mut ops: Vec<Op> = f.removed_tracks.iter().map(|u| Op::RemoveTrack { uuid: u.clone() }).collect();
        ops.extend(f.removed_vias.iter().map(|u| Op::RemoveVia { uuid: u.clone() }));
        ops.extend(f.added_tracks.iter().cloned().map(Op::AddTrack));
        ops.extend(f.added_vias.iter().cloned().map(Op::AddVia));
        ops.extend(f.zone_fills.iter().cloned().map(|(uuid, fills)| Op::SetZoneFills { uuid, fills: Arc::new(fills) }));
        if !ops.is_empty() {
            self.apply(ops)?;
        }
        Ok(())
    }

    /// `route.optimise` as a command reply. Optimises `items` (or `selection` when `items` is
    /// empty, or all unlocked non-generated routes when both are empty) on a snapshot off the
    /// commit thread, and applies the resulting operations as one undoable commit.
    pub fn route_optimise_reply(
        &mut self,
        items: Option<&str>,
        selection: &[String],
        effort: ticad_route::OptimiserEffort,
    ) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let generated_uuids = match self.s() {
            Ok(s) => s.generated_member_uuids(),
            Err(e) => return Reply::error(e.0),
        };
        let snap = match self.snapshot() {
            Ok(s) => s,
            Err(e) => return Reply::error(e.0),
        };
        let rev = snap.rev;
        let board = &*snap.board;
        let lines = match Self::collect_optimise_lines(board, items, selection, &generated_uuids) {
            Ok(l) => l,
            Err(e) => return Reply::error(e),
        };
        let line_count = lines.len();
        if line_count == 0 {
            return Reply::text("optimised 0 line(s): nothing to optimise");
        }
        let caller = ticad_core::uuid_sequence();
        self.run_or_defer(
            move || {
                route_job_uuids(caller, rev, || {
                    ticad_route::optimise::optimise_excluding(&snap, &lines, effort, &generated_uuids)
                })
            },
            move |e, ops| {
                let same_board = e.s().is_ok_and(|s| s.rev() == rev) && !e.has_active_route();
                if !same_board {
                    return Reply::error("the board changed while route.optimise ran, so nothing was changed: run route.optimise again");
                }
                if ops.is_empty() {
                    return Reply::text(format!("optimised {line_count} line(s) ({effort}): already optimal"));
                }
                let n = ops.len();
                match e.apply(ops) {
                    Ok(()) => Reply::text(format!("optimised {line_count} line(s) ({effort}): {n} operation(s) applied")),
                    Err(err) => Reply::error(err.0),
                }
            },
        )
    }

    /// Drag one track segment or corner by `delta` (`"dx,dy"` in mm), applying all moved and
    /// shoved items as one undoable commit. A coupled differential pair drags both legs.
    pub fn route_drag_reply(
        &mut self,
        item: &str,
        delta: &str,
        free_angle: bool,
        conflict_override: Option<ticad_route::ConflictMode>,
    ) -> Reply {
        self.route_drag_coupled_reply(item, delta, free_angle, conflict_override, true)
    }

    /// [`Engine::route_drag_reply`]; with `coupled` false one leg of a differential pair is
    /// dragged alone.
    pub fn route_drag_coupled_reply(
        &mut self,
        item: &str,
        delta: &str,
        free_angle: bool,
        conflict_override: Option<ticad_route::ConflictMode>,
        coupled: bool,
    ) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let item_trimmed = item.trim();
        if item_trimmed.is_empty() {
            return Reply::error("route.drag: item must not be empty");
        }
        let Some((dx, dy)) = parse_xy_mm(delta) else {
            return Reply::error(format!("route.drag: invalid delta '{delta}' (expected dx,dy in mm)"));
        };
        let snap = match self.snapshot() {
            Ok(s) => s,
            Err(e) => return Reply::error(e.0),
        };
        let drag_items: Vec<ticad_route::drag::DragItem> = if let Some((x, y)) = parse_xy_mm(item_trimmed) {
            vec![ticad_route::drag::DragItem::corner(Point::mm(x, y))]
        } else {
            item_trimmed
                .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
                .filter(|s| !s.is_empty())
                .map(|tok| {
                    if snap.board.vias.iter().any(|v| v.uuid == tok) {
                        ticad_route::drag::DragItem::via(tok)
                    } else {
                        ticad_route::drag::DragItem::segment(tok)
                    }
                })
                .collect()
        };
        let rev = snap.rev;
        // A drag on one leg of a differential pair reports the uncoupled lengths (REQ_RTE_050).
        // It takes the other leg along where the two are coupled (REQ_RTE_051), else holds it
        // (REQ_RTE_049).
        let leg = ticad_route::dragged_leg(&snap.board, &drag_items);
        let conflict = conflict_override.unwrap_or(self.route_settings.conflict_mode);
        let drag_mode = ticad_route::drag::DragMode::new(conflict, free_angle);
        let delta_pt = Point::mm(dx, dy);
        let caller = ticad_core::uuid_sequence();
        self.run_or_defer(
            move || {
                route_job_uuids(caller, rev, || {
                    ticad_route::drag_pair(&snap, &drag_items, delta_pt, drag_mode, coupled)
                })
            },
            move |e, ops| {
                let same_board = e.s().is_ok_and(|s| s.rev() == rev) && !e.has_active_route();
                if !same_board {
                    return Reply::error("the board changed while route.drag ran, so nothing was changed: run route.drag again");
                }
                let ops = match ops {
                    Ok(o) => o,
                    Err(msg) => return Reply::error(msg),
                };
                if ops.is_empty() {
                    return Reply::text("dragged: no change");
                }
                let n = ops.len();
                if let Err(err) = e.apply(ops) {
                    return Reply::error(err.0);
                }
                let mut reply = Reply::text(format!("dragged: {n} operation(s) applied"));
                if let Some((net, layer, at)) = leg
                    && let Ok(now) = e.snapshot()
                    && let Some(readout) = ticad_route::LegReadout::of(&now, net, layer, at)
                {
                    add_note(&mut reply, readout.reply_line());
                }
                reply
            },
        )
    }

    /// Place rows of ground vias along both sides of a selected route or net, applying all
    /// placed vias and their generated group as one undoable commit.
    pub fn via_fence_reply(
        &mut self,
        target: &str,
        ground_net: &str,
        offset: Nm,
        pitch: Nm,
        via_size: Option<Nm>,
        via_drill: Option<Nm>,
    ) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let target_trimmed = target.trim();
        if target_trimmed.is_empty() {
            return Reply::error("via.fence: target track UUID or net name must not be empty");
        }
        let net_trimmed = ground_net.trim();
        if net_trimmed.is_empty() {
            return Reply::error("via.fence: ground net name must not be empty");
        }
        let snap = match self.snapshot() {
            Ok(s) => s,
            Err(e) => return Reply::error(e.0),
        };
        let rev = snap.rev;
        let is_net = snap.board.net(target_trimmed).is_some();
        let target_owned = target_trimmed.to_owned();
        let track_uuids: Vec<String> = if is_net {
            Vec::new()
        } else {
            target_trimmed
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let opts = ticad_route::fence::FenceOptions {
            ground_net: net_trimmed.to_owned(),
            offset,
            pitch,
            via_size,
            via_drill,
            layers: None,
        };
        let caller = ticad_core::uuid_sequence();
        self.run_or_defer(
            move || {
                route_job_uuids(caller, rev, || {
                    let ft = if is_net {
                        ticad_route::fence::FenceTarget::Net(&target_owned)
                    } else {
                        ticad_route::fence::FenceTarget::Tracks(&track_uuids)
                    };
                    ticad_route::fence::fence(&snap, ft, &opts)
                })
            },
            move |e, res| {
                let same_board = e.s().is_ok_and(|s| s.rev() == rev) && !e.has_active_route();
                if !same_board {
                    return Reply::error("the board changed while via.fence ran, so nothing was changed: run via.fence again");
                }
                let res = match res {
                    Ok(r) => r,
                    Err(err) => return Reply::error(err.0),
                };
                if res.ops.is_empty() {
                    return Reply::text(format!("placed 0 fence vias ({} skipped)", res.skipped));
                }
                let placed = res.placed;
                let skipped = res.skipped;
                let group_name = res.group.name;
                match e.apply(res.ops) {
                    Ok(()) => Reply::text(format!(
                        "placed {placed} fence via(s) in group '{group_name}' ({skipped} skipped)"
                    )),
                    Err(err) => Reply::error(err.0),
                }
            },
        )
    }

    /// Fill an area or zone with a grid of stitching vias as one generated group (T2.491, REQ_RTE_118).
    pub fn via_stitch_reply(
        &mut self,
        area_spec: &str,
        net: &str,
        pitch: Nm,
        via_size: Option<Nm>,
        via_drill: Option<Nm>,
        layers: Option<&str>,
    ) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let net_trimmed = net.trim();
        if net_trimmed.is_empty() {
            return Reply::error("via.stitch: net name must not be empty");
        }
        let snap = match self.snapshot() {
            Ok(s) => s,
            Err(e) => return Reply::error(e.0),
        };
        let rev = snap.rev;
        let area_trimmed = area_spec.trim();
        let target = if let Some(z) = snap.board.zones.iter().find(|z| {
            (!z.name.is_empty() && z.name.eq_ignore_ascii_case(area_trimmed))
                || z.uuid == area_trimmed
                || (!area_trimmed.is_empty() && z.uuid.starts_with(area_trimmed))
        }) {
            ticad_route::stitch::StitchTarget::Zone(z.uuid.clone())
        } else {
            match parse_thieving_area(&snap.board, area_trimmed) {
                Ok(rings) => ticad_route::stitch::StitchTarget::Area(rings),
                Err(err) => return Reply::error(err.0),
            }
        };
        let parsed_layers = match layers.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(raw) => {
                let Some((a, b)) = raw.split_once(',') else {
                    return Reply::error(format!(
                        "via.stitch: invalid layers '{raw}': expected FROM,TO (e.g. F.Cu,B.Cu)"
                    ));
                };
                let Some(from) = snap.board.layer_by_name(a.trim()) else {
                    return Reply::error(format!("via.stitch: unknown layer '{}'", a.trim()));
                };
                let Some(to) = snap.board.layer_by_name(b.trim()) else {
                    return Reply::error(format!("via.stitch: unknown layer '{}'", b.trim()));
                };
                Some((from, to))
            }
        };
        let opts = ticad_route::stitch::StitchOptions {
            net: net_trimmed.to_owned(),
            pitch,
            via_size,
            via_drill,
            layers: parsed_layers,
        };
        let caller = ticad_core::uuid_sequence();
        self.run_or_defer(
            move || {
                route_job_uuids(caller, rev, || {
                    ticad_route::stitch::stitch(&snap, &target, &opts)
                })
            },
            move |e, res| {
                let same_board = e.s().is_ok_and(|s| s.rev() == rev) && !e.has_active_route();
                if !same_board {
                    return Reply::error("the board changed while via.stitch ran, so nothing was changed: run via.stitch again");
                }
                let res = match res {
                    Ok(r) => r,
                    Err(err) => return Reply::error(err.0),
                };
                if res.ops.is_empty() {
                    return Reply::text(format!("placed 0 stitching vias ({} skipped)", res.skipped));
                }
                let placed = res.placed;
                let skipped = res.skipped;
                let group_name = res.group.name;
                match e.apply(res.ops) {
                    Ok(()) => Reply::text(format!(
                        "placed {placed} stitching via(s) in group '{group_name}' ({skipped} skipped)"
                    )),
                    Err(err) => Reply::error(err.0),
                }
            },
        )
    }

    /// Edit pitch, via size, via drill, or net of a stitching group and regenerate it in one commit.
    pub fn via_stitch_edit_reply(
        &mut self,
        group: &str,
        pitch: Option<Nm>,
        via_size: Option<Nm>,
        via_drill: Option<Nm>,
        net: Option<&str>,
    ) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let group_trimmed = group.trim();
        if group_trimmed.is_empty() {
            return Reply::error("via.stitch_edit: group name or UUID must not be empty");
        }
        let snap = match self.snapshot() {
            Ok(s) => s,
            Err(e) => return Reply::error(e.0),
        };
        let rev = snap.rev;
        let group_owned = group_trimmed.to_owned();
        let edit = ticad_route::stitch::StitchEdit {
            pitch,
            via_size,
            via_drill,
            net: net.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned),
        };
        let caller = ticad_core::uuid_sequence();
        self.run_or_defer(
            move || {
                route_job_uuids(caller, rev, || {
                    ticad_route::stitch::regenerate_stitch(&snap, &group_owned, &edit)
                })
            },
            move |e, res| {
                let same_board = e.s().is_ok_and(|s| s.rev() == rev) && !e.has_active_route();
                if !same_board {
                    return Reply::error("the board changed while via.stitch_edit ran, so nothing was changed");
                }
                let res = match res {
                    Ok(r) => r,
                    Err(err) => return Reply::error(err.0),
                };
                let placed = res.placed;
                let skipped = res.skipped;
                let group_name = res.group.name;
                match e.apply(res.ops) {
                    Ok(()) => Reply::text(format!(
                        "regenerated stitching group '{group_name}' with {placed} via(s) ({skipped} skipped)"
                    )),
                    Err(err) => Reply::error(err.0),
                }
            },
        )
    }

    /// Remove a stitching group and all of its vias in one commit.
    pub fn via_stitch_remove_reply(&mut self, group: &str) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let group_trimmed = group.trim();
        if group_trimmed.is_empty() {
            return Reply::error("via.stitch_remove: group name or UUID must not be empty");
        }
        let ops = {
            let b = match self.board() {
                Ok(b) => b,
                Err(e) => return Reply::error(e.0),
            };
            match ticad_route::stitch::remove_stitch(b, group_trimmed) {
                Ok(ops) => ops,
                Err(err) => return Reply::error(err.0),
            }
        };
        match self.apply(ops) {
            Ok(()) => Reply::text(format!("removed stitching group '{group_trimmed}'")),
            Err(err) => Reply::error(err.0),
        }
    }

    fn collect_optimise_lines(
        board: &Board,
        items: Option<&str>,
        selection: &[String],
        generated_uuids: &std::collections::HashSet<String>,
    ) -> Result<Vec<ticad_route::line::Line>, String> {
        let mut selected_track_indices: Vec<usize> = Vec::new();
        match items {
            Some(raw) if !raw.trim().is_empty() => {
                for tok in raw.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()) {
                    if let Some(idx) = board.tracks.iter().position(|t| t.uuid == tok) {
                        selected_track_indices.push(idx);
                    } else if let Some(net_id) = board.net(tok) {
                        for (idx, t) in board.tracks.iter().enumerate() {
                            if t.net == net_id {
                                selected_track_indices.push(idx);
                            }
                        }
                    } else {
                        return Err(format!("unknown track UUID or net '{tok}'"));
                    }
                }
            }
            _ if !selection.is_empty() => {
                let sel_set: std::collections::HashSet<&str> = selection.iter().map(String::as_str).collect();
                for (idx, t) in board.tracks.iter().enumerate() {
                    if sel_set.contains(t.uuid.as_str()) {
                        selected_track_indices.push(idx);
                    }
                }
            }
            _ => {
                selected_track_indices.extend(0..board.tracks.len());
            }
        }

        let mut visited = vec![false; board.tracks.len()];
        let mut lines = Vec::new();
        for idx in selected_track_indices {
            if visited[idx]
                || ticad_route::locked::is_protected(board, &board.tracks[idx])
                || generated_uuids.contains(&board.tracks[idx].uuid)
            {
                continue;
            }
            let line = ticad_route::line::Line::assemble(board, idx);
            if line.tracks.is_empty() {
                continue;
            }
            if line
                .tracks
                .iter()
                .any(|&i| ticad_route::locked::is_protected(board, &board.tracks[i]) || generated_uuids.contains(&board.tracks[i].uuid))
            {
                continue;
            }
            for &i in &line.tracks {
                visited[i] = true;
            }
            lines.push(line);
        }
        Ok(lines)
    }

    /// Update pad nets from a KiCad netlist (`.net`, e.g. exported by Eeschema).
    pub fn import_netlist(&mut self, path: &Path) -> R<String> {
        self.import_netlist_with(path, &[])
    }

    /// Write Gerber X2 + Excellon fabrication files into `dir`, refilling out-of-date zones first.
    pub fn fab_export(&mut self, dir: &Path) -> R<String> {
        self.fab_export_with(dir, true)
    }

    /// Write Gerber X2 + Excellon fabrication files into `dir`. When `refill` is true, out-of-date
    /// zones are refilled in the job's snapshot before generating outputs (without mutating the
    /// live board, preserving MCP compatibility); when false, outputs are generated as is and
    /// out-of-date zones are reported as warnings.
    pub fn fab_export_with(&mut self, dir: &Path, refill: bool) -> R<String> {
        let (input, user_count, from) = self.fab_parts(dir.to_path_buf(), refill, Vec::new())?;
        let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
        let out = fab_refill::run_fab_job(&jobs, input).map_err(EngineError)?;
        let msg = fab_refill::format_reply(&out, dir, from.as_deref(), user_count);
        if !out.errors.is_empty() {
            return Err(EngineError(format!("{msg}\n{}", out.errors.join("\n"))));
        }
        Ok(msg)
    }

    /// `fab.export` as a command reply. The files are written off the commit thread as a
    /// foreground job with progress.
    pub fn fab_export_reply(&mut self, dir: std::path::PathBuf, refill: bool) -> Reply {
        self.fab_export_reply_with(dir, refill, Vec::new())
    }

    /// `fab.export` with additional user-installed generators (such as Python plugin exporters).
    pub fn fab_export_reply_with(
        &mut self,
        dir: std::path::PathBuf,
        refill: bool,
        extra_generators: Vec<Arc<dyn ticad_fab::framework::Generator>>,
    ) -> Reply {
        let (input, user_count, from) = match self.fab_parts(dir.clone(), refill, extra_generators) {
            Ok(p) => p,
            Err(e) => return Reply::error(e.0),
        };
        let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
        self.run_or_defer_uninstalled(
            move || fab_refill::run_fab_job(&jobs, input),
            move |_e, out| match out {
                Ok(res) => {
                    let msg = fab_refill::format_reply(&res, &dir, from.as_deref(), user_count);
                    if res.errors.is_empty() {
                        Reply::text(msg)
                    } else {
                        Reply::error(format!("{msg}\n{}", res.errors.join("\n")))
                    }
                }
                Err(err) => Reply::error(err),
            },
        )
    }

    /// List user-installed exporters from `ticad.toml` and `extra` (such as Python plugins).
    pub fn fab_exporters(
        &self,
        extra: &[ticad_fab::plugin_export::ExporterInfo],
    ) -> R<String> {
        let mut all: Vec<ticad_fab::plugin_export::ExporterInfo> = extra.to_vec();
        if let Some(p) = self.active_fab_config_path() {
            for spec in ticad_fab::plugin_export::load_exporters(&p).map_err(EngineError)? {
                all.push(ticad_fab::plugin_export::ExternalExporterGenerator::new(spec).info());
            }
        }
        all.sort_by(|a, b| a.id.cmp(&b.id));
        if all.is_empty() {
            return Ok("no user-installed exporters\n".into());
        }
        Ok(all
            .into_iter()
            .map(|e| format!("{}\t{}\t{}\n", e.id, e.kind.as_str(), e.title))
            .collect())
    }

    /// What outputs are generated from: a snapshot at the current revision, with zone staleness
    /// published, and the base name of the output files. See [`refill_for_output`].
    pub fn output_source(&self) -> R<(Arc<ticad_core::Snapshot>, String)> {
        let s = self.s()?;
        if let Some(pipe) = s.pipeline() {
            let _ = pipe.wait_stage(ticad_zone::job::KEY, std::time::Duration::from_secs(10));
        }
        let name = s.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "board".into());
        Ok((s.snapshot(), name))
    }

    /// What a fabrication export reads: a snapshot at the current revision (with zone staleness
    /// published), the output definitions, the count of user-defined outputs, and the config file
    /// path it came from.
    fn fab_parts(
        &self,
        dir: std::path::PathBuf,
        refill: bool,
        extra_generators: Vec<Arc<dyn ticad_fab::framework::Generator>>,
    ) -> R<(fab_refill::FabJobInput, usize, Option<std::path::PathBuf>)> {
        let (core_snap, name) = self.output_source()?;
        let s = self.s()?;
        let path = match &self.config_path {
            Some(p) => Some(p.clone()),
            None => s.path.as_deref().and_then(ticad_fab::outputs::project_config_path),
        };
        let reg = self.fab_registry(path.as_deref(), &extra_generators)?;
        let user_defs = match &path {
            Some(p) => ticad_fab::framework::load_outputs(p, &reg).map_err(EngineError)?,
            None => Vec::new(),
        };
        let user_count = user_defs.len();
        let defs = ticad_fab::framework::merge_with_defaults(user_defs);
        let input = fab_refill::FabJobInput {
            core_snap,
            name,
            dir,
            defs,
            refill,
            registry: reg,
        };
        Ok((input, user_count, path))
    }

    fn fab_registry(
        &self,
        config_path: Option<&Path>,
        extra_generators: &[Arc<dyn ticad_fab::framework::Generator>],
    ) -> R<ticad_fab::framework::Registry> {
        let mut reg = ticad_fab::framework::Registry::with_defaults();
        ticad_interop::export::register_generators(&mut reg).map_err(EngineError)?;
        idf::register_generator(&mut reg).map_err(EngineError)?;
        ticad_plot::register(&mut reg).map_err(EngineError)?;
        if let Some(p) = config_path {
            ticad_fab::plugin_export::register_toml_exporters(p, &mut reg).map_err(EngineError)?;
        }
        for g in extra_generators {
            reg.register_arc(Arc::clone(g)).map_err(EngineError)?;
        }
        Ok(reg)
    }

    /// The output generators available to the open board: the built-in ones, the exporters of its
    /// `ticad.toml` and `extra_generators` (ARCH_OUT_001).
    pub fn output_registry(
        &self,
        extra_generators: &[Arc<dyn ticad_fab::framework::Generator>],
    ) -> R<ticad_fab::framework::Registry> {
        self.fab_registry(self.active_fab_config_path().as_deref(), extra_generators)
    }

    fn fab_preset_dirs(&self) -> (Option<std::path::PathBuf>, Option<std::path::PathBuf>) {
        let proj = self
            .s()
            .ok()
            .and_then(|s| s.path.as_deref())
            .and_then(|p| p.parent())
            .or_else(|| self.config_path.as_deref().and_then(|p| p.parent()))
            .map(|d| d.join("output_presets"));
        let user = ticad_platform::config_dir().map(|d| d.join("ticad").join("output_presets"));
        (proj, user)
    }

    fn active_fab_config_path(&self) -> Option<std::path::PathBuf> {
        self.config_path.clone().or_else(|| {
            self.s()
                .ok()
                .and_then(|s| s.path.as_deref().and_then(ticad_fab::outputs::project_config_path))
        })
    }

    fn target_fab_config_path(&self) -> R<std::path::PathBuf> {
        if let Some(p) = &self.config_path {
            return Ok(p.clone());
        }
        if let Some(dir) = self
            .s()
            .ok()
            .and_then(|s| s.path.as_deref())
            .and_then(|p| p.parent())
        {
            return Ok(dir.join("ticad.toml"));
        }
        Err(EngineError("no open board with a project directory to write ticad.toml".into()))
    }

    /// Save the current fabrication output settings as a named TOML preset (REQ_OUT_184).
    pub fn fab_preset_save(&self, name: &str, scope: Option<&str>) -> R<String> {
        self.fab_preset_save_with(name, scope, &[])
    }

    /// Save the current fabrication output settings as a named TOML preset, accepting
    /// additional user-installed generators (such as Python plugin exporters).
    pub fn fab_preset_save_with(
        &self,
        name: &str,
        scope: Option<&str>,
        extra_generators: &[Arc<dyn ticad_fab::framework::Generator>],
    ) -> R<String> {
        let (proj_dir, user_dir) = self.fab_preset_dirs();
        let resolved_scope = match scope.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => ticad_fab::presets::PresetScope::parse(s).map_err(EngineError)?,
            None if proj_dir.is_some() => ticad_fab::presets::PresetScope::Project,
            None => ticad_fab::presets::PresetScope::User,
        };
        let dir = match resolved_scope {
            ticad_fab::presets::PresetScope::Project => proj_dir.ok_or_else(|| {
                EngineError("no open board with a project directory".into())
            })?,
            ticad_fab::presets::PresetScope::User => user_dir.ok_or_else(|| {
                EngineError("no user configuration directory available".into())
            })?,
        };
        let path = ticad_fab::presets::preset_file_path(&dir, name).map_err(EngineError)?;
        let config_path = self.active_fab_config_path();
        let reg = self.fab_registry(config_path.as_deref(), extra_generators)?;
        let preset = ticad_fab::presets::preset_from_config(
            config_path.as_deref(),
            &reg,
        )
        .map_err(EngineError)?;
        preset.save(&path).map_err(EngineError)?;
        Ok(format!(
            "saved output preset `{}` ({}) to {}",
            name.trim(),
            resolved_scope.as_str(),
            path.display()
        ))
    }

    /// Load a named fabrication output preset into the project's `ticad.toml` (REQ_OUT_184).
    pub fn fab_preset_load(&self, name: &str, scope: Option<&str>) -> R<String> {
        self.fab_preset_load_with(name, scope, &[])
    }

    /// Load a named fabrication output preset into the project's `ticad.toml`, accepting
    /// additional user-installed generators (such as Python plugin exporters).
    pub fn fab_preset_load_with(
        &self,
        name: &str,
        scope: Option<&str>,
        extra_generators: &[Arc<dyn ticad_fab::framework::Generator>],
    ) -> R<String> {
        let valid = ticad_fab::presets::validate_preset_name(name).map_err(EngineError)?;
        let (proj_dir, user_dir) = self.fab_preset_dirs();
        let candidates: Vec<std::path::PathBuf> = match scope.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => {
                let sc = ticad_fab::presets::PresetScope::parse(s).map_err(EngineError)?;
                let dir = match sc {
                    ticad_fab::presets::PresetScope::Project => proj_dir,
                    ticad_fab::presets::PresetScope::User => user_dir,
                };
                dir.into_iter().map(|d| d.join(format!("{valid}.toml"))).collect()
            }
            None => proj_dir
                .into_iter()
                .chain(user_dir)
                .map(|d| d.join(format!("{valid}.toml")))
                .collect(),
        };
        let Some(preset_path) = candidates.into_iter().find(|p| p.exists()) else {
            return Err(EngineError(format!("output preset `{valid}` not found")));
        };
        let reg = self.fab_registry(self.active_fab_config_path().as_deref(), extra_generators)?;
        let preset = ticad_fab::presets::OutputPreset::load(&preset_path, &reg).map_err(EngineError)?;
        let config_path = self.target_fab_config_path()?;
        ticad_fab::presets::apply_preset_to_config(&preset, &config_path).map_err(EngineError)?;
        Ok(format!(
            "loaded output preset `{valid}` from {} into {}",
            preset_path.display(),
            config_path.display()
        ))
    }

    /// List available user-defined fabrication output presets (REQ_OUT_184, REQ_OUT_185).
    pub fn fab_preset_list(&self) -> R<String> {
        let (proj_dir, user_dir) = self.fab_preset_dirs();
        let entries = ticad_fab::presets::list_presets(proj_dir.as_deref(), user_dir.as_deref())
            .map_err(EngineError)?;
        if entries.is_empty() {
            return Ok("no user-defined output presets\n".into());
        }
        Ok(entries
            .into_iter()
            .map(|e| format!("{} ({})\n", e.name, e.scope.as_str()))
            .collect())
    }

    /// Refill all zones with the native filler (one undo step). Zones marked out of date are
    /// refilled too, even when their fill would not change, so the marks clear.
    pub fn fill_zones(&mut self) -> R<String> {
        let stale = self.stale_zones()?;
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        let (ops, msg) = {
            let b = self.board()?;
            install_carrying_uuids(&jobs, || fill_ops(b, &stale, false, false))
        };
        self.apply(ops)?;
        Ok(msg)
    }

    /// `zone.fill_all` as a command reply. Runs as a foreground job with progress and
    /// cancellation; if the board moved on meanwhile the command fails and changes nothing, so
    /// the fill is never applied to a board it was not made for and never runs on the commit thread.
    pub fn fill_all_reply(&mut self) -> Reply {
        self.fill_zones_reply("zone.fill_all", "Fill all zones", None)
    }

    /// `zone.fill` as a command reply for the selected zones. Runs as a foreground job with
    /// progress and cancellation, landing as one commit.
    pub fn fill_selected_reply(&mut self, selectors: &[String]) -> Reply {
        self.fill_zones_reply("zone.fill", "Fill selected zones", Some(selectors))
    }

    fn fill_zones_reply(&mut self, key: &'static str, title: &'static str, selected: Option<&[String]>) -> Reply {
        let r = (|| -> R<Reply> {
            let stale = self.stale_zones()?;
            let s = self.s()?;
            let snap = s.snapshot();
            let rev = snap.rev;
            let zone_uuids: Vec<String> = match selected {
                None => snap.board.zones.iter().filter(|z| z.keepout.is_none()).map(|z| z.uuid.clone()).collect(),
                Some(selectors) => {
                    if selectors.is_empty() {
                        return err("select at least one zone or pass zone selectors");
                    }
                    let matched = zone_edit::resolve_zones(&snap.board, selectors)?;
                    let uuids: Vec<String> = matched.into_iter().filter(|z| z.keepout.is_none()).map(|z| z.uuid.clone()).collect();
                    if uuids.is_empty() {
                        return err("no copper zone matches the selection");
                    }
                    uuids
                }
            };
            if zone_uuids.is_empty() {
                return Ok(Reply::text("no copper zones to fill"));
            }
            let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
            let wrap = self.zone_task_wrap.clone();
            Ok(self.run_or_defer_uninstalled(
                move || {
                    let handle = jobs.spawn_titled(
                        ticad_core::jobs::JobClass::Foreground,
                        key,
                        title,
                        move |ctx| {
                            let t = std::time::Instant::now();
                            let tasks = ctx.tasks();
                            let res = match wrap {
                                Some(w) => ticad_zone::job::fill_in_with_stats(&snap, &zone_uuids, &*w(tasks)),
                                None => ticad_zone::job::fill_in_with_stats(&snap, &zone_uuids, &tasks),
                            };
                            let (fill_ops, st) = match res {
                                Ok(v) => v,
                                Err(ticad_geom::par::Cancelled) => return Err("cancelled".to_string()),
                            };
                            let mut ops = Vec::new();
                            let mut changed = 0usize;
                            for op in fill_ops {
                                if let Op::SetZoneFills { ref uuid, ref fills } = op
                                    && let Some(z) = snap.board.zones.iter().find(|z| z.uuid == *uuid)
                                {
                                    let was_unfilled = !z.filled;
                                    let marked = stale.contains(uuid);
                                    if was_unfilled {
                                        let mut next = z.clone();
                                        next.filled = true;
                                        ops.push(Op::Replace(ticad_model::Item::Zone(next)));
                                    }
                                    if was_unfilled || marked || *z.fills != **fills {
                                        ops.push(op);
                                        changed += 1;
                                    }
                                }
                            }
                            let msg = format!(
                                "filled {} zone-layers ({} polygons, {} zones changed) in {:.0?}",
                                st.zones,
                                st.polygons,
                                changed,
                                t.elapsed()
                            );
                            Ok((ops, msg))
                        },
                    );
                    match handle.recv() {
                        Some(Ok(res)) => res,
                        Some(Err(_)) => Err(format!("{key} panicked")),
                        None => Err(format!("{key} was cancelled")),
                    }
                },
                move |e, res| match res {
                    Ok((ops, msg)) => {
                        if e.s().is_ok_and(|s| s.rev() == rev) {
                            text_reply(e.apply(ops).map(|()| msg))
                        } else {
                            Reply::error(format!(
                                "the board changed while {key} ran, so nothing was changed: run {key} again"
                            ))
                        }
                    }
                    Err(msg) if msg == "cancelled" => Reply::error(format!("{key} was cancelled")),
                    Err(msg) => Reply::error(msg),
                },
            ))
        })();
        r.unwrap_or_else(|e| Reply::error(e.0))
    }

    fn unfill_zones_internal(&mut self, selected: Option<&[String]>) -> R<String> {
        let b = self.board()?;
        let targets: std::collections::BTreeSet<String> = match selected {
            None => b.zones.iter().filter(|z| z.keepout.is_none()).map(|z| z.uuid.clone()).collect(),
            Some(selectors) => {
                if selectors.is_empty() {
                    return err("select at least one zone or pass zone selectors");
                }
                let matched = zone_edit::resolve_zones(b, selectors)?;
                let copper: std::collections::BTreeSet<String> = matched
                    .into_iter()
                    .filter(|z| z.keepout.is_none())
                    .map(|z| z.uuid.clone())
                    .collect();
                if copper.is_empty() {
                    return err("no copper zone matches the selection");
                }
                copper
            }
        };
        let mut ops = Vec::new();
        let mut unfilled = 0usize;
        for z in &b.zones {
            if targets.contains(&z.uuid) && (z.filled || !z.fills.is_empty()) {
                if z.filled {
                    let mut next = z.clone();
                    next.filled = false;
                    ops.push(Op::Replace(ticad_model::Item::Zone(next)));
                }
                if !z.fills.is_empty() {
                    ops.push(Op::SetZoneFills {
                        uuid: z.uuid.clone(),
                        fills: Arc::new(Vec::new()),
                    });
                }
                unfilled += 1;
            }
        }
        self.apply(ops)?;
        Ok(format!("unfilled {unfilled} zone(s)"))
    }

    /// Remove fills from all copper zones, keeping outlines and marking them unfilled (one undo step).
    pub fn unfill_all(&mut self) -> R<String> {
        self.unfill_zones_internal(None)
    }

    /// Remove fills from the selected copper zones, keeping outlines and marking them unfilled (one undo step).
    pub fn unfill_zones(&mut self, selectors: &[String]) -> R<String> {
        self.unfill_zones_internal(Some(selectors))
    }

    /// Refill only the zones marked out of date (one undo step; nothing when none is marked).
    pub fn fill_stale_zones(&mut self) -> R<String> {
        let stale = self.stale_zones()?;
        if stale.is_empty() {
            return Ok("no zone fill is out of date".into());
        }
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        let (ops, msg) = {
            let b = self.board()?;
            install_carrying_uuids(&jobs, || fill_ops(b, &stale, true, true))
        };
        self.apply(ops)?;
        Ok(msg)
    }

    /// The zones whose fills are out of date at the current revision. Waits (without polling) for
    /// the zone staleness stage to publish its result for this revision. An error means the
    /// staleness is not known, which is not the same as no zone being stale.
    pub fn stale_zones(&self) -> R<std::collections::BTreeSet<String>> {
        const UNKNOWN: &str = "zone staleness is not known yet";
        let s = self.s()?;
        let pipe = s.pipeline().ok_or_else(|| EngineError(UNKNOWN.into()))?;
        if !pipe.wait_stage(ticad_zone::job::KEY, std::time::Duration::from_secs(10)) {
            return Err(EngineError(UNKNOWN.into()));
        }
        pipeline::zones::stale_in(&s.snapshot()).ok_or_else(|| EngineError(UNKNOWN.into()))
    }

    /// `ops` followed by the zone fills the board needs once they are applied, with the fill's
    /// report line. The fills are worked out on a copy of the board with `ops` applied, so the
    /// edit and its fills can be one commit. With `fill` false, `ops` are returned as they are.
    pub(crate) fn with_zone_fills(&self, ops: Vec<Op>, fill: bool) -> R<(Vec<Op>, String)> {
        if !fill {
            return Ok((ops, String::new()));
        }
        let mut probe = self.board()?.clone();
        for op in &ops {
            ticad_core::ops::apply(&mut probe, op.clone()).map_err(|e| EngineError(e.0))?;
        }
        let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
        let (fills, msg) = install_carrying_uuids(&jobs, || fill_ops(&probe, &std::collections::BTreeSet::new(), false, true));
        let mut all = ops;
        all.extend(fills);
        Ok((all, msg))
    }

    fn record_eco_history_step(&self, id: u64, undo: bool) {
        let Some(meta) = self.eco_undo_meta.get(&id).cloned() else {
            return;
        };
        let Ok(s) = self.s() else {
            return;
        };
        let Some(bp) = s.path.as_deref() else {
            return;
        };
        let Ok(proj) = ticad_project::Project::open_lenient(bp) else {
            return;
        };
        let ts = self.eco_now_ms();
        if undo {
            let _ = eco::record::append_undo_record(&meta, &proj, ts);
        } else {
            let _ = eco::record::append_reapply_record(&meta, &proj, ts);
        }
    }

    pub fn undo(&mut self) -> R<String> {
        let top_id = self
            .s()
            .ok()
            .and_then(|s| s.entries().into_iter().rfind(|e| e.applied).map(|e| e.id));
        let ok = self.s_mut()?.undo();
        self.sync_route_sizes();
        if ok && let Some(id) = top_id {
            self.record_eco_history_step(id, true);
        }
        Ok(if ok { "undone".into() } else { "nothing to undo".into() })
    }
    pub fn redo(&mut self) -> R<String> {
        let next_id = self
            .s()
            .ok()
            .and_then(|s| s.entries().into_iter().find(|e| !e.applied).map(|e| e.id));
        let ok = self.s_mut()?.redo();
        self.sync_route_sizes();
        if ok && let Some(id) = next_id {
            self.record_eco_history_step(id, false);
        }
        Ok(if ok { "redone".into() } else { "nothing to redo".into() })
    }
    pub fn jump_to(&mut self, id: u64) -> R<bool> {
        let before: Vec<(u64, bool)> = self
            .s()?
            .entries()
            .into_iter()
            .map(|e| (e.id, e.applied))
            .collect();
        let ok = self.s_mut()?.jump_to(id);
        self.sync_route_sizes();
        if ok {
            let after: Vec<(u64, bool)> = self
                .s()?
                .entries()
                .into_iter()
                .map(|e| (e.id, e.applied))
                .collect();
            for ((eid, was), (_, now)) in before.iter().zip(after.iter()).rev() {
                if *was && !*now {
                    self.record_eco_history_step(*eid, true);
                }
            }
            for ((eid, was), (_, now)) in before.iter().zip(after.iter()) {
                if !*was && *now {
                    self.record_eco_history_step(*eid, false);
                }
            }
        }
        Ok(ok)
    }
    pub fn checkpoint(&mut self, name: &str) -> R<String> {
        self.s_mut()?.checkpoint(name);
        Ok(format!("checkpoint '{name}' saved"))
    }
    pub fn restore(&mut self, name: &str) -> R<String> {
        self.s_mut()?.restore(name).map_err(|e| EngineError(e.0))?;
        self.discard_route();
        self.sync_route_sizes();
        Ok(format!("restored '{name}'"))
    }
    /// `diff`: the current board against the checkpoint `name` or, when there is no such
    /// checkpoint, against the board file at `name` (ARCH_IO_009).
    pub fn diff(&self, name: &str) -> R<String> {
        let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
        let now_unrouted = self.connectivity()?.ratsnest.len();
        let s = self.s()?;
        let label = format!("'{name}'");
        if let Some(a) = s.checkpoint_board(name) {
            return Ok(Self::format_board_diff(&label, a, &s.board, now_unrouted, &jobs));
        }
        let path = Path::new(name);
        if !(path.extension().is_some_and(|e| e == "kicad_pcb") && path.is_file()) {
            return Err(EngineError(format!("no checkpoint '{name}'")));
        }
        let (mut a, _) = ticad_model::read::load(path).map_err(|e| EngineError(format!("{name}: {e}")))?;
        // The open board has its generated tables rebuilt on open; the file gets the same.
        ticad_model::annot::table_gen::refresh_all(&mut a);
        Ok(Self::format_board_diff(&label, &a, &s.board, now_unrouted, &jobs))
    }

    /// The `diff` reply, counted from the general comparison, so that a track deleted and
    /// redrawn identically counts neither as removed nor as added.
    fn format_board_diff(
        label: &str,
        a: &Board,
        b: &Board,
        now_unrouted: usize,
        jobs: &Arc<ticad_core::jobs::Jobs>,
    ) -> String {
        use ticad_model::compare::{compare, Change, Section};
        let d = install_carrying_uuids(jobs, || compare(a, b));
        let objects = |kind: &'static str, change: Change| {
            d.entries.iter().filter(move |e| e.section == Section::Object && e.kind == kind && e.change == change)
        };
        let moved = objects("footprint", Change::Changed)
            .filter(|e| e.props.iter().any(|p| p.name == "Position" || p.name == "Orientation"))
            .count();
        let before_unrouted = install_carrying_uuids(jobs, || ticad_conn::ratsnest(a).len());
        format!(
            "vs {label}: tracks +{} -{}, vias {} -> {}, footprints moved {}, unrouted {} -> {}",
            objects("track", Change::Added).count(),
            objects("track", Change::Removed).count(),
            a.vias.len(),
            b.vias.len(),
            moved,
            before_unrouted,
            now_unrouted
        )
    }

    // ------------------------------------------------------------------ DRC
    /// `check.drc`: the violations of the current board.
    pub fn drc(&mut self, region: Option<Rect>, limit: usize) -> R<String> {
        let snap = self.route_snapshot()?;
        self.drc_at(&snap, region, limit)
    }

    /// The warning that goes with a DRC report: zone fills are out of date (the check does not
    /// refill zones, so its result is correct for the copper as it is), or their state is not
    /// known yet. `None` when every fill is current. The report text itself is frozen.
    pub fn drc_warning(&mut self) -> R<Option<String>> {
        match self.stale_zones() {
            Ok(stale) => self.stale_warning(&stale),
            // Not knowing is reported as such, never as "no zone is stale".
            Err(_) => Ok(Some("warning: zone fill staleness is not known yet".to_owned())),
        }
    }

    /// The warning line naming the stale zones. A zone without a name is listed as NET@LAYER for
    /// each of its layers, the form the zone selectors accept.
    fn stale_warning(&self, stale: &std::collections::BTreeSet<String>) -> R<Option<String>> {
        let b = self.board()?;
        let mut zones = 0;
        let mut names: Vec<String> = Vec::new();
        for z in b.zones.iter().filter(|z| z.keepout.is_none() && stale.contains(&z.uuid)) {
            zones += 1;
            if !z.name.is_empty() {
                names.push(z.name.clone());
            } else {
                names.extend(z.layers.iter().map(|l| format!("{}@{}", b.net_name(z.net), l.name())));
            }
        }
        if zones == 0 {
            return Ok(None);
        }
        Ok(Some(format!("warning: {zones} zone fill(s) out of date: {}; run zone.fill_stale or zone.fill_all", names.join(", "))))
    }

    /// A DRC report as a reply, with the stale-fill warning and parity notice beside the frozen text.
    fn drc_text_reply(&mut self, text: String, parity_notice: Option<&str>) -> Reply {
        let mut r = Reply::text(text);
        let stale = self.drc_warning().ok().flatten();
        r.warning = match (stale, parity_notice) {
            (Some(w), Some(p)) => Some(format!("{w}\n{p}")),
            (Some(w), None) => Some(w),
            (None, Some(p)) => Some(p.to_owned()),
            (None, None) => None,
        };
        r
    }

    /// `check.drc` as a command reply. Under the commit thread the check runs as a foreground job
    /// and the reply comes when it finishes, so commits go on meanwhile: a board that moved on
    /// is then named in the reply. Without a commit thread the call waits for the check.
    pub fn drc_reply(&mut self, region: Option<Rect>, limit: usize) -> Reply {
        self.drc_reply_with(region, limit, ticad_drc::ReportMode::All)
    }

    /// `check.drc` as a command reply with an explicit [`ticad_drc::ReportMode`].
    pub fn drc_reply_with(&mut self, region: Option<Rect>, limit: usize, report: ticad_drc::ReportMode) -> Reply {
        let r = (|| -> R<Option<Reply>> {
            let snap = self.route_snapshot()?;
            let t = std::time::Instant::now();
            let on = self.s()?.latest();
            let handle = match self.check_begin(&snap, region, true)? {
                CheckStart::Ready(out, note) => {
                    let notice = out.parity_notice.clone();
                    let s = self.drc_report_with(&snap, region, limit, report, out, note, t.elapsed())?;
                    return Ok(Some(self.drc_text_reply(s, notice.as_deref())));
                }
                CheckStart::Running(h) => h,
            };
            if !self.defer_ok {
                let (out, note) = self.check_end(region, handle.recv())?;
                let notice = out.parity_notice.clone();
                let s = self.drc_report_with(&snap, region, limit, report, out, note, t.elapsed())?;
                return Ok(Some(self.drc_text_reply(s, notice.as_deref())));
            }
            let finish = move |e: &mut Engine, r: DrcJobResult| -> Reply {
                let same_board = e.s().is_ok_and(|s| Arc::ptr_eq(&s.latest(), &on));
                if !same_board {
                    return Reply::error("the board was replaced while the DRC check ran");
                }
                match e.check_end(region, r).and_then(|(out, note)| {
                    let notice = out.parity_notice.clone();
                    e.drc_report_with(&snap, region, limit, report, out, note, t.elapsed()).map(|s| (s, notice))
                }) {
                    Ok((s, notice)) => e.drc_text_reply(s, notice.as_deref()),
                    Err(x) => Reply::error(x.0),
                }
            };
            self.deferred = Some(Deferred { wait: Box::new(move || -> Finish {
                let r = handle.recv();
                Box::new(move |e| finish(e, r))
            }) });
            Ok(None)
        })();
        match r {
            Ok(Some(r)) => r,
            Ok(None) => Reply::text(String::new()),
            Err(e) => Reply::error(e.0),
        }
    }

    /// Run DRC on the open board and return the violation records (with active waivers applied).
    pub fn drc_violations(&mut self, region: Option<Rect>) -> R<Vec<ticad_drc::Violation>> {
        let snap = self.route_snapshot()?;
        let ix = snap.index().ok_or_else(|| EngineError("item index unavailable".into()))?;
        let opts = ticad_drc::DrcOptions {
            region,
            ..Default::default()
        };
        let mut v = if self.is_footprint_document() {
            let mut v = ticad_lib::fpdoc::check_document(&snap.board);
            v.retain(|v| region.is_none_or(|r| r.contains(v.pos)));
            v
        } else {
            ticad_drc::run(&snap.board, ix, &opts)
        };
        // Sort deterministically by key string then position, matching `drc_report`.
        v.sort_by_key(|x| (x.key().to_string(), x.pos.x, x.pos.y));
        let bbox = pipeline::drc::bbox_map(ix);
        let new_markers: Vec<markers::Marker> = v
            .iter()
            .map(|viol| markers::Marker::from_violation(&snap.board, &bbox, viol))
            .collect();
        let store = self.drc_shared.update_markers(region, None, new_markers);
        self.publish_markers(snap.rev, store);
        Ok(v)
    }

    /// Return the current DRC violation marker store (from the latest snapshot when attached).
    pub fn markers(&self) -> R<Arc<markers::MarkerStore>> {
        let snap = self.snapshot()?;
        if let Some(store) = markers::any_from_snapshot(&snap) {
            return Ok(store);
        }
        Ok(self.drc_shared.markers())
    }

    /// Delete all DRC violation markers, keeping or removing waivers as requested (REQ_RUL_171).
    ///
    /// Clearing markers is not a board item change and does not create an undo step; removing
    /// waivers is a single undoable commit.
    pub fn clear_markers(&mut self, remove_waivers: bool) -> R<String> {
        let removed_waivers = if remove_waivers {
            let has_waivers = !self.board()?.waivers.trim().is_empty();
            if has_waivers {
                let op = ticad_core::Op::SetBoardPart(ticad_core::ops::BoardPart::Waivers(String::new()));
                self.s_mut()?
                    .apply_named("clear markers and remove waivers", vec![op])
                    .map_err(|e| EngineError(e.0))?;
                self.invalidate_drc();
                true
            } else {
                false
            }
        } else {
            false
        };
        let store = self.drc_shared.clear_markers();
        if let Ok(s) = self.s_mut() {
            let rev = s.rev();
            s.attach(rev, ticad_core::snapshot::Part::Stage(markers::KEY, store));
        }
        if remove_waivers {
            if removed_waivers {
                Ok("cleared all markers and removed waivers".into())
            } else {
                Ok("cleared all markers (no waivers to remove)".into())
            }
        } else {
            Ok("cleared all markers (waivers kept)".into())
        }
    }

    fn publish_markers(&mut self, rev: u64, store: Arc<markers::MarkerStore>) {
        if let Ok(s) = self.s_mut() {
            s.attach(rev, ticad_core::snapshot::Part::Stage(markers::KEY, store));
        }
    }

    /// Import external DFM findings from a JSON file as `external` markers (REQ_OUT_188).
    ///
    /// Imported findings stay until cleared and are never mixed into ticad's own DRC results.
    pub fn import_findings(&mut self, path: &Path) -> R<String> {
        let _ = self.s()?;
        let findings = ticad_drc::findings::read_findings_file(path).map_err(EngineError)?;
        let count = findings.len();
        let new_markers: Vec<markers::Marker> = findings
            .iter()
            .map(markers::Marker::from_external)
            .collect();
        let store = self.drc_shared.replace_external_markers(new_markers);
        let rev = self.s()?.rev();
        self.publish_markers(rev, store);
        Ok(format!("imported {count} external finding(s)"))
    }

    /// Export ticad's own DRC violations to a JSON findings file (REQ_OUT_189).
    pub fn export_findings(&mut self, path: &Path) -> R<String> {
        let violations = self.drc_violations(None)?;
        let report = ticad_drc::findings::FindingsReport::from_violations(&violations);
        let count = report.findings.len();
        ticad_drc::findings::write_findings_file(path, &report).map_err(EngineError)?;
        Ok(format!("exported {count} finding(s) to {}", path.display()))
    }

    /// Run DRC on the open board and write a report in `format` (text, HTML, or JSON) to `path` (REQ_RUL_166).
    pub fn write_drc_report(&mut self, path: &Path, format: ticad_drc::ReportFormat) -> R<String> {
        let snap = self.route_snapshot()?;
        let t = std::time::Instant::now();
        let (out, note) = if self.jobs.is_some() || self.is_footprint_document() {
            self.check_snapshot(&snap, None, true)?
        } else {
            let check = pipeline::drc::Check {
                snap: snap.clone(),
                board_path: self.s()?.path.clone(),
                region: None,
                from: None,
                epoch: self.drc_shared.epoch(),
                dispatch: self.drc_dispatch("cpu"),
                diff: None,
            };
            check
                .run(&ticad_geom::par::NoCtx)
                .ok_or_else(|| EngineError("the DRC check failed".into()))?
        };
        let existing_text = if format == ticad_drc::ReportFormat::Text {
            Some(self.drc_report_with(
                &snap,
                None,
                usize::MAX,
                ticad_drc::ReportMode::All,
                out.clone(),
                note,
                t.elapsed(),
            )?)
        } else {
            None
        };
        let ordered = self.ordered_drc_found(&out);
        let violations: Vec<ticad_drc::ReportViolation> = ordered
            .into_iter()
            .map(|f| ticad_drc::ReportViolation {
                key: f.violation_key.to_string(),
                kind: f.kind.to_owned(),
                rule: f.rule.clone(),
                severity: f.severity,
                state: f.state,
                pos: f.pos,
                layer: f.layer,
                required: f.required,
                actual: f.actual,
                items: f.items.clone(),
                item_uuids: f.violation_key.item_uuids.clone(),
            })
            .collect();
        let mut results = ticad_drc::DrcResults::new(&snap.board, &violations);
        if let Some(ref existing) = existing_text {
            results = results.with_existing_text(existing);
        }
        let body = ticad_drc::report(&results, format);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| EngineError(format!("creating directory {}: {e}", parent.display())))?;
        }
        std::fs::write(path, body)
            .map_err(|e| EngineError(format!("writing {}: {e}", path.display())))?;
        Ok(format!("wrote {} DRC report to {}", format.as_str(), path.display()))
    }

    /// Waive one open violation (identified by `ViolationKey` string or `#N`/`N` index) with
    /// `comment`, as one undoable commit (REQ_RUL_158).
    pub fn waive_violation(&mut self, violation: &str, comment: &str) -> R<String> {
        let target = violation.trim();
        if target.is_empty() {
            return Err(EngineError("violation identifier must not be empty".into()));
        }
        let target_key = if target.contains('|') {
            None
        } else if let Ok(idx) = target.strip_prefix('#').unwrap_or(target).parse::<usize>() {
            let snap = self.route_snapshot()?;
            let (out, _) = self.check_snapshot(&snap, None, true)?;
            let ordered = self.ordered_drc_found(&out);
            let found = ordered
                .into_iter()
                .filter(|x| x.kind != "unconnected_items")
                .nth(idx)
                .ok_or_else(|| EngineError(format!("no violation matching '{target}'")))?;
            if found.state == ticad_drc::ViolationState::Waived {
                return Err(EngineError(format!("violation '{}' is already waived", found.violation_key)));
            }
            Some(found.violation_key.clone())
        } else {
            return Err(EngineError(format!("invalid violation identifier '{target}'")));
        };
        let violations = self.drc_violations(None)?;
        let picked = match &target_key {
            Some(k) => violations.iter().find(|v| &v.key() == k),
            None => violations.iter().find(|v| v.key().to_string() == target),
        };
        let Some(v) = picked else {
            return Err(EngineError(format!("no violation matching '{target}'")));
        };
        if v.state == ticad_drc::ViolationState::Waived {
            return Err(EngineError(format!("violation '{}' is already waived", v.key())));
        }
        let ts = (self.waiver_clock)();
        let author = self.user_author.clone();
        let board = self.board()?;
        let mut waivers = ticad_drc::waiver::parse_waivers(&board.waivers);
        ticad_drc::waiver::upgrade_legacy_waivers(board, &mut waivers);
        let w = ticad_drc::waiver::Waiver::from_violation(board, v, comment.to_owned(), author, ts);
        let key_str = v.key().to_string();
        ticad_drc::waiver::merge_waiver(&mut waivers, w);
        let encoded = ticad_drc::waiver::encode_waivers(&waivers);
        let op = ticad_core::Op::SetBoardPart(ticad_core::ops::BoardPart::Waivers(encoded));
        self.s_mut()?.apply_named("waive violation", vec![op]).map_err(|e| EngineError(e.0))?;
        self.invalidate_drc();
        Ok(format!("waived {key_str}"))
    }

    /// Waive every open violation of `rule` (matching `v.rule` or `v.kind`) with `comment`, as one
    /// undoable commit (REQ_RUL_159).
    pub fn waive_rule(&mut self, rule: &str, comment: &str) -> R<String> {
        let rule = rule.trim();
        if rule.is_empty() {
            return Err(EngineError("rule name must not be empty".into()));
        }
        let violations = self.drc_violations(None)?;
        let matching: Vec<_> = violations
            .iter()
            .filter(|v| v.state == ticad_drc::ViolationState::Open && (v.rule == rule || v.kind == rule))
            .collect();
        if matching.is_empty() {
            return Err(EngineError(format!("no open violations for rule '{rule}'")));
        }
        let ts = (self.waiver_clock)();
        let author = self.user_author.clone();
        let board = self.board()?;
        let mut waivers = ticad_drc::waiver::parse_waivers(&board.waivers);
        ticad_drc::waiver::upgrade_legacy_waivers(board, &mut waivers);
        let count = matching.len();
        for v in matching {
            let w = ticad_drc::waiver::Waiver::from_violation(board, v, comment.to_owned(), author.clone(), ts);
            ticad_drc::waiver::merge_waiver(&mut waivers, w);
        }
        let encoded = ticad_drc::waiver::encode_waivers(&waivers);
        let op = ticad_core::Op::SetBoardPart(ticad_core::ops::BoardPart::Waivers(encoded));
        self.s_mut()?.apply_named(&format!("waive rule {rule}"), vec![op]).map_err(|e| EngineError(e.0))?;
        self.invalidate_drc();
        Ok(format!("waived {count} violation(s) of rule '{rule}'"))
    }

    /// Return structured waiver review data for the violation browser (REQ_RUL_161, REQ_RUL_163).
    pub fn waiver_review(&self) -> R<ticad_drc::waiver_state::WaiverReviewList> {
        let board = self.board()?;
        Ok(ticad_drc::waiver_state::review_waivers(board))
    }

    /// Format the waiver review list as text for `check.waivers` (REQ_RUL_161).
    pub fn list_waivers_reply(&self) -> R<String> {
        let list = self.waiver_review()?;
        Ok(ticad_drc::waiver_state::format_waivers_list(&list))
    }

    /// Reverse one waiver (identified by `ViolationKey` string or `#N`/`N` index in `check.waivers`),
    /// as one undoable commit (REQ_RUL_162).
    pub fn unwaive_violation(&mut self, violation: &str) -> R<String> {
        let board = self.board()?;
        let mut waivers = ticad_drc::waiver::parse_waivers(&board.waivers);
        let removed = ticad_drc::waiver_state::remove_waiver_by_target(&mut waivers, violation)
            .map_err(EngineError)?;
        ticad_drc::waiver::upgrade_legacy_waivers(board, &mut waivers);
        let key_str = ticad_drc::waiver_state::waiver_key_string(&removed);
        let encoded = ticad_drc::waiver::encode_waivers(&waivers);
        let op = ticad_core::Op::SetBoardPart(ticad_core::ops::BoardPart::Waivers(encoded));
        self.s_mut()?
            .apply_named("unwaive violation", vec![op])
            .map_err(|e| EngineError(e.0))?;
        self.invalidate_drc();
        Ok(format!("unwaived {key_str}"))
    }

    /// The newest snapshot of the open board.
    pub fn snapshot(&self) -> R<Arc<ticad_core::Snapshot>> {
        Ok(self.s()?.snapshot())
    }

    /// The newest checked snapshot with `Part::Index` and `Part::Connectivity` attached from
    /// the pipeline stages so `Route::begin_on` never rebuilds the copper index on this thread.
    fn route_snapshot(&self) -> R<Arc<ticad_core::Snapshot>> {
        let ix = self.item_index()?;
        let conn = self.connectivity()?;
        let snap = self.s()?.snapshot();
        if snap.index().is_some() && snap.connectivity().is_some() {
            return Ok(snap);
        }
        let mut s = (*snap).clone();
        if s.index().is_none() {
            s = s.with_part(s.rev, ticad_core::snapshot::Part::Index(ix.copper_arc()));
        }
        if s.connectivity().is_none() {
            s = s.with_part(s.rev, ticad_core::snapshot::Part::Connectivity(conn));
        }
        Ok(Arc::new(s))
    }

    /// `check.drc` on snapshot `snap`. The check runs as a foreground job on a worker. The report
    /// names the revision it checked when the board has moved on since.
    pub fn drc_at(&mut self, snap: &Arc<ticad_core::Snapshot>, region: Option<Rect>, limit: usize) -> R<String> {
        let t = std::time::Instant::now();
        let (out, mut note) = self.check_snapshot(snap, region, true)?;
        if let Some(notice) = &out.parity_notice {
            note = format!("{note} | {notice}");
        }
        self.drc_report(snap, region, limit, out, note, t.elapsed())
    }

    /// Order `out.all` identically to `check.drc`: new violations first, pre-existing second,
    /// preserving the stable `Found::key` order within each group.
    fn ordered_drc_found<'a>(&self, out: &'a pipeline::drc::DrcOut) -> Vec<&'a pipeline::drc::Found> {
        let mut v: Vec<&pipeline::drc::Found> = out.all.iter().collect();
        let old = |x: &pipeline::drc::Found| self.drc_baseline.as_ref().is_some_and(|s| s.contains(&x.violation_key));
        v.sort_by_key(|x| old(x));
        v
    }

    /// The reply text of a check of `snap` that found `out` in `dt`.
    fn drc_report(&mut self, snap: &Arc<ticad_core::Snapshot>, region: Option<Rect>, limit: usize, out: Arc<pipeline::drc::DrcOut>, note: String, dt: std::time::Duration) -> R<String> {
        self.drc_report_with(snap, region, limit, ticad_drc::ReportMode::All, out, note, dt)
    }

    #[allow(clippy::too_many_arguments)]
    fn drc_report_with(&mut self, snap: &Arc<ticad_core::Snapshot>, region: Option<Rect>, limit: usize, report: ticad_drc::ReportMode, out: Arc<pipeline::drc::DrcOut>, note: String, dt: std::time::Duration) -> R<String> {
        let prof = std::env::var_os("TICAD_PROF_DRC").is_some();
        if prof {
            eprintln!("drc: check {dt:?}");
        }
        let new_markers: Vec<markers::Marker> = out.all.iter().map(markers::Marker::from_found).collect();
        let store = self.drc_shared.update_markers(region, None, new_markers);
        self.publish_markers(snap.rev, store);
        let mut v = self.ordered_drc_found(&out);
        if report == ticad_drc::ReportMode::First {
            v = filter_first_found(v);
        }
        let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
        let mut open_count = 0usize;
        let mut waived_count = 0usize;
        for x in &v {
            if x.state == ticad_drc::ViolationState::Waived {
                waived_count += 1;
            } else {
                open_count += 1;
                *counts.entry(x.kind).or_default() += 1;
            }
        }
        let old = |x: &pipeline::drc::Found| self.drc_baseline.as_ref().is_some_and(|s| s.contains(&x.violation_key));
        let n_old = v.iter().filter(|x| x.state == ticad_drc::ViolationState::Open && old(x)).count();
        let split = if self.drc_baseline.is_some() {
            format!(" | {} new since the board was opened, {} pre-existing (leave those alone)", open_count.saturating_sub(n_old), n_old)
        } else {
            String::new()
        };
        // A check of an older snapshot says which revision it checked.
        let cur = self.s()?.rev();
        let moved = if cur != snap.rev { format!(" (for revision {}; the board is at revision {cur} now)", snap.rev) } else { String::new() };
        // Footprints whose library cannot be found or parsed (KiCad's lib_footprint_issues),
        // listed apart: the result depends on this machine's library tables.
        let lib_note = if region.is_none()
            && ticad_drc::DrcConfig::from_board(&snap.board)
                .is_enabled("lib_footprint_issues", ticad_drc::DrcMode::Batch)
            && !ticad_drc::config::is_ignored(&snap.board, "lib_footprint_issues")
        {
            out.library
                .as_ref()
                .map(|cmp| format_library_issues(&snap.board, cmp))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let waived_note = if waived_count > 0 { format!(" ({waived_count} waived)") } else { String::new() };
        let mut o = format!("DRC {open_count} violations in {:.0?}{moved}: {:?}{waived_note}{split}{note}\n{lib_note}", dt, counts);
        let cur_custom_rule_severities = if v.iter().any(|x| x.severity == ticad_drc::Severity::Warning && !x.rule.is_empty()) {
            parse_custom_rule_severities(&snap.board.custom_rules)
        } else {
            Default::default()
        };
        let waivers = ticad_drc::waiver::parse_waivers(&snap.board.waivers);
        for (i, x) in v.iter().filter(|x| x.kind != "unconnected_items").take(limit).enumerate() {
            let has_changed_override = if x.severity == ticad_drc::Severity::Warning {
                if let Some(cur) = snap
                    .board
                    .rules
                    .rule_severities
                    .get(x.kind)
                    .and_then(|s| ticad_drc::config::parse_severity(s))
                {
                    Some(cur) != self.initial_rule_severities.get(x.kind).copied()
                } else if !x.rule.is_empty() {
                    cur_custom_rule_severities
                        .get(&x.rule)
                        .is_some_and(|cur| Some(*cur) != self.initial_custom_rule_severities.get(&x.rule).copied())
                } else {
                    false
                }
            } else {
                false
            };
            let sev = if has_changed_override { " [warning]" } else { "" };
            let waived_tag = if x.state == ticad_drc::ViolationState::Waived {
                " [waived]".to_owned()
            } else if let Some(old_comment) =
                ticad_drc::waiver_state::invalidated_comment_for(&waivers, &snap.board, &x.violation_key)
            {
                if old_comment.is_empty() {
                    " [waiver invalidated]".to_owned()
                } else {
                    format!(" [waiver invalidated: {old_comment:?}]")
                }
            } else {
                String::new()
            };
            let _ = writeln!(
                o,
                "#{i}{}{}{} {} @{}{}{} :: {}",
                if old(x) { " [pre-existing]" } else { "" },
                sev,
                waived_tag,
                x.kind,
                x.pos,
                x.layer.map(|l| format!(" {l}")).unwrap_or_default(),
                match (x.required, x.actual) {
                    // Spoke counts are counts, not lengths.
                    (Some(r), Some(a)) if x.kind == "starved_thermal" => format!(" needs {r} spokes, has {a}"),
                    (Some(r), Some(a)) => {
                        let text = |v| ticad_drc::violation::fmt_non_length(x.kind, v).unwrap_or_else(|| mm(v));
                        format!(" need {} have {}", text(r), text(a))
                    }
                    _ => String::new(),
                },
                x.items.join(" | ")
            );
        }
        Ok(o)
    }
}

/// Keeps only the first violation of each check for each object, preserving the stable sort order.
fn filter_first_found(violations: Vec<&pipeline::drc::Found>) -> Vec<&pipeline::drc::Found> {
    let mut seen: std::collections::HashSet<(&'static str, &str)> = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(violations.len());
    for f in violations {
        let uuids = &f.violation_key.item_uuids;
        let use_uuids = !uuids.is_empty() && uuids.iter().all(|u| !u.is_empty());
        let keys: &[String] = if use_uuids { uuids } else { &f.items };
        let keep = keys.is_empty() || keys.iter().all(|k| !seen.contains(&(f.kind, k.as_str())));
        if keep {
            for k in keys {
                seen.insert((f.kind, k.as_str()));
            }
            out.push(f);
        }
    }
    out
}

impl Engine {
    /// The violations of `snap`'s board. An incremental check uses the result the pipeline
    /// published for `snap` when that is current; otherwise it re-checks the areas changed since
    /// the last cached result. A check of the whole board becomes the new cache.
    fn check_begin(&mut self, snap: &Arc<ticad_core::Snapshot>, region: Option<Rect>, incremental: bool) -> R<CheckStart> {
        if self.is_footprint_document() {
            return Ok(CheckStart::Ready(Arc::new(pipeline::drc::DrcOut::of_footprint(snap, region)), String::new()));
        }
        // TICAD_DRC = cpu | gpu | both | auto (default: GPU for large boards).
        let mode = std::env::var("TICAD_DRC").unwrap_or_else(|_| "auto".into());
        let incremental = incremental && region.is_none() && mode != "both" && mode != "gpu";
        let large = pipeline::drc::index_of(snap).copper().items.len() > 20_000 && region.is_none();
        let gpu_mode = mode == "gpu" || (mode == "auto" && large);
        // The stage's result, when it is current, is the same list a check would give (ARCH_DRC_001)
        // provided online and batch enables match.
        let same_enables = ticad_drc::DrcConfig::from_board(&snap.board).online_equals_batch();
        // The newest cached result, if it is for a revision no newer than `snap`, and the areas
        // changed since it.
        let auto_refilled_since = |rev: u64| -> bool {
            snap.stage(ticad_zone::job::KEY)
                .and_then(|s| s.downcast_ref::<ticad_zone::job::Stale>())
                .is_some_and(|st| st.filled_at.values().any(|&r| r > rev))
        };
        let from = match self.drc_shared.last().filter(|p| {
            p.rev <= snap.rev && (p.mode == ticad_drc::DrcMode::Batch || same_enables)
        }) {
            Some(p) if incremental && !auto_refilled_since(p.rev) => self.s()?.dirty_since(p.rev).map(|r| (p, r)),
            _ => None,
        };
        // A GPU copper search is not reused: its note depends on the device.
        if incremental
            && !gpu_mode
            && same_enables
            && !pipeline::drc::needs_library(&snap.board, region)
            && !pipeline::drc::needs_parity(&snap.board)
        {
            // The same note an incremental run from the cache would give (the reply is frozen).
            let note = from
                .as_ref()
                .map(|(p, r)| format!(" | incremental: {} areas re-checked, {} cached", r.len(), pipeline::drc::untouched(p, r).count()))
                .unwrap_or_default();
            if let Some(out) = self.drc_shared.online(snap) {
                self.drc_shared.keep(out.clone());
                return Ok(CheckStart::Ready(out, note));
            }
        }
        let full = from.is_none();
        // Copper search on the GPU for a whole-board check of a large board, or when asked for.
        if full && (mode == "gpu" || mode == "both" || (mode == "auto" && large)) {
            self.ensure_broadphase();
            self.drc_shared.set_dispatch(Some(self.drc_dispatch(&mode)));
        }
        let board_path = self.s()?.path.clone();
        let check = pipeline::drc::Check {
            snap: snap.clone(),
            board_path,
            region,
            from,
            epoch: self.drc_shared.epoch(),
            dispatch: self.drc_dispatch(&mode),
            diff: if mode == "both" { self.broadphase.clone() } else { None },
        };
        let jobs = self.jobs.clone().ok_or_else(|| EngineError("no pipeline for the open board".into()))?;
        let wrap = self.drc_task_wrap.clone();
        let handle = jobs.spawn_titled(
            ticad_core::jobs::JobClass::Foreground,
            "check.drc",
            "Running DRC",
            move |ctx| {
                let tasks = ctx.tasks();
                match wrap {
                    Some(w) => check.run(&*w(tasks)),
                    None => check.run(&tasks),
                }
            },
        );
        Ok(CheckStart::Running(handle))
    }

    /// The outcome of a check job: its result becomes the cache when it covered the whole board.
    fn check_end(&mut self, region: Option<Rect>, r: DrcJobResult) -> R<(Arc<pipeline::drc::DrcOut>, String)> {
        let (out, note) = match r {
            Some(Ok(Some(r))) => r,
            Some(Ok(None)) | None => return err("the DRC check was cancelled"),
            Some(Err(_)) => return err("the DRC check failed"),
        };
        if region.is_none() {
            self.drc_shared.keep(out.clone());
        }
        Ok((out, note))
    }

    fn check_snapshot(&mut self, snap: &Arc<ticad_core::Snapshot>, region: Option<Rect>, incremental: bool) -> R<(Arc<pipeline::drc::DrcOut>, String)> {
        match self.check_begin(snap, region, incremental)? {
            CheckStart::Ready(out, note) => Ok((out, note)),
            CheckStart::Running(h) => self.check_end(region, h.recv()),
        }
    }

    /// The DRC rules (or the zone fills) changed: forget the cached result, and run the online
    /// check again on the newest revision, since a result it published before this may be for the
    /// old rules.
    pub(crate) fn invalidate_drc(&self) {
        self.drc_shared.invalidate();
        if let Some(p) = &self.pipeline {
            p.rerun(pipeline::drc::KEY);
        }
    }

    /// Revision and violation keys of the last completed whole-board DRC run, if any.
    pub fn last_drc_result(&self) -> Option<(u64, std::collections::BTreeSet<String>)> {
        self.drc_shared.last().map(|out| (out.rev, out.all.iter().map(|f| f.key()).collect()))
    }

    /// Keys of every violation a full-board check reports now (for tests and differential runs).
    /// `incremental` runs the cached, incremental check; otherwise a full check.
    pub fn drc_keys(&mut self, incremental: bool) -> R<std::collections::BTreeSet<String>> {
        let snap = self.route_snapshot()?;
        let (out, _) = self.check_snapshot(&snap, None, incremental)?;
        Ok(out.all.iter().map(|f| f.key()).collect())
    }

    /// Keys of the violations the online DRC stage published for the current board, once it is
    /// current for the current rules; `None` while it is still running.
    pub fn online_drc_keys(&self) -> Option<std::collections::BTreeSet<String>> {
        let snap = self.snapshot().ok()?;
        let out = self.drc_shared.online(&snap)?;
        Some(out.all.iter().map(|f| f.key()).collect())
    }

    /// The dispatch table of the DRC copper search for a `TICAD_DRC` mode, over the device pool
    /// when one has been built. Under `auto` only the search of a large board (or of a re-check
    /// covering as much) goes to the GPU: on a medium one the CPU pool is as fast.
    fn drc_dispatch(&self, mode: &str) -> Arc<ticad_gpu::Dispatch> {
        use ticad_gpu::{ComputeMode, Dispatch, SizeClass};
        let mut d = Dispatch::new(self.pool.clone());
        d.set_mode(match mode {
            "gpu" => ComputeMode::On,
            "auto" => ComputeMode::Auto,
            // `cpu`, and `both`, whose GPU search is the separate differential.
            _ => ComputeMode::Off,
        });
        d.set(ticad_drc::broadphase_stage::BROADPHASE_STAGE, SizeClass::Medium, ticad_gpu::Path::Cpu);
        Arc::new(d)
    }

    // ------------------------------------------------------------------ view
    /// The DRC broadphase, created on first use. With a render device already set and no
    /// explicit `TICAD_COMPUTE_GPU`, compute shares that device (one GPU: one device);
    /// otherwise it takes the compute device from the shared adapter selection.
    pub fn ensure_broadphase(&mut self) -> Option<Arc<ticad_gpu::CapsuleBroadphase>> {
        if self.broadphase.is_none() {
            if self.pool.is_none() {
                self.pool = self.build_pool().map(Arc::new);
            }
            if let Some(q) = self.pool.as_ref().and_then(|p| p.compute.first()) {
                self.broadphase = Some(Arc::new(ticad_gpu::CapsuleBroadphase::with_queue(q.clone())));
            }
        }
        self.broadphase.clone()
    }

    /// The device pool. With a render device already set and no explicit `TICAD_COMPUTE_GPU`,
    /// compute shares that device; with `TICAD_COMPUTE_GPU` it runs on that adapter; with
    /// neither, the pool selects the render device and every other hardware GPU computes.
    fn build_pool(&self) -> Option<ticad_gpu::GpuPool> {
        use ticad_gpu::{device, GpuPool};
        let want = std::env::var("TICAD_COMPUTE_GPU").ok().filter(|s| !s.trim().is_empty());
        match (&self.gpu, want) {
            (Some(g), None) => {
                // A device set from outside (the UI's) still leaves the other hardware GPUs to
                // compute, as `GpuPool::open` does; with none, compute shares the render device.
                let others = match (&g.adapter_info, g.kind()) {
                    (Some(info), device::DeviceKind::Hardware) => device::open_other_hardware(info),
                    _ => Vec::new(),
                };
                Some(GpuPool::from_devices((g.device.clone(), g.queue.clone(), g.device_info.clone()), others))
            }
            (Some(g), Some(w)) => {
                let other = device::open(Some(&w)).ok()?;
                Some(GpuPool::from_devices((g.device.clone(), g.queue.clone(), g.device_info.clone()), vec![other]))
            }
            (None, _) => GpuPool::open().ok(),
        }
    }

    /// Use an existing GPU device (the UI shares its device with the engine).
    pub fn set_gpu(&mut self, gpu: Gpu) {
        self.gpu = Some(gpu);
        self.broadphase = None;
        self.pool = None;
        self.drc_shared.set_dispatch(None);
        self.scene = None;
    }

    /// Board scene on the GPU for the current revision (+ pending route).
    pub fn gpu_scene(&mut self) -> R<Arc<GpuScene>> {
        self.scene()
    }

    pub fn gpu(&mut self) -> R<Gpu> {
        if self.gpu.is_none() {
            let prefer = std::env::var("TICAD_GPU").ok();
            let gpu = Gpu::new(prefer.as_deref()).map_err(|e| EngineError(e.to_string()))?;
            eprintln!("{}", gpu.startup_summary());
            self.gpu = Some(gpu);
        }
        Ok(self.gpu.clone().unwrap())
    }

    fn scene(&mut self) -> R<Arc<GpuScene>> {
        if let Some(pipe) = self.s()?.pipeline()
            && self.board()?.auto_refill
        {
            let _ = pipe.wait_stage(ticad_zone::job::KEY, STAGE_WAIT);
        }
        let snap = self.s()?.snapshot();
        let rev = snap.rev;
        if let Some((r, b, s)) = &self.scene
            && *r == rev
            && Arc::ptr_eq(b, &snap.board)
            && !self.has_active_route()
        {
            return Ok(s.clone());
        }
        let gpu = self.gpu()?;
        // Include the pending route so the model sees what it is drawing.
        let mut b = (*snap.board).clone();
        for r in self.route.iter().chain(self.pair_route.iter().flat_map(|p| p.routes())) {
            r.tracks.iter().cloned().for_each(|t| {
                b.tracks.push(t);
            });
            r.vias.iter().cloned().for_each(|v| {
                b.vias.push(v);
            });
        }
        let s = Arc::new(gpu.upload(&Scene::build(&b, ticad_model::font::FontDb::system())));
        if !self.has_active_route() {
            self.scene = Some((rev, snap.board.clone(), s.clone()));
        }
        Ok(s)
    }

    /// Render `req` offscreen to an RGBA [`Image`] without running a command or encoding PNG.
    pub fn render_image(&mut self, req: &ViewRequest) -> R<ticad_render::Image> {
        let scene = self.scene()?;
        let gpu = self.gpu()?;
        let b = self.board()?;
        let v = req.resolve(b, &self.tokens);
        Ok(gpu.render(&scene, &v))
    }

    /// Render a view. Returns sidecar text + PNG.
    pub fn view(&mut self, req: &ViewRequest, markers: &[(Point, String)]) -> R<Reply> {
        let scene = self.scene()?;
        let gpu = self.gpu()?;
        let b = self.board()?;
        let mut req = req.clone();
        if req.active.is_none() {
            req.active = self.route_active_layer();
        }
        let v = req.resolve(b, &self.tokens);
        let mut img = gpu.render(&scene, &v);
        let step = if req.grid { overlay::draw_grid(&mut img, &v) } else { None };
        // Ratsnest lines for unrouted connections in view.
        for (p, label) in markers {
            overlay::draw_marker(&mut img, &v, (to_mm(p.x), to_mm(p.y)), [255, 255, 0], Some(label));
        }
        if let Some(head) = self.route_head() {
            overlay::draw_marker(&mut img, &v, (to_mm(head.x), to_mm(head.y)), [0, 255, 255], if req.labels { Some("head") } else { None });
        }
        let heat_note = if req.heat { Some(draw_heat(&mut img, &v, b)) } else { None };
        if req.labels {
            draw_labels(&mut img, &v, b);
        }
        let toks = self.tokens.tokens_for_px(img.width, img.height);
        let mut t = format!(
            "view center {:.3},{:.3} size {:.3}x{:.3} mm | {}x{} px ~{} tokens | 1px={:.4} mm",
            v.center_mm.0, v.center_mm.1, v.size_mm.0, v.size_mm.1, img.width, img.height, toks, v.mm_per_px()
        );
        if let Some(s) = step {
            let _ = write!(t, " | grid {s} mm, labels = absolute mm (x top, y left)");
        }
        let _ = write!(t, " | top-left {:.3},{:.3}", v.center_mm.0 - v.size_mm.0 / 2.0, v.center_mm.1 - v.size_mm.1 / 2.0);
        if let Some(a) = req.active {
            let _ = write!(t, " | active {a}");
        }
        if let Some(h) = heat_note {
            let _ = write!(t, " | {h}");
        }
        let png = img.to_png();
        self.last_view = Some(v);
        Ok(Reply { text: t, png: Some(png), warning: None, indicator: None, is_error: false })
    }

    pub fn view_simple(&mut self, center: Option<(f64, f64)>, size: Option<(f64, f64)>, tokens: Option<u32>, layers: LayerFilter, highlight: Option<&str>) -> R<Reply> {
        let hl = match highlight {
            Some(n) => Some(self.board()?.net(n).ok_or_else(|| EngineError(format!("no net '{n}'")))?.0),
            None => None,
        };
        let req = ViewRequest { center_mm: center, size_mm: size, tokens, layers, highlight_net: hl, ..Default::default() };
        self.view(&req, &[])
    }

    // ------------------------------------------------------------------ route mode
    pub fn route_begin(&mut self, from: &str, layer: Option<&str>, width: Option<f64>, net: Option<&str>) -> R<Reply> {
        self.route_begin_on(from, layer, width, net, false)
    }

    /// [`Engine::route_begin`]; `single` routes one leg of a differential pair alone, at the
    /// pair's width and with the partner held (REQ_RTE_049).
    pub fn route_begin_on(&mut self, from: &str, layer: Option<&str>, width: Option<f64>, net: Option<&str>, single: bool) -> R<Reply> {
        let layer = match layer {
            Some(l) => Some(self.layer(l)?),
            None => None,
        };
        let snap = self.route_snapshot()?;
        let b = &snap.board;
        let start = if let Some(pt) = ticad_model::guides::resolve_ref_point(b, from).map_err(EngineError)? {
            Start::Point { at: pt, layer: layer.unwrap_or(LayerId::F_CU), net }
        } else if let Some((x, y)) = parse_xy(from) {
            Start::Point { at: Point::mm(x, y), layer: layer.unwrap_or(LayerId::F_CU), net }
        } else {
            Start::Pad(from.trim_start_matches('@'))
        };
        let begin = if single { Route::begin_leg } else { Route::begin_on };
        let mut r = begin(snap.clone(), start, layer, width.map(mm_f64), self.route_settings.clone()).map_err(|e| EngineError(e.0))?;
        // With no explicit layer, prefer one shared with the nearest unrouted target pad
        // (e.g. a THT start pad going to an SMD pad on the bottom).
        if layer.is_none() && r.start_pad.is_some() {
            let conn = self.connectivity()?;
            r.prefer_shared_start_layer(&conn);
            if r.is_single_leg() {
                r.refresh_sizes(b);
            }
        }
        let msg = format!(
            "route started at {} on {} net [{}] width {} via {}/{}{}",
            r.head,
            r.layer,
            b.net_name(r.net),
            mm(r.width),
            mm(r.via_size),
            mm(r.via_drill),
            self.route_targets(b, &r)?
        );
        self.pair_route = None;
        self.route = Some(r);
        self.route_reply(msg, false)
    }

    fn route_targets(&self, b: &Board, r: &Route) -> R<String> {
        // Nearest unrouted targets on this net.
        let conn = self.connectivity()?;
        let mut t: Vec<(f64, String)> = conn
            .ratsnest
            .iter()
            .filter(|e| e.net == r.net)
            .flat_map(|e| [(e.a, e.a_item), (e.b, e.b_item)])
            .filter(|(p, _)| *p != r.start)
            .map(|(p, it)| (p.dist(r.head), self.anchor_name(b, it, p)))
            .collect();
        t.sort_by(|a, b| a.0.total_cmp(&b.0));
        t.dedup_by(|a, b| a.1 == b.1);
        if t.is_empty() {
            return Ok(" | net fully connected".into());
        }
        Ok(format!(" | targets: {}", t.iter().take(4).map(|(d, n)| format!("{n} ({:.2}mm)", d / 1e6)).collect::<Vec<_>>().join(", ")))
    }

    /// The reply of a route step, with the uncoupled lengths when the routed net is a leg of a
    /// differential pair (REQ_RTE_050). They travel beside the reply text, which stays as it is
    /// (empty for an accepted terse step).
    fn route_reply(&mut self, msg: String, is_error: bool) -> R<Reply> {
        let mut reply = self.route_view_reply(msg, is_error)?;
        if let Some(r) = &self.route
            && let Some(readout) = r.leg_readout(&*self.snapshot()?, &[])
        {
            add_note(&mut reply, readout.reply_line());
        }
        Ok(reply)
    }

    fn route_view_reply(&mut self, msg: String, is_error: bool) -> R<Reply> {
        if !is_error {
            self.persist_route_to_journal();
        }
        if self.route_image.terse && !is_error {
            let Some(h) = self.route_head() else { return Ok(Reply { text: String::new(), png: None, warning: None, indicator: None, is_error }) };
            if !self.route_image.enabled {
                return Ok(Reply { text: String::new(), png: None, warning: None, indicator: None, is_error });
            }
            let (sz, px) = (self.route_image.size_mm, self.route_image.terse_px.max(1));
            let req = ViewRequest {
                center_mm: Some((to_mm(h.x), to_mm(h.y))),
                size_mm: Some((sz, sz)),
                px: Some((px, px)),
                layers: LayerFilter::Copper,
                grid: false,
                labels: false,
                ..Default::default()
            };
            let png = self.view(&req, &[])?.png;
            return Ok(Reply { text: String::new(), png, warning: None, indicator: None, is_error });
        }
        if !self.route_image.enabled {
            return Ok(Reply { text: msg, png: None, warning: None, indicator: None, is_error });
        }
        let head = self.route_head();
        let mut rep = match head {
            Some(h) => {
                let sz = self.route_image.size_mm;
                let req = ViewRequest { center_mm: Some((to_mm(h.x), to_mm(h.y))), size_mm: Some((sz, sz)), tokens: Some(self.route_image.tokens), layers: LayerFilter::Copper, ..Default::default() };
                self.view(&req, &[])?
            }
            None => Reply::default(),
        };
        rep.text = format!("{msg}\n{}", rep.text);
        rep.is_error = is_error;
        Ok(rep)
    }

    pub fn route_to(&mut self, x: f64, y: f64) -> R<Reply> {
        self.route_to_pt(Point::mm(x, y))
    }

    pub fn route_to_pad(&mut self, spec: &str) -> R<Reply> {
        if self.pair_route.is_some() {
            return self.pair_step(|p| p.to_pads(spec));
        }
        let b = self.board()?;
        // Several pads share the number (e.g. a switch's two "1" pads): without /K, the nearest.
        let all = b.find_pads(spec);
        let (fi, pi) = match (&self.route, all.len()) {
            (Some(r), n) if n > 1 => *all.iter().min_by_key(|(f, p)| b.footprints[*f].pads[*p].pos.dist(r.head) as i64).unwrap(),
            _ => b.find_pad(spec).ok_or_else(|| EngineError(format!("no pad '{spec}'")))?,
        };
        let pad = &b.footprints[fi].pads[pi];
        let p = pad.pos;
        let cur = self.route.as_ref().map(|r| r.layer);
        if let Some(cur) = cur
            && !pad.layers.contains(cur) {
                let on: Vec<String> = pad.layers.copper().iter().map(|l| l.name()).collect();
                return Ok(Reply::error(format!(
                    "pad {spec} is on {} but the route is on {cur}: route_via to its layer first (not moved)",
                    on.join("+")
                )));
            }
        self.route_to_pt(p)
    }

    pub fn route_to_pt(&mut self, p: Point) -> R<Reply> {
        if self.pair_route.is_some() {
            return self.pair_step(|pair| pair.to(p));
        }
        let ix = self.item_index()?;
        let idx = ix.copper();
        let s = self.session.as_ref().unwrap();
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route (route_begin first)".into()))?;
        let out = r.to(&s.board, idx, p);
        self.outcome_reply(out)
    }

    /// Follow a board edge, flex outline, or existing route at `offset_nm` from the active
    /// route's head to the projection of the cursor (`x`/`y` or `to`) onto the offset curve.
    pub fn route_follow(&mut self, item: &str, offset_nm: Nm, x: Option<Nm>, y: Option<Nm>, to: Option<&str>) -> R<Reply> {
        let cursor = match (x, y, to) {
            (Some(cx), Some(cy), None) => Point::new(cx, cy),
            (None, None, Some(spec)) => {
                if let Some((cx, cy)) = parse_xy_mm(spec) {
                    Point::mm(cx, cy)
                } else {
                    let b = self.board()?;
                    let (fi, pi) = b
                        .find_pad(spec)
                        .ok_or_else(|| EngineError(format!("route.follow: invalid cursor target '{spec}'")))?;
                    b.footprints[fi].pads[pi].pos
                }
            }
            _ => return Ok(Reply::error("route.follow needs x and y, or to")),
        };
        let ix = self.item_index()?;
        let idx = ix.copper();
        let s = self.session.as_ref().unwrap();
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route (route_begin first)".into()))?;
        let out = r.follow(&s.board, idx, item, offset_nm, cursor).map_err(|e| EngineError(e.0))?;
        self.outcome_reply(out)
    }

    /// Like `route_to`, but if only other nets' unlocked tracks block the segment, shove them:
    /// rip them up, place the segment, re-route the broken connections around it, and apply
    /// everything as one undo step (or reject if any repair fails).
    pub fn route_to_shove(&mut self, x: f64, y: f64) -> R<Reply> {
        let target = Point::mm(x, y);
        if self.pair_route.is_some() {
            return self.pair_shove_to(target);
        }
        let ix = self.item_index()?;
        let idx = ix.copper();
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route".into()))?;
        // A single leg never moves its partner, whether pushed or ripped up.
        let b = r.held_board(&self.session.as_ref().unwrap().board).into_owned();
        let first = r.to(&b, idx, target);
        if matches!(first, Outcome::Accepted { .. }) {
            return self.outcome_reply(first);
        }
        // First: push the blocking tracks aside (their ends stay put, so nothing disconnects).
        let seg = Track { geom: TrackGeom::Segment { a: r.head, b: target }, width: r.width, layer: r.layer, net: r.net, locked: false, uuid: String::new() };
        let mut push_note = String::new();
        let shove_opts = ticad_route::shove::ShoveOptions { max_lines: 6, shove_vias: r.settings.shove_vias };
        match ticad_route::shove::push_with_options(&b, &r.tracks, &r.vias, &seg, shove_opts) {
            Err(why) => push_note = format!("push not possible ({why}); "),
            Ok(p) if !p.removed.is_empty() || !p.removed_vias.is_empty() => {
                let mut ops: Vec<Op> = p.removed.iter().map(|u| Op::RemoveTrack { uuid: u.clone() }).collect();
                ops.extend(p.removed_vias.iter().map(|u| Op::RemoveVia { uuid: u.clone() }));
                ops.extend(p.added.iter().cloned().map(Op::AddTrack));
                ops.extend(p.added_vias.iter().cloned().map(Op::AddVia));
                self.apply(ops)?;
                let snap2 = self.route_snapshot()?;
                let ix2 = self.item_index()?;
                let idx2 = ix2.copper();
                let b2 = self.session.as_ref().unwrap().board.clone();
                let r = self.route.as_mut().unwrap();
                r.set_snapshot(snap2);
                let o = r.to(&b2, idx2, target);
                if matches!(o, Outcome::Accepted { .. }) {
                    let names: Vec<String> = p.nets.iter().map(|n| b2.net_name(*n).to_owned()).collect();
                    let (head, lyr) = (r.head, r.layer);
                    return self.route_reply(
                        format!(
                            "PUSHED {} line(s){} of [{}] aside ({} track(s) replaced by {}); head {} on {}",
                            p.lines,
                            if p.added_vias.is_empty() { String::new() } else { format!(" and {} via(s)", p.added_vias.len()) },
                            names.join(", "),
                            p.removed.len(),
                            p.added.len(),
                            head,
                            lyr
                        ),
                        false,
                    );
                }
                // The segment still does not fit: take the push back and try rip-and-reroute.
                let _ = self.undo();
                push_note = "push did not make room; ".into();
            }
            _ => {}
        }
        let r = self.route.as_mut().unwrap();
        let prim = Prim::cap(r.head, target, r.width / 2);
        let reject = |this: &mut Self, note: &str| -> R<Reply> {
            let mut rep = this.outcome_reply(first.clone())?;
            if !note.is_empty() {
                rep.text = format!("{}\n{}", note.trim_end_matches("; "), rep.text);
            }
            Ok(rep)
        };
        let Some(blockers) = r.movable_blockers(&b, idx, &prim) else {
            return reject(self, &push_note);
        };
        if blockers.is_empty() {
            return reject(self, &push_note);
        }
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        // Board with the blockers removed.
        let mut b2 = b.clone();
        let removed: Vec<Track> = blockers.iter().map(|&t| b.tracks[t as usize].clone()).collect();
        let uuids: std::collections::HashSet<&str> = removed.iter().map(|t| t.uuid.as_str()).collect();
        b2.tracks.retain(|t| !uuids.contains(t.uuid.as_str()));
        let (r2, o2) = install_carrying_uuids(&jobs, || {
            let idx2 = ticad_geom::CopperIndex::build(&b2);
            let mut r2 = r.clone();
            let o2 = r2.to(&b2, &idx2, target);
            (r2, o2)
        });
        if !matches!(o2, Outcome::Accepted { .. }) {
            return reject(self, &push_note);
        }
        // Repair the connections the rip-up broke, with our route as an obstacle.
        let nets: std::collections::BTreeSet<NetId> = removed.iter().map(|t| t.net).collect();
        // Where what stays of the ripped lines may end up leading nowhere.
        let loose = ticad_route::finish::stub_points(&b, &uuids.iter().map(|u| u.to_string()).collect(), &Default::default());
        let before: usize = self.connectivity()?.ratsnest.iter().filter(|e| nets.contains(&e.net)).count();
        let (repairs, stubs, stub_vias, after) = install_carrying_uuids(&jobs, || {
            let mut b3 = b2.clone();
            for t in &r2.tracks {
                b3.tracks.push(t.clone());
            }
            for v in &r2.vias {
                b3.vias.push(v.clone());
            }
            let mut repairs: Vec<Op> = Vec::new();
            for _ in 0..2 {
                let edges: Vec<_> = ticad_conn::ratsnest(&b3).into_iter().filter(|e| nets.contains(&e.net)).collect();
                if edges.len() <= before {
                    break;
                }
                for e in edges {
                    let idx3 = ticad_geom::CopperIndex::build(&b3);
                    let layer = removed.iter().find(|t| t.net == e.net).map(|t| t.layer).unwrap_or(LayerId::F_CU);
                    let net_name = b3.net_name(e.net).to_owned();
                    let start = match e.a_item {
                        ItemRef::Pad { fp, pad } => format!("{}.{}", b3.footprints[fp as usize].reference, b3.footprints[fp as usize].pads[pad as usize].number),
                        _ => String::new(),
                    };
                    let begin = if start.is_empty() {
                        Route::begin(&b3, &idx3, Start::Point { at: e.a, layer, net: Some(&net_name) }, Some(layer), None)
                    } else {
                        Route::begin(&b3, &idx3, Start::Pad(&start), None, None)
                    };
                    let Ok(mut rr) = begin else { continue };
                    let tl = idx3.items.iter().find(|it| it.item == e.b_item).map(|it| it.layers.copper()).unwrap_or(LayerSet::single(layer));
                    if ticad_route::auto::autoroute(&b3, &idx3, &mut rr, e.b, tl, &Default::default()).is_ok() {
                        for op in rr.commit_ops() {
                            match &op {
                                Op::AddTrack(t) => {
                                    b3.tracks.push(t.clone());
                                }
                                Op::AddVia(v) => {
                                    b3.vias.push(v.clone());
                                }
                                _ => {}
                            }
                            repairs.push(op);
                        }
                    }
                }
            }
            // The repairs may not have rejoined every loose end: drop the dead copper.
            let mut b_check = b3;
            ticad_route::finish::prune_stubs(&mut b_check, loose.clone());
            let kept: std::collections::HashSet<&str> = b_check.tracks.iter().map(|t| t.uuid.as_str()).chain(b_check.vias.iter().map(|v| v.uuid.as_str())).collect();
            repairs.retain(|op| match op {
                Op::AddTrack(t) => kept.contains(t.uuid.as_str()),
                Op::AddVia(v) => kept.contains(v.uuid.as_str()),
                _ => true,
            });
            let stubs: Vec<String> = b2.tracks.iter().filter(|t| !kept.contains(t.uuid.as_str())).map(|t| t.uuid.clone()).collect();
            let stub_vias: Vec<String> = b2.vias.iter().filter(|v| !kept.contains(v.uuid.as_str())).map(|v| v.uuid.clone()).collect();
            b_check.tracks.retain(|t| !r2.tracks.iter().any(|x| x.uuid == t.uuid));
            b_check.vias.retain(|v| !r2.vias.iter().any(|x| x.uuid == v.uuid));
            let after: usize = ticad_conn::ratsnest(&b_check).iter().filter(|e| nets.contains(&e.net)).count();
            (repairs, stubs, stub_vias, after)
        });
        if after > before {
            let r = self.route.as_ref().unwrap();
            let _ = r;
            let mut rep = self.outcome_reply(first)?;
            rep.text = format!("SHOVE FAILED ({push_note}could not re-route {} connection(s) of the pushed nets)\n{}", after - before, rep.text);
            return Ok(rep);
        }
        let mut ops: Vec<Op> = removed.iter().map(|t| Op::RemoveTrack { uuid: t.uuid.clone() }).collect();
        ops.extend(stubs.into_iter().map(|uuid| Op::RemoveTrack { uuid }));
        ops.extend(stub_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
        let n_rep = repairs.len();
        ops.extend(repairs);
        self.apply(ops)?;
        let snap2 = self.route_snapshot()?;
        let r_mut = self.route.as_mut().unwrap();
        *r_mut = r2;
        r_mut.set_snapshot(snap2);
        let names: Vec<String> = nets.iter().map(|n| b.net_name(*n).to_owned()).collect();
        let head = self.route.as_ref().unwrap().head;
        let lyr = self.route.as_ref().unwrap().layer;
        self.route_reply(format!("SHOVED ({push_note}ripped and re-routed instead): ripped {} track(s) of [{}], re-routed with {} item(s); head {} on {}", removed.len(), names.join(", "), n_rep, head, lyr), false)
    }

    pub fn route_via(&mut self, layer: Option<&str>) -> R<Reply> {
        self.route_via_with_structure(layer, None)
    }

    pub fn route_via_with_structure(
        &mut self,
        layer: Option<&str>,
        structure: Option<&str>,
    ) -> R<Reply> {
        let explicit = layer.map(str::trim).filter(|s| !s.is_empty());
        let l = match explicit {
            Some(name) => Some(self.layer(name)?),
            None => None,
        };
        if let Some(pair) = &self.pair_route {
            let target = match l {
                Some(id) => id,
                None => self
                    .board()?
                    .route_layer_pairs
                    .toggle_target(pair.layer())
                    .ok_or_else(|| EngineError("no target layer given and no layer pair is active".into()))?,
            };
            return self.pair_step(|p| match structure.map(str::trim).filter(|n| !n.is_empty()) {
                Some(name) => p.via_structure(target, name),
                None => p.via(target),
            });
        }
        let ix = self.item_index()?;
        let idx = ix.copper();
        let s = self.session.as_ref().unwrap();
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route".into()))?;
        let target = match l {
            Some(id) => id,
            None => s
                .board
                .route_layer_pairs
                .toggle_target(r.layer)
                .ok_or_else(|| EngineError("no target layer given and no layer pair is active".into()))?,
        };
        let out = match structure.map(str::trim).filter(|n| !n.is_empty()) {
            Some(name) => r.via_structure(&s.board, idx, target, name),
            None => r.via(&s.board, idx, target),
        };
        self.outcome_reply(out)
    }

    pub fn define_via_structure(&mut self, name: &str, selected_uuids: &[String]) -> R<String> {
        let b = self.board()?;
        let st = ticad_route::via_structure::define_from_selection(b, name, selected_uuids)
            .map_err(EngineError)?;
        let kind_label = match st.kind() {
            ticad_model::via_structure::ViaStructureKind::Single => "single",
            ticad_model::via_structure::ViaStructureKind::Pair => "pair",
        };
        let n_ret = st.return_vias.len();
        let n_trk = st.tracks.len();
        let n_void = st.voids.len();
        let mut next = b.via_structures.clone();
        next.insert(st);
        self.apply(vec![Op::SetBoardPart(ticad_core::ops::BoardPart::ViaStructures(next))])?;
        Ok(format!(
            "defined {kind_label} via structure '{name}' ({n_ret} return via(s), {n_trk} track(s), {n_void} void(s))"
        ))
    }

    /// `reply` with what the route's layer changes reported about return paths, which even a
    /// terse reply carries (REQ_RTE_174).
    fn with_step_notes(&mut self, mut reply: Reply) -> Reply {
        for note in self.route.iter_mut().flat_map(|r| r.take_step_notes()) {
            add_note(&mut reply, note);
        }
        reply
    }

    fn outcome_reply(&mut self, out: Outcome) -> R<Reply> {
        let b = &self.session.as_ref().unwrap().board;
        let r = self.route.as_ref().unwrap();
        match out {
            Outcome::Accepted { head, reached_pad } => {
                let mut m = format!("ACCEPT head {} on {}", head, r.layer);
                if let Some(p) = reached_pad {
                    let _ = write!(m, " | reached pad {p} (route_commit to finish)");
                }
                let vios = r.last_step_violations();
                if !vios.is_empty() {
                    let names: Vec<&str> = vios.iter().map(|v| v.what.as_str()).collect();
                    let _ = write!(m, " | {} violation(s) marked: {}", vios.len(), names.join("; "));
                }
                let reply = self.route_reply(m, false)?;
                Ok(self.with_step_notes(reply))
            }
            Outcome::Rejected { blocker, furthest } => {
                let mut m = format!("REJECT: {}", blocker.what);
                if blocker.required > 0 {
                    let _ = write!(m, " needs {} clearance, would be {}", mm(blocker.required), mm(blocker.actual));
                }
                let _ = write!(m, " | furthest legal point {furthest} | head stays {} on {}", r.head, r.layer);
                let _ = b;
                Ok(self.route_reply(m, true)?)
            }
        }
    }

    /// Auto-route (walkaround A*) from the head to a pad ("R12.1") or point ("x,y").
    pub fn route_auto(&mut self, target: &str) -> R<Reply> {
        let ix = self.item_index()?;
        let idx = ix.copper();
        let b = &self.session.as_ref().unwrap().board;
        let (pt, layers) = if let Some(pt) = ticad_model::guides::resolve_ref_point(b, target).map_err(EngineError)? {
            let l = self.route.as_ref().map(|r| r.layer).unwrap_or(LayerId::F_CU);
            (pt, LayerSet::single(l))
        } else if let Some((x, y)) = parse_xy(target) {
            let l = self.route.as_ref().map(|r| r.layer).unwrap_or(LayerId::F_CU);
            (Point::mm(x, y), LayerSet::single(l))
        } else {
            let spec = target.trim_start_matches('@');
            let (fi, pi) = b.find_pad(spec).ok_or_else(|| EngineError(format!("no pad '{spec}'")))?;
            let p = &b.footprints[fi].pads[pi];
            (p.pos, p.layers.copper())
        };
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route (route_begin first)".into()))?;
        let t = std::time::Instant::now();
        let o = ticad_route::auto::AutoOptions { layers: self.auto_layers.clone(), ..Default::default() };
        let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
        let auto = install_carrying_uuids(&jobs, || ticad_route::auto::autoroute(b, idx, r, pt, layers, &o));
        match auto {
            Ok(steps) => {
                let vias = steps.iter().filter(|s| matches!(s, ticad_route::auto::Step::Via(_))).count();
                let reached = r.pad_at(b, r.head);
                let m = format!(
                    "AUTO: {} steps ({} vias) in {:.0?}; head {} on {}{}",
                    steps.len(),
                    vias,
                    t.elapsed(),
                    r.head,
                    r.layer,
                    reached.map(|p| format!(" | reached pad {p} (commit with .)")).unwrap_or_default()
                );
                let reply = self.route_reply(m, false)?;
                Ok(self.with_step_notes(reply))
            }
            Err(e) => self.route_reply(format!("AUTO FAILED: {e}"), true),
        }
    }

    /// Auto-route one connection several ways in parallel; rank and show them overlaid.
    pub fn route_variants(&mut self, from: &str, to: &str, count: usize) -> R<Reply> {
        use rayon::prelude::*;
        use ticad_route::auto::AutoOptions;
        let ix = self.item_index()?;
        let idx = ix.copper();
        let b = &self.session.as_ref().unwrap().board;
        let (tf, tp) = b.find_pad(to.trim_start_matches('@')).ok_or_else(|| EngineError(format!("no pad '{to}'")))?;
        let target = &b.footprints[tf].pads[tp];
        let (sf, sp) = b.find_pad(from.trim_start_matches('@')).ok_or_else(|| EngineError(format!("no pad '{from}'")))?;
        let start_layers: Vec<LayerId> = b.footprints[sf].pads[sp].layers.copper().iter().collect();
        let mut params = Vec::new();
        for &l in &start_layers {
            for (via, bend, pitch) in [(3e6, 3e5, 50_000), (1e6, 1e5, 50_000), (1e7, 6e5, 50_000), (3e6, 0.0, 100_000), (6e5, 3e5, 25_000)] {
                params.push((l, AutoOptions { via_cost: via, bend_cost: bend, pitch, layers: self.auto_layers.clone(), ..Default::default() }));
            }
        }
        params.truncate(count.max(1) * 2);
        let from_spec = from.trim_start_matches('@').to_owned();
        let jobs = self.jobs.clone().unwrap_or_else(shared_jobs);
        let mut found: Vec<(f64, usize, usize, Route)> = install_carrying_uuids(&jobs, || {
            params
                .par_iter()
                .filter_map(|(l, o)| {
                    let mut r = Route::begin(b, idx, Start::Pad(&from_spec), Some(*l), None).ok()?;
                    let steps = ticad_route::auto::autoroute(b, idx, &mut r, target.pos, target.layers.copper(), o).ok()?;
                    let len: f64 = r.tracks.iter().map(|t| {
                        let (a, e) = t.endpoints();
                        a.dist(e)
                    }).sum();
                    let vias = r.vias.len();
                    let _ = steps;
                    Some((len, vias, r.tracks.len(), r))
                })
                .collect()
        });
        // Rank: length + via penalty; drop duplicates.
        found.sort_by(|a, c| (a.0 + a.1 as f64 * 2e6).total_cmp(&(c.0 + c.1 as f64 * 2e6)));
        found.dedup_by(|a, c| a.3.tracks.iter().map(|t| t.endpoints()).collect::<Vec<_>>() == c.3.tracks.iter().map(|t| t.endpoints()).collect::<Vec<_>>());
        found.truncate(count.max(1));
        if found.is_empty() {
            return Ok(Reply::error(format!("no route found from {from} to {to}")));
        }
        let mut txt = format!("{} variants {from} -> {to} (pick with route_pick N / 'pick N'):\n", found.len());
        for (i, (len, vias, segs, r)) in found.iter().enumerate() {
            txt.push_str(&format!("  {i}: {:.2} mm, {vias} vias, {segs} segments, ends on {}\n", len / 1e6, r.layer));
        }
        // One image: board + every variant drawn in its own colour, labelled.
        let mut bb = Rect::from_points(b.footprints[sf].pads[sp].pos, target.pos);
        for (_, _, _, r) in &found {
            for t in &r.tracks {
                bb = bb.union(&ticad_model::geom::track_bbox(t));
            }
        }
        let bb = bb.inflate(1_500_000);
        let req = ViewRequest { center_mm: Some((to_mm(bb.center().x), to_mm(bb.center().y))), size_mm: Some((to_mm(bb.width()), to_mm(bb.height()))), tokens: Some(900), layers: LayerFilter::Copper, ..Default::default() };
        self.variants = found.into_iter().map(|f| f.3).collect();
        let scene = self.scene()?;
        let gpu = self.gpu()?;
        let v = req.resolve(&self.session.as_ref().unwrap().board, &self.tokens);
        let mut img = gpu.render(&scene, &v);
        overlay::draw_grid(&mut img, &v);
        const COLS: [[u8; 3]; 6] = [[255, 255, 0], [0, 255, 255], [255, 0, 255], [120, 255, 120], [255, 160, 60], [200, 200, 255]];
        for (i, r) in self.variants.iter().enumerate() {
            let c = COLS[i % COLS.len()];
            for t in &r.tracks {
                let (a, e) = t.endpoints();
                let (pa, pe) = (v.mm_to_px(to_mm(a.x), to_mm(a.y)), v.mm_to_px(to_mm(e.x), to_mm(e.y)));
                let n = ((pe.0 - pa.0).abs().max((pe.1 - pa.1).abs()) as usize).max(1);
                for k in 0..=n {
                    let f = k as f64 / n as f64;
                    let (x, y) = (pa.0 + (pe.0 - pa.0) * f, pa.1 + (pe.1 - pa.1) * f);
                    for d in -1..=1i64 {
                        img.put(x as i64 + d, y as i64, c, 0.9);
                        img.put(x as i64, y as i64 + d, c, 0.9);
                    }
                }
            }
            if let Some(t) = r.tracks.get(r.tracks.len() / 2) {
                let (a, _) = t.endpoints();
                let p = v.mm_to_px(to_mm(a.x), to_mm(a.y));
                overlay::draw_label(&mut img, p.0 as i64 + 4, p.1 as i64 - 10, &i.to_string(), c, 2);
            }
        }
        Ok(Reply { text: txt, png: Some(img.to_png()), warning: None, indicator: None, is_error: false })
    }

    /// Make variant `i` the active route (review, then commit).
    pub fn route_pick(&mut self, i: usize) -> R<Reply> {
        if i >= self.variants.len() {
            return Err(EngineError(format!("no variant {i} ({} available)", self.variants.len())));
        }
        let r = self.variants.swap_remove(i);
        self.variants.clear();
        self.pair_route = None;
        self.route = Some(r);
        self.route_reply(format!("variant {i} is now the active route; commit with route_commit / '.'"), false)
    }

    pub fn route_undo(&mut self, n: usize) -> R<Reply> {
        if self.pair_route.is_some() {
            return self.pair_undo(n);
        }
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route".into()))?;
        let k = r.undo(n);
        let m = format!("undid {k} step(s); head {} on {}", r.head, r.layer);
        self.route_reply(m, false)
    }

    pub fn route_commit(&mut self) -> R<String> {
        if self.pair_route.is_some() {
            return self.pair_commit();
        }
        if self.route.as_ref().is_some_and(|r| r.pending_len() == 0) {
            return Err(EngineError("nothing to commit: the route has no segments yet (add with route_to, or route_abort)".into()));
        }
        let r = self.route.take().ok_or_else(|| EngineError("no active route".into()))?;
        let n = r.pending_len();
        let net = r.net;
        if let Err(e) = self.apply(r.commit_ops()) {
            self.route = Some(r);
            return Err(e);
        }
        self.clear_tool_state_in_journal();
        let conn = self.connectivity()?;
        let rem = conn.ratsnest.iter().filter(|e| e.net == net).count();
        let total = conn.ratsnest.len();
        let b = self.board()?;
        Ok(format!("committed {n} step(s) on [{}]; net unrouted: {rem}; board unrouted: {total}", b.net_name(net)))
    }

    pub fn route_abort(&mut self) -> R<String> {
        if let Some(p) = self.pair_route.take() {
            self.clear_tool_state_in_journal();
            return Ok(format!("route aborted ({} pending steps discarded)", p.pending_len()));
        }
        Ok(match self.route.take() {
            Some(r) => {
                self.clear_tool_state_in_journal();
                format!("route aborted ({} pending steps discarded)", r.pending_len())
            }
            None => "no active route".into(),
        })
    }
}

/// "12.4,8.1" or "12.4 8.1" -> (x, y)
pub fn parse_xy(s: &str) -> Option<(f64, f64)> {
    let mut it = s.split([',', ' ']).filter(|t| !t.is_empty());
    let x = it.next()?.parse().ok()?;
    let y = it.next()?.parse().ok()?;
    Some((x, y))
}

fn parse_xy_mm(s: &str) -> Option<(f64, f64)> {
    let mut it = s.split([',', ' ']).filter(|t| !t.is_empty());
    let a = it.next()?.trim();
    let b = it.next()?.trim();
    if it.next().is_some() {
        return None;
    }
    let x = a.strip_suffix("mm").unwrap_or(a).trim().parse().ok()?;
    let y = b.strip_suffix("mm").unwrap_or(b).trim().parse().ok()?;
    Some((x, y))
}

/// Number of unrouted connections.
pub fn unrouted_count(b: &Board) -> usize {
    run_in_pool(|| ticad_conn::ratsnest(b).len())
}

/// Nets of every unrouted connection (one entry per connection).
pub fn ratsnest_nets(b: &Board) -> Vec<NetId> {
    run_in_pool(|| ticad_conn::ratsnest(b).into_iter().map(|e| e.net).collect())
}

/// A copper index with a convenience DRC query (keeps dependents off the geometry crates).
pub struct CopperIndexHandle(pub ticad_geom::CopperIndex);

impl CopperIndexHandle {
    pub fn build(b: &Board) -> Self {
        CopperIndexHandle(run_in_pool(|| ticad_geom::CopperIndex::build(b)))
    }
    /// Clearance/short violations that involve tracks or vias of the given nets
    /// (zone fills excluded: they would be refilled).
    pub fn clearance_errors_on(&self, b: &Board, nets: &[String]) -> usize {
        let ids: Vec<NetId> = nets.iter().filter_map(|n| b.net(n)).collect();
        ticad_drc::copper_clearance(b, &self.0, &Default::default())
            .into_iter()
            .filter(|v| !v.items.iter().any(|i| matches!(i, ItemRef::ZoneFill { .. })))
            .filter(|v| {
                v.items.iter().any(|i| match i {
                    ItemRef::Track(t) => ids.contains(&b.tracks[*t as usize].net),
                    ItemRef::Via(t) => ids.contains(&b.vias[*t as usize].net),
                    _ => false,
                })
            })
            .count()
    }
}

pub use place_auto::density::HeatGrid;

/// Pad numbers (once a pad is big enough on screen to hold its label) and reference
/// designators for both board sides (once the footprint is big enough), so a model can tell
/// pads apart from the image alone.
fn draw_labels(img: &mut ticad_render::Image, v: &ticad_render::View, b: &Board) {
    let mmpp = v.mm_per_px();
    let (iw, ih) = (img.width as f64, img.height as f64);
    let on = |x: f64, y: f64| {
        let (px, py) = v.mm_to_px(x, y);
        (px >= 0.0 && py >= 0.0 && px < iw && py < ih).then_some((px, py))
    };
    for f in &b.footprints {
        let fb = f.pads.iter().fold(Rect::EMPTY, |r, p| r.union(&ticad_model::geom::pad_bbox(p)));
        let fb = if fb.is_empty() { courtyard(f) } else { fb };
        let span_px = to_mm(fb.width().max(fb.height())) / mmpp;
        for p in &f.pads {
            let bb = ticad_model::geom::pad_bbox(p);
            let size_px = to_mm(bb.width().min(bb.height())) / mmpp;
            let label = p.number.as_str();
            if label.is_empty() || size_px < (8 * label.len().max(2)) as f64 * 0.75 {
                continue;
            }
            if let Some((px, py)) = on(to_mm(p.pos.x), to_mm(p.pos.y)) {
                let w = 8 * label.len() as i64;
                overlay::draw_label(img, px.round() as i64 - w / 2, py.round() as i64 - 4, label, [255, 255, 255], 1);
            }
        }
        if span_px >= 40.0 {
            let c = fb.center();
            if let Some((px, py)) = on(to_mm(c.x), to_mm(fb.min.y)) {
                let bottom = f.layer == LayerId::B_CU;
                let text = if bottom { format!("{} (B)", f.reference) } else { f.reference.clone() };
                let colour = if bottom { [120, 200, 255] } else { [255, 230, 120] };
                let w = 8 * text.len() as i64;
                overlay::draw_label(img, px.round() as i64 - w / 2, py.round() as i64 - 12, &text, colour, 1);
            }
        }
    }
}

/// Heatmap over a rendered view image. Returns a legend for the reply text.
fn draw_heat(img: &mut ticad_render::Image, v: &ticad_render::View, b: &Board) -> String {
    let (w, h) = v.size_mm;
    let g = HeatGrid::build(b, v.center_mm.0 - w / 2.0, v.center_mm.1 - h / 2.0, w, h);
    for (x0, y0, x1, y1, val) in g.cells() {
        let (px0, py0) = v.mm_to_px(x0, y0);
        let (px1, py1) = v.mm_to_px(x1, y1);
        for y in py0.round() as i64..py1.round() as i64 {
            for x in px0.round() as i64..px1.round() as i64 {
                img.put(x, y, HeatGrid::colour(val), 0.25 + 0.3 * val as f32);
            }
        }
    }
    format!("heat: {:.2} mm cells, colour = pads + airwire density (blue sparse, red crowded)", g.cell)
}

/// Courtyard bounding box of a footprint, for layout: the bounding box of its closed courtyard
/// outlines on both sides, grown by half the widest courtyard line. An open outline falls back to
/// the bounding box of its graphics; the overlap query leaves it out and `courtyard_open_refs`
/// reports it. (`ticad_drc::courtyard::courtyard_box`.)
pub fn courtyard(f: &Footprint) -> Rect {
    courtyard_box(f)
}

/// The footprints whose closed courtyards overlap the courtyard of `footprint` (UUID or
/// reference) placed at `trial`, without changing the board (ARCH_DRC_005). Bounded to the
/// footprint's neighbourhood through the snapshot's item index; the one courtyard query, which the
/// push and avoid placement resolver also uses. Empty when there is no such footprint.
pub fn courtyard_hits(snapshot: &ticad_core::Snapshot, footprint: &str, trial: Trial) -> Vec<Hit> {
    let b = &snapshot.board;
    let Some(i) = b.footprints.iter().position(|f| f.uuid == footprint || f.reference == footprint) else { return Vec::new() };
    let index = pipeline::index::of(snapshot);
    ticad_drc::courtyard::courtyard_hits(b, &index, i, trial)
}

/// Pairs of same-side footprints whose closed courtyard outlines overlap.
pub fn courtyard_overlaps(b: &Board) -> Vec<(String, String)> {
    let shapes: Vec<CourtyardShape> = b.footprints.iter().map(|f| courtyard_shape(f, Trial::NONE)).collect();
    let mut out = Vec::new();
    for i in 0..b.footprints.len() {
        for j in i + 1..b.footprints.len() {
            let (f, g) = (&b.footprints[i], &b.footprints[j]);
            if f.layer == g.layer && shapes_overlap(&shapes[i], &shapes[j]) && !alternates(b, i, j) {
                out.push((f.reference.clone(), g.reference.clone()));
            }
        }
    }
    out
}

/// Whether a footprint has an open courtyard outline on either side.
fn courtyard_is_open(f: &Footprint) -> bool {
    f.courtyard_open(LayerId::F_CRTYD) || f.courtyard_open(LayerId::B_CRTYD)
}

/// References of footprints with an open courtyard outline on either side (outline graphics that
/// do not close), which the overlap query cannot check.
pub fn courtyard_open_refs(b: &Board) -> Vec<&str> {
    b.footprints.iter().filter(|f| courtyard_is_open(f)).map(|f| f.reference.as_str()).collect()
}

/// References of footprints with no courtyard at all on either side, which the overlap query
/// leaves out without a closed outline to test.
pub fn courtyard_missing_refs(b: &Board) -> Vec<&str> {
    b.footprints.iter().filter(|f| f.courtyard(LayerId::F_CRTYD).is_none() && f.courtyard(LayerId::B_CRTYD).is_none() && !courtyard_is_open(f)).map(|f| f.reference.as_str()).collect()
}

pub type AirwireEdge = (Point, Point, usize, usize);

/// Airwires: per non-plane net, the minimum spanning tree over its pad centres.
/// Returns (total mm, mm per footprint, nets counted, plane nets skipped) and is the basis
/// of the placement score and heatmap.
pub fn airwire_edges(b: &Board) -> (Vec<AirwireEdge>, usize, usize) {
    let mut by_net: std::collections::HashMap<NetId, Vec<(Point, usize)>> = Default::default();
    for (fi, f) in b.footprints.iter().enumerate() {
        // Aperture-only pads have no copper, so they take no part in a ratsnest (as CopperIndex).
        for p in f.pads.iter().filter(|p| p.net.0 != 0 && p.kind != PadKind::NpThruHole && !p.kind.is_aperture_only()) {
            by_net.entry(p.net).or_default().push((p.pos, fi));
        }
    }
    let plane: std::collections::HashSet<NetId> = b.zones.iter().map(|z| z.net).collect();
    let (mut edges, mut nets, mut planes) = (Vec::new(), 0, 0);
    for (net, pads) in by_net {
        if pads.len() < 2 {
            continue;
        }
        if plane.contains(&net) {
            planes += 1;
            continue;
        }
        nets += 1;
        // Prim's algorithm, O(n^2): nets are small.
        let n = pads.len();
        let mut done = vec![false; n];
        let mut best = vec![(f64::INFINITY, 0usize); n];
        done[0] = true;
        for k in 1..n {
            best[k] = (pads[0].0.dist(pads[k].0), 0);
        }
        for _ in 1..n {
            let (k, _) = (0..n).filter(|&k| !done[k]).map(|k| (k, best[k].0)).min_by(|a, c| a.1.total_cmp(&c.1)).unwrap();
            done[k] = true;
            edges.push((pads[best[k].1].0, pads[k].0, pads[best[k].1].1, pads[k].1));
            for m in 0..n {
                if !done[m] {
                    let d = pads[k].0.dist(pads[m].0);
                    if d < best[m].0 {
                        best[m] = (d, k);
                    }
                }
            }
        }
    }
    (edges, nets, planes)
}

fn airwires(b: &Board) -> (f64, std::collections::HashMap<String, f64>, usize, usize) {
    let (edges, nets, planes) = airwire_edges(b);
    let mut per: std::collections::HashMap<String, f64> = Default::default();
    let mut total = 0.0;
    for (a, c, fa, fc) in edges {
        let l = a.dist(c) / 1e6;
        total += l;
        *per.entry(b.footprints[fa].reference.clone()).or_default() += l / 2.0;
        *per.entry(b.footprints[fc].reference.clone()).or_default() += l / 2.0;
    }
    (total, per, nets, planes)
}

/// Ratsnest as line segments (for overlays).
pub fn ratsnest_lines(b: &Board) -> Vec<(Point, Point)> {
    run_in_pool(|| ticad_conn::ratsnest(b).into_iter().map(|e| (e.a, e.b)).collect())
}

/// The fill ops for `b`'s zones: the zones whose fill differs, and the zones in `stale` (which
/// are refilled even when unchanged, so their marks clear). With `only_stale`, only the zones in
/// `stale` are refilled. Also the fill's report line.
/// A command's text result as a reply.
pub(crate) fn text_reply(r: R<String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}

/// The first lines of a finishing run's log, one per connection attempted.
fn push_finish_log(o: &mut String, log: &[String]) {
    for l in log.iter().take(40) {
        let _ = writeln!(o, "  {l}");
    }
    if log.len() > 40 {
        let _ = writeln!(o, "  ... {} more", log.len() - 40);
    }
}

/// The routing options `route.finish` runs with.
fn finish_options(secs: f64, rip: bool, layers: Option<Vec<LayerId>>) -> ticad_route::finish::FinishOptions {
    let secs = if secs.is_nan() { 1.0 } else { secs.clamp(1.0, 86_400.0) };
    ticad_route::finish::FinishOptions { budget: std::time::Duration::from_secs_f64(secs), rip, layers, ..Default::default() }
}

/// The report of a fabrication export: where the files went and which came from templates.
pub(crate) fn fab_message<P: AsRef<Path>>(files: &[P], dir: &Path, from: Option<&Path>, outputs: usize) -> String {
    let mut o = format!("wrote {} files to {} (Gerbers, drills, position file", files.len(), dir.display());
    match (from, outputs) {
        (Some(p), n) if n > 0 => o.push_str(&format!(", and {n} output(s) from {}: {})", p.display(), files.iter().rev().take(n).rev().filter_map(|f| f.as_ref().file_name()).map(|f| f.to_string_lossy().into_owned()).collect::<Vec<_>>().join(", "))),
        _ => o.push_str("; BOMs and other outputs are defined by [[output]] templates in ticad.toml next to the board)"),
    }
    o
}

fn fill_ops(b: &Board, stale: &std::collections::BTreeSet<String>, only_stale: bool, skip_unfilled: bool) -> (Vec<Op>, String) {
    let t = std::time::Instant::now();
    let (fills, st) = ticad_zone::fill_all(b);
    let mut ops = Vec::new();
    let mut changed = 0usize;
    for (z, f) in b.zones.iter().zip(fills) {
        if z.keepout.is_some() || (skip_unfilled && !z.filled) {
            continue;
        }
        let was_unfilled = !z.filled;
        let marked = stale.contains(&z.uuid);
        let needs_fill = was_unfilled
            || if only_stale {
                marked
            } else {
                marked || *z.fills != f
            };
        if !needs_fill {
            continue;
        }
        if was_unfilled {
            let mut next = z.clone();
            next.filled = true;
            ops.push(Op::Replace(ticad_model::Item::Zone(next)));
        }
        ops.push(Op::SetZoneFills { uuid: z.uuid.clone(), fills: Arc::new(f) });
        changed += 1;
    }
    let msg = format!("filled {} zone-layers ({} polygons, {} zones changed) in {:.0?}", st.zones, st.polygons, changed, t.elapsed());
    (ops, msg)
}

fn format_library_issues(board: &Board, cmp: &ticad_drc::checks::library::LibraryComparison) -> String {
    use ticad_drc::checks::library::LibraryFootprintStatus;

    let mut missing: std::collections::BTreeMap<&str, Vec<&str>> = Default::default();
    let mut unreadable: std::collections::BTreeMap<(&str, &str), Vec<&str>> = Default::default();
    for (fp, status) in board.footprints.iter().zip(cmp.statuses.iter()) {
        match status {
            LibraryFootprintStatus::Missing => {
                missing.entry(fp.lib_id.as_str()).or_default().push(fp.reference.as_str());
            }
            LibraryFootprintStatus::Unreadable(reason) => {
                unreadable
                    .entry((fp.lib_id.as_str(), reason.as_str()))
                    .or_default()
                    .push(fp.reference.as_str());
            }
            LibraryFootprintStatus::Match | LibraryFootprintStatus::Mismatch(_) => {}
        }
    }
    let mut o = String::new();
    if !missing.is_empty() {
        let n: usize = missing.values().map(Vec::len).sum();
        let _ = writeln!(
            o,
            "lib_footprint_issues: {n} footprint(s) whose library footprint is not found (add a project fp-lib-table, or put the .pretty folders next to the board):"
        );
        for (lib, refs) in missing.iter().take(20) {
            let joined = refs.iter().take(12).copied().collect::<Vec<_>>().join(" ");
            let _ = writeln!(o, "  {lib}: {joined}");
        }
    }
    if !unreadable.is_empty() {
        let n: usize = unreadable.values().map(Vec::len).sum();
        let _ = writeln!(
            o,
            "lib_footprint_issues: {n} footprint(s) whose library footprint could not be parsed:"
        );
        for ((lib, reason), refs) in unreadable.iter().take(20) {
            let joined = refs.iter().take(12).copied().collect::<Vec<_>>().join(" ");
            let _ = writeln!(o, "  {lib} ({reason}): {joined}");
        }
    }
    o
}

fn parse_custom_rule_severities(custom_rules: &str) -> std::collections::BTreeMap<String, ticad_drc::Severity> {
    if custom_rules.trim().is_empty() {
        return Default::default();
    }
    ticad_rules::parse_rules(custom_rules)
        .into_iter()
        .map(|r| {
            let sev = match r.severity {
                ticad_rules::Severity::Error => ticad_drc::Severity::Error,
                ticad_rules::Severity::Warning => ticad_drc::Severity::Warning,
                ticad_rules::Severity::Ignore => ticad_drc::Severity::Ignore,
            };
            (r.name, sev)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Barrier;

    #[test]
    fn install_carrying_uuids_does_not_fork_or_leak_under_work_stealing() {
        let jobs = Arc::new(ticad_core::jobs::Jobs::new(1));
        let entered = Arc::new(Barrier::new(2));
        let b_done = Arc::new(AtomicBool::new(false));

        let jobs_b = jobs.clone();
        let entered_b = entered.clone();
        let b_done_b = b_done.clone();

        let t_b = std::thread::spawn(move || {
            entered_b.wait();
            ticad_core::with_uuid_sequence((0xB, 0), || {
                install_carrying_uuids(&jobs_b, || {
                    let u = ticad_core::new_uuid();
                    b_done_b.store(true, Ordering::Release);
                    u
                });
                assert_eq!(ticad_core::uuid_sequence(), Some((0xB, 1)));
            });
        });

        ticad_core::with_uuid_sequence((0xA, 100), || {
            install_carrying_uuids(&jobs, || {
                entered.wait();
                // Yield on the 1-worker pool so rayon steals t_b's install task onto this worker.
                while !b_done.load(Ordering::Acquire) {
                    let _ = rayon::yield_now();
                }
            });
            assert_eq!(
                ticad_core::uuid_sequence(),
                Some((0xA, 100)),
                "caller's uuid sequence was clobbered by another caller's stolen install"
            );
        });

        t_b.join().unwrap();

        // Worker thread must not retain either caller's sequence.
        let leftover = jobs.install(ticad_core::uuid_sequence);
        assert_eq!(leftover, None, "worker thread retained a caller's uuid sequence");
    }

    #[test]
    fn drc_reply_does_not_tag_default_warning_without_kicad_pro() {
        let dir = std::env::temp_dir().join(format!("ticad-t2494-dangling-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pcb = dir.join("board.kicad_pcb");
        std::fs::write(
            &pcb,
            r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
)"#,
        )
        .unwrap();
        // Ensure no .kicad_pro exists alongside the .kicad_pcb.
        assert!(!dir.join("board.kicad_pro").exists());

        let mut e = Engine::new();
        e.open(&pcb).unwrap();
        let snap = e.snapshot().unwrap();
        let idx = e.item_index().unwrap();
        let raw = ticad_drc::run_with(&snap.board, idx.copper(), &ticad_drc::DrcOptions::default(), None);
        let found: Vec<pipeline::drc::Found> = raw
            .into_iter()
            .map(|v| pipeline::drc::Found::new(&snap.board, &Default::default(), v))
            .collect();
        let out = Arc::new(pipeline::drc::DrcOut::for_test(snap.rev, found));
        let text = e
            .drc_report(&snap, None, 50, out, String::new(), std::time::Duration::ZERO)
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        assert!(
            text.contains("track_dangling"),
            "expected track_dangling violation in DRC reply:\n{text}"
        );
        assert!(
            !text.contains(" [warning]"),
            "default warning without .kicad_pro override must not be tagged [warning]:\n{text}"
        );
    }

    #[test]
    fn filter_first_found_keeps_first_per_check_and_object() {
        use ticad_geom::ItemRef;

        let mut b = Board::default();
        for (i, uuid) in ["t-0", "t-1", "t-2"].iter().enumerate() {
            b.tracks.push(ticad_model::Track {
                geom: ticad_model::TrackGeom::Segment {
                    a: ticad_model::Point::new(0, i as i64 * 10),
                    b: ticad_model::Point::new(10, i as i64 * 10),
                },
                width: 250_000,
                layer: ticad_model::LayerId::F_CU,
                net: ticad_model::NetId(0),
                locked: false,
                uuid: (*uuid).into(),
            });
        }
        let t0 = ItemRef::Track(0);
        let t1 = ItemRef::Track(1);
        let t2 = ItemRef::Track(2);
        let bbox = Default::default();

        let make = |kind: &'static str, rule: &str, items: Vec<ItemRef>, x: i64| {
            pipeline::drc::Found::new(
                &b,
                &bbox,
                ticad_drc::Violation::new(&b, kind, rule, items, ticad_model::Point::new(x, 0), None, None, None),
            )
        };

        let found = [
            make("clearance", "r", vec![t0, t1], 0),
            make("clearance", "r", vec![t0, t2], 1),
            make("track_width", "w", vec![t0], 2),
            make("track_width", "w", vec![t0], 3),
        ];
        let refs: Vec<&pipeline::drc::Found> = found.iter().collect();
        let first = super::filter_first_found(refs);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].kind, "clearance");
        assert_eq!(first[0].pos, ticad_model::Point::new(0, 0));
        assert_eq!(first[1].kind, "track_width");
        assert_eq!(first[1].pos, ticad_model::Point::new(2, 0));
    }
}
