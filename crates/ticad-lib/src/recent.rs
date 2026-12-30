//! Favourite libraries and recently used footprints (T3.092, REQ_LIB_075, REQ_LIB_076,
//! ARCH_LIB_001): two lists that belong to the user, not to a project. [`UserLibraries`] keeps
//! the pinned library nicknames and the footprints most recently placed from a library, in a
//! small file in the user's configuration directory, or in memory when it has no file.
//!
//! Every placement of a footprint from a library calls [`UserLibraries::note_used`]. The length
//! of the recent list is the caller's (a preference). A library that is not there is never an
//! error: its entries are kept, and only a footprint that is gone from a library that is there is
//! dropped.

use crate::library::{LibError, LibId};
use crate::table::Resolver;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The length of the recent list unless a preference says otherwise.
pub const DEFAULT_RECENT_LIMIT: usize = 20;

const FILE_NAME: &str = "library_state.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    pinned: Vec<String>,
    /// `nickname:name`, the most recently used first.
    recent: Vec<String>,
    /// Fields this version does not know, written back unchanged.
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Default)]
struct Inner {
    path: Option<PathBuf>,
    /// The lists when there is no file. With a file, the file is the truth, so that two running
    /// programs do not undo each other's changes.
    memory: State,
}

impl Inner {
    fn read(&self) -> Result<State, LibError> {
        let Some(path) = &self.path else { return Ok(self.memory.clone()) };
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| LibError::Parse(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(LibError::Io(e).in_file(path)),
        }
    }

    fn write(&mut self, state: State) -> Result<(), LibError> {
        let Some(path) = &self.path else {
            self.memory = state;
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&state).map_err(|e| LibError::Parse(e.to_string()))?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        Ok(())
    }

    /// Change the lists; true when they changed (and were written). A file that cannot be read is
    /// left as it is.
    fn change(&mut self, f: impl FnOnce(&mut State)) -> Result<bool, LibError> {
        let before = self.read()?;
        let mut state = before.clone();
        f(&mut state);
        if state == before {
            return Ok(false);
        }
        self.write(state)?;
        Ok(true)
    }
}

/// The user's pinned libraries and recently used footprints. Clones share one store.
#[derive(Clone, Debug, Default)]
pub struct UserLibraries(Arc<Mutex<Inner>>);

impl UserLibraries {
    /// A store kept in memory only, until [`UserLibraries::attach`] gives it a file.
    pub fn new() -> UserLibraries {
        UserLibraries::default()
    }

    /// A store kept in the file `path`, which need not exist yet.
    pub fn open(path: impl Into<PathBuf>) -> UserLibraries {
        let store = UserLibraries::new();
        store.attach(path);
        store
    }

    /// Keep the lists in the file `path` from now on.
    pub fn attach(&self, path: impl Into<PathBuf>) {
        self.lock().path = Some(path.into());
    }

    /// The file the lists are kept in, if any.
    pub fn path(&self) -> Option<PathBuf> {
        self.lock().path.clone()
    }

    /// The user's own file, in the configuration directory.
    pub fn default_path() -> Option<PathBuf> {
        ticad_platform::config_dir().map(|d| d.join("ticad").join(FILE_NAME))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self) -> State {
        self.lock().read().unwrap_or_default()
    }

    /// Pin a library by nickname; false when it was pinned already.
    pub fn pin(&self, nickname: &str) -> Result<bool, LibError> {
        self.lock().change(|s| {
            if !s.pinned.iter().any(|n| n == nickname) {
                s.pinned.push(nickname.to_owned());
            }
        })
    }

    /// Unpin a library; false when it was not pinned.
    pub fn unpin(&self, nickname: &str) -> Result<bool, LibError> {
        self.lock().change(|s| s.pinned.retain(|n| n != nickname))
    }

    /// The pinned nicknames, in the order they were pinned.
    pub fn pinned(&self) -> Vec<String> {
        self.state().pinned
    }

    /// Note that the footprint `id` was placed from its library: it goes to the front of the
    /// recent list, which keeps at most `limit` entries.
    pub fn note_used(&self, id: &LibId, limit: usize) -> Result<(), LibError> {
        self.note_used_all(std::slice::from_ref(id), limit)
    }

    /// [`UserLibraries::note_used`] for several footprints placed together, the last one newest.
    /// A name with no library nickname is not from a library and is left out.
    pub fn note_used_all(&self, ids: &[LibId], limit: usize) -> Result<(), LibError> {
        let ids: Vec<String> = ids.iter().filter(|id| !id.nickname.is_empty()).map(LibId::to_string).collect();
        if ids.is_empty() {
            return Ok(());
        }
        self.lock().change(|s| {
            for id in ids {
                s.recent.retain(|r| *r != id);
                s.recent.insert(0, id);
            }
            s.recent.truncate(limit);
        })?;
        Ok(())
    }

    /// The recent list, the most recently used first, at most `limit` entries, without looking at
    /// the libraries.
    pub fn recent(&self, limit: usize) -> Vec<LibId> {
        self.state().recent.iter().filter_map(|r| LibId::parse(r).ok()).take(limit).collect()
    }

    /// The recent footprints that `libraries` can supply now, at most `limit`. A footprint gone
    /// from a library that is there is dropped from the list; one whose library cannot be read
    /// (missing, disabled or unknown) is only left out.
    pub fn recent_available(&self, libraries: &Resolver, limit: usize) -> Vec<LibId> {
        let mut found = Vec::new();
        let mut gone = Vec::new();
        for id in self.recent(usize::MAX) {
            if libraries.find(&id).is_ok() {
                found.push(id);
            } else if library_is_there(libraries, &id.nickname) {
                gone.push(id.to_string());
            }
        }
        if !gone.is_empty() {
            // The list shown is right whether or not the file can be written.
            let _ = self.lock().change(|s| s.recent.retain(|r| !gone.contains(r)));
        }
        found.truncate(limit);
        found
    }
}

/// Whether a table names `nickname` and its directory can be listed.
fn library_is_there(libraries: &Resolver, nickname: &str) -> bool {
    libraries.library_dir(nickname).is_ok_and(|dir| dir.is_dir())
}
