//! The real dispatch path (T3.079, REQ_UI_298): least-loaded choice and rerun after a device is
//! lost, with two extra devices on the software adapter standing in for two compute cards; and on a
//! single device, passes cut into slices that go only between frames.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_gpu::device::{self, DeviceInfo};
use ticad_gpu::dispatch::{ComputeMode, Dispatch, Path};
use ticad_gpu::pool::GpuPool;
use ticad_gpu::queue::ComputeQueue;
use ticad_gpu::stage::{Candidates, SizeClass, Stage, StageError, StageId};
use ticad_gpu::{CapsuleBroadphase, Flight, FrameGate, FrameGuard, GpuCap};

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

// req: REQ_UI_298
#[test]
fn req_ui_298_dispatch_takes_the_least_loaded_compute_device() {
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

// req: REQ_UI_298
#[test]
fn req_ui_298_dispatch_reruns_the_work_of_a_lost_device() {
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

/// The broad phase as a stage, submitting as the DRC stage does.
struct Pairs;

impl Stage for Pairs {
    fn id(&self) -> StageId {
        StageId::new("test.pairs")
    }

    type Input = Vec<GpuCap>;
    type Candidate = (u32, u32);

    fn size_class(&self, _input: &Self::Input) -> SizeClass {
        SizeClass::Large
    }

    fn run_cpu(&self, _input: &Self::Input) -> Candidates<(u32, u32)> {
        Candidates::empty()
    }

    fn run_gpu(&self, device: &ComputeQueue, input: &Self::Input) -> Result<Candidates<(u32, u32)>, StageError> {
        let bp = CapsuleBroadphase::with_queue(device.handle());
        Ok(Candidates::new(bp.pairs_submit(input, 0.2).try_join()?))
    }
}

/// A pool on one device, its queue obeying a gate of this test's own (tests in one process share
/// the process's gate) that holds for as long as the test needs.
fn shared_pool() -> Option<(Arc<GpuPool>, Arc<ComputeQueue>, &'static FrameGate)> {
    let pool = Arc::new(GpuPool::from_devices(fresh_device()?, Vec::new()));
    assert!(pool.shares_render_device());
    let queue = pool.compute[0].clone();
    let wired = queue.frame_gate().expect("the shared queue obeys a gate");
    assert!(std::ptr::eq(wired, FrameGate::global()), "the pool wires the window's gate to the shared queue");
    let gate: &'static FrameGate = Box::leak(Box::new(FrameGate::with_max_hold(Duration::from_secs(60))));
    queue.set_frame_gate(gate);
    Some((pool, queue, gate))
}

fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

// req: REQ_UI_298
#[test]
fn req_ui_298_single_adapter_slices_between_frames() {
    let Some((pool, queue, gate)) = shared_pool() else { return };
    // Rows of short segments of different nets, neighbours 0.15 mm apart.
    let caps: Vec<GpuCap> = (0..6000u32)
        .map(|i| {
            let (x, y) = ((i % 100) as f32 * 0.35, (i / 100) as f32 * 2.0);
            GpuCap { a: [x, y], b: [x, y + 1.0], r: 0.1, net: i + 1, layers_lo: 1, layers_hi: 0, reach: 0.2, mask_a: 0, mask_b: 0, _pad: 0 }
        })
        .collect();
    let d = Arc::new(dispatch(&pool));
    // No window has drawn: nothing to make room for, one submission.
    let whole = d.run(&Pairs, &caps);
    assert_eq!(whole.path, Path::Gpu);
    let whole = whole.confirm(|c| c);
    assert_eq!(whole.len(), 60 * 99);
    assert_eq!(queue.submissions(), 1);

    // A frame is being drawn: a real dispatch holds back until it is done.
    let frame = gate.begin_frame();
    let run = {
        let (d, caps) = (d.clone(), caps.clone());
        std::thread::spawn(move || d.run(&Pairs, &caps))
    };
    wait_for("the pass to be queued", || queue.load() == 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(queue.submissions(), 1, "nothing is submitted while a frame is being drawn");
    assert!(!run.is_finished());
    drop(frame);
    let sliced = run.join().expect("dispatch");
    assert_eq!(sliced.path, Path::Gpu);
    assert!(queue.submissions() > 2, "the pass goes in slices, not as one submission: {}", queue.submissions() - 1);
    assert_eq!(sliced.confirm(|c| c), whole, "slicing does not change the result");
}

// req: REQ_UI_298
#[test]
fn req_ui_298_a_frame_that_begins_between_slices_goes_first() {
    let Some((_pool, queue, gate)) = shared_pool() else { return };
    let frame: Arc<Mutex<Option<FrameGuard<'static>>>> = Arc::default();
    let (held, mut slices) = (frame.clone(), 0);
    // Three slices; a frame begins while the first is in flight.
    let rx = queue.submit_slices(move |_d, _q| {
        slices += 1;
        if slices == 1 {
            *held.lock().unwrap() = Some(gate.begin_frame());
        }
        Flight::done((slices == 3).then_some(slices))
    });
    wait_for("the first slice", || queue.submissions() == 1);
    assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    assert_eq!(queue.submissions(), 1, "the next slice waits for the frame");
    assert_eq!(queue.load(), 1, "a pass between slices is still queued work");
    frame.lock().unwrap().take();
    assert_eq!(rx.recv_timeout(Duration::from_secs(60)).expect("result").expect("pass ok"), 3);
    assert_eq!(queue.submissions(), 3);
    assert_eq!(queue.load(), 0);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn gated_queue_submits_one_pass_at_a_time() {
    let Some((d, q, _)) = fresh_device() else { return };
    let cq = ComputeQueue::for_device(&d, &q);
    cq.set_frame_gate(Box::leak(Box::new(FrameGate::new())));
    let flag = Arc::new(AtomicBool::new(false));
    let f = flag.clone();
    let first = cq.submit_flight(move |_d, _q| {
        let r = f.clone();
        Flight::new(move || r.load(Ordering::Acquire), || 1u32)
    });
    let second = cq.submit(|_d, _q| 2u32);
    assert!(second.recv_timeout(Duration::from_millis(50)).is_err(), "the second pass waits for the one in flight");
    assert_eq!(cq.submissions(), 1);
    flag.store(true, Ordering::Release);
    assert_eq!(first.recv_timeout(Duration::from_secs(10)).expect("first").expect("pass ok"), 1);
    assert_eq!(second.recv_timeout(Duration::from_secs(10)).expect("second").expect("pass ok"), 2);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn frame_that_waits_for_compute_is_not_deadlocked() {
    let Some((d, q, _)) = fresh_device() else { return };
    let cq = ComputeQueue::for_device(&d, &q);
    let gate: &'static FrameGate = Box::leak(Box::new(FrameGate::with_max_hold(Duration::from_millis(20))));
    cq.set_frame_gate(gate);
    // The thread drawing the frame joins a result itself, as a synchronous command would.
    let _frame = gate.begin_frame();
    let rx = cq.submit(|_d, _q| 5u32);
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).expect("released").expect("pass ok"), 5);
    // Dropping a gated queue with passes waiting still finishes them.
    let waiting = cq.submit(|_d, _q| 6u32);
    drop(cq);
    assert_eq!(waiting.try_recv().expect("finished by the drop").expect("pass ok"), 6);
}
