use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use ticad_core::jobs::JobClass;
use ticad_ui::app::HeadlessShell;
use ticad_ui::progress::LongOpKind;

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
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(270));
        t_ms += 270;
        let _ = shell.step_idle(Duration::from_millis(t_ms));
        if !shell.visible_strings().join("\n").contains(title) {
            return t_ms;
        }
    }
    t_ms
}

// req: REQ_UI_255
#[test]
fn req_ui_255_progress_for_fill_drc_load_connectivity() {
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    let cases = [
        ("zone.fill_all", "Fill all zones", LongOpKind::ZoneFill),
        ("check.drc", "Running DRC", LongOpKind::Drc),
        ("board.load", "Loading board", LongOpKind::BoardLoad),
        ("pipeline:1:conn", "Updating connectivity", LongOpKind::Connectivity),
    ];

    let mut t_ms = 100u64;
    for (key, title, expected_kind) in cases {
        assert_eq!(LongOpKind::from_key(key), expected_kind);

        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let job_handle = shell.shell.state.jobs().spawn_titled(
            JobClass::Foreground,
            key,
            title,
            move |ctx| {
                ctx.progress(1, 4);
                let _ = started_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                ctx.progress(4, 4);
            },
        );
        started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("job started");

        // Progress appears in the very frame of the input.
        t_ms += 20;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(t_ms),
        );

        let texts = shell.visible_strings().join("\n");
        assert!(
            texts.contains(title),
            "job title {title:?} missing from frame: {texts}"
        );
        assert!(
            texts.contains("1/4"),
            "job progress 1/4 missing for {title:?}: {texts}"
        );
        assert!(
            shell.find_text_rect("Cancel").is_some(),
            "Cancel button missing for {title:?}"
        );

        // Status bar rect contains the job title.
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

        // Board load also shows progress on the canvas area (UIG-111).
        if expected_kind.is_board_load() {
            let canvas_rect = shell
                .shell
                .regions
                .canvas
                .expect("canvas region present");
            let title_on_canvas = shell
                .find_all_text_rects(title)
                .into_iter()
                .any(|r| canvas_rect.contains(r.center()));
            assert!(
                title_on_canvas,
                "board load progress missing from canvas area"
            );
        }

        let _ = release_tx.send(());
        let _ = job_handle.recv_timeout(Duration::from_secs(2));
        t_ms = wait_for_job_clear(&mut shell, title, t_ms);
        let after = shell.visible_strings().join("\n");
        assert!(
            !after.contains(title),
            "completed job {title:?} still visible: {after}"
        );
    }

    // UIG-112: desktop notification only when window is not focused.
    let _ = shell.shell.state.drain_desktop_notifications();

    // Focused: no notification.
    shell.step_input(
        egui::Event::WindowFocused(true),
        Duration::from_millis(t_ms + 20),
    );
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let h1 = shell.shell.state.jobs().spawn_titled(
        JobClass::Foreground,
        "check.drc",
        "Running DRC",
        move |_| {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        },
    );
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    t_ms += 40;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(12.0, 12.0)),
        Duration::from_millis(t_ms),
    );
    let _ = release_tx.send(());
    let _ = h1.recv_timeout(Duration::from_secs(2));
    t_ms = wait_for_job_clear(&mut shell, "Running DRC", t_ms);
    assert!(
        shell.shell.state.drain_desktop_notifications().is_empty(),
        "focused window should not emit desktop notification"
    );

    // Unfocused: emits one desktop notification when finished.
    shell.step_input(
        egui::Event::WindowFocused(false),
        Duration::from_millis(t_ms + 20),
    );
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let h2 = shell.shell.state.jobs().spawn_titled(
        JobClass::Foreground,
        "zone.fill_all",
        "Fill all zones",
        move |_| {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        },
    );
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    t_ms += 40;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(14.0, 14.0)),
        Duration::from_millis(t_ms),
    );
    let _ = release_tx.send(());
    let _ = h2.recv_timeout(Duration::from_secs(2));
    let _ = wait_for_job_clear(&mut shell, "Fill all zones", t_ms);
    let notes = shell.shell.state.drain_desktop_notifications();
    assert_eq!(
        notes.len(),
        1,
        "unfocused window should emit one desktop notification"
    );
    assert_eq!(notes[0].key, "zone.fill_all");
}

// req: REQ_UI_256
#[test]
fn req_ui_256_cancel_each_long_operation() {
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    let rev_before = shell.shell.state.snapshot.as_ref().map(|s| s.rev);

    let cases = [
        ("zone.fill_all", "Fill all zones"),
        ("check.drc", "Running DRC"),
        ("board.load", "Loading board"),
        ("pipeline:1:conn", "Updating connectivity"),
    ];

    let mut t_ms = 100u64;
    for (key, title) in cases {
        let observed_cancel = Arc::new(AtomicBool::new(false));
        let observed_cancel_bg = observed_cancel.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let job_handle = shell.shell.state.jobs().spawn_titled(
            JobClass::Foreground,
            key,
            title,
            move |ctx| {
                ctx.progress(1, 5);
                let _ = started_tx.send(());
                while !ctx.cancelled() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                observed_cancel_bg.store(true, Ordering::Release);
                let _ = done_tx.send(());
            },
        );
        started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("job started");

        t_ms += 20;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(t_ms),
        );

        let cancel_rect = shell
            .find_text_rect("Cancel")
            .expect("Cancel button rect present");
        t_ms += 20;
        click_at(&mut shell, cancel_rect.center(), t_ms);
        t_ms += 30;
        let _ = shell.step_idle(Duration::from_millis(t_ms));

        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("cancelled job should exit promptly");
        let _ = job_handle.recv_timeout(Duration::from_secs(2));
        assert!(
            observed_cancel.load(Ordering::Acquire),
            "job {key} did not observe cancellation"
        );

        assert_eq!(
            shell.shell.state.snapshot.as_ref().map(|s| s.rev),
            rev_before,
            "board revision changed after cancelling {key}"
        );

        let texts = shell.visible_strings().join("\n");
        assert!(
            texts.contains("Cancelled"),
            "status bar did not report cancellation for {key}: {texts}"
        );

        t_ms = wait_for_job_clear(&mut shell, title, t_ms);
    }
}
