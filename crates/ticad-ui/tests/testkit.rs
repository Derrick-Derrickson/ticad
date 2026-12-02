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
