//! Per-net table tests: colour overrides, highlight, dimming, masking, and buffer reuse.
use ticad_render::aa::Antialiasing;
use ticad_render::classes::ClassTable;
use ticad_render::composite::{CompositeParams, LayerCache, PassStats};
use ticad_render::nets::{NET_TABLE_WIDTH, NetTable};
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
    nets.set_highlight_color(Some([1.0, 1.0, 1.0, 1.0]));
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
fn net_table_highlight_preserves_layer_color_and_dims_others() {
    let Some(gpu) = open_gpu() else { return };
    let sx = ticad_sexpr::parse(
        r#"(kicad_pcb (version 20240108) (generator ticad)
            (layers
                (0 "F.Cu" signal)
                (31 "B.Cu" signal)
            )
            (net 0 "")
            (net 1 "SIG1")
            (net 2 "SIG2")
            (segment (start 10 20) (end 40 20) (width 4) (layer "F.Cu") (net 1))
            (segment (start 10 40) (end 40 40) (width 4) (layer "F.Cu") (net 2))
        )"#,
    )
    .expect("parse board");
    let board = ticad_model::read::from_sexpr(&sx).expect("from_sexpr");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);

    let layer_color = [0.8_f32, 0.2, 0.4, 1.0];
    let mut view = View {
        center_mm: (25.0, 30.0),
        size_mm: (50.0, 50.0),
        px: (100, 100),
        layers: vec![(SceneLayer::Board(ticad_model::LayerId::F_CU), layer_color)],
        background: [0.0, 0.0, 0.0],
        nets: NetTable::new(),
        classes: ClassTable::default(),
        antialiasing: Antialiasing::Off,
    };

    let (px1, py1) = view.mm_to_px(25.0, 20.0);
    let (px2, py2) = view.mm_to_px(25.0, 40.0);

    let img_plain = gpu.render(&gs, &view);
    let expected_full = [204u8, 51, 102, 255];
    assert_eq!(img_plain.pixel(px1 as u32, py1 as u32), expected_full);
    assert_eq!(img_plain.pixel(px2 as u32, py2 as u32), expected_full);

    // Default NetTable::with_highlight has highlight_color == None and dim_intensity == 0.30 (UIG-047).
    view.nets = NetTable::with_highlight(1);
    assert_eq!(view.nets.highlight_color(), None);

    let img_hl = gpu.render(&gs, &view);
    // Highlighted net keeps its layer colour at full intensity (no hue change to white).
    assert_eq!(img_hl.pixel(px1 as u32, py1 as u32), expected_full);
    // Non-highlighted net is scaled by 30% dim_intensity.
    let expected_dimmed = [61u8, 15, 31, 255];
    assert_eq!(img_hl.pixel(px2 as u32, py2 as u32), expected_dimmed);

    // Verify LayerCache::draw produces the same result.
    let mut cache = LayerCache::new();
    let params = CompositeParams::from_view(&view);
    let img_cached = cache.render(&gpu, &gs, &view, &params);
    assert_eq!(img_cached.pixel(px1 as u32, py1 as u32), expected_full);
    assert_eq!(img_cached.pixel(px2 as u32, py2 as u32), expected_dimmed);
}

#[test]
fn net_table_update_does_not_rebuild_buffers() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let gen_before = gs.generation();
    let layer_gens_before = gs.layer_generations();

    let mut view = ViewRequest {
        tokens: Some(400),
        ..Default::default()
    }
    .resolve(&board, &TokenModel::default());

    let params = CompositeParams::from_view(&view);
    let target = gpu.target(view.px.0, view.px.1);
    let mut cache = LayerCache::new();

    // 0. Base draw with empty net table -> 1x1 texture.
    let stats0 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(stats0.geometry_passes > 0);
    assert_eq!(stats0.composite_passes, 1);
    let img_base = gpu.read(&target);
    {
        let nt = cache.net_table().expect("LayerCache allocates GpuNetTable");
        assert_eq!(nt.size(), (1, 1));
        assert_eq!(nt.reallocations(), 0);
    }

    // 1. Colour override on net 1 -> reallocates to (NET_TABLE_WIDTH, 1).
    view.nets.set_color(1, Some([0.0, 1.0, 0.2]));
    let stats1 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(stats1.geometry_passes > 0);
    assert_eq!(stats1.composite_passes, 1);
    let img_color = gpu.read(&target);
    assert!(count_diff_pixels(&img_base, &img_color) > 0, "net colour override had no visible effect");
    let (reallocs_after_grow, rows_after_grow) = {
        let nt = cache.net_table().expect("net_table");
        assert_eq!(nt.size(), (NET_TABLE_WIDTH, 1));
        assert_eq!(nt.reallocations(), 1);
        (nt.reallocations(), nt.rows_uploaded())
    };

    // 2. Unchanged frame -> zero geometry passes, composite only, no net table uploads.
    let stats2 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert_eq!(stats2, PassStats { geometry_passes: 0, composite_passes: 1 });
    {
        let nt = cache.net_table().expect("net_table");
        assert_eq!(nt.reallocations(), reallocs_after_grow);
        assert_eq!(nt.rows_uploaded(), rows_after_grow);
    }

    // 3. Dim net 2 without global highlight -> reuses (NET_TABLE_WIDTH, 1) texture in place.
    view.nets.clear();
    view.nets.set_dimmed(2, true);
    view.nets.set_dim_intensity(0.25);
    let stats3 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(stats3.geometry_passes > 0);
    assert_eq!(stats3.composite_passes, 1);
    let img_dim = gpu.read(&target);
    assert!(count_diff_pixels(&img_base, &img_dim) > 0, "net dim flag had no visible effect");
    {
        let nt = cache.net_table().expect("net_table");
        assert_eq!(nt.size(), (NET_TABLE_WIDTH, 1));
        assert_eq!(nt.reallocations(), reallocs_after_grow, "net texture should be reused in place");
        assert_eq!(nt.rows_uploaded(), rows_after_grow + 1, "only changed row should be uploaded");
    }

    // 4. Mask net 1 -> reuses (NET_TABLE_WIDTH, 1) texture in place.
    view.nets.clear();
    view.nets.set_masked(1, true);
    let stats4 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(stats4.geometry_passes > 0);
    assert_eq!(stats4.composite_passes, 1);
    let img_masked = gpu.read(&target);
    assert!(count_diff_pixels(&img_base, &img_masked) > 0, "net mask flag had no visible effect");
    {
        let nt = cache.net_table().expect("net_table");
        assert_eq!(nt.size(), (NET_TABLE_WIDTH, 1));
        assert_eq!(nt.reallocations(), reallocs_after_grow, "net texture should be reused in place");
        assert_eq!(nt.rows_uploaded(), rows_after_grow + 2, "only changed row should be uploaded");
    }

    // Geometry buffers in GpuScene were never rebuilt or mutated.
    assert_eq!(gs.generation(), gen_before, "GpuScene generation changed after net table updates");
    assert_eq!(gs.layer_generations(), layer_gens_before, "GpuScene layer generations changed");
}
