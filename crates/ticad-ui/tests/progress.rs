use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ticad_core::jobs::{JobClass, JobCtx, JobTasks, Jobs};
use ticad_edit::keymap::{Context, KeySequence};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_geom::par::TaskCtx;
use ticad_ui::app::HeadlessShell;
use ticad_ui::progress::LongOpKind;

const TWO_ZONES_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1"))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "pad-1"))
    (pad "2" smd rect (at 3 0) (size 1 1) (layers "F.Cu") (net 2 "VCC") (uuid "pad-2")))
  (segment (start 10 10) (end 10 15) (width 0.25) (layer "F.Cu") (net 1) (uuid "seg-1"))
  (via (at 10 15) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
  (via (at 30 15) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2) (uuid "via-2"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "z-1") (name "Z_GND")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 2 2) (xy 18 2) (xy 18 28) (xy 2 28))))
  (zone (net 2) (net_name "VCC") (layer "B.Cu") (uuid "z-2") (name "Z_VCC")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 22 2) (xy 38 2) (xy 38 28) (xy 22 28))))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad-ui-progress-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
struct Gate {
    armed: Arc<AtomicBool>,
    in_pause: Arc<(Mutex<bool>, Condvar)>,
    release: Arc<(Mutex<bool>, Condvar)>,
}

impl Gate {
    fn new() -> Self {
        Self {
            armed: Arc::new(AtomicBool::new(false)),
            in_pause: Arc::new((Mutex::new(false), Condvar::new())),
            release: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    fn reset_and_arm(&self) {
        *self.in_pause.0.lock().unwrap() = false;
        *self.release.0.lock().unwrap() = false;
        self.armed.store(true, Ordering::SeqCst);
    }

    fn wait_paused(&self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let (m, cv) = &*self.in_pause;
        let mut paused = m.lock().unwrap();
        while !*paused {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for job to hit gate");
            paused = cv.wait_timeout(paused, rem).unwrap().0;
        }
    }

    fn release(&self) {
        self.armed.store(false, Ordering::SeqCst);
        let (m, cv) = &*self.release;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }
}

struct PausingTaskCtx {
    inner: JobTasks,
    gate: Gate,
    paused_once: AtomicBool,
}

impl TaskCtx for PausingTaskCtx {
    fn cancelled(&self) -> bool {
        self.inner.cancelled()
    }

    fn yield_point(&self) {
        self.inner.yield_point();
    }

    fn scheduled(&self) -> bool {
        self.inner.scheduled()
    }

    fn run_tasks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        self.inner.run_tasks(n, f);
        if n > 0
            && self.gate.armed.load(Ordering::SeqCst)
            && !self.paused_once.swap(true, Ordering::SeqCst)
        {
            {
                let (m, cv) = &*self.gate.in_pause;
                *m.lock().unwrap() = true;
                cv.notify_all();
            }
            let (m, cv) = &*self.gate.release;
            let mut go = m.lock().unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !*go {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                go = cv.wait_timeout(go, rem).unwrap().0;
            }
        }
    }
}

fn click_at(shell: &mut HeadlessShell, pos: egui::Pos2, t_ms: u64) {
    shell.step_input(
        egui::Event::PointerMoved(pos),
        Duration::from_millis(t_ms),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(t_ms + 10),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(t_ms + 20),
    );
}

fn wait_for_job_clear(shell: &mut HeadlessShell, title: &str, start_ms: u64) -> u64 {
    let mut t_ms = start_ms;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        t_ms += 50;
        let _ = shell.step_idle(Duration::from_millis(t_ms));
        if !shell.visible_strings().join("\n").contains(title) {
            return t_ms;
        }
    }
    t_ms
}

fn wait_for_text(shell: &mut HeadlessShell, needle: &str, start_ms: u64) -> u64 {
    let mut t_ms = start_ms;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        t_ms += 50;
        let _ = shell.step_idle(Duration::from_millis(t_ms));
        if shell.visible_strings().join("\n").contains(needle) {
            return t_ms;
        }
    }
    t_ms
}

fn build_gated_engine(
    board_path: &Path,
    zone_gate: Option<Gate>,
    drc_gate: Option<Gate>,
    conn_gate: Option<Gate>,
) -> Engine {
    let mut engine = ticad_dsl::front_end_engine();
    engine.set_jobs(Arc::new(Jobs::new(2)));
    engine.set_online_drc(false);
    if let Some(gate) = zone_gate {
        engine.set_zone_task_wrap(move |inner| {
            Box::new(PausingTaskCtx {
                inner,
                gate: gate.clone(),
                paused_once: AtomicBool::new(false),
            })
        });
    }
    if let Some(gate) = drc_gate {
        engine.set_drc_task_wrap(move |inner| {
            Box::new(PausingTaskCtx {
                inner,
                gate: gate.clone(),
                paused_once: AtomicBool::new(false),
            })
        });
    }
    if let Some(gate) = conn_gate {
        engine.set_conn_stage_hook(move |ctx: &JobCtx| {
            if gate.armed.load(Ordering::SeqCst) {
                {
                    let (m, cv) = &*gate.in_pause;
                    *m.lock().unwrap() = true;
                    cv.notify_all();
                }
                let (m, cv) = &*gate.release;
                let mut go = m.lock().unwrap();
                while !*go && !ctx.cancelled() {
                    go = cv.wait_timeout(go, Duration::from_millis(5)).unwrap().0;
                }
            }
        });
    }
    engine.open(board_path).expect("open board");
    engine
}

fn assert_in_status_bar(shell: &HeadlessShell, title: &str) {
    let texts = shell.visible_strings().join("\n");
    assert!(
        texts.contains(title),
        "job title {title:?} missing from frame: {texts}"
    );
    assert!(
        shell.find_text_rect("Cancel").is_some(),
        "Cancel button missing for {title:?}"
    );
    let status_rect = shell
        .shell
        .regions
        .status_bar
        .expect("status bar region present");
    let title_in_status = shell
        .find_all_text_rects(title)
        .into_iter()
        .any(|r| status_rect.intersects(r));
    assert!(
        title_in_status,
        "job title {title:?} not shown in status bar"
    );
}

// req: REQ_UI_255
#[test]
fn req_ui_255_progress_for_fill_drc_load_connectivity() {
    let dir = TempDir::new("req255");
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, TWO_ZONES_PCB).unwrap();

    let zone_gate = Gate::new();
    let drc_gate = Gate::new();
    let conn_gate = Gate::new();

    let engine = build_gated_engine(
        &path,
        Some(zone_gate.clone()),
        Some(drc_gate.clone()),
        Some(conn_gate.clone()),
    );
    let mut shell =
        HeadlessShell::new_with_engine(engine, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    if let Some(km) = shell.shell.state.keymap_handle() {
        km.lock().bind_default(
            Context::Canvas,
            KeySequence::parse("B").unwrap(),
            "zone.fill_all",
        );
    }

    let mut t_ms = 100u64;

    // 1. Real zone.fill_all triggered via the real 'B' hotkey: progress must appear in the VERY
    //    frame of the keypress (ARCH_UI_013).
    zone_gate.reset_and_arm();
    t_ms += 20;
    shell.step_input(
        egui::Event::Key {
            key: egui::Key::B,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(t_ms),
    );
    assert_in_status_bar(&shell, "Fill all zones");

    zone_gate.wait_paused();
    t_ms += 20;
    let _ = shell.step_idle(Duration::from_millis(t_ms));
    assert_in_status_bar(&shell, "Fill all zones");
    zone_gate.release();
    t_ms = wait_for_job_clear(&mut shell, "Fill all zones", t_ms);
    assert!(
        !shell.visible_strings().join("\n").contains("Fill all zones"),
        "completed zone.fill_all still visible"
    );

    // 2. Real check.drc triggered via send_command: progress appears immediately and completes.
    drc_gate.reset_and_arm();
    shell.shell.state.send_command("check.drc", Params::new());
    t_ms += 20;
    shell.render_frame(Duration::from_millis(t_ms));
    assert_in_status_bar(&shell, "Running DRC");

    drc_gate.wait_paused();
    t_ms += 20;
    let _ = shell.step_idle(Duration::from_millis(t_ms));
    assert_in_status_bar(&shell, "Running DRC");
    drc_gate.release();
    t_ms = wait_for_job_clear(&mut shell, "Running DRC", t_ms);
    assert!(
        !shell.visible_strings().join("\n").contains("Running DRC"),
        "completed check.drc still visible"
    );

    // 3. Real connectivity pipeline stage (`pipeline:N:conn`) triggered by a board edit.
    conn_gate.reset_and_arm();
    shell
        .shell
        .state
        .send_command("zone.unfill_all", Params::new());
    conn_gate.wait_paused();
    t_ms += 20;
    let _ = shell.step_idle(Duration::from_millis(t_ms));
    assert_in_status_bar(&shell, "conn");
    conn_gate.release();
    t_ms = wait_for_job_clear(&mut shell, "conn", t_ms);
    assert!(
        !shell.visible_strings().join("\n").contains("conn"),
        "completed conn stage still visible"
    );

    // 4. Canvas-area board-load overlay (UIG-111).
    // Note: Real board.open parsing is not yet a scheduler job (deferred to T4.067).
    // This verifies the canvas-area overlay widget when a `board.load` job is active.
    assert_eq!(LongOpKind::from_key("board.load"), LongOpKind::BoardLoad);
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let h = shell.shell.state.jobs().spawn_titled(
        JobClass::Foreground,
        "board.load",
        "Loading board",
        move |ctx| {
            ctx.progress(1, 4);
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        },
    );
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    t_ms += 20;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(t_ms),
    );
    let canvas_rect = shell
        .shell
        .regions
        .canvas
        .expect("canvas region present");
    let title_on_canvas = shell
        .find_all_text_rects("Loading board")
        .into_iter()
        .any(|r| canvas_rect.contains(r.center()));
    assert!(
        title_on_canvas,
        "board load progress missing from canvas area"
    );
    let _ = release_tx.send(());
    let _ = h.recv_timeout(Duration::from_secs(2));
    let _ = wait_for_job_clear(&mut shell, "Loading board", t_ms);
}

// req: REQ_UI_256
#[test]
fn req_ui_256_cancel_each_long_operation() {
    let dir = TempDir::new("req256");
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, TWO_ZONES_PCB).unwrap();

    let zone_gate = Gate::new();
    let drc_gate = Gate::new();
    let conn_gate = Gate::new();

    let engine = build_gated_engine(
        &path,
        Some(zone_gate.clone()),
        Some(drc_gate.clone()),
        Some(conn_gate.clone()),
    );
    let mut shell =
        HeadlessShell::new_with_engine(engine, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    if let Some(km) = shell.shell.state.keymap_handle() {
        km.lock().bind_default(
            Context::Canvas,
            KeySequence::parse("B").unwrap(),
            "zone.fill_all",
        );
    }

    let mut t_ms = 100u64;

    // 1. Cancel real `zone.fill_all` (triggered via hotkey B).
    let rev_before = shell.shell.state.snapshot.as_ref().map(|s| s.rev);
    zone_gate.reset_and_arm();
    t_ms += 20;
    shell.step_input(
        egui::Event::Key {
            key: egui::Key::B,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(t_ms),
    );
    zone_gate.wait_paused();
    t_ms += 20;
    let _ = shell.step_idle(Duration::from_millis(t_ms));

    let cancel_rect = shell
        .find_text_rect("Cancel")
        .expect("Cancel button present for zone.fill_all");
    t_ms += 20;
    click_at(&mut shell, cancel_rect.center(), t_ms);
    t_ms += 20;
    shell.render_frame(Duration::from_millis(t_ms));
    assert!(
        shell.visible_strings().join("\n").contains("Cancelling"),
        "expected Cancelling… immediately after Cancel click: {}",
        shell.visible_strings().join("\n")
    );

    zone_gate.release();
    t_ms = wait_for_text(&mut shell, "Cancelled", t_ms);
    assert_eq!(
        shell.shell.state.snapshot.as_ref().map(|s| s.rev),
        rev_before,
        "board revision changed after cancelling zone.fill_all"
    );
    assert!(
        shell.visible_strings().join("\n").contains("Cancelled"),
        "status bar did not report Cancelled for zone.fill_all"
    );
    t_ms = wait_for_job_clear(&mut shell, "Fill all zones", t_ms);

    // 2. Cancel real `check.drc` (triggered via send_command).
    let rev_before = shell.shell.state.snapshot.as_ref().map(|s| s.rev);
    drc_gate.reset_and_arm();
    shell.shell.state.send_command("check.drc", Params::new());
    t_ms += 20;
    shell.render_frame(Duration::from_millis(t_ms));
    drc_gate.wait_paused();
    t_ms += 20;
    let _ = shell.step_idle(Duration::from_millis(t_ms));

    let cancel_rect = shell
        .find_text_rect("Cancel")
        .expect("Cancel button present for check.drc");
    t_ms += 20;
    click_at(&mut shell, cancel_rect.center(), t_ms);
    t_ms += 20;
    shell.render_frame(Duration::from_millis(t_ms));
    assert!(
        shell.visible_strings().join("\n").contains("Cancelling"),
        "expected Cancelling… immediately after Cancel click: {}",
        shell.visible_strings().join("\n")
    );

    drc_gate.release();
    t_ms = wait_for_text(&mut shell, "Cancelled", t_ms);
    assert_eq!(
        shell.shell.state.snapshot.as_ref().map(|s| s.rev),
        rev_before,
        "board revision changed after cancelling check.drc"
    );
    assert!(
        shell.visible_strings().join("\n").contains("Cancelled"),
        "status bar did not report Cancelled for check.drc"
    );
    t_ms = wait_for_job_clear(&mut shell, "Running DRC", t_ms);

    // 3. Cancel real `pipeline:N:conn` and verify a subsequent connectivity query reruns it
    //    instead of stalling for 30s.
    conn_gate.reset_and_arm();
    shell
        .shell
        .state
        .send_command("zone.fill_all", Params::new());
    conn_gate.wait_paused();
    t_ms += 20;
    let _ = shell.step_idle(Duration::from_millis(t_ms));

    let cancel_rect = shell
        .find_text_rect("Cancel")
        .expect("Cancel button present for conn stage");
    t_ms += 20;
    click_at(&mut shell, cancel_rect.center(), t_ms);
    conn_gate.release();
    t_ms = wait_for_text(&mut shell, "Cancelled", t_ms);
    assert!(
        shell.visible_strings().join("\n").contains("Cancelled"),
        "status bar did not report Cancelled for conn stage"
    );
    let _ = wait_for_job_clear(&mut shell, "conn", t_ms);

    // Now run a real connectivity query; it must rerun `conn` and succeed promptly (no 30s stall).
    let t_query = Instant::now();
    let reply = shell
        .shell
        .state
        .handle
        .invoke_wait("query.unrouted", Params::new());
    assert!(
        !reply.is_error,
        "connectivity query failed after cancel: {}",
        reply.text
    );
    assert!(
        t_query.elapsed() < Duration::from_secs(5),
        "connectivity query stalled after cancelling conn stage: {:?}",
        t_query.elapsed()
    );
}
