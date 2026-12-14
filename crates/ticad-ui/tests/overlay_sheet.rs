mod common;

use std::fs;
use ticad_edit::appearance::Appearance;
use ticad_edit::pick::{Filter, pick};
use ticad_edit::state::EditorState;
use ticad_engine::command::Params;
use ticad_engine::handle::EngineHandle;
use ticad_model::units::Point;
use ticad_render::View;
use ticad_render::overlay::{OverlayList, OverlayPrimitive};
use ticad_ui::overlays::OverlayRegistry;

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

fn collect_rects(list: &OverlayList) -> Vec<((f64, f64), (f64, f64))> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Rect { min_mm, max_mm, .. } => Some((*min_mm, *max_mm)),
            _ => None,
        })
        .collect()
}

fn collect_label_texts(list: &OverlayList) -> Vec<String> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn run_tl(kit: &mut common::UiTestKit, line: &str) {
    let res = ticad_dsl::exec_line(&mut &kit.shell().state.handle, line).expect("exec tl");
    assert!(!res.reply.is_error, "tl '{line}' failed: {}", res.reply.text);
    kit.settle();
}

// req: REQ_UI_021
#[test]
fn req_ui_021_drawing_sheet_toggle() {
    let dir = TempDir::new("ticad-ui-sheet");
    let pcb = dir.path().join("board.kicad_pcb");

    let pcb_src = r#"(kicad_pcb (version 20240108) (generator "ticad")
  (paper "A4")
  (title_block
    (title "Sensor Node")
    (date "2026-12-09")
    (rev "B2")
    (company "TiCAD Labs")
    (comment 1 "Rev B prototype")
  )
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
  )
)"#;
    fs::write(&pcb, pcb_src).expect("write test pcb");

    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&pcb).expect("open board");

    let handle = EngineHandle::spawn(engine);
    let snapshot = handle.latest().expect("snapshot");
    let mut editor = EditorState::new();
    let registry = OverlayRegistry::with_defaults();
    assert!(
        registry.provider_names().contains(&"sheet"),
        "OverlayRegistry::with_defaults() must register the sheet provider"
    );

    let view = test_view((360.0, 260.0), (1200, 900));

    // Off by default: no sheet border or title block primitives.
    assert!(
        !editor.sheet_visible(),
        "drawing sheet overlay should be off by default"
    );
    let off_list = registry.assemble(&snapshot, &editor, &view);
    let non_marker_prims: Vec<_> = off_list
        .primitives
        .iter()
        .filter(|p| !matches!(p, OverlayPrimitive::GlyphMarker { halo: true, .. }))
        .collect();
    assert!(
        non_marker_prims.is_empty(),
        "idle editor with sheet off must emit no sheet primitives"
    );

    // Toggle on: A4 border (297 x 210 mm) and title block with stage 1 title fields appear.
    editor.set_sheet_visible(true);
    let on_list = registry.assemble(&snapshot, &editor, &view);
    let rects = collect_rects(&on_list);
    assert!(
        rects.iter().any(|&(min, max)| {
            (min.0 - 0.0).abs() < 1e-6
                && (min.1 - 0.0).abs() < 1e-6
                && (max.0 - 297.0).abs() < 1e-6
                && (max.1 - 210.0).abs() < 1e-6
        }),
        "expected outer A4 sheet border (0,0)..(297,210), got {rects:?}"
    );
    assert!(
        rects.len() >= 3,
        "expected outer border, inner margin, and title block rects, got {rects:?}"
    );

    let labels = collect_label_texts(&on_list).join("\n");
    assert!(labels.contains("Sensor Node"), "title missing: {labels}");
    assert!(labels.contains("B2"), "revision missing: {labels}");
    assert!(labels.contains("2026-12-09"), "date missing: {labels}");
    assert!(labels.contains("TiCAD Labs"), "company missing: {labels}");
    assert!(
        labels.contains("Rev B prototype"),
        "comment missing: {labels}"
    );
    assert!(labels.contains("A4"), "sheet size missing: {labels}");

    // Sheet border and title block are not pickable.
    let filter = Filter::default();
    let appearance = Appearance::default();
    let picked = pick(
        Point::mm(0.0, 0.0),
        1_000_000,
        &filter,
        &appearance,
        &snapshot,
    );
    assert!(
        picked.is_empty(),
        "drawing sheet border must not be pickable"
    );

    // Change board sheet size to A3 portrait (297 x 420 mm) and verify border follows it.
    let r = handle.invoke_wait(
        "setup.set",
        Params::new().text("name", "sheet.size").text("value", "A3 portrait"),
    );
    assert!(!r.is_error, "setup.set failed: {}", r.text);
    let snapshot_a3 = handle.latest().expect("snapshot after sheet change");
    let view_a3 = test_view((400.0, 500.0), (1200, 1500));
    let a3_list = registry.assemble(&snapshot_a3, &editor, &view_a3);
    let a3_rects = collect_rects(&a3_list);
    assert!(
        a3_rects.iter().any(|&(min, max)| {
            (min.0 - 0.0).abs() < 1e-6
                && (min.1 - 0.0).abs() < 1e-6
                && (max.0 - 297.0).abs() < 1e-6
                && (max.1 - 420.0).abs() < 1e-6
        }),
        "expected A3 portrait sheet border (0,0)..(297,420), got {a3_rects:?}"
    );
    let a3_labels = collect_label_texts(&a3_list).join("\n");
    assert!(
        a3_labels.contains("A3 portrait"),
        "updated sheet format missing: {a3_labels}"
    );

    // Toggle off again: border and title block disappear.
    editor.set_sheet_visible(false);
    let off_again = registry.assemble(&snapshot_a3, &editor, &view_a3);
    let non_marker_off_again: Vec<_> = off_again
        .primitives
        .iter()
        .filter(|p| !matches!(p, OverlayPrimitive::GlyphMarker { halo: true, .. }))
        .collect();
    assert!(
        non_marker_off_again.is_empty(),
        "toggling sheet off must remove all sheet primitives"
    );
}

#[test]
fn view_sheet_command_and_zoom_fit_all() {
    let mut kit =
        common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    assert!(
        !kit.shell().state.editor.sheet_visible(),
        "view.sheet should be off initially"
    );

    // Zoom to fit all with sheet off -> sheet is excluded.
    run_tl(&mut kit, "view.zoom_fit_all");
    let nm_per_px_without_sheet = kit.shell().state.editor.view.nm_per_px;

    // Turn sheet on via `view.sheet on`.
    run_tl(&mut kit, "view.sheet on");
    assert!(
        kit.shell().state.editor.sheet_visible(),
        "view.sheet on should enable sheet overlay"
    );

    // Zoom to fit all with sheet on -> sheet (0,0)..(297,210) is included, zooming out further.
    run_tl(&mut kit, "view.zoom_fit_all");
    let nm_per_px_with_sheet = kit.shell().state.editor.view.nm_per_px;
    assert!(
        nm_per_px_with_sheet > nm_per_px_without_sheet,
        "zoom_fit_all with sheet on ({nm_per_px_with_sheet}) should zoom out further than with sheet off ({nm_per_px_without_sheet})"
    );

    // Turn sheet off via `view.sheet off`.
    run_tl(&mut kit, "view.sheet off");
    assert!(
        !kit.shell().state.editor.sheet_visible(),
        "view.sheet off should disable sheet overlay"
    );

    // Toggle with no arg.
    run_tl(&mut kit, "view.sheet");
    assert!(kit.shell().state.editor.sheet_visible());
    run_tl(&mut kit, "view.sheet");
    assert!(!kit.shell().state.editor.sheet_visible());
}
