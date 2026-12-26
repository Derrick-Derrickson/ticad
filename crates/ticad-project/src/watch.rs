//! Background file-watching service thread emitting [`FileChanged`] events (ARCH_IO_006, REQ_UI_213).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use crate::board_hash;

/// Default interval between background metadata checks on the watcher service thread.
pub const DEFAULT_WATCH_INTERVAL: Duration = Duration::from_millis(250);

/// Category of a watched project file (ARCH_IO_006).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WatchedKind {
    Board,
    Rules,
    Library,
}

/// Event emitted by [`FileWatcher`] when a watched file changes on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChanged {
    pub path: PathBuf,
    pub kind: WatchedKind,
    pub hash: Option<[u8; 32]>,
}

/// A path and category to monitor with [`FileWatcher`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchTarget {
    pub path: PathBuf,
    pub kind: WatchedKind,
}

impl WatchTarget {
    pub fn new(path: impl Into<PathBuf>, kind: WatchedKind) -> Self {
        Self {
            path: path.into(),
            kind,
        }
    }
}

/// A directory, or a single file, whose member files are watched with [`FileWatcher::set_dirs`].
///
/// Unlike a [`WatchTarget`], files that appear and disappear are reported: a [`FileChanged`] for
/// a removed file has no hash. A path that does not exist has no files until it is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirTarget {
    pub path: PathBuf,
    /// Only files of a directory with this extension are watched; all but hidden files if `None`.
    pub extension: Option<String>,
    pub kind: WatchedKind,
}

/// Build the standard watch targets for an open board file (the board plus `.kicad_pro` and `.kicad_dru`).
pub fn board_watch_targets(board_path: Option<&Path>) -> Vec<WatchTarget> {
    let Some(path) = board_path else {
        return Vec::new();
    };
    vec![
        WatchTarget::new(path, WatchedKind::Board),
        WatchTarget::new(path.with_extension("kicad_pro"), WatchedKind::Rules),
        WatchTarget::new(path.with_extension("kicad_dru"), WatchedKind::Rules),
    ]
}

enum WatchCmd {
    SetTargets(Vec<WatchTarget>),
    SetDirs(Vec<DirTarget>),
    Sync(Sender<()>),
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    modified: SystemTime,
    len: u64,
    hash: [u8; 32],
}

/// Handle to the background file-watching service thread.
///
/// Stopping or dropping the handle signals the service thread to exit immediately.
pub struct FileWatcher {
    cmd_tx: Sender<WatchCmd>,
    thread: Option<JoinHandle<()>>,
}

impl FileWatcher {
    /// Start watching `targets` on a background service thread with [`DEFAULT_WATCH_INTERVAL`].
    pub fn start(
        targets: Vec<WatchTarget>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> (Self, Receiver<FileChanged>) {
        Self::start_with_interval(targets, DEFAULT_WATCH_INTERVAL, wake)
    }

    /// Start watching `targets` on a background service thread with a custom poll interval.
    pub fn start_with_interval(
        targets: Vec<WatchTarget>,
        interval: Duration,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> (Self, Receiver<FileChanged>) {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("ticad-file-watch".into())
            .spawn(move || watch_loop(targets, interval, cmd_rx, evt_tx, wake))
            .expect("spawn ticad-file-watch thread");
        (
            Self {
                cmd_tx,
                thread: Some(thread),
            },
            evt_rx,
        )
    }

    /// Replace the set of watched files on the service thread.
    pub fn set_targets(&self, targets: Vec<WatchTarget>) {
        let _ = self.cmd_tx.send(WatchCmd::SetTargets(targets));
    }

    /// [`FileWatcher::set_targets`], returning once the new files are stamped, so that every
    /// later change to them is reported.
    pub(crate) fn set_targets_and_wait(&self, targets: Vec<WatchTarget>) {
        self.set_targets(targets);
        let (tx, rx) = mpsc::channel();
        if self.cmd_tx.send(WatchCmd::Sync(tx)).is_ok() {
            let _ = rx.recv();
        }
    }

    /// Replace the set of watched directories. The files a new directory already holds are its
    /// baseline and are not reported.
    pub fn set_dirs(&self, dirs: Vec<DirTarget>) {
        let _ = self.cmd_tx.send(WatchCmd::SetDirs(dirs));
    }

    /// Wait until the service thread has taken the baseline of everything set before this call.
    /// Returns false if it has not within `timeout`. Not for the UI thread.
    pub fn sync(&self, timeout: Duration) -> bool {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(WatchCmd::Sync(tx)).is_ok() && rx.recv_timeout(timeout).is_ok()
    }

    /// Update watched targets for an open board path (and its adjacent rules files).
    pub fn set_board_path(&self, board_path: Option<&Path>) {
        self.set_targets(board_watch_targets(board_path));
    }
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WatchCmd::Stop);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// The bytes that are hashed: a file's contents, or the names in a folder, so that a watched
/// folder reports files being added, removed and renamed.
fn read_contents(path: &Path, is_dir: bool) -> Option<Vec<u8>> {
    if !is_dir {
        return std::fs::read(path).ok();
    }
    let mut names: Vec<_> = std::fs::read_dir(path).ok()?.flatten().map(|e| e.file_name()).collect();
    names.sort();
    Some(names.iter().flat_map(|n| n.as_encoded_bytes().iter().copied().chain([0])).collect())
}

fn read_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let len = meta.len();
    let bytes = read_contents(path, meta.is_dir())?;
    let hash = board_hash(&bytes);
    Some(FileStamp {
        modified,
        len,
        hash,
    })
}

fn init_stamps(targets: &[WatchTarget]) -> HashMap<PathBuf, Option<FileStamp>> {
    targets
        .iter()
        .map(|t| (t.path.clone(), read_stamp(&t.path)))
        .collect()
}

/// The stamps of the files of a watched directory, in path order.
type DirStamps = BTreeMap<PathBuf, FileStamp>;

/// The files of `target` now. A file unchanged in time and size since `prev` is not read; one that
/// cannot be read keeps its previous stamp. `None` when the directory cannot be listed, which says
/// nothing about its files.
fn scan_dir(target: &DirTarget, prev: &DirStamps) -> Option<DirStamps> {
    let mut paths = Vec::new();
    if target.path.is_file() {
        paths.push(target.path.clone());
    } else {
        match std::fs::read_dir(&target.path) {
            Ok(entries) => {
                for entry in entries {
                    let path = entry.ok()?.path();
                    let wanted = match &target.extension {
                        Some(x) => path.extension().is_some_and(|e| e == x.as_str()),
                        None => !path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')),
                    };
                    if wanted {
                        paths.push(path);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    let mut out = DirStamps::new();
    for path in paths {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let old = prev.get(&path).copied();
        let unchanged = old.is_some_and(|p| meta.modified().is_ok_and(|m| m == p.modified) && meta.len() == p.len);
        let stamp = if unchanged { old } else { read_stamp(&path).or(old) };
        if let Some(stamp) = stamp {
            out.insert(path, stamp);
        }
    }
    Some(out)
}

/// What differs between two scans of a directory: added and changed files with their hash,
/// removed files without one.
fn dir_events(kind: WatchedKind, old: &DirStamps, new: &DirStamps) -> Vec<FileChanged> {
    let changed = new
        .iter()
        .filter(|(path, s)| old.get(*path).is_none_or(|p| p.hash != s.hash || p.modified != s.modified))
        .map(|(path, s)| FileChanged { path: path.clone(), kind, hash: Some(s.hash) });
    let removed = old
        .keys()
        .filter(|path| !new.contains_key(*path))
        .map(|path| FileChanged { path: path.clone(), kind, hash: None });
    changed.chain(removed).collect()
}

fn watch_loop(
    mut targets: Vec<WatchTarget>,
    interval: Duration,
    cmd_rx: Receiver<WatchCmd>,
    evt_tx: Sender<FileChanged>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    let mut stamps = init_stamps(&targets);
    let mut dirs: Vec<(DirTarget, DirStamps)> = Vec::new();
    loop {
        match cmd_rx.recv_timeout(interval) {
            Ok(WatchCmd::SetTargets(next)) => {
                let mut next_stamps = HashMap::with_capacity(next.len());
                for t in &next {
                    if let Some(existing) = stamps.remove(&t.path) {
                        next_stamps.insert(t.path.clone(), existing);
                    } else {
                        next_stamps.insert(t.path.clone(), read_stamp(&t.path));
                    }
                }
                targets = next;
                stamps = next_stamps;
                continue;
            }
            Ok(WatchCmd::SetDirs(next)) => {
                dirs = next
                    .into_iter()
                    .map(|t| {
                        let known = dirs.iter().position(|(d, _)| *d == t);
                        let stamps = match known {
                            Some(i) => dirs.swap_remove(i).1,
                            None => scan_dir(&t, &DirStamps::new()).unwrap_or_default(),
                        };
                        (t, stamps)
                    })
                    .collect();
                continue;
            }
            Ok(WatchCmd::Sync(reply)) => {
                let _ = reply.send(());
                continue;
            }
            Ok(WatchCmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        let mut emitted = false;
        for target in &targets {
            let Ok(meta) = std::fs::metadata(&target.path) else {
                continue;
            };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let len = meta.len();
            let prev = stamps.get(&target.path).copied().flatten();
            let meta_changed = prev.is_none_or(|p| p.modified != modified || p.len != len);
            if !meta_changed {
                continue;
            }
            let Some(bytes) = read_contents(&target.path, meta.is_dir()) else {
                continue;
            };
            let hash = board_hash(&bytes);
            let stamp = FileStamp {
                modified,
                len,
                hash,
            };
            let should_emit = prev.is_none_or(|p| p.hash != hash || p.modified != modified);
            stamps.insert(target.path.clone(), Some(stamp));
            if should_emit {
                if evt_tx
                    .send(FileChanged {
                        path: target.path.clone(),
                        kind: target.kind,
                        hash: Some(hash),
                    })
                    .is_err()
                {
                    return;
                }
                emitted = true;
            }
        }
        for (target, stamps) in &mut dirs {
            let Some(next) = scan_dir(target, stamps) else {
                continue;
            };
            for event in dir_events(target.kind, stamps, &next) {
                if evt_tx.send(event).is_err() {
                    return;
                }
                emitted = true;
            }
            *stamps = next;
        }
        if emitted {
            wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ticad-watch-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn watcher_emits_file_changed_for_board_rules_and_library() {
        let dir = temp_dir("events");
        let board = dir.join("demo.kicad_pcb");
        let pro = dir.join("demo.kicad_pro");
        let lib = dir.join("parts.kicad_mod");
        std::fs::write(&board, "(kicad_pcb)").unwrap();
        std::fs::write(&pro, "{}").unwrap();
        std::fs::write(&lib, "(footprint)").unwrap();

        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_cb = wakes.clone();
        let mut targets = board_watch_targets(Some(&board));
        targets.push(WatchTarget::new(&lib, WatchedKind::Library));

        let (_watcher, rx) = FileWatcher::start_with_interval(
            targets,
            Duration::from_millis(25),
            Arc::new(move || {
                wakes_cb.fetch_add(1, Ordering::Relaxed);
            }),
        );

        std::thread::sleep(Duration::from_millis(40));
        std::fs::write(&board, "(kicad_pcb\n  (version 2024))\n").unwrap();
        std::fs::write(&pro, "{\"net_settings\": {}}").unwrap();
        std::fs::write(&lib, "(footprint \"R\")").unwrap();

        let mut got = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while got.len() < 3 && std::time::Instant::now() < deadline {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100)) {
                got.push(ev);
            }
        }

        assert!(
            got.iter().any(|e| e.kind == WatchedKind::Board && e.path == board && e.hash.is_some()),
            "expected Board FileChanged event, got {got:?}"
        );
        assert!(
            got.iter().any(|e| e.kind == WatchedKind::Rules && e.path == pro),
            "expected Rules FileChanged event, got {got:?}"
        );
        assert!(
            got.iter().any(|e| e.kind == WatchedKind::Library && e.path == lib),
            "expected Library FileChanged event, got {got:?}"
        );
        // The service thread wakes after sending (so the woken reader finds the events), so the
        // last event can arrive here before the callback has run.
        while wakes.load(Ordering::Relaxed) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(wakes.load(Ordering::Relaxed) >= 1, "wake callback should fire");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
