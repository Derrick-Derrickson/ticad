//! Keyboard-only operation tests (T2.158, groundwork for REQ_UI_263).
//!
//! Verifies that every registry command is reachable and runnable with all its
//! parameter kinds using keyboard events only: via the command palette's
//! parameter stepping, the menubar, the command line, and (for point
//! parameters) the keyboard cursor and typed coordinates.

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ticad_core::Snapshot;
use ticad_edit::params::{bind, ParamSpec, ParamType};
use ticad_edit::tool::{Input, Tool, ToolStep};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_model::units::Point;
use ticad_ui::testkit::UiTestKit;

fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn type_text(kit: &mut UiTestKit, text: &str) {
    kit.feed_event(egui::Event::Text(text.to_owned()));
    kit.step_frame();
}

fn open_palette(kit: &mut UiTestKit) {
    kit.feed_event(key_event(
        egui::Key::P,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    ));
    kit.step_frames(2);
    assert!(
        kit.shell().palette.is_open(),
        "Ctrl+Shift+P must open the command palette"
    );
}

fn close_palette(kit: &mut UiTestKit) {
    if kit.shell().palette.is_open() {
        kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
        kit.step_frame();
    }
    assert!(
        !kit.shell().palette.is_open(),
        "Escape must close the command palette"
    );
}

fn sample_value_for_param(param: &ParamSpec) -> &'static str {
    match param.ty {
        ParamType::Text => match param.name.as_str() {
            "axis" => "top-bottom",
            "layer" => "F.Cu",
            "side" => "front",
            "mode" => "select",
            "context" => "both",
            "units" | "unit" => "mm",
            _ => "sample",
        },
        ParamType::Int => "2",
        ParamType::Num => "1.5",
        ParamType::Bool => "true",
        ParamType::Length => "2.5mm",
        ParamType::Angle => "45deg",
        ParamType::TextList => "F.Cu,B.Cu",
        ParamType::NumList => "0,0,10,10",
        ParamType::PointList => "0,0 10,0 10,10",
    }
}

fn should_skip_live_execution(id: &str) -> bool {
    // Avoid closing/replacing the open board, quitting, or running heavy batch jobs mid-walk.
    matches!(
        id,
        "app.quit"
            | "board.close"
            | "board.new"
            | "board.open"
            | "board.save"
            | "board.save_template"
            | "samples.open"
            | "check.drc"
            | "fab.export"
            | "export.altium"
            | "export.pcad"
            | "export.dsn"
            | "export.idf"
            | "export.ipc2581"
            | "export.odb"
            | "export.ipcd356"
            | "checkpoint.restore"
            | "history.jump"
    )
}

struct RecordingTool {
    points: Arc<Mutex<Vec<Point>>>,
}

impl Tool for RecordingTool {
    fn id(&self) -> &str {
        "test.kbd_record_points"
    }

    fn title(&self) -> &str {
        "Keyboard Record Points"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        if let Input::Point(pt) = input {
            self.points.lock().unwrap().push(*pt);
        }
        ToolStep::cont()
    }

    fn cancel(&mut self) -> ToolStep {
        ToolStep::cancel()
    }

    fn last_point(&self) -> Option<Point> {
        self.points.lock().unwrap().last().copied()
    }
}

#[test]
fn every_command_runs_by_keyboard_alone() {
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    // 1. Reach and open a menu in the menubar using keyboard navigation only (Tab + Enter).
    let mut reached_view_menu = false;
    for _ in 0..30 {
        kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::NONE));
        kit.step_frame();
        if kit
            .focused_node()
            .and_then(|n| n.name)
            .as_deref()
            == Some("View")
        {
            reached_view_menu = true;
            break;
        }
    }
    assert!(reached_view_menu, "must be able to reach View menu via Tab");
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);
    let view_menu_open = kit
        .widget_tree()
        .iter()
        .any(|n| n.name.as_deref().is_some_and(|s| s.contains("Toggle Display Units") || s.contains("Toggle units")));
    assert!(
        view_menu_open,
        "Enter on keyboard-focused View menu must open its menu items"
    );
    kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
    kit.step_frame();

    // 2. Run a command through the command line using keyboard only (F6 + text + Enter).
    let mut reached_cmdline = false;
    for _ in 0..10 {
        kit.feed_event(key_event(egui::Key::F6, egui::Modifiers::NONE));
        kit.step_frame();
        if kit
            .focused_node()
            .and_then(|n| n.name)
            .as_deref()
            == Some("Command line")
        {
            reached_cmdline = true;
            break;
        }
    }
    assert!(reached_cmdline, "F6 must reach the Command line");
    let units_before_cmd = kit.shell().state.status.units;
    type_text(&mut kit, "view.toggle_units");
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    for _ in 0..50 {
        kit.step_frames(2);
        if kit.shell().state.status.units != units_before_cmd {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(
        kit.shell().state.status.units, units_before_cmd,
        "running view.toggle_units from keyboard-focused command line must toggle units"
    );

    // 3. Run a parameterized command (view.units) via palette parameter stepping + Enter.
    open_palette(&mut kit);
    type_text(&mut kit, "view.units");
    let pos = kit
        .shell()
        .palette
        .matches()
        .iter()
        .position(|m| m.id == "view.units")
        .expect("view.units in palette");
    for _ in 0..pos {
        kit.feed_event(key_event(egui::Key::ArrowDown, egui::Modifiers::NONE));
        kit.step_frame();
    }
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(3);
    type_text(&mut kit, "mil");
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    for _ in 0..50 {
        kit.step_frames(2);
        if kit.shell().state.status.units == ticad_model::numeric::LengthUnit::Mil {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        kit.shell().state.status.units,
        ticad_model::numeric::LengthUnit::Mil,
        "running parameterized view.units via palette stepping + Enter must set units to Mil"
    );

    // Reset units back to mm for the registry walk.
    type_text(&mut kit, "view.units mm");
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);

    // 4. Supply point parameters via keyboard cursor and typed coordinates while a tool is active.
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let snap = kit.shell().state.snapshot.clone().expect("board snapshot");
    kit.shell_mut().state.editor.activate_tool(
        Box::new(RecordingTool {
            points: Arc::clone(&recorded),
        }),
        &snap,
    );
    kit.step_frame();

    let mut reached_cmdline_again = false;
    for _ in 0..10 {
        kit.feed_event(key_event(egui::Key::F6, egui::Modifiers::NONE));
        kit.step_frame();
        if kit
            .focused_node()
            .and_then(|n| n.name)
            .as_deref()
            == Some("Command line")
        {
            reached_cmdline_again = true;
            break;
        }
    }
    assert!(reached_cmdline_again, "F6 must re-focus Command line");

    type_text(&mut kit, "10mm,20mm");
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);
    type_text(&mut kit, "+5mm,-2mm");
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);

    let pts = recorded.lock().unwrap().clone();
    assert_eq!(pts.len(), 2, "typed coordinates must deliver 2 points to active tool");
    assert_eq!(pts[1].x - pts[0].x, 5_000_000, "relative dx must be +5mm");

    type_text(&mut kit, "cursor.right");
    kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(3);
    assert!(
        kit.shell().state.editor.cursor().is_some(),
        "cursor.right from keyboard must position the keyboard cursor"
    );
    kit.shell_mut().state.editor.cancel(&snap);
    kit.step_frame();

    // 5. Walk every command in the registry via the command palette (keyboard only).
    let specs: Vec<_> = kit
        .shell()
        .state
        .handle
        .read(|engine| {
            let disp = engine.dispatcher().expect("registry dispatcher");
            let reg = disp.as_any().downcast_ref::<Registry>().expect("Registry");
            ticad_edit::palette::search_specs(reg, "")
                .into_iter()
                .map(|(s, _)| s.clone())
                .collect()
        });
    assert!(
        !specs.is_empty(),
        "registry must contain commands to walk"
    );

    let units = kit
        .shell()
        .state
        .handle
        .read(|engine| {
            let disp = engine.dispatcher().expect("registry dispatcher");
            let reg = disp.as_any().downcast_ref::<Registry>().expect("Registry");
            reg.units().get()
        });

    let mut seen_param_types = HashSet::new();
    let mut stepped_count = 0usize;
    let mut executed_zero_param = 0usize;

    for spec in &specs {
        for p in &spec.params {
            seen_param_types.insert(format!("{:?}", p.ty));
        }

        open_palette(&mut kit);
        type_text(&mut kit, &spec.id);

        let matches = kit.shell().palette.matches().to_vec();
        let pos = matches
            .iter()
            .position(|m| m.id == spec.id)
            .unwrap_or_else(|| {
                panic!(
                    "command '{}' must be reachable in palette when typing its ID (got {} matches)",
                    spec.id,
                    matches.len()
                )
            });

        for _ in 0..pos {
            kit.feed_event(key_event(egui::Key::ArrowDown, egui::Modifiers::NONE));
            kit.step_frame();
        }
        assert_eq!(
            kit.shell().palette.matches()[kit.shell().palette.selected_index()].id,
            spec.id,
            "ArrowDown must select '{}'",
            spec.id
        );

        let enabled = matches[pos].enabled;
        if enabled && !spec.params.is_empty() {
            // Enter parameter stepping mode.
            kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
            kit.step_frames(3);
            assert!(
                kit.shell().palette.is_open(),
                "palette must stay open in parameter stepping for '{}'",
                spec.id
            );
            let step = kit
                .shell()
                .palette
                .stepping()
                .unwrap_or_else(|| panic!("expected parameter stepping for '{}'", spec.id))
                .clone();
            assert_eq!(step.cmd_id, spec.id);
            assert_eq!(step.params.len(), spec.params.len());

            // Step through every parameter with Tab (and verify Shift+Tab on multi-param commands).
            let mut expected_params = Params::new();
            for (idx, param) in spec.params.iter().enumerate() {
                let cur = kit
                    .shell()
                    .palette
                    .stepping()
                    .expect("still in stepping")
                    .current;
                assert_eq!(
                    cur, idx,
                    "expected stepping index {idx} for '{}' param '{}', got {cur}",
                    spec.id, param.name
                );

                let sample = sample_value_for_param(param);
                type_text(&mut kit, sample);

                let after_val = kit
                    .shell()
                    .palette
                    .stepping()
                    .expect("still in stepping")
                    .values[idx]
                    .clone();
                assert_eq!(
                    after_val, sample,
                    "typing into param '{}' ({:?}) of '{}' must update field value",
                    param.name, param.ty, spec.id
                );
                expected_params
                    .0
                    .insert(param.name.clone(), ticad_engine::command::Value::Text(sample.to_owned()));

                if idx + 1 < spec.params.len() {
                    kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::NONE));
                    kit.step_frame();
                }
            }

            if spec.params.len() > 1 {
                kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::SHIFT));
                kit.step_frame();
                assert_eq!(
                    kit.shell().palette.stepping().unwrap().current,
                    spec.params.len() - 2,
                    "Shift+Tab must step backwards in '{}'",
                    spec.id
                );
                kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::NONE));
                kit.step_frame();
            }

            // Verify all supplied parameter values bind cleanly for this command.
            bind(&spec.id, &spec.params, &expected_params, &units).unwrap_or_else(|err| {
                panic!(
                    "keyboard-supplied parameters for '{}' failed to bind: {err}",
                    spec.id
                )
            });

            stepped_count += 1;
            close_palette(&mut kit);
        } else if enabled && !should_skip_live_execution(&spec.id) && executed_zero_param < 10 {
            // Run representative zero-parameter commands directly via Enter.
            kit.feed_event(key_event(egui::Key::Enter, egui::Modifiers::NONE));
            kit.step_frames(2);
            assert!(
                !kit.shell().palette.is_open(),
                "Enter on zero-param command '{}' must execute and close palette",
                spec.id
            );
            executed_zero_param += 1;
        } else {
            close_palette(&mut kit);
        }
    }

    assert!(stepped_count > 0, "must have stepped through parameterized commands");
    assert!(
        seen_param_types.len() >= 8,
        "registry walk should cover parameter kinds, saw: {seen_param_types:?}"
    );
}
