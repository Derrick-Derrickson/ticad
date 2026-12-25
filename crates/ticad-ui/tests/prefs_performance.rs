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
    loop {
        // An input event forces a frame, which picks up the adapters once they are read.
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(5.0, 5.0)));
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(6.0, 6.0)));
        let seen = names(&kit);
        if adapters.iter().all(|a| seen.iter().any(|n| n == &a.info.name)) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "adapters not listed by name; visible: {seen:?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The window's frames raise the gate that compute on a shared device waits for.
    assert!(ticad_gpu::FrameGate::global().has_drawn(), "no frame went through the compute gate");
    let seen = names(&kit);
    // Each adapter has a role beside its name, and the page says what needs a restart.
    assert!(seen.iter().any(|n| n.contains("next time ticad starts")), "restart note missing: {seen:?}");
    assert!(seen.iter().any(|n| n == "not used" || n == "computes" || n == "draws the window" || n.starts_with("draws the window and")), "no adapter role shown: {seen:?}");
}
