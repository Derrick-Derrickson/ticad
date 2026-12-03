use std::sync::Arc;
use ticad_core::snapshot::Part;
use ticad_core::{Session, Snapshot};
use ticad_edit::view_fit::{
    all_objects_bounds, board_outline_bounds, selection_bounds, zoom_fit_all, zoom_fit_board,
    zoom_fit_selection, zoom_to_rect, ZoomRectTool, DEFAULT_FIT_MARGIN, PREF_ZOOM_FIT_MARGIN,
};
use ticad_edit::{
    EditorState, Input, Modifiers, MouseButton, OverlayPrimitive, Registry, ScreenPoint, Selection,
    ToolOutcome, ViewState, ViewportSize,
};
use ticad_engine::command::Params;
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_engine::Engine;
use ticad_geom::ItemIndex;
use ticad_model::units::{Point, Rect};
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, Shape, Track, TrackGeom};

fn make_board_with_outline_and_objects() -> (Board, String, String) {
    let mut b = Board::new();
    // Board outline: 0..100 mm in X, 0..60 mm in Y on Edge.Cuts.
    b.graphics.push(Graphic {
        uuid: ticad_model::uuids::new_uuid(),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(0.0, 0.0),
            b: Point::mm(100.0, 60.0),
        }),
        filled: false,
        net: ticad_model::NetId::NONE,
    });

    // Track inside the outline: (20, 20) -> (40, 30) mm.
    let t1_uuid = ticad_model::uuids::new_uuid();
    b.tracks.push(Track {
        uuid: t1_uuid.clone(),
        geom: TrackGeom::Segment { a: Point::mm(20.0, 20.0), b: Point::mm(40.0, 30.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: ticad_model::NetId::NONE,
        locked: false,
    });

    // Track outside the outline: (120, 80) -> (150, 90) mm so all-objects > outline.
    let t2_uuid = ticad_model::uuids::new_uuid();
    b.tracks.push(Track {
        uuid: t2_uuid.clone(),
        geom: TrackGeom::Segment { a: Point::mm(120.0, 80.0), b: Point::mm(150.0, 90.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: ticad_model::NetId::NONE,
        locked: false,
    });

    (b, t1_uuid, t2_uuid)
}

fn snapshot_with_index(board: Board) -> Snapshot {
    let arc_board = Arc::new(board);
    let idx = Arc::new(ItemIndex::build(&arc_board));
    Snapshot::new(1, arc_board)
        .with_part(1, Part::Index(idx.copper_arc()))
        .with_part(1, Part::Stage(INDEX_STAGE_KEY, idx))
}

fn engine_from_snapshot(snap: &Snapshot) -> Engine {
    let mut engine = Engine::new();
    engine.session = Some(Session::from_snapshot(&Arc::new(snap.clone()), None));
    engine
}

fn assert_view_fits_bounds(
    view: &ViewState,
    bounds: Rect,
    vp: ViewportSize,
    margin_fraction: f64,
    label: &str,
) {
    let corners = [
        bounds.min,
        Point::new(bounds.max.x, bounds.min.y),
        bounds.max,
        Point::new(bounds.min.x, bounds.max.y),
    ];
    let min_x = vp.width * margin_fraction - 1e-6;
    let max_x = vp.width * (1.0 - margin_fraction) + 1e-6;
    let min_y = vp.height * margin_fraction - 1e-6;
    let max_y = vp.height * (1.0 - margin_fraction) + 1e-6;

    for c in corners {
        let s: ScreenPoint = view.board_to_screen(c, vp);
        assert!(
            s.x >= min_x && s.x <= max_x && s.y >= min_y && s.y <= max_y,
            "{label}: corner {c:?} projected to {s:?} outside margin [{min_x}..{max_x}, {min_y}..{max_y}]"
        );
    }

    // Tightest scale that fits the bounds inside the margin; result must be no more than one
    // zoom step (1.25x) looser.
    let usable_w = vp.width * (1.0 - 2.0 * margin_fraction);
    let usable_h = vp.height * (1.0 - 2.0 * margin_fraction);
    let tightest = (bounds.width() as f64 / usable_w).max(bounds.height() as f64 / usable_h);
    assert!(
        view.nm_per_px >= tightest * (1.0 - 1e-9) && view.nm_per_px <= tightest * 1.25,
        "{label}: scale {} not within [tightest={}, 1.25*tightest={}]",
        view.nm_per_px,
        tightest,
        tightest * 1.25
    );
}

// req: REQ_UI_023
#[test]
fn req_ui_023_zoom_fit_board_all_and_selection() {
    let (board, t1_uuid, _t2_uuid) = make_board_with_outline_and_objects();
    let snap = snapshot_with_index(board.clone());
    let vp = ViewportSize::new(1000.0, 800.0);
    let initial = ViewState::default();

    // 1. Fit board outline.
    let outline_rect = board_outline_bounds(&snap).expect("outline bounds present");
    let fit_board = zoom_fit_board(&initial, &snap, vp, DEFAULT_FIT_MARGIN);
    assert!(fit_board.changed);
    assert_view_fits_bounds(&fit_board.view, outline_rect, vp, DEFAULT_FIT_MARGIN, "fit_board");

    // 2. Fit all objects (includes track outside the outline).
    let all_rect = all_objects_bounds(&snap).expect("all objects bounds present");
    assert!(all_rect.max.x > outline_rect.max.x);
    let fit_all = zoom_fit_all(&initial, &snap, vp, DEFAULT_FIT_MARGIN);
    assert!(fit_all.changed);
    assert_view_fits_bounds(&fit_all.view, all_rect, vp, DEFAULT_FIT_MARGIN, "fit_all");
    assert!(fit_all.view.nm_per_px > fit_board.view.nm_per_px);

    // 3. Fit selection (only track t1).
    let mut sel = Selection::new();
    sel.add(t1_uuid);
    let sel_rect = selection_bounds(&snap, &sel).expect("selection bounds present");
    let fit_sel = zoom_fit_selection(&initial, &snap, &sel, vp, DEFAULT_FIT_MARGIN);
    assert!(fit_sel.changed);
    assert_view_fits_bounds(&fit_sel.view, sel_rect, vp, DEFAULT_FIT_MARGIN, "fit_selection");
    assert!(fit_sel.view.nm_per_px < fit_board.view.nm_per_px);

    // 4. Margin setting changes the fitted scale.
    let fit_wide_margin = zoom_fit_board(&initial, &snap, vp, 0.20);
    assert!(fit_wide_margin.changed);
    assert_view_fits_bounds(&fit_wide_margin.view, outline_rect, vp, 0.20, "fit_board_20pct");
    assert!(fit_wide_margin.view.nm_per_px > fit_board.view.nm_per_px);

    // 5. Empty board & empty selection give a status-bar message, not a silent no-op (UIG-115).
    let empty_snap = snapshot_with_index(Board::new());
    let empty_board_res = zoom_fit_board(&initial, &empty_snap, vp, DEFAULT_FIT_MARGIN);
    assert!(!empty_board_res.changed);
    assert_eq!(empty_board_res.view, initial);
    assert!(!empty_board_res.status.trim().is_empty());

    let empty_all_res = zoom_fit_all(&initial, &empty_snap, vp, DEFAULT_FIT_MARGIN);
    assert!(!empty_all_res.changed);
    assert_eq!(empty_all_res.view, initial);
    assert!(!empty_all_res.status.trim().is_empty());

    let empty_sel_res = zoom_fit_selection(&initial, &snap, &Selection::new(), vp, DEFAULT_FIT_MARGIN);
    assert!(!empty_sel_res.changed);
    assert_eq!(empty_sel_res.view, initial);
    assert!(!empty_sel_res.status.trim().is_empty());

    // 6. Registry commands work end-to-end, honour the margin preference, bump rev, and record view history.
    let reg: Registry = ticad_edit::commands::registry();
    reg.view().set_context(vp, None);
    let mut engine = engine_from_snapshot(&snap);
    let rev_before = engine.s_mut().unwrap().rev();
    let initial_view = reg.view().state();
    let view_rev_before = reg.view().rev();

    let r_margin = reg.invoke(
        &mut engine,
        "prefs.set",
        Params::new().text("path", PREF_ZOOM_FIT_MARGIN).text("value", "0.10"),
    );
    assert!(!r_margin.is_error, "{}", r_margin.text);

    let r_board = reg.invoke(&mut engine, "view.zoom_fit_board", Params::new());
    assert!(!r_board.is_error, "{}", r_board.text);
    assert_view_fits_bounds(&reg.view().state(), outline_rect, vp, 0.10, "cmd_fit_board");
    assert!(reg.view().rev() > view_rev_before);

    let r_all = reg.invoke(&mut engine, "view.zoom_fit_all", Params::new());
    assert!(!r_all.is_error, "{}", r_all.text);
    assert_view_fits_bounds(&reg.view().state(), all_rect, vp, 0.10, "cmd_fit_all");

    // View history recorded the fits: `view.back` returns to the board fit, then to initial.
    let r_back = reg.invoke(&mut engine, "view.back", Params::new());
    assert!(!r_back.is_error, "{}", r_back.text);
    assert_view_fits_bounds(&reg.view().state(), outline_rect, vp, 0.10, "cmd_back_to_board_fit");
    let r_back2 = reg.invoke(&mut engine, "view.back", Params::new());
    assert!(!r_back2.is_error, "{}", r_back2.text);
    assert_eq!(reg.view().state(), initial_view);

    // Empty selection gives a non-empty status message (UIG-115) in both Reply and ViewHandle.
    let r_sel_empty = reg.invoke(&mut engine, "view.zoom_fit_selection", Params::new());
    assert!(!r_sel_empty.is_error, "{}", r_sel_empty.text);
    assert!(!r_sel_empty.text.trim().is_empty());
    assert_eq!(reg.view().take_status_message().as_deref(), Some(r_sel_empty.text.as_str()));

    // Populating Registry's SelectionHandle drives `view.zoom_fit_selection`.
    reg.selection().add(sel.items()[0].clone());
    let r_sel = reg.invoke(&mut engine, "view.zoom_fit_selection", Params::new());
    assert!(!r_sel.is_error, "{}", r_sel.text);
    assert_view_fits_bounds(&reg.view().state(), sel_rect, vp, 0.10, "cmd_fit_selection");

    // Empty board gives a non-empty status message (UIG-115) without changing the view.
    let mut empty_engine = engine_from_snapshot(&empty_snap);
    let view_before_empty = reg.view().state();
    let r_empty_board = reg.invoke(&mut empty_engine, "view.zoom_fit_board", Params::new());
    assert!(!r_empty_board.is_error, "{}", r_empty_board.text);
    assert!(!r_empty_board.text.trim().is_empty());
    assert_eq!(reg.view().state(), view_before_empty);
    assert_eq!(reg.view().take_status_message().as_deref(), Some(r_empty_board.text.as_str()));

    // View commands never commit to the board history.
    assert_eq!(engine.s_mut().unwrap().rev(), rev_before);
}

// req: REQ_UI_024
#[test]
fn req_ui_024_zoom_to_dragged_rectangle() {
    let (board, _, _) = make_board_with_outline_and_objects();
    let snap = snapshot_with_index(board.clone());
    let vp = ViewportSize::new(1000.0, 800.0);

    let mut editor = EditorState::new();
    editor.push_tool(Box::new(ZoomRectTool::new()), &snap);
    assert_eq!(editor.active_tool_id(), Some("view.zoom_rect"));

    let p1 = Point::mm(15.0, 10.0);
    let p_mid = Point::mm(30.0, 25.0);
    let p2 = Point::mm(55.0, 42.0);

    let step_down = editor.on_input(
        &Input::PointerDown { point: p1, button: MouseButton::Left, modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(step_down.outcome, ToolOutcome::Continue);

    let step_move = editor.on_input(
        &Input::PointerMove { point: p_mid, modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(step_move.outcome, ToolOutcome::Continue);
    let preview = editor.preview();
    assert!(
        preview.primitives.iter().any(|p| matches!(p, OverlayPrimitive::Rect { .. })),
        "zoom rect drag should produce a rectangle preview"
    );

    // Escape cancels the active drag without finishing; a second Escape pops the tool.
    let cancel_drag = editor.cancel(&snap);
    assert_eq!(cancel_drag.outcome, ToolOutcome::Continue);
    assert!(editor.preview().is_empty());
    assert_eq!(editor.active_tool_id(), Some("view.zoom_rect"));

    // Drag again to completion.
    editor.on_input(
        &Input::PointerDown { point: p1, button: MouseButton::Left, modifiers: Modifiers::NONE },
        &snap,
    );
    let step_up = editor.on_input(
        &Input::PointerUp { point: p2, button: MouseButton::Left, modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(step_up.outcome, ToolOutcome::Finish);
    assert_eq!(step_up.commands.len(), 1);
    assert_eq!(step_up.commands[0].id, "view.zoom_rect");

    // Tool popped after finishing.
    assert_eq!(editor.active_tool_id(), None);

    // Executing the emitted command zooms the view to the dragged rectangle.
    let reg = ticad_edit::commands::registry();
    reg.view().set_context(vp, None);
    let mut engine = engine_from_snapshot(&snap);
    let cmd = &step_up.commands[0];
    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(!reply.is_error, "{}", reply.text);

    let target_rect = Rect::from_points(p1, p2);
    assert_view_fits_bounds(&reg.view().state(), target_rect, vp, 0.0, "zoom_rect_cmd");

    // Direct helper agrees with the command result.
    let direct = zoom_to_rect(&ViewState::default(), target_rect, vp);
    assert!(direct.changed);
    assert_eq!(reg.view().state(), direct.view);

    // Invoking `view.zoom_rect` without coordinates activates the tool.
    let activate = reg.invoke(&mut engine, "view.zoom_rect", Params::new());
    assert!(!activate.is_error, "{}", activate.text);
    assert!(reg.view().take_zoom_rect_active());
}
