use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_edit::tool::{
    Input, Overlay, OverlayColor, OverlayPrimitive as ToolPrimitive, Tool, ToolStep,
};
use ticad_engine::handle::EngineHandle;
use ticad_model::units::Point;
use ticad_render::overlay::{
    GlyphKind, OverlayColor as RenderColor, OverlayList, OverlayPalette, OverlayPrimitive,
    OverlayTheme, OverlayToken, StrokePattern,
};
use ticad_render::{Image, TokenModel, View, ViewRequest};
use ticad_ui::overlays::{
    DEFAULT_GLYPH_SIZE_PX, DEFAULT_PROVIDER_BUDGET, DEFAULT_TOTAL_BUDGET, MAX_GLYPH_SIZE_PX,
    MIN_GLYPH_SIZE_PX, MIN_LABEL_HEIGHT_PX, OverlayProvider, OverlayRegistry, clamp_glyph_size_px,
    draw_offscreen_overlays, push_constant_glyph, push_label_px, push_scaled_label,
    should_draw_label,
};

fn test_view(size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm: (size_mm.0 * 0.5, size_mm.1 * 0.5),
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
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

struct FloodingProvider {
    count: usize,
}

impl OverlayProvider for FloodingProvider {
    fn build(
        &self,
        _snapshot: &Snapshot,
        _editor: &EditorState,
        _view: &View,
        out: &mut OverlayList,
    ) {
        for i in 0..self.count {
            let x = (i % 200) as f64;
            let y = (i / 200) as f64;
            out.line(
                (x, y),
                (x + 1.0, y + 1.0),
                OverlayToken::Info.into(),
                1.0,
                StrokePattern::Solid,
            );
        }
    }
}

// Infrastructure test, no requirement (T2.049: primitive count capped on the largest reference board).
#[test]
fn overlay_assembly_is_bounded() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb");
    let dir =
        std::env::temp_dir().join(format!("ticad-ui-overlays-bounded-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dst = dir.join("jetson.kicad_pcb");
    std::fs::copy(&src, &dst).unwrap();

    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&dst).expect("open jetson reference board");
    let handle = EngineHandle::spawn(engine);
    let snapshot: Arc<Snapshot> = handle.latest().expect("snapshot");
    let editor = EditorState::new();
    let view = ViewRequest {
        px: Some((1280, 800)),
        ..Default::default()
    }
    .resolve(&snapshot.board, &TokenModel::default());

    let mut registry = OverlayRegistry::new();
    // Register providers that attempt to emit far more than the per-provider and total budgets.
    registry.register("flood_a", Box::new(FloodingProvider { count: 25_000 }));
    registry.register_with_budget("flood_b", 512, Box::new(FloodingProvider { count: 10_000 }));

    let list = registry.assemble(&snapshot, &editor, &view);
    assert!(
        list.len() <= DEFAULT_PROVIDER_BUDGET + 512,
        "assembled primitives {} exceeded sum of provider budgets",
        list.len()
    );
    assert!(
        list.len() <= DEFAULT_TOTAL_BUDGET,
        "assembled primitives {} exceeded total budget {}",
        list.len(),
        DEFAULT_TOTAL_BUDGET
    );
    assert_eq!(list.len(), DEFAULT_PROVIDER_BUDGET + 512);

    // Also verify total cap across many providers.
    let mut many = OverlayRegistry::new().with_max_total(1000);
    many.register_with_budget("p1", 700, Box::new(FloodingProvider { count: 2000 }));
    many.register_with_budget("p2", 700, Box::new(FloodingProvider { count: 2000 }));
    let capped = many.assemble(&snapshot, &editor, &view);
    assert_eq!(capped.len(), 1000);

    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.049: labels hidden below 8 px).
#[test]
fn labels_hidden_below_8_px() {
    assert!((MIN_LABEL_HEIGHT_PX - 8.0).abs() < f64::EPSILON);

    // Zoomed out: 200 mm across 800 px => 0.25 mm/px => 1.0 mm text is 4 px (< 8 px).
    let zoomed_out = test_view((200.0, 200.0), (800, 800));
    assert!(!should_draw_label(1.0, &zoomed_out));
    assert!(!should_draw_label(1.9, &zoomed_out));

    let mut list_out = OverlayList::new();
    let pushed_out = push_scaled_label(
        &mut list_out,
        &zoomed_out,
        (50.0, 50.0),
        1.0,
        "NET1",
        OverlayToken::Selection.into(),
        None,
    );
    assert!(!pushed_out);
    assert!(list_out.is_empty(), "label below 8 px must not be added");

    // Direct pixel-height helper also suppresses < 8 px.
    assert!(!push_label_px(
        &mut list_out,
        (50.0, 50.0),
        (0, 0),
        7.9,
        "TINY",
        OverlayToken::Selection.into(),
        None,
    ));
    assert!(list_out.is_empty());

    // Zoomed in: 50 mm across 800 px => 0.0625 mm/px => 1.0 mm text is 16 px (>= 8 px).
    let zoomed_in = test_view((50.0, 50.0), (800, 800));
    assert!(should_draw_label(1.0, &zoomed_in));
    assert!(should_draw_label(0.5, &zoomed_in)); // 0.5 / 0.0625 = 8.0 px

    let mut list_in = OverlayList::new();
    let pushed_in = push_scaled_label(
        &mut list_in,
        &zoomed_in,
        (25.0, 25.0),
        1.0,
        "NET1",
        OverlayToken::Selection.into(),
        Some(RenderColor::Rgba([0, 0, 0, 200])),
    );
    assert!(pushed_in);
    assert_eq!(list_in.len(), 1);
    assert!(matches!(
        list_in.primitives[0],
        OverlayPrimitive::TextLabel { scale: 2, .. }
    ));

    // Exact 8.0 px via push_label_px is drawn.
    assert!(push_label_px(
        &mut list_in,
        (10.0, 10.0),
        (0, 0),
        8.0,
        "MIN",
        OverlayToken::Selection.into(),
        None,
    ));
    assert_eq!(list_in.len(), 2);

    // Verify offscreen rendering produces no pixels for zoomed-out and draws pixels for zoomed-in.
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let mut img_out = blank_image(800, 800, [20, 20, 24]);
    ticad_render::overlay::draw_overlays(&mut img_out, &zoomed_out, &list_out, &palette);
    assert!(
        img_out
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|&p| p == [20, 20, 24, 255]),
        "no label pixels may be drawn below 8 px"
    );

    let mut img_in = blank_image(800, 800, [20, 20, 24]);
    ticad_render::overlay::draw_overlays(&mut img_in, &zoomed_in, &list_in, &palette);
    assert!(
        img_in
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&p| p != [20, 20, 24, 255]),
        "label pixels must be drawn at >= 8 px"
    );
}

// Infrastructure test, no requirement (T2.049 / UIG-046: constant-size glyphs stay 12..16 px).
#[test]
fn constant_size_glyphs_stay_12_to_16_px() {
    assert_eq!(clamp_glyph_size_px(4.0), MIN_GLYPH_SIZE_PX);
    assert_eq!(clamp_glyph_size_px(14.0), DEFAULT_GLYPH_SIZE_PX);
    assert_eq!(clamp_glyph_size_px(32.0), MAX_GLYPH_SIZE_PX);
    assert_eq!(clamp_glyph_size_px(f32::NAN), DEFAULT_GLYPH_SIZE_PX);

    let mut list = OverlayList::new();
    push_constant_glyph(
        &mut list,
        (25.0, 25.0),
        GlyphKind::Diamond,
        OverlayToken::Error.into(),
        6.0,
        None,
    );
    match &list.primitives[0] {
        OverlayPrimitive::GlyphMarker { size_px, .. } => {
            assert!((*size_px >= 12.0) && (*size_px <= 16.0));
        }
        other => panic!("expected GlyphMarker, got {other:?}"),
    }
}

struct DummyTool {
    overlay: Overlay,
}

impl Tool for DummyTool {
    fn id(&self) -> &str {
        "test.dummy"
    }
    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }
    fn cancel(&mut self) -> ToolStep {
        ToolStep::cont()
    }
    fn preview(&self) -> Overlay {
        self.overlay.clone()
    }
}

// Infrastructure test, no requirement (T2.049: tool previews and offscreen views share assembly).
#[test]
fn tool_preview_provider_and_offscreen_assembly() {
    let dir =
        std::env::temp_dir().join(format!("ticad-ui-overlays-preview-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");

    let mut engine = ticad_dsl::front_end_engine();
    engine.new_board(&pcb, 2, &[], None).expect("new board");
    let handle = EngineHandle::spawn(engine);
    let snapshot = handle.latest().expect("snapshot");
    let mut editor = EditorState::new();

    let mut preview = Overlay::new();
    preview.push(ToolPrimitive::Line {
        a: Point::mm(10.0, 10.0),
        b: Point::mm(40.0, 40.0),
        width_nm: 500_000,
        color: OverlayColor::rgb(0, 255, 128),
    });
    preview.push(ToolPrimitive::Marker {
        at: Point::mm(25.0, 25.0),
        label: Some("P1".to_string()),
        color: OverlayColor::rgb(255, 200, 0),
    });
    editor.activate_tool(Box::new(DummyTool { overlay: preview }), &snapshot);

    let view = test_view((50.0, 50.0), (200, 200));
    let registry = OverlayRegistry::with_defaults();
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let mut img = blank_image(200, 200, [20, 20, 24]);
    let assembled =
        draw_offscreen_overlays(&mut img, &snapshot, &editor, &view, &registry, &palette);

    let tool_prims: Vec<_> = assembled
        .primitives
        .iter()
        .filter(|p| !matches!(p, OverlayPrimitive::GlyphMarker { halo: true, .. }))
        .collect();
    assert_eq!(tool_prims.len(), 2);
    assert!(
        img.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&p| p != [20, 20, 24, 255]),
        "offscreen view must render tool preview overlays"
    );

    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn drag_snap_label_clear_of_reason() {
    use ticad_edit::snap::SnapKind;
    use ticad_edit::state::CursorState;
    use ticad_ui::overlays::{
        CursorSettings, CursorSettingsHandle, GlyphObstacle, LabelSettingsHandle,
        ClearanceSettingsHandle, choose_glyph_label_placement, collect_glyph_obstacles,
    };

    let dir = std::env::temp_dir().join(format!("ticad-ui-drag-snap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");

    let mut engine = ticad_dsl::front_end_engine();
    engine.new_board(&pcb, 2, &[], None).expect("new board");
    let handle = EngineHandle::spawn(engine);
    let snapshot = handle.latest().expect("snapshot");

    let mut editor = EditorState::new();
    let mut preview = Overlay::new();
    preview.push(ToolPrimitive::Text {
        at: Point::mm(25.0, 25.0),
        text: "+1.0000, +0.0000 mm".to_owned(),
        color: OverlayColor::rgb(220, 220, 220),
        cursor_anchored: true,
    });
    preview.push(ToolPrimitive::Marker {
        at: Point::mm(25.0, 25.0),
        label: Some("Would break a required connection".to_owned()),
        color: OverlayColor::rgb(255, 80, 80),
    });
    editor.activate_tool(Box::new(DummyTool { overlay: preview }), &snapshot);
    editor.set_cursor(CursorState {
        raw: Point::mm(25.1, 25.1),
        snapped: Point::mm(25.0, 25.0),
        snap_kind: SnapKind::Grid,
        snap_target: Some("Grid".to_owned()),
    });

    let view = test_view((50.0, 50.0), (500, 500));
    let cursor_settings = CursorSettingsHandle::new(CursorSettings {
        always_visible: true,
        ..Default::default()
    });
    let registry = OverlayRegistry::with_settings(
        LabelSettingsHandle::default(),
        cursor_settings,
        ClearanceSettingsHandle::default(),
    );
    let list = registry.assemble(&snapshot, &editor, &view);

    let to_screen = |pt: (f64, f64)| {
        let (x, y) = view.mm_to_px(pt.0, pt.1);
        egui::pos2(x as f32, y as f32)
    };
    let mut obstacles = collect_glyph_obstacles(&list, to_screen);
    let text_rects: Vec<egui::Rect> = obstacles
        .iter()
        .filter_map(|o| match o {
            GlyphObstacle::Rect(r) => Some(*r),
            _ => None,
        })
        .collect();
    assert!(
        !text_rects.is_empty(),
        "collect_glyph_obstacles must include TextLabel rectangles"
    );

    let labeled_glyphs: Vec<((f64, f64), f32, String)> = list
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::GlyphMarker {
                at_mm,
                size_px,
                label: Some(txt),
                ..
            } => Some((*at_mm, *size_px, txt.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        labeled_glyphs.len(),
        2,
        "expected drag reason glyph and snap glyph"
    );

    let mut placed: Vec<(String, egui::Rect)> = Vec::new();
    for (at_mm, size_px, txt) in labeled_glyphs {
        let p = to_screen(at_mm);
        let half = clamp_glyph_size_px(size_px) * 0.5;
        let label_sz = egui::vec2((txt.chars().count().max(1) as f32) * 7.0, 14.0);
        let (pos, align) = choose_glyph_label_placement(p, half, label_sz, &obstacles);
        let rect = align.anchor_size(pos, label_sz);
        obstacles.push(GlyphObstacle::Rect(rect));
        placed.push((txt, rect));
    }

    let (reason_txt, reason_rect) = &placed[0];
    let (snap_txt, snap_rect) = &placed[1];
    assert!(
        !snap_rect.intersects(*reason_rect),
        "snap label '{snap_txt}' ({snap_rect:?}) must not overlap drag reason '{reason_txt}' ({reason_rect:?})"
    );
    for tr in &text_rects {
        assert!(
            !snap_rect.intersects(*tr),
            "snap label '{snap_txt}' ({snap_rect:?}) must not overlap text readout ({tr:?})"
        );
    }

    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}
