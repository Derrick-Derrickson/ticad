//! The recently opened projects (`project.recent`, `project.open_recent`, `project.clear_recent`;
//! REQ_UI_239, ARCH_UI_015).

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use ticad_engine::{Engine, Reply};
use ticad_project::{RecentEntry, RecentProjects};

static KEEP_IN_USER_STATE: AtomicBool = AtomicBool::new(false);

/// Make every registry built from now on keep the list in the user state directory. The
/// application calls this at start-up for the sessions a user works in; without it the list lives
/// in memory, so tests and batch runs never touch the user's files.
pub fn keep_in_user_state() {
    KEEP_IN_USER_STATE.store(true, Ordering::Relaxed);
}

/// Where the list is kept: the `ticad` directory of the user's data directory.
pub fn user_state_dir() -> Option<PathBuf> {
    ticad_platform::data_dir().map(|d| d.join("ticad"))
}

/// The registry's recent-projects list.
#[derive(Clone, Debug)]
pub struct RecentHandle(Arc<Mutex<RecentProjects>>);

impl Default for RecentHandle {
    fn default() -> Self {
        let state = KEEP_IN_USER_STATE
            .load(Ordering::Relaxed)
            .then(user_state_dir)
            .flatten();
        let list = match state {
            Some(dir) => RecentProjects::in_dir(&dir),
            None => RecentProjects::in_memory(),
        };
        RecentHandle(Arc::new(Mutex::new(list)))
    }
}

impl RecentHandle {
    fn lock(&self) -> MutexGuard<'_, RecentProjects> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keep the list in the state directory `dir` from now on.
    pub fn attach(&self, dir: &Path) {
        *self.lock() = RecentProjects::in_dir(dir);
    }

    /// Note that the project at `path` was opened or saved. A list that cannot be written is left
    /// as it is: it never makes an open or a save fail.
    pub fn record(&self, path: &Path) {
        let _ = self.lock().record(path);
    }

    /// The listed projects, most recent first.
    pub fn list(&self) -> std::io::Result<Vec<RecentEntry>> {
        self.lock().list()
    }

    fn clear(&self) -> std::io::Result<()> {
        self.lock().clear()
    }
}

fn spec(id: &str, title: &str, description: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = ["recent", "project", "open", "history", "file"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("File/Recent projects".into());
    s
}

fn format_entries(entries: &[RecentEntry]) -> String {
    if entries.is_empty() {
        return "no recent projects".into();
    }
    entries
        .iter()
        .enumerate()
        .map(|(i, e)| format!("{}  {}{}", i + 1, e.path.display(), if e.missing { "  (missing)" } else { "" }))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The path of entry `n` (from 1) of the list, when it can be opened.
fn entry_path(entries: &[RecentEntry], n: i64) -> Result<String, String> {
    let entry = usize::try_from(n)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| entries.get(i))
        .ok_or_else(|| format!("project.open_recent: no recent project {n} (the list holds {})", entries.len()))?;
    if entry.missing {
        return Err(format!("{}: the project no longer exists", entry.path.display()));
    }
    Ok(entry.path.display().to_string())
}

/// Register `project.recent`, `project.open_recent` and `project.clear_recent`.
pub fn register(reg: &mut Registry) -> Result<(), String> {
    let recent = reg.recent();

    let mut s = spec(
        "project.recent",
        "List Recent Projects",
        "List the recently opened or saved projects, most recent first, marking those whose board file no longer exists.",
    );
    s.example = Some("project.recent".into());
    s.mcp_name = Some("project_recent".into());
    s.read_only = true;
    let list = recent.clone();
    reg.register(
        s,
        Box::new(move |_: &mut Engine, _| match list.list() {
            Ok(entries) => Reply::text(format_entries(&entries)),
            Err(e) => Reply::error(format!("recent projects: {e}")),
        }),
    )?;

    let mut s = spec(
        "project.open_recent",
        "Open Recent Project",
        "Open the board of a project from the recent list, by its number in project.recent.",
    );
    s.params = vec![ParamSpec::required("n", ParamType::Int).doc("Number of the entry in project.recent, from 1.")];
    s.example = Some("project.open_recent 1".into());
    s.mcp_name = Some("project_open_recent".into());
    let list = recent.clone();
    let docs = reg.documents();
    let net_colours = reg.net_colours();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let path = list
                .list()
                .map_err(|err| format!("recent projects: {err}"))
                .and_then(|entries| entry_path(&entries, p.int("n").unwrap_or_default()));
            match path {
                Ok(path) => super::board::open_board(e, &docs, &net_colours, Path::new(&path), &path),
                Err(m) => Reply::error(m),
            }
        }),
    )?;

    let mut s = spec("project.clear_recent", "Clear Recent Projects", "Empty the list of recently opened projects.");
    s.example = Some("project.clear_recent".into());
    s.mcp_name = Some("project_clear_recent".into());
    // It changes user state, never the board.
    s.read_only = true;
    reg.register(
        s,
        Box::new(move |_: &mut Engine, _| match recent.clear() {
            Ok(()) => Reply::text("recent projects cleared"),
            Err(e) => Reply::error(format!("recent projects: {e}")),
        }),
    )?;

    Ok(())
}
