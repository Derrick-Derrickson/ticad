//! View culling and level-of-detail tests (T2.025).

use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::padstack::Padstack;
use ticad_model::{DrillInfo, LayerId, NetId, Point, Track, TrackGeom, UnusedLayers, Via};
use ticad_render::composite::{CompositeParams, LayerCache};
use ticad_render::*;

const BOARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/exittest-route/ecc83-pp.kicad_pcb");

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

#[test]
fn culled_render_equals_full_render_in_view() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);

    let bb = board.bbox();
    let cx = ticad_model::to_mm(bb.center().x);
    let cy = ticad_model::to_mm(bb.center().y);
    // Zoomed-in sub-region so off-screen tiles are culled while visible primitives are >= 1 px.
    let view = ViewRequest {
        center_mm: Some((cx, cy)),
        size_mm: Some((20.0, 15.0)),
        px: Some((400, 300)),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());

    let target = gpu.target(view.px.0, view.px.1);
    let stats = gpu.draw_with_stats(&gs, &view, &target);
    assert!(stats.tiles_total > 1, "expected multiple tiles on board, got {}", stats.tiles_total);
    assert!(
        stats.tiles_drawn < stats.tiles_total,
        "expected tile culling in zoomed-in view: drawn {} vs total {}",
        stats.tiles_drawn,
        stats.tiles_total
    );

    let culled = gpu.read(&target);
    let full = gpu.render_unculled(&gs, &view);
    assert_eq!((culled.width, culled.height), (full.width, full.height));

    let max_diff = culled
        .rgba
        .iter()
        .zip(&full.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert_eq!(max_diff, 0, "culled render differed from unculled render (max channel diff {max_diff})");

    // LayerCache path must also match the unculled render.
    let mut cache = LayerCache::new();
    let params = CompositeParams::from_view(&view);
    let cached = cache.render(&gpu, &gs, &view, &params);
    let sum: u64 = cached.rgba.iter().zip(&full.rgba).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    let mean = sum as f64 / full.rgba.len() as f64;
    assert!(mean < 1.0, "cached culled render mean diff {mean} >= 1.0");
}

#[test]
fn zoomed_out_primitive_count_is_bounded() {
    let Some(gpu) = open_gpu() else { return };

    // Construct a large 400x400 mm board with >10,000 tiny primitives and >1,000 dense text items,
    // plus a few large board-scale traces.
    let (mut board, _) = ticad_model::load(BOARD).expect("load board");
    board.tracks.clear();
    board.vias.clear();
    board.footprints.clear();
    board.texts.clear();
    board.graphics.clear();
    board.zones.clear();
    board.tables.clear();
    let mut net = NetId(1);
    for ix in 0..80 {
        for iy in 0..80 {
            let x = (ix as i64) * 5_000_000; // 5 mm spacing -> 0..400 mm
            let y = (iy as i64) * 5_000_000;
            // Small via (0.12 mm diameter) and tiny stub track (0.10 mm long, 0.05 mm wide)
            board.vias.push(Via {
                pos: Point::new(x, y),
                size: 120_000,
                drill: 60_000,
                layers: (LayerId::F_CU, LayerId::B_CU),
                net,
                locked: false,
                unused: UnusedLayers::default(),
                padstack: Padstack::default(),
                uuid: String::new(),
                drill_info: DrillInfo::default(),
            });
            board.tracks.push(Track {
                geom: TrackGeom::Segment {
                    a: Point::new(x, y),
                    b: Point::new(x + 100_000, y),
                },
                width: 50_000,
                layer: LayerId::F_CU,
                net,
                locked: false,
                uuid: String::new(),
            });
            if (ix + iy) % 5 == 0 {
                board.texts.push(TextItem {
                    uuid: String::new(),
                    text: format!("R{}", ix * 80 + iy),
                    at: Point::new(x, y + 500_000),
                    angle: 0.0,
                    layer: LayerId::F_SILKS,
                    size: (1_000_000, 1_000_000), // 1.0 mm tall
                    thickness: 150_000,
                    h: HAlign::Left,
                    v: VAlign::Top,
                    style: TextStyle::default(),
                    frame: None,
                    font: None,
                    outline: None,
                });
            }
        }
        net = NetId(1 + ((ix as u32) % 4));
    }
    // Add 4 large 200 mm traces that must remain visible even when zoomed out.
    for i in 0..4 {
        let y = (i as i64) * 100_000_000 + 50_000_000;
        board.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::new(0, y),
                b: Point::new(200_000_000, y),
            },
            width: 2_000_000, // 2 mm wide, 200 mm long
            layer: LayerId::F_CU,
            net: NetId(1),
            locked: false,
            uuid: String::new(),
        });
    }

    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);

    // Zoomed-out view of the entire 400x400 mm board at 400x400 px (px_mm = 1.0 mm/px).
    let zoomed_out = ViewRequest {
        center_mm: Some((200.0, 200.0)),
        size_mm: Some((400.0, 400.0)),
        px: Some((400, 400)),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());

    let target = gpu.target(zoomed_out.px.0, zoomed_out.px.1);
    let stats = gpu.draw_with_stats(&gs, &zoomed_out, &target);

    assert!(stats.total_primitives() > 20_000, "expected >20k total primitives, got {}", stats.total_primitives());
    assert!(
        stats.drawn_primitives() < 1_000,
        "expected zoomed-out drawn primitives to be bounded (<1000), got {} (of {})",
        stats.drawn_primitives(),
        stats.total_primitives()
    );
    assert!(stats.caps_drawn >= 4, "expected large 200mm traces to remain drawn, got {}", stats.caps_drawn);
    assert_eq!(
        stats.text_caps_drawn + stats.text_tris_drawn,
        0,
        "expected dense 1mm text to be culled when zoomed out"
    );

    // Zoomed-in view of one 20x20 mm corner must cull most tiles.
    let zoomed_in = ViewRequest {
        center_mm: Some((10.0, 10.0)),
        size_mm: Some((20.0, 20.0)),
        px: Some((400, 400)),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());
    let in_stats = gpu.draw_with_stats(&gs, &zoomed_in, &target);
    assert!(in_stats.tiles_drawn < in_stats.tiles_total / 4, "expected >75% tiles culled in 20x20mm view");
}
