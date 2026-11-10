//! Print the stroked bounding box of a footprint's texts (debugging silk geometry).
//! Usage: textbox BOARD REF
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = ticad_model::load(&a[1]).unwrap();
    let f = b.footprints.iter().find(|f| f.reference == a[2]).expect("no such footprint");
    for g in &f.graphics {
        if let ticad_model::GraphicGeom::Text { at, text, size, thickness, angle, mirror, justify, .. } = &g.geom {
            let (strokes, bb) = ticad_model::text::stroke(*at, text, *size, *thickness, *angle, *mirror, justify);
            let xs: Vec<i64> = strokes.iter().flatten().map(|p| p.x).collect();
            let ys: Vec<i64> = strokes.iter().flatten().map(|p| p.y).collect();
            println!(
                "{text:?} at {:?} size {:?} th {thickness} angle {angle} justify {justify:?} | stroke extent x {}..{} y {}..{} | bbox {:?}",
                at,
                size,
                xs.iter().min().unwrap(),
                xs.iter().max().unwrap(),
                ys.iter().min().unwrap(),
                ys.iter().max().unwrap(),
                bb
            );
        }
    }
}
