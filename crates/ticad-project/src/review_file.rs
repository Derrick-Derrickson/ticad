//! Review records as files (REQ_RUL_201, ARCH_UI_018, ARCH_IO_002): one TOML file per thread
//! under `review/` in the project directory, so that threads added by different people merge
//! under version control. A file is named after its record's id (`comment-<id>.toml`,
//! `review-<id>.toml`). Review records are not part of the board.

use crate::project::write_atomic;
use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

/// Directory of the review records inside a project directory.
pub const REVIEW_DIR: &str = "review";

/// Where a comment is attached.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    /// Board position in nanometres. With an object, the object's last known position.
    pub x: i64,
    pub y: i64,
    /// UUID of the object the comment is on; `None` for a comment on a location.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Open,
    Resolved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub id: String,
    pub author: String,
    /// Milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    pub text: String,
}

/// A comment and its replies: one thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub author: String,
    /// Milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    pub text: String,
    pub anchor: Anchor,
    /// Oldest first.
    #[serde(default, rename = "reply", skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Reply>,
}

/// A design review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub id: String,
    pub title: String,
    pub author: String,
    /// Milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewers: Vec<String>,
}

/// A record kept in a file of its own.
pub trait ReviewRecord: Serialize + DeserializeOwned {
    /// File name prefix of this kind of record.
    const PREFIX: &'static str;
    fn id(&self) -> &str;
}

impl ReviewRecord for Comment {
    const PREFIX: &'static str = "comment-";
    fn id(&self) -> &str {
        &self.id
    }
}

impl ReviewRecord for Review {
    const PREFIX: &'static str = "review-";
    fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Debug)]
pub enum ReviewFileError {
    Io(PathBuf, std::io::Error),
    Parse(PathBuf, String),
    /// An id that cannot be part of a file name.
    BadId(String),
}

impl std::fmt::Display for ReviewFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReviewFileError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ReviewFileError::Parse(p, e) => write!(f, "{}: {e}", p.display()),
            ReviewFileError::BadId(id) => write!(f, "review record id {id:?}: use letters, digits and '-'"),
        }
    }
}

impl std::error::Error for ReviewFileError {}

/// Whether `id` can name a record: ASCII letters, digits and `-` (a UUID qualifies).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn record_path<T: ReviewRecord>(project_dir: &Path, id: &str) -> Result<PathBuf, ReviewFileError> {
    if !valid_id(id) {
        return Err(ReviewFileError::BadId(id.to_owned()));
    }
    Ok(project_dir.join(REVIEW_DIR).join(format!("{}{id}.toml", T::PREFIX)))
}

/// Whether there is a file for the record with `id`, readable or not.
pub fn record_exists<T: ReviewRecord>(project_dir: &Path, id: &str) -> bool {
    record_path::<T>(project_dir, id).is_ok_and(|p| p.symlink_metadata().is_ok())
}

/// Read every record of one kind, ordered by file name. A file that cannot be read or parsed
/// (for example one with merge conflict markers) is reported in the second list and left alone.
pub fn read_records<T: ReviewRecord>(project_dir: &Path) -> Result<(Vec<T>, Vec<ReviewFileError>), ReviewFileError> {
    let dir = project_dir.join(REVIEW_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), Vec::new())),
        Err(e) => return Err(ReviewFileError::Io(dir, e)),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| ReviewFileError::Io(dir.clone(), e))?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if name.starts_with(T::PREFIX) && name.ends_with(".toml") {
            paths.push(path);
        }
    }
    paths.sort();
    let (mut records, mut problems) = (Vec::new(), Vec::new());
    for path in paths {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                problems.push(ReviewFileError::Io(path, e));
                continue;
            }
        };
        match toml::from_str::<T>(&text) {
            Ok(r) if record_path::<T>(project_dir, r.id()).is_ok_and(|p| p == path) => records.push(r),
            Ok(r) => {
                let message = format!("id {:?} does not match the file name", r.id());
                problems.push(ReviewFileError::Parse(path, message));
            }
            Err(e) => problems.push(ReviewFileError::Parse(path, e.to_string())),
        }
    }
    Ok((records, problems))
}

/// Write one record to its file, atomically. A file that already holds the same text is left alone.
pub fn write_record<T: ReviewRecord>(project_dir: &Path, record: &T) -> Result<(), ReviewFileError> {
    let path = record_path::<T>(project_dir, record.id())?;
    let text = toml::to_string_pretty(record).map_err(|e| ReviewFileError::Parse(path.clone(), e.to_string()))?;
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    let dir = project_dir.join(REVIEW_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| ReviewFileError::Io(dir.clone(), e))?;
    write_atomic(&path, &text).map_err(|e| match e {
        crate::ProjectError::Io(p, e) => ReviewFileError::Io(p, e),
        other => ReviewFileError::Parse(path.clone(), other.to_string()),
    })
}

/// Delete the file of the record with `id`, if there is one.
pub fn remove_record<T: ReviewRecord>(project_dir: &Path, id: &str) -> Result<(), ReviewFileError> {
    let path = record_path::<T>(project_dir, id)?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ReviewFileError::Io(path, e)),
        _ => Ok(()),
    }
}
