//! Rendering and compute share one device when both resolve to the same adapter.
use ticad_engine::Engine;

#[test]
fn compute_reuses_render_device() {
    if std::env::var("TICAD_GPU").is_ok() || std::env::var("TICAD_COMPUTE_GPU").is_ok() {
        return; // explicit, possibly different adapters
    }
    let mut e = Engine::new();
    let Ok(render) = e.gpu() else {
        assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
        return;
    };
    let (d, q, name) = ticad_gpu::compute_device().expect("compute device");
    assert_eq!(name, render.adapter_name);
    assert!(d == render.device, "compute must reuse the render device");
    drop(q);
}

#[test]
fn broadphase_uses_externally_set_device() {
    if std::env::var("TICAD_COMPUTE_GPU").is_ok() {
        return; // explicit compute adapter
    }
    let Ok(sel) = ticad_gpu::device::select(None) else {
        assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
        return;
    };
    // A device created outside the shared cache, as the GUI does for its surface.
    let (d, q) = pollster::block_on(sel.adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
    let info = sel.adapter.get_info();
    let mut e = Engine::new();
    e.set_gpu(ticad_render::Gpu::from_device(d.clone(), q, &info));
    let bp = e.ensure_broadphase().expect("broadphase");
    // With a second hardware GPU, compute goes there (the UI's render GPU stays free); with one
    // GPU, compute shares the device the UI set.
    let hw = ticad_gpu::device::kind_of(&info) == ticad_gpu::device::DeviceKind::Hardware;
    if hw && !ticad_gpu::device::open_other_hardware(&info).is_empty() {
        assert!(*bp.device() != d, "with a second GPU, compute must not run on the UI's render device");
    } else {
        assert!(*bp.device() == d, "with one GPU, broadphase must use the device set with set_gpu");
    }
}
