//! cargo run -p ticad-bridge --example kdrc -- board.kicad_pcb [uuidA uuidB layer]
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    let b = ticad_bridge::KicadBoard::open(std::path::Path::new(&a[1])).expect("open");
    eprintln!("loaded in {:?}: {}", t.elapsed(), b.info().unwrap());
    if a.len() >= 5 {
        println!("{}", b.clearance(&a[2], &a[3], &a[4]).unwrap());
        return;
    }
    let t = std::time::Instant::now();
    let r = b.drc(false).unwrap();
    let mut c: std::collections::BTreeMap<String, usize> = Default::default();
    for v in r["violations"].as_array().unwrap() {
        *c.entry(v["type"].as_str().unwrap().to_string()).or_default() += 1;
    }
    println!("kicad DRC in {:?}: {:?} unconnected {}", t.elapsed(), c, r["unconnected"]);
}
