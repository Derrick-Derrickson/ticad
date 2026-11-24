//! Per-device compute queue: submitters never block on the GPU, results are the same as before,
//! and the pool shares one device when there is one GPU.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use ticad_gpu::device;
use ticad_gpu::queue::{ComputeQueue, Flight, GpuPool};
use ticad_gpu::{CapsuleBroadphase, GpuCap};

fn open_or_skip() -> Option<(wgpu::Device, wgpu::Queue)> {
    match device::open(None) {
        Ok((d, q, _)) => Some((d, q)),
        Err(e) => {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter: {e} (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
            None
        }
    }
}

fn cap(x: f32, net: u32) -> GpuCap {
    GpuCap { a: [x, 0.0], b: [x, 10.0], r: 0.1, net, layers_lo: 1, layers_hi: 0, reach: 0.2, mask_a: 0, mask_b: 0, _pad: 0 }
}

// req-free infrastructure test (no requirement ID)
#[test]
fn compute_queue_does_not_block_submitter() {
    let Some((d, q)) = open_or_skip() else { return };
    let cq = ComputeQueue::for_device(&d, &q);
    let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
    // The pass waits for the gate, which the submitter opens only after submit has returned.
    // If submit waited for the pass, this test would hang.
    let rx = cq.submit(move |_d, _q| {
        gate_rx.recv().expect("gate");
        7u32
    });
    assert!(rx.try_recv().is_err(), "result must not be ready before the pass runs");
    gate_tx.send(()).expect("open gate");
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).expect("result").expect("pass ok"), 7);
    // The queue keeps working for later passes.
    let rx2 = cq.submit(|_d, _q| 9u32);
    assert_eq!(rx2.recv_timeout(Duration::from_secs(10)).expect("second result").expect("pass ok"), 9);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn flight_is_collected_by_poller_when_ready() {
    let Some((d, q)) = open_or_skip() else { return };
    let cq = ComputeQueue::for_device(&d, &q);
    // The flight is ready only when the test sets the flag, the way a GPU read-back is ready only
    // when its map callback has run. The poller must not collect it before that.
    let flag = Arc::new(AtomicBool::new(false));
    let f = flag.clone();
    let rx = cq.submit_flight(move |_d, _q| {
        let r = f.clone();
        Flight::new(move || r.load(Ordering::Acquire), || 11u32)
    });
    assert!(rx.recv_timeout(Duration::from_millis(50)).is_err(), "a flight that is not ready must not be collected");
    flag.store(true, Ordering::Release);
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).expect("collected").expect("pass ok"), 11);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn pass_panic_is_reported_to_its_caller_only() {
    let Some((d, q)) = open_or_skip() else { return };
    let cq = ComputeQueue::for_device(&d, &q);
    let bad = cq.submit(|_d, _q| -> u32 { panic!("boom in pass") });
    let err = bad.recv_timeout(Duration::from_secs(10)).expect("error sent").expect_err("panic is an error");
    assert!(err.0.contains("boom in pass"), "{err}");
    // The queue thread survived: a later pass on the same queue still runs.
    let ok = cq.submit(|_d, _q| 3u32);
    assert_eq!(ok.recv_timeout(Duration::from_secs(10)).expect("later result").expect("pass ok"), 3);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn one_queue_per_device() {
    let Some((d, q)) = open_or_skip() else { return };
    let a = ComputeQueue::for_device(&d, &q);
    let b = ComputeQueue::for_device(&d, &q);
    assert!(Arc::ptr_eq(&a, &b), "the same device must give the same queue and thread");
    let bp1 = CapsuleBroadphase::new(d.clone(), q.clone());
    let bp2 = CapsuleBroadphase::new(d, q);
    assert!(Arc::ptr_eq(bp1.queue(), bp2.queue()), "broadphases on one device share its queue");
}

// req-free infrastructure test (no requirement ID)
#[test]
fn broadphase_pairs_identical_through_queue() {
    let Some((d, q)) = open_or_skip() else { return };
    let caps = vec![cap(0.0, 1), cap(0.35, 2), cap(5.0, 3), cap(0.3, 1)];
    let bp = CapsuleBroadphase::new(d.clone(), q.clone());
    let expected = vec![(0, 1), (1, 3)];
    assert_eq!(bp.pairs(&caps, 0.2), expected);
    // Same input, same output on a second call through the queue.
    assert_eq!(bp.pairs(&caps, 0.2), expected);
    // Submit, do other work, then join: the same pairs.
    let ticket = bp.pairs_submit(&caps, 0.2);
    assert_eq!(ticket.join(), expected);
    // A larger, deterministic set: results do not depend on which device or queue ran it.
    let mut seed = 12345u32;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let big: Vec<GpuCap> = (0..400).map(|i| {
        let (x, y) = (rnd() * 50.0, rnd() * 50.0);
        GpuCap { a: [x, y], b: [x + rnd() * 2.0, y], r: 0.1, net: i % 17, layers_lo: 1, layers_hi: 0, reach: 0.2, mask_a: 0, mask_b: 0, _pad: 0 }
    }).collect();
    let here = CapsuleBroadphase::new(d, q).pairs(&big, 0.3);
    let other = match device::open(Some(device::SOFTWARE)) {
        Ok((d2, q2, _)) => CapsuleBroadphase::new(d2, q2).pairs(&big, 0.3),
        Err(_) => here.clone(),
    };
    assert_eq!(here, other);
    assert!(!here.is_empty());
}

// req-free infrastructure test (no requirement ID)
#[test]
fn gpu_pool_single_device_shared() {
    let Some((d, q)) = open_or_skip() else { return };
    // One device, and no other GPU: compute runs on that same device.
    let info = device::select(None).expect("adapter").info;
    let pool = GpuPool::from_devices((d.clone(), q.clone(), info.clone()), Vec::new());
    assert_eq!(pool.compute.len(), 1);
    assert!(*pool.compute[0].device() == d, "single GPU must share the render device");
    assert!(Arc::ptr_eq(&pool.compute[0], &ComputeQueue::for_device(&d, &q)), "the pool's queue is the device's queue");
    // Another GPU in the list that is the render device itself is not a second device.
    let pool = GpuPool::from_devices((d.clone(), q.clone(), info.clone()), vec![(d.clone(), q.clone(), info)]);
    assert_eq!(pool.compute.len(), 1);
    assert!(*pool.compute[0].device() == d);
}

// req-free infrastructure test (no requirement ID)
#[test]
fn gpu_pool_several_devices_are_separate() {
    let Some((d, q)) = open_or_skip() else { return };
    let info = device::select(None).expect("adapter").info;
    let Ok((d2, q2, info2)) = device::open(Some(device::SOFTWARE)) else { return };
    if d2 == d {
        return;
    }
    let pool = GpuPool::from_devices((d.clone(), q, info), vec![(d2.clone(), q2, info2)]);
    assert_eq!(pool.compute.len(), 1);
    assert!(*pool.compute[0].device() == d2, "compute uses the other device");
    assert!(pool.compute.iter().all(|c| *c.device() != pool.render), "compute must not reuse the render device");
}
