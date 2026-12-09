mod common;

use ticad_edit::pick::{Filter, LockedFilter, SideFilter};
use ticad_edit::registry::Registry;
use ticad_edit::view::ViewportSize;
use ticad_model::LayerId;
use ticad_ui::panels::select_filter::{summarize_filter, summarize_filter_with_layers, PANEL_ID};

fn selection_items(kit: &ticad_ui::testkit::UiTestKit) -> Vec<String> {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|r| r.selection().items())
        })
        .expect("Registry with SelectionHandle")
}

fn clear_selection(kit: &ticad_ui::testkit::UiTestKit) {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|r| {
                r.selection().clear();
            })
        })
        .expect("Registry with SelectionHandle");
}

fn board_point_to_pos(kit: &ticad_ui::testkit::UiTestKit, pt: ticad_model::Point) -> egui::Pos2 {
    let canvas_rect = kit
        .regions()
        .canvas
        .expect("canvas region must be present");
    let vp = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let sp = kit.shell().state.editor.view.board_to_screen(pt, vp);
    egui::pos2(canvas_rect.min.x + sp.x as f32, canvas_rect.min.y + sp.y as f32)
}

// req: REQ_UI_114
#[test]
fn req_ui_114_filter_panel_toggles_types() {
    // 1. Empty state (UIG-103): no board open shows one-line placeholder.
    {
        let mut kit = common::start_shell([1280, 800]);
        assert!(
            kit.shell_mut().workspace.show_panel(PANEL_ID),
            "Selection Filter panel should be registered and showable"
        );
        kit.settle();
        let nodes = kit.widget_tree();
        assert!(
            nodes
                .iter()
                .any(|n| n.name.as_deref().is_some_and(|s| s.contains("No board open"))),
            "expected empty placeholder when no board is open; got: {:?}",
            nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
        );
    }

    // 2. Board open: toggling a type checkbox changes what a canvas click picks,
    //    the panel mutates editor-state's filter directly, status bar summarizes non-default
    //    filter, and Select All restores the default filter.
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    // Pick a track on F.Cu whose midpoint is inside the canvas.
    let (track_uuid, mid) = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot loaded")
        .board
        .tracks
        .iter()
        .find_map(|t| {
            if t.layer != LayerId::F_CU {
                return None;
            }
            match t.geom {
                ticad_model::TrackGeom::Segment { a, b } => Some((
                    t.uuid.clone(),
                    ticad_model::Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
                )),
                ticad_model::TrackGeom::Arc { mid, .. } => Some((t.uuid.clone(), mid)),
            }
        })
        .expect("corpus board must have an F.Cu track");
    let click_pos = board_point_to_pos(&kit, mid);

    // With default filter, clicking on the track picks it (or an overlapping item, so we also
    // verify the track is pickable when tracks are enabled).
    kit.click_pos(click_pos);
    kit.settle();
    let initial_sel = selection_items(&kit);
    assert!(
        !initial_sel.is_empty(),
        "clicking on a track with default filter should select an object"
    );

    // Open Selection Filter panel.
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Selection Filter panel should be registered and showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    // Status bar has no filter summary while filter is default.
    assert!(
        kit.shell().state.status.selection_filter.is_none(),
        "status bar should not show filter summary when filter is default"
    );

    // Toggle Tracks off in the panel.
    kit.click_by_name("Tracks")
        .expect("Tracks checkbox in Selection Filter panel");
    kit.settle();

    // Panel state is the editor-state filter, not a copy.
    let f = kit.shell().state.editor.select_filter().get();
    assert!(!f.tracks, "toggling Tracks checkbox must update editor-state filter");
    assert!(
        summarize_filter(&f).is_some(),
        "non-default filter must produce a summary"
    );
    assert!(
        kit.shell().state.status.selection_filter.is_some(),
        "status bar must summarize active filter when it is not the default"
    );
    let status_summary = kit.shell().state.status.selection_filter.clone().unwrap();
    assert!(
        kit.widget_tree()
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.contains(&status_summary))),
        "status bar summary '{status_summary}' must appear in widget tree"
    );

    // Clicking on the track midpoint now must NOT select the track.
    clear_selection(&kit);
    kit.click_pos(click_pos);
    kit.settle();
    let filtered_sel = selection_items(&kit);
    assert!(
        !filtered_sel.contains(&track_uuid),
        "clicking track with Tracks unchecked must not select track {}; got {:?}",
        track_uuid,
        filtered_sel
    );

    // Click Reset Filter button (UIG-119 imperative verb) to restore default filter.
    kit.click_by_name("Reset Filter")
        .expect("Reset Filter button in Selection Filter panel");
    kit.settle();

    let restored = kit.shell().state.editor.select_filter().get();
    assert_eq!(restored, Filter::all(), "Reset Filter must restore Filter::all()");
    assert!(
        kit.shell().state.status.selection_filter.is_none(),
        "status bar filter summary must disappear when filter is back to default"
    );

    // Side filter and locked filter controls also work on editor-state's filter.
    kit.shell()
        .state
        .editor
        .select_filter()
        .update(|flt| flt.side = SideFilter::Back);
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();
    assert!(
        kit.shell().state.status.selection_filter.is_some(),
        "non-default side filter must appear in status bar"
    );
    clear_selection(&kit);
    kit.click_pos(click_pos);
    kit.settle();
    assert!(
        !selection_items(&kit).contains(&track_uuid),
        "F.Cu track must not be picked when side filter is Back"
    );

    kit.shell()
        .state
        .editor
        .select_filter()
        .update(|flt| flt.locked = LockedFilter::Locked);
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();
    assert!(
        kit.shell().state.status.selection_filter.is_some(),
        "non-default locked filter must appear in status bar"
    );

    // Reset Filter resets side and locked as well.
    kit.click_by_name("Reset Filter")
        .expect("Reset Filter button resets side and locked");
    kit.settle();
    assert_eq!(
        kit.shell().state.editor.select_filter().get(),
        Filter::all()
    );

    // Status summary uses the board's user layer name when provided.
    let mut layer_filter = Filter::all();
    layer_filter.layer = Some(LayerId::F_CU);
    let custom_layers = vec![ticad_model::LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: Some("TopSignal".to_owned()),
        function: None,
    }];
    let layer_summary = summarize_filter_with_layers(&layer_filter, &custom_layers)
        .expect("layer filter must produce a summary");
    assert!(
        layer_summary.contains("TopSignal"),
        "expected user layer name 'TopSignal' in summary, got: {layer_summary}"
    );
}
