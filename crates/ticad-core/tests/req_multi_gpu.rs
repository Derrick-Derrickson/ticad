//! Compute queues per device and render GPU isolation (T3.079, REQ_UI_298, ARCH_REND_006).
//!
//! Mock lanes stand in for compute devices, so the scheduling rules are checked on any machine; the
//! hardware test runs on the RTX 4070 Ti and RTX 4070 and says so when only one adapter exists.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticad_core::gpu_queue::{spread, FrameGate, Lane, SpreadError, TileError};
use ticad_gpu::device::DeviceKind;
use ticad_gpu::pool::{describe_adapters, find_adapter, least_loaded, plan_layout, AdapterDesc, LayoutError, Role};
use ticad_gpu::GpuPool;

fn desc(name: &str, key: &str, hardware: bool) -> AdapterDesc {
    AdapterDesc { name: name.into(), key: key.into(), hardware }
}

fn two_cards() -> Vec<AdapterDesc> {
    vec![
        desc("NVIDIA GeForce RTX 4070 Ti", "pci:0000:01:00.0", true),
        desc("NVIDIA GeForce RTX 4070", "pci:0000:02:00.0", true),
        desc("llvmpipe (LLVM 21.1.8, 256 bits)", "0000:0000:llvmpipe", false),
    ]
}

/// A compute device that takes a while per tile, counts its load, and can be lost.
struct Mock {
    load: AtomicUsize,
    lost: AtomicBool,
    ran: Mutex<Vec<usize>>,
    delay: Duration,
}

impl Mock {
    fn new(delay_ms: u64) -> Arc<Mock> {
        Arc::new(Mock { load: AtomicUsize::new(0), lost: AtomicBool::new(false), ran: Mutex::new(Vec::new()), delay: Duration::from_millis(delay_ms) })
    }

    /// Start a tile on this device; the result (tile * 10) arrives after the delay, or the loss.
    fn submit(self: &Arc<Self>, tile: usize) -> Receiver<Result<usize, TileError>> {
        let (tx, rx) = channel();
        self.load.fetch_add(1, Ordering::AcqRel);
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(me.delay);
            let out = if me.lost.load(Ordering::Acquire) {
                Err(TileError::DeviceLost)
            } else {
                me.ran.lock().unwrap().push(tile);
                Ok(tile * 10)
            };
            me.load.fetch_sub(1, Ordering::AcqRel);
            let _ = tx.send(out);
        });
        rx
    }
}

impl Lane for Mock {
    fn load(&self) -> usize {
        self.load.load(Ordering::Acquire)
    }

    fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    fn mark_lost(&self) {
        self.lost.store(true, Ordering::Release);
    }
}

// The mock lanes are submitted through their own method, not the trait.
fn run_spread(lanes: &[Arc<Mock>], tiles: usize, gate: Option<&FrameGate>) -> Result<ticad_core::gpu_queue::Spread<usize>, SpreadError> {
    // `spread` hands back the lane as `&Mock`; recover the Arc from the slice by index identity.
    spread(lanes, tiles, gate, |lane, tile| {
        let arc = lanes.iter().find(|l| std::ptr::eq(l.as_ref(), lane)).expect("lane is in the list");
        arc.submit(tile)
    })
}

// req: REQ_UI_298
#[test]
fn req_ui_298_two_adapters_render_and_compute_are_separate() {
    // The plan, on any machine: the display adapter renders, compute goes only to the others.
    let cards = two_cards();
    let layout = plan_layout(&cards, Some(0), "", &[]).expect("layout");
    assert_eq!(layout.render, 0);
    assert_eq!(layout.compute, vec![1], "compute takes the other hardware card, not the render card or the software adapter");
    assert!(!layout.shared);
    // `gpu.render_adapter` moves rendering; compute follows to the other card.
    let layout = plan_layout(&cards, Some(0), "NVIDIA GeForce RTX 4070", &[]).expect("layout");
    assert_eq!((layout.render, layout.compute.clone()), (1, vec![0]));
    // `gpu.compute_adapters` naming the render card cannot put compute on it.
    let layout = plan_layout(&cards, Some(0), "", &["pci:0000:01:00.0".to_string()]).expect("layout");
    assert!(!layout.compute.contains(&layout.render));
    // A name that matches nothing is an error, not another GPU.
    assert_eq!(plan_layout(&cards, Some(0), "no such card", &[]), Err(LayoutError::UnknownRenderAdapter("no such card".into())));

    // The hardware: two adapters, then the render device takes no compute work.
    let hardware = GpuPool::enumerate_adapters().iter().filter(|a| a.info.kind == DeviceKind::Hardware).count();
    if hardware < 2 {
        eprintln!("SKIPPED hardware part of req_ui_298_two_adapters_render_and_compute_are_separate: {hardware} hardware adapter(s) here, two needed (RTX 4070 Ti and RTX 4070)");
        return;
    }
    let pool = GpuPool::open().expect("pool on two adapters");
    assert!(!pool.shares_render_device(), "with two adapters compute must not share the render device");
    assert!(!pool.compute.is_empty());
    for (q, info) in pool.compute.iter().zip(&pool.compute_info) {
        // Two cards may share a name (two RTX 4070 Ti), so the devices are compared, not names.
        assert!(*q.device() != pool.render, "{} computes on the render device", info.name);
    }
    // Compute passes run on the other device and leave the render device's queue empty.
    let render_queue = ticad_gpu::ComputeQueue::for_device(&pool.render, &pool.render_queue);
    let lanes: Vec<_> = pool.compute.clone();
    let out = spread(&lanes, 8, None, |lane, tile| lane.submit(move |_d, _q| tile * 10)).expect("spread");
    assert_eq!(out.results, (0..8).map(|t| t * 10).collect::<Vec<_>>());
    assert_eq!(render_queue.load(), 0, "the render device got no compute job");
}

// req: REQ_UI_298
#[test]
fn req_ui_298_work_spread_over_all_compute_devices() {
    let lanes = vec![Mock::new(80), Mock::new(80), Mock::new(80)];
    let out = run_spread(&lanes, 9, None).expect("spread");
    assert_eq!(out.results, (0..9).map(|t| t * 10).collect::<Vec<_>>(), "results come back in tile order");
    for (i, l) in lanes.iter().enumerate() {
        let n = l.ran.lock().unwrap().len();
        assert_eq!(n, 3, "device {i} ran {n} of 9 tiles; the work must divide over every device");
    }
    assert_eq!(out.reruns, 0);
    // Which device ran a tile never changes its result.
    let one = vec![Mock::new(1)];
    let alone = run_spread(&one, 9, None).expect("spread");
    assert_eq!(alone.results, out.results);
    // The least-loaded rule itself: ties go to the earliest device, lost devices are skipped.
    assert_eq!(least_loaded(&[2, 1, 1], &[false; 3]), Some(1));
    assert_eq!(least_loaded(&[2, 1, 1], &[false, true, false]), Some(2));
    assert_eq!(least_loaded(&[0, 0], &[true, true]), None);
}

// req: REQ_UI_298
#[test]
fn req_ui_298_single_adapter_slices_between_frames() {
    let gate = Arc::new(FrameGate::new());
    let lane = Mock::new(1);
    let lanes = vec![lane.clone()];
    let started_in_frame = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(AtomicUsize::new(0));

    // A frame is being drawn: the shared device gets no slice until it is done.
    let frame = gate.begin_frame();
    let worker = {
        let (gate, lanes, started_in_frame, started) = (gate.clone(), lanes.clone(), started_in_frame.clone(), started.clone());
        std::thread::spawn(move || {
            spread(&lanes, 6, Some(&gate), |l, tile| {
                started.fetch_add(1, Ordering::AcqRel);
                if gate.frame_active() {
                    started_in_frame.fetch_add(1, Ordering::AcqRel);
                }
                let _ = l;
                lanes[0].submit(tile)
            })
            .expect("spread")
        })
    };
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(started.load(Ordering::Acquire), 0, "no slice may start while a frame is being drawn");
    // The UI thread starting and ending frames never waits for the compute worker.
    let t = std::time::Instant::now();
    drop(frame);
    let frame2 = gate.begin_frame();
    drop(frame2);
    assert!(t.elapsed() < Duration::from_millis(50), "frame begin/end must not wait on compute");
    let out = worker.join().expect("worker");
    assert_eq!(out.results, (0..6).map(|t| t * 10).collect::<Vec<_>>());
    assert_eq!(started.load(Ordering::Acquire), 6, "one slice per tile");
    assert_eq!(started_in_frame.load(Ordering::Acquire), 0, "every slice started between frames");
    // Frames that begin while slices run hold the next slice back as well.
    let frame = gate.begin_frame();
    let h = {
        let (gate, lanes) = (gate.clone(), lanes.clone());
        std::thread::spawn(move || run_spread(&lanes, 2, Some(&gate)).expect("spread"))
    };
    std::thread::sleep(Duration::from_millis(30));
    assert!(lane.ran.lock().unwrap().len() == 6, "no slice ran during the second frame");
    drop(frame);
    h.join().expect("worker");
    assert_eq!(lane.ran.lock().unwrap().len(), 8);
}

#[test]
fn device_loss_reroutes_work() {
    let lanes = vec![Mock::new(60), Mock::new(60), Mock::new(60)];
    // Device 1 is lost while its tiles are queued: it leaves the pool and they run elsewhere.
    let victim = lanes[1].clone();
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        victim.lost.store(true, Ordering::Release);
    });
    let out = run_spread(&lanes, 9, None).expect("spread");
    killer.join().unwrap();
    assert_eq!(out.results, (0..9).map(|t| t * 10).collect::<Vec<_>>(), "every tile still has its result");
    assert_eq!(out.reruns, 3, "the three tiles queued on the lost device ran again");
    assert!(lanes[1].ran.lock().unwrap().is_empty());
    assert!(lanes[1].is_lost());
    let total: usize = lanes.iter().map(|l| l.ran.lock().unwrap().len()).sum();
    assert_eq!(total, 9);
    // Afterwards the pool no longer hands the lost device any work.
    let out = run_spread(&lanes, 4, None).expect("spread");
    assert!(out.ran_on.iter().all(|&i| i != 1));
    // With every device lost the caller is told to use the CPU.
    for l in &lanes {
        l.mark_lost();
    }
    assert_eq!(run_spread(&lanes, 2, None).unwrap_err(), SpreadError::NoDevice);
}

#[test]
fn failed_pass_on_a_live_device_is_not_rerouted() {
    let lane = Mock::new(1);
    let lanes = vec![lane];
    let r = spread(&lanes, 2, None, |_l, t| {
        let (tx, rx) = channel();
        let _ = tx.send(if t == 1 { Err(TileError::Failed("shader".into())) } else { Ok(t) });
        rx
    });
    assert_eq!(r.unwrap_err(), SpreadError::Failed { tile: 1, message: "shader".into() });
}

// req: REQ_UI_298
#[test]
fn req_ui_298_adapter_list_names_each_adapter_with_its_role() {
    let cards = two_cards();
    let lines = describe_adapters(&cards, None, "", &[]);
    assert_eq!(lines.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), cards.iter().map(|c| c.name.as_str()).collect::<Vec<_>>());
    // The settings page lists every adapter by name; with no render preference the first
    // hardware adapter renders and the other card computes.
    assert_eq!(lines.iter().map(|l| l.role).collect::<Vec<_>>(), vec![Role::Render, Role::Compute, Role::Unused]);
    let lines = describe_adapters(&cards[..1], None, "", &[]);
    assert_eq!(lines[0].role, Role::RenderAndCompute, "one adapter renders and computes");
    assert_eq!(find_adapter(&cards, "4070 ti"), Some(0));
    assert_eq!(find_adapter(&cards, "PCI:0000:02:00.0"), Some(1));
    // Changing the compute preference changes the plan at once, without reopening anything.
    let lines = describe_adapters(&cards, None, "", &["llvmpipe".to_string()]);
    assert_eq!(lines[2].role, Role::Compute);
    assert_eq!(lines[1].role, Role::Unused);
}
