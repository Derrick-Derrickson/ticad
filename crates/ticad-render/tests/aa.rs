//! Antialiasing level tests (REQ_UI_003).
use ticad_model::LayerId;
use ticad_render::composite::{CompositeParams, LayerCache};
use ticad_render::scene::{Capsule, LayerGeom, Scene, SceneLayer};
use ticad_render::{Antialiasing, Gpu, Image, PREF_ANTIALIASING, View};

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

fn diagonal_scene() -> Scene {
    let mut scene = Scene::default();
    let mut geom = LayerGeom::default();
    // Diagonal track capsule from (1.5, 1.5) to (8.5, 8.5), radius 1.2 mm.
    geom.caps.push(Capsule { a: [1.5, 1.5], b: [8.5, 8.5], radius: 1.2, net: 1, class_flags: 0 });
    // Angled triangle so MSAA vs non-MSAA polygon edges are also exercised.
    geom.tris.extend_from_slice(&[[1.0, 6.0], [3.5, 9.0], [1.2, 9.0]]);
    geom.tri_nets.extend_from_slice(&[1, 1, 1]);
    geom.tri_classes.extend_from_slice(&[0, 0, 0]);
    geom.classes_present = 1;
    scene.layers.insert(SceneLayer::Board(LayerId::F_CU), geom);
    scene
}

fn test_view(aa: Antialiasing) -> View {
    View {
        center_mm: (5.0, 5.0),
        size_mm: (10.0, 10.0),
        px: (100, 100),
        layers: vec![(SceneLayer::Board(LayerId::F_CU), [1.0, 1.0, 1.0, 1.0])],
        background: [0.0, 0.0, 0.0],
        highlight_net: 0,
        highlight_color: [1.0, 1.0, 1.0, 1.0],
        dim_others: 0.6,
        antialiasing: aa,
        classes: Default::default(),
    }
}

fn count_graded_pixels(img: &Image) -> (usize, usize, usize) {
    let mut bg = 0;
    let mut fg = 0;
    let mut graded = 0;
    for p in img.rgba.as_chunks::<4>().0 {
        if p[0] == 0 && p[1] == 0 && p[2] == 0 {
            bg += 1;
        } else if p[0] == 255 && p[1] == 255 && p[2] == 255 {
            fg += 1;
        } else {
            graded += 1;
        }
    }
    (bg, fg, graded)
}

// req: REQ_UI_003
#[test]
fn req_ui_003_antialiasing_levels_including_off() {
    assert_eq!(PREF_ANTIALIASING, "display.antialiasing");
    assert_eq!(Antialiasing::parse("off"), Some(Antialiasing::Off));
    assert_eq!(Antialiasing::parse("fast"), Some(Antialiasing::Fast));
    assert_eq!(Antialiasing::parse("high"), Some(Antialiasing::High));
    assert_eq!(Antialiasing::parse("high_quality"), Some(Antialiasing::High));
    assert_eq!(Antialiasing::parse("High Quality"), Some(Antialiasing::High));
    assert_eq!(Antialiasing::parse("invalid"), None);

    assert_eq!(Antialiasing::Off.sample_count(), 1);
    assert_eq!(Antialiasing::Fast.sample_count(), 1);
    assert_eq!(Antialiasing::High.sample_count(), 4);
    assert!(!Antialiasing::Off.uses_msaa());
    assert!(!Antialiasing::Fast.uses_msaa());
    assert!(Antialiasing::High.uses_msaa());

    let Some(gpu) = open_gpu() else { return };
    let gs = gpu.upload(&diagonal_scene());

    // 1. Direct render: Off has strictly binary edge pixels (no graded pixels) and no MSAA target.
    let target_off = gpu.target(100, 100);
    let view_off = test_view(Antialiasing::Off);
    gpu.draw(&gs, &view_off, &target_off);
    assert!(!target_off.has_msaa(), "Off must not allocate an MSAA texture");
    let img_off = gpu.read(&target_off);
    let (bg_off, fg_off, graded_off) = count_graded_pixels(&img_off);
    assert!(bg_off > 0 && fg_off > 0, "expected both background and foreground pixels");
    assert_eq!(graded_off, 0, "Off must produce binary edges, got {graded_off} graded pixels");

    // 2. Direct render: Fast has graded edge pixels from shader distance coverage, without MSAA.
    let target_fast = gpu.target(100, 100);
    let view_fast = test_view(Antialiasing::Fast);
    gpu.draw(&gs, &view_fast, &target_fast);
    assert!(!target_fast.has_msaa(), "Fast must not allocate an MSAA texture");
    let img_fast = gpu.read(&target_fast);
    let (_, _, graded_fast) = count_graded_pixels(&img_fast);
    assert!(graded_fast > 0, "Fast must produce graded edge pixels");

    // 3. Direct render: High has graded edge pixels and uses 4x MSAA.
    let target_high = gpu.target(100, 100);
    let view_high = test_view(Antialiasing::High);
    gpu.draw(&gs, &view_high, &target_high);
    assert!(target_high.has_msaa(), "High must use MSAA target");
    let img_high = gpu.read(&target_high);
    let (_, _, graded_high) = count_graded_pixels(&img_high);
    assert!(graded_high > graded_fast, "High (MSAA + SDF) should antialias triangles too ({graded_high} vs {graded_fast})");

    // 4. Determinism on a given device for every level.
    for aa in Antialiasing::ALL {
        let v = test_view(aa);
        let a = gpu.render(&gs, &v);
        let b = gpu.render(&gs, &v);
        assert_eq!(a.rgba, b.rgba, "render output must be deterministic for {aa}");
    }

    // 5. Runtime switching via LayerCache re-renders layer textures when setting changes.
    let mut cache = LayerCache::new();
    let target = gpu.target(100, 100);
    let mut view = test_view(Antialiasing::Off);
    let params = CompositeParams::from_view(&view);

    let s1 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(s1.geometry_passes > 0);
    assert_eq!(count_graded_pixels(&gpu.read(&target)).2, 0);

    // Same level -> cache hit (0 geometry passes).
    let s2 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert_eq!(s2.geometry_passes, 0);

    // Switch to Fast at runtime -> re-renders layer textures.
    view.antialiasing = Antialiasing::Fast;
    let s3 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(s3.geometry_passes > 0, "switching to Fast must re-render layer textures");
    assert!(count_graded_pixels(&gpu.read(&target)).2 > 0);

    // Switch to High at runtime -> re-renders layer textures.
    view.antialiasing = Antialiasing::High;
    let s4 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(s4.geometry_passes > 0, "switching to High must re-render layer textures");
    assert!(count_graded_pixels(&gpu.read(&target)).2 > 0);

    // Switch back to Off at runtime -> re-renders layer textures and returns to binary edges.
    view.antialiasing = Antialiasing::Off;
    let s5 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(s5.geometry_passes > 0, "switching back to Off must re-render layer textures");
    assert_eq!(count_graded_pixels(&gpu.read(&target)).2, 0);
}
