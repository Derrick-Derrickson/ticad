//! Command palette overlay and parameter stepping tests (T2.033, REQ_UI_198, UIG-076..079, UIG-081).

mod common;

use std::sync::{PoisonError, RwLock};
use std::time::{Duration, Instant};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;
use ticad_ui::palette::CommandPalette;
use ticad_ui::testkit::UiTestKit;

/// The timed test holds this for writing and every other test for reading, so that the timing is
/// not of a search sharing the processors with the other tests' software rendering.
static PROCESSORS: RwLock<()> = RwLock::new(());

fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn type_text(kit: &mut UiTestKit, text: &str) {
    kit.feed_event(egui::Event::Text(text.to_string()));
    kit.settle();
}

fn open_palette_shortcut(kit: &mut UiTestKit) {
    kit.feed_event(key_event(
        egui::Key::P,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    ));
    kit.settle();
}

fn wait_until(kit: &mut UiTestKit, timeout: Duration, mut pred: impl FnMut(&UiTestKit) -> bool) {
    let deadline = Instant::now() + timeout;
    while !pred(kit) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        kit.step_frame();
    }
}

#[test]
fn palette_opens_filters_and_runs() {
    let _processors = PROCESSORS.read().unwrap_or_else(PoisonError::into_inner);
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    assert!(!kit.shell().palette.is_open());

    // Open with Ctrl+Shift+P.
    open_palette_shortcut(&mut kit);
    assert!(
        kit.shell().palette.is_open(),
        "Ctrl+Shift+P must open the palette"
    );

    // UIG-076: centred at the top of the canvas area, 36 grid units wide.
    let canvas = kit.regions().canvas.expect("canvas region");
    let palette_rect = kit.shell().palette.rect().expect("palette rect");
    let expected_w = 36.0 * kit.shell().state.ui_tokens.grid;
    assert!(
        (palette_rect.width() - expected_w).abs() <= 2.0,
        "palette width {} != expected {expected_w}",
        palette_rect.width()
    );
    assert!(
        (palette_rect.center().x - canvas.center().x).abs() <= 2.0,
        "palette center x {} != canvas center x {}",
        palette_rect.center().x,
        canvas.center().x
    );
    assert!(
        palette_rect.top() >= canvas.top() && palette_rect.top() <= canvas.top() + 32.0,
        "palette top {} not near canvas top {}",
        palette_rect.top(),
        canvas.top()
    );

    // UIG-076: Escape closes the palette.
    kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
    kit.settle();
    assert!(
        !kit.shell().palette.is_open(),
        "Escape must close the palette"
    );

    // Re-open with Ctrl+Alt+I, then click outside to close.
    kit.feed_event(key_event(
        egui::Key::I,
        egui::Modifiers::CTRL | egui::Modifiers::ALT,
    ));
    kit.settle();
    assert!(
        kit.shell().palette.is_open(),
        "Ctrl+Alt+I must open the palette"
    );
    let palette_rect = kit.shell().palette.rect().expect("palette rect");
    let outside = egui::pos2(canvas.left() + 10.0, palette_rect.bottom() + 80.0);
    kit.click_pos(outside);
    assert!(
        !kit.shell().palette.is_open(),
        "click outside must close the palette"
    );

    // Open again, type to filter (focused on open without clicking), and run view.toggle_units.
    open_palette_shortcut(&mut kit);
    assert!(kit.shell().palette.is_open());
    let reg_units_before = kit
        .shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|r| r.units().get())
        })
        .expect("units handle");

    type_text(&mut kit, "toggle display units");
    let matches = kit.shell().palette.matches();
    assert!(
        !matches.is_empty() && matches[0].id == "view.toggle_units",
        "expected view.toggle_units first, got: {matches:?}"
    );

    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.settle();
    assert!(
        !kit.shell().palette.is_open(),
        "running command must close palette"
    );

    // Wait for commit thread reply and verify units toggled.
    wait_until(&mut kit, Duration::from_secs(2), |kit| {
        kit.shell()
            .state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.units().get())
            })
            .is_some_and(|u| u.unit != reg_units_before.unit)
    });
    let reg_units_after = kit
        .shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|r| r.units().get())
        })
        .expect("units handle");
    assert_ne!(
        reg_units_before.unit, reg_units_after.unit,
        "view.toggle_units must run"
    );
}

#[test]
fn palette_steps_through_parameters() {
    let _processors = PROCESSORS.read().unwrap_or_else(PoisonError::into_inner);
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    let first_fp = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints[0]
        .clone();
    let fp_ref = first_fp.reference.clone();
    let initial_layer = first_fp.layer;

    open_palette_shortcut(&mut kit);
    type_text(&mut kit, "place.flip");
    let matches = kit.shell().palette.matches();
    assert_eq!(
        matches.first().map(|m| m.id.as_str()),
        Some("place.flip"),
        "expected place.flip first, got: {matches:?}"
    );

    // Enter enters parameter stepping mode instead of closing.
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.settle();
    assert!(kit.shell().palette.is_open());
    let step = kit
        .shell()
        .palette
        .stepping()
        .expect("must enter parameter stepping");
    assert_eq!(step.cmd_id, "place.flip");
    assert_eq!(step.current, 0);
    assert_eq!(step.params[0].name, "ref");
    assert_eq!(step.params[1].name, "axis");
    assert_eq!(
        step.values[1], "top-bottom",
        "default value must be filled in"
    );

    // Type footprint reference into param 0.
    type_text(&mut kit, &fp_ref);
    assert_eq!(kit.shell().palette.stepping().unwrap().values[0], fp_ref);

    // Tab moves to param 1 (axis), Shift+Tab moves back to param 0, Tab back to param 1.
    kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::NONE));
    kit.settle();
    assert_eq!(kit.shell().palette.stepping().unwrap().current, 1);

    kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::SHIFT));
    kit.settle();
    assert_eq!(kit.shell().palette.stepping().unwrap().current, 0);

    kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::NONE));
    kit.settle();
    assert_eq!(kit.shell().palette.stepping().unwrap().current, 1);

    // Enter runs the command with the stepped parameters and closes the palette.
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.settle();
    assert!(
        !kit.shell().palette.is_open(),
        "Enter in stepping must run and close"
    );

    // Wait for commit thread and poll snapshot.
    wait_until(&mut kit, Duration::from_secs(2), |kit| {
        kit.shell()
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprints[0]
            .layer
            != initial_layer
    });
    let flipped_layer = &kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints[0]
        .layer;
    assert_ne!(
        flipped_layer, &initial_layer,
        "place.flip via palette parameter stepping must flip the footprint"
    );
}

#[test]
fn palette_first_results_within_budget() {
    let _processors = PROCESSORS.write().unwrap_or_else(PoisonError::into_inner);
    let shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let mut palette = CommandPalette::new();
    palette.open();

    // Measure search time per keystroke on the full registered command set.
    let queries = ["", "p", "pl", "pla", "plac", "place", "place flip", "undoo"];
    let mut worst_us = 0u128;
    for q in queries {
        palette.set_query(q);
        let t0 = Instant::now();
        palette.refresh_matches(&shell.shell.state);
        worst_us = worst_us.max(t0.elapsed().as_micros());
        assert!(
            !palette.matches().is_empty() || q == "undoo",
            "query {q:?} should find results on full command set"
        );
    }

    // UIG-081: within 5 ms (5,000 us) on optimised builds; allow 20 ms in unoptimised debug builds.
    let budget_us = if cfg!(debug_assertions) {
        20_000
    } else {
        5_000
    };
    assert!(
        worst_us < budget_us,
        "palette search took {worst_us} us (budget {budget_us} us)"
    );
}

// req: REQ_UI_198
#[test]
fn req_ui_198_palette_fuzzy_finds_any_command_shows_hotkey_and_runs_it() {
    let _processors = PROCESSORS.read().unwrap_or_else(PoisonError::into_inner);
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    // Make one edit so edit.undo is enabled and will visibly change the board when run.
    let fp_ref = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints[0]
        .reference
        .clone();
    let initial_layer = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints[0]
        .layer;
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("place.flip", Params::new().text("ref", &fp_ref))
        .recv()
        .unwrap();
    assert!(!reply.is_error, "setup place.flip failed: {}", reply.text);
    kit.step_frame();
    let flipped_layer = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints[0]
        .layer;
    assert_ne!(flipped_layer, initial_layer);

    // Open palette and verify fuzzy matching by name (with typo), description, and keyword.
    open_palette_shortcut(&mut kit);
    assert!(kit.shell().palette.is_open());

    // 1. By name with a typo ("undoo" -> "Undo" / edit.undo).
    type_text(&mut kit, "undoo");
    assert!(
        kit.shell()
            .palette
            .matches()
            .iter()
            .any(|m| m.id == "edit.undo"),
        "typo query 'undoo' must find edit.undo"
    );

    // 2. By description ("last edit" -> "Undo the last edit.").
    kit.shell_mut().palette.set_query("");
    kit.step_frame();
    type_text(&mut kit, "last edit");
    assert!(
        kit.shell()
            .palette
            .matches()
            .iter()
            .any(|m| m.id == "edit.undo"),
        "description query 'last edit' must find edit.undo"
    );

    // 3. By keyword ("history" -> edit.undo has keyword "history").
    kit.shell_mut().palette.set_query("");
    kit.step_frame();
    type_text(&mut kit, "history");
    let undo_row = kit
        .shell()
        .palette
        .matches()
        .iter()
        .find(|m| m.id == "edit.undo")
        .expect("keyword query 'history' must find edit.undo");
    assert_eq!(undo_row.bindings, vec!["Ctrl+Z".to_string()]);

    // Narrow back to edit.undo and verify the rendered UI shows its hotkey ("Ctrl+Z").
    kit.shell_mut().palette.set_query("");
    kit.step_frame();
    type_text(&mut kit, "undoo last");
    assert_eq!(
        kit.shell().palette.matches().first().map(|m| m.id.as_str()),
        Some("edit.undo")
    );
    let names: Vec<_> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        names.iter().any(|s| s.contains("Ctrl+Z")),
        "rendered palette row must show the command's hotkey 'Ctrl+Z'; tree names: {names:?}"
    );

    // Press Enter to run edit.undo and verify the board changes back.
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.settle();
    assert!(!kit.shell().palette.is_open());

    wait_until(&mut kit, Duration::from_secs(2), |kit| {
        kit.shell()
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprints[0]
            .layer
            == initial_layer
    });
    assert_eq!(
        kit.shell()
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprints[0]
            .layer,
        initial_layer,
        "running edit.undo from palette must undo the flip on the board"
    );
}

#[test]
fn palette_finds_command_by_menu_path() {
    let _processors = PROCESSORS.read().unwrap_or_else(PoisonError::into_inner);
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    // Verify board.info only mentions "file" in its menu path ("File/Board info").
    kit.shell().state.handle.read(|engine| {
        let d = engine.dispatcher().unwrap();
        let reg = d.as_any().downcast_ref::<Registry>().unwrap();
        let spec = reg.get("board.info").expect("board.info registered");
        assert!(!spec.id.to_lowercase().contains("file"));
        assert!(!spec.title.to_lowercase().contains("file"));
        assert!(!spec.description.to_lowercase().contains("file"));
        assert!(
            spec.keywords
                .iter()
                .all(|k| !k.to_lowercase().contains("file"))
        );
        assert!(
            spec.menu
                .as_deref()
                .unwrap_or("")
                .to_lowercase()
                .contains("file")
        );
    });

    open_palette_shortcut(&mut kit);
    type_text(&mut kit, "file");
    assert!(
        kit.shell()
            .palette
            .matches()
            .iter()
            .any(|m| m.id == "board.info"),
        "menu-path query 'file' must find board.info via its menu path 'File/Board info'"
    );
}

#[test]
fn palette_disables_tool_back_without_active_tool_and_sorts_below_undo() {
    let _processors = PROCESSORS.read().unwrap_or_else(PoisonError::into_inner);
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    // Perform an edit so edit.undo is enabled, while no tool or route is active.
    let fp_ref = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints[0]
        .reference
        .clone();
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("place.flip", Params::new().text("ref", &fp_ref))
        .recv()
        .unwrap();
    assert!(!reply.is_error, "setup place.flip failed: {}", reply.text);
    kit.step_frame();

    open_palette_shortcut(&mut kit);

    for query in ["undoo last", "undo last"] {
        kit.shell_mut().palette.set_query("");
        kit.step_frame();
        type_text(&mut kit, query);
        let matches = kit.shell().palette.matches();
        let undo_idx = matches
            .iter()
            .position(|m| m.id == "edit.undo")
            .unwrap_or_else(|| panic!("query '{query}' must find edit.undo"));
        let back_idx = matches
            .iter()
            .position(|m| m.id == "tool.back")
            .unwrap_or_else(|| panic!("query '{query}' must find tool.back"));
        assert!(matches[undo_idx].enabled, "edit.undo must be enabled for '{query}'");
        assert!(
            !matches[back_idx].enabled,
            "tool.back must be disabled without an active tool for '{query}'"
        );
        assert!(
            undo_idx < back_idx,
            "edit.undo ({undo_idx}) must sort above disabled tool.back ({back_idx}) for '{query}'"
        );
    }

    // With an active tool step, tool.back becomes enabled.
    kit.shell().state.handle.read(|engine| {
        let d = engine.dispatcher().unwrap();
        let reg = d.as_any().downcast_ref::<Registry>().unwrap();
        reg.tool_back().set_handler(|| true);
    });
    kit.shell_mut().palette.set_query("");
    kit.step_frame();
    type_text(&mut kit, "undo last");
    let back_row = kit
        .shell()
        .palette
        .matches()
        .iter()
        .find(|m| m.id == "tool.back")
        .expect("query 'undo last' must find tool.back")
        .clone();
    assert!(
        back_row.enabled,
        "tool.back must be enabled when an active tool step is present"
    );

    kit.shell().state.handle.read(|engine| {
        let d = engine.dispatcher().unwrap();
        let reg = d.as_any().downcast_ref::<Registry>().unwrap();
        reg.tool_back().clear_handler();
    });
}

#[test]
fn target_tool_enables_and_runs_tool_back_in_palette_and_menu() {
    let _processors = PROCESSORS.read().unwrap_or_else(PoisonError::into_inner);
    use ticad_edit::pick::Filter;
    use ticad_edit::tools::target::TargetPickTool;
    use ticad_edit::view::ViewportSize;

    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    let snap = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("board snapshot")
        .clone();
    let fp_pos = snap.board.footprints[0].pos;

    let mut fp_only = Filter::all();
    fp_only.pads = false;
    fp_only.tracks = false;
    fp_only.vias = false;
    fp_only.graphics = false;
    fp_only.text = false;
    fp_only.zones = false;
    fp_only.rule_areas = false;
    fp_only.barcodes = false;

    let tool = TargetPickTool::new("edit.lock", Params::new(), &kit.shell().state.editor.selection)
        .with_filter(fp_only)
        .with_prompt("Click footprints to lock");
    kit.shell_mut().state.editor.activate_tool(Box::new(tool), &snap);
    kit.settle();

    assert!(
        !kit.shell().state.editor.can_step_back(),
        "tool.back must not be available before picking a point"
    );

    // Pick a footprint on the real canvas.
    let canvas_rect = kit.regions().canvas.expect("canvas region");
    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let sp = kit
        .shell()
        .state
        .editor
        .view
        .board_to_screen(fp_pos, viewport);
    let click_pt = egui::pos2(canvas_rect.left() + sp.x as f32, canvas_rect.top() + sp.y as f32);
    kit.click_pos(click_pt);

    assert!(
        kit.shell().state.editor.can_step_back(),
        "picking a footprint must make TargetPickTool step-backable"
    );
    assert!(
        kit.shell()
            .state
            .editor
            .status_hint()
            .as_deref()
            .is_some_and(|h| h.contains("(1 selected)")),
        "expected 1 picked object in status hint, got {:?}",
        kit.shell().state.editor.status_hint()
    );

    // Edit menu item ("Edit/Remove Last Point" -> "Remove last point") must be enabled.
    kit.click_by_name("Edit").expect("open Edit menu");
    let submenu = kit
        .find_by_name("Remove Last Point")
        .expect("Edit > Remove Last Point submenu");
    kit.feed_event(egui::Event::PointerMoved(
        submenu.bounds.expect("submenu bounds").center(),
    ));
    kit.step_frames(4);
    let menu_item = kit
        .widget_tree()
        .into_iter()
        .rev()
        .find(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.starts_with("Remove Last Point"))
        })
        .expect("Edit > Remove Last Point > Remove Last Point item");
    assert!(
        !menu_item.disabled,
        "Edit > Remove last point must be enabled while TargetPickTool has a picked point"
    );
    kit.click_by_name("Edit").expect("close Edit menu");

    // Palette must list tool.back enabled, and invoking it must remove the picked point.
    open_palette_shortcut(&mut kit);
    type_text(&mut kit, "remove last point");
    let matches = kit.shell().palette.matches();
    let back_idx = matches
        .iter()
        .position(|m| m.id == "tool.back")
        .expect("palette must find tool.back");
    assert!(
        matches[back_idx].enabled,
        "tool.back must be enabled in palette while TargetPickTool has a picked point"
    );
    assert_eq!(
        back_idx, 0,
        "expected tool.back to be the top match for 'remove last point'"
    );

    // Invoke tool.back via Enter in the palette.
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.settle();
    wait_until(&mut kit, Duration::from_secs(2), |k| {
        !k.shell().state.editor.can_step_back()
    });

    assert!(
        !kit.shell().state.editor.can_step_back(),
        "invoking tool.back must remove the picked point"
    );
    assert!(
        kit.shell()
            .state
            .editor
            .status_hint()
            .as_deref()
            .is_some_and(|h| !h.contains("(1 selected)")),
        "picked point count must be cleared after tool.back, got {:?}",
        kit.shell().state.editor.status_hint()
    );

    // Both the palette and the Edit menu must now show tool.back disabled again.
    open_palette_shortcut(&mut kit);
    kit.shell_mut().palette.set_query("");
    kit.step_frame();
    type_text(&mut kit, "remove last point");
    let back_row = kit
        .shell()
        .palette
        .matches()
        .iter()
        .find(|m| m.id == "tool.back")
        .expect("palette must find tool.back")
        .clone();
    assert!(
        !back_row.enabled,
        "tool.back must be disabled in palette after removing the last point"
    );
    kit.shell_mut().palette.close();
    kit.settle();

    kit.click_by_name("Edit").expect("open Edit menu");
    let submenu = kit
        .find_by_name("Remove Last Point")
        .expect("Edit > Remove Last Point submenu");
    kit.feed_event(egui::Event::PointerMoved(
        submenu.bounds.expect("submenu bounds").center(),
    ));
    kit.step_frames(4);
    let menu_item = kit
        .widget_tree()
        .into_iter()
        .rev()
        .find(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.starts_with("Remove Last Point"))
        })
        .expect("Edit > Remove Last Point > Remove Last Point item");
    assert!(
        menu_item.disabled,
        "Edit > Remove last point must be disabled after removing the last point"
    );
}
