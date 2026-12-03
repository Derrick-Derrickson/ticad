//! Append-only ECO log beside the board (`<name>.ticad.eco.log`).

use crate::eco::Eco;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use ticad_project::Project;

/// Metadata retained for an applied ECO commit so an `undo` appends a reversal entry.
#[derive(Debug, Clone)]
pub struct EcoLogMeta {
    pub source_path: Option<PathBuf>,
    pub source_hash: String,
    /// `(change_id, description)` for every change that was applied in that commit.
    pub applied_changes: Vec<(String, String)>,
}

/// Current wall-clock time in milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Format a Unix-epoch millisecond timestamp as UTC ISO-8601 (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub fn format_timestamp_utc(ms: u64) -> String {
    let total_secs = ms / 1000;
    let millis = ms % 1000;
    let days = (total_secs / 86_400) as i64;
    let rem = total_secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

/// SHA-256 hex digest of `source_text`, prefixed with `sha256:`.
pub fn netlist_hash(source_text: &str) -> String {
    format!("sha256:{}", ticad_project::history::sha256_hex(source_text.as_bytes()))
}

/// Format `netlist_path` relative to `project_dir` when inside the project, or as a bare
/// file name when outside the project (never leaking user names or external directories).
pub fn sanitize_netlist_path(netlist_path: Option<&Path>, project_dir: &Path) -> String {
    let Some(path) = netlist_path else {
        return "(inline)".to_owned();
    };
    if let Ok(r) = path.strip_prefix(project_dir) {
        return normalize_rel(r);
    }
    if let (Ok(cp), Ok(cd)) = (std::fs::canonicalize(path), std::fs::canonicalize(project_dir))
        && let Ok(r) = cp.strip_prefix(cd)
    {
        return normalize_rel(r);
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("(external)")
        .to_owned()
}

fn normalize_rel(p: &Path) -> String {
    p.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Build [`EcoLogMeta`] for `eco` (used for undo reversal entries).
pub fn meta_for(eco: &Eco) -> EcoLogMeta {
    let applied_changes = eco
        .changes
        .iter()
        .filter(|c| c.included)
        .map(|c| (c.id.0.clone(), c.describe()))
        .collect();
    EcoLogMeta {
        source_path: eco.source_path.clone(),
        source_hash: netlist_hash(&eco.source_text),
        applied_changes,
    }
}

/// Format a deterministic `APPLY` log entry for `eco`.
pub fn format_apply_entry(eco: &Eco, project_dir: &Path, timestamp_ms: u64) -> String {
    let ts = format_timestamp_utc(timestamp_ms);
    let source = sanitize_netlist_path(eco.source_path.as_deref(), project_dir);
    let hash = netlist_hash(&eco.source_text);
    let applied = eco.changes.iter().filter(|c| c.included).count();
    let excluded = eco.changes.len().saturating_sub(applied);

    let mut out = String::new();
    let _ = writeln!(
        out,
        "[{ts}] APPLY  source={source}  hash={hash}  applied={applied}  excluded={excluded}"
    );
    if eco.changes.is_empty() {
        out.push_str("  (no changes)\n");
    } else {
        for c in &eco.changes {
            let tag = if c.included { "APPLIED " } else { "EXCLUDED" };
            let _ = writeln!(out, "  {tag}  {}  {}", c.id, c.describe());
        }
    }
    out.push('\n');
    out
}

/// Format a deterministic `UNDO` reversal log entry for a previously applied ECO.
pub fn format_undo_entry(meta: &EcoLogMeta, project_dir: &Path, timestamp_ms: u64) -> String {
    let ts = format_timestamp_utc(timestamp_ms);
    let source = sanitize_netlist_path(meta.source_path.as_deref(), project_dir);
    let reverted = meta.applied_changes.len();

    let mut out = String::new();
    let _ = writeln!(
        out,
        "[{ts}] UNDO   source={source}  hash={}  reverted={reverted}",
        meta.source_hash
    );
    for (id, desc) in &meta.applied_changes {
        let _ = writeln!(out, "  REVERTED  {id}  {desc}");
    }
    out.push('\n');
    out
}

/// Format a deterministic `REDO` re-apply log entry for a previously applied ECO.
pub fn format_reapply_entry(meta: &EcoLogMeta, project_dir: &Path, timestamp_ms: u64) -> String {
    let ts = format_timestamp_utc(timestamp_ms);
    let source = sanitize_netlist_path(meta.source_path.as_deref(), project_dir);
    let applied = meta.applied_changes.len();

    let mut out = String::new();
    let _ = writeln!(
        out,
        "[{ts}] REDO   source={source}  hash={}  applied={applied}",
        meta.source_hash
    );
    for (id, desc) in &meta.applied_changes {
        let _ = writeln!(out, "  APPLIED   {id}  {desc}");
    }
    out.push('\n');
    out
}

fn append_to_log(project: &Project, entry: &str) -> Result<(), String> {
    let path = project.eco_log_path();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(entry.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.sync_all()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

/// Append an `APPLY` record for `eco` to `project`'s ECO log file.
pub fn append_apply_record(eco: &Eco, project: &Project, timestamp_ms: u64) -> Result<(), String> {
    let entry = format_apply_entry(eco, project.dir(), timestamp_ms);
    append_to_log(project, &entry)
}

/// Append an `UNDO` reversal record to `project`'s ECO log file.
pub fn append_undo_record(
    meta: &EcoLogMeta,
    project: &Project,
    timestamp_ms: u64,
) -> Result<(), String> {
    let entry = format_undo_entry(meta, project.dir(), timestamp_ms);
    append_to_log(project, &entry)
}

/// Append a `REDO` re-apply record to `project`'s ECO log file.
pub fn append_reapply_record(
    meta: &EcoLogMeta,
    project: &Project,
    timestamp_ms: u64,
) -> Result<(), String> {
    let entry = format_reapply_entry(meta, project.dir(), timestamp_ms);
    append_to_log(project, &entry)
}

/// Read `project`'s ECO log file, returning `None` if no log file exists yet.
pub fn read_log(project: &Project) -> Result<Option<String>, String> {
    let path = project.eco_log_path();
    match std::fs::read_to_string(&path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
