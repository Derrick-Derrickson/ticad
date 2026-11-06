use std::path::Path;

/// Routed demo boards should be (nearly) fully connected; the unrouted demo should not be.
#[test]
fn corpus_unrouted_counts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    for name in ["pic_programmer/pic_programmer", "multichannel/multichannel_mixer-unrouted", "multichannel/multichannel_mixer", "video/video"] {
        let p = root.join(format!("{name}.kicad_pcb"));
        let (b, _) = ticad_model::load(&p).unwrap();
        let t = std::time::Instant::now();
        let idx = ticad_geom::CopperIndex::build(&b);
        let t_idx = t.elapsed();
        let c = ticad_conn::compute(&b, &idx);
        println!("{name}: unrouted={} dangling={} (index {:?}, total {:?})", c.ratsnest.len(), c.dangling.len(), t_idx, t.elapsed());
    }
}
