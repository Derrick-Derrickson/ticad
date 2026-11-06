//! Per-kind violation counts as JSON (for comparison with KiCad goldens).
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let (b, _) = ticad_model::load(&p).unwrap();
    let idx = ticad_geom::CopperIndex::build(&b);
    let t = std::time::Instant::now();
    let v = ticad_drc::run(&b, &idx, &Default::default());
    let ms = t.elapsed().as_millis();
    let mut c: std::collections::BTreeMap<&str, usize> = Default::default();
    for x in &v {
        *c.entry(x.kind).or_default() += 1;
    }
    let parts: Vec<String> = c.iter().map(|(k, n)| format!("\"{k}\":{n}")).collect();
    let sep = if parts.is_empty() { "" } else { "," };
    println!("{{\"ms\":{ms}{sep}{}}}", parts.join(","));
}
