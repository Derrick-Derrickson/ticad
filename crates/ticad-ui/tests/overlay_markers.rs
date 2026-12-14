mod common;

use std::sync::Arc;
use ticad_core::snapshot::Part;
use ticad_core::Snapshot;
use ticad_drc::{Severity, Violation, ViolationState};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::overlays::markers::collect_markers;
use ticad_edit::state::EditorState;
use ticad_model::board::Board;
use ticad_model::units::Point;
use ticad_model::{LayerId, Nm};
use ticad_render::overlay::{
    GlyphKind, OverlayColor, OverlayPalette, OverlayPrimitive, OverlayTheme, OverlayToken,
    draw_overlays,
};
use ticad_render::{Image, View};
use ticad_ui::app::HeadlessShell;
use ticad_ui::overlays::OverlayRegistry;
use ticad_ui::testkit::Screenshot;
use ticad_ui::tokens::{ThemeMode, contrast_ratio, glyph_halo_colour, overlay_colour};

fn mm(v: f64) -> Nm {
    (v * 1_000_000.0).round() as Nm
}

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.0, 0.06, 0.14],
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

fn make_violation(
    kind: &'static str,
    pos_mm: (f64, f64),
    severity: Severity,
    state: ViolationState,
) -> Violation {
    let pos = Point::mm(pos_mm.0, pos_mm.1);
    Violation {
        kind,
        rule: format!("rule-{kind}"),
        pos,
        layer: Some(LayerId::F_CU),
        required: Some(mm(0.2)),
        actual: Some(mm(0.1)),
        severity,
        state,
        items: Vec::new(),
        item_uuids: vec![format!("item-{kind}")],
    }
}

fn snap_with_violations(board: Board, violations: Vec<Violation>) -> Snapshot {
    Snapshot::new(1, Arc::new(board)).with_part(1, Part::Violations(Arc::new(violations)))
}

fn color_matches(px: [u8; 4], target: [u8; 4], tol: u8) -> bool {
    px[0].abs_diff(target[0]) <= tol
        && px[1].abs_diff(target[1]) <= tol
        && px[2].abs_diff(target[2]) <= tol
}

fn has_color_in_box(
    img: &Image,
    cx: i32,
    cy: i32,
    radius: i32,
    target: [u8; 4],
    tol: u8,
) -> bool {
    let min_x = (cx - radius).max(0) as u32;
    let max_x = (cx + radius).min(img.width as i32 - 1) as u32;
    let min_y = (cy - radius).max(0) as u32;
    let max_y = (cy + radius).min(img.height as i32 - 1) as u32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let idx = ((y * img.width + x) * 4) as usize;
            let px = [
                img.rgba[idx],
                img.rgba[idx + 1],
                img.rgba[idx + 2],
                img.rgba[idx + 3],
            ];
            if color_matches(px, target, tol) {
                return true;
            }
        }
    }
    false
}

fn marker_pixel_bbox(img: &Image, target: [u8; 4], tol: u8) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in 0..img.height {
        for x in 0..img.width {
            let idx = ((y * img.width + x) * 4) as usize;
            let px = [
                img.rgba[idx],
                img.rgba[idx + 1],
                img.rgba[idx + 2],
                img.rgba[idx + 3],
            ];
            if color_matches(px, target, tol) {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    found.then_some((min_x, min_y, max_x, max_y))
}

#[test]
fn violation_markers_drawn_for_every_finding() {
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "markers-drawn");

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let theme_cmd = match mode {
            ThemeMode::Dark => "view.theme theme=\"dark\"",
            ThemeMode::Light => "view.theme theme=\"light\"",
        };
        let _ = ticad_dsl::exec_line(&mut &shell.shell.state.handle, theme_cmd);
        shell.shell.state.poll_changes();
        shell.render_initial();

        let snap = shell
            .shell
            .state
            .snapshot
            .as_ref()
            .expect("snapshot present");
        let markers = collect_markers(snap);
        assert!(
            !markers.is_empty(),
            "fixture board must have at least one DRC finding"
        );

        let canvas_rect = shell.regions().canvas.expect("canvas rect recorded");
        let view = &shell.shell.state.editor.view;
        let (_, canvas_theme) = shell.shell.state.appearance_and_theme();
        let palette = canvas_theme.to_overlay_palette();
        let ppp = shell.scale_factor();

        let png = shell.screenshot_png();
        let shot = Screenshot::from_png(&png).expect("decode screenshot");

        for m in markers.iter() {
            let expected_rgb = match (m.state, m.severity) {
                (ViolationState::Waived, _) => palette.info,
                (_, Severity::Error) => palette.error,
                (_, Severity::Warning) => palette.warning,
                (_, Severity::Ignore) => palette.info,
            };
            let mx = ticad_model::to_mm(m.pos.x);
            let my = ticad_model::to_mm(m.pos.y);
            let cx = ticad_model::to_mm(view.center.x);
            let cy = ticad_model::to_mm(view.center.y);
            let mm_per_px = view.nm_per_px / 1_000_000.0;
            let sx = canvas_rect.center().x + ((mx - cx) / mm_per_px) as f32;
            let sy = canvas_rect.center().y + ((my - cy) / mm_per_px) as f32;
            let px_x = (sx * ppp).round() as i32;
            let px_y = (sy * ppp).round() as i32;

            let r = (16.0 * ppp).ceil() as i32;
            let mut found = false;
            for yy in (px_y - r).max(0)..=(px_y + r).min(shot.height as i32 - 1) {
                for xx in (px_x - r).max(0)..=(px_x + r).min(shot.width as i32 - 1) {
                    if color_matches(shot.pixel(xx as u32, yy as u32), expected_rgb, 24) {
                        found = true;
                        break;
                    }
                }
                if found {
                    break;
                }
            }
            assert!(
                found,
                "mode {mode:?}: expected marker color {expected_rgb:?} near ({px_x}, {px_y}) for finding {}",
                m.key
            );
        }
    }
}

#[test]
fn marker_glyph_size_constant_across_zoom() {
    let board = Board::new();
    let v = make_violation("clearance", (25.0, 25.0), Severity::Error, ViolationState::Open);
    let snap = snap_with_violations(board, vec![v]);
    let editor = EditorState::new();
    let registry = OverlayRegistry::with_defaults();
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);

    let view_near = test_view((25.0, 25.0), (20.0, 20.0), (200, 200));
    let view_far = test_view((25.0, 25.0), (200.0, 200.0), (200, 200));

    let list_near = registry.assemble(&snap, &editor, &view_near);
    let list_far = registry.assemble(&snap, &editor, &view_far);

    let size_near = list_near
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::GlyphMarker { size_px, .. } => Some(*size_px),
            _ => None,
        })
        .expect("near view emits marker glyph");
    let size_far = list_far
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::GlyphMarker { size_px, .. } => Some(*size_px),
            _ => None,
        })
        .expect("far view emits marker glyph");
    assert!(
        (size_near - size_far).abs() < 1e-4,
        "marker glyph size must be constant across zoom: near={size_near}, far={size_far}"
    );

    let mut img_near = blank_image(200, 200, [0, 16, 35]);
    let mut img_far = blank_image(200, 200, [0, 16, 35]);
    draw_overlays(&mut img_near, &view_near, &list_near, &palette);
    draw_overlays(&mut img_far, &view_far, &list_far, &palette);

    let bb_near = marker_pixel_bbox(&img_near, palette.error, 10).expect("near pixels");
    let bb_far = marker_pixel_bbox(&img_far, palette.error, 10).expect("far pixels");
    let w_near = (bb_near.2 - bb_near.0) as i32;
    let h_near = (bb_near.3 - bb_near.1) as i32;
    let w_far = (bb_far.2 - bb_far.0) as i32;
    let h_far = (bb_far.3 - bb_far.1) as i32;

    assert!(
        (w_near - w_far).abs() <= 2 && (h_near - h_far).abs() <= 2,
        "rendered glyph size must stay constant across zoom: near=({w_near}x{h_near}), far=({w_far}x{h_far})"
    );
}

#[test]
fn marker_net_labels_do_not_overlap() {
    let eng = ticad_testkit::boards::BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG_A", &[("U1", "1"), ("U2", "1")])
        .net("SIG_B", &[("U1", "2"), ("U2", "2")])
        .track("SIG_A", "F.Cu", 12.0, 20.0, 33.0, 20.0, 0.25)
        .track("SIG_B", "F.Cu", 12.0, 20.2, 33.0, 20.2, 0.25)
        .build();
    let snap = eng.snapshot().expect("snapshot");
    let editor = EditorState::new();
    let registry = OverlayRegistry::with_defaults();

    // Zoomed in around the two parallel tracks (similar to violation_marker screen).
    let view = test_view((22.5, 20.1), (4.0, 3.0), (800, 600));
    let list = registry.assemble(&snap, &editor, &view);

    let mut label_rects: Vec<(String, f64, f64, f64, f64)> = Vec::new();
    for prim in &list.primitives {
        if let OverlayPrimitive::TextLabel {
            at_mm,
            offset_px,
            text,
            scale,
            ..
        } = prim
        {
            let (px, py) = view.mm_to_px(at_mm.0, at_mm.1);
            let x0 = px + offset_px.0 as f64;
            let y0 = py + offset_px.1 as f64;
            let s = (*scale).max(1) as f64;
            let font_h = (s * 8.0).max(12.0);
            let w = (text.chars().count().max(1) as f64) * font_h * 0.6;
            label_rects.push((text.clone(), x0, y0, x0 + w, y0 + font_h));
        }
    }

    assert!(
        label_rects.iter().any(|(t, ..)| t == "SIG_A")
            && label_rects.iter().any(|(t, ..)| t == "SIG_B"),
        "expected both SIG_A and SIG_B net labels in zoomed view, got: {label_rects:?}"
    );

    for i in 0..label_rects.len() {
        for j in (i + 1)..label_rects.len() {
            let (ref t1, ax0, ay0, ax1, ay1) = label_rects[i];
            let (ref t2, bx0, by0, bx1, by1) = label_rects[j];
            let overlaps = ax0 < bx1 && ax1 > bx0 && ay0 < by1 && ay1 > by0;
            assert!(
                !overlaps,
                "net labels {t1:?} ({ax0:.1},{ay0:.1}..{ax1:.1},{ay1:.1}) and {t2:?} ({bx0:.1},{by0:.1}..{bx1:.1},{by1:.1}) must not overlap"
            );
        }
    }
}

#[test]
fn marker_shapes_differ_by_severity() {
    let err = make_violation("clearance", (10.0, 10.0), Severity::Error, ViolationState::Open);
    let warn = make_violation("silkscreen", (20.0, 10.0), Severity::Warning, ViolationState::Open);
    let waived = make_violation("edge", (30.0, 10.0), Severity::Error, ViolationState::Waived);

    let snap = snap_with_violations(Board::new(), vec![err, warn, waived]);
    let editor = EditorState::new();
    let registry = OverlayRegistry::with_defaults();
    let view = test_view((20.0, 10.0), (40.0, 20.0), (400, 200));

    let list = registry.assemble(&snap, &editor, &view);
    let glyphs: Vec<((f64, f64), GlyphKind, OverlayColor)> = list
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::GlyphMarker {
                at_mm, kind, color, ..
            } => Some((*at_mm, *kind, *color)),
            _ => None,
        })
        .collect();

    assert_eq!(glyphs.len(), 3, "expected 3 severity markers, got {glyphs:?}");
    let err_g = glyphs.iter().find(|(p, ..)| (p.0 - 10.0).abs() < 0.1).unwrap();
    let warn_g = glyphs.iter().find(|(p, ..)| (p.0 - 20.0).abs() < 0.1).unwrap();
    let waived_g = glyphs.iter().find(|(p, ..)| (p.0 - 30.0).abs() < 0.1).unwrap();

    assert_ne!(err_g.1, warn_g.1, "error and warning shapes must differ");
    assert_ne!(err_g.1, waived_g.1, "error and waived shapes must differ");
    assert_ne!(warn_g.1, waived_g.1, "warning and waived shapes must differ");
    assert_eq!(err_g.2, OverlayToken::Error.into());
    assert_eq!(warn_g.2, OverlayToken::Warning.into());
    assert_eq!(waived_g.2, OverlayToken::Info.into());
}

/// Verifies >= 3:1 non-text contrast on every copper layer via a contrasting outline halo
/// around the violation glyph (the raw error token itself is ~1.7:1 on F.Cu, so the halo
/// provides the required 3:1 boundary contrast without altering the error token).
#[test]
fn marker_contrast_on_copper() {
    let err = make_violation("clearance", (25.0, 25.0), Severity::Error, ViolationState::Open);
    let snap = snap_with_violations(Board::new(), vec![err]);
    let editor = EditorState::new();
    let registry = OverlayRegistry::with_defaults();
    let view = test_view((25.0, 25.0), (20.0, 20.0), (200, 200));
    let list = registry.assemble(&snap, &editor, &view);

    let themes = [
        ("standard-dark", CanvasTheme::standard_dark()),
        ("standard-light", CanvasTheme::standard_light()),
        ("colour-blind-dark", CanvasTheme::colour_blind_dark()),
        ("colour-blind-light", CanvasTheme::colour_blind_light()),
    ];

    for (name, theme) in &themes {
        let palette = theme.to_overlay_palette();
        let f_cu = theme.layer_color(LayerId::F_CU);
        let mut img = blank_image(200, 200, [f_cu.r, f_cu.g, f_cu.b]);
        draw_overlays(&mut img, &view, &list, &palette);

        let fg = overlay_colour(palette.error);
        let halo = glyph_halo_colour(fg);
        let halo_rgba = [halo.r(), halo.g(), halo.b(), 255];

        // Verify both the error glyph and its contrasting halo are rendered over F.Cu copper.
        assert!(
            has_color_in_box(&img, 100, 100, 12, palette.error, 12),
            "{name}: error glyph missing on F.Cu copper"
        );
        assert!(
            has_color_in_box(&img, 100, 100, 14, halo_rgba, 12),
            "{name}: contrasting halo missing on F.Cu copper"
        );

        let fg_halo_ratio = contrast_ratio(fg, halo);
        assert!(
            fg_halo_ratio >= 3.0,
            "{name}: glyph vs halo contrast {fg_halo_ratio:.2}:1 < 3.0:1"
        );

        // Verify >= 3:1 contrast against every copper layer colour in this theme.
        for (layer, c) in theme.layers() {
            if !layer.is_copper() {
                continue;
            }
            let copper = overlay_colour([c.r, c.g, c.b, 255]);
            let halo_copper_ratio = contrast_ratio(halo, copper);
            assert!(
                halo_copper_ratio >= 3.0,
                "{name} {layer:?}: halo vs copper contrast {halo_copper_ratio:.2}:1 < 3.0:1"
            );
        }
    }
}
