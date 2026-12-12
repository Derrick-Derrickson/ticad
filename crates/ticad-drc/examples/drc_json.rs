//! Violations as JSON lines with item uuids (for comparison with KiCad goldens).
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let (b, _) = ticad_model::load(&p).unwrap();
    let idx = ticad_geom::CopperIndex::build(&b);
    let t = std::time::Instant::now();
    let v = ticad_drc::run(&b, &idx, &Default::default());
    let ms = t.elapsed().as_millis();
    let mut out = Vec::new();
    for x in &v {
        let ids: Vec<String> = if !x.item_uuids.is_empty() {
            x.item_uuids.iter().filter(|u| !u.is_empty()).map(|u| format!("\"{u}\"")).collect()
        } else {
            x.items.iter().filter_map(|i| ticad_drc::item_uuid(&b, *i)).map(|u| format!("\"{u}\"")).collect()
        };
        let layer = x
            .layer
            .map(|l| format!(",\"layer\":\"{}\"", b.layer_name(l)))
            .unwrap_or_default();
        out.push(format!("{{\"type\":\"{}\",\"items\":[{}]{layer}}}", x.kind, ids.join(",")));
    }
    println!("{{\"ms\":{ms},\"violations\":[{}]}}", out.join(","));
}
