use std::path::Path;

#[test]
fn load_all_corpus_boards() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut n = 0;
    for dir in std::fs::read_dir(&root).expect("run scripts/make-corpus.sh") {
        for f in std::fs::read_dir(dir.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().and_then(|e| e.to_str()) != Some("kicad_pcb") {
                continue;
            }
            let (b, _) = ticad_model::load(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            let pads: usize = b.footprints.iter().map(|f| f.pads.len()).sum();
            let bb = b.bbox();
            println!(
                "{:<45} cu={:>2} nets={:>5} fp={:>4} pads={:>6} tracks={:>6} vias={:>5} zones={:>3} bbox={:.1}x{:.1}mm",
                p.file_name().unwrap().to_string_lossy(),
                b.copper_layers().iter().count(),
                b.nets.len(),
                b.footprints.len(),
                pads,
                b.tracks.len(),
                b.vias.len(),
                b.zones.len(),
                ticad_model::to_mm(bb.width()),
                ticad_model::to_mm(bb.height())
            );
            assert!(!b.copper_layers().is_empty());
            assert!(!bb.is_empty());
            n += 1;
        }
    }
    assert!(n > 0);
}
