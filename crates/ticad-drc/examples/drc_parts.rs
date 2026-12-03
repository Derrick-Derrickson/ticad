//! Time each part of DRC on a board: copper (full), edge, sizes, hole-to-hole, connectivity.
fn main() {
    let p = std::env::args().nth(1).expect("board");
    let (b, _) = ticad_model::load(&p).unwrap();
    let t = std::time::Instant::now();
    let idx = ticad_geom::CopperIndex::build(&b);
    let ti = t.elapsed();
    let o = ticad_drc::DrcOptions::default();
    let time = |name: &str, f: &dyn Fn() -> usize| {
        let t = std::time::Instant::now();
        let n = f();
        println!("{name:<14} {:>8.1?}  ({n})", t.elapsed());
    };
    println!("index build    {ti:>8.1?}  ({} items)", idx.items.len());
    time("copper", &|| ticad_drc::copper_clearance(&b, &idx, &o).len());
    time("edge", &|| ticad_drc::edge_clearance(&b, &idx, &o).len());
    time("sizes", &|| ticad_drc::sizes(&b).len());
    time("hole_to_hole", &|| ticad_drc::hole_to_hole(&b).len());
    time("connectivity", &|| ticad_conn::compute(&b, &idx).ratsnest.len());
    let c = b.footprints[0].pos;
    let r = ticad_model::Rect::from_points(c, c).inflate(1_000_000);
    let ro = ticad_drc::DrcOptions { region: Some(r), skip_unconnected: true, ..Default::default() };
    time("copper 2mm", &|| ticad_drc::copper_clearance(&b, &idx, &ro).len());
    time("edge 2mm", &|| ticad_drc::edge_clearance(&b, &idx, &ro).len());
    time("resolver", &|| { let _ = ticad_drc::Resolver::new(&b); 0 });
}
