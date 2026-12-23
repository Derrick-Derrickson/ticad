use std::path::{Path, PathBuf};

use ticad_engine::command::{Params, Value};
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::UiTestKit;

fn corpus_board() -> PathBuf {
    let root = std::env::var_os("TICAD_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
    root.join("boards/pic_programmer/pic_programmer.kicad_pcb")
}

fn invoke_and_wait(kit: &mut UiTestKit, id: &str, params: Params) {
    let reply = kit
        .shell()
        .state
        .handle
        .invoke_wait(id, params);
    assert!(!reply.is_error, "{id} failed: {}", reply.text);
}

#[track_caller]
fn wait_for_history_text(kit: &mut UiTestKit, needle: &str) {
    for _ in 0..80 {
        kit.step_frames(2);
        if kit
            .widget_tree()
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|name| name.contains(needle)))
        {
            kit.settle();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let names: Vec<_> = kit
        .widget_tree()
        .iter()
        .filter_map(|n| n.name.clone())
        .collect();
    panic!("timed out waiting for history panel text {needle:?}; widget names={names:?}");
}

#[track_caller]
fn find_widget_containing(kit: &UiTestKit, needle: &str) -> egui::Pos2 {
    kit.widget_tree()
        .into_iter()
        .find(|n| n.name.as_deref().is_some_and(|name| name.contains(needle)))
        .and_then(|n| n.bounds)
        // Rows scrolled partly out of the bottom dock are drawn clipped; aim at the visible part,
        // or the click lands on whatever sits below the dock (the command line).
        .map(|b| match kit.regions().bottom_dock {
            Some(dock) if dock.intersects(b) => b.intersect(dock).center(),
            _ => b.center(),
        })
        .unwrap_or_else(|| {
            let names: Vec<_> = kit
                .widget_tree()
                .iter()
                .filter_map(|n| n.name.clone())
                .collect();
            panic!("widget containing {needle:?} not found; names={names:?}");
        })
}

// req: REQ_UI_177
#[test]
fn req_ui_177_undo_history_shown_as_list() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    kit.render_initial();

    // Panel is registered with ID "history", title "History", in the bottom dock group (UIG-021).
    assert!(kit
        .shell()
        .panel_toggles()
        .iter()
        .any(|t| t.id == "history" && t.title == "History"));
    assert_eq!(kit.shell().panel_dock_edge("history"), Some(DockEdge::Bottom));
    assert!(kit.shell_mut().show_panel("history"));
    kit.step_frames(2);

    // Execute five named commands (moving U3 to five distinct positions).
    let coords = [
        ("130", "60"),
        ("135", "60"),
        ("140", "60"),
        ("145", "60"),
        ("150", "60"),
    ];
    for (x, y) in coords {
        invoke_and_wait(
            &mut kit,
            "place.move",
            Params::new().text("reference", "U3").text("x", x).text("y", y),
        );
    }

    // Also save a checkpoint so we can verify checkpoint rows + Restore.
    kit.shell_mut()
        .state
        .send_command("checkpoint.save", Params::new().text("name", "after_five"));
    kit.step_frames(4);

    // Verify all five command titles appear in newest-first order (5th at top, 1st below).
    let entries = kit
        .shell()
        .state
        .handle
        .query(|e| e.s().unwrap().entries())
        .expect("query entries");
    assert_eq!(entries.len(), 5);
    wait_for_history_text(&mut kit, &entries[4].title);

    // Check vertical order of the visible newest entries: #5 above #4 above #3.
    let y_of = |kit: &UiTestKit, needle: &str| -> f32 {
        find_widget_containing(kit, needle).y
    };
    let y5 = y_of(&kit, &entries[4].title);
    let y4 = y_of(&kit, &entries[3].title);
    let y3 = y_of(&kit, &entries[2].title);
    assert!(y5 < y4 && y4 < y3, "expected newest-first order: {y5} < {y4} < {y3}");

    // Scroll down in the History panel to verify the oldest entry and checkpoint row.
    let panel_center = egui::pos2(y_of(&kit, &entries[3].title).max(200.0), y4);
    let _ = panel_center;
    let marker_pos = find_widget_containing(&kit, "— Current position —");
    kit.feed_event(egui::Event::PointerMoved(marker_pos));
    for _ in 0..4 {
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit.step_frame();
    }
    wait_for_history_text(&mut kit, &entries[0].title);
    wait_for_history_text(&mut kit, "Checkpoint: after_five");

    // Scroll back to the top of the History panel.
    for _ in 0..4 {
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit.step_frame();
    }
    wait_for_history_text(&mut kit, &entries[4].title);

    // Undo once: the marker moves so entry #5 is marked "(undone)" (UIG-133: not colour alone).
    invoke_and_wait(&mut kit, "edit.undo", Params::new());
    let undo_entries = kit
        .shell()
        .state
        .handle
        .query(|e| e.s().unwrap().entries())
        .expect("query entries after undo");
    assert!(!undo_entries[4].applied, "entry 4 should be undone after edit.undo: {undo_entries:?}");
    wait_for_history_text(&mut kit, "(undone)");

    // Redo back to entry #5, then activate the second row (entry #4) to jump there.
    invoke_and_wait(&mut kit, "edit.redo", Params::new());
    kit.step_frames(4);
    // The scene for the redone state is built off the UI thread (ARCH_REND_002); the canvas
    // shows the previous image until it arrives, so wait for it before taking the reference.
    kit.settle();

    let canvas_rect = kit.regions().canvas.expect("canvas region");
    let before_jump = kit.screenshot_region(canvas_rect);

    // Scroll slightly so entry #4 is well inside the visible clip rect, then click it.
    let marker_pos = find_widget_containing(&kit, "— Current position —");
    kit.feed_event(egui::Event::PointerMoved(marker_pos));
    kit.feed_event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -40.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    });
    kit.step_frames(2);
    let second_row_pos = find_widget_containing(&kit, &entries[3].title);
    kit.click_pos(second_row_pos);
    // The clicked row becomes current; entry #5's "(undone)" row may scroll out of the clip.
    let jumped = (0..80).any(|_| {
        kit.step_frames(2);
        kit.widget_tree().iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|name| name.contains(&entries[3].title) && name.ends_with("(current)"))
        })
    });
    assert!(jumped, "clicking entry #4 should make it the current history row");
    kit.settle();

    // Board state is restored to entry #4 (U3 at x=145) and the canvas reflects it.
    let after_entries = kit
        .shell()
        .state
        .handle
        .query(|e| e.s().unwrap().entries())
        .expect("query entries after jump");
    assert!(after_entries[3].applied);
    assert!(!after_entries[4].applied);

    let after_jump = kit.screenshot_region(canvas_rect);
    assert_ne!(
        before_jump.rgba, after_jump.rgba,
        "canvas should update after jumping in undo history"
    );

    // Scroll down to the checkpoint row and click Restore.
    let second_pos = find_widget_containing(&kit, &entries[3].title);
    kit.feed_event(egui::Event::PointerMoved(second_pos));
    for _ in 0..4 {
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit.step_frame();
    }
    let restore_pos = find_widget_containing(&kit, "Restore after_five");
    kit.click_pos(restore_pos);
    kit.step_frames(6);
    kit.settle();
    let after_restore = kit.screenshot_region(canvas_rect);
    assert_eq!(
        before_jump.rgba, after_restore.rgba,
        "restoring checkpoint after_five should restore the 5-command board state"
    );
}

#[test]
fn history_panel_scroll_cost_at_depth_limit() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    kit.render_initial();
    assert!(kit.shell_mut().show_panel("history"));
    kit.step_frames(2);
    let baseline_frame_ms = kit.shell().state.frame_ms;

    const DEPTH: i64 = 250;
    invoke_and_wait(&mut kit, "history.depth", Params::new().with("n", Value::Int(DEPTH)));

    for i in 0..DEPTH {
        let x = format!("{}", 100 + (i % 40));
        invoke_and_wait(
            &mut kit,
            "place.move",
            Params::new()
                .text("reference", "U3")
                .text("x", &x)
                .text("y", "60"),
        );
    }

    // Wait for all DEPTH entries to be loaded off the UI thread.
    let loaded = kit
        .shell()
        .state
        .handle
        .query(|e| e.s().unwrap().entries().len())
        .expect("query entries len");
    assert_eq!(loaded, DEPTH as usize);
    wait_for_history_text(&mut kit, "place.move");

    // Virtualised list: only visible rows are laid out in the widget tree, far fewer than DEPTH.
    let visible_buttons = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name
                    .as_deref()
                    .is_some_and(|name| name.contains("place.move"))
        })
        .count();
    assert!(
        visible_buttons > 0 && visible_buttons < 60,
        "expected virtualised rows (< 60), got {visible_buttons}"
    );

    // Measure UI frame time while scrolling at depth limit (virtualised list stays fast).
    for _ in 0..10 {
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -200.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit.step_frame();
    }
    let frame_ms = kit.shell().state.frame_ms;
    let budget_ms = (baseline_frame_ms * 2.5).max(150.0);
    assert!(
        frame_ms < budget_ms,
        "UI frame time while scrolling at depth limit was {frame_ms:.2} ms (baseline {baseline_frame_ms:.2} ms, budget {budget_ms:.2} ms)"
    );
}
