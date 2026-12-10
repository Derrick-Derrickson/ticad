use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::overlays::move_overlay::{
    build_move_overlay, OPTIMAL_VECTOR_PATTERN,
};
use ticad_edit::snap::{SnapContext, Snapper};
use ticad_edit::snap_objects::{HotspotKind, ObjectHotspotSource, ObjectSnapOptions};
use ticad_edit::tools::move_tool::{
    compute_connection_centroid, MoveTool, DEFAULT_MAX_CENTROID_SAMPLES, MOVE_TOOL_ID,
};
use ticad_edit::units::{DisplayUnits, UnitsHandle};
use ticad_edit::{
    EditorState, Input, Modifiers, MouseButton, OverlayPrimitive as ToolOverlayPrimitive,
    Selection,
};
use ticad_engine::command::Params;
use ticad_engine::place_modes::PlaceMode;
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_render::overlay::{
    draw_overlays, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme, StrokePattern,
};
use ticad_render::{Image, View};
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::saved_bytes;

fn wait_for_move_jobs(state: &mut EditorState) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.has_pending_work() {
        state.poll();
        if !state.has_pending_work() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for move preview job"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    state.poll();
}

fn apply_step_commands(
    reg: &ticad_edit::Registry,
    engine: &mut Engine,
    step: &ticad_edit::ToolStep,
) {
    for cmd in &step.commands {
        let reply = reg.invoke(engine, &cmd.id, cmd.params.clone());
        assert!(
            !reply.is_error,
            "command {} failed: {}",
            cmd.id, reply.text
        );
    }
}

fn blank_image(w: u32, h: u32, rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.05, 0.05, 0.07],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

// req: REQ_BRD_088
#[test]
fn req_brd_088_selection_dragged_by_chosen_anchor_point() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 60.0)
        // smd2 places pad 1 at (x - 1.0, y) and pad 2 at (x + 1.0, y).
        .smd2("R1", 10.0, 10.0)
        .smd2("R2", 30.0, 20.0)
        .build();
    let reg = registry();
    engine.set_dispatch(Arc::new(registry()));

    let snap = engine.snapshot().unwrap();
    let r1 = snap.board.footprints.iter().find(|f| f.reference == "R1").unwrap();
    let r2 = snap.board.footprints.iter().find(|f| f.reference == "R2").unwrap();
    let r1_pad2_pos = r1.pads.iter().find(|p| p.number == "2").unwrap().pos;
    let r2_pad1_pos = r2.pads.iter().find(|p| p.number == "1").unwrap().pos;
    assert_eq!(r1_pad2_pos, Point::mm(11.0, 10.0));
    assert_eq!(r2_pad1_pos, Point::mm(29.0, 20.0));

    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([r1.uuid.clone()]);

    // Configure a snapper with pad-center hotspot snapping.
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(ObjectHotspotSource::with_options(
        ObjectSnapOptions::only(HotspotKind::PadCenter),
    )));
    let snapper = Arc::new(snapper);

    let tool = MoveTool::new(
        selection.clone(),
        AppearanceHandle::default(),
        UnitsHandle::default(),
    )
    .with_snapper(snapper)
    .with_pick_anchor(true);
    let mut state = EditorState::with_default_tool(Box::new(tool));

    // Step 1: Pick R1's pad 2 (11.0, 10.0) as the anchor point (slightly off-center click snaps to pad 2).
    let step1 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(11.05, 10.05),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(step1.commands.is_empty());
    assert!(state.active_tool().unwrap().operation_in_progress());

    // Step 2: Move cursor near R2's pad 1 (29.0, 20.0) — the chosen anchor (R1 pad 2) snaps to R2 pad 1.
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(29.04, 20.04),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_move_jobs(&mut state);

    // Step 3: Click to place.
    let step3 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(29.04, 20.04),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step3.commands.len(), 1);
    assert_eq!(step3.commands[0].id, "edit.move");

    apply_step_commands(&reg, &mut engine, &step3);

    // R1's pad 2 was at (11, 10) and moved to (29, 20) -> delta = (+18, +10), so R1 origin is now (28, 20).
    let after = engine.snapshot().unwrap();
    let r1_after = after.board.footprints.iter().find(|f| f.reference == "R1").unwrap();
    assert_eq!(r1_after.pos, Point::mm(28.0, 20.0));
    let r1_pad2_after = r1_after.pads.iter().find(|p| p.number == "2").unwrap().pos;
    assert_eq!(r1_pad2_after, r2_pad1_pos);

    // Sanity-check SnapContext usage isn't broken.
    let _ = SnapContext::cursor(Modifiers::NONE);
}

// req: REQ_BRD_090
#[test]
fn req_brd_090_items_moved_one_after_another_in_single_command() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 80.0)
        .smd2("U1", 10.0, 10.0)
        .smd2("U2", 20.0, 10.0)
        .smd2("U3", 30.0, 10.0)
        .build();
    let reg = registry();
    engine.set_dispatch(Arc::new(registry()));

    let before_bytes = saved_bytes(&mut engine);
    let snap = engine.snapshot().unwrap();
    let u1 = snap.board.footprints.iter().find(|f| f.reference == "U1").unwrap().uuid.clone();
    let u2 = snap.board.footprints.iter().find(|f| f.reference == "U2").unwrap().uuid.clone();
    let u3 = snap.board.footprints.iter().find(|f| f.reference == "U3").unwrap().uuid.clone();

    let selection = Arc::new(Mutex::new(Selection::new()));
    selection
        .lock()
        .unwrap()
        .replace([u1.clone(), u2.clone(), u3.clone()]);

    let tool = MoveTool::new(
        selection,
        AppearanceHandle::default(),
        UnitsHandle::default(),
    )
    .with_move_each(true);
    let mut state = EditorState::with_default_tool(Box::new(tool));
    assert_eq!(state.active_tool().unwrap().id(), MOVE_TOOL_ID);

    // Item 1 (U1): grab at (10, 10), place at (15, 25) -> delta (+5, +15)
    let s1 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(s1.commands.is_empty());
    let s1_up = state.on_input(
        &Input::PointerUp {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(s1_up.commands.is_empty());
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(15.0, 25.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let place1 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(15.0, 25.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        place1.commands.is_empty(),
        "first item should advance to second item without committing yet"
    );

    // Item 2 (U2): now attached to cursor; place at (35, 30) -> delta (+15, +20)
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(35.0, 30.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let place2 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(35.0, 30.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        place2.commands.is_empty(),
        "second item should advance to third item without committing yet"
    );

    // Item 3 (U3): now attached to cursor; place at (50, 40) -> delta (+20, +30)
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(50.0, 40.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let place3 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(50.0, 40.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );

    assert_eq!(
        place3.commands.len(),
        1,
        "all three moves must be emitted as a single edit.move_each command"
    );
    assert_eq!(place3.commands[0].id, "edit.move_each");

    apply_step_commands(&reg, &mut engine, &place3);

    let after = engine.snapshot().unwrap();
    assert_eq!(
        after.board.footprints.iter().find(|f| f.reference == "U1").unwrap().pos,
        Point::mm(15.0, 25.0)
    );
    assert_eq!(
        after.board.footprints.iter().find(|f| f.reference == "U2").unwrap().pos,
        Point::mm(35.0, 30.0)
    );
    assert_eq!(
        after.board.footprints.iter().find(|f| f.reference == "U3").unwrap().pos,
        Point::mm(50.0, 40.0)
    );

    // Single undo step restores all three items.
    let undo_reply = reg.invoke(&mut engine, "edit.undo", Params::new());
    assert!(!undo_reply.is_error, "undo failed: {}", undo_reply.text);
    assert_eq!(saved_bytes(&mut engine), before_bytes);
}

// req: REQ_BRD_107
#[test]
fn req_brd_107_vector_points_at_centroid_of_connections_while_moving() {
    // U1 is connected to R1 (pad 1 at (39, 10)) and R2 (pad 1 at (39, 30)).
    // The centroid of U1's connections' far ends is (39, 20).
    let engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 60.0)
        .smd2("U1", 10.0, 10.0)
        .smd2("R1", 40.0, 10.0)
        .smd2("R2", 40.0, 30.0)
        .net("N1", &[("U1", "1"), ("R1", "1")])
        .net("N2", &[("U1", "2"), ("R2", "1")])
        .build();

    let snap = engine.snapshot().unwrap();
    let u1 = snap.board.footprints.iter().find(|f| f.reference == "U1").unwrap();

    // Direct bounded helper check.
    let expected_centroid = Point::mm(39.0, 20.0);
    let computed = compute_connection_centroid(&snap.board, &u1.uuid, DEFAULT_MAX_CENTROID_SAMPLES);
    assert_eq!(computed, Some(expected_centroid));

    // Drive MoveTool to move U1 from (10, 10) to (15, 15).
    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([u1.uuid.clone()]);
    let units = UnitsHandle::default();
    let tool = MoveTool::new(selection, AppearanceHandle::default(), units);
    let preview_handle = tool.preview_handle();
    let mut state = EditorState::with_default_tool(Box::new(tool));

    let _ = state.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(15.0, 15.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_move_jobs(&mut state);

    // 1. Check headless Tool::preview() data (UIG-045: dashed segments + arrowhead, not a single solid line).
    let tool_preview = state.preview();
    let has_single_solid_line = tool_preview.primitives.iter().any(|p| {
        matches!(
            p,
            ToolOverlayPrimitive::Line { a, b, .. }
                if *a == Point::mm(15.0, 15.0) && *b == expected_centroid
        )
    });
    assert!(
        !has_single_solid_line,
        "Tool::preview() must not emit a single solid Line from component to centroid (UIG-045)"
    );
    let dash_segments: Vec<_> = tool_preview
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ToolOverlayPrimitive::Line { a, b, .. }
                    if *b != expected_centroid && (a.x >= Point::mm(15.0, 15.0).x && b.x <= expected_centroid.x)
            )
        })
        .collect();
    assert!(
        dash_segments.len() >= 2,
        "Tool::preview() must emit multiple dashed Line segments along the optimal-position vector; got {:?}",
        tool_preview.primitives
    );
    let arrowhead_wings = tool_preview
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ToolOverlayPrimitive::Line { a, .. } if *a == expected_centroid
            )
        })
        .count();
    assert_eq!(
        arrowhead_wings, 2,
        "Tool::preview() must emit two arrowhead wing lines at centroid"
    );
    let has_offset_text = tool_preview.primitives.iter().any(|p| {
        matches!(p, ToolOverlayPrimitive::Text { text, .. } if text.contains("5.00"))
    });
    assert!(
        has_offset_text,
        "Tool::preview() must include offset readout (UIG-060)"
    );

    // 2. Check headless OverlayList from move_overlay::build_move_overlay.
    let preview_data = preview_handle
        .lock()
        .unwrap()
        .clone()
        .expect("preview_data should be Some");
    assert_eq!(preview_data.moved_footprints.len(), 1);
    assert_eq!(
        preview_data.moved_footprints[0].optimal_centroid,
        Some(expected_centroid)
    );

    let view = test_view((25.0, 20.0), (50.0, 30.0), (500, 300));
    let mut list = OverlayList::new();
    build_move_overlay(&snap, &preview_data, &view, DisplayUnits::default(), &mut list);

    let vector_prim = list.primitives.iter().find(|p| {
        matches!(
            p,
            OverlayPrimitive::Line { a_mm, b_mm, pattern, .. }
                if (*a_mm == (15.0, 15.0) && *b_mm == (39.0, 20.0))
                    && *pattern == OPTIMAL_VECTOR_PATTERN
        )
    });
    assert!(
        vector_prim.is_some(),
        "OverlayList must include dashed optimal-position vector (UIG-045: differs from solid ratsnest by pattern)"
    );
    assert_ne!(
        OPTIMAL_VECTOR_PATTERN,
        StrokePattern::Solid,
        "optimal-position vector must not be solid like ratsnest"
    );

    // 3. Render a screenshot and verify dashed vector pixels are drawn along the path.
    let mut img = blank_image(500, 300, [12, 12, 18]);
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    draw_overlays(&mut img, &view, &list, &palette);

    let (ax, ay) = view.mm_to_px(15.0, 15.0);
    let (bx, by) = view.mm_to_px(39.0, 20.0);
    let mut lit_samples = 0usize;
    let mut unlit_samples = 0usize;
    let steps = 40;
    for i in 2..(steps - 2) {
        let t = i as f64 / steps as f64;
        let sx = (ax + (bx - ax) * t).round() as usize;
        let sy = (ay + (by - ay) * t).round() as usize;
        let mut any_lit = false;
        for dy in -1isize..=1 {
            for dx in -1isize..=1 {
                let px = (sx as isize + dx).clamp(0, 499) as usize;
                let py = (sy as isize + dy).clamp(0, 299) as usize;
                let idx = (py * 500 + px) * 4;
                if img.rgba[idx] > 30 || img.rgba[idx + 1] > 30 || img.rgba[idx + 2] > 30 {
                    any_lit = true;
                }
            }
        }
        if any_lit {
            lit_samples += 1;
        } else {
            unlit_samples += 1;
        }
    }
    assert!(
        lit_samples > 0 && unlit_samples > 0,
        "rendered optimal-position vector must be dashed (both lit={lit_samples} and gap={unlit_samples} samples)"
    );
}

#[test]
fn tool_move_equals_edit_move_command() {
    let mut e_tool = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 60.0)
        .smd2("U1", 10.0, 10.0)
        .smd2("U2", 25.0, 15.0)
        .build();
    let mut e_cmd = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 60.0)
        .smd2("U1", 10.0, 10.0)
        .smd2("U2", 25.0, 15.0)
        .build();

    let reg = registry();
    e_tool.set_dispatch(Arc::new(registry()));
    e_cmd.set_dispatch(Arc::new(registry()));

    let snap = e_tool.snapshot().unwrap();
    let u1_uuid = snap.board.footprints.iter().find(|f| f.reference == "U1").unwrap().uuid.clone();
    let u2_uuid = snap.board.footprints.iter().find(|f| f.reference == "U2").unwrap().uuid.clone();

    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([u1_uuid, u2_uuid]);

    let mut state = EditorState::with_default_tool(Box::new(MoveTool::new(
        selection,
        AppearanceHandle::default(),
        UnitsHandle::default(),
    )));

    let _ = state.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(17.5, 6.25),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let step = state.on_input(
        &Input::PointerUp {
            point: Point::mm(17.5, 6.25),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    apply_step_commands(&reg, &mut e_tool, &step);

    let r = reg.invoke(
        &mut e_cmd,
        "edit.move",
        Params::new()
            .text("target", "+7.5,-3.75")
            .text("items", "U1 U2"),
    );
    assert!(!r.is_error, "edit.move failed: {}", r.text);

    assert_eq!(saved_bytes(&mut e_tool), saved_bytes(&mut e_cmd));
}

#[test]
fn push_and_avoid_modes_resolve_via_background_job() {
    let engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 60.0)
        .smd2("M1", 10.0, 10.0)
        .smd2("M2", 16.0, 10.0)
        .build();
    let snap = engine.snapshot().unwrap();
    let m1 = snap.board.footprints.iter().find(|f| f.reference == "M1").unwrap();

    // Avoid mode: moving M1 right onto M2 (16, 10) should stop clear of M2 in preview_data.
    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([m1.uuid.clone()]);
    let tool = MoveTool::new(
        selection,
        AppearanceHandle::default(),
        UnitsHandle::default(),
    )
    .with_mode(PlaceMode::Avoid);
    let preview_handle = tool.preview_handle();
    let mut state = EditorState::with_default_tool(Box::new(tool));

    let _ = state.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(15.5, 10.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_move_jobs(&mut state);

    let pdata = preview_handle.lock().unwrap().clone().unwrap();
    assert_eq!(pdata.moved_footprints.len(), 1);
    assert_ne!(
        pdata.moved_footprints[0].new_pos,
        Point::mm(15.5, 10.0),
        "avoid mode background job should resolve M1 clear of overlapping M2; got {:?}",
        pdata.moved_footprints[0].new_pos
    );
    assert!(!pdata.moved_footprints[0].courtyard_overlap);

    let step = state.on_input(
        &Input::PointerUp {
            point: Point::mm(15.5, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "edit.move");
    assert_eq!(step.commands[0].params.str("mode"), Some("avoid"));
}

#[test]
fn bounded_centroid_handles_large_net() {
    let mut builder = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 200.0, 200.0)
        .smd2("U1", 10.0, 10.0);

    let mut net_conns: Vec<(String, &'static str)> = vec![("U1".into(), "1")];
    for i in 0..40 {
        let name = format!("R{i}");
        builder = builder.smd2(&name, 20.0 + i as f64 * 3.0, 20.0);
        net_conns.push((name, "1"));
    }
    let refs: Vec<(&str, &str)> = net_conns.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    let engine = builder.net("BIG", &refs).build();
    let snap = engine.snapshot().unwrap();
    let u1 = snap.board.footprints.iter().find(|f| f.reference == "U1").unwrap();

    // Bounded at 5 samples: uses only the first 5 connected far-end pads.
    let bounded = compute_connection_centroid(&snap.board, &u1.uuid, 5).unwrap();
    let full = compute_connection_centroid(&snap.board, &u1.uuid, 1000).unwrap();
    assert!(
        bounded.x < full.x,
        "bounded centroid ({bounded:?}) should stop after max_samples rather than scanning all 40 pads ({full:?})"
    );
}

#[test]
fn set_wake_called_when_preview_job_finishes() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 60.0)
        .smd2("U1", 10.0, 10.0)
        .smd2("R1", 40.0, 10.0)
        .net("N1", &[("U1", "1"), ("R1", "1")])
        .build();
    let snap = engine.snapshot().unwrap();
    let u1 = snap.board.footprints.iter().find(|f| f.reference == "U1").unwrap();

    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([u1.uuid.clone()]);
    let tool = MoveTool::new(selection, AppearanceHandle::default(), UnitsHandle::default());
    let mut state = EditorState::with_default_tool(Box::new(tool));

    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_ref = wake_count.clone();
    state.tools.set_wake(Arc::new(move || {
        wake_ref.fetch_add(1, Ordering::SeqCst);
    }));

    let _ = state.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(15.0, 15.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_move_jobs(&mut state);

    assert!(
        wake_count.load(Ordering::SeqCst) >= 1,
        "MoveTool must invoke the wake callback when its background preview job finishes"
    );
}

#[test]
fn move_each_keeps_recorded_placements_and_resolves_against_working_board() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 80.0)
        .smd2("U1", 10.0, 10.0)
        .smd2("U2", 20.0, 10.0)
        .build();
    let reg = registry();
    engine.set_dispatch(Arc::new(registry()));

    let snap = engine.snapshot().unwrap();
    let u1 = snap.board.footprints.iter().find(|f| f.reference == "U1").unwrap().uuid.clone();
    let u2 = snap.board.footprints.iter().find(|f| f.reference == "U2").unwrap().uuid.clone();

    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([u1.clone(), u2.clone()]);

    let tool = MoveTool::new(
        selection,
        AppearanceHandle::default(),
        UnitsHandle::default(),
    )
    .with_move_each(true)
    .with_mode(PlaceMode::Avoid);
    let preview_handle = tool.preview_handle();
    let mut state = EditorState::with_default_tool(Box::new(tool));

    // Place U1 at (30, 30) -> delta (+20, +20).
    let _ = state.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let _ = state.on_input(
        &Input::PointerUp {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(30.0, 30.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_move_jobs(&mut state);
    let step1 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(30.0, 30.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(step1.commands.is_empty());

    // Now move U2 towards (30.5, 30.0) where U1 was just placed (not its original (10,10)!).
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(30.5, 30.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_move_jobs(&mut state);

    let pdata = preview_handle.lock().unwrap().clone().unwrap();
    assert_eq!(
        pdata.moved_footprints.len(),
        2,
        "preview must retain already-placed U1 alongside active U2"
    );
    let u1_prev = pdata
        .moved_footprints
        .iter()
        .find(|p| p.original_uuid == u1)
        .unwrap();
    assert_eq!(
        u1_prev.new_pos,
        Point::mm(30.0, 30.0),
        "already-placed U1 must stay at (30, 30) in preview"
    );
    let u2_prev = pdata
        .moved_footprints
        .iter()
        .find(|p| p.original_uuid == u2)
        .unwrap();
    let preview_u2_pos = u2_prev.new_pos;
    assert_ne!(
        preview_u2_pos,
        Point::mm(30.5, 30.0),
        "avoid mode must resolve U2 against U1's placed position on the working board"
    );

    // Commit U2 and execute edit.move_each; committed positions must match preview.
    let step2 = state.on_input(
        &Input::PointerDown {
            point: Point::mm(30.5, 30.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step2.commands.len(), 1);
    assert_eq!(step2.commands[0].id, "edit.move_each");
    apply_step_commands(&reg, &mut engine, &step2);

    let after = engine.snapshot().unwrap();
    assert_eq!(
        after.board.footprints.iter().find(|f| f.uuid == u1).unwrap().pos,
        Point::mm(30.0, 30.0)
    );
    assert_eq!(
        after.board.footprints.iter().find(|f| f.uuid == u2).unwrap().pos,
        preview_u2_pos
    );
}

#[test]
fn free_mode_courtyard_overlap_emits_hatch_in_tool_preview() {
    let engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 60.0)
        .smd2("M1", 10.0, 10.0)
        .smd2("M2", 16.0, 10.0)
        .build();
    let snap = engine.snapshot().unwrap();
    let m1 = snap.board.footprints.iter().find(|f| f.reference == "M1").unwrap();

    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([m1.uuid.clone()]);
    let tool = MoveTool::new(selection, AppearanceHandle::default(), UnitsHandle::default());
    let mut state = EditorState::with_default_tool(Box::new(tool));

    let _ = state.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 10.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(15.5, 10.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_move_jobs(&mut state);

    let preview = state.preview();
    let hatch_lines = preview
        .primitives
        .iter()
        .filter(|p| matches!(p, ToolOverlayPrimitive::Line { .. }))
        .count();
    assert!(
        hatch_lines >= 2,
        "overlapping courtyard in Free mode must emit diagonal hatch lines in Tool::preview(); got {hatch_lines}"
    );
}
