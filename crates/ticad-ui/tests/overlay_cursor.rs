use std::sync::Arc;
use std::time::Duration;
use ticad_core::Snapshot;
use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle, Schema};
use ticad_edit::snap::{SnapContext, SnapKind};
use ticad_edit::state::{CursorState, EditorState};
use ticad_edit::tool::{Input, Modifiers, Overlay, Tool, ToolStep};
use ticad_engine::handle::EngineHandle;
use ticad_model::to_mm;
use ticad_model::units::Point;
use ticad_render::overlay::{
    GlyphKind, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme,
};
use ticad_render::{Image, View};
use ticad_ui::app::HeadlessShell;
use ticad_ui::overlays::cursor::{
    CrosshairStyle, CursorProvider, CursorSettings, CursorSettingsHandle,
    PREF_CURSOR_ALWAYS_VISIBLE, PREF_CURSOR_CROSSHAIR_STYLE, register_cursor_prefs,
};
use ticad_ui::overlays::{
    MAX_GLYPH_SIZE_PX, MIN_GLYPH_SIZE_PX, OverlayRegistry, draw_offscreen_overlays,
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

fn count_non_bg_pixels(img: &Image, bg: [u8; 3]) -> usize {
    img.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] != bg[0] || px[1] != bg[1] || px[2] != bg[2])
        .count()
}

fn collect_lines(list: &OverlayList) -> Vec<((f64, f64), (f64, f64))> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Line { a_mm, b_mm, .. } => Some((*a_mm, *b_mm)),
            _ => None,
        })
        .collect()
}

type GlyphInfo = ((f64, f64), GlyphKind, f32, Option<String>);

fn collect_glyphs(list: &OverlayList) -> Vec<GlyphInfo> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::GlyphMarker {
                at_mm,
                kind,
                size_px,
                label,
                ..
            } => Some((*at_mm, *kind, *size_px, label.clone())),
            _ => None,
        })
        .collect()
}

fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

struct ActiveOpTool {
    in_progress: bool,
}

impl Tool for ActiveOpTool {
    fn id(&self) -> &str {
        "test.active_op"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }

    fn preview(&self) -> Overlay {
        Overlay::default()
    }

    fn operation_in_progress(&self) -> bool {
        self.in_progress
    }
}

fn setup_test_board(name: &str) -> (std::path::PathBuf, Arc<Snapshot>) {
    let dir = std::env::temp_dir().join(format!("ticad-ui-cursor-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");
    let mut engine = ticad_dsl::front_end_engine();
    engine.new_board(&pcb, 2, &[], None).expect("new board");
    let handle = EngineHandle::spawn(engine);
    let snapshot = handle.latest().expect("snapshot");
    (dir, snapshot)
}

// req: REQ_UI_076
#[test]
fn req_ui_076_small_full_and_45_degree_crosshair() {
    let (dir, snapshot) = setup_test_board("styles");
    let mut editor = EditorState::new();

    // Snap a raw point slightly off-grid so a Grid snap is active and snapped != raw.
    let raw = Point::mm(10.12, 15.08);
    editor.update_cursor(raw, &SnapContext::cursor(Modifiers::NONE), &snapshot);
    let cursor = editor.cursor().expect("cursor state").clone();
    assert_eq!(cursor.snap_kind, SnapKind::Grid);
    assert_ne!(cursor.snapped, cursor.raw, "test needs snapped != raw");
    let cx = to_mm(cursor.snapped.x);
    let cy = to_mm(cursor.snapped.y);

    let view = test_view((40.0, 40.0), (800, 800));
    let zoomed_view = test_view((20.0, 20.0), (800, 800));

    let mut schema = Schema::new();
    register_cursor_prefs(&mut schema);
    let prefs = PrefsHandle::new(Prefs::new(schema));
    prefs
        .set(PREF_CURSOR_ALWAYS_VISIBLE, PrefValue::Bool(true))
        .expect("set always_visible");

    let settings = CursorSettingsHandle::new(CursorSettings::default());
    let mut registry = OverlayRegistry::new();
    registry.register("cursor", Box::new(CursorProvider::with_handle(settings.clone())));

    // 1. Small crosshair (default).
    prefs
        .set(
            PREF_CURSOR_CROSSHAIR_STYLE,
            PrefValue::String("small".into()),
        )
        .expect("set small");
    assert!(settings.sync_from_prefs(&prefs));
    assert_eq!(settings.get().style, CrosshairStyle::Small);

    let small_list = registry.assemble(&snapshot, &editor, &view);
    let small_lines = collect_lines(&small_list);
    assert_eq!(small_lines.len(), 2, "small crosshair must emit 2 lines");
    // One horizontal, one vertical, centered at (cx, cy), shorter than full viewport.
    let has_horiz = small_lines
        .iter()
        .any(|(a, b)| approx_eq(a.1, cy, 1e-6) && approx_eq(b.1, cy, 1e-6) && (b.0 - a.0).abs() < 10.0);
    let has_vert = small_lines
        .iter()
        .any(|(a, b)| approx_eq(a.0, cx, 1e-6) && approx_eq(b.0, cx, 1e-6) && (b.1 - a.1).abs() < 10.0);
    assert!(has_horiz && has_vert, "small crosshair must have orthogonal short arms");

    // Constant on-screen size across zoom levels: at 2x zoom, mm length halves.
    let zoomed_small = registry.assemble(&snapshot, &editor, &zoomed_view);
    let z_lines = collect_lines(&zoomed_small);
    let len_1x = (small_lines[0].1.0 - small_lines[0].0.0)
        .hypot(small_lines[0].1.1 - small_lines[0].0.1);
    let len_2x = (z_lines[0].1.0 - z_lines[0].0.0)
        .hypot(z_lines[0].1.1 - z_lines[0].0.1);
    assert!(
        approx_eq(len_1x, len_2x * 2.0, 1e-6),
        "small crosshair arm must keep constant screen px across zoom: 1x={len_1x}, 2x={len_2x}"
    );

    // 2. Full-window crosshair.
    prefs
        .set(
            PREF_CURSOR_CROSSHAIR_STYLE,
            PrefValue::String("full".into()),
        )
        .expect("set full");
    assert!(settings.sync_from_prefs(&prefs));
    assert_eq!(settings.get().style, CrosshairStyle::FullWindow);

    let full_list = registry.assemble(&snapshot, &editor, &view);
    let full_lines = collect_lines(&full_list);
    assert_eq!(full_lines.len(), 2, "full crosshair must emit 2 lines");
    let full_horiz = full_lines.iter().any(|(a, b)| {
        approx_eq(a.1, cy, 1e-6)
            && approx_eq(b.1, cy, 1e-6)
            && approx_eq(a.0, 0.0, 1e-6)
            && approx_eq(b.0, 40.0, 1e-6)
    });
    let full_vert = full_lines.iter().any(|(a, b)| {
        approx_eq(a.0, cx, 1e-6)
            && approx_eq(b.0, cx, 1e-6)
            && approx_eq(a.1, 0.0, 1e-6)
            && approx_eq(b.1, 40.0, 1e-6)
    });
    assert!(full_horiz && full_vert, "full crosshair must span entire viewport");

    // 3. 45-degree crosshair.
    prefs
        .set(
            PREF_CURSOR_CROSSHAIR_STYLE,
            PrefValue::String("45_deg".into()),
        )
        .expect("set 45_deg");
    assert!(settings.sync_from_prefs(&prefs));
    assert_eq!(settings.get().style, CrosshairStyle::Angle45);

    let diag_list = registry.assemble(&snapshot, &editor, &view);
    let diag_lines = collect_lines(&diag_list);
    assert_eq!(diag_lines.len(), 2, "45-degree crosshair must emit 2 diagonal lines");
    for (a, b) in &diag_lines {
        let dx = (b.0 - a.0).abs();
        let dy = (b.1 - a.1).abs();
        assert!(approx_eq(dx, dy, 1e-6) && dx > 0.0, "arm must be 45 degrees");
        assert!(
            approx_eq((a.0 + b.0) * 0.5, cx, 1e-6) && approx_eq((a.1 + b.1) * 0.5, cy, 1e-6),
            "45-degree arm must be centered at snapped cursor"
        );
    }

    // 4. Snap glyph (UIG-046: 12-16 px, UIG-051: names snap target when snapped != raw).
    let glyphs = collect_glyphs(&small_list);
    assert_eq!(glyphs.len(), 1, "active snap with snapped != raw must emit 1 glyph");
    let (g_at, _g_kind, g_size, g_label) = &glyphs[0];
    assert!(approx_eq(g_at.0, cx, 1e-6) && approx_eq(g_at.1, cy, 1e-6));
    assert!(
        *g_size >= MIN_GLYPH_SIZE_PX && *g_size <= MAX_GLYPH_SIZE_PX,
        "glyph size {g_size} must be in 12..=16 logical px (UIG-046)"
    );
    assert!(
        g_label.as_deref().is_some_and(|s| !s.is_empty()),
        "snap glyph must name the snap target (UIG-051)"
    );

    // ObjectHotspot with explicit target name (e.g. "Pad centre").
    editor.set_cursor(CursorState {
        raw: Point::mm(10.1, 10.1),
        snapped: Point::mm(10.0, 10.0),
        snap_kind: SnapKind::ObjectHotspot,
        snap_target: Some("Pad centre".into()),
    });
    let hotspot_list = registry.assemble(&snapshot, &editor, &view);
    let hotspot_glyphs = collect_glyphs(&hotspot_list);
    assert_eq!(hotspot_glyphs.len(), 1);
    assert_eq!(hotspot_glyphs[0].3.as_deref(), Some("Pad centre"));

    // No snap active (SnapKind::None) => no snap glyph, crosshair still drawn at raw/snapped.
    editor.set_cursor(CursorState {
        raw: Point::mm(10.1, 10.1),
        snapped: Point::mm(10.1, 10.1),
        snap_kind: SnapKind::None,
        snap_target: None,
    });
    let nosnap_list = registry.assemble(&snapshot, &editor, &view);
    assert!(collect_glyphs(&nosnap_list).is_empty(), "no snap => no snap glyph");
    assert_eq!(collect_lines(&nosnap_list).len(), 2, "crosshair still drawn");

    // Offscreen render check: drawing overlays produces visible pixels.
    let bg = [20, 20, 24];
    let mut img = blank_image(800, 800, bg);
    draw_offscreen_overlays(
        &mut img,
        &snapshot,
        &editor,
        &view,
        &registry,
        &OverlayPalette::for_theme(OverlayTheme::Dark),
    );
    assert!(count_non_bg_pixels(&img, bg) > 0, "crosshair must render pixels");

    let _ = std::fs::remove_dir_all(&dir);
}

// req: REQ_UI_077
#[test]
fn req_ui_077_crosshair_always_visible_setting() {
    let (dir, snapshot) = setup_test_board("always-vis");

    let mut schema = Schema::new();
    register_cursor_prefs(&mut schema);
    let prefs = PrefsHandle::new(Prefs::new(schema));
    let settings = CursorSettingsHandle::new(CursorSettings::default());
    settings.sync_from_prefs(&prefs);

    let mut registry = OverlayRegistry::new();
    registry.register("cursor", Box::new(CursorProvider::with_handle(settings.clone())));
    let view = test_view((40.0, 40.0), (800, 800));

    let mut editor = EditorState::with_default_tool(Box::new(ActiveOpTool { in_progress: false }));
    editor.update_cursor(Point::mm(10.15, 10.15), &SnapContext::cursor(Modifiers::NONE), &snapshot);

    // 1. always_visible = false, idle tool => crosshair hidden even when pointer is over canvas.
    prefs
        .set(PREF_CURSOR_ALWAYS_VISIBLE, PrefValue::Bool(false))
        .expect("set always_visible false");
    settings.sync_from_prefs(&prefs);
    assert!(!settings.get().always_visible);
    let idle_hidden = registry.assemble(&snapshot, &editor, &view);
    assert!(
        idle_hidden.is_empty(),
        "when always_visible=false and idle, crosshair must not be drawn"
    );

    // 2. always_visible = false, active operation in progress => crosshair visible.
    editor.push_tool(Box::new(ActiveOpTool { in_progress: true }), &snapshot);
    assert!(editor.operation_in_progress());
    let op_visible = registry.assemble(&snapshot, &editor, &view);
    assert!(
        !collect_lines(&op_visible).is_empty(),
        "during active operation, crosshair must be drawn even with always_visible=false"
    );
    editor.pop_tool(&snapshot);
    assert!(!editor.operation_in_progress());

    // 3. always_visible = true, idle tool => crosshair stays visible whenever pointer is over canvas.
    prefs
        .set(PREF_CURSOR_ALWAYS_VISIBLE, PrefValue::Bool(true))
        .expect("set always_visible true");
    assert!(settings.sync_from_prefs(&prefs));
    assert!(settings.get().always_visible);
    let always_vis_list = registry.assemble(&snapshot, &editor, &view);
    assert_eq!(
        collect_lines(&always_vis_list).len(),
        2,
        "when always_visible=true, crosshair must be drawn while pointer is over canvas"
    );

    // 4. Pointer leaves canvas => crosshair disappears even with always_visible = true.
    editor.clear_cursor();
    let off_canvas = registry.assemble(&snapshot, &editor, &view);
    assert!(
        off_canvas.is_empty(),
        "when pointer leaves canvas, crosshair must not be drawn"
    );

    // 5. Same-frame pointer event in HeadlessShell: moving pointer over canvas draws crosshair
    //    in the frame of the pointer event.
    let pcb = dir.join("shell.kicad_pcb");
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell");
    for line in [
        format!("board.new path=\"{}\"", pcb.display()),
        "outline 0,0 40,30".to_string(),
    ] {
        let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, &line).expect("exec tl");
        assert!(!r.reply.is_error, "tl '{line}' failed: {}", r.reply.text);
    }
    shell.shell.state.poll_changes();

    // Run one frame to establish canvas rect and fit view.
    shell.step_inputs(vec![], Duration::from_millis(16));
    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let pointer_pos = canvas_rect.center() + egui::vec2(7.0, 5.0);

    // Send PointerMoved in the same frame and verify editor.cursor() is populated immediately.
    shell.step_input(
        egui::Event::PointerMoved(pointer_pos),
        Duration::from_millis(32),
    );
    assert!(
        shell.shell.state.editor.cursor().is_some(),
        "cursor state must be updated in the frame of the pointer event"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
