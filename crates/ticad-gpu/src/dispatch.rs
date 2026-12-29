//! Stage dispatch table `{stage, size class} -> Cpu | Gpu` (ARCH_REND_006).
//!
//! Picks CPU or GPU based on calibrated table entries and the `gpu.compute` preference
//! (`auto`, `on`, `off`), falls back to [`Stage::run_cpu`] when no compute device is present or
//! when a GPU call fails, and records execution counts.

use crate::pool::GpuPool;
use crate::stage::{Candidates, SizeClass, Stage, StageError, StageId};
use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Execution target for a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Path {
    Cpu,
    Gpu,
}

/// User preference for `gpu.compute` (`auto`, `on`, `off`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ComputeMode {
    #[default]
    Auto,
    On,
    Off,
}

impl ComputeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ComputeMode::Auto => "auto",
            ComputeMode::On => "on",
            ComputeMode::Off => "off",
        }
    }
}

impl FromStr for ComputeMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(ComputeMode::Auto),
            "on" => Ok(ComputeMode::On),
            "off" => Ok(ComputeMode::Off),
            other => Err(format!("invalid gpu.compute mode '{other}'; expected auto, on, or off")),
        }
    }
}

/// Counters of which path actually ran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DispatchStats {
    pub cpu_runs: u64,
    pub gpu_runs: u64,
    pub gpu_fallbacks: u64,
    /// Stage runs repeated on another compute device after one was lost.
    pub gpu_reruns: u64,
}

/// Outcome of [`Dispatch::run`], carrying the unconfirmed [`Candidates`], which path ran, and
/// any GPU error that triggered a mid-run CPU fallback.
#[derive(Debug)]
pub struct DispatchOutput<C> {
    pub candidates: Candidates<C>,
    pub path: Path,
    pub fallback: Option<StageError>,
}

impl<C> DispatchOutput<C> {
    /// Confirm the candidate set on the CPU using exact geometry or logic.
    pub fn confirm<R>(self, confirm_fn: impl FnOnce(Vec<C>) -> R) -> R {
        self.candidates.confirm(confirm_fn)
    }
}

/// Dispatch table `{stage, size class} -> Cpu | Gpu` with CPU fallback and execution counters.
pub struct Dispatch {
    pool: Option<Arc<GpuPool>>,
    mode: ComputeMode,
    table: BTreeMap<(StageId, SizeClass), Path>,
    cpu_runs: AtomicU64,
    gpu_runs: AtomicU64,
    gpu_fallbacks: AtomicU64,
    gpu_reruns: AtomicU64,
}

impl Dispatch {
    pub fn new(pool: Option<Arc<GpuPool>>) -> Self {
        Self {
            pool,
            mode: ComputeMode::Auto,
            table: BTreeMap::new(),
            cpu_runs: AtomicU64::new(0),
            gpu_runs: AtomicU64::new(0),
            gpu_fallbacks: AtomicU64::new(0),
            gpu_reruns: AtomicU64::new(0),
        }
    }

    pub fn pool(&self) -> Option<&Arc<GpuPool>> {
        self.pool.as_ref()
    }

    pub fn set_mode(&mut self, mode: ComputeMode) {
        self.mode = mode;
    }

    pub fn mode(&self) -> ComputeMode {
        self.mode
    }

    /// Record the calibrated path for `(stage, size)`.
    pub fn set(&mut self, stage: StageId, size: SizeClass, path: Path) {
        self.table.insert((stage, size), path);
    }

    /// Effective path for `(stage, size)` taking `gpu.compute` mode into account.
    pub fn get(&self, stage: &StageId, size: SizeClass) -> Path {
        match self.mode {
            ComputeMode::Off => Path::Cpu,
            ComputeMode::On => Path::Gpu,
            ComputeMode::Auto => self
                .table
                .get(&(stage.clone(), size))
                .copied()
                .unwrap_or(match size {
                    SizeClass::Small => Path::Cpu,
                    SizeClass::Medium | SizeClass::Large => Path::Gpu,
                }),
        }
    }

    pub fn stats(&self) -> DispatchStats {
        DispatchStats {
            cpu_runs: self.cpu_runs.load(Ordering::Relaxed),
            gpu_runs: self.gpu_runs.load(Ordering::Relaxed),
            gpu_fallbacks: self.gpu_fallbacks.load(Ordering::Relaxed),
            gpu_reruns: self.gpu_reruns.load(Ordering::Relaxed),
        }
    }

    /// Run `stage` on `input` using the selected path, falling back to `run_cpu` when no GPU
    /// compute device is available or when `run_gpu` fails. A GPU stage runs on the least-loaded
    /// compute device. When that device was lost, it leaves the pool and the stage runs again on
    /// the next least-loaded one, so queued work is re-run elsewhere; only when no compute device
    /// is left, or a pass fails on a live device, does the CPU run it.
    pub fn run<S: Stage>(&self, stage: &S, input: &S::Input) -> DispatchOutput<S::Candidate> {
        let size = stage.size_class(input);
        let desired = self.get(&stage.id(), size);
        if desired == Path::Gpu
            && let Some(pool) = self.pool.as_ref()
        {
            let mut last_err = None;
            while let Some(device) = pool.least_loaded() {
                match stage.run_gpu(device, input) {
                    Ok(candidates) => {
                        self.gpu_runs.fetch_add(1, Ordering::Relaxed);
                        return DispatchOutput { candidates, path: Path::Gpu, fallback: None };
                    }
                    Err(err) => {
                        // The loss itself is recorded by the device's lost callback (or by the stage
                        // through `mark_lost`); an error alone does not take a device out of the pool.
                        if device.is_lost() {
                            self.gpu_reruns.fetch_add(1, Ordering::Relaxed);
                            last_err = Some(err);
                            continue;
                        }
                        self.gpu_fallbacks.fetch_add(1, Ordering::Relaxed);
                        self.cpu_runs.fetch_add(1, Ordering::Relaxed);
                        let candidates = stage.run_cpu(input);
                        return DispatchOutput { candidates, path: Path::Cpu, fallback: Some(err) };
                    }
                }
            }
            if let Some(err) = last_err {
                self.gpu_fallbacks.fetch_add(1, Ordering::Relaxed);
                self.cpu_runs.fetch_add(1, Ordering::Relaxed);
                let candidates = stage.run_cpu(input);
                return DispatchOutput { candidates, path: Path::Cpu, fallback: Some(err) };
            }
        }
        self.cpu_runs.fetch_add(1, Ordering::Relaxed);
        let candidates = stage.run_cpu(input);
        DispatchOutput { candidates, path: Path::Cpu, fallback: None }
    }
}
