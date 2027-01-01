//! Component records from an external source (REQ_LIB_092, ARCH_LIB_006): the [`ComponentSource`]
//! trait, the library configuration file that maps a source's columns to the record fields, and a
//! per-session cache whose queries run as jobs. The format is described in
//! `docs/user/reference/schemas/database-library.md`.

mod sql;

pub use sql::SqlSource;

use crate::library::LibId;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_core::jobs::{JobClass, JobHandle, Jobs};

/// The configuration file version this build reads.
pub const CONFIG_VERSION: u32 = 1;

/// Errors of database-backed libraries.
#[derive(Clone, Debug, PartialEq)]
pub enum DatabaseError {
    /// The configuration file cannot be read or is not valid.
    Config { path: PathBuf, message: String },
    /// The database cannot be opened.
    Open { path: PathBuf, message: String },
    /// A table of the configuration names a database table or view that does not exist.
    MissingSourceTable { table: String, source: String },
    /// A field is mapped to a column the database table does not have.
    MissingColumn { table: String, source: String, field: String, column: String },
    /// No table of that name in the configuration.
    UnknownTable(String),
    /// A filter names a parameter the table does not map.
    UnknownParameter { table: String, parameter: String },
    /// More than one row has the key.
    DuplicateKey(RecordKey),
    /// The source failed while answering a query.
    Query(String),
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config { path, message } => {
                write!(f, "library configuration {}: {message}", path.display())
            }
            Self::Open { path, message } => {
                write!(f, "cannot open database {}: {message}", path.display())
            }
            Self::MissingSourceTable { table, source } => {
                write!(f, "table `{table}`: the database has no table or view `{source}`")
            }
            Self::MissingColumn { table, source, field, column } => write!(
                f,
                "table `{table}`: field `{field}` is mapped to column `{column}`, which `{source}` does not have"
            ),
            Self::UnknownTable(t) => write!(f, "no table `{t}` in the library configuration"),
            Self::UnknownParameter { table, parameter } => {
                write!(f, "table `{table}` has no parameter `{parameter}`")
            }
            Self::DuplicateKey(k) => {
                write!(f, "table `{}`: more than one record has the key `{}`", k.table, k.key)
            }
            Self::Query(message) => write!(f, "database query failed: {message}"),
        }
    }
}

impl std::error::Error for DatabaseError {}

/// The identity of one record: the configured table and the value of its key column.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordKey {
    pub table: String,
    pub key: String,
}

impl RecordKey {
    pub fn new(table: impl Into<String>, key: impl Into<String>) -> RecordKey {
        RecordKey { table: table.into(), key: key.into() }
    }
}

/// Something wrong with one record. The record is still listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordProblem {
    MissingKey,
    MissingPartNumber,
    /// The table maps a footprint link and this record has none.
    MissingFootprint,
    /// The footprint link does not name both a library and an item; holds what was read.
    BadFootprint(String),
}

impl fmt::Display for RecordProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKey => f.write_str("the record has no key"),
            Self::MissingPartNumber => f.write_str("the record has no part number"),
            Self::MissingFootprint => f.write_str("the record has no footprint link"),
            Self::BadFootprint(link) => {
                write!(f, "footprint link `{link}` is not of the form `library:name`")
            }
        }
    }
}

/// One component as read from a source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentRecord {
    pub key: RecordKey,
    pub part_number: String,
    /// Parameter names and values, sorted by name. A parameter with no value is left out.
    pub parameters: Vec<(String, String)>,
    pub footprint: Option<LibId>,
    /// The 3D model link as the source holds it: a path or URI.
    pub model: Option<String>,
    pub problems: Vec<RecordProblem>,
}

/// Which records of a table to return. All conditions must hold.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RecordFilter {
    /// Contained in the part number or a parameter value, ignoring ASCII case. Empty text
    /// matches every record.
    pub text: Option<String>,
    /// Parameter name and the exact value it must have.
    pub equals: Vec<(String, String)>,
    /// At most this many records.
    pub limit: Option<usize>,
}

/// A source of component records. Calls block: run them in a job (see [`SessionCache`]).
pub trait ComponentSource: Send + Sync {
    /// The table names, in configuration order.
    fn tables(&self) -> Result<Vec<String>, DatabaseError>;
    /// The records of `table` that pass `filter`, ordered by key. Rows that share a key have a
    /// fixed order too.
    fn records(
        &self,
        table: &str,
        filter: &RecordFilter,
    ) -> Result<Vec<ComponentRecord>, DatabaseError>;
    /// One record, or `None` if the table has no row with that key.
    fn record(&self, key: &RecordKey) -> Result<Option<ComponentRecord>, DatabaseError>;
}

/// Where the records come from.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum SourceConfig {
    /// An SQLite database file.
    Sqlite { path: PathBuf },
}

/// How one database table maps to component records. Every value except `name` is the name of a
/// table or column in the database.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableMapping {
    /// The name ticad shows.
    pub name: String,
    /// The database table or view.
    pub source: String,
    pub key: String,
    pub part_number: String,
    /// A column holding `library:name`.
    pub footprint: Option<String>,
    /// With `footprint_name`, the alternative to `footprint`.
    pub footprint_library: Option<String>,
    pub footprint_name: Option<String>,
    pub model: Option<String>,
    /// Parameter name to column.
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
}

/// A database library configuration file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryConfig {
    pub version: u32,
    pub name: String,
    pub source: SourceConfig,
    #[serde(rename = "table")]
    pub tables: Vec<TableMapping>,
    /// The directory of the file, against which relative paths are taken.
    #[serde(skip)]
    pub base: PathBuf,
}

impl LibraryConfig {
    /// Read and check a configuration file. Columns are checked when the source is opened.
    pub fn load(path: &Path) -> Result<LibraryConfig, DatabaseError> {
        let error = |message: String| DatabaseError::Config { path: path.to_owned(), message };
        let text = std::fs::read_to_string(path).map_err(|e| error(e.to_string()))?;
        let mut config: LibraryConfig = toml::from_str(&text).map_err(|e| error(e.to_string()))?;
        config.base = path.parent().map(Path::to_owned).unwrap_or_default();
        config.check().map_err(error)?;
        Ok(config)
    }

    fn check(&self) -> Result<(), String> {
        if self.version != CONFIG_VERSION {
            return Err(format!(
                "version {} is not supported (this ticad reads version {CONFIG_VERSION})",
                self.version
            ));
        }
        let SourceConfig::Sqlite { path } = &self.source;
        if path.as_os_str().as_encoded_bytes().starts_with(b"file:") {
            return Err(format!(
                "`source.path` `{}` is a URI: give the path of the database file",
                path.display()
            ));
        }
        let mut names = BTreeSet::new();
        for t in &self.tables {
            if !names.insert(t.name.as_str()) {
                return Err(format!("two tables are named `{}`", t.name));
            }
            let pair = (&t.footprint_library, &t.footprint_name);
            if pair.0.is_some() != pair.1.is_some() {
                return Err(format!(
                    "table `{}`: `footprint_library` and `footprint_name` go together",
                    t.name
                ));
            }
            if t.footprint.is_some() && pair.0.is_some() {
                return Err(format!(
                    "table `{}`: give `footprint` or `footprint_library` and `footprint_name`, not both",
                    t.name
                ));
            }
        }
        Ok(())
    }

    /// The database file, with a relative path taken from the configuration file's directory.
    pub fn database_path(&self) -> PathBuf {
        let SourceConfig::Sqlite { path } = &self.source;
        self.base.join(path)
    }
}

type Records = Arc<Vec<ComponentRecord>>;

#[derive(Default)]
struct Cached {
    /// Raised by each refresh, so a query that began before it does not store its answer.
    generation: u64,
    queries: HashMap<(String, RecordFilter), Records>,
    records: HashMap<RecordKey, Option<ComponentRecord>>,
}

/// The answers of one source, kept for the session until [`SessionCache::refresh`]. Clones share
/// the cache. Errors are not kept, so a failed query is tried again.
#[derive(Clone)]
pub struct SessionCache {
    source: Arc<dyn ComponentSource>,
    cached: Arc<Mutex<Cached>>,
}

impl SessionCache {
    pub fn new(source: Arc<dyn ComponentSource>) -> SessionCache {
        SessionCache { source, cached: Arc::default() }
    }

    /// Forget every answer: the next query reads the source again.
    pub fn refresh(&self) {
        let mut c = self.lock();
        c.generation += 1;
        c.queries.clear();
        c.records.clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Cached> {
        self.cached.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Like [`ComponentSource::records`], sharing the cached list instead of copying it.
    pub fn shared_records(
        &self,
        table: &str,
        filter: &RecordFilter,
    ) -> Result<Arc<Vec<ComponentRecord>>, DatabaseError> {
        let query = (table.to_owned(), filter.clone());
        let generation = {
            let c = self.lock();
            if let Some(hit) = c.queries.get(&query) {
                return Ok(hit.clone());
            }
            c.generation
        };
        let records = Arc::new(self.source.records(table, filter)?);
        let mut c = self.lock();
        if c.generation == generation {
            c.queries.insert(query, records.clone());
        }
        Ok(records)
    }

    /// [`SessionCache::shared_records`] as a foreground job.
    pub fn spawn_records(
        &self,
        jobs: &Jobs,
        table: impl Into<String>,
        filter: RecordFilter,
    ) -> JobHandle<Result<Arc<Vec<ComponentRecord>>, DatabaseError>> {
        let (cache, table) = (self.clone(), table.into());
        let title = format!("database query: {table}");
        jobs.spawn(JobClass::Foreground, title, move |_| cache.shared_records(&table, &filter))
    }

    /// [`ComponentSource::record`] as a job.
    pub fn spawn_record(
        &self,
        jobs: &Jobs,
        key: RecordKey,
    ) -> JobHandle<Result<Option<ComponentRecord>, DatabaseError>> {
        let cache = self.clone();
        let title = format!("database record: {} {}", key.table, key.key);
        jobs.spawn(JobClass::Foreground, title, move |_| cache.record(&key))
    }
}

impl ComponentSource for SessionCache {
    fn tables(&self) -> Result<Vec<String>, DatabaseError> {
        self.source.tables()
    }

    fn records(
        &self,
        table: &str,
        filter: &RecordFilter,
    ) -> Result<Vec<ComponentRecord>, DatabaseError> {
        self.shared_records(table, filter).map(|r| r.to_vec())
    }

    fn record(&self, key: &RecordKey) -> Result<Option<ComponentRecord>, DatabaseError> {
        let generation = {
            let c = self.lock();
            if let Some(hit) = c.records.get(key) {
                return Ok(hit.clone());
            }
            c.generation
        };
        let record = self.source.record(key)?;
        let mut c = self.lock();
        if c.generation == generation {
            c.records.insert(key.clone(), record.clone());
        }
        Ok(record)
    }
}
