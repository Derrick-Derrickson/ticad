//! [`Vcs`] on libgit2. This is the only module that names `git2` types.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use git2::{ErrorCode, Index, IndexEntry, IndexTime, ObjectType, Repository, RepositoryState, Sort, Status, StatusOptions};

use crate::vcs::{Change, CommitInfo, Committed, FileStatus, Monitor, Vcs, VcsError, VcsResult};

/// Files ticad and KiCad keep beside a board for this machine only. They are ignored in ticad's
/// view of a repository without writing to it; files already tracked are not affected.
const LOCAL_FILES: &str = ".*.ticad-history/\n.*.ticad-journal\n.*.ticad-journal.tmp\n~*.lck\n";

/// `status` asks libgit2 about this many groups of paths, checking for cancel between them.
const STATUS_STEPS: usize = 20;

pub struct VcsRepo {
    repo: Repository,
    root: PathBuf,
}

fn git(e: git2::Error) -> VcsError {
    VcsError::Git(e.message().to_owned())
}

fn wrap(repo: Repository) -> VcsResult<VcsRepo> {
    let root = repo.workdir().ok_or_else(|| VcsError::Git("a bare repository has no working tree".into()))?;
    let root = root.components().collect();
    repo.add_ignore_rule(LOCAL_FILES).map_err(git)?;
    Ok(VcsRepo { repo, root })
}

fn staged_change(s: Status) -> Option<Change> {
    if s.is_conflicted() {
        Some(Change::Conflicted)
    } else if s.is_index_new() {
        Some(Change::New)
    } else if s.is_index_modified() {
        Some(Change::Modified)
    } else if s.is_index_deleted() {
        Some(Change::Deleted)
    } else if s.is_index_typechange() {
        Some(Change::TypeChanged)
    } else {
        None
    }
}

fn unstaged_change(s: Status) -> Option<Change> {
    if s.is_conflicted() {
        Some(Change::Conflicted)
    } else if s.is_wt_new() {
        Some(Change::New)
    } else if s.is_wt_modified() {
        Some(Change::Modified)
    } else if s.is_wt_deleted() {
        Some(Change::Deleted)
    } else if s.is_wt_typechange() {
        Some(Change::TypeChanged)
    } else {
        None
    }
}

/// Changes `index` in memory and writes it. After a failure the index is read again from disk:
/// the repository shares it, so a later call would otherwise see the half-made changes.
fn update_index<T>(index: &mut Index, change: impl FnOnce(&mut Index) -> VcsResult<T>) -> VcsResult<T> {
    let out = change(index).and_then(|done| index.write().map(|()| done).map_err(git));
    if out.is_err() {
        // The first error is the one to report.
        let _ = index.read(true);
    }
    out
}

fn check(monitor: &dyn Monitor) -> VcsResult<()> {
    if monitor.cancelled() { Err(VcsError::Cancelled) } else { Ok(()) }
}

/// Whether the file `path` is `under` itself or below the directory `under`; `""` is the root.
fn is_under(path: &str, under: &str) -> bool {
    under.is_empty() || path.strip_prefix(under).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl VcsRepo {
    /// `path` as Git writes it: relative to the root, with `/` separators.
    fn relative(&self, path: &Path) -> VcsResult<String> {
        let outside = || VcsError::OutsideRepository(path.to_path_buf());
        let inside = if path.is_absolute() {
            // The file may be deleted, and either side may go through a symbolic link.
            // A symbolic link is a file of its own to Git, so only its parent is resolved.
            let root = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
            let link = path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
            let real = match path.canonicalize() {
                Ok(whole) if !link || whole == root => Some(whole),
                // Resolve the nearest directory that exists, and keep the rest as written.
                _ => path.ancestors().skip(1).find_map(|dir| Some(dir.canonicalize().ok()?.join(path.strip_prefix(dir).ok()?))),
            };
            let real = real.unwrap_or_else(|| path.to_path_buf());
            real.strip_prefix(root).map_err(|_| outside())?.to_path_buf()
        } else {
            path.to_path_buf()
        };
        let mut parts = Vec::new();
        for c in inside.components() {
            match c {
                Component::Normal(p) => parts.push(p.to_str().ok_or_else(|| VcsError::Git("path is not UTF-8".into()))?),
                Component::CurDir => {}
                _ => return Err(outside()),
            }
        }
        Ok(parts.join("/"))
    }

    /// The changed files that `paths` select, by the side of the status `side` looks at. A path
    /// that selects nothing must at least name something Git tracks or a directory.
    fn selected(&self, paths: &[&Path], side: fn(&FileStatus) -> Option<Change>, monitor: &dyn Monitor) -> VcsResult<Vec<String>> {
        let status = self.status_with(monitor)?;
        let index = self.repo.index().map_err(git)?;
        let mut out = Vec::new();
        for path in paths {
            let under = self.relative(path)?;
            let before = out.len();
            out.extend(status.iter().filter(|f| side(f).is_some() && is_under(&f.path, &under)).map(|f| f.path.clone()));
            let known = || self.root.join(&under).is_dir() || index.get_path(Path::new(&under), 0).is_some() || status.iter().any(|f| f.path == under);
            if out.len() == before && !known() {
                return Err(VcsError::NoSuchPath(path.to_path_buf()));
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// Paths that together cover every file `status` can list: each file HEAD or the index
    /// tracks, and each other entry of the directories that hold them. An untracked directory
    /// or a submodule is one path.
    fn status_paths(&self, monitor: &dyn Monitor) -> VcsResult<Vec<Vec<u8>>> {
        let mut index = self.repo.index().map_err(git)?;
        index.read(false).map_err(git)?;
        let mut tracked: BTreeSet<Vec<u8>> = index.iter().map(|e| e.path).collect();
        // Not `Tree::walk`, which fails on a directory whose name is not UTF-8.
        let mut trees = Vec::new();
        if let Some(commit) = self.head_commit()? {
            trees.push((Vec::new(), commit.tree().map_err(git)?));
        }
        while let Some((dir, tree)) = trees.pop() {
            check(monitor)?;
            for entry in &tree {
                let path = [&dir[..], entry.name_bytes()].concat();
                if entry.kind() == Some(ObjectType::Tree) {
                    trees.push(([&path[..], b"/"].concat(), self.repo.find_tree(entry.id()).map_err(git)?));
                } else {
                    tracked.insert(path);
                }
            }
        }
        // The names tracked in each directory; `""` is the root.
        let mut dirs: BTreeMap<&[u8], BTreeSet<&[u8]>> = BTreeMap::new();
        for path in &tracked {
            let mut rest = path.as_slice();
            while let Some(slash) = rest.iter().rposition(|&b| b == b'/') {
                dirs.entry(&rest[..slash]).or_default().insert(&rest[slash + 1..]);
                rest = &rest[..slash];
            }
            dirs.entry(b"").or_default().insert(rest);
        }
        dirs.entry(b"").or_default();

        let mut out = Vec::new();
        let mut pending = vec![(Vec::new(), self.root.clone())];
        while let Some((dir, on_disk)) = pending.pop() {
            check(monitor)?;
            // Each name, with its name on disk if it is there.
            let mut names: BTreeMap<Vec<u8>, Option<OsString>> = dirs.get(dir.as_slice()).into_iter().flatten().map(|n| (n.to_vec(), None)).collect();
            // A directory that is gone, or has become a file or a link, has only its tracked names.
            if on_disk.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                let entries = std::fs::read_dir(&on_disk).map_err(|e| VcsError::Git(format!("{}: {e}", on_disk.display())))?;
                for entry in entries {
                    let name = entry.map_err(|e| VcsError::Git(e.to_string()))?.file_name();
                    if name != ".git" {
                        names.insert(name.as_encoded_bytes().to_vec(), Some(name));
                    }
                }
            }
            for (name, disk) in names {
                let path = if dir.is_empty() { name.clone() } else { [&dir[..], b"/", &name[..]].concat() };
                // A directory that is not on disk is not read, whatever path it is given.
                let child = disk.as_ref().map_or_else(|| on_disk.join(String::from_utf8_lossy(&name).as_ref()), |d| on_disk.join(d));
                // A file or link where a directory was is a path of its own, and covers what
                // was tracked under it.
                let replaced = disk.is_some() && !child.symlink_metadata().is_ok_and(|m| m.is_dir());
                if dirs.contains_key(path.as_slice()) && !tracked.contains(&path) && !replaced {
                    pending.push((path, child));
                } else {
                    out.push(path);
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// The tree of HEAD, or `None` before the first commit.
    fn head_commit(&self) -> VcsResult<Option<git2::Commit<'_>>> {
        match self.repo.head() {
            Ok(head) => head.peel_to_commit().map(Some).map_err(git),
            Err(e) if e.code() == ErrorCode::UnbornBranch => Ok(None),
            Err(e) => Err(git(e)),
        }
    }

    fn commit_warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.repo.config().and_then(|c| c.get_bool("commit.gpgsign")).unwrap_or(false) {
            out.push("commit.gpgsign is set, but ticad does not sign commits: this commit is unsigned".to_owned());
        }
        // `core.hooksPath` is relative to the working tree; linked worktrees share one `hooks`.
        let configured = self.repo.config().and_then(|c| c.get_path("core.hooksPath"));
        let hooks = configured.map_or_else(|_| self.repo.commondir().join("hooks"), |p| self.root.join(p));
        if ["pre-commit", "commit-msg", "prepare-commit-msg", "post-commit"].iter().any(|h| hooks.join(h).is_file()) {
            out.push("ticad does not run Git hooks".to_owned());
        }
        out
    }
}

impl Vcs for VcsRepo {
    fn open(path: &Path) -> VcsResult<VcsRepo> {
        match Repository::discover(path) {
            Ok(repo) => wrap(repo),
            Err(e) if e.code() == ErrorCode::NotFound => Err(VcsError::NotARepository(path.to_path_buf())),
            Err(e) => Err(git(e)),
        }
    }

    fn init(dir: &Path) -> VcsResult<VcsRepo> {
        if Repository::open(dir).is_ok() {
            return Err(VcsError::AlreadyARepository(dir.to_path_buf()));
        }
        wrap(Repository::init(dir).map_err(git)?)
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn status_with(&self, monitor: &dyn Monitor) -> VcsResult<Vec<FileStatus>> {
        let paths = self.status_paths(monitor)?;
        let mut out = Vec::new();
        let mut done = 0;
        // No paths means nothing to list; libgit2 would take an empty list for everything.
        for group in paths.chunks(paths.len().div_ceil(STATUS_STEPS).max(1)) {
            check(monitor)?;
            monitor.progress(done, paths.len());
            let mut options = StatusOptions::new();
            options.include_untracked(true).recurse_untracked_dirs(true).include_ignored(false).disable_pathspec_match(true);
            for path in group {
                options.pathspec(path.as_slice()).map_err(git)?;
            }
            let statuses = self.repo.statuses(Some(&mut options)).map_err(git)?;
            out.extend(statuses.iter().map(|e| {
                let path = String::from_utf8_lossy(e.path_bytes()).into_owned();
                FileStatus { path, staged: staged_change(e.status()), unstaged: unstaged_change(e.status()) }
            }));
            done += group.len();
            monitor.progress(done, paths.len());
        }
        check(monitor)?;
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out.dedup();
        Ok(out)
    }

    fn stage_with(&mut self, paths: &[&Path], monitor: &dyn Monitor) -> VcsResult<usize> {
        let files = self.selected(paths, |f| f.unstaged, monitor)?;
        let mut index = self.repo.index().map_err(git)?;
        index.read(false).map_err(git)?;
        update_index(&mut index, |index| {
            let mut staged = 0;
            for (done, file) in files.iter().enumerate() {
                check(monitor)?;
                monitor.progress(done, files.len());
                let path = Path::new(file);
                // A repository inside this one that is not a submodule is left out.
                if file.ends_with('/') {
                    continue;
                }
                match self.root.join(path).symlink_metadata() {
                    Ok(m) if m.is_dir() => match self.repo.find_submodule(file) {
                        // The submodule shares `index`, which is written once below.
                        Ok(mut sub) => sub.add_to_index(false).map_err(git)?,
                        // A tracked file that has become a directory.
                        Err(_) => index.remove_path(path).map_err(git)?,
                    },
                    Ok(_) => index.add_path(path).map_err(git)?,
                    Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                        // A name that is not UTF-8 was altered by `status`, and is not really absent.
                        if file.contains(char::REPLACEMENT_CHARACTER) {
                            return Err(VcsError::Git(format!("cannot stage {file}: its name is not UTF-8")));
                        }
                        index.remove_path(path).map_err(git)?;
                    }
                    Err(e) => return Err(VcsError::Git(format!("{file}: {e}"))),
                }
                staged += 1;
            }
            Ok(staged)
        })
    }

    fn unstage_with(&mut self, paths: &[&Path], monitor: &dyn Monitor) -> VcsResult<usize> {
        let files = self.selected(paths, |f| f.staged, monitor)?;
        let tree = self.head_commit()?.map(|c| c.tree()).transpose().map_err(git)?;
        let mut index = self.repo.index().map_err(git)?;
        index.read(false).map_err(git)?;
        update_index(&mut index, |index| {
            for (done, file) in files.iter().enumerate() {
                check(monitor)?;
                monitor.progress(done, files.len());
                let path = Path::new(file);
                index.remove_path(path).map_err(git)?;
                // HEAD may have a directory where the index has a file; its files are listed apart.
                let entry = tree.as_ref().and_then(|t| t.get_path(path).ok()).filter(|e| e.kind() != Some(ObjectType::Tree));
                let Some(entry) = entry else { continue };
                let zero = IndexTime::new(0, 0);
                index
                    .add(&IndexEntry {
                        ctime: zero,
                        mtime: zero,
                        dev: 0,
                        ino: 0,
                        mode: entry.filemode() as u32,
                        uid: 0,
                        gid: 0,
                        file_size: 0,
                        id: entry.id(),
                        flags: 0,
                        flags_extended: 0,
                        path: file.clone().into_bytes(),
                    })
                    .map_err(git)?;
            }
            Ok(files.len())
        })
    }

    fn commit(&mut self, message: &str) -> VcsResult<Committed> {
        let message = git2::message_prettify(message, None).map_err(git)?;
        if message.trim().is_empty() {
            return Err(VcsError::EmptyMessage);
        }
        if self.repo.state() != RepositoryState::Clean {
            return Err(VcsError::OperationInProgress);
        }
        let mut index = self.repo.index().map_err(git)?;
        index.read(false).map_err(git)?;
        let tree_id = index.write_tree().map_err(git)?;
        let parent = self.head_commit()?;
        let unchanged = match &parent {
            Some(p) => p.tree_id() == tree_id,
            None => index.is_empty(),
        };
        if unchanged {
            return Err(VcsError::NothingStaged);
        }
        let signature = self.repo.signature().map_err(|_| VcsError::NoIdentity)?;
        let tree = self.repo.find_tree(tree_id).map_err(git)?;
        let parents: Vec<&git2::Commit<'_>> = parent.iter().collect();
        let id = self.repo.commit(Some("HEAD"), &signature, &signature, &message, &tree, &parents).map_err(git)?;
        Ok(Committed { id: id.to_string(), warnings: self.commit_warnings() })
    }

    fn log_with(&self, limit: usize, monitor: &dyn Monitor) -> VcsResult<Vec<CommitInfo>> {
        if self.head_commit()?.is_none() {
            return Ok(Vec::new());
        }
        let mut walk = self.repo.revwalk().map_err(git)?;
        walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME).map_err(git)?;
        walk.push_head().map_err(git)?;
        // Sorting visits the whole history before the first commit comes out. libgit2 asks this
        // about each commit on the way; hiding them all is how a cancel ends the walk.
        let mut hide = |_| monitor.cancelled();
        let walk = walk.with_hide_callback(&mut hide).map_err(git)?;
        let commits = walk
            .take(limit)
            .map(|id| {
                let commit = self.repo.find_commit(id.map_err(git)?).map_err(git)?;
                let author = commit.author();
                Ok(CommitInfo {
                    id: commit.id().to_string(),
                    author: String::from_utf8_lossy(author.name_bytes()).into_owned(),
                    email: String::from_utf8_lossy(author.email_bytes()).into_owned(),
                    time: commit.time().seconds(),
                    offset_minutes: commit.time().offset_minutes(),
                    summary: commit.summary_bytes().map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_default(),
                })
            })
            .collect::<VcsResult<Vec<_>>>()?;
        check(monitor)?;
        Ok(commits)
    }

    fn is_ignored(&self, path: &Path) -> VcsResult<bool> {
        let file = self.relative(path)?;
        let tracked = self.repo.index().map_err(git)?.get_path(Path::new(&file), 0).is_some();
        Ok(!tracked && self.repo.is_path_ignored(&file).map_err(git)?)
    }

    fn state_files(&self) -> Vec<PathBuf> {
        // A linked worktree has its own index and HEAD, and shares the rest.
        let (own, common) = (self.repo.path(), self.repo.commondir());
        let shared = ["config", "info/exclude", "packed-refs", "refs"].map(|f| common.join(f));
        [own.join("index"), own.join("HEAD")].into_iter().chain(shared).collect()
    }

    fn read_blob(&self, revision: &str, path: &Path) -> VcsResult<Vec<u8>> {
        let file = self.relative(path)?;
        let commit = self.repo.revparse_single(revision).and_then(|o| o.peel_to_commit()).map_err(git)?;
        let entry = commit.tree().and_then(|t| t.get_path(Path::new(&file))).map_err(git)?;
        let blob = self.repo.find_blob(entry.id()).map_err(git)?;
        Ok(blob.content().to_vec())
    }
}
