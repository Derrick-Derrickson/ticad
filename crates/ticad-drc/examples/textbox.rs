//! Print the stroked bounding box of a footprint's texts (debugging silk geometry).
//! Usage: textbox BOARD REF
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = ticad_model::load(&a[1]).unwrap();
    let f = b.footprints.iter().find(|f| f.reference == a[2]).expect("no such footprint");
    for g in &f.graphics {
        if let ticad_model::GraphicGeom::Text { item, .. } = &g.geom {
            let (text, at, size, thickness, angle, justify) = (&item.text, item.at, item.size, item.thickness, item.angle, format!("{} {}", item.h.name(), item.v.name()));
            let l = item.layout(ticad_model::Point::ZERO, 0.0);
            let (strokes, bb) = (l.strokes, l.bbox);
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
