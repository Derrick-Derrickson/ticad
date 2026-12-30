//! Git from inside ticad (ARCH_IO_007, REQ_UI_240): the operations as a trait, in ticad's own
//! types, so the implementation behind it can be replaced. Repositories are ordinary Git
//! repositories; the author identity comes from the user's Git configuration and ticad stores no
//! credentials. No `git` executable is needed.
//!
//! Relative paths are relative to the repository root, whatever the current directory.

use std::fmt;
use std::path::{Path, PathBuf};

/// How a file differs between two of HEAD, the index and the working tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    New,
    Modified,
    Deleted,
    TypeChanged,
    Conflicted,
}

/// The status of one file that is not unchanged. Ignored files are not listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStatus {
    /// Relative to the repository root, with `/` separators.
    pub path: String,
    /// The index against HEAD.
    pub staged: Option<Change>,
    /// The working tree against the index; `New` is an untracked file.
    pub unstaged: Option<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
    /// The full hexadecimal object ID.
    pub id: String,
    pub author: String,
    pub email: String,
    /// Commit time in seconds since the Unix epoch.
    pub time: i64,
    /// The committer's offset from UTC in minutes.
    pub offset_minutes: i32,
    /// The first line of the message.
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    pub id: String,
    /// Settings of the repository that this commit did not honour.
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum VcsError {
    NotARepository(PathBuf),
    AlreadyARepository(PathBuf),
    OutsideRepository(PathBuf),
    NoSuchPath(PathBuf),
    NothingStaged,
    EmptyMessage,
    /// The [`Monitor`] asked a long operation to stop.
    Cancelled,
    /// A merge, rebase or similar is unfinished.
    OperationInProgress,
    NoIdentity,
    /// An error of the implementation, in its own words.
    Git(String),
}

impl fmt::Display for VcsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VcsError::NotARepository(p) => write!(f, "{} is not in a Git repository (git.init creates one)", p.display()),
            VcsError::AlreadyARepository(p) => write!(f, "{} is already a Git repository", p.display()),
            VcsError::OutsideRepository(p) => write!(f, "{} is outside the repository", p.display()),
            VcsError::NoSuchPath(p) => write!(f, "no file to stage or unstage at {} (missing or ignored)", p.display()),
            VcsError::NothingStaged => write!(f, "nothing is staged"),
            VcsError::Cancelled => write!(f, "cancelled"),
            VcsError::EmptyMessage => write!(f, "the commit message is empty"),
            VcsError::OperationInProgress => write!(f, "a merge, rebase or similar is unfinished; finish it with Git first"),
            VcsError::NoIdentity => write!(f, "set user.name and user.email in your Git configuration"),
            VcsError::Git(m) => write!(f, "git: {m}"),
        }
    }
}

impl std::error::Error for VcsError {}

pub type VcsResult<T> = Result<T, VcsError>;

/// Watches a long operation: it hears how far the walk has come and can stop it.
pub trait Monitor {
    /// True once the operation should stop with [`VcsError::Cancelled`].
    fn cancelled(&self) -> bool;
    /// `done` of `total` steps are finished. An operation with several walks restarts the count.
    fn progress(&self, done: usize, total: usize);
}

/// The [`Monitor`] of an operation nothing watches.
pub struct Unwatched;

impl Monitor for Unwatched {
    fn cancelled(&self) -> bool {
        false
    }

    fn progress(&self, _done: usize, _total: usize) {}
}

/// One method per Git operation. The ones that walk the tree or the history take a [`Monitor`]
/// in their `_with` form.
pub trait Vcs {
    /// Opens the repository that holds `path`, searching its parent directories.
    fn open(path: &Path) -> VcsResult<Self>
    where
        Self: Sized;
    /// Creates a repository at `dir`.
    fn init(dir: &Path) -> VcsResult<Self>
    where
        Self: Sized;
    /// The root of the working tree.
    fn root(&self) -> &Path;
    /// Every file that differs from HEAD or is untracked, sorted by path.
    fn status(&self) -> VcsResult<Vec<FileStatus>> {
        self.status_with(&Unwatched)
    }
    /// [`Vcs::status`], watched.
    fn status_with(&self, monitor: &dyn Monitor) -> VcsResult<Vec<FileStatus>>;
    /// Stages the changes to the files at or under `paths`; returns how many files were staged.
    fn stage(&mut self, paths: &[&Path]) -> VcsResult<usize> {
        self.stage_with(paths, &Unwatched)
    }
    /// [`Vcs::stage`], watched. A cancelled call leaves the index as it was.
    fn stage_with(&mut self, paths: &[&Path], monitor: &dyn Monitor) -> VcsResult<usize>;
    /// Returns the index entries at or under `paths` to HEAD, leaving the working tree alone;
    /// returns how many files were unstaged.
    fn unstage(&mut self, paths: &[&Path]) -> VcsResult<usize> {
        self.unstage_with(paths, &Unwatched)
    }
    /// [`Vcs::unstage`], watched. A cancelled call leaves the index as it was.
    fn unstage_with(&mut self, paths: &[&Path], monitor: &dyn Monitor) -> VcsResult<usize>;
    /// Commits the index on the current branch.
    fn commit(&mut self, message: &str) -> VcsResult<Committed>;
    /// Up to `limit` commits reachable from HEAD, newest first, children before parents.
    fn log(&self, limit: usize) -> VcsResult<Vec<CommitInfo>> {
        self.log_with(limit, &Unwatched)
    }
    /// [`Vcs::log`], watched. The length of the history is not known in advance, so it reports
    /// no progress.
    fn log_with(&self, limit: usize, monitor: &dyn Monitor) -> VcsResult<Vec<CommitInfo>>;
    /// Whether the file `path` is untracked and matched by an ignore rule, so that `status`
    /// leaves it out.
    fn is_ignored(&self, path: &Path) -> VcsResult<bool>;
    /// The files and folders of the repository's own state: a change to what `status` says that
    /// is not a change to the working tree changes one of them.
    fn state_files(&self) -> Vec<PathBuf>;
    /// The content of the file `path` in the commit `revision`.
    fn read_blob(&self, revision: &str, path: &Path) -> VcsResult<Vec<u8>>;
}
