//! T2.590 Text and units polish tests (UIG-118, UIG-124, UIG-126).

mod common;

use std::collections::BTreeMap;
use ticad_edit::appearance::Appearance;
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::commands::registry;
use ticad_model::numeric::LengthUnit;
use ticad_model::LayerId;
use ticad_ui::dialogs::board_setup_pages::PredefinedSizesPage;
use ticad_ui::dialogs::board_setup_stack::{LayerStackPage, LayersPage};
use ticad_ui::panels::layers::layer_rows_from_board;
use ticad_ui::panels::properties::{compute_selection_properties, PANEL_ID as PROPS_PANEL_ID};
use ticad_ui::tokens::Tokens;
use ticad_ui::widgets::{
    FieldKind, FieldValue, FormField, FormSection, PropertyForm, PropertyFormOptions,
};

fn is_title_case(title: &str) -> bool {
    const SMALL: &[&str] = &[
        "a", "an", "and", "as", "at", "by", "for", "from", "in", "into", "of", "on", "or", "the",
        "to", "with",
    ];
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    for (i, w) in words.iter().enumerate() {
        let mut parts = w.split(['-', '/']).peekable();
        let mut part_idx = 0;
        while let Some(p) = parts.next() {
            let trimmed = p.trim_matches(|c: char| matches!(c, '(' | ')' | '"' | ',' | '.'));
            let is_small = SMALL.iter().any(|s| s.eq_ignore_ascii_case(trimmed));
            let is_edge =
                (i == 0 && part_idx == 0) || (i == words.len() - 1 && parts.peek().is_none());
            if let Some(first) = trimmed.chars().next()
                && (is_edge || !is_small)
                && first.is_lowercase()
            {
                return false;
            }
            part_idx += 1;
        }
    }
    true
}

#[test]
fn lengths_display_at_fixed_precision() {
    // 1. Board Setup: Layer Stack & Predefined Sizes display fixed precision (4 decimals in mm).
    let mut kit = common::start_with_corpus("cm5_minima/CM5_MINIMA_3.kicad_pcb", [1280, 800]);
    {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let pending = BTreeMap::new();
        let stack_model = LayerStackPage::build_table_model(board, &pending, LengthUnit::Mm, false);
        assert!(
            !stack_model.rows.is_empty(),
            "CM5_MINIMA_3 must have stack layers"
        );
        for row in &stack_model.rows {
            let disp = row.cells[3].display_str();
            let num = disp.strip_suffix(" mm").unwrap_or_else(|| {
                panic!("expected ' mm' suffix in stack thickness '{disp}'");
            });
            let frac = num.split('.').nth(1).unwrap_or("");
            assert_eq!(
                frac.len(),
                4,
                "stack thickness '{disp}' must have 4 decimal places in mm"
            );
        }

        let track_model =
            PredefinedSizesPage::build_track_table_model(board, &pending, LengthUnit::Mm, false);
        for row in &track_model.rows {
            let disp = row.cells[0].display_str();
            let num = disp.strip_suffix(" mm").unwrap_or_else(|| {
                panic!("expected ' mm' suffix in track width '{disp}'");
            });
            let frac = num.split('.').nth(1).unwrap_or("");
            assert_eq!(
                frac.len(),
                4,
                "predefined track width '{disp}' must have 4 decimal places in mm"
            );
        }
    }

    // 2. PropertyForm with fixed_precision_lengths enabled (as used in Properties panel and Board Setup).
    let sections = vec![FormSection::new(
        "Geometry",
        vec![FormField::new(
            "width",
            "Width",
            FieldKind::Length {
                unit: LengthUnit::Mm,
                optional: false,
            },
            FieldValue::Length(1_600_000),
        )],
    )];
    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("fixed_prec_test");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm).with_fixed_precision_lengths(true);
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        form.show(ui, &sections, &tokens, &opts);
    });
    out.textures_delta.clear();
    assert_eq!(form.field_draft("width"), Some("1.6000 mm"));

    // 3. Properties panel on a real corpus track displays fixed-precision mm.
    assert!(
        kit.shell_mut().workspace.show_panel(PROPS_PANEL_ID),
        "Properties panel must be showable"
    );
    kit.settle();
    let snap = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot")
        .clone();
    let track_uuid = snap
        .board
        .tracks
        .iter()
        .next()
        .expect("corpus has a track")
        .uuid
        .clone();
    let computed = compute_selection_properties(&snap, &[track_uuid], LengthUnit::Mm);
    let mut props_form = PropertyForm::new("props_fixed_test");
    let mut out2 = ctx.run_ui(egui::RawInput::default(), |ui| {
        props_form.show(ui, &computed.sections, &tokens, &opts);
    });
    out2.textures_delta.clear();
    let width_field_name = computed
        .sections
        .iter()
        .flat_map(|s| &s.fields)
        .find(|f| matches!(f.kind, FieldKind::Length { .. }))
        .map(|f| f.name.clone())
        .expect("track must have a Length field");
    let width_draft = props_form
        .field_draft(&width_field_name)
        .expect("track must have width draft");
    let frac = width_draft
        .strip_suffix(" mm")
        .and_then(|n| n.split('.').nth(1))
        .unwrap_or("");
    assert_eq!(
        frac.len(),
        4,
        "Properties panel track width '{width_draft}' must have 4 decimals in mm"
    );
}

#[test]
fn command_titles_are_title_case() {
    let reg = registry();
    let mut bad = Vec::new();
    for spec in reg.iter() {
        if spec.title.contains("...") || !is_title_case(&spec.title) {
            bad.push(format!("{}: {:?}", spec.id, spec.title));
        }
    }
    assert!(
        bad.is_empty(),
        "command titles not in Title Case (UIG-118):\n{}",
        bad.join("\n")
    );
}

#[test]
fn layer_names_consistent_across_ui() {
    let kit = common::start_with_corpus("cm5_minima/CM5_MINIMA_3.kicad_pcb", [1280, 800]);
    let snap = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot")
        .clone();
    let board = snap.board.as_ref();

    // 1. Layers panel display names.
    let app = Appearance::default();
    let theme = CanvasTheme::standard_dark();
    let panel_rows = layer_rows_from_board(board, &app, &theme);
    let panel_silk = panel_rows
        .iter()
        .find(|r| r.id == LayerId::F_SILKS)
        .expect("F.SilkS in Layers panel");
    assert_eq!(panel_silk.display_name, "F.Silkscreen");

    // 2. Board Setup Layer Stack & Layers pages match Layers panel and capitalise Dielectrics.
    let pending = BTreeMap::new();
    let stack_model = LayerStackPage::build_table_model(board, &pending, LengthUnit::Mm, false);
    assert!(
        stack_model
            .rows
            .iter()
            .any(|r| r.cells[0].display_str() == "F.Silkscreen"),
        "Layer Stack must display F.Silkscreen, not F.SilkS"
    );
    assert!(
        !stack_model
            .rows
            .iter()
            .any(|r| r.cells[0].display_str() == "F.SilkS"),
        "Layer Stack must not display raw F.SilkS"
    );
    assert!(
        stack_model
            .rows
            .iter()
            .any(|r| r.cells[0].display_str() == "Dielectric 1"),
        "Layer Stack must capitalise Dielectric 1"
    );

    let layers_model = LayersPage::build_table_model(board, &pending, false);
    assert!(
        layers_model
            .rows
            .iter()
            .any(|r| r.cells[0].display_str() == "F.Silkscreen"),
        "Board Setup Layers page must display F.Silkscreen"
    );

    // 3. Properties panel layer options and value match Layers panel.
    let track_uuid = snap
        .board
        .tracks
        .iter()
        .next()
        .map(|t| t.uuid.clone())
        .expect("CM5_MINIMA_3 must have a track");
    let computed = compute_selection_properties(&snap, &[track_uuid], LengthUnit::Mm);
    let layer_field = computed
        .sections
        .iter()
        .flat_map(|s| &s.fields)
        .find(|f| matches!(f.kind, FieldKind::Layer { .. }))
        .expect("track must have a Layer field");
    if let FieldKind::Layer { options } = &layer_field.kind {
        assert!(
            options.iter().any(|o| o == "F.Silkscreen"),
            "Properties layer combo must contain F.Silkscreen: {options:?}"
        );
        assert!(
            !options.iter().any(|o| o == "F.SilkS"),
            "Properties layer combo must not contain raw F.SilkS: {options:?}"
        );
    } else {
        panic!("expected FieldKind::Layer");
    }

    // 4. Select filter summary and status bar active layer match Layers panel.
    let filter = ticad_edit::pick::Filter {
        layer: Some(LayerId::F_SILKS),
        ..Default::default()
    };
    let filter_summary =
        ticad_ui::panels::select_filter::summarize_filter_with_layers(&filter, &board.layers)
            .expect("filter summary");
    assert!(
        filter_summary.contains("F.Silkscreen") && !filter_summary.contains("F.SilkS"),
        "Select filter summary must show F.Silkscreen: {filter_summary}"
    );

    if let Some(ah) = kit.shell().state.appearance_handle().cloned() {
        ah.set_active_layer(LayerId::F_SILKS);
    }
    let mut kit = kit;
    ticad_ui::status_fields::sync_status_fields(&mut kit.shell_mut().state);
    assert_eq!(
        kit.shell().state.status.layer.as_deref(),
        Some("F.Silkscreen"),
        "Status bar active layer must show F.Silkscreen"
    );

    // 5. Board with no user names (e.g. KiCad 5 / library-layer boards):
    // Selection Filter combo label & Query Builder display name must still use Layers-panel names.
    let no_user_layers = vec![
        ticad_model::LayerDef {
            id: LayerId::F_SILKS,
            kind: "user".to_owned(),
            user_name: None,
            function: None,
        },
        ticad_model::LayerDef {
            id: LayerId::DWGS_USER,
            kind: "user".to_owned(),
            user_name: None,
            function: None,
        },
    ];
    assert_eq!(
        ticad_ui::panels::select_filter::layer_filter_label(LayerId::F_SILKS, &no_user_layers),
        "F.Silkscreen",
        "Select filter combo label must show F.Silkscreen when user_name is None"
    );
    assert_eq!(
        ticad_ui::panels::select_filter::layer_filter_label(LayerId::DWGS_USER, &no_user_layers),
        "User.Drawings",
        "Select filter combo label must show User.Drawings when user_name is None"
    );
    assert_eq!(
        ticad_ui::panels::select_filter::layer_filter_label(LayerId::B_SILKS, &no_user_layers),
        "B.Silkscreen",
        "Select filter combo label fallback must show B.Silkscreen when layer is absent"
    );
    assert_eq!(
        ticad_ui::panels::layers::layer_def_display_name(&no_user_layers[0]),
        "F.Silkscreen",
        "layer_def_display_name must show F.Silkscreen when user_name is None"
    );
    assert_eq!(
        ticad_ui::panels::layers::layer_def_display_name(&no_user_layers[1]),
        "User.Drawings",
        "layer_def_display_name must show User.Drawings when user_name is None"
    );
}

#[test]
fn user_named_layer_editable_in_properties_panel() {
    use std::time::Duration;
    use ticad_edit::Registry;
    use ticad_engine::command::Params;

    let mut kit = common::start_with_corpus("cm5_minima/CM5_MINIMA_3.kicad_pcb", [1280, 800]);
    assert!(
        kit.shell_mut().workspace.show_panel(PROPS_PANEL_ID),
        "Properties panel must be showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    // Rename In1.Cu to a custom user name "GND" via layer.rename.
    kit.shell_mut().state.send_command(
        "layer.rename",
        Params::new().text("layer", "In1.Cu").text("name", "GND"),
    );
    let mut renamed = false;
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        if kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.layer_by_name("GND"))
            == Some(LayerId::inner(1))
        {
            renamed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(renamed, "layer.rename must set user name GND on In1.Cu");

    // Select a track currently on F.Cu.
    let track_uuid = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot")
        .board
        .tracks
        .iter()
        .find(|t| t.layer == LayerId::F_CU)
        .map(|t| t.uuid.clone())
        .expect("CM5_MINIMA_3 must have a track on F.Cu");

    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|r| {
                r.selection().replace(vec![track_uuid.clone()]);
            })
        })
        .expect("Registry with SelectionHandle");

    // Wait for Properties panel to compute selection properties.
    let mut has_layers_hdr = false;
    for _ in 0..40 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        if kit.find_by_name("Layers").is_some() {
            has_layers_hdr = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(has_layers_hdr, "Properties panel must show Layers section");

    // Expand Layers section if collapsed, then locate the Layer ComboBox.
    if kit
        .widget_tree()
        .iter()
        .all(|n| n.role != egui::accesskit::Role::ComboBox || !n.name.as_deref().is_some_and(|s| s.starts_with("Layer:")))
    {
        let hdr = kit.find_by_name("Layers").expect("Layers header");
        kit.click_pos(hdr.bounds.expect("Layers header bounds").center());
        kit.settle();
    }

    let layer_combo = kit
        .widget_tree()
        .into_iter()
        .find(|n| {
            n.role == egui::accesskit::Role::ComboBox
                && n.name.as_deref().is_some_and(|s| s.starts_with("Layer:"))
                && n.bounds.is_some()
        })
        .expect("Layer ComboBox in Properties panel");
    let cbounds = layer_combo.bounds.expect("Layer ComboBox bounds");
    kit.click_pos(egui::pos2(cbounds.min.x + 12.0, cbounds.center().y));
    kit.settle();

    let gnd_opt = kit
        .find_by_name("GND")
        .expect("user-named layer 'GND' in Layer ComboBox popup");
    kit.click_pos(gnd_opt.bounds.expect("GND option bounds").center());
    kit.settle();

    // Verify the track's layer updated to In1.Cu via object.set.
    let mut updated = false;
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        let layer = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == track_uuid))
            .map(|t| t.layer);
        if layer == Some(LayerId::inner(1)) {
            updated = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        updated,
        "picking user-named layer 'GND' in Properties panel must move track to In1.Cu"
    );
}

#[test]
fn user_named_layer_editable_and_pasteable_in_object_list() {
    use std::time::Duration;
    use ticad_edit::Registry;
    use ticad_engine::command::Params;
    use ticad_ui::panels::object_list::PANEL_ID as OBJECT_LIST_PANEL_ID;
    use ticad_ui::panels::DockEdge;

    let mut kit = common::start_with_corpus("cm5_minima/CM5_MINIMA_3.kicad_pcb", [1280, 800]);
    assert!(
        kit.shell_mut().workspace.show_panel(OBJECT_LIST_PANEL_ID),
        "Object List panel must be showable"
    );
    assert!(
        kit.shell_mut()
            .workspace
            .dock_panel(OBJECT_LIST_PANEL_ID, DockEdge::Center),
        "Object List panel must be dockable"
    );
    assert!(kit.shell_mut().workspace.show_panel(OBJECT_LIST_PANEL_ID));
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    // Rename In1.Cu to a custom user name "GND" via layer.rename.
    kit.shell_mut().state.send_command(
        "layer.rename",
        Params::new().text("layer", "In1.Cu").text("name", "GND"),
    );
    let mut renamed = false;
    for _ in 0..30 {
        kit.step_frame();
        kit.settle();
        if kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.layer_by_name("GND"))
            == Some(LayerId::inner(1))
        {
            renamed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(renamed, "layer.rename must set user name GND on In1.Cu");

    // Select two tracks currently on F.Cu.
    let fcu_tracks: Vec<String> = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot")
        .board
        .tracks
        .iter()
        .filter(|t| t.layer == LayerId::F_CU)
        .take(2)
        .map(|t| t.uuid.clone())
        .collect();
    assert_eq!(fcu_tracks.len(), 2, "CM5_MINIMA_3 must have at least 2 tracks on F.Cu");
    let t1_uuid = fcu_tracks[0].clone();
    let t2_uuid = fcu_tracks[1].clone();

    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|r| {
                r.selection().replace(vec![t1_uuid.clone(), t2_uuid.clone()]);
            })
        })
        .expect("Registry with SelectionHandle");

    // Wait for Object List to populate with Layer column and 2 rows.
    let mut layer_hdr = None;
    for _ in 0..50 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        let tree = kit.widget_tree();
        if let Some(hdr) = tree.iter().find(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s == "Layer")
                && n.bounds.is_some()
        }) {
            let rows_count = tree
                .iter()
                .filter(|n| {
                    n.role == egui::accesskit::Role::Button
                        && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                        && n.bounds.is_some()
                })
                .count();
            if rows_count == 2 {
                layer_hdr = Some(hdr.clone());
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let layer_hdr = layer_hdr.expect("Layer column header in Object List");
    let mut rows: Vec<_> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                && n.bounds.is_some()
        })
        .collect();
    rows.sort_by(|a, b| a.bounds.unwrap().min.y.total_cmp(&b.bounds.unwrap().min.y));
    assert_eq!(rows.len(), 2);

    // 1. Double-click Layer cell of row 0, enter "GND", and commit with Enter.
    let row0_layer_pos = egui::pos2(
        layer_hdr.bounds.unwrap().center().x,
        rows[0].bounds.unwrap().center().y,
    );
    kit.click_pos(row0_layer_pos);
    kit.click_pos(row0_layer_pos);
    kit.settle();
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text("GND".to_owned()),
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    kit.settle();

    let mut moved_by_edit = false;
    for _ in 0..40 {
        kit.step_frame();
        kit.settle();
        let layer = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == t1_uuid))
            .map(|t| t.layer);
        if layer == Some(LayerId::inner(1)) {
            moved_by_edit = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        moved_by_edit,
        "committing user-named layer 'GND' in Object List cell must move track 1 to In1.Cu"
    );

    // 2. Click row 0's Layer cell (now displaying "GND"), press F2+Enter unchanged -> no error.
    kit.click_pos(row0_layer_pos);
    kit.settle();
    kit.feed_event(egui::Event::Key {
        key: egui::Key::F2,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
    kit.feed_event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
    for _ in 0..10 {
        kit.step_frame();
        kit.settle();
    }
    assert!(
        kit.widget_tree()
            .iter()
            .all(|n| !n.name.as_deref().is_some_and(|s| s.contains("unknown layer"))),
        "F2+Enter on unchanged user-named layer cell must not fail with unknown layer"
    );

    // 3. Click row 1's Layer cell and paste "GND" -> moves track 2 to In1.Cu.
    let mut rows: Vec<_> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                && n.bounds.is_some()
        })
        .collect();
    rows.sort_by(|a, b| a.bounds.unwrap().min.y.total_cmp(&b.bounds.unwrap().min.y));
    assert_eq!(rows.len(), 2);
    let row1_layer_pos = egui::pos2(
        layer_hdr.bounds.unwrap().center().x,
        rows[1].bounds.unwrap().center().y,
    );
    kit.click_pos(row1_layer_pos);
    kit.settle();
    kit.feed_event(egui::Event::Paste("GND".to_owned()));
    kit.settle();

    let mut moved_by_paste = false;
    for _ in 0..40 {
        kit.step_frame();
        kit.settle();
        let layer = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == t2_uuid))
            .map(|t| t.layer);
        if layer == Some(LayerId::inner(1)) {
            moved_by_paste = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        moved_by_paste,
        "pasting user-named layer 'GND' into Object List Layer cell must move track 2 to In1.Cu"
    );
}

#[test]
fn editing_y_preserves_off_grid_x() {
    let sections = vec![FormSection::new(
        "Geometry",
        vec![FormField::new(
            "Pos",
            "Position",
            FieldKind::Point {
                unit: LengthUnit::Mm,
            },
            FieldValue::Point(12_345_678, 5_000_000),
        )],
    )];
    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("point_preserve_test");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm).with_fixed_precision_lengths(true);

    // Frame 1: lay out and verify unfocused fixed-precision readout.
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        form.show(ui, &sections, &tokens, &opts);
    });
    out.textures_delta.clear();
    assert_eq!(form.field_draft("Pos"), Some("12.3457 mm"));
    let rect = form.field_rect("Pos").expect("Pos field rect");

    // Frame 2: click the Y input (right half of the Point field).
    let y_pos = egui::pos2(rect.right() - 12.0, rect.center().y);
    let mut raw = egui::RawInput::default();
    raw.events.push(egui::Event::PointerMoved(y_pos));
    raw.events.push(egui::Event::PointerButton {
        pos: y_pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    raw.events.push(egui::Event::PointerButton {
        pos: y_pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out2 = ctx.run_ui(raw, |ui| {
        form.show(ui, &sections, &tokens, &opts);
    });
    out2.textures_delta.clear();

    // Frame 3: select all in Y, type "6", and press Enter.
    let mut raw = egui::RawInput::default();
    raw.events.push(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    raw.events.push(egui::Event::Text("6".to_owned()));
    raw.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut edits = Vec::new();
    let mut out3 = ctx.run_ui(raw, |ui| {
        edits = form.show(ui, &sections, &tokens, &opts);
    });
    out3.textures_delta.clear();

    assert_eq!(edits.len(), 1, "expected 1 committed edit");
    assert_eq!(edits[0].name, "Pos");
    assert_eq!(
        edits[0].value, "12.345678mm 6mm",
        "editing Y must preserve off-grid X exactly without rounding"
    );
}

#[test]
fn board_setup_table_cell_edit_preserves_exact_value() {
    use ticad_ui::widgets::{
        ColumnKind, ItemTable, ItemTableState, TableColumn, TableModel, TableRow,
    };

    let thickness_nm: i64 = 17_780; // 0.01778 mm -> displays as "0.0178 mm"
    let unit = LengthUnit::Mm;
    let model = TableModel {
        version: 1,
        columns: vec![
            TableColumn {
                id: "name".to_owned(),
                title: "Name".to_owned(),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 100.0,
            },
            TableColumn {
                id: "thickness".to_owned(),
                title: "Thickness".to_owned(),
                unit: Some("mm".to_owned()),
                kind: ColumnKind::Number,
                editable: true,
                default_width: 100.0,
            },
        ],
        rows: vec![TableRow {
            id: 0,
            cells: vec![
                ticad_ui::widgets::CellValue::Text("F.Cu".to_owned()),
                ticad_ui::widgets::CellValue::Number {
                    value: thickness_nm as f64 / unit.nm() as f64,
                    display: ticad_ui::widgets::format_length_readout(thickness_nm, unit),
                },
            ],
            editable_cells: Some(vec![false, true]),
        }],
        empty_message: String::new(),
    };
    assert_eq!(model.rows[0].cells[1].display_str(), "0.0178 mm");

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut state = ItemTableState::new(egui::Id::unique("board_setup_cell_edit_test"));
    let selection = std::collections::HashSet::new();

    // Frame 0: lay out the table so entries and body_id exist, then focus the body.
    let mut out0 = ctx.run_ui(egui::RawInput::default(), |ui| {
        ItemTable::show(ui, &tokens, &model, &mut state, &selection);
    });
    out0.textures_delta.clear();
    ctx.memory_mut(|m| m.request_focus(state.body_id()));

    // Frame 1: focus row 0, move to col 1, press F2 to start editing.
    state.focused_row = Some(0);
    state.focused_col = 1;
    let mut raw = egui::RawInput::default();
    raw.events.push(egui::Event::Key {
        key: egui::Key::F2,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut out1 = ctx.run_ui(raw, |ui| {
        ItemTable::show(ui, &tokens, &model, &mut state, &selection);
    });
    out1.textures_delta.clear();

    let edit = state.editing.as_ref().expect("F2 should start cell edit");
    assert_eq!(
        edit.buffer, "0.01778",
        "cell editor must seed the exact value, not the rounded display string"
    );

    // Frame 2: press Enter to commit without modifying the buffer.
    let mut raw2 = egui::RawInput::default();
    raw2.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut table_out = ticad_ui::widgets::TableOutput::default();
    let mut out2 = ctx.run_ui(raw2, |ui| {
        table_out = ItemTable::show(ui, &tokens, &model, &mut state, &selection);
    });
    out2.textures_delta.clear();

    let committed = table_out.edited_cell.expect("Enter should commit cell edit");
    assert_eq!(committed.value.display_str(), "0.01778");
}
