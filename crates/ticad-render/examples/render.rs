//! cargo run --release -p ticad-render --example render -- board.kicad_pcb out.png [tokens] [cx cy w h]
use ticad_render::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (board, _) = ticad_model::load(&a[1]).expect("load");
    let t0 = std::time::Instant::now();
    let scene = Scene::build(&board, ticad_model::font::FontDb::system());
    let t1 = t0.elapsed();
    let gpu = Gpu::new(None).expect("gpu");
    let gs = gpu.upload(&scene);
    let mut req = ViewRequest { tokens: a.get(3).map(|t| t.parse().unwrap()), ..Default::default() };
    if a.len() >= 8 {
        let f: Vec<f64> = a[4..8].iter().map(|s| s.parse().unwrap()).collect();
        req.center_mm = Some((f[0], f[1]));
        req.size_mm = Some((f[2], f[3]));
    }
    let view = req.resolve(&board, &TokenModel::default());
    let t2 = std::time::Instant::now();
    let mut img = gpu.render(&gs, &view);
    let t3 = t2.elapsed();
    let t4 = std::time::Instant::now();
    let _ = gpu.render(&gs, &view);
    let t5 = t4.elapsed();
    overlay::draw_grid(&mut img, &view);
    std::fs::write(&a[2], img.to_png()).unwrap();
    let caps: usize = scene.layers.values().map(|l| l.caps.len()).sum();
    let tris: usize = scene.layers.values().map(|l| l.tris.len() / 3).sum();
    eprintln!(
        "{} | {}x{} px ~{} tokens | scene {:?} ({} capsules, {} tris) | first render {:?}, warm render {:?}",
        gpu.adapter_name, img.width, img.height, TokenModel::default().tokens_for_px(img.width, img.height), t1, caps, tris, t3, t5
    );
}
