mod common;

use ticad_edit::appearance::ObjectClass;
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::registry::Registry;
use ticad_engine::command::Params;
use ticad_model::LayerId;
use ticad_ui::panels::layers::{layer_rows_from_board, PANEL_ID};

fn appearance(kit: &ticad_ui::testkit::UiTestKit) -> ticad_edit::appearance::Appearance {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|r| r.appearance().get())
        })
        .expect("Registry with AppearanceHandle")
}

fn current_theme(kit: &ticad_ui::testkit::UiTestKit) -> CanvasTheme {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|reg| {
                let app = reg.appearance().get();
                reg.theme_store()
                    .resolve(app.theme_name())
                    .unwrap_or_else(CanvasTheme::standard_dark)
            })
        })
        .expect("Registry")
}

fn wait_until(
    kit: &mut ticad_ui::testkit::UiTestKit,
    timeout: std::time::Duration,
    mut pred: impl FnMut(&ticad_ui::testkit::UiTestKit) -> bool,
) {
    let deadline = std::time::Instant::now() + timeout;
    while !pred(kit) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
        kit.step_frame();
    }
}

fn open_layers_panel(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Layers panel should be registered and showable"
    );
    kit.settle();
}

// req: REQ_UI_079
#[test]
fn req_ui_079_layer_panel_visibility_colour_active() {
    // 1. Empty state (UIG-103): no board open shows one-line placeholder.
    {
        let mut kit = common::start_shell([1280, 800]);
        open_layers_panel(&mut kit);
        let nodes = kit.widget_tree();
        assert!(
            nodes
                .iter()
                .any(|n| n.name.as_deref().is_some_and(|s| s.contains("No board open"))),
            "expected empty placeholder when no board is open; got: {:?}",
            nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
        );
    }

    // 2. Board open: lists layers, toggles visibility, opens theme colour swatch, selects active layer,
    //    and toggles object classes.
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_layers_panel(&mut kit);

    let board_layers = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot loaded")
        .board
        .layers
        .clone();
    assert!(!board_layers.is_empty(), "corpus board must have layers");

    // Every board layer is represented in the panel's row model, and visible rows appear in the UI.
    let model_rows = layer_rows_from_board(
        &kit.shell().state.snapshot.as_ref().unwrap().board,
        &appearance(&kit),
        &current_theme(&kit),
    );
    assert_eq!(model_rows.len(), board_layers.len());
    for (row, def) in model_rows.iter().zip(board_layers.iter()) {
        assert_eq!(row.id, def.id);
        assert_eq!(row.display_name, def.name());
    }
    let tree = kit.widget_tree();
    assert!(
        tree.iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.contains(&model_rows[0].display_name))
        }),
        "expected first layer '{}' to appear in Layers panel",
        model_rows[0].display_name
    );

    // Active layer starts at F.Cu; click active-layer selector for B.Cu.
    assert_eq!(appearance(&kit).active_layer(), LayerId::F_CU);
    kit.click_by_name("Set active layer B.Cu")
        .expect("active-layer selector for B.Cu");
    wait_until(&mut kit, std::time::Duration::from_secs(5), |k| {
        appearance(k).active_layer() == LayerId::B_CU
    });
    kit.settle();
    assert_eq!(
        appearance(&kit).active_layer(),
        LayerId::B_CU,
        "clicking active-layer selector should invoke layer.set and make B.Cu active"
    );

    // Visibility toggle: hide F.Cu via the panel toggle, then show it again.
    assert!(appearance(&kit).is_layer_visible(LayerId::F_CU));
    kit.click_by_name("Toggle visibility for F.Cu")
        .expect("visibility toggle for F.Cu");
    wait_until(&mut kit, std::time::Duration::from_secs(5), |k| {
        !appearance(k).is_layer_visible(LayerId::F_CU)
    });
    kit.settle();
    assert!(
        !appearance(&kit).is_layer_visible(LayerId::F_CU),
        "toggling F.Cu visibility should invoke layer.show and hide F.Cu"
    );
    kit.click_by_name("Toggle visibility for F.Cu")
        .expect("visibility toggle for F.Cu");
    wait_until(&mut kit, std::time::Duration::from_secs(5), |k| {
        appearance(k).is_layer_visible(LayerId::F_CU)
    });
    kit.settle();
    assert!(
        appearance(&kit).is_layer_visible(LayerId::F_CU),
        "toggling F.Cu visibility again should show F.Cu"
    );

    // Colour swatch: clicking swatch opens the theme colour editor for that layer,
    // and applying a new hex colour updates the theme via theme.set.
    let before_color = current_theme(&kit).layer_color(LayerId::F_CU);
    kit.click_by_name("Colour swatch for F.Cu")
        .expect("colour swatch for F.Cu");
    kit.settle();
    assert!(
        kit.find_by_name("Theme colour hex for F.Cu").is_some(),
        "clicking F.Cu colour swatch should open the theme colour picker"
    );
    // Apply a distinct colour via the hex input in the popup.
    let new_hex = "#12AB34";
    kit.click_by_name("Theme colour hex for F.Cu")
        .expect("hex input");
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text(new_hex.to_string()),
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    wait_until(&mut kit, std::time::Duration::from_secs(5), |k| {
        current_theme(k).layer_color(LayerId::F_CU) != before_color
    });
    kit.settle();
    let after_color = current_theme(&kit).layer_color(LayerId::F_CU);
    assert_ne!(
        before_color, after_color,
        "editing layer swatch colour should update the theme colour"
    );
    assert_eq!(after_color.to_hex(), new_hex);

    // Object classes section: toggle Tracks visibility via view.show.
    assert!(appearance(&kit).is_class_visible(ObjectClass::Track));
    kit.click_by_name("Tracks")
        .expect("object class toggle for Tracks");
    kit.settle();
    assert!(
        !appearance(&kit).is_class_visible(ObjectClass::Track),
        "toggling Tracks object class should invoke view.show"
    );

    // Smooth scrolling with 50 layers: open a 50-layer board, verify the 50th layer is initially
    // off-screen, scroll the layers ScrollArea, and verify the last layer becomes visible.
    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let temp_dir = TempDirGuard(
        std::env::temp_dir().join(format!("ticad-layers-50-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&temp_dir.0);
    std::fs::create_dir_all(&temp_dir.0).expect("create temp dir");
    let pcb_path = temp_dir.0.join("layers_50.kicad_pcb");

    let mut pcb = String::from("(kicad_pcb (version 20240108) (generator \"ticad-test\")\n  (layers\n");
    pcb.push_str("    (0 \"F.Cu\" signal)\n");
    for i in 1..=30u8 {
        pcb.push_str(&format!("    ({} \"In{i}.Cu\" signal)\n", 2 + 2 * i));
    }
    pcb.push_str("    (2 \"B.Cu\" signal)\n");
    for i in 1..=18u8 {
        pcb.push_str(&format!("    ({} \"User.{i}\" user)\n", 37 + 2 * i));
    }
    pcb.push_str("  )\n)\n");
    std::fs::write(&pcb_path, pcb).expect("write 50-layer kicad_pcb");

    let mut kit_50 =
        common::UiTestKit::new(Some(&pcb_path), [1280, 800]).expect("open 50-layer board");
    open_layers_panel(&mut kit_50);
    let snap_50 = kit_50.shell().state.snapshot.as_ref().expect("snapshot");
    assert_eq!(snap_50.board.layers.len(), 50);
    let rows_50 = layer_rows_from_board(&snap_50.board, &appearance(&kit_50), &current_theme(&kit_50));
    assert_eq!(rows_50.len(), 50);

    let first_row = kit_50
        .find_by_name("F.Cu | Signal | Front")
        .expect("first layer F.Cu should be visible before scrolling");
    let hover_pos = first_row
        .bounds
        .expect("first layer row bounds")
        .center();
    assert!(
        kit_50
            .widget_tree()
            .iter()
            .all(|n| !n.name.as_deref().is_some_and(|s| s.contains("User.18"))),
        "50th layer User.18 should be off-screen before scrolling"
    );

    kit_50.feed_event(egui::Event::PointerMoved(hover_pos));
    for _ in 0..8 {
        kit_50.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit_50.step_frame();
    }
    kit_50.settle();

    assert!(
        kit_50
            .widget_tree()
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.contains("User.18"))),
        "50th layer User.18 should appear in widget tree after scrolling"
    );
}

// req: REQ_UI_092
#[test]
fn req_ui_092_user_layer_names_shown() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_layers_panel(&mut kit);

    // pic_programmer defines user layer names "top_layer" (F.Cu) and "bottom_layer" (B.Cu).
    let tree = kit.widget_tree();
    assert!(
        tree.iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.contains("top_layer"))),
        "expected board user-defined layer name 'top_layer' in Layers panel"
    );

    // Rename F.Cu to a new user-defined name via layer.rename and wait for commit snapshot.
    let prev_rev = kit.shell().state.snapshot.as_ref().expect("snapshot").rev;
    let custom_name = "Top_Signal_Main";
    kit.shell_mut().state.send_command(
        "layer.rename",
        Params::new().text("layer", "F.Cu").text("name", custom_name),
    );
    for _ in 0..40 {
        kit.step_frame();
        if kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.rev > prev_rev)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    kit.settle();

    let tree = kit.widget_tree();
    assert!(
        tree.iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.contains(custom_name))),
        "expected user-defined layer name '{custom_name}' in Layers panel; got: {:?}",
        tree.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
}

// req: REQ_UI_093
#[test]
fn req_ui_093_layer_type_and_side_indicated() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_layers_panel(&mut kit);

    let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
    let rows = layer_rows_from_board(&snap.board, &appearance(&kit), &current_theme(&kit));

    let f_cu = rows.iter().find(|r| r.id == LayerId::F_CU).expect("F.Cu row");
    assert_eq!(f_cu.side_short, "F");
    assert!(!f_cu.type_label.is_empty());

    let b_cu = rows.iter().find(|r| r.id == LayerId::B_CU).expect("B.Cu row");
    assert_eq!(b_cu.side_short, "B");
    assert!(!b_cu.type_label.is_empty());

    if let Some(edge) = rows.iter().find(|r| r.id == LayerId::EDGE_CUTS) {
        assert_eq!(edge.side_short, "—");
        assert!(!edge.type_label.is_empty());
    }

    // Verify type and side are exposed as text/accessible labels in the rendered UI (UIG-133: not by colour alone).
    let tree = kit.widget_tree();
    assert!(
        tree.iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.contains(&f_cu.display_name) && s.contains("Signal") && s.contains("Front"))
        }),
        "expected F.Cu row to expose type 'Signal' and side 'Front' in accessible tree"
    );
    assert!(
        tree.iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.contains(&b_cu.display_name) && s.contains("Signal") && s.contains("Back"))
        }),
        "expected B.Cu row to expose type 'Signal' and side 'Back' in accessible tree"
    );
}
