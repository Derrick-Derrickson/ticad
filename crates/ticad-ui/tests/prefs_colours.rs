mod common;

use egui::accesskit::Role;
use std::path::PathBuf;
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::registry::Registry;
use ticad_edit::view::ViewportSize;
use ticad_model::units::Point;
use ticad_model::LayerId;

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_temp_dir(tag: &str) -> TempDirGuard {
    let dir = std::env::temp_dir().join(format!(
        "ticad-prefs-colours-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    TempDirGuard(dir)
}

fn exec(kit: &ticad_ui::testkit::UiTestKit, line: &str) {
    let r = ticad_dsl::exec_line(&mut &kit.shell().state.handle, line).expect("exec tl");
    assert!(!r.reply.is_error, "tl '{line}' failed: {}", r.reply.text);
}

fn click_pos(kit: &mut ticad_ui::testkit::UiTestKit, pos: egui::Pos2) {
    kit.feed_events(vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    kit.settle();
}

fn replace_text_and_commit(kit: &mut ticad_ui::testkit::UiTestKit, text: &str) {
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text(text.to_owned()),
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    kit.settle();
}

fn find_node(
    kit: &ticad_ui::testkit::UiTestKit,
    role: Role,
    name: &str,
) -> ticad_ui::testkit::AccessibleNode {
    kit.widget_tree()
        .into_iter()
        .find(|n| n.role == role && n.name.as_deref() == Some(name) && n.bounds.is_some())
        .unwrap_or_else(|| {
            let names: Vec<_> = kit
                .widget_tree()
                .into_iter()
                .filter_map(|n| n.name.map(|s| format!("{:?}:{s}", n.role)))
                .collect();
            panic!("node ({role:?}, '{name}') not found; visible={names:?}");
        })
}

fn sample_board_rgba(kit: &mut ticad_ui::testkit::UiTestKit, x_mm: f64, y_mm: f64) -> [u8; 4] {
    let canvas_rect = kit.regions().canvas.expect("canvas region present");
    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let sp = kit
        .shell()
        .state
        .editor
        .view
        .board_to_screen(Point::mm(x_mm, y_mm), viewport);
    let pos = egui::pos2(
        canvas_rect.min.x + sp.x as f32,
        canvas_rect.min.y + sp.y as f32,
    );
    let shot = kit.screenshot();
    let x = (pos.x.round() as u32).min(shot.width.saturating_sub(1));
    let y = (pos.y.round() as u32).min(shot.height.saturating_sub(1));
    shot.pixel(x, y)
}

fn current_theme_name(kit: &ticad_ui::testkit::UiTestKit) -> String {
    let disp = kit.shell().state.handle.dispatcher().expect("dispatcher");
    let reg = disp.as_any().downcast_ref::<Registry>().expect("Registry");
    reg.appearance().theme_name()
}

fn resolve_theme(kit: &ticad_ui::testkit::UiTestKit, name: &str) -> Option<CanvasTheme> {
    let disp = kit.shell().state.handle.dispatcher().expect("dispatcher");
    let reg = disp.as_any().downcast_ref::<Registry>().expect("Registry");
    reg.theme_store().resolve(name)
}

// req: REQ_UI_089
#[test]
fn req_ui_089_edit_theme_in_colours_page() {
    let temp = make_temp_dir("edit");
    let pcb_path = temp.0.join("board.kicad_pcb");
    let export_path = temp.0.join("exported-theme.toml");
    let theme_name = format!("my-custom-dark-{}", std::process::id());

    let mut kit = common::start_shell([1280, 860]);
    exec(&kit, &format!("board.new path=\"{}\"", pcb_path.display()));
    exec(&kit, "outline 0,0 40,30");
    exec(&kit, "route.begin 10,10 F.Cu 3.0mm");
    exec(&kit, "route.to 30 10");
    exec(&kit, "route.commit");
    exec(&kit, "view.zoom_fit_board");
    kit.settle();

    // Hide grid so sampled pixel reflects F.Cu track colour directly.
    exec(&kit, "view.grid off");
    kit.settle();

    // Verify built-in standard-dark is active and sample F.Cu track pixel before editing.
    assert_eq!(current_theme_name(&kit), "standard-dark");
    let builtin_fcu_before = CanvasTheme::standard_dark().layer_color(LayerId::F_CU);
    let px_before = sample_board_rgba(&mut kit, 20.0, 10.0);
    assert!(
        px_before[0] > px_before[1] && px_before[0] > 120,
        "Expected red F.Cu track pixel before edit, got {px_before:?}"
    );

    // Open Preferences -> Colours page via Settings menu.
    kit.click_by_name("Settings")
        .expect("open Settings menu");
    kit.click_by_name("Configure ticad…")
        .expect("click Configure ticad…");
    let colours_page_btn = find_node(&kit, Role::Button, "Colours");
    click_pos(&mut kit, colours_page_btn.bounds.unwrap().center());

    // Swatches must carry the layer name, not colour alone.
    let _fcu_swatch = find_node(&kit, Role::Button, "Colour swatch for F.Cu");

    // Duplicate standard-dark into a new user theme.
    let dup_input = find_node(&kit, Role::TextInput, "New theme name");
    click_pos(&mut kit, dup_input.bounds.unwrap().center());
    replace_text_and_commit(&mut kit, &theme_name);

    let dup_btn = find_node(&kit, Role::Button, "Duplicate Theme");
    click_pos(&mut kit, dup_btn.bounds.unwrap().center());

    assert_eq!(
        current_theme_name(&kit),
        theme_name,
        "Duplicating a theme should create and activate the user theme"
    );

    // Edit F.Cu colour in the user theme to bright green (#12E034).
    let fcu_hex = find_node(&kit, Role::TextInput, "Colour hex for F.Cu");
    click_pos(&mut kit, fcu_hex.bounds.unwrap().center());
    replace_text_and_commit(&mut kit, "#12E034");

    let edited_theme = resolve_theme(&kit, &theme_name).expect("user theme exists");
    assert_eq!(edited_theme.layer_color(LayerId::F_CU).to_hex(), "#12E034");

    // Close preferences so the canvas track at (20, 10) is unobstructed, then sample pixel.
    let close_btn = find_node(&kit, Role::Button, "Close");
    click_pos(&mut kit, close_btn.bounds.unwrap().center());

    let px_after = sample_board_rgba(&mut kit, 20.0, 10.0);
    assert_ne!(px_before, px_after, "Canvas pixel must follow theme edit");
    assert!(
        px_after[1] > px_after[0] && px_after[1] > 150,
        "Expected green F.Cu track pixel after edit, got {px_after:?}"
    );

    // Built-in theme must remain completely unchanged.
    let builtin_after = resolve_theme(&kit, "standard-dark").expect("built-in theme exists");
    assert_eq!(
        builtin_after.layer_color(LayerId::F_CU),
        builtin_fcu_before,
        "Built-in standard-dark must remain unchanged"
    );
    assert_eq!(
        CanvasTheme::standard_dark().layer_color(LayerId::F_CU),
        builtin_fcu_before
    );

    // Export the user theme and import it under a new name via the Colours page.
    kit.click_by_name("Settings")
        .expect("open Settings menu");
    kit.click_by_name("Configure ticad…")
        .expect("click Configure ticad…");
    let colours_page_btn = find_node(&kit, Role::Button, "Colours");
    click_pos(&mut kit, colours_page_btn.bounds.unwrap().center());
    let path_input = find_node(&kit, Role::TextInput, "Theme file path");
    click_pos(&mut kit, path_input.bounds.unwrap().center());
    replace_text_and_commit(&mut kit, &export_path.display().to_string());

    let export_btn = find_node(&kit, Role::Button, "Export Theme");
    click_pos(&mut kit, export_btn.bounds.unwrap().center());
    assert!(export_path.exists(), "Export Theme should write TOML file");

    // Delete user theme, then re-import it from the exported file.
    let delete_btn = find_node(&kit, Role::Button, "Delete Theme");
    click_pos(&mut kit, delete_btn.bounds.unwrap().center());
    assert!(
        resolve_theme(&kit, &theme_name).is_none(),
        "Delete Theme should remove the user theme"
    );

    let import_btn = find_node(&kit, Role::Button, "Import Theme");
    click_pos(&mut kit, import_btn.bounds.unwrap().center());
    let reimported = resolve_theme(&kit, &theme_name).expect("re-imported theme exists");
    assert_eq!(reimported.layer_color(LayerId::F_CU).to_hex(), "#12E034");
    assert_eq!(
        current_theme_name(&kit),
        theme_name,
        "Import Theme should activate the imported theme"
    );

    // Duplicating with an existing theme name must fail and show an error on the page.
    let dup_input = find_node(&kit, Role::TextInput, "New theme name");
    click_pos(&mut kit, dup_input.bounds.unwrap().center());
    replace_text_and_commit(&mut kit, "standard-dark");
    let dup_btn = find_node(&kit, Role::Button, "Duplicate Theme");
    click_pos(&mut kit, dup_btn.bounds.unwrap().center());
    assert_eq!(
        current_theme_name(&kit),
        theme_name,
        "Duplicate with an existing name must not switch themes"
    );
    let dup_err_found = kit.widget_tree().into_iter().any(|n| {
        n.role == Role::Label
            && n.name
                .as_deref()
                .is_some_and(|s| s.contains("Could not create theme") && s.contains("standard-dark"))
    });
    assert!(
        dup_err_found,
        "Duplicate with an existing name must show error on the Colours page"
    );

    // UIG-093: Reset Page to Defaults must be enabled on the Colours page and restore standard-dark.
    let reset_btn = find_node(&kit, Role::Button, "Reset Page to Defaults");
    click_pos(&mut kit, reset_btn.bounds.unwrap().center());
    assert_eq!(
        current_theme_name(&kit),
        "standard-dark",
        "Reset Page to Defaults on Colours page must restore standard-dark"
    );

    // Clean up the re-imported user theme file from the user config directory.
    exec(&kit, &format!("theme.delete name=\"{theme_name}\""));
}
