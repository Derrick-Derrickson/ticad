use std::time::{Duration, Instant};
use ticad_ui::app::HeadlessShell;
use ticad_ui::latency::LatencyReport;
use ticad_ui::present::select_present_mode;
use ticad_ui::Live;

// Infrastructure test, no requirement (T2.030 / UIG-106: synthetic events reach probe from receipt to present and write stage-1 report).
#[test]
fn shell_events_reach_probe_from_receipt_to_present() {
    let mut shell = HeadlessShell::new(None, [1024, 720]).expect("headless shell starts");
    shell.render_initial();
    shell.shell.latency.set_overlay_visible(true);

    let events = [
        egui::Event::PointerMoved(egui::pos2(200.0, 200.0)),
        egui::Event::PointerMoved(egui::pos2(240.0, 220.0)),
        egui::Event::Key {
            key: egui::Key::G,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Key {
            key: egui::Key::G,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];

    let mut step_bounds_ns = Vec::with_capacity(events.len());
    for (i, event) in events.into_iter().enumerate() {
        let step_start = Instant::now();
        let presented = shell.step_input(event, Duration::from_millis(100 + (i as u64) * 16));
        let step_elapsed_ns = step_start.elapsed().as_nanos() as u64;
        assert!(presented, "synthetic input event {i} must present a frame");
        step_bounds_ns.push(step_elapsed_ns);
    }

    let latencies = shell.shell.latency.probe().latencies();
    assert_eq!(latencies.len(), 4, "every synthetic input must be recorded");
    for (i, (&ns, &bound_ns)) in latencies.iter().zip(&step_bounds_ns).enumerate() {
        assert!(
            ns > 0 && ns <= bound_ns,
            "event {i} latency {ns} ns must be strictly positive (receipt before present) and within step elapsed {bound_ns} ns"
        );
    }

    let report = shell.shell.latency.report();
    assert_eq!(report.events, 4);
    assert_eq!(report.dropped, 0);
    assert_eq!(report.histogram.iter().sum::<u64>(), 4);
    assert_eq!(
        report.max_ns,
        *latencies.iter().max().unwrap(),
        "report max_ns must match the maximum recorded latency"
    );

    // Debug overlay renders the latency summary and histogram when enabled.
    let has_overlay = shell
        .visible_strings()
        .iter()
        .any(|s| s.contains("Latency") && s.contains("max"));
    assert!(
        has_overlay,
        "debug overlay text should be visible in frame: {:?}",
        shell.visible_strings()
    );

    // Stage 1 report format round-trip to disk and clean up temp file.
    let path = std::env::temp_dir().join(format!(
        "ticad-ui-latency-probe-{}.txt",
        std::process::id()
    ));
    shell
        .shell
        .latency
        .write_report(&path)
        .expect("write latency report");
    let text = std::fs::read_to_string(&path).expect("read latency report");
    let _ = std::fs::remove_file(&path);

    assert!(text.starts_with("ticad-report 1 latency\n"));
    let parsed = LatencyReport::parse(&text).expect("parse stage-1 latency report");
    assert_eq!(parsed, report);
}

// Infrastructure test, no requirement (T2.030 / UIG-109: lowest-latency present mode preference order).
#[test]
fn present_mode_preference_order() {
    use wgpu::PresentMode;

    // 1. Mailbox is preferred over Immediate and Fifo regardless of driver listing order.
    let sel = select_present_mode(&[PresentMode::Fifo, PresentMode::Immediate, PresentMode::Mailbox]);
    assert_eq!(sel.mode, PresentMode::Mailbox);
    assert_eq!(sel.desired_maximum_frame_latency, 1);

    let sel_rev = select_present_mode(&[PresentMode::Mailbox, PresentMode::Fifo]);
    assert_eq!(sel_rev.mode, PresentMode::Mailbox);
    assert_eq!(sel_rev.desired_maximum_frame_latency, 1);

    // 2. Immediate is chosen when Mailbox is absent.
    let sel = select_present_mode(&[PresentMode::Fifo, PresentMode::Immediate]);
    assert_eq!(sel.mode, PresentMode::Immediate);
    assert_eq!(sel.desired_maximum_frame_latency, 1);

    // 3. Fifo with frame latency 1 is the fallback when neither Mailbox nor Immediate is offered.
    let sel = select_present_mode(&[PresentMode::FifoRelaxed, PresentMode::Fifo]);
    assert_eq!(sel.mode, PresentMode::Fifo);
    assert_eq!(sel.desired_maximum_frame_latency, 1);

    let sel_empty = select_present_mode(&[]);
    assert_eq!(sel_empty.mode, PresentMode::Fifo);
    assert_eq!(sel_empty.desired_maximum_frame_latency, 1);
}

// Infrastructure test, no requirement (T2.030 / ARCH_UI_001: debug histogram overlay enabled via Live config / --latency-overlay).
#[test]
fn latency_overlay_enabled_via_live_config() {
    let mut default_shell = HeadlessShell::new(None, [1024, 720]).expect("headless shell starts");
    default_shell.render_initial();
    assert!(!default_shell.shell.latency.overlay_visible());
    assert!(
        !default_shell
            .visible_strings()
            .iter()
            .any(|s| s.contains("Latency:") && s.contains("max")),
        "overlay should be hidden by default"
    );

    let mut overlay_shell = HeadlessShell::new_with_live(
        None,
        [1024, 720],
        Live {
            latency_overlay: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts with latency_overlay");
    overlay_shell.render_initial();
    assert!(overlay_shell.shell.latency.overlay_visible());
    assert!(
        overlay_shell
            .visible_strings()
            .iter()
            .any(|s| s.contains("Latency:") && s.contains("max")),
        "debug overlay text should be visible when enabled via Live::latency_overlay: {:?}",
        overlay_shell.visible_strings()
    );
}
