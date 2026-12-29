//! The Performance preferences page lists the graphics adapters by name (T3.079, REQ_UI_298).

mod common;

// req: REQ_UI_298
#[test]
fn req_ui_298_performance_page_lists_adapters_by_name() {
    let adapters = ticad_gpu::GpuPool::enumerate_adapters();
    if adapters.is_empty() {
        assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
        return;
    }
    let mut kit = common::start_shell([1024, 720]);
    kit.shell_mut().preferences.open_page("Performance");
    kit.settle();
    // The adapters are read on a background thread; the page shows them in a later frame.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let names = |kit: &ticad_ui::testkit::UiTestKit| -> Vec<String> { kit.widget_tree().into_iter().filter_map(|n| n.name).collect() };
    // Each adapter has one line: its name, then its role.
    let roles = ["draws the window", "computes", "draws the window and computes between frames", "not used"];
    let listed = |seen: &[String], name: &str| seen.iter().any(|n| roles.iter().any(|r| *n == format!("{name} — {r}")));
    loop {
        // An input event forces a frame, which picks up the adapters once they are read.
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(5.0, 5.0)));
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(6.0, 6.0)));
        let seen = names(&kit);
        if adapters.iter().all(|a| listed(&seen, &a.info.name)) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "adapters not listed by name; visible: {seen:?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The window's frames raise the gate that compute on a shared device waits for.
    assert!(ticad_gpu::FrameGate::global().has_drawn(), "no frame went through the compute gate");
    let seen = names(&kit);
    // The page says what needs a restart.
    assert!(seen.iter().any(|n| n.contains("next time ticad starts")), "restart note missing: {seen:?}");
}

// Infrastructure test, no requirement (T3.079: a screenshot waits for the adapter list).
#[test]
fn performance_page_counts_as_pending_until_the_adapters_are_listed() {
    let adapters = ticad_gpu::GpuPool::enumerate_adapters();
    let mut shell = ticad_ui::testkit::catalogue::registry_shell().expect("headless shell starts on lavapipe");
    shell.render_initial();
    shell.shell.preferences.open_page("Performance");
    shell.step_inputs(Vec::new(), std::time::Duration::from_millis(100));
    // Only idle ticks from here, as when the screenshot catalogue settles.
    let start = std::time::Instant::now();
    let mut time = 100;
    while shell.is_panel_fetch_pending() {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "the adapter list never arrived");
        time += 16;
        shell.step_idle(std::time::Duration::from_millis(time));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let seen = shell.visible_strings();
    for adapter in &adapters {
        assert!(
            seen.iter().any(|n| n.starts_with(&format!("{} — ", adapter.info.name))),
            "{} not listed once nothing is pending: {seen:?}",
            adapter.info.name
        );
    }
}

// req: REQ_UI_298
#[test]
fn req_ui_298_changed_render_adapter_says_restart_until_restored() {
    let mut shell = ticad_ui::testkit::catalogue::registry_shell().expect("headless shell starts on lavapipe");
    shell.render_initial();
    let prefs = shell.shell.state.prefs_handle().expect("preferences").clone();
    let choose = |name: &str| prefs.set("gpu.render_adapter", ticad_edit::prefs::PrefValue::String(name.into())).expect("set");
    // Two passes: the first reads the preference, the second draws what it said.
    let mut time = 0;
    let mut restart = |shell: &mut ticad_ui::app::HeadlessShell| -> (Vec<String>, bool) {
        for x in [5.0, 6.0] {
            time += 100;
            shell.step_inputs(vec![egui::Event::PointerMoved(egui::pos2(x, x))], std::time::Duration::from_millis(time));
        }
        let kept = shell.shell.state.messages.messages();
        let kept = kept.iter().filter(|m| m.text.contains("next time ticad starts")).map(|m| m.text.clone()).collect();
        let painted = shell.visible_strings().iter().any(|n| n.contains("next time ticad starts"));
        (kept, painted)
    };
    assert_eq!(restart(&mut shell), (Vec::new(), false), "nothing changed yet");

    choose("Other adapter");
    let (shown, painted) = restart(&mut shell);
    assert_eq!(shown.len(), 1, "one restart message: {shown:?}");
    assert!(shown[0].contains("Other adapter"), "{shown:?}");
    assert!(painted, "the message bar shows the restart message");

    // Another choice replaces the message.
    choose("Third adapter");
    let (shown, _) = restart(&mut shell);
    assert_eq!(shown.len(), 1, "one restart message: {shown:?}");
    assert!(shown[0].contains("Third adapter"), "{shown:?}");

    choose("");
    assert_eq!(restart(&mut shell), (Vec::new(), false), "restoring the old value dismisses the message");
}
