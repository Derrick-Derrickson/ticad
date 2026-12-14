mod common;

use common::{CompareTolerance, DeviceKind, UiTestKit};

fn install_test_menubar(kit: &mut UiTestKit) {
    kit.shell_mut().set_menubar(Box::new(|ui, _state| {
        ui.horizontal(|ui| {
            ui.menu_button("File", |ui| {
                let _ = ui.button("Open...");
                let _ = ui.button("Save");
            });
            ui.menu_button("Edit", |ui| {
                let _ = ui.button("Undo");
            });
        });
    }));
}

// Infrastructure test, no requirement (T2.029: click a menu by name, assert the opened menu in the tree).
#[test]
fn testkit_drives_shell() {
    let mut kit = common::start_with_corpus("microwave/microwave.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    assert_eq!(
        kit.adapter_kind(),
        DeviceKind::Software,
        "UiTestKit must run on the software (lavapipe) adapter, got {}",
        kit.adapter_name()
    );
    install_test_menubar(&mut kit);
    kit.render_initial();

    assert!(
        kit.find_by_name("File").is_some(),
        "File menu button must appear in the accessible widget tree"
    );
    assert!(
        kit.find_by_name("Open...").is_none(),
        "Open... menu item must not be in the tree before clicking File"
    );

    kit.click_by_name("File").expect("click File menu");

    assert!(
        kit.find_by_name("Open...").is_some(),
        "Open... menu item must appear in the accessible widget tree after clicking File"
    );
    assert!(
        kit.find_by_name("Save").is_some(),
        "Save menu item must appear in the accessible widget tree after clicking File"
    );
}

// Infrastructure test, no requirement (T2.029: screenshot region comparison detects UI changes).
#[test]
fn screenshot_compare_detects_change() {
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    assert_eq!(
        kit.adapter_kind(),
        DeviceKind::Software,
        "UiTestKit must run on the software (lavapipe) adapter, got {}",
        kit.adapter_name()
    );
    install_test_menubar(&mut kit);
    kit.render_initial();

    // Small region covering the top-left menubar and the area where the File menu opens.
    let region = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(160.0, 120.0));
    let golden_shot = kit.screenshot_region(region);

    let temp_dir = std::env::temp_dir().join(format!(
        "ticad-ui-testkit-golden-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    let golden_file = temp_dir.join("menu_closed.png");
    std::fs::write(&golden_file, golden_shot.to_png()).unwrap();

    let tol = CompareTolerance {
        max_channel_diff: 2,
        max_diff_fraction: 0.005,
    };

    // Re-render a frame with pointer movement outside the watched region so we compare
    // two distinct renders of the same visual state rather than the same framebuffer.
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(640.0, 400.0)));
    kit.settle();

    let same = kit
        .compare_region_with_golden(region, &golden_file, &tol)
        .expect("compare unchanged region");
    assert!(
        same.matches,
        "unchanged region must match golden: {same:?}"
    );

    // Open the File menu, changing pixels inside the watched region.
    kit.click_by_name("File").expect("click File menu");

    let changed = kit
        .compare_region_with_golden(region, &golden_file, &tol)
        .expect("compare changed region");
    assert!(
        !changed.matches && changed.differing_pixels > 0,
        "opening File menu must be detected as a screenshot region change: {changed:?}"
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

// Infrastructure test, no requirement (T2.598: UiTestKit honours TICAD_GPU, defaulting to software).
#[test]
fn testkit_honours_ticad_gpu() {
    if let Ok(mode) = std::env::var("TICAD_TESTKIT_GPU_PROBE") {
        let state_dir = std::env::temp_dir().join(format!(
            "ticad-ui-testkit-gpu-probe-{mode}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&state_dir);
        std::fs::create_dir_all(&state_dir).unwrap();

        match mode.as_str() {
            "unset" | "software" => {
                let kit = UiTestKit::new(None, UiTestKit::DEFAULT_SIZE)
                    .unwrap_or_else(|e| panic!("UiTestKit::new failed in mode {mode}: {e}"));
                assert_eq!(
                    kit.adapter_kind(),
                    DeviceKind::Software,
                    "expected software adapter in mode {mode}, got {}",
                    kit.adapter_name()
                );
                drop(kit);

                let kit = UiTestKit::with_state_dir(
                    None,
                    UiTestKit::DEFAULT_SIZE,
                    state_dir.clone(),
                )
                .unwrap_or_else(|e| panic!("UiTestKit::with_state_dir failed in mode {mode}: {e}"));
                assert_eq!(
                    kit.adapter_kind(),
                    DeviceKind::Software,
                    "expected software adapter in mode {mode} (with_state_dir), got {}",
                    kit.adapter_name()
                );
            }
            "unknown" => {
                let err_new = match UiTestKit::new(None, UiTestKit::DEFAULT_SIZE) {
                    Ok(k) => panic!(
                        "UiTestKit::new with unknown TICAD_GPU unexpectedly succeeded on {}",
                        k.adapter_name()
                    ),
                    Err(e) => e.to_string(),
                };
                assert!(
                    err_new.contains("nonexistent-gpu-adapter-t2598"),
                    "expected clear error naming the unknown adapter, got: {err_new}"
                );

                let err_state = match UiTestKit::with_state_dir(
                    None,
                    UiTestKit::DEFAULT_SIZE,
                    state_dir.clone(),
                ) {
                    Ok(k) => panic!(
                        "UiTestKit::with_state_dir with unknown TICAD_GPU unexpectedly succeeded on {}",
                        k.adapter_name()
                    ),
                    Err(e) => e.to_string(),
                };
                assert!(
                    err_state.contains("nonexistent-gpu-adapter-t2598"),
                    "expected clear error naming the unknown adapter, got: {err_state}"
                );
            }
            other => panic!("unexpected TICAD_TESTKIT_GPU_PROBE mode: {other}"),
        }

        let _ = std::fs::remove_dir_all(&state_dir);
        return;
    }

    let exe = std::env::current_exe().expect("current test binary path");
    for (mode, gpu_val) in [
        ("unset", None),
        ("software", Some("software")),
        ("unknown", Some("nonexistent-gpu-adapter-t2598")),
    ] {
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("--exact")
            .arg("testkit_honours_ticad_gpu")
            .arg("--nocapture")
            .env("TICAD_TESTKIT_GPU_PROBE", mode);
        match gpu_val {
            Some(v) => {
                cmd.env("TICAD_GPU", v);
            }
            None => {
                cmd.env_remove("TICAD_GPU");
            }
        }
        let out = cmd
            .output()
            .unwrap_or_else(|e| panic!("spawn probe {mode}: {e}"));
        assert!(
            out.status.success(),
            "probe {mode} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
