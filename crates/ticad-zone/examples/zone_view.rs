//! Render ticad vs KiCad fills of a region: zone_view board x y w out_prefix
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (mut b, _) = ticad_model::load(&a[1]).unwrap();
    let (x, y, w): (f64, f64, f64) = (a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap());
    let kb = ticad_bridge::KicadBoard::open(std::path::Path::new(&a[1])).unwrap();
    kb.fill_zones().unwrap();
    let tmp = std::env::temp_dir().join("zv.kicad_pcb");
    kb.save(&tmp).unwrap();
    let (kbd, _) = ticad_model::load(&tmp).unwrap();
    let gpu = ticad_render::Gpu::new(None).unwrap();
    let req = ticad_render::ViewRequest { center_mm: Some((x, y)), size_mm: Some((w, w)), tokens: Some(700), layers: ticad_render::LayerFilter::Copper, active: std::env::var("LAYER").ok().and_then(|l| ticad_model::LayerId::from_name(&l)).or(Some(ticad_model::LayerId::B_CU)), ..Default::default() };
    let v = req.resolve(&kbd, &Default::default());
    let img = gpu.render(&gpu.upload(&ticad_render::Scene::build(&kbd, &ticad_model::font::FontDb::none())), &v);
    std::fs::write(format!("{}_kicad.png", a[5]), img.to_png()).unwrap();
    let (ours, _) = ticad_zone::fill_all(&b);
    for (z, f) in b.zones.iter_mut().zip(ours) {
        if z.keepout.is_none() {
            z.fills = std::sync::Arc::new(f);
        }
    }
    let img = gpu.render(&gpu.upload(&ticad_render::Scene::build(&b, &ticad_model::font::FontDb::none())), &v);
    std::fs::write(format!("{}_ours.png", a[5]), img.to_png()).unwrap();
}
