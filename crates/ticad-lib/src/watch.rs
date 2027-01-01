//! Library change detection and reload (T3.091, REQ_LIB_090, ARCH_LIB_001, ARCH_IO_006).
//!
//! A [`LibraryWatcher`] follows the files of the enabled libraries and the library table files
//! with the [`FileWatcher`], gathers a burst of changes into one [`LibraryChange`] and publishes
//! it on a channel; the index and the browser follow that. All file system work is done on
//! service threads, so the UI thread only drains the channel when woken.
//!
//! [`OpenFootprint`] is the rule for a footprint open in the editor: without unsaved edits it is
//! loaded again, with them it is left alone and a [`ReloadOffer`] asks to reload or keep.

use crate::index::{LibraryIndex, RefreshStats};
use crate::library::{LibError, LibId, Library};
use crate::pretty::PrettyLibrary;
use crate::table::{KICAD_FORMAT, Resolver, TableScope};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use ticad_model::Footprint;
use ticad_model::par::TaskCtx;
use ticad_project::{DirTarget, FileChanged, FileWatcher, WatchedKind, board_hash};

/// One watched library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySource {
    /// The library's nickname.
    pub library: String,
    /// Its directory, or its file for a library that is one file.
    pub path: PathBuf,
    /// The extension of its item files; every file when `None`.
    pub extension: Option<String>,
}

impl LibrarySource {
    /// A native `.pretty` directory library.
    pub fn pretty(library: impl Into<String>, dir: impl Into<PathBuf>) -> LibrarySource {
        LibrarySource { library: library.into(), path: dir.into(), extension: Some("kicad_mod".to_owned()) }
    }
}

/// What a [`LibraryWatcher`] watches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibrarySources {
    pub libraries: Vec<LibrarySource>,
    /// Library table files, which need not exist yet.
    pub tables: Vec<PathBuf>,
}

impl LibrarySources {
    /// The enabled libraries of a resolver whose paths expand; no table files.
    pub fn from_resolver(resolver: &Resolver) -> LibrarySources {
        let libraries = resolver
            .entries()
            .into_iter()
            .filter(|r| r.entry.enabled)
            .filter_map(|r| {
                let path = r.location.ok()?;
                let mut source = LibrarySource::pretty(r.entry.nickname, path);
                if !r.entry.format.eq_ignore_ascii_case(KICAD_FORMAT) {
                    source.extension = None;
                }
                Some(source)
            })
            .collect();
        LibrarySources { libraries, tables: Vec::new() }
    }

    /// The enabled libraries and the project and global tables of a board. This reads the tables,
    /// so call it off the UI thread.
    pub fn for_board(board: Option<&Path>) -> LibrarySources {
        let (resolver, _) = Resolver::for_board(board);
        let mut sources = LibrarySources::from_resolver(&resolver);
        sources.tables = [TableScope::Project, TableScope::Global].iter().filter_map(|s| s.file(board).ok()).collect();
        sources
    }

    fn targets(&self) -> Vec<DirTarget> {
        let target = |path: &PathBuf, extension: &Option<String>| DirTarget {
            path: path.clone(),
            extension: extension.clone(),
            kind: WatchedKind::Library,
        };
        let mut seen = BTreeSet::new();
        self.libraries
            .iter()
            .map(|l| target(&l.path, &l.extension))
            .chain(self.tables.iter().map(|t| target(t, &None)))
            .filter(|t| seen.insert(t.path.clone()))
            .collect()
    }
}

/// A library file that was added, changed or removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryFile {
    pub library: String,
    pub path: PathBuf,
    /// The file is gone; otherwise it is new or has other content or another time.
    pub removed: bool,
}

/// The library change event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibraryChange {
    /// Changed library files, in path order. A file of a directory with two nicknames is listed
    /// once for each.
    pub files: Vec<LibraryFile>,
    /// Changed table files. The set of libraries may differ: read the tables again and give the
    /// watcher the new [`LibrarySources`].
    pub tables: Vec<PathBuf>,
}

impl LibraryChange {
    /// The nicknames of the libraries with changed files, sorted.
    pub fn libraries(&self) -> Vec<&str> {
        let names: BTreeSet<&str> = self.files.iter().map(|f| f.library.as_str()).collect();
        names.into_iter().collect()
    }

    /// Bring the index of a directory library up to date if the change concerns it.
    pub fn update_index(&self, index: &mut LibraryIndex, dir: &Path, ctx: &dyn TaskCtx) -> Result<Option<RefreshStats>, LibError> {
        if !self.files.iter().any(|f| f.library == index.library) {
            return Ok(None);
        }
        index.refresh(dir, ctx).map(Some)
    }

    fn is_empty(&self) -> bool {
        self.files.is_empty() && self.tables.is_empty()
    }
}

/// How often the files are looked at and how changes are gathered.
#[derive(Clone, Copy, Debug)]
pub struct LibraryTiming {
    /// Between two looks at the files.
    pub interval: Duration,
    /// A burst has ended when nothing changed for this long; longer than `interval`.
    pub settle: Duration,
    /// A burst that does not end is published after this long.
    pub max_delay: Duration,
}

impl Default for LibraryTiming {
    fn default() -> LibraryTiming {
        LibraryTiming {
            interval: Duration::from_millis(500),
            settle: Duration::from_millis(750),
            max_delay: Duration::from_secs(5),
        }
    }
}

enum Cmd {
    Set(LibrarySources),
    /// The file watcher has sent events.
    Events,
    Sync(Sender<()>),
    Stop,
}

/// Handle to the library watching service. Dropping it stops the service without waiting.
pub struct LibraryWatcher {
    cmd: Sender<Cmd>,
}

impl LibraryWatcher {
    /// Watch `sources`. `wake` is called after each event is put on the returned channel.
    pub fn start(sources: LibrarySources, wake: Arc<dyn Fn() + Send + Sync>) -> (LibraryWatcher, Receiver<LibraryChange>) {
        Self::start_with_timing(sources, LibraryTiming::default(), wake)
    }

    pub fn start_with_timing(
        sources: LibrarySources,
        timing: LibraryTiming,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> (LibraryWatcher, Receiver<LibraryChange>) {
        let (cmd, cmd_rx) = mpsc::channel();
        let (out, out_rx) = mpsc::channel();
        let events = cmd.clone();
        std::thread::Builder::new()
            .name("ticad-lib-watch".into())
            .spawn(move || serve(sources, timing, events, &cmd_rx, &out, &*wake))
            .expect("spawn ticad-lib-watch thread");
        (LibraryWatcher { cmd }, out_rx)
    }

    /// Replace what is watched, after the tables changed or another board was opened.
    pub fn set_sources(&self, sources: LibrarySources) {
        let _ = self.cmd.send(Cmd::Set(sources));
    }

    /// Wait until the baseline of the current sources is taken: changes made after this returns
    /// true are reported. Not for the UI thread.
    pub fn sync(&self, timeout: Duration) -> bool {
        let (tx, rx) = mpsc::channel();
        self.cmd.send(Cmd::Sync(tx)).is_ok() && rx.recv_timeout(timeout).is_ok()
    }
}

impl Drop for LibraryWatcher {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Stop);
    }
}

/// Changes seen and not yet published.
#[derive(Default)]
struct Pending {
    /// Path to "removed"; the last state of a file wins.
    files: BTreeMap<PathBuf, bool>,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Pending {
    fn add(&mut self, event: FileChanged) {
        let now = Instant::now();
        self.first.get_or_insert(now);
        self.last = Some(now);
        self.files.insert(event.path, event.hash.is_none());
    }

    fn due(&self, timing: &LibraryTiming) -> Option<Instant> {
        Some((self.last? + timing.settle).min(self.first? + timing.max_delay))
    }

    /// The event for what has gathered, naming the libraries of each file.
    fn take(&mut self, sources: &LibrarySources) -> LibraryChange {
        let mut change = LibraryChange::default();
        for (path, removed) in std::mem::take(self).files {
            if sources.tables.contains(&path) {
                change.tables.push(path.clone());
            }
            for l in &sources.libraries {
                if path == l.path || path.parent() == Some(l.path.as_path()) {
                    change.files.push(LibraryFile { library: l.library.clone(), path: path.clone(), removed });
                }
            }
        }
        change
    }
}

fn serve(
    mut sources: LibrarySources,
    timing: LibraryTiming,
    events: Sender<Cmd>,
    cmd_rx: &Receiver<Cmd>,
    out: &Sender<LibraryChange>,
    wake: &(dyn Fn() + Send + Sync),
) {
    let (files, files_rx) = FileWatcher::start_with_interval(
        Vec::new(),
        timing.interval,
        Arc::new(move || {
            let _ = events.send(Cmd::Events);
        }),
    );
    files.set_dirs(sources.targets());
    let mut pending = Pending::default();
    loop {
        // With nothing pending there is nothing to do until a command arrives.
        let cmd = match pending.due(&timing) {
            Some(due) => cmd_rx.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => cmd_rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match cmd {
            Ok(Cmd::Set(next)) => {
                sources = next;
                files.set_dirs(sources.targets());
            }
            Ok(Cmd::Events) => {
                for event in files_rx.try_iter() {
                    pending.add(event);
                }
            }
            Ok(Cmd::Sync(reply)) => {
                if files.sync(Duration::from_secs(60)) {
                    let _ = reply.send(());
                }
            }
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if pending.due(&timing).is_some_and(|due| Instant::now() >= due) {
            let change = pending.take(&sources);
            if !change.is_empty() {
                if out.send(change).is_err() {
                    return;
                }
                wake();
            }
        }
    }
}

/// The offer to reload or keep an open footprint whose file changed under unsaved edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReloadOffer {
    pub id: LibId,
    pub path: PathBuf,
    /// Hash of the content on disk that the offer is about.
    hash: [u8; 32],
}

impl fmt::Display for ReloadOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} was changed by another program while {} has unsaved edits: reload the file and lose your edits, or keep your version",
            self.path.display(),
            self.id
        )
    }
}

/// A changed file that could not be loaded; the open footprint is as before.
#[derive(Debug)]
pub struct ReloadFailure {
    pub path: PathBuf,
    pub error: LibError,
}

impl fmt::Display for ReloadFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display().to_string();
        // A load error names the file itself; the message names it once.
        let error = self.error.to_string().replace(&format!("{path}: "), "");
        write!(f, "{path} changed but cannot be loaded: {error}. The editor keeps the footprint it has; correct the file or save over it")
    }
}

/// What a library change did to an open footprint.
#[derive(Debug)]
pub enum Followed {
    /// The footprint's file has the content the editor knows.
    Unaffected,
    /// There were no unsaved edits: the new content is loaded.
    Reloaded,
    /// There are unsaved edits, which are untouched: ask, then call [`OpenFootprint::reload`] or
    /// [`OpenFootprint::keep`].
    Offer(ReloadOffer),
    /// The file is gone. The footprint stays open as unsaved work.
    Removed(PathBuf),
    Failed(ReloadFailure),
}

/// A library footprint open for editing, with what is known of its file.
pub struct OpenFootprint {
    id: LibId,
    library: PrettyLibrary,
    path: PathBuf,
    footprint: Footprint,
    unsaved: bool,
    /// Hash of the file content the editor has loaded, saved or chosen to keep its own over.
    seen: Option<[u8; 32]>,
    offer: Option<ReloadOffer>,
}

impl OpenFootprint {
    /// Open footprint `name` of the `.pretty` directory `dir`.
    pub fn open(nickname: &str, dir: &Path, name: &str) -> Result<OpenFootprint, LibError> {
        let library = PrettyLibrary::open(dir);
        let path = dir.join(format!("{name}.kicad_mod"));
        // Hashed before loading: a change in between is then seen as a change.
        let seen = std::fs::read(&path).ok().map(|b| board_hash(&b));
        let footprint = library.load(name)?;
        Ok(OpenFootprint { id: LibId::new(nickname, name), library, path, footprint, unsaved: false, seen, offer: None })
    }

    pub fn footprint(&self) -> &Footprint {
        &self.footprint
    }

    /// The footprint to edit; it counts as unsaved from now on.
    pub fn footprint_mut(&mut self) -> &mut Footprint {
        self.unsaved = true;
        &mut self.footprint
    }

    pub fn has_unsaved_edits(&self) -> bool {
        self.unsaved
    }

    /// Apply a library change event.
    pub fn follow(&mut self, change: &LibraryChange) -> Followed {
        if !change.files.iter().any(|f| f.path == self.path) {
            return Followed::Unaffected;
        }
        let hash = match std::fs::read(&self.path) {
            Ok(bytes) => board_hash(&bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if self.seen.take().is_none() {
                    return Followed::Unaffected;
                }
                self.unsaved = true;
                self.offer = None;
                return Followed::Removed(self.path.clone());
            }
            Err(e) => return Followed::Failed(ReloadFailure { path: self.path.clone(), error: LibError::Io(e) }),
        };
        if self.seen == Some(hash) {
            return Followed::Unaffected;
        }
        if self.unsaved {
            let offer = ReloadOffer { id: self.id.clone(), path: self.path.clone(), hash };
            self.offer = Some(offer.clone());
            return Followed::Offer(offer);
        }
        match self.reload() {
            Ok(()) => Followed::Reloaded,
            Err(error) => Followed::Failed(ReloadFailure { path: self.path.clone(), error }),
        }
    }

    /// Take the file's content, dropping unsaved edits. On an error nothing changes.
    pub fn reload(&mut self) -> Result<(), LibError> {
        let seen = std::fs::read(&self.path).ok().map(|b| board_hash(&b));
        self.footprint = self.library.load(&self.id.name)?;
        self.seen = seen;
        self.unsaved = false;
        self.offer = None;
        Ok(())
    }

    /// Keep the edited version: the content offered is not asked about again.
    pub fn keep(&mut self) {
        if let Some(offer) = self.offer.take() {
            self.seen = Some(offer.hash);
        }
    }

    /// Write the footprint to its file.
    pub fn save(&mut self) -> Result<(), LibError> {
        self.library.save(&self.id.name, &self.footprint)?;
        self.seen = std::fs::read(&self.path).ok().map(|b| board_hash(&b));
        self.unsaved = false;
        self.offer = None;
        Ok(())
    }
}
