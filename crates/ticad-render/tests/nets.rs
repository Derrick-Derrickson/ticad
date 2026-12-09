//! Per-net table tests: colour overrides, highlight, dimming, masking, and buffer reuse.
use ticad_render::nets::{GpuNetTable, NetTable};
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

fn assert_images_equal(a: &Image, b: &Image) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    assert_eq!(a.rgba, b.rgba, "rendered images differ");
}

fn count_diff_pixels(a: &Image, b: &Image) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p != q)
        .count()
}

#[test]
fn net_table_highlight_matches_old_highlight_net() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);

    // ViewRequest::highlight_net stays as a wrapper for offscreen views.
    let via_wrapper = ViewRequest {
        tokens: Some(400),
        highlight_net: Some(1),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());

    // Equivalent explicit NetTable configuration matching the old single highlight_net behaviour:
    // net 1 highlighted in white [1, 1, 1, 1], all other nets dimmed to 0.4 intensity (1.0 - 0.6).
    let mut via_table = ViewRequest {
        tokens: Some(400),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());
    let mut nets = NetTable::new();
    nets.set_highlighted(1, true);
    nets.set_highlight_color([1.0, 1.0, 1.0, 1.0]);
    nets.set_dim_intensity(0.4);
    via_table.nets = nets;

    let img_wrapper = gpu.render(&gs, &via_wrapper);
    let img_table = gpu.render(&gs, &via_table);
    assert_images_equal(&img_wrapper, &img_table);

    // Confirm highlighting actually changed pixels compared to an unhighlighted render.
    let plain = ViewRequest {
        tokens: Some(400),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());
    let img_plain = gpu.render(&gs, &plain);
    assert!(count_diff_pixels(&img_plain, &img_table) > 0, "highlight had no visible effect");
}

#[test]
fn net_table_update_does_not_rebuild_buffers() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let gen_before = gs.generation();

    let mut view = ViewRequest {
        tokens: Some(400),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());

    let img_base = gpu.render(&gs, &view);

    // Update GpuNetTable in-place and render with different net table states using the same &GpuScene.
    let mut gpu_nets = GpuNetTable::new(&gpu);

    // 1. Colour override on net 1.
    view.nets.set_color(1, Some([0.0, 1.0, 0.2]));
    gpu_nets.update(&gpu, &view.nets);
    let img_color = gpu.render(&gs, &view);
    assert!(count_diff_pixels(&img_base, &img_color) > 0, "net colour override had no visible effect");

    // 2. Dim net 2 without global highlight.
    view.nets.clear();
    view.nets.set_dimmed(2, true);
    view.nets.set_dim_intensity(0.25);
    gpu_nets.update(&gpu, &view.nets);
    let img_dim = gpu.render(&gs, &view);
    assert!(count_diff_pixels(&img_base, &img_dim) > 0, "net dim flag had no visible effect");

    // 3. Mask net 1 (must hide net 1 completely).
    view.nets.clear();
    view.nets.set_masked(1, true);
    gpu_nets.update(&gpu, &view.nets);
    let img_masked = gpu.render(&gs, &view);
    assert!(count_diff_pixels(&img_base, &img_masked) > 0, "net mask flag had no visible effect");

    // Geometry buffers in GpuScene were never rebuilt or mutated.
    assert_eq!(gs.generation(), gen_before, "GpuScene generation changed after net table updates");
}
