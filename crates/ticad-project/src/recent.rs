//! The recently opened projects (REQ_UI_239, ARCH_UI_015). A project is named by its board file.
//!
//! The list is user state, not a preference: it has its own file in the user state directory, so
//! exporting preferences never carries paths. Writers take a lock beside the file and replace the
//! file atomically, so concurrent ticad processes neither corrupt it nor drop each other's entries.

use serde_json::{Value, json};
use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::project::{ProjectError, write_atomic};

/// The most projects the list holds; the oldest are dropped.
pub const MAX_RECENT: usize = 20;

const FILE_NAME: &str = "recent_projects.json";
const LOCK_NAME: &str = "recent_projects.lock";
/// The longest a writer waits for the lock: the list is written during an open or a save, which a
/// stopped process holding the lock must not hang.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// One project of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentEntry {
    /// The absolute path of the board file.
    pub path: PathBuf,
    /// The file no longer exists. The entry stays in the list.
    pub missing: bool,
}

#[derive(Debug)]
enum Store {
    Memory(Mutex<Vec<PathBuf>>),
    File(PathBuf),
}

/// The list, most recent first and without duplicates.
#[derive(Debug)]
pub struct RecentProjects(Store);

impl RecentProjects {
    /// A list that lives only as long as this value and writes nothing.
    pub fn in_memory() -> RecentProjects {
        RecentProjects(Store::Memory(Mutex::default()))
    }

    /// The list stored in the state directory `dir`, which is created on the first write.
    pub fn in_dir(dir: &Path) -> RecentProjects {
        RecentProjects(Store::File(dir.join(FILE_NAME)))
    }

    /// Put the project at `path` first. A path that names a listed file replaces that entry.
    pub fn record(&self, path: &Path) -> io::Result<()> {
        let path = std::path::absolute(path)?;
        let real = std::fs::canonicalize(&path).ok();
        self.update(|list| {
            list.retain(|p| *p != path && (real.is_none() || std::fs::canonicalize(p).ok() != real));
            list.insert(0, path);
            list.truncate(MAX_RECENT);
        })
    }

    /// Empty the list.
    pub fn clear(&self) -> io::Result<()> {
        self.update(Vec::clear)
    }

    /// The listed projects, most recent first. A damaged file reads as an empty list.
    pub fn list(&self) -> io::Result<Vec<RecentEntry>> {
        let paths = match &self.0 {
            Store::Memory(m) => m.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            Store::File(file) => read(file)?,
        };
        Ok(paths
            .into_iter()
            .map(|path| {
                // A path that cannot be checked (no permission) is not reported as gone.
                let missing = matches!(path.try_exists(), Ok(false));
                RecentEntry { path, missing }
            })
            .collect())
    }

    fn update(&self, change: impl FnOnce(&mut Vec<PathBuf>)) -> io::Result<()> {
        match &self.0 {
            Store::Memory(m) => {
                change(&mut m.lock().unwrap_or_else(|e| e.into_inner()));
                Ok(())
            }
            Store::File(file) => {
                let dir = file.parent().unwrap_or_else(|| Path::new("."));
                std::fs::create_dir_all(dir)?;
                // Held over the read and the write; released when the handle is dropped.
                let lock = File::options().create(true).truncate(false).write(true).open(dir.join(LOCK_NAME))?;
                lock_within(&lock, LOCK_WAIT)?;
                let mut list = read(file)?;
                change(&mut list);
                write(file, &list)
            }
        }
    }
}

fn lock_within(lock: &File, wait: Duration) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => std::thread::sleep(Duration::from_millis(10)),
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the list is locked by another process"));
            }
        }
    }
}

fn read(file: &Path) -> io::Result<Vec<PathBuf>> {
    let text = match std::fs::read(file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let doc: Value = serde_json::from_slice(&text).unwrap_or_default();
    Ok(doc["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(PathBuf::from))
        .take(MAX_RECENT)
        .collect())
}

fn write(file: &Path, list: &[PathBuf]) -> io::Result<()> {
    // JSON holds text: a path that is not UTF-8 is left out.
    let projects: Vec<&str> = list.iter().filter_map(|p| p.to_str()).collect();
    let text = format!("{:#}\n", json!({ "projects": projects }));
    write_atomic(file, &text).map_err(|e| match e {
        ProjectError::Io(_, e) => e,
        other => io::Error::other(other.to_string()),
    })
}
