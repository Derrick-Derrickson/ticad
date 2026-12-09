use std::sync::{Arc, Mutex};
use ticad_core::snapshot::Part;
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::prefs::{PrefValue, PrefsHandle};
use ticad_edit::tools::select::SelectTool;
use ticad_edit::tools::select_rect::{
    PREF_MOD_ADD, PREF_MOD_REMOVE, PREF_MOD_TOGGLE,
};
use ticad_edit::{
    EditorState, Input, Modifiers, MouseButton, OverlayPrimitive, Selection, Tool,
};
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::ItemIndex;
use ticad_model::units::Point;
use ticad_model::{Board, LayerId, NetId, Track, TrackGeom};

fn make_track(uuid: &str, a: Point, b: Point) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: uuid.to_string(),
    }
}

fn three_track_snapshot() -> Snapshot {
    let mut board = Board::new();
    // Track A: fully inside [10..30, 10..30] mm
    board.tracks.push(make_track(
        "track-inside",
        Point::mm(12.0, 15.0),
        Point::mm(22.0, 15.0),
    ));
    // Track B: crosses the right edge of [10..30, 10..30] mm (starts inside, ends outside)
    board.tracks.push(make_track(
        "track-crossing",
        Point::mm(25.0, 20.0),
        Point::mm(40.0, 20.0),
    ));
    // Track C: completely outside [10..30, 10..30] mm
    board.tracks.push(make_track(
        "track-outside",
        Point::mm(50.0, 50.0),
        Point::mm(60.0, 50.0),
    ));

    let snap = Snapshot::new(1, Arc::new(board));
    let idx = Arc::new(ItemIndex::build(&snap.board));
    snap.with_part(1, Part::Stage(INDEX_STAGE_KEY, idx))
}

fn drag_with_mods(
    state: &mut EditorState,
    from: Point,
    to: Point,
    modifiers: Modifiers,
    snap: &Snapshot,
) {
    state.on_input(
        &Input::PointerDown {
            point: from,
            button: MouseButton::Left,
            modifiers,
        },
        snap,
    );
    state.on_input(&Input::PointerMove { point: to, modifiers }, snap);
    state.on_input(
        &Input::PointerUp {
            point: to,
            button: MouseButton::Left,
            modifiers,
        },
        snap,
    );
}

fn click_with_mods(
    state: &mut EditorState,
    at: Point,
    modifiers: Modifiers,
    snap: &Snapshot,
) {
    state.on_input(
        &Input::PointerDown {
            point: at,
            button: MouseButton::Left,
            modifiers,
        },
        snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: at,
            button: MouseButton::Left,
            modifiers,
        },
        snap,
    );
}

// req: REQ_UI_110
#[test]
fn req_ui_110_enclosing_and_touching_rectangle() {
    let snap = three_track_snapshot();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();

    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs.clone());
    let mut state = EditorState::with_default_tool(Box::new(select));

    // Left-to-right drag: (10, 10) -> (30, 30) selects only enclosed objects and previews a solid Rect.
    let ltr_start = Point::mm(10.0, 10.0);
    let ltr_end = Point::mm(30.0, 30.0);
    state.on_input(
        &Input::PointerDown {
            point: ltr_start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: ltr_end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let ltr_preview = state.preview();
    assert!(
        ltr_preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Rect { filled: false, .. })),
        "left-to-right enclosing drag must preview a solid Rect"
    );
    assert!(
        !ltr_preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::DashedRect { .. })),
        "left-to-right enclosing drag must not preview a DashedRect"
    );
    state.on_input(
        &Input::PointerUp {
            point: ltr_end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(
        selection.lock().unwrap().items(),
        &["track-inside".to_string()],
        "left-to-right drag must select only fully enclosed objects"
    );

    // Right-to-left drag: (30, 30) -> (10, 10) selects touched objects and previews a DashedRect.
    let rtl_start = Point::mm(30.0, 30.0);
    let rtl_end = Point::mm(10.0, 10.0);
    state.on_input(
        &Input::PointerDown {
            point: rtl_start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: rtl_end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let rtl_preview = state.preview();
    assert!(
        rtl_preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::DashedRect { .. })),
        "right-to-left touching drag must preview a DashedRect"
    );
    assert!(
        !rtl_preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Rect { .. })),
        "right-to-left touching drag must use a distinct pattern from solid Rect"
    );
    state.on_input(
        &Input::PointerUp {
            point: rtl_end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(
        selection.lock().unwrap().items(),
        &["track-crossing".to_string(), "track-inside".to_string()],
        "right-to-left drag must select all touched objects"
    );

    // Off-thread spatial-index query above the size threshold still produces the exact same result.
    selection.lock().unwrap().clear();
    let mut off_thread_tool = SelectTool::new(selection.clone(), appearance, prefs)
        .with_off_thread_threshold(1);
    off_thread_tool.on_input(
        &Input::PointerDown {
            point: rtl_start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    off_thread_tool.on_input(
        &Input::PointerMove {
            point: rtl_end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    off_thread_tool.on_input(
        &Input::PointerUp {
            point: rtl_end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(off_thread_tool.wait_pending());
    assert_eq!(
        selection.lock().unwrap().items(),
        &["track-crossing".to_string(), "track-inside".to_string()],
    );
}

// req: REQ_UI_109
#[test]
fn req_ui_109_assignable_add_remove_toggle_modifiers() {
    let snap = three_track_snapshot();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();

    let select = SelectTool::new(selection.clone(), appearance, prefs.clone());
    let mut state = EditorState::with_default_tool(Box::new(select));

    let shift = Modifiers { shift: true, ctrl: false, alt: false };
    let ctrl = Modifiers { shift: false, ctrl: true, alt: false };
    let ctrl_shift = Modifiers { shift: true, ctrl: true, alt: false };
    let alt = Modifiers { shift: false, ctrl: false, alt: true };

    // 1. Default modifiers: Shift=add, Ctrl+Shift=remove, Ctrl=toggle.
    click_with_mods(&mut state, Point::mm(15.0, 15.0), Modifiers::NONE, &snap);
    assert_eq!(selection.lock().unwrap().items(), &["track-inside".to_string()]);

    // Shift+click adds track-outside.
    click_with_mods(&mut state, Point::mm(55.0, 50.0), shift, &snap);
    assert_eq!(
        selection.lock().unwrap().items(),
        &["track-inside".to_string(), "track-outside".to_string()]
    );

    // Ctrl+click toggles track-inside off, then back on.
    click_with_mods(&mut state, Point::mm(15.0, 15.0), ctrl, &snap);
    assert_eq!(selection.lock().unwrap().items(), &["track-outside".to_string()]);
    click_with_mods(&mut state, Point::mm(15.0, 15.0), ctrl, &snap);
    assert_eq!(
        selection.lock().unwrap().items(),
        &["track-outside".to_string(), "track-inside".to_string()]
    );

    // Ctrl+Shift+drag removes enclosed track-inside while keeping track-outside.
    drag_with_mods(
        &mut state,
        Point::mm(10.0, 10.0),
        Point::mm(30.0, 30.0),
        ctrl_shift,
        &snap,
    );
    assert_eq!(selection.lock().unwrap().items(), &["track-outside".to_string()]);

    // 2. Reassign modifiers in settings: Add=Alt, Remove=Shift, Toggle=Ctrl+Shift.
    prefs.set(PREF_MOD_ADD, PrefValue::String("Alt".into())).unwrap();
    prefs.set(PREF_MOD_REMOVE, PrefValue::String("Shift".into())).unwrap();
    prefs
        .set(PREF_MOD_TOGGLE, PrefValue::String("Ctrl+Shift".into()))
        .unwrap();

    // Alt+drag (LTR enclosing) adds track-inside.
    drag_with_mods(
        &mut state,
        Point::mm(10.0, 10.0),
        Point::mm(30.0, 30.0),
        alt,
        &snap,
    );
    assert_eq!(
        selection.lock().unwrap().items(),
        &["track-outside".to_string(), "track-inside".to_string()]
    );

    // Shift+click now removes track-outside (reassigned from add to remove).
    click_with_mods(&mut state, Point::mm(55.0, 50.0), shift, &snap);
    assert_eq!(selection.lock().unwrap().items(), &["track-inside".to_string()]);

    // Ctrl+Shift+click now toggles track-outside (reassigned from remove to toggle).
    click_with_mods(&mut state, Point::mm(55.0, 50.0), ctrl_shift, &snap);
    assert_eq!(
        selection.lock().unwrap().items(),
        &["track-inside".to_string(), "track-outside".to_string()]
    );
    click_with_mods(&mut state, Point::mm(55.0, 50.0), ctrl_shift, &snap);
    assert_eq!(selection.lock().unwrap().items(), &["track-inside".to_string()]);
}
