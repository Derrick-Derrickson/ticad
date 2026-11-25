//! GPU frame rate of the board canvas while panning and zooming (the UI's rendering path).
//! cargo run --release -p ticad-render --example framerate -- board.kicad_pcb [W H] [FRAMES]
//! Each frame is drawn into a W x H MSAA target and waited on (submit to GPU completion), so
//! the figure is the real per-frame GPU cost, not just command recording.
use ticad_render::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (board, _) = ticad_model::load(&a[1]).expect("load");
    let (w, h): (u32, u32) = (a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1600), a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1000));
    let frames: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(600);
    let gpu = Gpu::new(std::env::var("TICAD_GPU").ok().as_deref()).expect("gpu");
    let scene = Scene::build(&board, ticad_model::font::FontDb::system());
    let gs = gpu.upload(&scene);
    let target = gpu.target(w, h);
    let bb = board.bbox();
    let (cx, cy) = (ticad_model::to_mm(bb.center().x), ticad_model::to_mm(bb.center().y));
    let (bw, bh) = (ticad_model::to_mm(bb.width()), ticad_model::to_mm(bb.height()));
    let tm = TokenModel::default();
    let mut times = Vec::with_capacity(frames);
    for i in 0..frames {
        // Sweep from the whole board down to ~2% of it and back, panning on a circle.
        let t = i as f64 / frames as f64;
        let zoom = 0.02 + 0.98 * (0.5 + 0.5 * (t * std::f64::consts::TAU * 2.0).cos());
        let (ox, oy) = (0.3 * bw * (t * 7.0).cos() * (1.0 - zoom), 0.3 * bh * (t * 7.0).sin() * (1.0 - zoom));
        let req = ViewRequest { center_mm: Some((cx + ox, cy + oy)), size_mm: Some((bw * zoom * 1.05, bh * zoom * 1.05)), px: Some((w, h)), grid: false, ..Default::default() };
        let view = req.resolve(&board, &tm);
        let t0 = std::time::Instant::now();
        gpu.draw(&gs, &view, &target);
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        times.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    let warm = &mut times[10..].to_vec();
    warm.sort_by(|a, b| a.total_cmp(b));
    let mean = warm.iter().sum::<f64>() / warm.len() as f64;
    let p = |q: f64| warm[((warm.len() - 1) as f64 * q) as usize];
    let caps: usize = scene.layers.values().map(|l| l.caps.len()).sum();
    let tris: usize = scene.layers.values().map(|l| l.tris.len() / 3).sum();
    println!(
        "{} | {}x{} | {} capsules {} tris | {} frames: mean {:.2} ms ({:.0} fps), p50 {:.2}, p95 {:.2}, p99 {:.2}, max {:.2} ms",
        gpu.adapter_name, w, h, caps, tris, warm.len(), mean, 1000.0 / mean, p(0.5), p(0.95), p(0.99), warm[warm.len() - 1]
    );
}
