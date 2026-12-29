//! `analysis.run` and `analysis.export` (T3.048, ARCH_SIG_003): run a screening analysis of
//! `ticad_signal::analysis` as a foreground job and write its result table. `view.analysis_overlay`
//! (T3.114) picks the result drawn over the board. None changes the board. The latest result of
//! each analysis is kept in the registry's [`AnalysisHandle`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::params::{bind, ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::Board;
use ticad_signal::analysis::{self, Analyses, Analysis, AnalysisResult, ParamValue, Schema};

/// Most rows of the table a reply carries; `analysis.export` writes them all.
const REPLY_ROWS: usize = 100;

/// Serials of the results kept, one sequence for every registry: a panel shared by several open
/// documents must not take one document's result for another's.
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// The latest result of one analysis.
#[derive(Clone)]
pub struct StoredResult {
    /// Differs for every result kept, so a consumer knows when to redraw.
    pub serial: u64,
    pub result: Arc<AnalysisResult>,
    /// The board the result was computed for, which the items of its rows and overlay index.
    pub board: Arc<Board>,
    path: Option<PathBuf>,
}

struct State {
    analyses: Analyses,
    results: BTreeMap<String, StoredResult>,
    /// The analysis whose overlay is shown (`view.analysis_overlay`).
    overlay: Option<String>,
    /// Bumped by [`AnalysisHandle::clear_results`], so a run that began before is not kept.
    generation: u64,
}

/// The analyses and their latest results, shared with the commands and the panels.
#[derive(Clone)]
pub struct AnalysisHandle(Arc<Mutex<State>>);

impl Default for AnalysisHandle {
    fn default() -> Self {
        let state = State {
            analyses: Analyses::builtin(),
            results: BTreeMap::new(),
            overlay: None,
            generation: 0,
        };
        AnalysisHandle(Arc::new(Mutex::new(state)))
    }
}

impl AnalysisHandle {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn register(&self, analysis: Arc<dyn Analysis>) -> Result<(), String> {
        self.state().analyses.register(analysis)
    }

    /// Offer `analyses` in place of the current ones, so that stubs can stand for those shipped.
    pub fn set_analyses(&self, analyses: Analyses) {
        self.state().analyses = analyses;
    }

    /// The latest result of analysis `id`; its `revision` says which board state it describes.
    pub fn result(&self, id: &str) -> Option<Arc<AnalysisResult>> {
        self.state().results.get(id).map(|s| s.result.clone())
    }

    /// [`Self::result`] with the board it describes.
    pub fn stored(&self, id: &str) -> Option<StoredResult> {
        self.state().results.get(id).cloned()
    }

    /// The registered analyses, sorted.
    pub fn ids(&self) -> Vec<&'static str> {
        self.state().analyses.ids()
    }

    /// The parameters of analysis `id`.
    pub fn params(&self, id: &str) -> Option<Schema> {
        let analysis = self.state().analyses.get(id);
        analysis.map(|a| a.params())
    }

    /// The analysis whose overlay is shown.
    pub fn overlay(&self) -> Option<String> {
        self.state().overlay.clone()
    }

    /// Forget every result (another board was opened).
    pub(crate) fn clear_results(&self) {
        let mut s = self.state();
        s.results.clear();
        s.overlay = None;
        s.generation += 1;
    }

    fn find(&self, id: &str) -> Result<Arc<dyn Analysis>, String> {
        let s = self.state();
        s.analyses.get(id).ok_or_else(|| {
            let known = s.analyses.ids();
            let known = if known.is_empty() { "none".to_owned() } else { known.join(", ") };
            format!("unknown analysis '{id}' (known: {known})")
        })
    }
}

/// Type the `name=value` words of `text` against the analysis's schema.
fn bind_args(cmd: &str, schema: &Schema, text: &str, units: &DisplayUnits) -> Result<analysis::Params, String> {
    let mut given = Params::new();
    for word in text.split_whitespace() {
        let (name, value) = word.split_once('=').ok_or_else(|| format!("{cmd}: '{word}' is not name=value"))?;
        if given.get(name).is_some() {
            return Err(format!("{cmd}: parameter '{name}' given twice"));
        }
        given = given.text(name, value);
    }
    let specs: Vec<ParamSpec> = schema
        .iter()
        .map(|p| {
            let (ty, default) = match &p.default {
                ParamValue::Text(v) => (ParamType::Text, Value::Text(v.clone())),
                ParamValue::Int(v) => (ParamType::Int, Value::Int(*v)),
                ParamValue::Num(v) => (ParamType::Num, Value::Num(*v)),
                ParamValue::Bool(v) => (ParamType::Bool, Value::Bool(*v)),
                ParamValue::Length(v) => (ParamType::Length, Value::Length(*v)),
            };
            ParamSpec::optional(p.name, ty, default)
        })
        .collect();
    let bound = bind(cmd, &specs, &given, units)?;
    let typed = bound.0.into_iter().map(|(name, v)| {
        let v = match v {
            Value::Text(v) => ParamValue::Text(v),
            Value::Int(v) => ParamValue::Int(v),
            Value::Num(v) | Value::Angle(v) => ParamValue::Num(v),
            Value::Bool(v) => ParamValue::Bool(v),
            Value::Length(v) => ParamValue::Length(v),
        };
        (name, v)
    });
    Ok(analysis::Params(typed.collect()))
}

/// The reply to a run: the row count and the head of the table.
fn summary(id: &str, result: &AnalysisResult) -> String {
    let n = result.rows.len();
    if n <= REPLY_ROWS {
        return format!("{id}: {n} rows\n{}", result.to_csv());
    }
    let head = AnalysisResult { rows: result.rows[..REPLY_ROWS].to_vec(), columns: result.columns.clone(), ..Default::default() };
    format!("{id}: {n} rows\n{}... {} more (analysis.export {id} FILE)\n", head.to_csv(), n - REPLY_ROWS)
}

fn run(handle: &AnalysisHandle, units: &DisplayUnits, e: &mut Engine, p: &Params) -> Reply {
    let id = p.str("id").unwrap_or_default().to_owned();
    let analysis = match handle.find(&id) {
        Ok(a) => a,
        Err(m) => return Reply::error(format!("analysis.run: {m}")),
    };
    let cmd = format!("analysis.run {id}");
    let args = match bind_args(&cmd, &analysis.params(), p.str("params").unwrap_or_default(), units) {
        Ok(a) => a,
        Err(m) => return Reply::error(m),
    };
    let snapshot = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };
    let jobs = e.jobs();
    let path = e.board_path();
    let board = snapshot.board.clone();
    let generation = handle.state().generation;
    let handle = handle.clone();
    // Under the commit thread the wait is on a helper thread, so edits go on while it runs.
    e.run_or_defer_uninstalled(
        move || analysis::spawn(&jobs, analysis, snapshot, args).recv(),
        move |_, out| match out {
            Some(Ok(Some(result))) => {
                let text = summary(&id, &result);
                let mut s = handle.state();
                if s.generation == generation {
                    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
                    let stored = StoredResult { serial, result: Arc::new(result), board, path };
                    s.results.insert(id, stored);
                }
                Reply::text(text)
            }
            Some(Err(_)) => Reply::error(format!("analysis.run: {id} panicked")),
            Some(Ok(None)) | None => Reply::error(format!("analysis.run: {id} was cancelled")),
        },
    )
}

fn export(handle: &AnalysisHandle, e: &mut Engine, p: &Params) -> Reply {
    let id = p.str("id").unwrap_or_default();
    let file = Path::new(p.str("file").unwrap_or_default());
    let Some(StoredResult { result, path, .. }) = handle.stored(id) else {
        return Reply::error(format!("analysis.export: no result for '{id}'; run analysis.run {id} first"));
    };
    if e.board_path() != path || !e.s().is_ok_and(|s| s.rev() == result.revision) {
        return Reply::error(format!("analysis.export: the board changed since '{id}' ran; run analysis.run {id} again"));
    }
    let extension = file.extension().and_then(|x| x.to_str()).unwrap_or_default();
    let text = match extension.to_ascii_lowercase().as_str() {
        "csv" => result.to_csv(),
        "json" => result.to_json(),
        _ => return Reply::error("analysis.export: the file name must end in .csv or .json"),
    };
    match std::fs::write(file, text) {
        Ok(()) => Reply::text(format!("{id}: wrote {} rows to {}", result.rows.len(), file.display())),
        Err(err) => Reply::error(format!("analysis.export: {}: {err}", file.display())),
    }
}

fn show_overlay(handle: &AnalysisHandle, p: &Params) -> Reply {
    let id = p.str("id").unwrap_or_default();
    if id.eq_ignore_ascii_case("off") {
        handle.state().overlay = None;
        return Reply::text("analysis overlay: off");
    }
    if let Err(m) = handle.find(id) {
        return Reply::error(format!("view.analysis_overlay: {m}"));
    }
    let mut s = handle.state();
    s.overlay = Some(id.to_owned());
    if s.results.contains_key(id) {
        Reply::text(format!("analysis overlay: {id}"))
    } else {
        Reply::text(format!("analysis overlay: {id} (no result yet; run analysis.run {id})"))
    }
}

fn spec(id: &str, title: &str, description: &str, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = ["analysis", "screening", "signal", "report", "csv", "json"].map(String::from).to_vec();
    s.menu = Some("Tools/Analysis".into());
    s.example = Some(example.into());
    s.read_only = true;
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let id_param = ParamSpec::required("id", ParamType::Text).doc("Analysis ID; an unknown one lists the known IDs.");

    let mut s = spec(
        "analysis.run",
        "Run Analysis",
        "Run a screening analysis (a geometric estimate, not a simulation) on the board as a cancellable job and list its result table.",
        "analysis.run coupling",
    );
    s.long = true;
    s.params = vec![
        id_param.clone(),
        ParamSpec::optional_keep("params", ParamType::Text)
            .rest()
            .doc("The analysis's parameters as space-separated name=value words (default: the analysis's defaults)."),
    ];
    let (handle, units) = (reg.analysis(), reg.units());
    reg.register(s, Box::new(move |e: &mut Engine, p: &Params| run(&handle, &units.get(), e, p)))?;

    let mut s = spec(
        "analysis.export",
        "Export Analysis Table",
        "Write the result table of the latest analysis.run of an analysis to a CSV or JSON file.",
        "analysis.export coupling coupling.csv",
    );
    s.params = vec![id_param, ParamSpec::required("file", ParamType::Text).doc("Output file; `.csv` or `.json` picks the format.")];
    let handle = reg.analysis();
    reg.register(s, Box::new(move |e: &mut Engine, p: &Params| export(&handle, e, p)))?;

    let mut s = spec(
        "view.analysis_overlay",
        "Set Analysis Overlay",
        "Draw the per-item values of an analysis result over the board as a colour ramp with a legend, or stop drawing them.",
        "view.analysis_overlay off",
    );
    s.menu = Some("View/Analysis Overlay…".into());
    s.params = vec![ParamSpec::required("id", ParamType::Text).doc("Analysis ID, or `off`; an unknown one lists the known IDs.")];
    let handle = reg.analysis();
    reg.register(s, Box::new(move |_: &mut Engine, p: &Params| show_overlay(&handle, p)))
}
