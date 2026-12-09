//! Cached layer texture rendering and compositing tests.
use ticad_render::composite::{CompositeParams, LayerCache};
use ticad_render::*;

const BOARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/exittest-route/ecc83-pp.kicad_pcb");
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/ecc83-pp-software.png");

fn decode_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().expect("png header");
    let mut buf = vec![0; r.output_buffer_size().expect("png size")];
    let info = r.next_frame(&mut buf).expect("png frame");
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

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

fn assert_images_close(a: &Image, b: &Image, max_mean_diff: f64, max_bad_frac: f64) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let sum: u64 = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .map(|(p, q)| p[0].abs_diff(q[0]) as u64 + p[1].abs_diff(q[1]) as u64 + p[2].abs_diff(q[2]) as u64)
        .sum();
    let mean = sum as f64 / (a.width as f64 * a.height as f64 * 3.0);
    let bad = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p[0].abs_diff(q[0]) > 48 || p[1].abs_diff(q[1]) > 48 || p[2].abs_diff(q[2]) > 48)
        .count();
    assert!(mean < max_mean_diff, "mean channel difference {mean} >= {max_mean_diff}");
    assert!(
        (bad as f64) < max_bad_frac * (a.width * a.height) as f64,
        "{bad} pixels differ strongly"
    );
}

// req: REQ_UI_001
#[test]
fn req_ui_001_canvas_renders_on_gpu_device() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&board, &TokenModel::default());

    let mut cache = LayerCache::new();
    let params = CompositeParams::from_view(&view);
    let target = gpu.target(view.px.0, view.px.1);
    let stats = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(stats.geometry_passes > 0, "expected GPU geometry passes");
    assert_eq!(stats.composite_passes, 1, "expected 1 composite pass");

    let img = gpu.read(&target);
    let png_bytes = img.to_png();
    let (w, h, gold) = decode_png(&std::fs::read(GOLDEN).expect("golden image"));
    let (w2, h2, got) = decode_png(&png_bytes);
    assert_eq!((w, h), (w2, h2));
    let bg = [got[0], got[1], got[2]];
    assert!(got.as_chunks::<3>().0.iter().any(|p| p != &bg), "image is blank");

    let sum: u64 = gold.iter().zip(&got).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    let mean = sum as f64 / gold.len() as f64;
    let bad = gold
        .as_chunks::<3>()
        .0
        .iter()
        .zip(got.as_chunks::<3>().0)
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 48))
        .count();
    assert!(mean < 2.0, "mean channel difference {mean}");
    assert!((bad as f64) < 0.01 * (w * h) as f64, "{bad} pixels differ strongly");
}

#[test]
fn composite_equals_direct_render() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&board, &TokenModel::default());

    let direct = gpu.render(&gs, &view);

    let mut cache = LayerCache::new();
    let params = CompositeParams::from_view(&view);
    let composited = cache.render(&gpu, &gs, &view, &params);
    assert_images_close(&direct, &composited, 1.0, 0.002);

    // Highlighted net must also match direct render.
    let mut hl_view = view.clone();
    hl_view.nets.set_highlighted(1, true);
    hl_view.nets.set_dim_intensity(0.4);
    let direct_hl = gpu.render(&gs, &hl_view);
    let params_hl = CompositeParams::from_view(&hl_view);
    let composited_hl = cache.render(&gpu, &gs, &hl_view, &params_hl);
    assert_images_close(&direct_hl, &composited_hl, 1.0, 0.002);
}

#[test]
fn pan_recomposites_without_geometry_pass() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let mut view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&board, &TokenModel::default());

    let mut cache = LayerCache::new();
    let params = CompositeParams::from_view(&view);
    let target = gpu.target(view.px.0, view.px.1);

    // First draw populates cached layer textures.
    let s1 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(s1.geometry_passes > 0);
    assert_eq!(s1.composite_passes, 1);

    // Pan slightly (within overscan margin): must re-composite with 0 geometry passes.
    let dx_mm = view.mm_per_px() * 8.0;
    let dy_mm = view.mm_per_px() * 6.0;
    view.center_mm.0 += dx_mm;
    view.center_mm.1 += dy_mm;
    let s2 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert_eq!(s2.geometry_passes, 0, "pan should not trigger geometry pass");
    assert_eq!(s2.composite_passes, 1);

    // Small zoom change: must also re-composite with 0 geometry passes.
    view.size_mm.0 *= 0.95;
    view.size_mm.1 *= 0.95;
    let s3 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert_eq!(s3.geometry_passes, 0, "small zoom should not trigger geometry pass");
    assert_eq!(s3.composite_passes, 1);

    // Changing CompositeParams (colour/opacity/visible/order): 0 geometry passes.
    let mut params2 = params.clone();
    if let Some(first) = params2.layers.first_mut() {
        first.opacity = 0.5;
    }
    let s4 = cache.draw(&gpu, &gs, &view, &params2, &target);
    assert_eq!(s4.geometry_passes, 0, "CompositeParams change should not trigger geometry pass");
    assert_eq!(s4.composite_passes, 1);

    // Pending re-render (UIG-108): large zoom with draw_pending draws shifted/scaled previous texture.
    view.size_mm.0 *= 0.4;
    view.size_mm.1 *= 0.4;
    let s5 = cache.draw_pending(&gpu, &view, &params2, &target);
    assert_eq!(s5.geometry_passes, 0, "pending draw should not run geometry pass");
    assert_eq!(s5.composite_passes, 1);
    let img = gpu.read(&target);
    let bg = img.pixel(0, 0);
    assert!(img.rgba.as_chunks::<4>().0.iter().any(|p| p != &bg), "pending composite is blank");
}

#[test]
fn pan_under_tight_budget_recomposites_without_geometry_pass() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let view0 = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&board, &TokenModel::default());
    let params = CompositeParams::from_view(&view0);
    let target = gpu.target(view0.px.0, view0.px.1);

    // Count active geometry layers by doing a warm-up draw with an unbounded cache.
    let mut probe = LayerCache::new();
    let active_layers = probe.draw(&gpu, &gs, &view0, &params, &target).geometry_passes as usize;
    assert!(active_layers >= 4, "expected multiple geometry layers, got {active_layers}");

    let base_bytes = active_layers * (view0.px.0 as usize) * (view0.px.1 as usize) * 4;

    // 1. Reduced-resolution regime (budget < base_bytes, scale ~ 0.5 < SMALL_ZOOM_MIN):
    // panning must still re-composite with 0 geometry passes and stay within budget.
    let tight_budget = (base_bytes / 4).max(4096);
    let mut tight_cache = LayerCache::with_budget(tight_budget);
    let mut view = view0.clone();
    let s1 = tight_cache.draw(&gpu, &gs, &view, &params, &target);
    assert_eq!(s1.geometry_passes as usize, active_layers);
    assert!(tight_cache.memory_bytes() <= tight_budget);

    view.center_mm.0 += view.mm_per_px() * 2.0;
    view.center_mm.1 += view.mm_per_px() * 2.0;
    let s2 = tight_cache.draw(&gpu, &gs, &view, &params, &target);
    assert_eq!(s2.geometry_passes, 0, "pan under reduced-resolution budget should not redraw geometry");
    assert_eq!(s2.composite_passes, 1);

    // 2. Tight-overscan regime (base_bytes < budget < full overscan):
    // panning by 1 px must still re-composite with 0 geometry passes.
    let mid_budget = base_bytes + base_bytes / 4;
    let mut mid_cache = LayerCache::with_budget(mid_budget);
    let mut view_mid = view0.clone();
    let m1 = mid_cache.draw(&gpu, &gs, &view_mid, &params, &target);
    assert_eq!(m1.geometry_passes as usize, active_layers);
    assert!(mid_cache.memory_bytes() <= mid_budget);

    view_mid.center_mm.0 += view_mid.mm_per_px();
    view_mid.center_mm.1 += view_mid.mm_per_px();
    let m2 = mid_cache.draw(&gpu, &gs, &view_mid, &params, &target);
    assert_eq!(m2.geometry_passes, 0, "1 px pan under tight overscan budget should not redraw geometry");
    assert_eq!(m2.composite_passes, 1);
}

#[test]
fn reupload_scene_invalidates_stale_cache() {
    let Some(gpu) = open_gpu() else { return };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs1 = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&board, &TokenModel::default());
    let params = CompositeParams::from_view(&view);
    let target = gpu.target(view.px.0, view.px.1);

    let mut cache = LayerCache::new();
    let s1 = cache.draw(&gpu, &gs1, &view, &params, &target);
    assert!(s1.geometry_passes > 0);

    let s2 = cache.draw(&gpu, &gs1, &view, &params, &target);
    assert_eq!(s2.geometry_passes, 0);

    // Re-uploading a GpuScene must automatically invalidate cached textures.
    let gs2 = gpu.upload(&scene);
    let s3 = cache.draw(&gpu, &gs2, &view, &params, &target);
    assert!(s3.geometry_passes > 0, "re-uploaded GpuScene should re-render cached layers");
}
