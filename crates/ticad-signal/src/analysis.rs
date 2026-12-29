//! Screening analyses (ARCH_SIG_003): the [`Analysis`] trait, the registry of analyses, typed
//! result tables with overlay data (drawn by ARCH_REND_004), and the job that runs one.
//! Analyses are geometric screening, never a solver.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{json, Value as Json};
use ticad_core::jobs::{JobClass, JobCtx, JobHandle, Jobs};
use ticad_core::Snapshot;
use ticad_geom::ItemRef;
use ticad_model::par::{par_items, Cancelled};
use ticad_model::{NetId, Nm};

/// Scheduler key of a running analysis; cancel it with [`Jobs::cancel`].
pub const JOB_KEY: &str = "analysis.run";

/// The value of one parameter; a default's variant is the parameter's type.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Text(String),
    Int(i64),
    Num(f64),
    Bool(bool),
    Length(Nm),
}

/// One declared parameter of an analysis.
#[derive(Clone, Debug)]
pub struct Param {
    pub name: &'static str,
    /// Empty for none.
    pub unit: &'static str,
    pub default: ParamValue,
    pub doc: &'static str,
}

pub type Schema = Vec<Param>;

/// The parameter values of one run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params(pub BTreeMap<String, ParamValue>);

impl Params {
    pub fn defaults(schema: &[Param]) -> Params {
        Params(schema.iter().map(|p| (p.name.to_owned(), p.default.clone())).collect())
    }
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.0.get(name)? {
            ParamValue::Text(v) => Some(v),
            _ => None,
        }
    }
    pub fn int(&self, name: &str) -> Option<i64> {
        match self.0.get(name)? {
            ParamValue::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn num(&self, name: &str) -> Option<f64> {
        match self.0.get(name)? {
            ParamValue::Num(v) => Some(*v),
            _ => None,
        }
    }
    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.0.get(name)? {
            ParamValue::Bool(v) => Some(*v),
            _ => None,
        }
    }
    pub fn length(&self, name: &str) -> Option<Nm> {
        match self.0.get(name)? {
            ParamValue::Length(v) => Some(*v),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub unit: Option<String>,
}

impl Column {
    pub fn new(name: &str) -> Column {
        Column { name: name.into(), unit: None }
    }
    pub fn with_unit(name: &str, unit: &str) -> Column {
        Column { name: name.into(), unit: Some(unit.into()) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// Not assessable or not applicable.
    Empty,
    Text(String),
    Int(i64),
    /// A non-finite number is exported as an empty cell.
    Num(f64),
}

impl Cell {
    fn json(&self) -> Json {
        match self {
            Cell::Empty => Json::Null,
            Cell::Text(v) => json!(v),
            Cell::Int(v) => json!(v),
            Cell::Num(v) => json!(v),
        }
    }

    fn csv(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Text(v) => quote(v),
            Cell::Int(v) => v.to_string(),
            Cell::Num(v) if v.is_finite() => v.to_string(),
            Cell::Num(_) => String::new(),
        }
    }
}

/// A CSV field (RFC 4180).
fn quote(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// One table row: a cell per column, and the board items it is about (indices into the board of
/// the result's revision).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub items: Vec<ItemRef>,
}

/// A scalar per board item, with the range of the legend.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    pub unit: String,
    pub values: Vec<(ItemRef, f64)>,
    pub min: f64,
    pub max: f64,
}

impl Overlay {
    /// The legend spans the finite values (0 to 0 when there are none).
    pub fn new(unit: &str, values: Vec<(ItemRef, f64)>) -> Overlay {
        let finite = || values.iter().map(|v| v.1).filter(|v| v.is_finite());
        let min = finite().reduce(f64::min).unwrap_or(0.0);
        let max = finite().reduce(f64::max).unwrap_or(0.0);
        Overlay { unit: unit.into(), values, min, max }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnalysisResult {
    /// The analysis and the board revision it was computed for; [`spawn`] sets both.
    pub analysis: String,
    pub revision: u64,
    pub columns: Vec<Column>,
    /// In a stable order, independent of the thread count.
    pub rows: Vec<Row>,
    pub overlay: Option<Overlay>,
}

impl AnalysisResult {
    /// The table with a header line; a column with a unit is headed `name (unit)`.
    pub fn to_csv(&self) -> String {
        let header = self.columns.iter().map(|c| match &c.unit {
            Some(u) => quote(&format!("{} ({u})", c.name)),
            None => quote(&c.name),
        });
        let mut out = header.collect::<Vec<_>>().join(",");
        out.push('\n');
        for r in &self.rows {
            out.push_str(&r.cells.iter().map(Cell::csv).collect::<Vec<_>>().join(","));
            out.push('\n');
        }
        out
    }

    pub fn to_json(&self) -> String {
        let columns: Vec<Json> = self.columns.iter().map(|c| json!({"name": c.name, "unit": c.unit})).collect();
        let rows: Vec<Vec<Json>> = self.rows.iter().map(|r| r.cells.iter().map(Cell::json).collect()).collect();
        let v = json!({"analysis": self.analysis, "revision": self.revision, "columns": columns, "rows": rows});
        format!("{v:#}\n")
    }
}

/// A screening analysis of one board revision.
pub trait Analysis: Send + Sync {
    fn id(&self) -> &'static str;
    fn params(&self) -> Schema;
    /// Runs on the job's thread; fan out with [`per_net`]. The result of a cancelled run is
    /// discarded, so it may return `AnalysisResult::default()` then.
    fn run(&self, snapshot: &Snapshot, params: &Params, ctx: &JobCtx) -> AnalysisResult;
}

/// The analyses by ID.
#[derive(Clone, Default)]
pub struct Analyses(BTreeMap<&'static str, Arc<dyn Analysis>>);

impl Analyses {
    /// The analyses ticad ships. Each analysis adds its registration here.
    pub fn builtin() -> Analyses {
        let mut all = Analyses::default();
        let decoupling = Arc::new(crate::analyses::decoupling::DecouplingAnalysis);
        all.0.insert(decoupling.id(), decoupling);
        let quality = Arc::new(crate::analyses::quality::QualityAnalysis);
        all.0.insert(quality.id(), quality);
        all
    }
    pub fn register(&mut self, analysis: Arc<dyn Analysis>) -> Result<(), String> {
        let id = analysis.id();
        if self.0.contains_key(id) {
            return Err(format!("duplicate analysis id '{id}'"));
        }
        self.0.insert(id, analysis);
        Ok(())
    }
    pub fn get(&self, id: &str) -> Option<Arc<dyn Analysis>> {
        self.0.get(id).cloned()
    }
    pub fn ids(&self) -> Vec<&'static str> {
        self.0.keys().copied().collect()
    }
}

/// `f` once per net, one task each, as tasks of the job (progress counts them, and a cancelled
/// job starts no more). Results are in the order of `nets`.
pub fn per_net<R: Send>(ctx: &JobCtx, nets: &[NetId], f: impl Fn(NetId) -> R + Sync) -> Result<Vec<R>, Cancelled> {
    par_items(nets, &ctx.tasks(), |_, &net, _| f(net))
}

/// Run `analysis` on `snapshot` as a foreground job; `None` when it was cancelled.
pub fn spawn(
    jobs: &Jobs,
    analysis: Arc<dyn Analysis>,
    snapshot: Arc<Snapshot>,
    params: Params,
) -> JobHandle<Option<AnalysisResult>> {
    let title = format!("Analysis {}", analysis.id());
    jobs.spawn_titled(JobClass::Foreground, JOB_KEY, title, move |ctx| {
        let mut result = analysis.run(&snapshot, &params, ctx);
        result.analysis = analysis.id().to_owned();
        result.revision = snapshot.rev;
        (!ctx.cancelled()).then_some(result)
    })
}
