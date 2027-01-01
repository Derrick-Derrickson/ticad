//! Compare CPU and GPU copper clearance: identical results, timing.
fn key(v: &ticad_drc::Violation) -> (String, Vec<ticad_geom::ItemRef>, Option<ticad_model::LayerId>) {
    let mut i = v.items.clone();
    i.sort();
    (v.kind.to_string(), i, v.layer)
}
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let (b, _) = ticad_model::load(&p).unwrap();
    let idx = ticad_geom::CopperIndex::build(&b);
    let (d, q, name) = ticad_gpu::compute_device().expect("gpu");
    println!("stage adapter: {name}");
    let bp = ticad_gpu::CapsuleBroadphase::new(d, q);
    let _ = ticad_drc::copper_clearance_gpu(&b, &idx, &bp, &Default::default()); // warm-up
    let t = std::time::Instant::now();
    let cpu = ticad_drc::copper_clearance(&b, &idx, &Default::default());
    let tc = t.elapsed();
    let t = std::time::Instant::now();
    let gpu = ticad_drc::copper_clearance_gpu(&b, &idx, &bp, &Default::default());
    let tg = t.elapsed();
    let t = std::time::Instant::now();
    let caps = ticad_drc::copper_clearance_gpu_caps(&b, &idx, &bp, &Default::default());
    let th = t.elapsed();
    let mut hc: Vec<_> = caps.iter().map(key).collect();
    hc.sort();
    hc.dedup();
    let mut a: Vec<_> = cpu.iter().map(key).collect();
    let mut g: Vec<_> = gpu.iter().map(key).collect();
    a.sort();
    a.dedup();
    g.sort();
    g.dedup();
    println!("{name}: cpu {tc:?} ({}), gpu-all {tg:?} ({}) identical: {} | gpu-caps {th:?} identical: {}", a.len(), g.len(), a == g, a == hc);
}
