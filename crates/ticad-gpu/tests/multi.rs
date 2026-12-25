//! Dispatch over several compute devices (T3.079, REQ_UI_298): least-loaded choice and rerun after
//! a device is lost. Two extra devices on the software adapter stand in for two compute cards.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;
use ticad_gpu::device::{self, DeviceInfo};
use ticad_gpu::dispatch::{ComputeMode, Dispatch, Path};
use ticad_gpu::pool::GpuPool;
use ticad_gpu::queue::ComputeQueue;
use ticad_gpu::stage::{Candidates, SizeClass, Stage, StageError, StageId};

fn fresh_device() -> Option<(wgpu::Device, wgpu::Queue, DeviceInfo)> {
    let sel = match device::select(Some(device::SOFTWARE)) {
        Ok(s) => s,
        Err(e) => {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no software adapter: {e}");
            return None;
        }
    };
    let desc = device::baseline_device_descriptor(Some("multi-test"), &sel.adapter, wgpu::Features::empty());
    let (d, q) = pollster::block_on(sel.adapter.request_device(&desc)).expect("device");
    Some((d, q, sel.info))
}

/// Three devices: one renders, two compute.
fn pool_of_two_compute() -> Option<Arc<GpuPool>> {
    let render = fresh_device()?;
    let others = vec![fresh_device()?, fresh_device()?];
    let pool = GpuPool::from_devices(render, others);
    assert_eq!(pool.compute.len(), 2);
    assert!(!pool.shares_render_device());
    Some(Arc::new(pool))
}

/// Records which compute queue ran it (by index in the pool) and can lose the first one.
struct Probe {
    pool: Arc<GpuPool>,
    lose_first: bool,
    ran_on: AtomicUsize,
}

impl Stage for Probe {
    fn id(&self) -> StageId {
        StageId::new("test.multi")
    }

    type Input = Vec<u32>;
    type Candidate = u32;

    fn size_class(&self, _input: &Self::Input) -> SizeClass {
        SizeClass::Large
    }

    fn run_cpu(&self, input: &Self::Input) -> Candidates<u32> {
        Candidates::new(input.iter().map(|x| x * 2).collect())
    }

    fn run_gpu(&self, device: &ComputeQueue, input: &Self::Input) -> Result<Candidates<u32>, StageError> {
        let idx = self.pool.compute.iter().position(|q| std::ptr::eq(q.as_ref(), device)).expect("a pool queue");
        if self.lose_first && idx == 0 {
            device.mark_lost();
            return Err(StageError::DeviceLost("simulated".into()));
        }
        self.ran_on.store(idx, Ordering::SeqCst);
        let data = input.clone();
        let rx = device.submit(move |_d, _q| data.into_iter().map(|x| x * 2).collect::<Vec<u32>>());
        Ok(Candidates::new(rx.recv().map_err(|e| StageError::PassFailed(e.to_string()))?.map_err(StageError::from)?))
    }
}

fn dispatch(pool: &Arc<GpuPool>) -> Dispatch {
    let mut d = Dispatch::new(Some(pool.clone()));
    d.set_mode(ComputeMode::On);
    d
}

#[test]
fn dispatch_run_takes_the_least_loaded_compute_device() {
    let Some(pool) = pool_of_two_compute() else { return };
    let stage = Probe { pool: pool.clone(), lose_first: false, ran_on: AtomicUsize::new(99) };
    let d = dispatch(&pool);
    // Idle devices: the first one, always (a tie never depends on timing).
    assert_eq!(d.run(&stage, &vec![1, 2]).path, Path::Gpu);
    assert_eq!(stage.ran_on.load(Ordering::SeqCst), 0);
    // Device 0 is busy with a pass that has not finished: the stage goes to device 1.
    let (gate_tx, gate_rx) = channel::<()>();
    let busy = pool.compute[0].submit(move |_d, _q| {
        let _ = gate_rx.recv_timeout(Duration::from_secs(20));
    });
    assert_eq!(pool.compute[0].load(), 1);
    let out = d.run(&stage, &vec![1, 2, 3]);
    assert_eq!(stage.ran_on.load(Ordering::SeqCst), 1);
    assert_eq!(out.confirm(|c| c), vec![2, 4, 6]);
    gate_tx.send(()).unwrap();
    busy.recv_timeout(Duration::from_secs(20)).expect("busy pass").expect("ok");
}

#[test]
fn device_loss_reroutes_work_on_the_pool() {
    let Some(pool) = pool_of_two_compute() else { return };
    let stage = Probe { pool: pool.clone(), lose_first: true, ran_on: AtomicUsize::new(99) };
    let d = dispatch(&pool);
    let out = d.run(&stage, &vec![5, 6]);
    assert_eq!(out.path, Path::Gpu, "the second device took the stage");
    assert!(out.fallback.is_none());
    assert_eq!(stage.ran_on.load(Ordering::SeqCst), 1);
    assert_eq!(out.confirm(|c| c), vec![10, 12], "the result is the same as from the device that was lost");
    assert_eq!(d.stats().gpu_reruns, 1);
    assert!(pool.compute[0].is_lost());
    assert_eq!(pool.active_compute().len(), 1, "the lost device is out of the pool");
    // Later stages never see it.
    assert_eq!(d.run(&stage, &vec![1]).path, Path::Gpu);
    assert_eq!(d.stats().gpu_reruns, 1);
    // With every compute device lost the CPU runs the stage and says why.
    pool.compute[1].mark_lost();
    assert!(pool.least_loaded().is_none());
    let out = d.run(&stage, &vec![7]);
    assert_eq!(out.path, Path::Cpu);
    assert_eq!(out.confirm(|c| c), vec![14]);
}
