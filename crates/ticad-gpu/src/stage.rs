//! Offloadable compute stage trait and candidate-set wrapper (ARCH_REND_006).
//!
//! A GPU stage only ever produces *candidates*; the caller confirms every candidate on the CPU
//! using exact integer geometry via [`Candidates::confirm`].

use crate::queue::{ComputeQueue, PassError};
use std::borrow::Cow;
use std::fmt;

/// Stable identifier for a compute stage in the [`Dispatch`](crate::dispatch::Dispatch) table.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StageId(pub Cow<'static, str>);

impl StageId {
    pub const fn new(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Board / workload size class used by the dispatch table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SizeClass {
    Small,
    Medium,
    Large,
}

impl SizeClass {
    /// Classify a workload by item count. Below ~1,000 items, GPU upload and read-back typically
    /// cost more than the CPU worker pool saves (ARCH_REND_006).
    pub fn from_item_count(count: usize) -> Self {
        if count < 1_000 {
            SizeClass::Small
        } else if count < 20_000 {
            SizeClass::Medium
        } else {
            SizeClass::Large
        }
    }
}

/// Errors returned by a GPU stage execution; callers fall back to [`Stage::run_cpu`] and report
/// the reason rather than panicking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageError {
    NoDevice,
    DeviceLost(String),
    PassFailed(String),
}

impl fmt::Display for StageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StageError::NoDevice => f.write_str("no GPU compute device available"),
            StageError::DeviceLost(msg) => write!(f, "GPU device lost: {msg}"),
            StageError::PassFailed(msg) => write!(f, "GPU compute pass failed: {msg}"),
        }
    }
}

impl std::error::Error for StageError {}

impl From<PassError> for StageError {
    fn from(err: PassError) -> Self {
        StageError::PassFailed(err.0)
    }
}

/// Candidate set returned by a [`Stage`].
///
/// The inner `Vec<C>` is private so a GPU stage cannot return a final result directly; callers
/// must confirm candidates on the CPU via [`Candidates::confirm`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidates<C>(Vec<C>);

impl<C> Candidates<C> {
    pub fn new(items: Vec<C>) -> Self {
        Self(items)
    }

    pub fn empty() -> Self {
        Self(Vec::new())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn as_slice(&self) -> &[C] {
        &self.0
    }

    /// Confirm the candidate set on the CPU using exact geometry or logic.
    pub fn confirm<R>(self, confirm_fn: impl FnOnce(Vec<C>) -> R) -> R {
        confirm_fn(self.0)
    }
}

/// An offloadable data-parallel stage with CPU and GPU candidate-producing implementations.
pub trait Stage {
    /// Stable stage identifier for the dispatch table.
    fn id(&self) -> StageId;

    /// Input passed to both CPU and GPU paths.
    type Input;

    /// Candidate item type. Both [`run_cpu`](Self::run_cpu) and [`run_gpu`](Self::run_gpu) produce
    /// [`Candidates<Self::Candidate>`], never a final result.
    type Candidate;

    /// Size class of `input` used by the dispatch table.
    fn size_class(&self, input: &Self::Input) -> SizeClass;

    /// CPU baseline / fallback implementation returning candidates.
    fn run_cpu(&self, input: &Self::Input) -> Candidates<Self::Candidate>;

    /// GPU implementation returning candidates, or a [`StageError`] on failure or device loss.
    fn run_gpu(&self, device: &ComputeQueue, input: &Self::Input) -> Result<Candidates<Self::Candidate>, StageError>;
}
