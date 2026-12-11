//! Query history and named saved queries (T2.108, REQ_UI_153, ARCH_QUERY_001).
//!
//! Keeps a bounded, de-duplicated history of run queries and named saved queries at both user
//! level (`<config_dir>/ticad/queries/<name>.qfnd`, human-editable text files) and project level
//! (`[queries]` in the project's `ticad.toml`).

use crate::params::{ParamSpec, ParamType};
use crate::query::{item_uuids, Query, QueryFilter};
use crate::registry::{CommandSpec, Registry};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_project::Project;

/// Default maximum number of queries retained in history.
pub const DEFAULT_HISTORY_LIMIT: usize = 50;

const QUERY_EXT: &str = "qfnd";
const HISTORY_FILE: &str = "history.txt";
const PROJECT_TABLE: &str = "queries";
const VALID_NAME_HELP: &str =
    "Query name must be non-empty and contain only ASCII letters, digits, '-' or '_'.";

/// Storage scope for named saved queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum QueryScope {
    Project,
    User,
}

impl QueryScope {
    /// Parse `"user"` or `"project"` (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "user" => Ok(Self::User),
            "project" => Ok(Self::Project),
            other => Err(format!(
                "invalid query scope '{other}': expected 'user' or 'project'"
            )),
        }
    }

    /// Lowercase scope name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::User => "user",
        }
    }
}

/// One saved query entry returned by [`QueryStore::list_all`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedQueryEntry {
    pub name: String,
    pub expr: String,
    pub scope: QueryScope,
}

fn validate_query_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!("invalid query name '{name}': {VALID_NAME_HELP}"));
    }
    Ok(trimmed)
}

fn parse_qfnd_text(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_qfnd_text(name: &str, expr: &str) -> String {
    format!("# ticad saved query: {name}\n{expr}\n")
}

/// Store for query history and user-level saved queries.
#[derive(Clone, Debug)]
pub struct QueryStore {
    history: Vec<String>,
    history_limit: usize,
    user_dir: Option<PathBuf>,
    user_queries: BTreeMap<String, String>,
}

impl Default for QueryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryStore {
    /// Create an in-memory store with [`DEFAULT_HISTORY_LIMIT`].
    pub fn new() -> Self {
        Self::with_history_limit(DEFAULT_HISTORY_LIMIT)
    }

    /// Create an in-memory store with a custom history bound (minimum 1).
    pub fn with_history_limit(limit: usize) -> Self {
        Self {
            history: Vec::new(),
            history_limit: limit.max(1),
            user_dir: None,
            user_queries: BTreeMap::new(),
        }
    }

    /// Default user queries directory (`<config_dir>/ticad/queries`).
    pub fn default_user_dir() -> Option<PathBuf> {
        ticad_platform::config_dir().map(|d| d.join("ticad").join("queries"))
    }

    /// Attach a directory on disk for user-level saved queries and history, loading existing files.
    pub fn attach_user_dir(&mut self, dir: PathBuf) -> Result<(), String> {
        self.user_dir = Some(dir);
        self.reload_user()
    }

    /// Reload user-level `*.qfnd` files and `history.txt` from the attached directory.
    pub fn reload_user(&mut self) -> Result<(), String> {
        let Some(dir) = self.user_dir.as_ref() else {
            return Ok(());
        };
        if !dir.exists() {
            self.user_queries.clear();
            self.history.clear();
            return Ok(());
        }
        let mut loaded = BTreeMap::new();
        let entries = std::fs::read_dir(dir)
            .map_err(|e| format!("read query directory {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read directory entry: {e}"))?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some(QUERY_EXT) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if validate_query_name(stem).is_err() {
                continue;
            }
            let raw = std::fs::read_to_string(&path)
                .map_err(|e| format!("read {}: {e}", path.display()))?;
            let expr = parse_qfnd_text(&raw);
            if !expr.is_empty() {
                loaded.insert(stem.to_owned(), expr);
            }
        }
        self.user_queries = loaded;

        let hist_path = dir.join(HISTORY_FILE);
        if hist_path.exists() {
            let raw = std::fs::read_to_string(&hist_path)
                .map_err(|e| format!("read {}: {e}", hist_path.display()))?;
            let mut items = Vec::new();
            for line in raw.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with('#') && !items.iter().any(|x| x == trimmed) {
                    items.push(trimmed.to_owned());
                    if items.len() >= self.history_limit {
                        break;
                    }
                }
            }
            self.history = items;
        } else {
            self.history.clear();
        }
        Ok(())
    }

    /// Record a run query in history (de-duplicated, most recent first, bounded).
    pub fn record_history(&mut self, expr: &str) {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return;
        }
        self.history.retain(|h| h != trimmed);
        self.history.insert(0, trimmed.to_owned());
        if self.history.len() > self.history_limit {
            self.history.truncate(self.history_limit);
        }
        self.persist_history();
    }

    fn persist_history(&self) {
        let Some(dir) = self.user_dir.as_ref() else {
            return;
        };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let mut out = String::from("# ticad query history (most recent first)\n");
        for item in &self.history {
            out.push_str(item);
            out.push('\n');
        }
        let _ = std::fs::write(dir.join(HISTORY_FILE), out);
    }

    /// History entries, most recent first.
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Most recently run query, if any.
    pub fn latest_history(&self) -> Option<&str> {
        self.history.first().map(String::as_str)
    }

    /// Clear history in memory and on disk (if attached).
    pub fn clear_history(&mut self) {
        self.history.clear();
        self.persist_history();
    }

    /// Save a named query in user storage (and write `<name>.qfnd` if a directory is attached).
    pub fn save_user(&mut self, name: &str, expr: &str) -> Result<(), String> {
        let valid = validate_query_name(name)?;
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return Err("query expression cannot be empty".into());
        }
        Query::parse(trimmed).map_err(|e| format!("invalid query expression: {e}"))?;
        if let Some(dir) = self.user_dir.as_ref() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("create query directory {}: {e}", dir.display()))?;
            let path = dir.join(format!("{valid}.{QUERY_EXT}"));
            std::fs::write(&path, format_qfnd_text(valid, trimmed))
                .map_err(|e| format!("write {}: {e}", path.display()))?;
        }
        self.user_queries.insert(valid.to_owned(), trimmed.to_owned());
        Ok(())
    }

    /// Delete a named query from user storage (and remove `<name>.qfnd` if attached).
    pub fn delete_user(&mut self, name: &str) -> Result<bool, String> {
        let valid = validate_query_name(name)?;
        let removed = self.user_queries.remove(valid).is_some();
        if let Some(dir) = self.user_dir.as_ref() {
            let path = dir.join(format!("{valid}.{QUERY_EXT}"));
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("remove {}: {e}", path.display()))?;
                return Ok(true);
            }
        }
        Ok(removed)
    }

    /// Look up a user-level saved query by name.
    pub fn get_user(&self, name: &str) -> Option<&str> {
        self.user_queries.get(name.trim()).map(String::as_str)
    }

    /// Load project-level saved queries from the `[queries]` table of `ticad.toml`.
    pub fn load_project_queries(board_path: &Path) -> Result<BTreeMap<String, String>, String> {
        let proj = Project::open_lenient(board_path).map_err(|e| e.to_string())?;
        let mut out = BTreeMap::new();
        if let Some(table) = proj.config().get(PROJECT_TABLE).and_then(|v| v.as_table()) {
            for (k, v) in table {
                if let Some(expr) = v.as_str() {
                    let trimmed = expr.trim();
                    if !trimmed.is_empty() {
                        out.insert(k.clone(), trimmed.to_owned());
                    }
                }
            }
        }
        Ok(out)
    }

    /// Save a named query into the `[queries]` table of the project's `ticad.toml`.
    pub fn save_project_query(board_path: &Path, name: &str, expr: &str) -> Result<(), String> {
        let valid = validate_query_name(name)?;
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return Err("query expression cannot be empty".into());
        }
        Query::parse(trimmed).map_err(|e| format!("invalid query expression: {e}"))?;
        let mut proj = Project::open_lenient(board_path).map_err(|e| e.to_string())?;
        let cfg = proj.config_mut();
        if !cfg.get(PROJECT_TABLE).is_some_and(|v| v.is_table()) {
            cfg.insert(
                PROJECT_TABLE.to_owned(),
                toml::Value::Table(toml::Table::new()),
            );
        }
        if let Some(table) = cfg.get_mut(PROJECT_TABLE).and_then(|v| v.as_table_mut()) {
            table.insert(valid.to_owned(), toml::Value::String(trimmed.to_owned()));
        }
        proj.write().map_err(|e| e.to_string())
    }

    /// Delete a named query from the `[queries]` table of the project's `ticad.toml`.
    pub fn delete_project_query(board_path: &Path, name: &str) -> Result<bool, String> {
        let valid = validate_query_name(name)?;
        let mut proj = Project::open_lenient(board_path).map_err(|e| e.to_string())?;
        let existed = proj
            .config()
            .get(PROJECT_TABLE)
            .and_then(|v| v.as_table())
            .is_some_and(|t| t.contains_key(valid));
        if !existed {
            return Ok(false);
        }
        if let Some(table) = proj
            .config_mut()
            .get_mut(PROJECT_TABLE)
            .and_then(|v| v.as_table_mut())
        {
            table.remove(valid);
        }
        proj.write().map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Resolve a saved query by name (project queries override user queries when `scope` is `None`).
    pub fn resolve(
        &self,
        name: &str,
        board_path: Option<&Path>,
        scope: Option<QueryScope>,
    ) -> Result<(QueryScope, String), String> {
        let valid = validate_query_name(name)?;
        match scope {
            Some(QueryScope::Project) => {
                let bp = board_path.ok_or_else(|| {
                    "no open board with a project file for project-level queries".to_string()
                })?;
                let map = Self::load_project_queries(bp)?;
                map.get(valid)
                    .map(|e| (QueryScope::Project, e.clone()))
                    .ok_or_else(|| format!("project query '{valid}' not found"))
            }
            Some(QueryScope::User) => self
                .user_queries
                .get(valid)
                .map(|e| (QueryScope::User, e.clone()))
                .ok_or_else(|| format!("user query '{valid}' not found")),
            None => {
                if let Some(bp) = board_path
                    && let Ok(map) = Self::load_project_queries(bp)
                    && let Some(expr) = map.get(valid)
                {
                    return Ok((QueryScope::Project, expr.clone()));
                }
                self.user_queries
                    .get(valid)
                    .map(|e| (QueryScope::User, e.clone()))
                    .ok_or_else(|| format!("saved query '{valid}' not found"))
            }
        }
    }

    /// List all saved queries from project storage (if `board_path` is given) and user storage.
    pub fn list_all(&self, board_path: Option<&Path>) -> Result<Vec<SavedQueryEntry>, String> {
        let mut out = Vec::new();
        if let Some(bp) = board_path
            && let Ok(proj_map) = Self::load_project_queries(bp)
        {
            for (name, expr) in proj_map {
                out.push(SavedQueryEntry {
                    name,
                    expr,
                    scope: QueryScope::Project,
                });
            }
        }
        for (name, expr) in &self.user_queries {
            out.push(SavedQueryEntry {
                name: name.clone(),
                expr: expr.clone(),
                scope: QueryScope::User,
            });
        }
        Ok(out)
    }
}

/// Shared handle to [`QueryStore`] held by [`Registry`].
#[derive(Clone, Debug, Default)]
pub struct QueryStoreHandle(Arc<Mutex<QueryStore>>);

impl QueryStoreHandle {
    pub fn attach_user_dir(&self, dir: PathBuf) -> Result<(), String> {
        self.0.lock().unwrap().attach_user_dir(dir)
    }

    pub fn reload_user(&self) -> Result<(), String> {
        self.0.lock().unwrap().reload_user()
    }

    pub fn record_history(&self, expr: &str) {
        self.0.lock().unwrap().record_history(expr);
    }

    pub fn history(&self) -> Vec<String> {
        self.0.lock().unwrap().history().to_vec()
    }

    pub fn latest_history(&self) -> Option<String> {
        self.0.lock().unwrap().latest_history().map(str::to_owned)
    }

    pub fn clear_history(&self) {
        self.0.lock().unwrap().clear_history();
    }

    pub fn save_user(&self, name: &str, expr: &str) -> Result<(), String> {
        self.0.lock().unwrap().save_user(name, expr)
    }

    pub fn delete_user(&self, name: &str) -> Result<bool, String> {
        self.0.lock().unwrap().delete_user(name)
    }

    pub fn resolve(
        &self,
        name: &str,
        board_path: Option<&Path>,
        scope: Option<QueryScope>,
    ) -> Result<(QueryScope, String), String> {
        self.0.lock().unwrap().resolve(name, board_path, scope)
    }

    pub fn list_all(&self, board_path: Option<&Path>) -> Result<Vec<SavedQueryEntry>, String> {
        self.0.lock().unwrap().list_all(board_path)
    }
}

fn spec(id: &str, title: &str, description: &str, example: &str, params: Vec<ParamSpec>) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .chain(["filter", "find", "history"])
        .map(|k| k.to_lowercase())
        .collect();
    s.menu = Some("Edit/Select".into());
    s.mcp_name = Some(id.replace('.', "_"));
    s.example = Some(example.into());
    s.read_only = true;
    s.params = params;
    s
}

/// Register `query.save`, `query.run` and `query.delete` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let store_save = r.query_store();
    r.register(
        spec(
            "query.save",
            "Save query",
            "Save a named query expression to user or project storage.",
            "query.save my_tracks \"Type == 'Track'\"",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Name for the saved query."),
                ParamSpec::optional("expr", ParamType::Text, Value::Text(String::new()))
                    .rest()
                    .doc("Query expression to save (defaults to the most recent query in history)."),
                ParamSpec::optional("scope", ParamType::Text, Value::Text(String::new()))
                    .doc("Storage scope: user (default) or project."),
            ],
        ),
        Box::new(move |e: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            let raw_expr = p.str("expr").unwrap_or_default().trim();
            let expr = if !raw_expr.is_empty() {
                raw_expr.to_owned()
            } else if let Some(last) = store_save.latest_history() {
                last
            } else {
                return Reply::error(
                    "query.save: no expression given and query history is empty",
                );
            };

            let scope = match p.str("scope").map(str::trim).filter(|s| !s.is_empty()) {
                Some(s) => match QueryScope::parse(s) {
                    Ok(sc) => sc,
                    Err(err) => return Reply::error(format!("query.save: {err}")),
                },
                None => QueryScope::User,
            };

            let res = match scope {
                QueryScope::Project => match e.board_path() {
                    Some(bp) => QueryStore::save_project_query(&bp, name, &expr),
                    None => Err("no open board with a project file".into()),
                },
                QueryScope::User => store_save.save_user(name, &expr),
            };
            match res {
                Ok(()) => Reply::text(format!("saved query '{}' ({})", name, scope.as_str())),
                Err(err) => Reply::error(format!("query.save: {err}")),
            }
        }),
    )?;

    let store_run = r.query_store();
    let sel_run = r.selection();
    let filter_run = r.query_filter();
    let appearance_run = r.appearance();
    r.register(
        spec(
            "query.run",
            "Run saved query",
            "Run a named saved query on the open board.",
            "query.run my_tracks",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Name of the saved query to run."),
                ParamSpec::optional("mode", ParamType::Text, Value::Text("select".into()))
                    .doc("Result mode: select (default) or filter."),
                ParamSpec::optional("scope", ParamType::Text, Value::Text(String::new()))
                    .doc("Optional scope to search: project or user."),
            ],
        ),
        Box::new(move |e: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            let scope = match p.str("scope").map(str::trim).filter(|s| !s.is_empty()) {
                Some(s) => match QueryScope::parse(s) {
                    Ok(sc) => Some(sc),
                    Err(err) => return Reply::error(format!("query.run: {err}")),
                },
                None => None,
            };
            let mode = p
                .str("mode")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("select")
                .to_ascii_lowercase();
            if mode != "select" && mode != "filter" {
                return Reply::error(format!(
                    "query.run: invalid mode '{mode}': expected 'select' or 'filter'"
                ));
            }

            let bp = e.board_path();
            let (_resolved_scope, expr) = match store_run.resolve(name, bp.as_deref(), scope) {
                Ok(found) => found,
                Err(err) => return Reply::error(format!("query.run: {err}")),
            };
            let q = match Query::parse(&expr) {
                Ok(q) => q,
                Err(err) => return Reply::error(format!("query.run: {err}")),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(err.0),
            };
            let items = q.run(&snap);
            store_run.record_history(q.source());
            let uuids = item_uuids(&snap.board, &items);
            let count = uuids.len();
            if mode == "filter" {
                let matched: std::collections::BTreeSet<ticad_model::item::ItemId> =
                    items.iter().copied().collect();
                let uuid_set: HashSet<String> = uuids.into_iter().collect();
                filter_run.set(Some(QueryFilter {
                    expr: q.source().to_owned(),
                    items,
                    uuids: uuid_set,
                }));
                appearance_run.set_filter_matched_items(Some(matched));
                Reply::text(format!("filtered {count} object(s)"))
            } else {
                sel_run.replace(uuids);
                Reply::text(format!("selected {count} object(s)"))
            }
        }),
    )?;

    let store_del = r.query_store();
    r.register(
        spec(
            "query.delete",
            "Delete saved query",
            "Delete a named saved query from user or project storage.",
            "query.delete my_tracks",
            vec![
                ParamSpec::required("name", ParamType::Text)
                    .doc("Name of the saved query to delete."),
                ParamSpec::optional("scope", ParamType::Text, Value::Text(String::new()))
                    .doc("Optional scope to delete from: project or user."),
            ],
        ),
        Box::new(move |e: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            let scope = match p.str("scope").map(str::trim).filter(|s| !s.is_empty()) {
                Some(s) => match QueryScope::parse(s) {
                    Ok(sc) => Some(sc),
                    Err(err) => return Reply::error(format!("query.delete: {err}")),
                },
                None => None,
            };
            let bp = e.board_path();
            match scope {
                Some(QueryScope::Project) => {
                    let Some(bp) = bp else {
                        return Reply::error(
                            "query.delete: no open board with a project file",
                        );
                    };
                    match QueryStore::delete_project_query(&bp, name) {
                        Ok(true) => Reply::text(format!("deleted query '{name}' (project)")),
                        Ok(false) => Reply::error(format!("query.delete: project query '{name}' not found")),
                        Err(err) => Reply::error(format!("query.delete: {err}")),
                    }
                }
                Some(QueryScope::User) => match store_del.delete_user(name) {
                    Ok(true) => Reply::text(format!("deleted query '{name}' (user)")),
                    Ok(false) => Reply::error(format!("query.delete: user query '{name}' not found")),
                    Err(err) => Reply::error(format!("query.delete: {err}")),
                },
                None => {
                    if let Some(bp) = bp
                        && let Ok(true) = QueryStore::delete_project_query(&bp, name)
                    {
                        return Reply::text(format!("deleted query '{name}' (project)"));
                    }
                    match store_del.delete_user(name) {
                        Ok(true) => Reply::text(format!("deleted query '{name}' (user)")),
                        Ok(false) => Reply::error(format!("query.delete: saved query '{name}' not found")),
                        Err(err) => Reply::error(format!("query.delete: {err}")),
                    }
                }
            }
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_name_rejects_bad_names() {
        assert!(validate_query_name("").is_err());
        assert!(validate_query_name("a/b").is_err());
        assert!(validate_query_name("a b").is_err());
        assert!(validate_query_name("..").is_err());
        assert_eq!(validate_query_name("my_query-1").unwrap(), "my_query-1");
    }

    #[test]
    fn parse_qfnd_ignores_comments_and_blanks() {
        let raw = "# comment\n\nType == 'Track'\n  and Layer == 'F.Cu'\n";
        assert_eq!(parse_qfnd_text(raw), "Type == 'Track' and Layer == 'F.Cu'");
    }

    #[test]
    fn attach_is_lazy_and_reload_clears_missing_history() {
        let dir = std::env::temp_dir().join(format!(
            "ticad_query_store_unit_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let mut store = QueryStore::new();
        store.record_history("Type == 'Track'");
        assert_eq!(store.history(), &["Type == 'Track'".to_string()]);

        // Attaching a non-existent dir does not create it and clears stale in-memory history.
        store.attach_user_dir(dir.clone()).expect("attach missing dir");
        assert!(!dir.exists());
        assert!(store.history().is_empty());

        // Recording history creates the dir lazily; removing history.txt and reloading clears it.
        store.record_history("Type == 'Via'");
        assert!(dir.join(HISTORY_FILE).exists());
        std::fs::remove_file(dir.join(HISTORY_FILE)).expect("remove history.txt");
        store.reload_user().expect("reload after history removal");
        assert!(store.history().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
