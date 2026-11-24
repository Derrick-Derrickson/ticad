//! Per-device compute queue: submitters never block on the GPU, results are the same as before,
//! and the pool shares one device when there is one GPU.
use std::time::Duration;
use ticad_gpu::device;
use ticad_gpu::queue::{ComputeQueue, GpuPool};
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
    let cq = ComputeQueue::new(d, q);
    let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
    // The pass waits for the gate, which the submitter opens only after submit has returned.
    // If submit waited for the pass, this test would hang.
    let rx = cq.submit(move |_d, _q| {
        gate_rx.recv().expect("gate");
        7u32
    });
    assert!(rx.try_recv().is_err(), "result must not be ready before the pass runs");
    gate_tx.send(()).expect("open gate");
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).expect("result"), 7);
    // The queue keeps working for later passes.
    let rx2 = cq.submit(|_d, _q| 9u32);
    assert_eq!(rx2.recv_timeout(Duration::from_secs(10)).expect("second result"), 9);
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
    let Some(_) = open_or_skip() else { return };
    let pool = GpuPool::open().expect("gpu pool");
    assert!(!pool.compute.is_empty(), "the pool always has a compute queue");
    if pool.compute.len() == 1 {
        // One GPU (or a software adapter): compute runs on the render device.
        assert!(*pool.compute[0].device() == pool.render, "single GPU must share the render device");
    } else {
        // Several GPUs: compute uses other devices than rendering.
        assert!(pool.compute.iter().all(|c| *c.device() != pool.render), "compute must not reuse the render device");
    }
}
