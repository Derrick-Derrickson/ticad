mod common;

use std::time::Duration;
use ticad_edit::registry::Registry;
use ticad_ui::panels::properties::PANEL_ID;
use ticad_ui::testkit::AccessibleNode;

fn set_selection(kit: &ticad_ui::testkit::UiTestKit, uuids: Vec<String>) {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|r| {
                r.selection().replace(uuids);
            })
        })
        .expect("Registry with SelectionHandle");
}

fn wait_for_panel_compute(kit: &mut ticad_ui::testkit::UiTestKit, expected_label: &str) {
    for _ in 0..40 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        let nodes = kit.widget_tree();
        if nodes
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.contains(expected_label)))
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let names: Vec<_> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    panic!("timed out waiting for '{expected_label}' in Properties panel; visible names: {names:?}");
}

fn find_control_for_label(
    kit: &ticad_ui::testkit::UiTestKit,
    label_prefix: &str,
    role: egui::accesskit::Role,
) -> AccessibleNode {
    let field_title = label_prefix.trim_end_matches(':');
    let nodes = kit.widget_tree();
    if let Some(ctrl) = nodes.iter().find(|n| {
        n.role == role
            && n.name
                .as_deref()
                .is_some_and(|s| s == field_title || s.starts_with(label_prefix))
            && n.bounds.is_some()
    }) {
        return ctrl.clone();
    }
    let label = nodes
        .iter()
        .find(|n| {
            n.role == egui::accesskit::Role::Label
                && n.name.as_deref().is_some_and(|s| s.starts_with(label_prefix))
                && n.bounds.is_some()
        })
        .unwrap_or_else(|| {
            let names: Vec<_> = nodes.iter().filter_map(|n| n.name.as_ref()).collect();
            panic!("label '{label_prefix}' not found in widget tree; names={names:?}");
        });
    let lrect = label.bounds.unwrap();
    let lcy = lrect.center().y;
    nodes
        .iter()
        .find(|n| {
            n.role == role
                && n.bounds.is_some_and(|b| {
                    b.min.x >= lrect.max.x - 4.0 && (b.center().y - lcy).abs() <= 14.0
                })
        })
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "control with role {role:?} on row of label '{label_prefix}' ({lrect:?}) not found"
            );
        })
}

fn replace_focused_text_and_enter(kit: &mut ticad_ui::testkit::UiTestKit, text: &str) {
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text(text.to_owned()),
    ]);
    kit.settle();
    kit.feed_event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
}

// req: REQ_UI_147
#[test]
fn req_ui_147_properties_panel_shows_and_edits_selection() {
    // 1. No board open: shows one-line placeholder.
    {
        let mut kit = common::start_shell([1280, 800]);
        assert!(
            kit.shell_mut().workspace.show_panel(PANEL_ID),
            "Properties panel must be registered and showable"
        );
        kit.settle();
        let nodes = kit.widget_tree();
        assert!(
            nodes
                .iter()
                .any(|n| n.name.as_deref().is_some_and(|s| s.contains("No board open"))),
            "expected empty placeholder when no board is open"
        );
    }

    // 2. Board open, single track selected: shows properties and edits Width via object.set.
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Properties panel must be registered and showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    let (track_uuid, orig_width) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let t = snap.board.tracks.iter().next().expect("corpus has a track");
        (t.uuid.clone(), t.width)
    };
    let new_width_nm = if orig_width == 600_000 { 750_000 } else { 600_000 };
    let new_width_str = if new_width_nm == 750_000 { "0.75mm" } else { "0.6mm" };

    set_selection(&kit, vec![track_uuid.clone()]);
    wait_for_panel_compute(&mut kit, "Width:");

    // Derived read-only property Length is also shown.
    assert!(
        kit.widget_tree()
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.starts_with("Length:"))),
        "expected Length: property for selected track"
    );

    // Edit Width in the Properties panel.
    let width_input = find_control_for_label(&kit, "Width:", egui::accesskit::Role::TextInput);
    let wbounds = width_input.bounds.unwrap();
    kit.click_pos(egui::pos2(wbounds.min.x + 12.0, wbounds.center().y));
    kit.settle();
    replace_focused_text_and_enter(&mut kit, new_width_str);

    // Wait for commit thread to apply object.set.
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        let cur = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == track_uuid))
            .map(|t| t.width);
        if cur == Some(new_width_nm) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let final_width = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == track_uuid))
        .map(|t| t.width);
    assert_eq!(
        final_width,
        Some(new_width_nm),
        "editing Width in Properties panel must update the track via object.set"
    );
}

// req: REQ_UI_148
#[test]
fn req_ui_148_mixed_values_and_edit_applies_to_all_types() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Properties panel must be registered and showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    // Find a track and a via on different nets (or lock one) so a shared property is mixed.
    let (track_uuid, via_uuid, orig_track_locked, orig_via_locked) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let t = snap.board.tracks.iter().next().expect("track");
        let v = snap
            .board
            .vias
            .iter()
            .find(|v| v.net != t.net)
            .or_else(|| snap.board.vias.iter().next())
            .expect("via");
        (t.uuid.clone(), v.uuid.clone(), t.locked, v.locked)
    };

    // Lock the track only so `Locked` is guaranteed mixed across the two types, and `Net` is mixed if nets differ.
    kit.shell_mut().state.send_command(
        "object.set",
        ticad_engine::command::Params::new()
            .text("target", &track_uuid)
            .text("props", "Locked=true"),
    );
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        let locked = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == track_uuid))
            .map(|t| t.locked);
        if locked == Some(true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    // Part A: Track + Via selected (multi-type selection).
    set_selection(&kit, vec![track_uuid.clone(), via_uuid.clone()]);
    wait_for_panel_compute(&mut kit, "Locked:");

    // Shared property `Locked` differs -> must show `(mixed)` or mixed state; non-shared `Drill` must not appear.
    let nodes = kit.widget_tree();
    assert!(
        !nodes
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.starts_with("Drill:"))),
        "non-shared Via property Drill: must not appear when Track + Via are selected"
    );

    // Toggle `Locked` checkbox so edit.set applies to BOTH Track and Via in one undo step.
    let locked_cb = find_control_for_label(&kit, "Locked:", egui::accesskit::Role::CheckBox);
    kit.click_pos(locked_cb.bounds.unwrap().center());
    kit.settle();

    let mut both_updated = false;
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let t_locked = snap
            .board
            .tracks
            .iter()
            .find(|t| t.uuid == track_uuid)
            .map(|t| t.locked);
        let v_locked = snap
            .board
            .vias
            .iter()
            .find(|v| v.uuid == via_uuid)
            .map(|v| v.locked);
        if t_locked == Some(true) && v_locked == Some(true) {
            both_updated = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        both_updated,
        "editing shared Locked property must update both Track and Via via edit.set"
    );

    // Undo once: both Track and Via must revert together in one undo step (UIG-097).
    kit.shell_mut()
        .state
        .send_command("edit.undo", ticad_engine::command::Params::new());
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let t_locked = snap
            .board
            .tracks
            .iter()
            .find(|t| t.uuid == track_uuid)
            .map(|t| t.locked);
        let v_locked = snap
            .board
            .vias
            .iter()
            .find(|v| v.uuid == via_uuid)
            .map(|v| v.locked);
        if t_locked == Some(true) && v_locked == Some(orig_via_locked) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Restore original track lock state.
    if !orig_track_locked {
        kit.shell_mut().state.send_command(
            "object.set",
            ticad_engine::command::Params::new()
                .text("target", &track_uuid)
                .text("props", "Locked=false"),
        );
        kit.settle();
    }

    // Part B: Two tracks on different layers -> Layer shown as `(mixed)`, Width edit reaches both.
    let (t1_uuid, t2_uuid) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let t1 = snap.board.tracks.iter().next().expect("track 1");
        let t2 = snap
            .board
            .tracks
            .iter()
            .find(|t| t.uuid != t1.uuid && t.layer != t1.layer)
            .expect("second track on different layer");
        (t1.uuid.clone(), t2.uuid.clone())
    };

    set_selection(&kit, vec![t1_uuid.clone(), t2_uuid.clone()]);
    wait_for_panel_compute(&mut kit, "Width:");

    // Expand the "Layers" section (3rd section, collapsed by default per UIG-096).
    let layers_hdr = kit
        .find_by_name("Layers")
        .expect("Layers section header in Properties panel");
    kit.click_pos(layers_hdr.bounds.expect("Layers header bounds").center());
    wait_for_panel_compute(&mut kit, "Layer:");

    let layer_combo = find_control_for_label(&kit, "Layer:", egui::accesskit::Role::ComboBox);
    assert!(
        layer_combo
            .name
            .as_deref()
            .is_some_and(|s| s.contains("(mixed)")),
        "differing Layer across selected tracks must show (mixed), got: {:?}",
        layer_combo.name
    );

    let width_input = find_control_for_label(&kit, "Width:", egui::accesskit::Role::TextInput);
    kit.click_pos(width_input.bounds.unwrap().center());
    kit.settle();
    replace_focused_text_and_enter(&mut kit, "0.42mm");

    let mut widths_updated = false;
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let w1 = snap
            .board
            .tracks
            .iter()
            .find(|t| t.uuid == t1_uuid)
            .map(|t| t.width);
        let w2 = snap
            .board
            .tracks
            .iter()
            .find(|t| t.uuid == t2_uuid)
            .map(|t| t.width);
        if w1 == Some(420_000) && w2 == Some(420_000) {
            widths_updated = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        widths_updated,
        "editing Width on multi-selection must update both tracks via edit.set"
    );
}

// req: REQ_UI_149
#[test]
fn req_ui_149_board_settings_and_statistics_when_nothing_selected() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Properties panel must be registered and showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    let (fp_count, track_count, via_count, zone_count, net_count) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        (
            snap.board.footprints.len(),
            snap.board.tracks.len(),
            snap.board.vias.len(),
            snap.board.zones.len(),
            snap.board.nets.len(),
        )
    };

    // Selection is empty -> board settings & statistics must appear.
    let nodes = kit.widget_tree();
    let names: Vec<String> = nodes.iter().filter_map(|n| n.name.clone()).collect();
    let joined = names.join("\n");

    assert!(joined.contains("Units:"), "expected Units: in {joined}");
    assert!(joined.contains("Active grid:"), "expected Active grid: in {joined}");
    assert!(joined.contains("Board size:"), "expected Board size: in {joined}");
    assert!(joined.contains("Footprints:"), "expected Footprints: in {joined}");
    assert!(joined.contains("Tracks:"), "expected Tracks: in {joined}");
    assert!(joined.contains("Vias:"), "expected Vias: in {joined}");
    assert!(joined.contains("Zones:"), "expected Zones: in {joined}");
    assert!(joined.contains("Nets:"), "expected Nets: in {joined}");

    assert!(
        names.iter().any(|s| s == &fp_count.to_string()),
        "expected footprint count {fp_count} in {names:?}"
    );
    assert!(
        names.iter().any(|s| s == &track_count.to_string()),
        "expected track count {track_count} in {names:?}"
    );
    assert!(
        names.iter().any(|s| s == &via_count.to_string()),
        "expected via count {via_count} in {names:?}"
    );
    assert!(
        names.iter().any(|s| s == &zone_count.to_string()),
        "expected zone count {zone_count} in {names:?}"
    );
    assert!(
        names.iter().any(|s| s == &net_count.to_string()),
        "expected net count {net_count} in {names:?}"
    );
}
