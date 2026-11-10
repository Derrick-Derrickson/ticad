//! Time the silkscreen checks on a board.
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let (b, _) = ticad_model::load(&p).unwrap();
    let t = std::time::Instant::now();
    let a = ticad_drc::silk::silk_edge_clearance(&b);
    let t1 = t.elapsed();
    let c = ticad_drc::silk::silk_over_copper(&b);
    println!("edge {} in {:?}, over copper {} in {:?}", a.len(), t1, c.len(), t.elapsed() - t1);
}
