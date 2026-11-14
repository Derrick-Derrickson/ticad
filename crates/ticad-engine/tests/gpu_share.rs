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
