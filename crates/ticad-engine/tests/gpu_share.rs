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
    assert!(*bp.device() == d, "broadphase must use the device set with set_gpu");
}
