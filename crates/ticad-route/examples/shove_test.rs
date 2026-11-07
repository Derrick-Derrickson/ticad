//! For several 2-pad nets: rip up, then route pad-to-pad with one straight shove segment.
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let (orig, _) = ticad_model::load(&path).unwrap();
    let nets = ticad_agent_pick(&orig);
    let (mut shoved, mut plain, mut failed) = (0, 0, 0);
    for net in nets.iter().take(25) {
        let mut e = ticad_engine::Engine::new();
        e.open(std::path::Path::new(&path)).unwrap();
        e.route_image.enabled = false;
        e.rip_net(net).unwrap();
        let b = e.board().unwrap();
        let id = b.net(net).unwrap();
        let pads: Vec<(String, ticad_model::Point, ticad_model::LayerSet)> = b.footprints.iter().flat_map(|f| f.pads.iter().filter(|p| p.net == id).map(move |p| (format!("{}.{}", f.reference, p.number), p.pos, p.layers.copper()))).collect();
        if pads.len() != 2 || pads[0].2.intersect(pads[1].2).is_empty() {
            continue;
        }
        let layer = pads[0].2.intersect(pads[1].2).iter().next().unwrap();
        if e.route_begin(&pads[0].0, Some(&layer.name()), None, None).is_err() {
            continue;
        }
        let tgt = pads[1].1;
        let r = e.route_to_shove(ticad_model::to_mm(tgt.x), ticad_model::to_mm(tgt.y)).unwrap();
        let first = r.text.lines().next().unwrap_or("").to_string();
        if r.is_error {
            println!("{net}: {first}");
            failed += 1;
            let _ = e.route_abort();
            continue;
        }
        e.route_commit().unwrap();
        let drc = e.drc(None, 3).unwrap();
        let bad = drc.contains("\"clearance\"") || drc.contains("shorting");
        if first.starts_with("SHOVED") {
            shoved += 1;
            println!("{net}: {first}\n   -> {}", drc.lines().next().unwrap());
        } else {
            plain += 1;
        }
        assert!(!bad || drc.contains("clearance\": ") && orig_has_clearance(&path), "new violations after shove: {drc}");
    }
    println!("straight pad-to-pad: {plain} direct, {shoved} via shove, {failed} rejected");
}
fn orig_has_clearance(p: &str) -> bool {
    let mut e = ticad_engine::Engine::new();
    e.open(std::path::Path::new(p)).unwrap();
    let d = e.drc(None, 1).unwrap();
    d.contains("\"clearance\"") || d.contains("shorting")
}
fn ticad_agent_pick(b: &ticad_model::Board) -> Vec<String> {
    let mut v: Vec<(i64, String)> = Vec::new();
    for (i, name) in b.nets.iter().enumerate().skip(1) {
        let id = ticad_model::NetId(i as u32);
        let pads: Vec<_> = b.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| p.net == id).collect();
        if pads.len() == 2 && b.tracks.iter().any(|t| t.net == id) && !b.zones.iter().any(|z| z.net == id) {
            v.push((pads[0].pos.dist(pads[1].pos) as i64, name.clone()));
        }
    }
    v.sort();
    v.into_iter().map(|x| x.1).collect()
}
