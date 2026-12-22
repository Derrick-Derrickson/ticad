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
            VcsError::EmptyMessage => write!(f, "the commit message is empty"),
            VcsError::OperationInProgress => write!(f, "a merge, rebase or similar is unfinished; finish it with Git first"),
            VcsError::NoIdentity => write!(f, "set user.name and user.email in your Git configuration"),
            VcsError::Git(m) => write!(f, "git: {m}"),
        }
    }
}

impl std::error::Error for VcsError {}

pub type VcsResult<T> = Result<T, VcsError>;

/// One method per Git operation.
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
    fn status(&self) -> VcsResult<Vec<FileStatus>>;
    /// Stages the changes to the files at or under `paths`; returns how many files were staged.
    fn stage(&mut self, paths: &[&Path]) -> VcsResult<usize>;
    /// Returns the index entries at or under `paths` to HEAD, leaving the working tree alone;
    /// returns how many files were unstaged.
    fn unstage(&mut self, paths: &[&Path]) -> VcsResult<usize>;
    /// Commits the index on the current branch.
    fn commit(&mut self, message: &str) -> VcsResult<Committed>;
    /// Up to `limit` commits reachable from HEAD, newest first, children before parents.
    fn log(&self, limit: usize) -> VcsResult<Vec<CommitInfo>>;
    /// The content of the file `path` in the commit `revision`.
    fn read_blob(&self, revision: &str, path: &Path) -> VcsResult<Vec<u8>>;
}
