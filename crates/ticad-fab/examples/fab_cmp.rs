//! fab_cmp board.kicad_pcb kicad_gerber_dir : export ours and compare each layer by IoU.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = ticad_model::load(&a[1]).unwrap();
    let out = std::env::temp_dir().join("ticad_fab");
    let files = ticad_fab::write_fab(&b, &out, "board").unwrap();
    let bb = b.bbox().inflate(2_000_000);
    let (x0, y1) = (bb.min.x as f64 / 1e6, -(bb.max.y as f64) / 1e6);
    let span = bb.width() as f64 / 1e6;
    let px = 0.05;
    let w = (span / px) as u32;
    let h = (bb.height() as f64 / 1e6 / px) as u32;
    for f in &files {
        let n = f.file_name().unwrap().to_string_lossy().to_string();
        if !n.ends_with(".gbr") {
            continue;
        }
        let mut suffix = n.trim_start_matches("board-").trim_end_matches(".gbr").to_string();
        if let Some(l) = ticad_model::LayerId::from_name(&suffix.replace('_', ".")) {
            if let Some(d) = b.layers.iter().find(|d| d.id == l) {
                if let Some(u) = &d.user_name {
                    suffix = u.replace('.', "_");
                }
            }
        }
        let suffix = suffix.as_str();
        let Some(k) = std::fs::read_dir(&a[2]).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.file_name().unwrap().to_string_lossy().contains(&format!("-{suffix}."))) else {
            println!("{suffix:<14} (no kicad file)");
            continue;
        };
        let ours = ticad_fab::gerber_read::rasterise(&std::fs::read_to_string(f).unwrap(), x0, y1, span, w, h);
        let theirs = ticad_fab::gerber_read::rasterise(&std::fs::read_to_string(&k).unwrap(), x0, y1, span, w, h);
        let (mut i, mut u, mut o_only, mut k_only) = (0u64, 0u64, 0u64, 0u64);
        for (p, q) in ours.iter().zip(&theirs) {
            let (p, q) = (*p > 127, *q > 127);
            i += (p && q) as u64;
            u += (p || q) as u64;
            o_only += (p && !q) as u64;
            k_only += (!p && q) as u64;
        }
        if std::env::var("DIFF").ok().as_deref() == Some(suffix) {
            let mut img = Vec::with_capacity((w * h * 3) as usize);
            for (p, q) in ours.iter().zip(&theirs) {
                let (p, q) = (*p > 127, *q > 127);
                img.extend_from_slice(&match (p, q) { (true, true) => [90, 90, 90], (true, false) => [255, 40, 40], (false, true) => [40, 255, 40], _ => [0, 0, 0] });
            }
            let f = std::fs::File::create("/tmp/fab_diff.png").unwrap();
            let mut e = png::Encoder::new(f, w, h);
            e.set_color(png::ColorType::Rgb);
            e.write_header().unwrap().write_image_data(&img).unwrap();
        }
        println!("{suffix:<14} IoU {:>6.2}%  ours-only {:>7} px  kicad-only {:>7} px", 100.0 * i as f64 / u.max(1) as f64, o_only, k_only);
    }
}
