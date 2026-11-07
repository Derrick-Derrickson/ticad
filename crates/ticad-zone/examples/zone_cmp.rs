//! Fill zones with ticad and with KiCad (bridge); compare per zone/layer by XOR area.
use clipper2::{FillRule, One, Paths};
use ticad_model::*;

fn to_paths(v: &[(LayerId, Vec<Point>)], l: LayerId) -> Paths<One> {
    Paths::new(v.iter().filter(|(x, _)| *x == l).map(|(_, pts)| pts.iter().map(|p| clipper2::Point::<One>::from((p.x as f64, p.y as f64))).collect()).collect())
}
fn area(p: &Paths<One>) -> f64 {
    p.iter()
        .map(|r| {
            let v: Vec<(f64, f64)> = r.iter().map(|q| (q.x(), q.y())).collect();
            let n = v.len();
            (0..n).map(|i| v[i].0 * v[(i + 1) % n].1 - v[(i + 1) % n].0 * v[i].1).sum::<f64>() / 2.0
        })
        .sum::<f64>()
        .abs()
}
fn norm(p: Paths<One>) -> Paths<One> {
    clipper2::union::<One>(p, Paths::new(vec![]), FillRule::EvenOdd).unwrap()
}

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let (b, _) = ticad_model::load(&path).unwrap();
    let t = std::time::Instant::now();
    let (ours, st) = ticad_zone::fill_all(&b);
    let tt = t.elapsed();
    let kb = ticad_bridge::KicadBoard::open(std::path::Path::new(&path)).unwrap();
    let t = std::time::Instant::now();
    kb.fill_zones().unwrap();
    let tk = t.elapsed();
    let tmp = std::env::temp_dir().join("ticad_zone_cmp.kicad_pcb");
    kb.save(&tmp).unwrap();
    let (kbd, _) = ticad_model::load(&tmp).unwrap();
    let (mut tot_k, mut tot_x) = (0.0, 0.0);
    let mut worst = Vec::new();
    for (zi, z) in b.zones.iter().enumerate() {
        if z.keepout.is_some() {
            continue;
        }
        let Some(mut kz) = kbd.zones.iter().find(|x| x.uuid == z.uuid) else { continue };
        // Teardrop zones are not refilled by the bridge's ZONE_FILLER call; KiCad's own fills
        // are in the original file.
        if z.teardrop {
            kz = z;
        }
        for l in z.layers.copper().iter() {
            let (o, k) = (norm(to_paths(&ours[zi], l)), norm(to_paths(&kz.fills, l)));
            let x = clipper2::xor::<One>(o.clone(), k.clone(), FillRule::NonZero).map(|p| area(&p)).unwrap_or(0.0);
            let ka = area(&k);
            tot_k += ka;
            tot_x += x;
            worst.push((x / ka.max(1.0), zi, l, area(&o) / 1e12, ka / 1e12, format!("{}{}", b.net_name(z.net), if z.teardrop { " teardrop" } else { "" })));
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("ticad fill {:?} ({} zone-layers, {} polys) | kicad fill {:?} | total XOR {:.3}% of kicad area", tt, st.zones, st.polygons, tk, 100.0 * tot_x / tot_k.max(1.0));
    if std::env::var("XOR_DETAIL").is_ok() {
        let big = worst.iter().max_by(|a, b| (a.0 * a.4).total_cmp(&(b.0 * b.4))).unwrap();
        let (zi, l) = (big.1, big.2);
        println!("  detail for zone {zi} {l}");
        let kz = kbd.zones.iter().find(|x| x.uuid == b.zones[zi].uuid).unwrap();
        let (o, k) = (norm(to_paths(&ours[zi], l)), norm(to_paths(&kz.fills, l)));
        let only_ours = clipper2::difference::<One>(o.clone(), k.clone(), FillRule::NonZero).unwrap();
        let only_k = clipper2::difference::<One>(k, o, FillRule::NonZero).unwrap();
        for (name, set) in [("ours-only", only_ours), ("kicad-only", only_k)] {
            let mut v: Vec<(f64, f64, f64, f64, f64)> = set.iter().map(|r| {
                let pts: Vec<(f64, f64)> = r.iter().map(|q| (q.x(), q.y())).collect();
                let n = pts.len();
                let a = (0..n).map(|i| pts[i].0 * pts[(i + 1) % n].1 - pts[(i + 1) % n].0 * pts[i].1).sum::<f64>().abs() / 2.0;
                let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |m, p| (m.0.min(p.0), m.1.max(p.0)));
                let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
                let _ = (x0, x1, y0, y1);
                (a / 1e12, ((x0 + x1) / 2e6 * 100.0).round() / 100.0, ((y0 + y1) / 2e6 * 100.0).round() / 100.0, ((x1 - x0) / 1e6 * 100.0).round() / 100.0, ((y1 - y0) / 1e6 * 100.0).round() / 100.0)
            }).collect();
            v.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!("  {name}: {} regions, largest: {:?}", v.len(), &v[..v.len().min(6)]);
        }
    }
    for w in worst.iter().take(5) {
        println!("  zone {} [{}] {}: ours {:.1} mm2 kicad {:.1} mm2 xor {:.2}%", w.1, w.5, w.2, w.3, w.4, 100.0 * w.0);
    }
}
