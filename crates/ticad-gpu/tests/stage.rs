//! Infrastructure tests for `Stage`, `Dispatch`, and `GpuPool` (T3.004, ARCH_REND_006, ARCH_REND_001).

use std::sync::Arc;
use ticad_gpu::device::{self, DeviceKind};
use ticad_gpu::dispatch::{ComputeMode, Dispatch, Path};
use ticad_gpu::pool::GpuPool;
use ticad_gpu::queue::ComputeQueue;
use ticad_gpu::stage::{Candidates, SizeClass, Stage, StageError, StageId};

struct DummyStage {
    fail_gpu: bool,
}

impl Stage for DummyStage {
    fn id(&self) -> StageId {
        StageId::new("test.dummy")
    }

    type Input = Vec<u32>;
    type Candidate = u32;

    fn size_class(&self, input: &Self::Input) -> SizeClass {
        SizeClass::from_item_count(input.len())
    }

    fn run_cpu(&self, input: &Self::Input) -> Candidates<Self::Candidate> {
        Candidates::new(input.iter().copied().filter(|x| x % 2 == 0).collect())
    }

    fn run_gpu(
        &self,
        device: &ComputeQueue,
        input: &Self::Input,
    ) -> Result<Candidates<Self::Candidate>, StageError> {
        if self.fail_gpu {
            return Err(StageError::DeviceLost("simulated device loss".into()));
        }
        let data = input.clone();
        let rx = device.submit(move |_d, _q| data.into_iter().filter(|x| x % 2 == 0).collect());
        let candidates = rx
            .recv()
            .map_err(|e| StageError::PassFailed(e.to_string()))?
            .map_err(StageError::from)?;
        Ok(Candidates::new(candidates))
    }
}

fn software_pool_or_skip() -> Option<Arc<GpuPool>> {
    match GpuPool::open_with_prefs(Some(device::SOFTWARE), &[]) {
        Ok(pool) => Some(Arc::new(pool)),
        Err(e) => {
            assert!(
                std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(),
                "no software Vulkan adapter available (set TICAD_ALLOW_NO_ADAPTER=1 to skip): {e}"
            );
            None
        }
    }
}

// req-free infrastructure test (no requirement ID)
#[test]
fn stage_falls_back_to_cpu_without_device() {
    let stage = DummyStage { fail_gpu: false };
    let mut dispatch = Dispatch::new(None);
    dispatch.set(stage.id(), SizeClass::Small, Path::Gpu);
    dispatch.set_mode(ComputeMode::On);

    let input = vec![1, 2, 3, 4, 5, 6];
    let out = dispatch.run(&stage, &input);
    assert_eq!(out.path, Path::Cpu);
    assert!(out.fallback.is_none());
    let confirmed = out.confirm(|c| c);
    assert_eq!(confirmed, vec![2, 4, 6]);

    let stats = dispatch.stats();
    assert_eq!(stats.cpu_runs, 1);
    assert_eq!(stats.gpu_runs, 0);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn dispatch_obeys_gpu_compute_off() {
    let Some(pool) = software_pool_or_skip() else { return };
    let stage = DummyStage { fail_gpu: false };
    let mut dispatch = Dispatch::new(Some(pool));
    dispatch.set(stage.id(), SizeClass::Large, Path::Gpu);
    dispatch.set_mode(ComputeMode::Off);

    assert_eq!(dispatch.get(&stage.id(), SizeClass::Large), Path::Cpu);

    let input = vec![10, 11, 12];
    let out = dispatch.run(&stage, &input);
    assert_eq!(out.path, Path::Cpu);
    assert!(out.fallback.is_none());
    assert_eq!(out.confirm(|c| c), vec![10, 12]);

    let stats = dispatch.stats();
    assert_eq!(stats.cpu_runs, 1);
    assert_eq!(stats.gpu_runs, 0);
    assert_eq!(stats.gpu_fallbacks, 0);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn pool_enumerates_adapters_on_lavapipe() {
    let adapters = GpuPool::enumerate_adapters();
    if adapters.is_empty() {
        assert!(
            std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(),
            "no adapters enumerated (set TICAD_ALLOW_NO_ADAPTER=1 to skip)"
        );
        return;
    }
    // Deterministic order: calling twice gives the exact same sequence, and software adapters are last.
    let adapters2 = GpuPool::enumerate_adapters();
    assert_eq!(adapters, adapters2, "adapter enumeration order must be deterministic");

    let first_sw = adapters.iter().position(|a| a.info.kind == DeviceKind::Software);
    let last_hw = adapters.iter().rposition(|a| a.info.kind == DeviceKind::Hardware);
    if let (Some(sw), Some(hw)) = (first_sw, last_hw) {
        assert!(hw < sw, "hardware adapters must precede software adapters");
    }

    // On lavapipe (software adapter), one adapter serves as both render and compute.
    let Some(pool) = software_pool_or_skip() else { return };
    assert_eq!(pool.render_info.kind, DeviceKind::Software);
    assert_eq!(pool.compute.len(), 1);
    assert!(*pool.compute[0].device() == pool.render);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn gpu_failure_mid_run_falls_back_and_reports() {
    let Some(pool) = software_pool_or_skip() else { return };
    let stage = DummyStage { fail_gpu: true };
    let mut dispatch = Dispatch::new(Some(pool));
    dispatch.set(stage.id(), SizeClass::Small, Path::Gpu);
    dispatch.set_mode(ComputeMode::Auto);

    let input = vec![1, 2, 3, 4];
    let out = dispatch.run(&stage, &input);
    assert_eq!(out.path, Path::Cpu);
    assert!(
        matches!(out.fallback, Some(StageError::DeviceLost(_))),
        "expected DeviceLost fallback report, got {:?}",
        out.fallback
    );
    assert_eq!(out.confirm(|c| c), vec![2, 4]);

    let stats = dispatch.stats();
    assert_eq!(stats.cpu_runs, 1);
    assert_eq!(stats.gpu_runs, 0);
    assert_eq!(stats.gpu_fallbacks, 1);
}
