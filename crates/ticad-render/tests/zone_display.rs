//! T2.083: Zone display modes (filled, outline, hidden) and outline hatch styles (none, edge, full).
use ticad_model::font::FontDb;
use ticad_model::{Board, LayerId};
use ticad_render::classes::ClassTable;
use ticad_render::zone_display::{ZoneDisplay, ZoneDisplayMode, ZoneHatchStyle};
use ticad_render::{Gpu, Scene, SceneLayer, View};

fn open_gpu() -> Option<Gpu> {
    match Gpu::new(None) {
        Ok(g) => Some(g),
        Err(e) => {
            assert!(
                std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(),
                "no graphics adapter ({e}); install mesa-vulkan-drivers or set TICAD_ALLOW_NO_SOFTWARE=1"
            );
            None
        }
    }
}

fn parse_board(src: &str) -> Board {
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

/// Board with a 20x20 mm zone whose outline is (10,10)..(30,30),
/// while its filled_polygon has a 6x6 mm cutout around (20,20) so fill != outline.
fn make_zone_board() -> Board {
    parse_board(
        r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
  )
  (net 0 "")
  (zone (net 0) (net_name "") (layer "F.Cu")
    (polygon (pts (xy 10 10) (xy 30 10) (xy 30 30) (xy 10 30)))
    (filled_polygon (layer "F.Cu")
      (pts
        (xy 10 10) (xy 30 10) (xy 30 30) (xy 10 30)
        (xy 10 17) (xy 17 17) (xy 17 23) (xy 23 23)
        (xy 23 17) (xy 10 17)
      )
    )
  )
)"#,
    )
}

fn make_view(classes: ClassTable, size_mm: f64) -> View {
    View {
        center_mm: (20.0, 20.0),
        size_mm: (size_mm, size_mm),
        px: (400, 400),
        layers: vec![
            (SceneLayer::ZoneFill(LayerId::F_CU), [0.85, 0.25, 0.20, 1.0]),
            (SceneLayer::Board(LayerId::F_CU), [0.86, 0.20, 0.18, 1.0]),
        ],
        background: [0.02, 0.02, 0.03],
        nets: Default::default(),
        classes,
        antialiasing: Default::default(),
    }
}

fn is_lit(img: &ticad_render::Image, x: u32, y: u32) -> bool {
    let bg = img.pixel(0, 0);
    let p = img.pixel(x, y);
    p[0].abs_diff(bg[0]) > 15 || p[1].abs_diff(bg[1]) > 15 || p[2].abs_diff(bg[2]) > 15
}

fn count_lit_in_rect(img: &ticad_render::Image, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let mut n = 0;
    for y in y0..=y1.min(img.height.saturating_sub(1)) {
        for x in x0..=x1.min(img.width.saturating_sub(1)) {
            if is_lit(img, x, y) {
                n += 1;
            }
        }
    }
    n
}

fn rect_px(view: &View, x0_mm: f64, y0_mm: f64, x1_mm: f64, y1_mm: f64) -> (u32, u32, u32, u32) {
    let (px0, py0) = view.mm_to_px(x0_mm, y0_mm);
    let (px1, py1) = view.mm_to_px(x1_mm, y1_mm);
    (
        (px0.floor().max(0.0) as u32).min(view.px.0 - 1),
        (py0.floor().max(0.0) as u32).min(view.px.1 - 1),
        (px1.ceil().max(0.0) as u32).min(view.px.0 - 1),
        (py1.ceil().max(0.0) as u32).min(view.px.1 - 1),
    )
}

// req: REQ_RTE_131
#[test]
fn req_rte_131_zone_display_modes_and_hatch_styles() {
    let Some(gpu) = open_gpu() else { return };
    let board = make_zone_board();
    let scene = Scene::build(&board, &FontDb::none());
    let gs = gpu.upload(&scene);

    let base_view = make_view(ClassTable::default(), 40.0); // 10 px / mm

    // Golden regions in mm:
    // - Boundary edge (top edge at y=10, x in 12..28)
    // - Near-edge interior band (0.3..0.6 mm inside top edge: y in 10.3..10.6, x in 12..28)
    // - Deep interior away from boundary (x in 13..16, y in 13..16)
    // - Cutout center (x in 18.5..21.5, y in 18.5..21.5) — empty in Filled, hatched in Outline+Full
    // - Exterior outside zone (x in 2..8, y in 2..8)
    let edge_r = rect_px(&base_view, 12.0, 9.8, 28.0, 10.2);
    let band_r = rect_px(&base_view, 12.0, 10.3, 28.0, 10.6);
    let interior_r = rect_px(&base_view, 13.0, 13.0, 16.0, 16.0);
    let cutout_r = rect_px(&base_view, 18.5, 18.5, 21.5, 21.5);
    let outside_r = rect_px(&base_view, 2.0, 2.0, 8.0, 8.0);

    // 1. Filled mode: fill triangles painted, cutout hollow, exterior empty.
    let mut c_filled = ClassTable::default();
    c_filled.set_zone_display(ZoneDisplay::new(ZoneDisplayMode::Filled, ZoneHatchStyle::None));
    let img_filled = gpu.render(&gs, &make_view(c_filled, 40.0));
    let interior_area = ((interior_r.2 - interior_r.0 + 1) * (interior_r.3 - interior_r.1 + 1)) as usize;
    assert_eq!(count_lit_in_rect(&img_filled, interior_r.0, interior_r.1, interior_r.2, interior_r.3), interior_area, "filled mode should paint solid interior");
    assert_eq!(count_lit_in_rect(&img_filled, cutout_r.0, cutout_r.1, cutout_r.2, cutout_r.3), 0, "filled mode should respect fill cutout");
    assert_eq!(count_lit_in_rect(&img_filled, outside_r.0, outside_r.1, outside_r.2, outside_r.3), 0, "exterior must be empty");

    // 2. Outline + None: boundary visible, near-edge band and interior hollow, cutout boundary NOT shown.
    let mut c_out_none = ClassTable::default();
    c_out_none.set_zone_display(ZoneDisplay::new(ZoneDisplayMode::Outline, ZoneHatchStyle::None));
    let img_out_none = gpu.render(&gs, &make_view(c_out_none, 40.0));
    assert!(count_lit_in_rect(&img_out_none, edge_r.0, edge_r.1, edge_r.2, edge_r.3) > 0, "outline mode must show zone boundary");
    assert_eq!(count_lit_in_rect(&img_out_none, band_r.0, band_r.1, band_r.2, band_r.3), 0, "outline+none must not hatch near-edge band");
    assert_eq!(count_lit_in_rect(&img_out_none, interior_r.0, interior_r.1, interior_r.2, interior_r.3), 0, "outline+none interior must be hollow");
    assert_eq!(count_lit_in_rect(&img_out_none, cutout_r.0, cutout_r.1, cutout_r.2, cutout_r.3), 0, "outline+none must not show fill cutout");
    assert_eq!(count_lit_in_rect(&img_out_none, outside_r.0, outside_r.1, outside_r.2, outside_r.3), 0, "exterior must be empty");

    // 3. Outline + Edge hatch: boundary + near-edge interior band hatched, deep interior hollow.
    let mut c_out_edge = ClassTable::default();
    c_out_edge.set_zone_display(ZoneDisplay::new(ZoneDisplayMode::Outline, ZoneHatchStyle::Edge));
    let img_out_edge = gpu.render(&gs, &make_view(c_out_edge, 40.0));
    assert!(count_lit_in_rect(&img_out_edge, edge_r.0, edge_r.1, edge_r.2, edge_r.3) > 0, "outline+edge must show boundary");
    let band_lit = count_lit_in_rect(&img_out_edge, band_r.0, band_r.1, band_r.2, band_r.3);
    let band_area = ((band_r.2 - band_r.0 + 1) * (band_r.3 - band_r.1 + 1)) as usize;
    assert!(band_lit > 0 && band_lit < band_area, "outline+edge must hatch (not solidly fill) near-edge band, got {band_lit}/{band_area}");
    assert_eq!(count_lit_in_rect(&img_out_edge, interior_r.0, interior_r.1, interior_r.2, interior_r.3), 0, "outline+edge deep interior must be hollow");
    assert_eq!(count_lit_in_rect(&img_out_edge, outside_r.0, outside_r.1, outside_r.2, outside_r.3), 0, "exterior must be empty");

    // 4. Outline + Full hatch: boundary + entire zone boundary interior hatched (including cutout region since outline is shown, not fill triangles).
    let mut c_out_full = ClassTable::default();
    c_out_full.set_zone_display(ZoneDisplay::new(ZoneDisplayMode::Outline, ZoneHatchStyle::Full));
    let img_out_full = gpu.render(&gs, &make_view(c_out_full.clone(), 40.0));
    assert!(count_lit_in_rect(&img_out_full, edge_r.0, edge_r.1, edge_r.2, edge_r.3) > 0, "outline+full must show boundary");
    let int_lit = count_lit_in_rect(&img_out_full, interior_r.0, interior_r.1, interior_r.2, interior_r.3);
    assert!(int_lit > 0 && int_lit < interior_area, "outline+full must hatch interior, got {int_lit}/{interior_area}");
    let cutout_lit = count_lit_in_rect(&img_out_full, cutout_r.0, cutout_r.1, cutout_r.2, cutout_r.3);
    assert!(cutout_lit > 0, "outline+full uses zone boundary, not fill triangles");
    assert_eq!(count_lit_in_rect(&img_out_full, outside_r.0, outside_r.1, outside_r.2, outside_r.3), 0, "exterior must be empty");

    // 5. Hatch spacing constant on screen across zoom levels (40 mm vs 80 mm view).
    let zoomed_out_view = make_view(c_out_full, 80.0);
    let img_zoomed_out = gpu.render(&gs, &zoomed_out_view);
    // Measure lit fraction along horizontal scanline inside the zone at y = 200 (center).
    let lit_40: usize = (140..=260).filter(|&x| is_lit(&img_out_full, x, 200)).count();
    let lit_80: usize = (170..=230).filter(|&x| is_lit(&img_zoomed_out, x, 200)).count();
    // Both should have ~1/4..1/3 of pixels lit (periodic screen-space hatch), not scaling by 2x!
    let frac_40 = lit_40 as f64 / 121.0;
    let frac_80 = lit_80 as f64 / 61.0;
    assert!(
        (frac_40 - frac_80).abs() < 0.12,
        "hatch screen-space density should be constant across zoom: 40mm={frac_40:.3}, 80mm={frac_80:.3}"
    );

    // 6. Hidden mode: everything inside zone is invisible.
    let mut c_hidden = ClassTable::default();
    c_hidden.set_zone_display(ZoneDisplay::new(ZoneDisplayMode::Hidden, ZoneHatchStyle::Full));
    let img_hidden = gpu.render(&gs, &make_view(c_hidden, 40.0));
    let whole_zone = rect_px(&base_view, 9.0, 9.0, 31.0, 31.0);
    assert_eq!(
        count_lit_in_rect(&img_hidden, whole_zone.0, whole_zone.1, whole_zone.2, whole_zone.3),
        0,
        "hidden mode must hide zone boundary, fill, and hatch"
    );
}
