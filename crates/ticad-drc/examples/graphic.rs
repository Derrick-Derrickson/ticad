//! Print a graphic (board or footprint) by uuid prefix, with its primitives' bounding box.
//! Usage: graphic BOARD UUID-PREFIX...
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = ticad_model::load(&a[1]).unwrap();
    let all = b.graphics.iter().map(|g| (None, g)).chain(b.footprints.iter().flat_map(|f| f.graphics.iter().map(move |g| (Some(f), g))));
    for (f, g) in all {
        if a[2..].iter().any(|u| g.uuid.starts_with(u.as_str())) {
            let prims = ticad_geom::index::graphic_prims(g);
            let bb = prims.iter().fold(ticad_model::Rect::EMPTY, |r, p| r.union(&p.bbox()));
            println!("{} {:?} layer {} width {} | prims bbox {:?}", f.map_or("board".into(), |f| f.reference.clone()), g.geom, g.layer, g.width, bb);
            for p in &prims {
                println!("   {p:?}");
            }
        }
    }
}
