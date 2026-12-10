use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticad_core::Snapshot;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::Board;
use ticad_ui::app::HeadlessShell;
use ticad_ui::status::StatusBarEvent;
use ticad_ui::status_unrouted::unrouted_count_from_snapshot;

const THREE_PAD_SIG_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1"))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 20)
    (property "Reference" "R1" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-1")))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-2") (at 20 20)
    (property "Reference" "R2" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-2")))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-3") (at 35 20)
    (property "Reference" "R3" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-3")))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad-ui-status-unrouted-{name}-{}-{}",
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

fn wait_for_unrouted(
    shell: &mut HeadlessShell,
    expected: usize,
    timeout: Duration,
    t_ms: &mut u64,
) -> String {
    let needle = format!("Unrouted: {expected}");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        *t_ms += 50;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(*t_ms),
        );
        let texts = shell.visible_strings().join("\n");
        if shell.shell.state.status.unrouted_count == Some(expected) && texts.contains(&needle) {
            return texts;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    shell.visible_strings().join("\n")
}

fn wait_for_command_reply(shell: &mut HeadlessShell, cmd_id: &str, timeout: Duration, t_ms: &mut u64) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        if shell
            .shell
            .state
            .log
            .iter()
            .any(|line| line.contains(cmd_id))
        {
            return;
        }
        *t_ms += 25;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(*t_ms),
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn click_at(shell: &mut HeadlessShell, pos: egui::Pos2, t_ms: &mut u64) {
    *t_ms += 20;
    shell.step_input(egui::Event::PointerMoved(pos), Duration::from_millis(*t_ms));
    *t_ms += 16;
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
}

// req: REQ_RUL_104
#[test]
fn req_rul_104_unrouted_count_updates_after_each_edit() {
    let dir = TempDir::new("edit-undo");
    let pcb = dir.0.join("three_pads.kicad_pcb");
    std::fs::write(&pcb, THREE_PAD_SIG_PCB).unwrap();

    let mut shell = HeadlessShell::new(Some(pcb), [1280, 720]).expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    // Initial board has 3 pads on SIG -> 2 unrouted connections.
    let texts = wait_for_unrouted(&mut shell, 2, Duration::from_secs(5), &mut t_ms);
    assert!(
        texts.contains("Unrouted: 2"),
        "expected initial 'Unrouted: 2' in status bar, got:\n{texts}"
    );

    // Route one connection (R1.1 at 10,20 to R2.1 at 20,20) by commands.
    shell.shell.state.send_command(
        "route.begin",
        Params::new()
            .text("from", "10,20")
            .text("layer", "F.Cu")
            .text("net", "SIG"),
    );
    shell.shell.state.send_command(
        "route.to",
        Params::new().text("x", "20mm").text("y", "20mm"),
    );
    shell.shell.state.send_command("route.commit", Params::new());

    let texts = wait_for_unrouted(&mut shell, 1, Duration::from_secs(5), &mut t_ms);
    assert!(
        texts.contains("Unrouted: 1"),
        "expected 'Unrouted: 1' after routing one connection, got:\n{texts}\nlog: {:?}",
        shell.shell.state.log
    );
    assert_eq!(shell.shell.state.status.unrouted_count, Some(1));

    // Undo restores the unrouted count to 2.
    shell.shell.state.send_command("edit.undo", Params::new());
    let texts = wait_for_unrouted(&mut shell, 2, Duration::from_secs(5), &mut t_ms);
    assert!(
        texts.contains("Unrouted: 2"),
        "expected 'Unrouted: 2' after undo, got:\n{texts}"
    );
    assert_eq!(shell.shell.state.status.unrouted_count, Some(2));
}

#[test]
fn clicking_unrouted_status_dispatches_next_unrouted() {
    let dir = TempDir::new("click");
    let pcb = dir.0.join("three_pads.kicad_pcb");
    std::fs::write(&pcb, THREE_PAD_SIG_PCB).unwrap();

    let mut shell = HeadlessShell::new(Some(pcb), [1280, 720]).expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    let _ = wait_for_unrouted(&mut shell, 2, Duration::from_secs(5), &mut t_ms);
    shell.shell.state.drain_status_events();
    shell.shell.state.log.clear();

    // Find the "Unrouted: 2" button in the status bar and click it.
    let rect = shell
        .find_text_rect("Unrouted: 2")
        .expect("Unrouted: 2 button rect in status bar");
    click_at(&mut shell, rect.center(), &mut t_ms);

    let events = shell.shell.state.drain_status_events();
    assert!(
        events.contains(&StatusBarEvent::NextUnrouted),
        "expected StatusBarEvent::NextUnrouted, got {events:?}"
    );

    // Clicking must attempt to invoke `inspect.next_unrouted` (logged even before T2.153 registers it).
    wait_for_command_reply(&mut shell, "inspect.next_unrouted", Duration::from_secs(2), &mut t_ms);
    assert!(
        shell
            .shell
            .state
            .log
            .iter()
            .any(|line| line.contains("inspect.next_unrouted")),
        "expected inspect.next_unrouted command invocation in log: {:?}",
        shell.shell.state.log
    );
}

#[test]
fn unrouted_count_reads_snapshot_without_ui_computation() {
    let snap = Snapshot::new(1, Arc::new(Board::default()));
    assert_eq!(unrouted_count_from_snapshot(&snap), None);

    let dir = TempDir::new("snapshot-only");
    let pcb = dir.0.join("three_pads.kicad_pcb");
    std::fs::write(&pcb, THREE_PAD_SIG_PCB).unwrap();
    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    let _ = eng.connectivity().unwrap();
    let snap_with_conn = eng.snapshot().unwrap();
    assert_eq!(unrouted_count_from_snapshot(&snap_with_conn), Some(2));
}
