mod common;

use std::fs;
use ticad_edit::grid_polar::PolarGrid;
use ticad_edit::grid_region::{LocalCartesianGrid, RegionalGrid, RegionalGridList};
use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle};
use ticad_edit::state::EditorState;
use ticad_engine::handle::EngineHandle;
use ticad_model::grid::{Grid, GridKind};
use ticad_model::units::{Point, Rect};
use ticad_render::overlay::{
    OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme, StrokePattern, draw_overlays,
};
use ticad_render::{Image, View};
use ticad_ui::overlays::grid::{
    DEFAULT_GRID_MIN_SPACING_PX, GridProvider, GridSettingsHandle, GridStyle,
    PREF_GRID_MIN_SPACING, PREF_GRID_STYLE, PREF_GRID_THICKNESS, is_grid_suppressed,
    register_grid_prefs,
};
use ticad_ui::overlays::{OverlayProvider, OverlayRegistry, draw_offscreen_overlays};

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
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

fn run_tl(kit: &mut common::UiTestKit, line: &str) {
    let res = ticad_dsl::exec_line(&mut &kit.shell().state.handle, line).expect("exec tl");
    assert!(!res.reply.is_error, "tl '{line}' failed: {}", res.reply.text);
    kit.settle();
}

// req: REQ_UI_051
#[test]
fn req_ui_051_grid_style_thickness_and_minimum_spacing() {
    let dir = TempDir::new("ticad-ui-grid-style");
    let pcb = dir.path().join("board.kicad_pcb");
    let pcb_src = r#"(kicad_pcb (version 20240108) (generator "ticad")
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
  )
)"#;
    fs::write(&pcb, pcb_src).expect("write test pcb");

    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&pcb).expect("open board");
    let handle = EngineHandle::spawn(engine);
    let mut snapshot = handle.latest().expect("snapshot");

    // 1. Default registry includes the "grid" provider.
    let reg = OverlayRegistry::with_defaults();
    assert!(
        reg.provider_names().contains(&"grid"),
        "OverlayRegistry::with_defaults() must register the grid provider"
    );

    // 2. Preferences registration & parsing for style, thickness, and minimum spacing.
    let prefs = PrefsHandle::new(Prefs::default());
    prefs
        .register_schema(register_grid_prefs)
        .expect("register grid prefs");
    let settings_handle = GridSettingsHandle::default();
    settings_handle.sync_from_prefs(&prefs);
    assert_eq!(
        settings_handle.get().min_spacing_px,
        DEFAULT_GRID_MIN_SPACING_PX
    );

    let provider = GridProvider::with_handle(settings_handle.clone());
    let mut editor = EditorState::new();
    editor.set_grid_visible(true);

    // View: 20 mm x 20 mm on 400 x 400 px -> 20 px per mm (active grid is 1 mm = 20 px >= 8 px).
    let view = test_view((0.0, 0.0), (20.0, 20.0), (400, 400));

    // --- Style: Lines with custom thickness ---
    prefs
        .set(PREF_GRID_STYLE, PrefValue::String("lines".into()))
        .unwrap();
    prefs.set(PREF_GRID_THICKNESS, PrefValue::Float(2.5)).unwrap();
    settings_handle.sync_from_prefs(&prefs);
    assert_eq!(settings_handle.get().style, GridStyle::Lines);
    assert!((settings_handle.get().thickness_px - 2.5).abs() < 1e-4);

    let mut lines_list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut lines_list);
    assert!(
        !lines_list.is_empty(),
        "Lines grid must emit primitives when spacing >= min_spacing_px"
    );
    assert!(
        lines_list.primitives.iter().all(|p| matches!(
            p,
            OverlayPrimitive::Line {
                width_px,
                pattern: StrokePattern::Solid,
                ..
            } if (*width_px - 2.5).abs() < 1e-4
        )),
        "Lines style must emit Solid Line primitives with configured thickness"
    );

    // --- Style: Dots (bounded primitive count: one dotted line per row, NOT one per dot) ---
    prefs
        .set(PREF_GRID_STYLE, PrefValue::String("dots".into()))
        .unwrap();
    prefs.set(PREF_GRID_THICKNESS, PrefValue::Float(1.5)).unwrap();
    settings_handle.sync_from_prefs(&prefs);

    let mut dots_list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut dots_list);
    assert!(
        !dots_list.is_empty(),
        "Dots grid must emit primitives when spacing >= min_spacing_px"
    );
    assert!(
        dots_list.len() <= 64,
        "Dots grid must use bounded primitive count (got {}), never one primitive per dot",
        dots_list.len()
    );
    assert!(
        dots_list.primitives.iter().all(|p| matches!(
            p,
            OverlayPrimitive::Line {
                width_px,
                pattern: StrokePattern::Dotted { .. },
                ..
            } if (*width_px - 1.5).abs() < 1e-4
        )),
        "Dots style must emit Dotted Line primitives with configured thickness"
    );

    // --- Style: Small crosses (bounded primitive count via Dashed lines) ---
    prefs
        .set(PREF_GRID_STYLE, PrefValue::String("crosses".into()))
        .unwrap();
    settings_handle.sync_from_prefs(&prefs);

    let mut crosses_list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut crosses_list);
    assert!(
        !crosses_list.is_empty(),
        "Crosses grid must emit primitives when spacing >= min_spacing_px"
    );
    assert!(
        crosses_list.len() <= 128,
        "Crosses grid must use bounded primitive count (got {})",
        crosses_list.len()
    );
    assert!(
        crosses_list.primitives.iter().all(|p| matches!(
            p,
            OverlayPrimitive::Line {
                pattern: StrokePattern::Dashed { .. },
                ..
            }
        )),
        "Crosses style must emit Dashed Line primitives"
    );

    // Verify offscreen rendering actually draws pixels for Dots, Lines, and Crosses.
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    for (style_name, list) in [
        ("lines", &lines_list),
        ("dots", &dots_list),
        ("crosses", &crosses_list),
    ] {
        let mut img = Image {
            width: 400,
            height: 400,
            rgba: [20, 20, 24, 255].repeat(400 * 400),
        };
        draw_overlays(&mut img, &view, list, &palette);
        assert!(
            count_non_bg_pixels(&img, [20, 20, 24]) > 0,
            "offscreen render for {style_name} must draw visible grid pixels"
        );
    }

    // --- Minimum on-screen spacing (UIG-052): zoom out so 1 mm grid is 2 px (< 8 px default) ---
    let zoomed_out = test_view((0.0, 0.0), (200.0, 200.0), (400, 400));
    let mut suppressed_list = OverlayList::new();
    provider.build(&snapshot, &editor, &zoomed_out, &mut suppressed_list);
    assert!(
        suppressed_list.is_empty(),
        "grid below min_spacing_px (2 px < 8 px) must be hidden"
    );
    assert!(
        is_grid_suppressed(&snapshot, &editor, &zoomed_out, &settings_handle.get()),
        "is_grid_suppressed must report true so status bar marks grid as hidden"
    );

    // Lowering min_spacing_px to 1.5 px makes the 2 px grid visible again.
    prefs
        .set(PREF_GRID_MIN_SPACING, PrefValue::Float(1.5))
        .unwrap();
    settings_handle.sync_from_prefs(&prefs);
    let mut unsuppressed_list = OverlayList::new();
    provider.build(&snapshot, &editor, &zoomed_out, &mut unsuppressed_list);
    assert!(
        !unsuppressed_list.is_empty(),
        "lowering min_spacing_px below on-screen spacing must show the grid"
    );
    assert!(
        !is_grid_suppressed(&snapshot, &editor, &zoomed_out, &settings_handle.get()),
        "is_grid_suppressed must report false when spacing >= min_spacing_px"
    );

    // Large view cap: even with min_spacing_px = 1.5 and 200x200 mm, primitive count stays bounded.
    assert!(
        unsuppressed_list.len() <= 1024,
        "large view grid primitive count must remain bounded (got {})",
        unsuppressed_list.len()
    );

    // --- Rotated & Regional grids ---
    prefs
        .set(PREF_GRID_STYLE, PrefValue::String("lines".into()))
        .unwrap();
    prefs
        .set(PREF_GRID_MIN_SPACING, PrefValue::Float(8.0))
        .unwrap();
    settings_handle.sync_from_prefs(&prefs);

    let mut regional = RegionalGridList::new();
    let rotated = LocalCartesianGrid::from_degrees(Point::ZERO, 2_000_000, 2_000_000, 45.0)
        .expect("valid rotated grid");
    regional
        .add(
            RegionalGrid::new_cartesian(
                "rot45",
                Rect::from_points(Point::mm(-8.0, -8.0), Point::mm(8.0, 8.0)),
                1,
                rotated,
            )
            .expect("valid regional grid"),
        )
        .expect("add regional grid");
    editor.set_regional_grids(regional);

    let mut reg_list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut reg_list);
    assert!(
        reg_list.len() > lines_list.len(),
        "regional rotated grid must add primitives on top of active board grid"
    );
    // At least one diagonal line (both x and y change).
    assert!(
        reg_list.primitives.iter().any(|p| matches!(
            p,
            OverlayPrimitive::Line { a_mm, b_mm, .. }
                if (a_mm.0 - b_mm.0).abs() > 0.1 && (a_mm.1 - b_mm.1).abs() > 0.1
        )),
        "rotated 45-deg regional grid must emit diagonal lines"
    );

    // --- Polar grid ---
    editor.set_regional_grids(RegionalGridList::new());
    let polar = PolarGrid::from_degrees(Point::ZERO, 2_000_000, 30.0).expect("valid polar grid");
    let mut polar_board = (*snapshot.board).clone();
    polar_board.grids.grids = vec![Grid {
        origin: polar.origin,
        spacing_x: polar.radial_step,
        spacing_y: polar.angular_step_udeg,
        kind: GridKind::Polar,
        ..polar.to_grid("polar")
    }];
    polar_board.grids.active = 0;
    let mut polar_snap = (*snapshot).clone();
    polar_snap.board = std::sync::Arc::new(polar_board);
    snapshot = std::sync::Arc::new(polar_snap);

    let mut polar_list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut polar_list);
    assert!(
        polar_list
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Circle { .. })),
        "polar grid in Lines style must emit concentric Circle rings"
    );
    assert!(
        polar_list
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Line { .. })),
        "polar grid in Lines style must emit radial Line rays"
    );

    // Offscreen assembly via draw_offscreen_overlays works end-to-end.
    let reg_with_settings = OverlayRegistry::with_grid_settings(settings_handle);
    let mut offscreen = Image {
        width: 400,
        height: 400,
        rgba: [20, 20, 24, 255].repeat(400 * 400),
    };
    let out = draw_offscreen_overlays(&mut offscreen, &snapshot, &editor, &view, &reg_with_settings, &palette);
    assert!(!out.is_empty());
}

// req: REQ_UI_052
#[test]
fn req_ui_052_grid_toggle() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [640, 480]);

    // Grid is visible initially in the interactive shell.
    assert!(
        kit.shell().state.editor.grid_visible(),
        "grid should be visible initially in the shell"
    );

    // Turn grid off via `view.grid off`.
    run_tl(&mut kit, "view.grid off");
    assert!(
        !kit.shell().state.editor.grid_visible(),
        "view.grid off should hide the grid"
    );
    assert!(
        kit.shell().state.status.grid_hidden,
        "status bar must mark grid as hidden when toggled off"
    );

    // Verify GridProvider emits 0 primitives when grid_visible is false.
    let reg = OverlayRegistry::with_defaults();
    let snap = kit.shell().state.snapshot.clone().expect("snapshot");
    let view = test_view((0.0, 0.0), (20.0, 20.0), (400, 400));
    let off_list = reg.assemble(&snap, &kit.shell().state.editor, &view);
    assert!(
        !off_list.primitives.iter().any(|p| matches!(p, OverlayPrimitive::Line { .. })),
        "GridProvider must emit no primitives when view.grid is off"
    );

    // Turn grid back on via `view.grid on`.
    run_tl(&mut kit, "view.grid on");
    assert!(
        kit.shell().state.editor.grid_visible(),
        "view.grid on should show the grid"
    );

    // Bare `view.grid` toggles off, then back on.
    run_tl(&mut kit, "view.grid");
    assert!(
        !kit.shell().state.editor.grid_visible(),
        "bare view.grid should toggle grid off"
    );
    run_tl(&mut kit, "view.grid");
    assert!(
        kit.shell().state.editor.grid_visible(),
        "bare view.grid should toggle grid back on"
    );
}

#[test]
fn active_cartesian_plus_regional_polar_dots_and_crosses() {
    use ticad_ui::overlays::grid::GridSettings;

    let mut board = ticad_model::Board::default();
    board.grids.grids = vec![Grid {
        name: "1mm".into(),
        spacing_x: 1_000_000,
        spacing_y: 1_000_000,
        origin: Point::ZERO,
        kind: GridKind::Cartesian,
    }];
    board.grids.active = 0;
    let snapshot = std::sync::Arc::new(ticad_core::Snapshot::new(1, std::sync::Arc::new(board)));

    let mut editor = EditorState::new();
    assert!(
        editor.grid_visible(),
        "EditorState should share default grid visibility = true"
    );

    let polar = PolarGrid::from_degrees(Point::ZERO, 1_000_000, 30.0).expect("valid polar grid");
    let mut regional = RegionalGridList::new();
    regional
        .add(
            RegionalGrid::new_polar(
                "polar_reg",
                Rect::from_points(Point::mm(-10.0, -10.0), Point::mm(10.0, 10.0)),
                1,
                polar,
            )
            .expect("valid regional polar grid"),
        )
        .expect("add regional polar grid");
    editor.set_regional_grids(regional);

    // Large enough view so the active Cartesian grid emits 512 Crosses lines (256 per axis at 8 px/mm).
    let view = test_view((0.0, 0.0), (255.0, 255.0), (2040, 2040));

    // 1. Dots style: active Cartesian emits Dotted lines; regional polar must emit Circle dots.
    let settings = GridSettingsHandle::new(GridSettings {
        style: GridStyle::Dots,
        min_spacing_px: 8.0,
        ..GridSettings::default()
    });
    let provider = GridProvider::with_handle(settings.clone());

    let mut dots_list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut dots_list);
    let cart_dots_lines = dots_list
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::Line {
                    pattern: StrokePattern::Dotted { .. },
                    ..
                }
            )
        })
        .count();
    let polar_dots = dots_list
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::Circle {
                    fill: Some(_),
                    stroke: None,
                    ..
                }
            )
        })
        .count();
    assert!(
        cart_dots_lines > 100,
        "expected active Cartesian grid to emit many Dotted lines, got {cart_dots_lines}"
    );
    assert!(
        polar_dots > 0 && polar_dots <= 512,
        "regional polar grid in Dots style must not be starved by active Cartesian grid (got {polar_dots})"
    );

    // 2. Crosses style: active Cartesian emits up to 512 Dashed lines; regional polar must still emit Solid cross lines.
    settings.set(GridSettings {
        style: GridStyle::Crosses,
        min_spacing_px: 8.0,
        ..GridSettings::default()
    });
    let mut crosses_list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut crosses_list);
    let cart_cross_lines = crosses_list
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::Line {
                    pattern: StrokePattern::Dashed { .. },
                    ..
                }
            )
        })
        .count();
    let polar_cross_lines = crosses_list
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::Line {
                    pattern: StrokePattern::Solid,
                    ..
                }
            )
        })
        .count();
    assert!(
        cart_cross_lines >= 250,
        "expected active Cartesian grid in Crosses style to emit >= 250 Dashed lines, got {cart_cross_lines}"
    );
    assert!(
        polar_cross_lines > 0 && polar_cross_lines % 2 == 0 && polar_cross_lines <= 1024,
        "regional polar grid in Crosses style must emit pairs of Solid cross lines and not be starved (got {polar_cross_lines})"
    );
}
